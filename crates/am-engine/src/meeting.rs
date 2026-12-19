//! Meetings of one floor (milestone 10, plan-m10.md 2.2, 2.3, 2.5, 2.6; tasks M10-B06, M10-B07;
//! criteria F18.1e, F18.3a to F18.3c, F18.5a to F18.5c, F18.6a to F18.6c, F18.9a to F18.9e, F18.10b).
//!
//! `Meetings` is the state machine of the floor's recording and its final pass; the floor owns one
//! (`Floor::meetings`) and calls it from `handle`, `tick`, `open` and `close`. It never touches the
//! floor: every call gets an [`Env`] and leaves its news in an outbox ([`Out`]) that the floor sends
//! and logs. `meeting.json` is the truth; the state is written at every change, so a crash loses at
//! most the last few seconds of `seconds`.
//!
//! ```text
//! start -> recording -> finishing -> transcribing -> done            (notes: M10-B08 hooks in at `done`)
//!             |             |            |
//!             +-------------+------------+--> failed (step kept, "Transcribe again" / "Repair")
//! app killed while recording or finishing  ->  interrupted  ->  repair  ->  transcribing
//! ```
//!
//! Nothing here blocks the engine thread: the recorders are stopped and the final pass runs on helper
//! threads that this module polls.

use crate::api::*;
use crate::floor::Floor;
use crate::live::{LiveConfig, LiveOut, LiveParams, LivePass};
use crate::media::{policy, Claim, MediaHandle, Phase};
use crate::meeting_files as files;
use crate::meeting_pass::{self, PassError, PassOutput, PassParams, PassProgress};
use am_core::assist::{logdata, LiveInfo, LiveState};
use am_core::eventlog::EventKind;
use am_core::layout::MeetingLayout;
use am_core::meeting::{
    self, FailedStep, MeetingFile, MeetingState, MuteSpan, NotesState, SourceInfo, SpeechInfo,
};
use am_core::{fsutil, FloorLayout};
use am_media::audio::{AudioConfig, AudioEvent, AudioRecorder, AudioSummary};
use am_media::screen::{self, CaptureTarget};
use am_media::speech::build_hint;
use am_media::video::{self, VideoConfig, VideoEvent, VideoRecorder, VideoSummary};
use am_media::Track;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The Realtime recording that runs (what the meeting assistant needs of it).
pub(crate) struct RealtimeInfo {
    pub id: String,
    pub dir: PathBuf,
    pub title: String,
    pub started_at: String,
}

/// What one call leaves for the floor to send, log or report.
pub(crate) enum Out {
    Event(MeetingEvent),
    Log(EventKind, Value),
    /// A file could not be written (`floor.file_write`).
    Fault(String),
}

/// What a call needs from the floor, by value.
pub(crate) struct Env {
    pub floor: String,
    pub layout: FloorLayout,
    pub media: Option<MediaHandle>,
    /// The tab's name: the folder name.
    pub tab: String,
    /// Agent names, for the hint words of the speech model.
    pub agents: Vec<String>,
}

const LEVELS_EVERY: Duration = Duration::from_millis(250);
const SAVE_EVERY: Duration = Duration::from_secs(5);
/// A final pass that gets no answer from the speech worker for this long has failed.
const PASS_STALL: Duration = Duration::from_secs(15 * 60);

/// A meeting that has a step running or waiting, as the bar shows it.
#[derive(Clone)]
struct Step {
    id: String,
    title: String,
    mode: MeetingMode,
    seconds: u64,
}

impl Step {
    fn of(f: &MeetingFile) -> Self {
        Step {
            id: f.id.clone(),
            title: f.title.clone(),
            mode: f.mode,
            seconds: f.seconds,
        }
    }
}

struct Rec {
    audio: AudioRecorder,
    video: Option<VideoRecorder>,
}

struct Finished {
    audio: AudioSummary,
    video: Option<VideoSummary>,
}

struct Current {
    id: String,
    dir: PathBuf,
    file: MeetingFile,
    rec: Option<Rec>,
    fin: Option<Receiver<Finished>>,
    muted: bool,
    mute_from: f64,
    last_levels: Instant,
    last_save: Instant,
    last_check: Instant,
    told_end: bool,
    longest: u64,
    lost: [bool; 2],
}

impl Current {
    fn seconds(&self) -> u64 {
        match &self.rec {
            Some(r) => r.audio.elapsed().as_secs(),
            None => self.file.seconds,
        }
    }
}

struct LiveRun {
    pass: LivePass,
    /// Set when the recording ended: how long the live pass has been asked to leave.
    stopped: Option<Instant>,
}

/// The live pass must leave within this long after the stop; then the final pass starts anyway.
const LIVE_LEAVES: Duration = Duration::from_secs(10);
/// The assistant reads `live_news` each turn; if nobody does, the oldest are dropped.
const LIVE_NEWS_MAX: usize = 4000;

struct PassRun {
    step: Step,
    rx: Receiver<Result<PassOutput, PassError>>,
    cancel: Arc<AtomicBool>,
    progress: Arc<PassProgress>,
    started: Instant,
    ticket: u64,
    model: String,
    last_emit: Instant,
}

/// A final pass that waits for its model: still downloading, or not asked for yet.
struct Waiting {
    step: Step,
    model: String,
}

#[derive(Default)]
pub(crate) struct Meetings {
    /// The live pass of a Realtime recording (milestone 11, `live.rs`).
    live: Option<LiveRun>,
    /// What the live pass said, for the meeting assistant (`take_live_news`).
    live_news: Vec<LiveOut>,
    current: Option<Current>,
    pass: Option<PassRun>,
    waiting: Option<Waiting>,
    /// Meetings whose transcription was cut off by a close of the app: resumed one at a time.
    resume: Vec<String>,
    out: Vec<Out>,
    list_dirty: bool,
    /// Meetings whose notes are being written (M10-B08, `meeting_notes.rs`).
    pub(crate) notes: Vec<crate::meeting_notes::NotesRun>,
}

fn level(peak: f32) -> u8 {
    (peak.clamp(0.0, 1.0) * 100.0).round() as u8
}

/// The name of the chosen (or default) device for `meeting.json`; empty when the lists are not real.
fn device_name(real: bool, inputs: bool, id: &Option<String>) -> String {
    if real {
        am_media::devices::describe(inputs, id.as_deref()).unwrap_or_default()
    } else {
        String::new()
    }
}

impl Meetings {
    pub(crate) fn ev(&mut self, e: MeetingEvent) {
        self.out.push(Out::Event(e));
    }
    pub(crate) fn log(&mut self, k: EventKind, d: Value) {
        self.out.push(Out::Log(k, d));
    }
    pub(crate) fn refuse(&mut self, reason: impl Into<String>) {
        self.ev(MeetingEvent::Refused {
            reason: reason.into(),
        });
    }

