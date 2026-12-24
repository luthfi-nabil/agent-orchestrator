//! The live pass of a Realtime meeting (milestone 11, plan-m11.md 2.3; task M11-B03; criteria
//! F19.2a to F19.2f).
//!
//! [`LivePass`] runs on a helper thread of its own, as `architecture.md` section 5 asks: it reads the
//! sound of the running recording (milestone 10's `AudioTap`: 0.5 s pieces of both tracks), cuts each
//! track at pauses with the streaming cutter (`am_media::chunker::StreamChunker`), sends the pieces to the
//! speech worker with priority `Live` and collects the text. The engine thread only calls
//! [`LivePass::poll_live`], which never waits.
//!
//! * Hint words: the base hint of milestone 10 plus the last line of the same speaker, so a sentence cut
//!   in two reads on.
//! * Echo: without headphones the microphone hears the others. A `you` line is held until the `others`
//!   pieces of the same seconds are done (at most 5 s), then dropped when it echoes one
//!   (`cleanup::drop_echo`, the rule of the final pass).
//! * Repeats: a sentence said three times in a row on one track is the model stuck; the third and later
//!   are dropped (`cleanup`'s rule, applied line by line).
//! * Falling behind: pieces wait in the pass's own queue while the model is busy. Waiting pieces of one
//!   track are joined (30 s at most); more than 20 s waiting is reported ([`LiveOut::Behind`]); more than
//!   120 s skips the oldest pieces with a visible line ([`SKIPPED_TEXT`]). Sound is never lost: the
//!   recording and the final pass are not touched.
//! * The text is appended to `transcript.jsonl` with `pass: "live"`, one line at a time. The pass is the
//!   only writer while the meeting records; [`LivePass::stop`] ends it before the final pass starts and
//!   the engine waits for [`LivePass::is_ended`] (plan 2.3 "never both").
//!
//! Nothing here knows about floors or the assistant: the caller turns [`LiveOut`] into events.

use crate::media::{PassTicket, VadMaker};
use am_core::assist::{behind_level, Behind, BEHIND_SKIP_SECS};
use am_core::meeting::{Pass, Segment, Speaker};
use am_media::chunker::{LivePiece, StreamChunker, StreamConfig};
use am_media::cleanup;
use am_media::speech::{Job, LanguagePolicy, Priority, Segment as RawSegment, Speech, SpeechEvent};
use am_media::{TapPiece, Track, RATE_SPEECH};
use std::collections::{HashMap, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The line shown where the oldest waiting pieces were skipped (plan 2.3 "Falling behind").
pub const SKIPPED_TEXT: &str = "[not transcribed live; it is in the final transcript]";

const RATE: f64 = RATE_SPEECH as f64;

/// Knobs of the pass; `Default` is production, tests shorten the waits.
#[derive(Debug, Clone)]
pub struct LiveConfig {
    /// How long a `you` line waits for the `others` pieces of the same seconds (5 s).
    pub echo_hold: Duration,
    /// A `you` line that shares this much of its words with an overlapping `others` line is an echo.
    pub echo_share: f64,
    /// The same sentence this many times in a row on one track is the model stuck.
    pub repeat_run: usize,
    /// Waiting pieces are joined only when more than this many seconds of sound wait (a model that is
    /// a little slow does not change where the pieces end).
    pub join_above_secs: f64,
    /// Waiting pieces of one track are joined up to this many seconds.
    pub join_max_secs: f64,
    /// ... when the gap between them is at most this.
    pub join_gap_secs: f64,
    /// More waiting sound than this skips the oldest pieces.
    pub skip_above_secs: f64,
    /// A job that gets no answer for this long has failed.
    pub stall: Duration,
    /// This many failed pieces in a row end the pass ([`LiveOut::Stalled`]).
    pub max_failures: u32,
    pub stream: StreamConfig,
}

impl Default for LiveConfig {
    fn default() -> Self {
        LiveConfig {
            echo_hold: Duration::from_secs(5),
            echo_share: 0.8,
            repeat_run: 3,
            join_above_secs: 10.0,
            join_max_secs: 30.0,
            join_gap_secs: 3.0,
            skip_above_secs: BEHIND_SKIP_SECS,
            stall: Duration::from_secs(300),
            max_failures: 3,
            stream: StreamConfig::live(),
        }
    }
}

pub struct LiveParams {
    /// `AudioRecorder::take_tap()` of the recording.
    pub tap: Receiver<TapPiece>,
    /// From `MediaService::start_pass`: the speech worker and the results of this pass's jobs. Its own
    /// `vad` is not used (one detector per track is needed: `vad_you`, `vad_others`).
    pub ticket: PassTicket,
    pub vad_you: VadMaker,
    pub vad_others: VadMaker,
    pub language: LanguagePolicy,
    /// `speech::build_hint` text of milestone 10 (project, agents, cards, the user's words).
    pub hint: String,
    /// `transcript.jsonl` of the meeting; live lines are appended to it.
    pub transcript: PathBuf,
    /// `seq` of the first live line (the file's line count; 0 for a new meeting).
    pub first_seq: u32,
    pub config: LiveConfig,
}

/// What the pass tells the engine, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveOut {
    /// A line was appended to `transcript.jsonl` (`pass: live`).
    Segment(Segment),
    /// More than 20 s of sound wait for the model: "the live text is N seconds behind". `seconds: 0`
    /// says it has caught up.
    Behind { seconds: u32 },
    /// The oldest waiting pieces were skipped (`t0` to `t1`, seconds of the recording); a line with
    /// [`SKIPPED_TEXT`] was appended too.
    Skipped { t0: f64, t1: f64 },
    /// One piece failed; the pass goes on.
    Failed { reason: String },
    /// Too many pieces failed in a row (or the file cannot be written): the pass has ended by itself.
    /// The recording and the final pass are not affected.
    Stalled { reason: String },
    /// The last message. After it nothing is written and the thread is gone.
    Ended,
}

/// Numbers for `meeting.json` (`live` block).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LiveStats {
    pub segments: u32,
    pub max_behind_seconds: u32,
    pub skipped_seconds: u32,
}

pub struct LivePass {
    rx: Receiver<LiveOut>,
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    ticket: u64,
    join: Option<JoinHandle<()>>,
    ended: bool,
    stats: LiveStats,
}