    /// The news and log lines since the last call.
    pub(crate) fn drain(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    /// The recording or step that runs now: drives the bar and the tab mark (F18.9a).
    pub(crate) fn view(&self) -> Option<MeetingView> {
        if let Some(c) = &self.current {
            return Some(MeetingView {
                id: c.id.clone(),
                title: c.file.title.clone(),
                state: c.file.state,
                seconds: c.seconds(),
                mode: c.file.mode,
                muted: c.muted,
                assist: None,
            });
        }
        if self.pass.is_none() && self.waiting.is_none() {
            if let Some(n) = self.notes.first() {
                return Some(MeetingView {
                    id: n.id.clone(),
                    title: n.title.clone(),
                    state: MeetingState::WritingNotes,
                    seconds: n.seconds,
                    mode: n.mode,
                    muted: false,
                    assist: None,
                });
            }
        }
        let s = self
            .pass
            .as_ref()
            .map(|p| &p.step)
            .or(self.waiting.as_ref().map(|w| &w.step))?;
        Some(MeetingView {
            id: s.id.clone(),
            title: s.title.clone(),
            state: MeetingState::Transcribing,
            seconds: s.seconds,
            mode: s.mode,
            muted: false,
            assist: None,
        })
    }

    /// The Realtime recording that runs now, for the meeting assistant (milestone 11, `assist.rs`).
    /// `None` while nothing records, for an After finished meeting and from the stop on.
    pub(crate) fn realtime_recording(&self) -> Option<RealtimeInfo> {
        let c = self.current.as_ref()?;
        (c.rec.is_some() && c.file.assist == Assist::Realtime).then(|| RealtimeInfo {
            id: c.id.clone(),
            dir: c.dir.clone(),
            title: c.file.title.clone(),
            started_at: c.file.started_at.clone(),
        })
    }

    /// Seconds from the start of the recording that runs now (`None` when nothing records).
    pub(crate) fn live_clock(&self) -> Option<f64> {
        let rec = self.current.as_ref()?.rec.as_ref()?;
        Some(rec.audio.elapsed().as_secs_f64())
    }

    /// Change the `live` block of the meeting `id` when it is the current one (the same block the
    /// live pass fills) and save `meeting.json` when something changed.
    pub(crate) fn update_live(&mut self, id: &str, f: impl FnOnce(&mut LiveInfo)) {
        let Some(c) = self.current.as_mut().filter(|c| c.id == id) else {
            return;
        };
        let before = c.file.live.clone();
        f(c.file.live.get_or_insert_with(LiveInfo::default));
        if c.file.live != before {
            let (dir, file) = (c.dir.clone(), c.file.clone());
            self.save(&dir, &file);
        }
    }

    pub(crate) fn busy_with(&self, id: &str) -> bool {
        self.notes.iter().any(|n| n.id == id)
            || self.current.as_ref().is_some_and(|c| c.id == id)
            || self.pass.as_ref().is_some_and(|p| p.step.id == id)
            || self.waiting.as_ref().is_some_and(|w| w.step.id == id)
    }

    pub(crate) fn save(&mut self, dir: &Path, file: &MeetingFile) {
        if let Err(e) = file.write(dir) {
            self.out
                .push(Out::Fault(format!("cannot write meeting.json: {e}")));
        }
    }

    pub(crate) fn state_event(&mut self, f: &MeetingFile, muted: bool) {
        self.list_dirty = true;
        self.ev(MeetingEvent::State(MeetingView {
            id: f.id.clone(),
            title: f.title.clone(),
            state: f.state,
            seconds: f.seconds,
            mode: f.mode,
            muted,
            assist: None,
        }));
    }

    // ---- floor open and close ----------------------------------------------------------------

    /// Found at floor open (F18.9c): a meeting that says `recording` or `finishing` was cut off; one
    /// that says `transcribing` is resumed when the slot is free.
    pub(crate) fn scan(&mut self, env: &Env) {
        let dir = env.layout.meetings_dir();
        let (list, _) = meeting::list_meetings(&dir);
        for mut m in list {
            if m.is_newer() {
                continue;
            }
            let d = dir.join(&m.id);
            match m.state {
                MeetingState::Recording | MeetingState::Finishing => {
                    m.state = MeetingState::Interrupted;
                    m.failed_step = None;
                    self.save(&d, &m);
                    self.log(
                        EventKind::MeetingFailed,
                        json!({ "meeting": m.id, "step": "record", "error": "interrupted" }),
                    );
                }
                MeetingState::Transcribing => self.resume.push(m.id.clone()),
                MeetingState::WritingNotes => self.notes_cut_off(&d, m),
                _ => {}
            }
        }
    }

    /// The floor closes: a recording is stopped and saved (the next open transcribes it), a running
    /// pass is cancelled and resumes at the next open.
    pub(crate) fn close(&mut self, env: &Env) {
        if let Some(p) = &self.pass {
            p.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(mut c) = self.current.take() {
            // The recorders are stopped on a helper thread, as in `begin_finish`: ending a video
            // piece can take seconds and the engine thread serves every floor. The thread writes the
            // final meeting.json; the file is saved here first, so a thread that never runs still
            // leaves a meeting the next open transcribes.
            let rec = c.rec.take();
            let fin = c.fin.take();
            if let Some(r) = &rec {
                c.file.seconds = r.audio.elapsed().as_secs();
            }
            let dir = c.dir.clone();
            let mut file = c.file.clone();
            settle_on_close(&mut file, None);
            self.save(&dir, &file);
            self.log(
                EventKind::MeetingStop,
                json!({ "meeting": file.id, "seconds": file.seconds, "reason": "tab closed" }),
            );
            if rec.is_some() || fin.is_some() {
                let mut last = c.file.clone();
                let spawned = std::thread::Builder::new()
                    .name("am-close-recording".into())
                    .spawn(move || {
                        let f = match (rec, fin) {
                            (Some(rec), _) => {
                                let audio = rec.audio.stop();
                                let video = rec.video.map(|v| v.stop());
                                Some(Finished { audio, video })
                            }
                            (None, Some(rx)) => rx.recv_timeout(Duration::from_secs(10)).ok(),
                            (None, None) => None,
                        };
                        settle_on_close(&mut last, f);
                        // harmless: nobody is left to tell; the file saved above stays
                        let _ = last.write(&dir);
                    });
                if let Err(e) = spawned {
                    self.out.push(Out::Fault(format!(
                        "cannot stop the recording on a thread: {e}"
                    )));
                }
            }
        }
        if let Some(m) = &env.media {
            let mut g = m.lock();
            if let Some(c) = g.claimed().cloned().filter(|c| c.floor == env.floor) {
                g.release(&c.floor, &c.id);
            }
            if let Some(p) = &self.pass {
                g.end_pass(p.ticket);
            }
            if let Some(l) = &self.live {
                l.pass.cancel();
                g.end_pass(l.pass.ticket_id());
            }
        }
        self.live = None;
        self.pass = None;
        self.waiting = None;
    }

    // ---- start ---------------------------------------------------------------------------------

    /// `MeetingStart`: the checks of plan-m10.md 2.2, then the recording.
    pub(crate) fn start(
        &mut self,
        env: &Env,
        title: String,
        mode: MeetingMode,
        assist: Assist,
        source: Option<SourceRef>,
        notes: bool,
    ) {
        let Some(media) = &env.media else {
            return self.refuse("recording is not set up in this engine");
        };
        if assist == Assist::Realtime {
            let g = media.lock();
            if g.model_path(&g.settings().speech_model).is_none() {
                return self.refuse(format!(
                    "the speech model \"{}\" is not on this PC; download it in the settings, or choose After finished",
                    g.settings().speech_model
                ));
            }
        }
        let (settings, mic, loopback, real, free) = {
            let g = media.lock();
            (
                g.settings().clone(),
                g.mic_source(),
                g.loopback_source(),
                g.config().real_lists,
                g.free_bytes(env.layout.project()),
            )
        };
        // devices: the choice is opened as a test (F18.1)
        if real {
            if let Err(e) = check_devices(&settings.microphone, &settings.output_device) {
                return self.refuse(e);
            }
        }
        // the picture
        let mut target = None;
        let mut src_info = SourceInfo {
            kind: "none".into(),
            ..Default::default()
        };
        if mode == MeetingMode::Video {
            match resolve_source(source.as_ref()) {
                Ok((t, info)) => {
                    target = Some(t);
                    src_info = info;
                }
                Err(e) => return self.refuse(e),
            }
            src_info.fps = settings.fps;
        }
        // room on the disk (F18.9d)
        let height = match (settings.resolution.height(), src_info.height) {
            (Some(h), s) if s > 0 => Some(h.min(s)),
            (Some(h), _) => Some(h),
            (None, 0) => None,
            (None, s) => Some(s),
        };
        let per_hour = meeting::estimate_bytes_per_hour(mode, height, settings.quality);
        if matches!(
            meeting::check_free_space(free, per_hour),
            meeting::SpaceCheck::Refuse
        ) {
            return self.refuse(format!(
                "only {} MB are free on this drive; a recording needs at least 500 MB",
                free / (1024 * 1024)
            ));
        }
        // the one recording of the app
        let now_local = chrono::Local::now().naive_local();
        let meetings_dir = env.layout.meetings_dir();
        let id =
            meeting::unique_folder_name(&meetings_dir, &meeting::folder_name(now_local, &title));
        let claim = Claim {
            floor: env.floor.clone(),
            tab: env.tab.clone(),
            id: id.clone(),
            title: title.clone(),
            phase: Phase::Recording,
        };
        if let Err(e) = media.lock().claim(claim) {
            return self.refuse(e);
        }
        let dir = meetings_dir.join(&id);
        let started = self.begin_recording(
            env,
            media,
            &id,
            &dir,
            &title,
            mode,
            source,
            notes,
            &settings,
            mic,
            loopback,
            target,
            src_info,
            real,
            assist == Assist::Realtime,
        );
        if let Err(e) = started {
            media.lock().release(&env.floor, &id);
            // nothing was recorded: the folder goes again
            if let Err(re) = std::fs::remove_dir_all(&dir) {
                if dir.exists() {
                    self.out
                        .push(Out::Fault(format!("cannot remove {}: {re}", dir.display())));
                }
            }
            self.refuse(e);
        }
        // A Realtime meeting (milestone 11): the mark goes into `meeting.json`; the assistant is
        // started by `Floor::assist_tick` from `realtime_recording`.
        if assist == Assist::Realtime {
            if let Some(c) = self.current.as_mut().filter(|c| c.id == id) {
                c.file.assist = Assist::Realtime;
                let (d, f) = (c.dir.clone(), c.file.clone());
                self.save(&d, &f);
            }
            self.start_live(env, media, &id, &settings);
        }
    }

    /// Starts the live pass of the Realtime recording `id` (plan-m11.md 2.3). The recording does not
    /// depend on it: when it cannot start, the recording goes on and the news says why.
    fn start_live(
        &mut self,
        env: &Env,
        media: &MediaHandle,
        id: &str,
        s: &am_core::media::MediaSettings,
    ) {
        let Some(c) = self.current.as_mut().filter(|c| c.id == id) else {
            return;
        };
        let Some(tap) = c.rec.as_ref().and_then(|r| r.audio.take_tap()) else {
            return;
        };
        let transcript = MeetingLayout::at(&c.dir).transcript_jsonl();
        let (ticket, vad_you, vad_others) = {
            let mut g = media.lock();
            match g.start_pass(&s.speech_model) {
                Ok(t) => (t, g.vad_maker(), g.vad_maker()),
                Err(e) => {
                    return self.live_start_failed(e);
                }
            }
        };
        let ticket_id = ticket.id;
        let started = LivePass::start(LiveParams {
            tap,
            ticket,
            vad_you,
            vad_others,
            language: policy(s.language),
            hint: Self::hint_for(env, &s.hint_words),
            transcript,
            first_seq: 0,
            config: LiveConfig::default(),
        });
        match started {
            Ok(pass) => {
                self.live = Some(LiveRun {
                    pass,
                    stopped: None,
                });
                if let Some(c) = self.current.as_mut() {
                    c.file.live.get_or_insert_with(LiveInfo::default).state = LiveState::Running;
                }
            }
            Err(e) => {
                media.lock().end_pass(ticket_id);
                self.live_start_failed(e);
            }
        }
    }

    fn live_start_failed(&mut self, reason: String) {
        if let Some(c) = self.current.as_mut() {
            c.file.live.get_or_insert_with(LiveInfo::default).state = LiveState::Stalled;
        }
        self.live_news.push(LiveOut::Stalled { reason });
    }

    /// What the live pass said since the last call: lines, "behind", skips, failures. The meeting
    /// assistant (`assist.rs`) reads it each turn.
    #[allow(dead_code)] // read by `assist.rs` (M11-B05)
    pub(crate) fn take_live_news(&mut self) -> Vec<LiveOut> {
        std::mem::take(&mut self.live_news)
    }

    /// True while the live pass of a recording exists (it ends after the recording stops).
    #[allow(dead_code)] // read by `assist.rs` (M11-B04)
    pub(crate) fn live_running(&self) -> bool {
        self.live.is_some()
    }

    /// Polls the live pass: lines become `MeetingEvent::Segment`, "behind" a log line, the numbers go
    /// into `meeting.json` (`live`); an ended pass is let go.
    fn tick_live(&mut self, env: &Env) {
        let Some(run) = &mut self.live else { return };
        let outs = run.pass.poll_live();
        let stats = run.pass.stats();
        let ended = run.pass.is_ended();
        let ticket = run.pass.ticket_id();
        let meeting = self.current.as_ref().map(|c| c.id.clone());
        let mut stalled = false;
        for o in outs {
            match &o {
                LiveOut::Segment(seg) => self.ev(MeetingEvent::Segment(seg.view())),
                LiveOut::Behind { seconds } => {
                    if let Some(m) = &meeting {
                        self.log(EventKind::LiveBehind, logdata::behind(m, *seconds));
                    }
                }
                LiveOut::Stalled { .. } => stalled = true,
                LiveOut::Skipped { .. } | LiveOut::Failed { .. } | LiveOut::Ended => {}
            }
            self.live_news.push(o);
        }
        if self.live_news.len() > LIVE_NEWS_MAX {
            let extra = self.live_news.len() - LIVE_NEWS_MAX;
            self.live_news.drain(..extra);
        }
        if let Some(c) = self.current.as_mut() {
            let l = c.file.live.get_or_insert_with(LiveInfo::default);
            l.segments = stats.segments;
            l.max_behind_seconds = stats.max_behind_seconds;
            l.skipped_seconds = stats.skipped_seconds;
            if stalled {
                l.state = LiveState::Stalled;
            }
            if ended && l.state != LiveState::Stalled {
                l.state = LiveState::Ended;
            }
        }
        if ended {
            if let Some(m) = &env.media {
                m.lock().end_pass(ticket);
            }
            self.live = None;
        }
    }

    /// The final pass must not start while the live pass can still write (plan-m11.md 2.3: never both).
    /// True when it may.
    fn live_gone(&mut self, env: &Env) -> bool {
        let Some(run) = &mut self.live else {
            return true;
        };
        let since = *run.stopped.get_or_insert_with(Instant::now);
        if since.elapsed() < LIVE_LEAVES {
            return false;
        }
        // it does not leave: cancel it, so it writes nothing more, and go on
        run.pass.cancel();
        if let Some(m) = &env.media {
            m.lock().end_pass(run.pass.ticket_id());
        }
        self.live = None;
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_recording(
        &mut self,
        env: &Env,
        media: &MediaHandle,
        id: &str,
        dir: &Path,
        title: &str,
        mode: MeetingMode,
        source: Option<SourceRef>,
        notes: bool,
        s: &am_core::media::MediaSettings,
        mic: am_media::Source,
        loopback: am_media::Source,
        target: Option<CaptureTarget>,
        src_info: SourceInfo,
        real: bool,
        realtime: bool,
    ) -> Result<(), String> {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let layout = MeetingLayout::at(dir);
        let audio = AudioRecorder::start(AudioConfig {
            wav_path: Some(layout.audio_wav()),
            mic,
            loopback,
            video_mix: mode == MeetingMode::Video,
            // Realtime: the live pass reads both tracks in pieces of 0.5 s (`AudioTap`)
            tap: realtime,
            ..Default::default()
        })
        .map_err(|e| format!("cannot start the sound recording: {e}"))?;
        let mut video_rec = None;
        if let Some(t) = target {
            let mut vc = VideoConfig::new(t, dir.to_path_buf());
            vc.resolution = match s.resolution {
                am_core::media::VideoResolution::Source => video::Resolution::Source,
                am_core::media::VideoResolution::P1080 => video::Resolution::P1080,
                am_core::media::VideoResolution::P720 => video::Resolution::P720,
            };
            vc.quality = match s.quality {
                am_core::media::VideoQuality::Low => video::Quality::Low,
                am_core::media::VideoQuality::Normal => video::Quality::Normal,
                am_core::media::VideoQuality::High => video::Quality::High,
            };
            vc.fps = s.fps;
            vc.audio = audio.take_video_audio();
            vc.clock_offset = audio.elapsed();
            match VideoRecorder::start(vc) {
                Ok(v) => video_rec = Some(v),
                Err(e) => {
                    let _ = audio.stop();
                    return Err(format!("cannot start the screen recording: {e}"));
                }
            }
        }
        let file = MeetingFile {
            id: id.to_owned(),
            title: title.to_owned(),
            started_at: fsutil::now_iso(),
            mode,
            assist: Assist::After,
            state: MeetingState::Recording,
            source: src_info,
            devices: meeting::DevicesInfo {
                microphone: device_name(real, true, &s.microphone),
                output: device_name(real, false, &s.output_device),
            },
            speech: SpeechInfo {
                model: s.speech_model.clone(),
                language: s.language.as_str().to_owned(),
                gpu: s.use_gpu,
                ..Default::default()
            },
            notes: meeting::NotesInfo {
                wanted: notes,
                state: NotesState::None,
                ..Default::default()
            },
            ..Default::default()
        };
        self.save(dir, &file);
        if let Err(e) = crate::git::exclude_meetings(env.layout.project()) {
            self.out.push(Out::Fault(format!(
                "cannot exclude recordings from git: {e}"
            )));
        }
        {
            let mut g = media.lock();
            g.remember_source(source);
            g.mark_notice_shown();
        }
        self.log(
            EventKind::MeetingStart,
            json!({
                "meeting": id, "mode": mode, "source": file.source.name,
                "assist": "after", "notes": notes, "model": s.speech_model,
            }),
        );
        let longest = s.longest_recording_seconds;
        let now = Instant::now();
        self.state_event(&file, false);
        self.current = Some(Current {
            id: id.to_owned(),
            dir: dir.to_path_buf(),
            file,
            rec: Some(Rec {
                audio,
                video: video_rec,
            }),
            fin: None,
            muted: false,
            mute_from: 0.0,
            last_levels: now,
            last_save: now,
            last_check: now,
            told_end: false,
            longest,
            lost: [false, false],
        });
        Ok(())
    }

    // ---- while recording -----------------------------------------------------------------------

    pub(crate) fn mute(&mut self, on: bool) {
        let Some(c) = &mut self.current else { return };
        let Some(rec) = &c.rec else { return };
        if c.muted == on {
            return;
        }
        let now = rec.audio.elapsed().as_secs_f64();
        rec.audio.set_mic_muted(on);
        if let Some(l) = &self.live {
            l.pass.set_muted(on);
        }
        if on {
            c.mute_from = now;
        } else {
            c.file.mutes.push(MuteSpan {
                from: c.mute_from,
                to: now,
            });
        }
        c.muted = on;
        let (dir, file) = (c.dir.clone(), c.file.clone());
        self.save(&dir, &file);
    }

    /// `MeetingStop`.
    pub(crate) fn stop(&mut self, env: &Env) {
        if self.current.as_ref().is_some_and(|c| c.rec.is_some()) {
            self.begin_finish(env, None);
        }
    }

    /// The recorders are stopped on a helper thread: ending a video piece can take a second or two.
    /// Sound first, so the last of it reaches the video before the picture ends.
    fn begin_finish(&mut self, env: &Env, reason: Option<String>) {
        let Some(c) = &mut self.current else { return };
        let Some(rec) = c.rec.take() else { return };
        // Realtime: the waiting live pieces are dropped so the final pass starts at once
        if let Some(l) = &mut self.live {
            l.pass.stop();
            l.stopped = Some(Instant::now());
        }
        if c.muted {
            let now = rec.audio.elapsed().as_secs_f64();
            c.file.mutes.push(MuteSpan {
                from: c.mute_from,
                to: now,
            });
            c.muted = false;
        }
        c.file.seconds = rec.audio.elapsed().as_secs();
        c.file.state = MeetingState::Finishing;
        c.file.stop_reason = reason;
        let (tx, rx) = channel();
        c.fin = Some(rx);
        let spawned = std::thread::Builder::new()
            .name("am-finish-recording".into())
            .spawn(move || {
                let audio = rec.audio.stop();
                let video = rec.video.map(|v| v.stop());
                // the receiver is gone only when the floor closed
                let _ = tx.send(Finished { audio, video });
            });
        let (dir, file, muted) = (c.dir.clone(), c.file.clone(), false);
        if let Err(e) = spawned {
            self.out.push(Out::Fault(format!(
                "cannot stop the recording on a thread: {e}"
            )));
        }
        if let Some(m) = &env.media {
            m.lock().set_phase(&env.floor, &file.id, Phase::Finishing);
        }
        self.save(&dir, &file);
        self.state_event(&file, muted);
    }

    fn tick_recording(&mut self, env: &Env) {
        let Some(c) = &mut self.current else { return };
        let Some(rec) = &mut c.rec else { return };
        let mut hints: Vec<MeetingHint> = vec![];
        let mut stop: Option<String> = None;
        let mut write_failed: Option<String> = None;
        for e in rec.audio.poll_events() {
            match e {
                AudioEvent::SilentTrack { track } => hints.push(if track == Track::You {
                    MeetingHint::NoMic
                } else {
                    MeetingHint::NoSystem
                }),
                AudioEvent::DeviceLost { track } => {
                    let you = track == Track::You;
                    c.lost[usize::from(!you)] = true;
                    let real = env
                        .media
                        .as_ref()
                        .is_none_or(|m| m.lock().config().real_lists);
                    let now = device_name(real, you, &None);
                    hints.push(MeetingHint::DeviceLost {
                        you,
                        now: if now.is_empty() {
                            "the Windows default".into()
                        } else {
                            now
                        },
                    });
                }
                AudioEvent::OpenFailed { track, reason } => hints.push(MeetingHint::OpenFailed {
                    you: track == Track::You,
                    reason,
                }),
                AudioEvent::WriteFailed { reason } => write_failed = Some(reason),
                AudioEvent::Opened { track, name } => {
                    let you = track == Track::You;
                    let slot = &mut c.lost[usize::from(!you)];
                    if *slot {
                        *slot = false;
                        if !name.is_empty() {
                            hints.push(MeetingHint::DeviceLost { you, now: name });
                        }
                    }
                }
                AudioEvent::SourceEnded { .. } => {}
            }
        }
        let mut end_video: Option<String> = None;
        let mut changed = false;
        if let Some(v) = &rec.video {
            for e in v.poll_events() {
                match e {
                    VideoEvent::Started { width, height, .. } => {
                        c.file.source.width = width;
                        c.file.source.height = height;
                        changed = true;
                    }
                    VideoEvent::PieceStarted { n, .. } => {
                        c.file.video_pieces = n;
                        changed = true;
                    }
                    VideoEvent::NoPicture => {
                        end_video = Some("this window gives no picture".into())
                    }
                    VideoEvent::Closed => end_video = Some("the window was closed".into()),
                    VideoEvent::Error(e) => end_video = Some(e),
                    VideoEvent::PieceFinished { .. }
                    | VideoEvent::Stalled
                    | VideoEvent::Resumed => {}
                }
            }
        }
        if let Some(reason) = end_video {
            // the video ends; the sound goes on (F18.3c). The encoder is finished on its own thread.
            if let Some(v) = rec.video.take() {
                let spawned = std::thread::Builder::new()
                    .name("am-finish-video".into())
                    .spawn(move || {
                        let _ = v.stop();
                    });
                if spawned.is_err() {
                    // dropping the recorder ends it as well
                    rec.video = None;
                }
            }
            c.file.video_ended_early = Some(reason.clone());
            hints.push(MeetingHint::VideoStopped { reason });
            changed = true;
        }
        let secs = rec.audio.elapsed().as_secs();
        if c.last_levels.elapsed() >= LEVELS_EVERY {
            c.last_levels = Instant::now();
            let l = rec.audio.take_levels();
            self.out.push(Out::Event(MeetingEvent::Levels {
                you: level(l.you),
                others: level(l.others),
            }));
        }
        let check_every = env
            .media
            .as_ref()
            .map(|m| m.lock().config().check_every)
            .unwrap_or(Duration::from_secs(30));
        if c.last_check.elapsed() >= check_every {
            c.last_check = Instant::now();
            let free = env
                .media
                .as_ref()
                .map(|m| m.lock().free_bytes(&c.dir))
                .unwrap_or(u64::MAX);
            if let Some(why) = meeting::must_stop(free, secs, c.longest) {
                stop = Some(why.to_owned());
            } else {
                if free < 2 * 1024 * 1024 * 1024 {
                    hints.push(MeetingHint::DiskLow { free_bytes: free });
                }
                let left = c.longest.saturating_sub(secs);
                if left <= 300 && !c.told_end {
                    c.told_end = true;
                    hints.push(MeetingHint::EndsIn {
                        minutes: (left as u32).div_ceil(60),
                    });
                }
            }
        }
        if changed || c.last_save.elapsed() >= SAVE_EVERY {
            c.last_save = Instant::now();
            c.file.seconds = secs;
            let (dir, file) = (c.dir.clone(), c.file.clone());
            self.save(&dir, &file);
        }
        for h in hints {
            self.ev(MeetingEvent::Hint(h));
        }
        if let Some(reason) = write_failed {
            self.stop_failed(env, reason);
        } else if let Some(why) = stop {
            self.begin_finish(env, Some(why));
        }
    }

    /// The sound file cannot be written (disk full or gone): what is on disk is kept, the recording
    /// ends and the meeting is `failed` at the record step.
    fn stop_failed(&mut self, env: &Env, reason: String) {
        self.begin_finish(
            env,
            Some(format!("the sound file could not be written: {reason}")),
        );
    }

    fn tick_finishing(&mut self, env: &Env) {
        if !self.live_gone(env) {
            return;
        }
        let Some(c) = &mut self.current else { return };
        let Some(rx) = &c.fin else { return };
        let fin = match rx.try_recv() {
            Ok(f) => f,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Finished {
                audio: AudioSummary {
                    wav_path: None,
                    seconds: c.file.seconds as f64,
                    gaps: vec![],
                    mutes: vec![],
                    dropped: [0, 0],
                    write_error: Some("the recording thread stopped unexpectedly".into()),
                },
                video: None,
            },
        };
        let mut c = self.current.take().expect("current");
        self.apply_finished(&mut c, fin);
        let (dir, file) = (c.dir.clone(), c.file.clone());
        self.save(&dir, &file);
        self.log(
            EventKind::MeetingStop,
            json!({
                "meeting": file.id, "seconds": file.seconds, "mode": file.mode,
                "reason": file.stop_reason, "videoPieces": file.video_pieces,
            }),
        );
        if let Some(why) = file
            .error
            .clone()
            .filter(|_| file.state == MeetingState::Failed)
        {
            if let Some(m) = &env.media {
                m.lock().release(&env.floor, &file.id);
            }
            self.log(
                EventKind::MeetingFailed,
                json!({ "meeting": file.id, "step": "record", "error": why }),
            );
            self.state_event(&file, false);
            return;
        }
        self.state_event(&file, false);
        self.begin_transcribe(env, &file.id, None, true);
    }

    /// Copies what the recorders reported into `meeting.json`.
    fn apply_finished(&mut self, c: &mut Current, f: Finished) {
        apply_finished_file(&mut c.file, f);
    }

    // ---- the final pass (B07) -------------------------------------------------------------------

    /// Starts the final pass of a meeting: after a recording (`from_recording`, the slot is held
    /// already), from `MeetingTranscribe`, from a repair or when a cut-off pass resumes.
    pub(crate) fn begin_transcribe(
        &mut self,
        env: &Env,
        id: &str,
        model: Option<String>,
        from_recording: bool,
    ) {
        let Some(media) = &env.media else { return };
        if !files::valid_id(id) {
            return self.refuse("not a meeting");
        }
        let dir = env.layout.meeting_dir(id);
        let mut file = match MeetingFile::read(&dir) {
            Ok(f) => f,
            Err(e) => return self.refuse(format!("cannot read this meeting: {e}")),
        };
        if file.is_newer() {
            return self.refuse("this meeting was made by a newer version and is not changed");
        }
        let layout = MeetingLayout::at(&dir);
        if !layout.audio_wav().exists() {
            if from_recording {
                media.lock().release(&env.floor, id);
            }
            return self.refuse("the recording was deleted; there is nothing to transcribe");
        }
        let settings = {
            let mut g = media.lock();
            if from_recording {
                g.set_phase(&env.floor, id, Phase::Transcribing);
            } else if let Err(e) = g.claim(Claim {
                floor: env.floor.clone(),
                tab: env.tab.clone(),
                id: id.to_owned(),
                title: file.title.clone(),
                phase: Phase::Transcribing,
            }) {
                drop(g);
                return self.refuse(e);
            }
            g.settings().clone()
        };
        let model_name = model.unwrap_or_else(|| settings.speech_model.clone());
        file.state = MeetingState::Transcribing;
        file.failed_step = None;
        file.error = None;
        file.speech = SpeechInfo {
            model: model_name.clone(),
            language: settings.language.as_str().to_owned(),
            gpu: settings.use_gpu,
            seconds: 0,
            dropped: 0,
        };
        self.save(&dir, &file);
        self.state_event(&file, false);
        let step = Step::of(&file);
        self.start_pass(env, step, model_name);
    }

    /// The hint words of the speech model: the user's, then the folder name, the agent names and the
    /// titles of open cards (plan-m10.md 2.6).
    fn hint_for(env: &Env, user: &[String]) -> String {
        let mut auto: Vec<String> = vec![env.tab.clone()];
        auto.extend(env.agents.iter().cloned());
        if let Ok(b) = am_core::board::Board::load(&env.layout) {
            auto.extend(
                b.cards
                    .iter()
                    .filter(|c| c.status != am_core::board::Status::Done)
                    .map(|c| c.title.clone()),
            );
        }
        build_hint(user, &auto)
    }

    fn start_pass(&mut self, env: &Env, step: Step, model: String) {
        let Some(media) = &env.media else { return };
        let (ticket, settings) = {
            let mut g = media.lock();
            (g.start_pass(&model), g.settings().clone())
        };
        let ticket = match ticket {
            Ok(t) => t,
            Err(_) => {
                // the model is not on disk: the pass waits for the download or a chosen file
                self.waiting = Some(Waiting { step, model });
                return;
            }
        };
        self.waiting = None;
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(PassProgress::default());
        let ticket_id = ticket.id;
        let params = PassParams {
            wav: MeetingLayout::at(env.layout.meeting_dir(&step.id)).audio_wav(),
            ticket,
            language: policy(settings.language),
            hint: Self::hint_for(env, &settings.hint_words),
            cancel: cancel.clone(),
            progress: progress.clone(),
            window: 3,
            stall: PASS_STALL,
        };
        let spawned = std::thread::Builder::new()
            .name("am-final-pass".into())
            .spawn(move || {
                // the receiver is gone only when the floor closed
                let _ = tx.send(meeting_pass::run(params));
            });
        if let Err(e) = spawned {
            media.lock().end_pass(ticket_id);
            return self.fail_step(
                env,
                &step.id,
                FailedStep::Transcribe,
                format!("cannot start the transcription: {e}"),
            );
        }
        self.pass = Some(PassRun {
            step,
            rx,
            cancel,
            progress,
            started: Instant::now(),
            ticket: ticket_id,
            model,
            last_emit: Instant::now() - Duration::from_secs(1),
        });
    }

    fn tick_pass(&mut self, env: &Env) {
        // a waiting pass starts when its model is whole
        if let Some(w) = &self.waiting {
            let ready = env
                .media
                .as_ref()
                .is_some_and(|m| m.lock().model_path(&w.model).is_some());
            if ready {
                let w = self.waiting.take().expect("waiting");
                self.start_pass(env, w.step, w.model);
            }
        }
        let Some(p) = &mut self.pass else { return };
        let res = match p.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => {
                if p.last_emit.elapsed() >= Duration::from_millis(500) {
                    p.last_emit = Instant::now();
                    let (percent, seconds_left) = p.progress.percent(p.started.elapsed());
                    self.ev(MeetingEvent::Progress {
                        percent,
                        seconds_left,
                    });
                }
                return;
            }
            Err(TryRecvError::Disconnected) => Err(PassError::Failed(
                "the transcription stopped unexpectedly".into(),
            )),
        };
        let p = self.pass.take().expect("pass");
        if let Some(m) = &env.media {
            m.lock().end_pass(p.ticket);
        }
        let id = p.step.id.clone();
        match res {
            Ok(out) => self.finish_pass(env, &p, out),
            Err(PassError::Cancelled) => self.fail_step(
                env,
                &id,
                FailedStep::Transcribe,
                "stopped; nothing was kept".into(),
            ),
            Err(PassError::Failed(e)) => self.fail_step(env, &id, FailedStep::Transcribe, e),
        }
    }

    /// The segments are final: the files are written in one step and the meeting is done (the notes
    /// step of M10-B08 hooks in here, after `transcript.md` exists).
    fn finish_pass(&mut self, env: &Env, p: &PassRun, out: PassOutput) {
        let id = p.step.id.clone();
        let dir = env.layout.meeting_dir(&id);
        let mut file = match MeetingFile::read(&dir) {
            Ok(f) => f,
            Err(e) => {
                return self.fail_step(
                    env,
                    &id,
                    FailedStep::Transcribe,
                    format!("cannot read meeting.json: {e}"),
                )
            }
        };
        let (settings, gpu) = env
            .media
            .as_ref()
            .map(|m| {
                let g = m.lock();
                (g.settings().clone(), g.gpu_in_use())
            })
            .unwrap_or_default();
        file.speech = SpeechInfo {
            model: p.model.clone(),
            language: settings.language.as_str().to_owned(),
            gpu: gpu.unwrap_or(settings.use_gpu),
            seconds: p.started.elapsed().as_secs(),
            dropped: out.dropped.total(),
        };
        file.state = MeetingState::Done;
        file.failed_step = None;
        file.error = None;
        let write_notes = file.notes.wanted && !out.segments.is_empty();
        if let Err(e) = files::write_transcript(&dir, &file, &out.segments) {
            return self.fail_step(
                env,
                &id,
                FailedStep::Transcribe,
                format!("cannot write the transcript: {e}"),
            );
        }
        self.save(&dir, &file);
        let words: usize = out
            .segments
            .iter()
            .map(|s| meeting::word_count(&s.text))
            .sum();
        self.log(
            EventKind::MeetingTranscribed,
            json!({
                "meeting": id, "segments": out.segments.len(), "words": words,
                "seconds": file.speech.seconds, "model": file.speech.model,
                "language": file.speech.language, "gpu": file.speech.gpu,
                "dropped": file.speech.dropped,
            }),
        );
        if let Some(m) = &env.media {
            m.lock().release(&env.floor, &id);
        }
        // M10-B08: the notes step follows the transcript when it was asked for.
        if write_notes {
            self.begin_notes(&dir, &mut file);
        }
        self.state_event(&file, false);
    }

    fn fail_step(&mut self, env: &Env, id: &str, step: FailedStep, reason: String) {
        if let Some(m) = &env.media {
            m.lock().release(&env.floor, id);
        }
        let dir = env.layout.meeting_dir(id);
        let Ok(mut file) = MeetingFile::read(&dir) else {
            return self.refuse(reason);
        };
        file.state = MeetingState::Failed;
        file.failed_step = Some(step);
        file.error = Some(reason.clone());
        self.save(&dir, &file);
        self.log(
            EventKind::MeetingFailed,
            json!({
                "meeting": id,
                "step": match step { FailedStep::Record => "record", FailedStep::Transcribe => "transcribe", FailedStep::Notes => "notes" },
                "error": reason,
            }),
        );
        self.state_event(&file, false);
    }

    /// `MeetingStopStep`: "Stop transcribing" leaves the meeting `failed` at the transcribe step with
    /// what was done discarded (plan-m10.md 2.6).
    pub(crate) fn stop_step(&mut self, env: &Env, id: &str) {
        if let Some(p) = self.pass.as_ref().filter(|p| p.step.id == id) {
            p.cancel.store(true, Ordering::Relaxed);
        } else if self.waiting.as_ref().is_some_and(|w| w.step.id == id) {
            self.waiting = None;
            self.fail_step(
                env,
                id,
                FailedStep::Transcribe,
                "stopped by the user".into(),
            );
        }
    }

    /// Cut-off transcriptions of an earlier run start again, one at a time, when the slot is free.
    fn tick_resume(&mut self, env: &Env) {
        if self.resume.is_empty()
            || self.current.is_some()
            || self.pass.is_some()
            || self.waiting.is_some()
        {
            return;
        }
        let Some(m) = &env.media else { return };
        if m.lock().claimed().is_some() {
            return;
        }
        let id = self.resume.remove(0);
        self.begin_transcribe(env, &id, None, false);
    }

    // ---- repair, delete, list, open ---------------------------------------------------------------

    /// `MeetingRepair`: the cut-off recording is made playable and transcribed (F18.9c).
    pub(crate) fn repair(&mut self, env: &Env, id: &str) {
        if !files::valid_id(id) || self.busy_with(id) {
            return self.refuse("this meeting cannot be repaired now");
        }
        let dir = env.layout.meeting_dir(id);
        let Ok(mut file) = MeetingFile::read(&dir) else {
            return self.refuse("cannot read this meeting");
        };
        if file.state != MeetingState::Interrupted {
            return self.refuse("only a recording that was cut off can be repaired");
        }
        match files::repair(&dir) {
            Ok(r) => {
                file.seconds = r.seconds.round() as u64;
                file.ended_at = Some(fsutil::now_iso());
                file.video_pieces = r.pieces;
                if r.unfinished.is_some() {
                    file.video_ended_early
                        .get_or_insert_with(|| "the last video piece was not finished".into());
                }
                file.state = MeetingState::Transcribing;
                self.save(&dir, &file);
                self.begin_transcribe(env, id, None, false);
            }
            Err(e) => self.refuse(e),
        }
    }

    pub(crate) fn delete(&mut self, env: &Env, id: &str, what: DeleteWhat) {
        if !files::valid_id(id) {
            return self.refuse("not a meeting");
        }
        if self.busy_with(id) {
            return self
                .refuse("this meeting is recording or being worked on; delete it after it ends");
        }
        let dir = env.layout.meeting_dir(id);
        if !dir.is_dir() {
            return self.refuse("this meeting is not there any more");
        }
        let r = match what {
            DeleteWhat::Recording => files::delete_recording(&dir).map(|_| ()),
            DeleteWhat::All => std::fs::remove_dir_all(&dir)
                .map_err(|e| format!("cannot delete {}: {e}", dir.display())),
        };
        match r {
            Ok(()) => self.list_dirty = true,
            Err(e) => self.refuse(e),
        }
    }

    pub(crate) fn list(&mut self, env: &Env) {
        let dir = env.layout.meetings_dir();
        let (list, _) = meeting::list_meetings(&dir);
        self.ev(MeetingEvent::List(
            list.iter()
                .map(|m| files::row(&dir.join(&m.id), m))
                .collect(),
        ));
    }

    pub(crate) fn open(&mut self, env: &Env, id: &str, from: usize) {
        if !files::valid_id(id) {
            return self.refuse("not a meeting");
        }
        match files::detail(&env.layout.meeting_dir(id), id, from) {
            Ok(mut d) => {
                if let Some(w) = self.waiting.as_ref().filter(|w| w.step.id == id) {
                    d.wait = Some(MeetingWait::Model {
                        percent: env
                            .media
                            .as_ref()
                            .and_then(|m| m.lock().downloading(&w.model)),
                        name: w.model.clone(),
                    });
                }
                if let Some(n) = self.notes.iter().find(|n| n.id == id) {
                    d.wait = n.wait.clone().map(|reason| MeetingWait::Paused { reason });
                    if let Some(t) = n.started {
                        let secs = t.elapsed().as_secs();
                        d.notes_seconds = secs;
                        d.file.notes.seconds = secs;
                    }
                }
                if let Some(p) = self.pass.as_ref().filter(|p| p.step.id == id) {
                    d.progress = Some(p.progress.percent(p.started.elapsed()));
                }
                self.ev(MeetingEvent::Detail(Box::new(d)));
            }
            Err(e) => self.refuse(format!("cannot open this meeting: {e}")),
        }
    }

    /// One engine turn.
    pub(crate) fn tick(&mut self, env: &Env) {
        self.tick_live(env);
        if self.current.as_ref().is_some_and(|c| c.rec.is_some()) {
            self.tick_recording(env);
        } else if self.current.as_ref().is_some_and(|c| c.fin.is_some()) {
            self.tick_finishing(env);
        }
        self.tick_pass(env);
        self.tick_resume(env);
        if std::mem::take(&mut self.list_dirty) {
            self.list(env);
        }
    }
}

/// The microphone and the output must exist (the choice of the settings, or any device).
fn check_devices(mic: &Option<String>, out: &Option<String>) -> Result<(), String> {
    let ins = am_media::devices::list_inputs().map_err(|e| e.to_string())?;
    if ins.is_empty() {
        return Err("no microphone was found".into());
    }
    if let Some(id) = mic {
        if !ins.iter().any(|d| &d.id == id) {
            return Err("the microphone chosen in the settings is not connected".into());
        }
    }
    let outs = am_media::devices::list_outputs().map_err(|e| e.to_string())?;
    if outs.is_empty() {
        return Err("no audio output was found to record the sound of this PC".into());
    }
    if let Some(id) = out {
        if !outs.iter().any(|d| &d.id == id) {
            return Err("the audio output chosen in the settings is not connected".into());
        }
    }
    Ok(())
}

/// The screen or window the user chose, as a capture target and the `meeting.json` source.
fn resolve_source(src: Option<&SourceRef>) -> Result<(CaptureTarget, SourceInfo), String> {
    let Some(src) = src else {
        return Err("choose a screen or a window to record".into());
    };
    match src.kind.as_str() {
        "screen" | "display" => {
            let d = screen::list_displays().map_err(|e| e.to_string())?;
            let hit = d
                .iter()
                .find(|d| d.name == src.name)
                .ok_or("the chosen screen is not there any more")?;
            Ok((
                CaptureTarget::Display(hit.index),
                SourceInfo {
                    kind: "screen".into(),
                    name: hit.name.clone(),
                    width: hit.width,
                    height: hit.height,
                    fps: 0,
                },
            ))
        }
        "window" => {
            let w = screen::list_windows().map_err(|e| e.to_string())?;
            let hit = w
                .iter()
                .find(|w| {
                    w.title == src.name && src.program.as_ref().is_none_or(|p| p == &w.process)
                })
                .or_else(|| w.iter().find(|w| w.title.contains(&src.name)))
                .ok_or("the chosen window is not open any more")?;
            Ok((
                CaptureTarget::Window(hit.id),
                SourceInfo {
                    kind: "window".into(),
                    name: hit.title.clone(),
                    width: hit.width.max(0) as u32,
                    height: hit.height.max(0) as u32,
                    fps: 0,
                },
            ))
        }
        other => Err(format!("\"{other}\" is not a screen or a window")),
    }
}

// ---- the floor's side ---------------------------------------------------------------------------

impl Floor {
    pub(crate) fn meeting_env(&self) -> Env {
        Env {
            floor: self.floor_id.clone(),
            layout: self.layout.clone(),
            media: self.cfg.media.clone(),
            tab: self
                .layout
                .project()
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.layout.project().display().to_string()),
            agents: self
                .registry
                .agents
                .iter()
                .map(|a| a.name.clone())
                .collect(),
        }
    }

    /// Sends the news of the meetings and writes their log lines.
    pub(crate) fn meeting_flush(&mut self) {
        for o in self.meetings.drain() {
            match o {
                Out::Event(e) => self.emit(EngineEvent::Meeting(e)),
                Out::Log(k, d) => self.log(k, None, d),
                Out::Fault(t) => self.fault("floor.file_write", None, t),
            }
        }
    }

    /// Meeting commands, and the app wide media commands that arrive through this floor.
    pub(crate) fn meeting_command(&mut self, cmd: EngineCommand) {
        match cmd {
            EngineCommand::MeetingNotes { id } => return self.notes_command(id),
            EngineCommand::MeetingCreateCard { id, index } => {
                return self.notes_create_card(id, index)
            }
            EngineCommand::MeetingStopStep { id } if self.notes_stop(&id) => return,
            _ => {}
        }
        let env = self.meeting_env();
        let mut m = std::mem::take(&mut self.meetings);
        match cmd {
            EngineCommand::MeetingStart {
                title,
                mode,
                assist,
                source,
                notes,
                assistant,
            } => {
                // read by `Floor::assist_begin` when the Realtime recording shows (and dropped
                // when the start was refused)
                self.assist.start_choice = assistant;
                m.start(&env, title, mode, assist, source, notes);
                if m.realtime_recording().is_none() {
                    self.assist.start_choice = None;
                }
            }
            EngineCommand::MeetingStop => m.stop(&env),
            EngineCommand::MeetingMute { on } => m.mute(on),
            EngineCommand::MeetingList => m.list(&env),
            EngineCommand::MeetingOpen { id } => m.open(&env, &id, 0),
            EngineCommand::MeetingMore { id, from } => m.open(&env, &id, from),
            EngineCommand::MeetingTranscribe { id, model } => {
                if m.busy_with(&id) {
                    m.refuse("this meeting is recording or being worked on");
                } else {
                    m.begin_transcribe(&env, &id, model, false)
                }
            }
            EngineCommand::MeetingStopStep { id } => m.stop_step(&env, &id),
            EngineCommand::MeetingRepair { id } => m.repair(&env, &id),
            EngineCommand::MeetingDelete { id, what } => m.delete(&env, &id, what),
            other => {
                self.meetings = m;
                return self.media_command(other);
            }
        }
        self.meetings = m;
        self.meeting_flush();
    }

    fn media_command(&mut self, cmd: EngineCommand) {
        let Some(media) = self.cfg.media.clone() else {
            if matches!(cmd, EngineCommand::VoiceStart { .. }) {
                return self.emit(EngineEvent::Voice(VoiceEvent::Failed {
                    reason: "recording is not set up in this engine".into(),
                }));
            }
            return self.emit(EngineEvent::Meeting(MeetingEvent::Refused {
                reason: "recording is not set up in this engine".into(),
            }));
        };
        let floor = self.floor_id.clone();
        {
            let mut g = media.lock();
            match cmd {
                EngineCommand::MediaSources => g.refresh(self.layout.project()),
                EngineCommand::MediaSet(s) => g.set_settings(*s),
                EngineCommand::ModelDownload { name } => g.model_download(&floor, &name),
                EngineCommand::ModelCancel => g.model_cancel(),
                EngineCommand::ModelDelete { name } => g.model_delete(&floor, &name),
                EngineCommand::ModelUseFile { path } => g.model_use_file(&floor, &path),
                EngineCommand::MediaTest { on } => g.test_set(on),
                EngineCommand::VoiceStart { target } => g.voice_start(&floor, target),
                EngineCommand::VoiceStop => g.voice_stop(),
                EngineCommand::VoiceCancel => g.voice_cancel(),
                _ => {}
            }
        }
    }

    /// Floor open: cut-off recordings are found.
    pub(crate) fn meetings_open(&mut self) {
        let env = self.meeting_env();
        self.meetings.scan(&env);
        self.meeting_flush();
    }

    pub(crate) fn meetings_tick(&mut self) {
        let env = self.meeting_env();
        let mut m = std::mem::take(&mut self.meetings);
        m.tick(&env);
        self.meetings = m;
        self.meeting_flush();
        self.notes_tick();
    }

    pub(crate) fn meetings_close(&mut self) {
        let env = self.meeting_env();
        let mut m = std::mem::take(&mut self.meetings);
        m.close(&env);
        self.meetings = m;
        self.meeting_flush();
    }
}

/// Copies what the recorders reported into `meeting.json`.
fn apply_finished_file(file: &mut MeetingFile, f: Finished) {
    file.ended_at = Some(fsutil::now_iso());
    file.seconds = f.audio.seconds.round() as u64;
    file.mutes = f
        .audio
        .mutes
        .iter()
        .map(|m| MuteSpan {
            from: m.start_secs,
            to: m.end_secs,
        })
        .collect();
    file.device_gaps = f
        .audio
        .gaps
        .iter()
        .map(|g| MuteSpan {
            from: g.start_secs,
            to: g.end_secs,
        })
        .collect();
    if let Some(v) = f.video {
        file.video_pieces = file.video_pieces.max(v.pieces.len() as u32);
        if let Some(e) = v.error {
            file.video_ended_early.get_or_insert(e);
        }
    }
    if let Some(e) = f.audio.write_error {
        file.state = MeetingState::Failed;
        file.failed_step = Some(FailedStep::Record);
        file.error = Some(e);
    } else if file.state == MeetingState::Finishing {
        file.state = MeetingState::Transcribing;
    }
}

/// What a closed tab leaves in `meeting.json`: what the recorders reported (when they did), and a
/// recording that was still going or finishing is left for the next open to transcribe.
fn settle_on_close(file: &mut MeetingFile, f: Option<Finished>) {
    if let Some(f) = f {
        apply_finished_file(file, f);
    }
    if file.state == MeetingState::Finishing || file.state == MeetingState::Recording {
        file.state = MeetingState::Transcribing;
    }
}

#[cfg(test)]
mod close_tests {
    use super::*;