impl LivePass {
    /// Starts the helper thread and asks the speech worker to load its model now, so the first piece
    /// does not wait for it (`spike-live.md` 2.1: 10 s on a fresh build).
    pub fn start(p: LiveParams) -> Result<LivePass, String> {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(false));
        let ticket = p.ticket.id;
        p.ticket.speech.preload();
        let (st, ca, mu) = (stop.clone(), cancel.clone(), muted.clone());
        let join = std::thread::Builder::new()
            .name("am-live-pass".into())
            // the voice detectors read a model file: they are built on this thread, not the engine's
            .spawn(move || Runner::new(p, tx, st, ca, mu).run())
            .map_err(|e| format!("cannot start the live transcription: {e}"))?;
        Ok(LivePass {
            rx,
            stop,
            cancel,
            muted,
            ticket,
            join: Some(join),
            ended: false,
            stats: LiveStats::default(),
        })
    }

    /// What happened since the last call. Never waits.
    pub fn poll_live(&mut self) -> Vec<LiveOut> {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(o) => {
                    match &o {
                        LiveOut::Segment(s) if s.text != SKIPPED_TEXT => self.stats.segments += 1,
                        LiveOut::Behind { seconds } => {
                            self.stats.max_behind_seconds =
                                self.stats.max_behind_seconds.max(*seconds)
                        }
                        LiveOut::Skipped { t0, t1 } => {
                            self.stats.skipped_seconds += (t1 - t0).max(0.0).round() as u32
                        }
                        LiveOut::Ended => self.ended = true,
                        _ => {}
                    }
                    out.push(o);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.ended = true;
                    break;
                }
            }
        }
        if self.ended {
            if let Some(j) = self.join.take() {
                // the thread has sent `Ended` and is leaving: this does not wait
                let _ = j.join();
            }
        }
        out
    }

    /// A muted microphone gives no `you` pieces (the sentence in work is sent out first).
    pub fn set_muted(&self, on: bool) {
        self.muted.store(on, Ordering::Relaxed);
    }

    /// The recording ended: the waiting live pieces are dropped (so the final pass starts at once), the
    /// text still in the speech worker is not written, and the thread leaves. Does not wait; poll
    /// [`LivePass::is_ended`].
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The same for a recording that is thrown away (the tab was closed): nothing more is written.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.stop.store(true, Ordering::Relaxed);
    }

    /// True once the thread has said `Ended` (after a [`LivePass::poll_live`] that saw it).
    pub fn is_ended(&self) -> bool {
        self.ended
    }

    /// The number of this pass's speech jobs (`MediaService::end_pass` takes it).
    pub fn ticket_id(&self) -> u64 {
        self.ticket
    }

    pub fn stats(&self) -> LiveStats {
        self.stats
    }
}

impl Drop for LivePass {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.stop.store(true, Ordering::Relaxed);
    }
}

// ---- the thread ------------------------------------------------------------------------------------

struct Inflight {
    track: usize,
    /// Where the job's sound starts (seconds of the recording).
    start_secs: f64,
    /// The first piece of the job followed a cut at the cap: its first words may repeat the last ones.
    overlaps: bool,
    submitted: Instant,
}

struct Held {
    seg: RawSegment,
    arrived: Instant,
}

struct Runner {
    tap: Receiver<TapPiece>,
    speech: Arc<Speech>,
    events: Receiver<SpeechEvent>,
    pass_id: u64,
    chunk: [StreamChunker; 2],
    pending: [VecDeque<LivePiece>; 2],
    inflight: HashMap<u64, Inflight>,
    next_job: u64,
    held: Vec<Held>,
    others_recent: Vec<RawSegment>,
    /// The last line of each track: its text, where it ended, and the same sentence's run length.
    last_text: [Option<(String, f64)>; 2],
    run: [(String, usize); 2],
    prev_capped: [Option<usize>; 2],
    language: LanguagePolicy,
    hint: String,
    transcript: PathBuf,
    seq: u32,
    cfg: LiveConfig,
    out: Sender<LiveOut>,
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    was_muted: bool,
    tap_closed: bool,
    behind_told: u32,
    failures: u32,
    write_failed: bool,
    ended_early: bool,
}

impl Runner {
    fn new(
        p: LiveParams,
        out: Sender<LiveOut>,
        stop: Arc<AtomicBool>,
        cancel: Arc<AtomicBool>,
        muted: Arc<AtomicBool>,
    ) -> Runner {
        let LiveParams {
            tap,
            ticket,
            vad_you,
            vad_others,
            language,
            hint,
            transcript,
            first_seq,
            config,
        } = p;
        Runner {
            tap,
            speech: ticket.speech.clone(),
            events: ticket.events,
            pass_id: ticket.id,
            chunk: [
                StreamChunker::new(vad_you(), config.stream),
                StreamChunker::new(vad_others(), config.stream),
            ],
            pending: [VecDeque::new(), VecDeque::new()],
            inflight: HashMap::new(),
            next_job: 0,
            held: Vec::new(),
            others_recent: Vec::new(),
            last_text: [None, None],
            run: [(String::new(), 0), (String::new(), 0)],
            prev_capped: [None, None],
            language,
            hint,
            transcript,
            seq: first_seq,
            cfg: config,
            out,
            stop,
            cancel,
            muted,
            was_muted: false,
            tap_closed: false,
            behind_told: 0,
            failures: 0,
            write_failed: false,
            ended_early: false,
        }
    }

    fn say(&self, o: LiveOut) {
        // the receiver is gone only when the floor closed
        let _ = self.out.send(o);
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.cancel.load(Ordering::Relaxed)
    }