    fn summary(seconds: f64, write_error: Option<&str>) -> Finished {
        Finished {
            audio: AudioSummary {
                wav_path: None,
                seconds,
                gaps: vec![],
                mutes: vec![],
                dropped: [0, 0],
                write_error: write_error.map(str::to_owned),
            },
            video: None,
        }
    }

    #[test]
    fn a_closed_tab_leaves_a_recording_to_transcribe() {
        let mut f = MeetingFile {
            state: MeetingState::Recording,
            ..Default::default()
        };
        settle_on_close(&mut f, None);
        assert_eq!(f.state, MeetingState::Transcribing);
        let mut g = MeetingFile {
            state: MeetingState::Finishing,
            ..Default::default()
        };
        settle_on_close(&mut g, Some(summary(61.4, None)));
        assert_eq!((g.state, g.seconds), (MeetingState::Transcribing, 61));
        assert!(g.ended_at.is_some());
    }

    #[test]
    fn a_write_error_at_close_fails_the_record_step() {
        let mut f = MeetingFile {
            state: MeetingState::Recording,
            ..Default::default()
        };
        settle_on_close(&mut f, Some(summary(5.0, Some("disk full"))));
        assert_eq!(f.state, MeetingState::Failed);
        assert_eq!(f.error.as_deref(), Some("disk full"));
    }
}