    fn run(mut self) {
        while !self.stopping() && !self.ended_early {
            if !self.tap_closed {
                match self.tap.recv_timeout(Duration::from_millis(40)) {
                    Ok(p) => self.take(p),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => self.close_tap(),
                }
                while let Ok(p) = self.tap.try_recv() {
                    self.take(p);
                }
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
            self.drain_events();
            self.submit();
            self.skip_rule();
            self.report_behind();
            self.release_held(false);
            self.check_stall();
            if self.tap_closed && self.idle() {
                self.release_held(true);
                break;
            }
        }
        // the end: what waits is dropped so the final pass starts at once; text still in the worker is
        // not written (the final pass replaces the file)
        self.speech.cancel_priority(Priority::Live);
        self.say(LiveOut::Ended);
    }

    fn idle(&self) -> bool {
        self.inflight.is_empty() && self.pending.iter().all(|p| p.is_empty())
    }

    // ---- the sound -----------------------------------------------------------------------------

    fn take(&mut self, p: TapPiece) {
        let t = p.track.index();
        // a hole in the tap (never seen, but cheap to keep the clock right): fill with silence
        let have = self.chunk[t].received_secs();
        let gap = p.start_secs - have;
        let mut samples = p.samples;
        if gap > 0.05 {
            let mut z = vec![0.0f32; (gap * RATE) as usize];
            z.extend_from_slice(&samples);
            samples = z;
        }
        let muted = p.track == Track::You && self.muted.load(Ordering::Relaxed);
        if muted {
            // the time goes on; no sound is cut. What was being said goes out first.
            if !self.was_muted {
                self.was_muted = true;
                self.flush(t);
            }
            samples = vec![0.0; samples.len()];
        } else if p.track == Track::You {
            self.was_muted = false;
        }
        match self.chunk[t].push(&samples) {
            Ok(pieces) => self.pending[t].extend(pieces),
            Err(e) => self.fail(format!("the voice detector failed: {e}")),
        }
    }

    fn flush(&mut self, t: usize) {
        match self.chunk[t].finish() {
            Ok(pieces) => self.pending[t].extend(pieces),
            Err(e) => self.fail(format!("the voice detector failed: {e}")),
        }
    }

    /// The recording's sound ended without a stop: what is left is transcribed, then the pass ends.
    fn close_tap(&mut self) {
        self.tap_closed = true;
        for t in 0..2 {
            self.flush(t);
        }
    }

    // ---- the model -----------------------------------------------------------------------------

    fn waiting_secs(&self) -> f64 {
        let own: usize = self
            .pending
            .iter()
            .flat_map(|q| q.iter())
            .map(|p| p.end - p.start)
            .sum();
        own as f64 / RATE + self.speech.waiting_secs(Priority::Live)
    }

    fn hint_for(&self, t: usize, start_secs: f64) -> String {
        let last = match &self.last_text[t] {
            Some((text, end)) if start_secs - end < 30.0 => last_words(text, 30),
            _ => String::new(),
        };
        match (self.hint.is_empty(), last.is_empty()) {
            (_, true) => self.hint.clone(),
            (true, false) => last,
            (false, false) => format!("{}. {}", self.hint, last),
        }
    }

    fn submit(&mut self) {
        // One job per track at a time: the next piece of a track is sent when the last line of the same
        // speaker is back (it is the hint), and the rest waits here, where it can be joined or skipped.
        // The worker does one job at a time anyway, so the card is not left idle.
        loop {
            let ready = |t: usize| {
                self.pending[t]
                    .front()
                    .filter(|_| !self.inflight.values().any(|j| j.track == t))
            };
            // the track whose oldest waiting piece is the oldest
            let t = match (ready(0), ready(1)) {
                (Some(a), Some(b)) => usize::from(b.start < a.start),
                (Some(_), None) => 0,
                (None, Some(_)) => 1,
                (None, None) => break,
            };
            let backlog = self.waiting_secs();
            let first = self.pending[t].pop_front().expect("front");
            let overlaps = self.prev_capped[t].is_some_and(|end| first.start < end);
            let start = first.start;
            let mut end = first.end;
            let mut samples = first.samples;
            let mut capped = first.capped;
            // behind: the waiting pieces of this track are joined
            while let Some(next) = self.pending[t].front() {
                if backlog <= self.cfg.join_above_secs {
                    break;
                }
                let gap = next.start.saturating_sub(end) as f64 / RATE;
                let total = (next.end - start) as f64 / RATE;
                if next.start < end
                    || gap > self.cfg.join_gap_secs
                    || total > self.cfg.join_max_secs
                {
                    break;
                }
                let next = self.pending[t].pop_front().expect("front");
                samples.resize(samples.len() + (next.start - end), 0.0);
                samples.extend_from_slice(&next.samples);
                end = next.end;
                capped = next.capped;
            }
            self.prev_capped[t] = capped.then_some(end);
            let id = self.next_job;
            self.next_job += 1;
            let start_secs = start as f64 / RATE;
            self.speech.submit(Job {
                priority: Priority::Live,
                audio: samples,
                offset_secs: start_secs,
                language: self.language,
                hint: self.hint_for(t, start_secs),
                tag: (self.pass_id << 32) | id,
            });
            self.inflight.insert(
                id,
                Inflight {
                    track: t,
                    start_secs,
                    overlaps,
                    submitted: Instant::now(),
                },
            );
        }
    }

    fn drain_events(&mut self) {
        loop {
            let ev = match self.events.try_recv() {
                Ok(e) => e,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // the service dropped this pass: nothing more will come
                    self.fail_all("the speech worker stopped");
                    break;
                }
            };
            match ev {
                SpeechEvent::Done { tag, segments, .. } => {
                    let Some(j) = self.inflight.remove(&(tag & 0xffff_ffff)) else {
                        continue;
                    };
                    self.failures = 0;
                    self.accept(j.track, j.overlaps, segments);
                }
                SpeechEvent::Failed { tag, error, .. } => {
                    if self.inflight.remove(&(tag & 0xffff_ffff)).is_some() {
                        self.fail(error);
                    }
                }
                SpeechEvent::Cancelled { tag, .. } => {
                    self.inflight.remove(&(tag & 0xffff_ffff));
                }
                _ => {}
            }
        }
    }

    fn fail_all(&mut self, why: &str) {
        if !self.inflight.is_empty() || !self.tap_closed {
            self.ended_early = true;
            self.say(LiveOut::Stalled { reason: why.into() });
        }
    }

    fn fail(&mut self, reason: String) {
        self.failures += 1;
        if self.failures >= self.cfg.max_failures {
            self.ended_early = true;
            self.say(LiveOut::Stalled { reason });
        } else {
            self.say(LiveOut::Failed { reason });
        }
    }

    fn check_stall(&mut self) {
        let stalled: Vec<u64> = self
            .inflight
            .iter()
            .filter(|(_, j)| j.submitted.elapsed() >= self.cfg.stall)
            .map(|(id, _)| *id)
            .collect();
        for id in stalled {
            self.inflight.remove(&id);
            self.fail("the speech worker did not answer".into());
        }
    }

    // ---- falling behind --------------------------------------------------------------------------

    fn report_behind(&mut self) {
        let told = match behind_level(self.waiting_secs()) {
            Behind::No => 0,
            Behind::Note(n) | Behind::Skip(n) => n,
        };
        // tell when it appears, ends, or moves by 5 s
        let changed =
            (told == 0) != (self.behind_told == 0) || told.abs_diff(self.behind_told) >= 5;
        if changed {
            self.behind_told = told;
            self.say(LiveOut::Behind { seconds: told });
        }
    }

    /// More than 120 s waiting: the oldest pieces go, one line per track says where.
    fn skip_rule(&mut self) {
        if self.waiting_secs() <= self.cfg.skip_above_secs {
            return;
        }
        let mut gone: [Option<(usize, usize)>; 2] = [None, None];
        while self.waiting_secs() > self.cfg.skip_above_secs {
            let t = match (self.pending[0].front(), self.pending[1].front()) {
                (Some(a), Some(b)) => usize::from(b.start < a.start),
                (Some(_), None) => 0,
                (None, Some(_)) => 1,
                (None, None) => break,
            };
            let p = self.pending[t].pop_front().expect("front");
            gone[t] = Some(match gone[t] {
                Some((a, b)) => (a.min(p.start), b.max(p.end)),
                None => (p.start, p.end),
            });
        }
        for (t, g) in gone.into_iter().enumerate() {
            let Some((a, b)) = g else { continue };
            let (t0, t1) = (a as f64 / RATE, b as f64 / RATE);
            self.say(LiveOut::Skipped { t0, t1 });
            let raw = RawSegment {
                start: t0,
                end: t1,
                text: SKIPPED_TEXT.into(),
                lang: None,
                no_speech_prob: 0.0,
            };
            self.write(t, raw);
        }
    }

    // ---- the text --------------------------------------------------------------------------------

    fn accept(&mut self, t: usize, overlaps: bool, mut segments: Vec<RawSegment>) {
        segments.sort_by(|a, b| a.start.total_cmp(&b.start));
        for (i, mut seg) in segments.into_iter().enumerate() {
            seg.text = seg.text.trim().to_owned();
            if i == 0 && overlaps {
                if let Some((prev, _)) = &self.last_text[t] {
                    seg.text = trim_overlap(prev, &seg.text);
                }
            }
            let key = cleanup::normalized(&seg.text);
            if key.is_empty() {
                continue;
            }
            // the same sentence again and again: keep the first ones
            if self.run[t].0 == key {
                self.run[t].1 += 1;
            } else {
                self.run[t] = (key, 1);
            }
            if self.run[t].1 >= self.cfg.repeat_run {
                continue;
            }
            self.last_text[t] = Some((seg.text.clone(), seg.end));
            if t == 0 {
                self.held.push(Held {
                    seg,
                    arrived: Instant::now(),
                });
            } else {
                self.others_recent.push(seg.clone());
                self.write(t, seg);
            }
        }
        self.prune();
    }

    fn prune(&mut self) {
        let edge = self.chunk[1].received_secs() - 180.0;
        self.others_recent.retain(|s| s.end >= edge);
    }

    /// Up to where the `others` track is settled: no piece of it is waiting, in work, or still being
    /// cut before this time.
    fn others_settled_to(&self) -> f64 {
        let mut to = self.chunk[1].received_secs();
        if let Some(p) = self.pending[1].front() {
            to = to.min(p.start as f64 / RATE);
        }
        if let Some(s) = self.chunk[1].open_from_secs() {
            to = to.min(s);
        }
        self.inflight
            .values()
            .filter(|j| j.track == 1)
            .fold(to, |to, j| to.min(j.start_secs))
    }

    fn release_held(&mut self, force: bool) {
        if self.held.is_empty() {
            return;
        }
        let settled = self.others_settled_to();
        let hold = self.cfg.echo_hold;
        let mut keep = Vec::new();
        for h in std::mem::take(&mut self.held) {
            if force || h.seg.end <= settled || h.arrived.elapsed() >= hold {
                let (kept, _) =
                    cleanup::drop_echo(vec![h.seg], &self.others_recent, self.cfg.echo_share);
                for s in kept {
                    self.write(0, s);
                }
            } else {
                keep.push(h);
            }
        }
        self.held = keep;
    }

    /// Appends one line to `transcript.jsonl` and tells the engine.
    fn write(&mut self, t: usize, raw: RawSegment) {
        // S1: a pass that was cancelled (the final pass takes over the file) writes nothing more,
        // also when it is late in the middle of a loop turn.
        if self.cancel.load(Ordering::Relaxed) {
            return;
        }
        let seg = Segment {
            seq: self.seq,
            t0: round2(raw.start),
            t1: round2(raw.end.max(raw.start)),
            speaker: if t == 0 {
                Speaker::You
            } else {
                Speaker::Others
            },
            lang: raw.lang.unwrap_or_default(),
            text: raw.text,
            pass: Pass::Live,
        };
        self.seq += 1;
        match append_line(&self.transcript, &seg) {
            Ok(()) => {}
            Err(e) => {
                if !self.write_failed {
                    self.write_failed = true;
                    self.say(LiveOut::Failed {
                        reason: format!("cannot write transcript.jsonl: {e}"),
                    });
                }
            }
        }
        self.say(LiveOut::Segment(seg));
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn append_line(path: &std::path::Path, seg: &Segment) -> std::io::Result<()> {
    let mut line = serde_json::to_string(seg).map_err(std::io::Error::other)?;
    line.push('\n');
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(line.as_bytes())
}

/// The last `n` words of a text.
fn last_words(text: &str, n: usize) -> String {
    let w: Vec<&str> = text.split_whitespace().collect();
    w[w.len().saturating_sub(n)..].join(" ")
}

/// A piece that starts 0.25 s before the cut of the one before it hears the last word again: the words
/// at the start of `new` that equal the end of `prev` (1 to 6 words, ignoring case and punctuation) go.
pub fn trim_overlap(prev: &str, new: &str) -> String {
    let pw = cleanup::words(prev);
    let raw: Vec<&str> = new.split_whitespace().collect();
    let nw: Vec<String> = raw
        .iter()
        .map(|w| cleanup::words(w).into_iter().next().unwrap_or_default())
        .collect();
    let max = 6.min(pw.len()).min(nw.len().saturating_sub(1));
    for k in (1..=max).rev() {
        if pw[pw.len() - k..] == nw[..k] && nw[..k].iter().all(|w| !w.is_empty()) {
            return raw[k..].join(" ");
        }
    }
    new.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use am_media::chunker::EnergyVad;
    use am_media::speech::{Backend, LoadInfo, LoadRequest, SpeechConfig};
    use std::sync::Mutex;

    #[test]
    fn the_repeated_word_at_a_cut_goes() {
        assert_eq!(
            trim_overlap("we will try the disk card", "card is too slow"),
            "is too slow"
        );
        assert_eq!(
            trim_overlap("the action item is", "Item is that we ship"),
            "that we ship"
        );
        // nothing in common: unchanged
        assert_eq!(
            trim_overlap("hello there", "general kenobi"),
            "general kenobi"
        );
        // a text that is only the repeated words is kept whole (never emptied)
        assert_eq!(trim_overlap("a b c", "c"), "c");
    }

    #[test]
    fn last_words_takes_the_end() {
        assert_eq!(last_words("a b c d", 2), "c d");
        assert_eq!(last_words("a", 5), "a");
    }

    // ---- a rig: a channel for the tap, a fake model, a pump for the results ----

    #[derive(Default)]
    struct Seen {
        calls: usize,
        /// (seconds of sound, prompt) of each job, in order.
        jobs: Vec<(f64, String)>,
    }

    /// Says "said N" with N from the loudness of the piece (so two tracks that play the same sound say
    /// the same words), or one fixed text; waits while the gate is shut (a busy model); fails on demand.
    struct Fake {
        seen: Arc<Mutex<Seen>>,
        gate: Arc<AtomicBool>,
        fixed: Option<String>,
        fail: Arc<AtomicBool>,
        flip_language: bool,
        calls: usize,
    }

    impl Backend for Fake {
        fn load(&mut self, _r: &LoadRequest) -> am_media::Result<LoadInfo> {
            Ok(LoadInfo {
                gpu: true,
                device: "fake".into(),
                memory_bytes: 0,
            })
        }
        fn lang_probs(&mut self, a: &[f32]) -> am_media::Result<Vec<(String, f32)>> {
            // a softer piece is Indonesian (when the test asks for two languages)
            let peak = a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let en = peak >= 0.4 || !self.flip_language;
            Ok(if en {
                vec![("en".into(), 0.9), ("id".into(), 0.05)]
            } else {
                vec![("id".into(), 0.9), ("en".into(), 0.05)]
            })
        }
        fn transcribe(
            &mut self,
            a: &[f32],
            _l: Option<&str>,
            prompt: &str,
        ) -> am_media::Result<Vec<am_media::speech::Segment>> {
            let t0 = Instant::now();
            while !self.gate.load(Ordering::Relaxed) && t0.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.calls += 1;
            {
                let mut s = self.seen.lock().unwrap();
                s.calls += 1;
                s.jobs.push((a.len() as f64 / RATE, prompt.to_owned()));
            }
            if self.fail.load(Ordering::Relaxed) {
                return Err(am_media::MediaError::Speech("model broke".into()));
            }
            let peak = a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let text = self
                .fixed
                .clone()
                .unwrap_or_else(|| format!("said {}", (peak * 10.0).round() as i32));
            Ok(vec![am_media::speech::Segment {
                start: 0.0,
                end: a.len() as f64 / RATE,
                text,
                lang: None,
                no_speech_prob: 0.0,
            }])
        }
        fn unload(&mut self) {}
    }

    struct Rig {
        tap: Option<Sender<TapPiece>>,
        pass: LivePass,
        speech: Arc<Speech>,
        seen: Arc<Mutex<Seen>>,
        gate: Arc<AtomicBool>,
        fail: Arc<AtomicBool>,
        file: PathBuf,
        got: Vec<LiveOut>,
        pump_stop: Arc<AtomicBool>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.pump_stop.store(true, Ordering::Relaxed);
            let _ = std::fs::remove_dir_all(self.file.parent().unwrap());
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-live-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn rig_with(name: &str, fixed: Option<&str>, flip: bool, cfg: LiveConfig, dir_ok: bool) -> Rig {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let gate = Arc::new(AtomicBool::new(true));
        let fail = Arc::new(AtomicBool::new(false));
        let backend = Fake {
            seen: seen.clone(),
            gate: gate.clone(),
            fixed: fixed.map(str::to_owned),
            fail: fail.clone(),
            flip_language: flip,
            calls: 0,
        };
        let speech = Arc::new(Speech::spawn(
            move || backend,
            SpeechConfig {
                model: Some(PathBuf::from("m.bin")),
                ..Default::default()
            },
        ));
        let (ev_tx, ev_rx) = channel();
        let pump_stop = Arc::new(AtomicBool::new(false));
        {
            // what `MediaService::tick` does: results go to the pass by the number in the tag
            let (sp, stop) = (speech.clone(), pump_stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    for e in sp.poll() {
                        if matches!(
                            e,
                            SpeechEvent::Done { .. }
                                | SpeechEvent::Failed { .. }
                                | SpeechEvent::Cancelled { .. }
                        ) {
                            let _ = ev_tx.send(e);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
        }
        let (tap_tx, tap_rx) = channel();
        let dir = tmp(name);
        let file = if dir_ok {
            dir.join("transcript.jsonl")
        } else {
            dir.join("missing").join("transcript.jsonl")
        };
        let vad = || -> VadMaker { Box::new(|| Box::new(EnergyVad::default())) };
        let pass = LivePass::start(LiveParams {
            tap: tap_rx,
            ticket: PassTicket {
                id: 1,
                speech: speech.clone(),
                events: ev_rx,
                vad: vad(),
                model: "fake".into(),
            },
            vad_you: vad(),
            vad_others: vad(),
            language: LanguagePolicy::AutoIdEn,
            hint: "Kubernetes".into(),
            transcript: file.clone(),
            first_seq: 0,
            config: cfg,
        })
        .unwrap();
        Rig {
            tap: Some(tap_tx),
            pass,
            speech,
            seen,
            gate,
            fail,
            file,
            got: Vec::new(),
            pump_stop,
        }
    }

    fn rig(name: &str) -> Rig {
        rig_with(name, None, false, no_join(), true)
    }

    /// Pieces are fed all at once in these tests: they are not joined, so each one is one job.
    fn no_join() -> LiveConfig {
        LiveConfig {
            join_above_secs: f64::INFINITY,
            ..Default::default()
        }
    }

    impl Rig {
        /// Sends `samples` of one track as pieces of 0.5 s from `start`.
        fn feed(&self, track: Track, start: f64, samples: &[f32]) {
            let tx = self.tap.as_ref().unwrap();
            for (i, c) in samples.chunks(RATE_SPEECH as usize / 2).enumerate() {
                tx.send(TapPiece {
                    track,
                    start_secs: start + i as f64 * 0.5,
                    samples: c.to_vec(),
                })
                .unwrap();
            }
        }

        /// Polls until `done` says so, or 15 s.
        fn until(&mut self, mut done: impl FnMut(&[LiveOut]) -> bool) -> bool {
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(15) {
                self.got.extend(self.pass.poll_live());
                if done(&self.got) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        }

        fn segments(&self) -> Vec<Segment> {
            self.got
                .iter()
                .filter_map(|o| match o {
                    LiveOut::Segment(s) => Some(s.clone()),
                    _ => None,
                })
                .collect()
        }

        fn file_lines(&self) -> Vec<Segment> {
            am_core::meeting::parse_segments(
                &std::fs::read_to_string(&self.file).unwrap_or_default(),
            )
        }
    }

    /// A tone with a slow wobble, like the chunker tests' stand-in for speech.
    fn tone(secs: f64, amp: f32) -> Vec<f32> {
        (0..(secs * RATE) as usize)
            .map(|n| {
                let t = n as f32 / RATE as f32;
                (t * 2.0 * std::f32::consts::PI * 180.0).sin()
                    * amp
                    * (0.5 + 0.5 * (t * 9.0).sin()).powi(2)
            })
            .collect()
    }

    /// A tone of constant loudness (running speech with no pause and no dips).
    fn steady(secs: f64, amp: f32) -> Vec<f32> {
        (0..(secs * RATE) as usize)
            .map(|n| (n as f32 / RATE as f32 * 2.0 * std::f32::consts::PI * 180.0).sin() * amp)
            .collect()
    }

    fn quiet(secs: f64) -> Vec<f32> {
        vec![0.0; (secs * RATE) as usize]
    }

    fn cat(parts: &[Vec<f32>]) -> Vec<f32> {
        parts.concat()
    }

    // ---- F19.2a, F19.2b, F19.2c ----

    /// F19.2a/b/c: text shows up while the sound runs, each line has its time and speaker and its own
    /// language, and the lines are appended to `transcript.jsonl` with `pass: live`.
    #[test]
    fn speech_becomes_live_lines_with_time_speaker_and_language() {
        let mut r = rig_with("lines", None, true, no_join(), true);
        // others: a sentence at 1 to 4 s, another at 8 to 11 s; you: a sentence at 5 to 7.5 s
        let others = cat(&[
            quiet(1.0),
            tone(3.0, 0.5),
            quiet(4.0),
            tone(3.0, 0.35),
            quiet(2.0),
        ]);
        let you = cat(&[quiet(5.0), tone(2.5, 0.2), quiet(5.5)]);
        r.feed(Track::Others, 0.0, &others);
        r.feed(Track::You, 0.0, &you);
        let ok = r.until(|g| {
            g.iter()
                .filter(|o| matches!(o, LiveOut::Segment(_)))
                .count()
                >= 3
        });
        assert!(ok, "{:?} {:?}", r.got, r.seen.lock().unwrap().jobs);
        let segs = r.segments();
        let mut by_t: Vec<_> = segs.clone();
        by_t.sort_by(|a, b| a.t0.total_cmp(&b.t0));
        assert_eq!(by_t.len(), 3, "{segs:?}");
        assert_eq!(by_t[0].speaker, Speaker::Others);
        assert!(by_t[0].t0 > 0.5 && by_t[0].t0 < 1.2 && by_t[0].t1 > 3.8 && by_t[0].t1 < 4.6);
        assert_eq!(by_t[1].speaker, Speaker::You);
        assert!(by_t[1].t0 > 4.5 && by_t[1].t0 < 5.2, "{:?}", by_t[1]);
        assert_eq!(by_t[2].speaker, Speaker::Others);
        assert!(by_t[2].t0 > 7.5 && by_t[2].t0 < 8.2, "{:?}", by_t[2]);
        // the two Others pieces came out in their own language (the fake flips per piece)
        let langs: Vec<_> = by_t
            .iter()
            .filter(|s| s.speaker == Speaker::Others)
            .map(|s| s.lang.clone())
            .collect();
        assert_eq!(langs.len(), 2);
        assert_ne!(langs[0], langs[1], "{langs:?}");
        assert!(by_t.iter().all(|s| s.pass == Pass::Live));
        // the file has them, as live lines, in the order the engine heard them
        let lines = r.file_lines();
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|s| s.pass == Pass::Live));
        let mut seqs: Vec<u32> = segs.iter().map(|s| s.seq).collect();
        seqs.sort();
        assert_eq!(seqs, vec![0, 1, 2]);
        // the hint carried the project words and, for the second piece of a speaker, the last line
        let seen = r.seen.lock().unwrap();
        assert!(seen.jobs.iter().all(|(_, p)| p.starts_with("Kubernetes")));
        assert!(
            seen.jobs.iter().any(|(_, p)| p.contains("said 5")),
            "{:?}",
            seen.jobs
        );
        drop(seen);
        // the stats the meeting file keeps
        assert_eq!(r.pass.stats().segments, 3);
    }

    /// F19.2e: five minutes of silence on both tracks give no line and the model is never asked.
    #[test]
    fn five_minutes_of_silence_give_no_line_and_no_work() {
        let mut r = rig("silence");
        r.feed(Track::Others, 0.0, &quiet(300.0));
        r.feed(Track::You, 0.0, &quiet(300.0));
        std::thread::sleep(Duration::from_millis(300));
        r.pass.stop();
        assert!(r.until(|g| g.contains(&LiveOut::Ended)));
        assert!(r.segments().is_empty());
        assert_eq!(r.seen.lock().unwrap().calls, 0);
        assert!(r.file_lines().is_empty());
    }

    /// The echo rule: the microphone hears the PC's sound. The same words at the same time on both
    /// tracks are one line (the `others` one); a different sentence of the user is kept.
    #[test]
    fn the_echo_of_the_others_on_the_microphone_is_dropped() {
        let mut r = rig("echo");
        let said = cat(&[quiet(1.0), tone(3.0, 0.5), quiet(2.0)]);
        // the microphone hears it a little softer, but the fake says the same words for 0.5 and 0.5
        r.feed(Track::Others, 0.0, &said);
        r.feed(Track::You, 0.0, &said);
        // later the user speaks for themselves
        let mine = cat(&[quiet(8.0), tone(3.0, 0.2), quiet(2.0)]);
        r.feed(Track::You, 6.0, &mine);
        r.feed(Track::Others, 6.0, &quiet(12.0));
        assert!(r.until(|g| g
            .iter()
            .filter(|o| matches!(o, LiveOut::Segment(_)))
            .count()
            >= 2));
        std::thread::sleep(Duration::from_millis(300));
        r.got.extend(r.pass.poll_live());
        let segs = r.segments();
        let you: Vec<_> = segs.iter().filter(|s| s.speaker == Speaker::You).collect();
        let others: Vec<_> = segs
            .iter()
            .filter(|s| s.speaker == Speaker::Others)
            .collect();
        assert_eq!(others.len(), 1, "{segs:?}");
        assert_eq!(you.len(), 1, "{segs:?}");
        assert!(
            you[0].t0 > 13.0,
            "the kept line is the user's own: {:?}",
            you[0]
        );
    }

    /// A muted microphone gives no `you` lines.
    #[test]
    fn a_muted_microphone_gives_no_you_lines() {
        let mut r = rig("mute");
        r.pass.set_muted(true);
        std::thread::sleep(Duration::from_millis(50));
        r.feed(
            Track::You,
            0.0,
            &cat(&[quiet(1.0), tone(3.0, 0.4), quiet(2.0)]),
        );
        r.feed(
            Track::Others,
            0.0,
            &cat(&[quiet(1.0), tone(3.0, 0.5), quiet(2.0)]),
        );
        assert!(r.until(|g| g.iter().any(|o| matches!(o, LiveOut::Segment(_)))));
        std::thread::sleep(Duration::from_millis(300));
        r.got.extend(r.pass.poll_live());
        let segs = r.segments();
        assert!(
            segs.iter().all(|s| s.speaker == Speaker::Others),
            "{segs:?}"
        );
        assert_eq!(segs.len(), 1);
    }

    /// The same sentence three times in a row is the model stuck: the third and later are dropped.
    #[test]
    fn a_stuck_model_does_not_fill_the_transcript() {
        let mut r = rig_with("repeat", Some("Thank you."), false, no_join(), true);
        let mut track = Vec::new();
        for _ in 0..6 {
            track.extend(quiet(0.5));
            track.extend(tone(2.5, 0.5));
            track.extend(quiet(1.0));
        }
        track.extend(quiet(2.0));
        r.feed(Track::Others, 0.0, &track);
        let seen = r.seen.clone();
        assert!(r.until(|_| seen.lock().unwrap().calls >= 6));
        std::thread::sleep(Duration::from_millis(300));
        r.got.extend(r.pass.poll_live());
        assert_eq!(r.segments().len(), 2, "{:?}", r.segments());
    }

    // ---- F19.2d: falling behind ----

    /// F19.2d: with the model held busy, the pass says how far behind it is; above 120 s the oldest
    /// pieces are skipped with a visible line; later pieces are still transcribed when the model is free.
    #[test]
    fn a_busy_model_is_reported_behind_then_the_oldest_pieces_are_skipped() {
        let mut r = rig_with("behind", None, false, LiveConfig::default(), true);
        r.gate.store(false, Ordering::Relaxed);
        // 400 s of someone speaking in sentences of 3 s with 1 s pauses
        let mut track = Vec::new();
        while track.len() < 400 * RATE_SPEECH as usize {
            track.extend(tone(3.0, 0.5));
            track.extend(quiet(1.0));
        }
        // first 80 s: the note appears (60 s speech ensures >20 s remains even if job #0 joins 30 s);
        // then the rest at once: the skip
        let cut = 80 * RATE_SPEECH as usize;
        r.feed(Track::Others, 0.0, &track[..cut]);
        assert!(r.until(|g| g
            .iter()
            .any(|o| matches!(o, LiveOut::Behind { seconds } if *seconds > 20))));
        r.feed(Track::Others, 80.0, &track[cut..]);
        // the marker segment is written right after `Skipped` is told: wait for both
        assert!(
            r.until(|g| g.iter().any(|o| matches!(o, LiveOut::Skipped { .. }))
                && g.iter()
                    .any(|o| matches!(o, LiveOut::Segment(s) if s.text == SKIPPED_TEXT))),
            "{:?}",
            r.got
                .iter()
                .filter(|o| !matches!(o, LiveOut::Segment(_)))
                .count()
        );
        // it said "behind" on the way, with a number above 20
        let behind: Vec<u32> = r
            .got
            .iter()
            .filter_map(|o| match o {
                LiveOut::Behind { seconds } => Some(*seconds),
                _ => None,
            })
            .collect();
        assert!(behind.iter().any(|s| *s > 20), "{behind:?}");
        // the visible line is in the file and the panel's stream
        let marks: Vec<_> = r
            .segments()
            .into_iter()
            .filter(|s| s.text == SKIPPED_TEXT)
            .collect();
        assert!(!marks.is_empty());
        assert!(r.file_lines().iter().any(|s| s.text == SKIPPED_TEXT));
        // the waiting sound never stays above the limit
        assert!(r.speech.waiting_secs(Priority::Live) <= 120.0);
        // the model is free again: the rest is transcribed, and the pass says it has caught up
        r.gate.store(true, Ordering::Relaxed);
        let seen = r.seen.clone();
        assert!(r.until(|g| g
            .iter()
            .rev()
            .any(|o| matches!(o, LiveOut::Behind { seconds: 0 }))
            && seen.lock().unwrap().jobs.iter().any(|(len, _)| *len > 12.5)));
        let st = r.pass.stats();
        assert!(
            st.skipped_seconds > 0 && st.max_behind_seconds > 20,
            "{st:?}"
        );
        // pieces that waited were joined into longer jobs (30 s at most)
        let jobs = r.seen.lock().unwrap().jobs.clone();
        assert!(jobs.iter().any(|(len, _)| *len > 12.5), "{jobs:?}");
        assert!(jobs.iter().all(|(len, _)| *len <= 30.5), "{jobs:?}");
    }

    // ---- the cut at the cap ----

    /// Running speech is cut before 12 s and the next job gets the last line as its hint.
    #[test]
    fn a_sentence_cut_at_the_cap_carries_its_last_line_as_hint() {
        let mut r = rig_with(
            "cap",
            None,
            false,
            LiveConfig {
                repeat_run: 100,
                ..no_join()
            },
            true,
        );
        r.feed(
            Track::Others,
            0.0,
            &cat(&[quiet(0.5), steady(30.0, 0.4), quiet(2.0)]),
        );
        assert!(r.until(|g| g
            .iter()
            .filter(|o| matches!(o, LiveOut::Segment(_)))
            .count()
            >= 3));
        let jobs = r.seen.lock().unwrap().jobs.clone();
        assert!(jobs.iter().all(|(len, _)| *len <= 12.6), "{jobs:?}");
        assert!(jobs[0].1 == "Kubernetes", "{jobs:?}");
        assert!(jobs[1].1.starts_with("Kubernetes. said 4"), "{jobs:?}");
    }

    // ---- ending ----

    /// The end of the recording: waiting pieces are dropped so the final pass starts at once, nothing
    /// more is written, and the pass says it has ended.
    #[test]
    fn stop_drops_the_waiting_pieces_and_writes_nothing_more() {
        let mut r = rig("stop");
        r.gate.store(false, Ordering::Relaxed);
        let mut track = Vec::new();
        for _ in 0..10 {
            track.extend(tone(3.0, 0.5));
            track.extend(quiet(1.0));
        }
        r.feed(Track::Others, 0.0, &track);
        std::thread::sleep(Duration::from_millis(400));
        r.pass.stop();
        assert!(r.until(|g| g.contains(&LiveOut::Ended)));
        assert!(r.pass.is_ended());
        // the model is freed: the job in work finishes, the queued ones were cancelled, and still
        // nothing is written
        r.gate.store(true, Ordering::Relaxed);
        let t0 = Instant::now();
        while r.speech.waiting_secs(Priority::Live) > 0.0 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(r.speech.waiting_secs(Priority::Live), 0.0);
        std::thread::sleep(Duration::from_millis(300));
        r.got.extend(r.pass.poll_live());
        assert!(r.segments().is_empty(), "{:?}", r.segments());
        assert!(r.file_lines().is_empty());
    }

    /// The sound ending without a stop (the recorder is gone): what was said last is transcribed, then
    /// the pass ends by itself.
    #[test]
    fn when_the_sound_ends_the_last_words_are_transcribed_and_the_pass_ends() {
        let mut r = rig("close");
        r.feed(Track::Others, 0.0, &cat(&[quiet(0.5), tone(3.0, 0.5)]));
        r.tap = None; // the tap is closed
        assert!(r.until(|g| g.contains(&LiveOut::Ended)));
        assert_eq!(r.segments().len(), 1);
    }

    /// Three failed pieces in a row end the pass with a reason; one failure does not.
    #[test]
    fn failing_pieces_are_reported_and_three_in_a_row_end_the_pass() {
        let mut r = rig("fail");
        r.fail.store(true, Ordering::Relaxed);
        let mut track = Vec::new();
        for _ in 0..5 {
            track.extend(tone(3.0, 0.5));
            track.extend(quiet(1.0));
        }
        r.feed(Track::Others, 0.0, &track);
        assert!(r.until(|g| g.iter().any(|o| matches!(o, LiveOut::Stalled { .. }))));
        assert!(r
            .got
            .iter()
            .any(|o| matches!(o, LiveOut::Failed { reason } if reason.contains("model broke"))));
        assert!(r.until(|g| g.contains(&LiveOut::Ended)));
    }

    /// A transcript file that cannot be written is reported once; the lines still reach the panel.
    #[test]
    fn a_file_that_cannot_be_written_is_reported_once() {
        let mut r = rig_with(
            "nofile",
            None,
            false,
            LiveConfig {
                repeat_run: 100,
                ..no_join()
            },
            false,
        );
        let mut track = Vec::new();
        for _ in 0..3 {
            track.extend(tone(3.0, 0.5));
            track.extend(quiet(1.0));
        }
        track.extend(quiet(1.0));
        r.feed(Track::Others, 0.0, &track);
        assert!(r.until(|g| g
            .iter()
            .filter(|o| matches!(o, LiveOut::Segment(_)))
            .count()
            >= 3));
        let fails = r
            .got
            .iter()
            .filter(
                |o| matches!(o, LiveOut::Failed { reason } if reason.contains("transcript.jsonl")),
            )
            .count();
        assert_eq!(fails, 1);
    }
    /// S1: a cancelled pass writes no line and says nothing, even when `write` is reached late.
    #[test]
    fn a_cancelled_pass_writes_nothing() {
        let speech = Arc::new(Speech::spawn(
            || Fake {
                seen: Arc::default(),
                gate: Arc::new(AtomicBool::new(true)),
                fixed: None,
                fail: Arc::new(AtomicBool::new(false)),
                flip_language: false,
                calls: 0,
            },
            SpeechConfig {
                model: Some(PathBuf::from("m.bin")),
                ..Default::default()
            },
        ));
        let (_ev_tx, ev_rx) = channel();
        let (_tap_tx, tap_rx) = channel();
        let dir = tmp("cancelled");
        let file = dir.join("transcript.jsonl");
        let vad = || -> VadMaker { Box::new(|| Box::new(EnergyVad::default())) };
        let (out_tx, out_rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut runner = Runner::new(
            LiveParams {
                tap: tap_rx,
                ticket: PassTicket {
                    id: 1,
                    speech,
                    events: ev_rx,
                    vad: vad(),
                    model: "fake".into(),
                },
                vad_you: vad(),
                vad_others: vad(),
                language: LanguagePolicy::AutoIdEn,
                hint: String::new(),
                transcript: file.clone(),
                first_seq: 0,
                config: no_join(),
            },
            out_tx,
            Arc::new(AtomicBool::new(false)),
            cancel.clone(),
            Arc::new(AtomicBool::new(false)),
        );
        let raw = || RawSegment {
            start: 0.0,
            end: 1.0,
            text: "late words".into(),
            lang: None,
            no_speech_prob: 0.0,
        };
        runner.write(0, raw());
        assert!(file.exists(), "a live pass writes");
        assert!(out_rx.try_recv().is_ok());
        cancel.store(true, Ordering::Relaxed);
        runner.write(0, raw());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap().lines().count(),
            1,
            "nothing is appended after the cancel"
        );
        assert!(out_rx.try_recv().is_err(), "and nothing is sent");
        let _ = std::fs::remove_dir_all(dir);
    }
}
