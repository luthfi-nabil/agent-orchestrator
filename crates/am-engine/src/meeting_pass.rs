//! The final pass of a meeting (milestone 10, plan-m10.md 2.6; task M10-B07; criteria F18.4g,
//! F18.6a to F18.6c): both tracks of `audio.wav` are cut at silences, every piece goes through the
//! speech worker, echo duplicates are dropped and the two tracks are merged by time.
//!
//! [`run`] is a plain function for a helper thread (the engine thread never waits for it). It reads
//! `audio.wav` in blocks and by piece, so a long meeting is never in memory as a whole, keeps a few
//! pieces in the worker's queue so the graphics card does not wait, and reports progress through
//! atomics. A cancel flag ends it at the next piece. Its result is the finished segment list; the
//! caller writes the files in one step.

use crate::media::PassTicket;
use am_core::meeting::{Pass, Segment, Speaker};
use am_media::chunker::{Chunker, Piece};
use am_media::cleanup::{self, CleanStats};
use am_media::speech::{Job, LanguagePolicy, Priority, Segment as RawSegment, SpeechEvent};
use am_media::wav::WavBlocks;
use am_media::RATE_SPEECH;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A `you` segment that overlaps an `others` segment and shares this much of its words is an echo of
/// the speakers (plan-m10.md 2.4).
pub const ECHO_SHARE: f64 = 0.8;
/// A sentence said this many times in a row is the model stuck (plan-m10.md 2.6).
pub const REPEAT_RUN: usize = 3;
/// How much of a track is cut at once: 10 minutes.
const BLOCK_FRAMES: u64 = RATE_SPEECH as u64 * 600;

/// Seconds of speech found and seconds done, for the percent and the time left.
#[derive(Default)]
pub struct PassProgress {
    pub total_ms: AtomicU64,
    pub done_ms: AtomicU64,
}

impl PassProgress {
    /// Percent and estimated seconds left, given how long the pass has run.
    pub fn percent(&self, elapsed: Duration) -> (u8, Option<u64>) {
        let total = self.total_ms.load(Ordering::Relaxed);
        let done = self.done_ms.load(Ordering::Relaxed);
        if total == 0 {
            return (0, None);
        }
        let pct = ((done.min(total) as u128 * 100) / total as u128) as u8;
        let left = (done > 0).then(|| {
            let per_ms = elapsed.as_secs_f64() / done as f64;
            (per_ms * (total - done.min(total)) as f64).round() as u64
        });
        (pct, left)
    }
}

pub struct PassParams {
    pub wav: PathBuf,
    pub ticket: PassTicket,
    pub language: LanguagePolicy,
    pub hint: String,
    pub cancel: Arc<AtomicBool>,
    pub progress: Arc<PassProgress>,
    /// Pieces kept in the worker's queue (3 in production).
    pub window: usize,
    /// No answer from the worker for this long is a failure.
    pub stall: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PassOutput {
    /// Merged, in time order, `seq` from 0.
    pub segments: Vec<Segment>,
    /// What the clean-up rules dropped (counted, never hidden silently).
    pub dropped: CleanStats,
    pub pieces: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassError {
    Cancelled,
    Failed(String),
}

fn fail<E: std::fmt::Display>(e: E) -> PassError {
    PassError::Failed(e.to_string())
}

/// Cuts both tracks at silences: (track index, piece), sorted by start.
fn cut(
    wav: &mut WavBlocks,
    chunker: &mut Chunker,
    cancel: &AtomicBool,
) -> Result<Vec<(usize, Piece)>, PassError> {
    let frames = wav.frames();
    let mut pieces: Vec<(usize, Piece)> = vec![];
    let mut pos = 0u64;
    while pos < frames {
        if cancel.load(Ordering::Relaxed) {
            return Err(PassError::Cancelled);
        }
        let block = wav.read(pos, BLOCK_FRAMES).map_err(fail)?;
        for (track, samples) in block.iter().enumerate().take(2) {
            for p in chunker.cut(samples).map_err(fail)? {
                pieces.push((
                    track,
                    Piece {
                        start: pos as usize + p.start,
                        end: pos as usize + p.end,
                    },
                ));
            }
        }
        pos += BLOCK_FRAMES;
    }
    pieces.sort_by_key(|(t, p)| (p.start, *t));
    Ok(pieces)
}

pub fn run(p: PassParams) -> Result<PassOutput, PassError> {
    let PassParams {
        wav,
        ticket,
        language,
        hint,
        cancel,
        progress,
        window,
        stall,
    } = p;
    let mut blocks = WavBlocks::open(&wav).map_err(fail)?;
    if blocks.rate() != RATE_SPEECH || blocks.channels() != 2 {
        return Err(PassError::Failed(
            "audio.wav is not 16 kHz stereo sound".into(),
        ));
    }
    let pass_id = ticket.id;
    let speech = ticket.speech.clone();
    let mut chunker = Chunker::new((ticket.vad)());
    let pieces = cut(&mut blocks, &mut chunker, &cancel)?;
    let total_ms: u64 = pieces
        .iter()
        .map(|(_, p)| (p.len_secs() * 1000.0) as u64)
        .sum();
    progress.total_ms.store(total_ms, Ordering::Relaxed);
    progress.done_ms.store(0, Ordering::Relaxed);

    let mut per_track: [Vec<RawSegment>; 2] = [vec![], vec![]];
    let mut stats = CleanStats::default();
    let mut next = 0usize;
    let mut inflight = 0usize;
    let mut last_event = Instant::now();
    let window = window.max(1);
    let abort = |e: PassError| {
        speech.cancel_priority(Priority::Final);
        e
    };
    while next < pieces.len() || inflight > 0 {
        if cancel.load(Ordering::Relaxed) {
            return Err(abort(PassError::Cancelled));
        }
        while next < pieces.len() && inflight < window {
            let (track, piece) = pieces[next];
            let block = blocks
                .read(piece.start as u64, (piece.end - piece.start) as u64)
                .map_err(|e| abort(fail(e)))?;
            speech.submit(Job {
                priority: Priority::Final,
                audio: block.into_iter().nth(track).unwrap_or_default(),
                offset_secs: piece.start_secs(),
                language,
                hint: hint.clone(),
                tag: (pass_id << 32) | next as u64,
            });
            inflight += 1;
            next += 1;
        }
        match ticket.events.recv_timeout(Duration::from_millis(200)) {
            Ok(SpeechEvent::Done {
                tag,
                segments,
                dropped,
                ..
            }) => {
                let idx = (tag & 0xffff_ffff) as usize;
                let (track, piece) = pieces.get(idx).copied().ok_or_else(|| {
                    abort(PassError::Failed(
                        "the speech worker answered for an unknown piece".into(),
                    ))
                })?;
                per_track[track].extend(segments);
                stats.add(dropped);
                progress
                    .done_ms
                    .fetch_add((piece.len_secs() * 1000.0) as u64, Ordering::Relaxed);
                inflight = inflight.saturating_sub(1);
                last_event = Instant::now();
            }
            Ok(SpeechEvent::Failed { error, .. }) => {
                return Err(abort(PassError::Failed(error)));
            }
            Ok(SpeechEvent::Cancelled { .. }) => {
                return Err(abort(PassError::Cancelled));
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {
                if last_event.elapsed() >= stall {
                    return Err(abort(PassError::Failed(
                        "the speech worker did not answer".into(),
                    )));
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(abort(PassError::Failed("the speech worker stopped".into())));
            }
        }
    }
    let n = pieces.len();
    Ok(finish(per_track, stats, n))
}

/// Clean-up and merge of the two tracks (plan-m10.md 2.6 "Clean-up", "Order"): repeats dropped in each
/// track, echo duplicates dropped from `you`, both merged by start time.
pub fn finish(per_track: [Vec<RawSegment>; 2], mut stats: CleanStats, pieces: usize) -> PassOutput {
    let [mut you, mut others] = per_track;
    for t in [&mut you, &mut others] {
        t.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    let (you, s) = cleanup::drop_repeats(you, REPEAT_RUN);
    stats.add(s);
    let (others, s) = cleanup::drop_repeats(others, REPEAT_RUN);
    stats.add(s);
    let (you, s) = cleanup::drop_echo(you, &others, ECHO_SHARE);
    stats.add(s);
    let mut all: Vec<(Speaker, RawSegment)> = you
        .into_iter()
        .map(|s| (Speaker::You, s))
        .chain(others.into_iter().map(|s| (Speaker::Others, s)))
        .filter(|(_, s)| !s.text.trim().is_empty())
        .collect();
    all.sort_by(|(sa, a), (sb, b)| {
        a.start
            .total_cmp(&b.start)
            .then((*sa == Speaker::Others).cmp(&(*sb == Speaker::Others)))
    });
    let segments = all
        .into_iter()
        .enumerate()
        .map(|(i, (speaker, s))| Segment {
            seq: i as u32,
            t0: round2(s.start),
            t1: round2(s.end.max(s.start)),
            speaker,
            lang: s.lang.unwrap_or_default(),
            text: s.text.trim().to_owned(),
            pass: Pass::Final,
        })
        .collect();
    PassOutput {
        segments,
        dropped: stats,
        pieces,
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::PassTicket;
    use am_media::chunker::EnergyVad;
    use am_media::speech::{Backend, LoadInfo, LoadRequest, Speech, SpeechConfig};
    use am_media::wav::WavAppender;
    use std::sync::mpsc::channel;

    /// Says `text` for every piece that is not silent; fails for the piece number in `fail_at`.
    struct Fake {
        text: String,
        calls: usize,
        fail_at: Option<usize>,
    }

    impl Backend for Fake {
        fn load(&mut self, _r: &LoadRequest) -> am_media::Result<LoadInfo> {
            Ok(LoadInfo {
                gpu: true,
                device: "fake".into(),
                memory_bytes: 0,
            })
        }
        fn lang_probs(&mut self, _a: &[f32]) -> am_media::Result<Vec<(String, f32)>> {
            Ok(vec![("en".into(), 0.9), ("id".into(), 0.1)])
        }
        fn transcribe(
            &mut self,
            a: &[f32],
            _l: Option<&str>,
            _p: &str,
        ) -> am_media::Result<Vec<RawSegment>> {
            self.calls += 1;
            if self.fail_at == Some(self.calls) {
                return Err(am_media::MediaError::Speech("model broke".into()));
            }
            Ok(vec![RawSegment {
                start: 0.0,
                end: a.len() as f64 / 16_000.0,
                text: format!(" {} ", self.text),
                lang: None,
                no_speech_prob: 0.0,
            }])
        }
        fn unload(&mut self) {}
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-pass-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A stereo 16 kHz file: `you` and `others` are tone bursts at the given (start, end) seconds.
    fn wav(dir: &std::path::Path, secs: u32, you: &[(f64, f64)], others: &[(f64, f64)]) -> PathBuf {
        let p = dir.join("audio.wav");
        let mut w = WavAppender::create(&p, 2, 16_000).unwrap();
        let tone = |t: f64, spans: &[(f64, f64)]| {
            if spans.iter().any(|(a, b)| t >= *a && t < *b) {
                0.5 * (t * 2.0 * std::f64::consts::PI * 220.0).sin() as f32
            } else {
                0.0
            }
        };
        let mut buf = Vec::with_capacity(32_000);
        for s in 0..secs {
            buf.clear();
            for i in 0..16_000 {
                let t = s as f64 + i as f64 / 16_000.0;
                buf.push(tone(t, you));
                buf.push(tone(t, others));
            }
            w.write_f32(&buf).unwrap();
        }
        w.finish().unwrap();
        p
    }

    struct Rig {
        params: PassParams,
        _fwd: std::thread::JoinHandle<()>,
    }

    fn rig(wav: PathBuf, text: &str, fail_at: Option<usize>) -> Rig {
        let text = text.to_owned();
        let speech = Arc::new(Speech::spawn(
            move || Fake {
                text,
                calls: 0,
                fail_at,
            },
            SpeechConfig {
                model: Some(PathBuf::from("model.bin")),
                ..Default::default()
            },
        ));
        let (tx, rx) = channel();
        let sp = speech.clone();
        // what the service does: pass the worker's results on to the pass by tag
        let fwd = std::thread::spawn(move || {
            while let Some(ev) = sp.recv_timeout(Duration::from_secs(5)) {
                if tx.send(ev).is_err() {
                    break;
                }
            }
        });
        Rig {
            params: PassParams {
                wav,
                ticket: PassTicket {
                    id: 7,
                    speech,
                    events: rx,
                    vad: Box::new(|| Box::new(EnergyVad::default())),
                    model: "m".into(),
                },
                language: LanguagePolicy::AutoIdEn,
                hint: String::new(),
                cancel: Arc::new(AtomicBool::new(false)),
                progress: Arc::new(PassProgress::default()),
                window: 3,
                stall: Duration::from_secs(10),
            },
            _fwd: fwd,
        }
    }

    #[test]
    fn two_tracks_become_one_transcript_in_time_order() {
        let d = tmp("order");
        let w = wav(&d, 20, &[(1.0, 3.0), (12.0, 14.0)], &[(5.0, 8.0)]);
        let out = run(rig(w, "hello team", None).params).unwrap();
        let who: Vec<(Speaker, f64)> = out.segments.iter().map(|s| (s.speaker, s.t0)).collect();
        assert_eq!(out.segments.len(), 3, "{who:?}");
        assert_eq!(who[0].0, Speaker::You);
        assert_eq!(who[1].0, Speaker::Others);
        assert_eq!(who[2].0, Speaker::You);
        assert!(who[0].1 < who[1].1 && who[1].1 < who[2].1, "{who:?}");
        assert_eq!(
            out.segments.iter().map(|s| s.seq).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert!(out
            .segments
            .iter()
            .all(|s| s.text == "hello team" && s.pass == Pass::Final));
        assert_eq!(out.segments[0].lang, "en");
        // the offset of the piece is added: the first speech starts near second 1, not at 0
        assert!(
            (out.segments[0].t0 - 1.0).abs() < 0.6,
            "{}",
            out.segments[0].t0
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// F18.4g: a long silence on both tracks gives no segment, and nothing is sent to the model.
    #[test]
    fn silence_on_both_tracks_gives_no_segment() {
        let d = tmp("silence");
        let w = wav(&d, 90, &[], &[]);
        let r = rig(w, "invented text", None);
        let progress = r.params.progress.clone();
        let out = run(r.params).unwrap();
        assert!(out.segments.is_empty());
        assert_eq!(out.pieces, 0);
        assert_eq!(progress.total_ms.load(Ordering::Relaxed), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The microphone hears the speakers: the same words at the same time on both tracks. Only the
    /// `others` line stays, and the drop is counted.
    #[test]
    fn an_echo_of_the_speakers_on_the_microphone_is_dropped() {
        let d = tmp("echo");
        let w = wav(&d, 12, &[(2.0, 5.0)], &[(2.0, 5.0)]);
        let out = run(rig(w, "same words here", None).params).unwrap();
        assert_eq!(out.segments.len(), 1);
        assert_eq!(out.segments[0].speaker, Speaker::Others);
        assert_eq!(out.dropped.echo, 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn progress_reaches_the_whole_and_estimates_the_time_left() {
        let d = tmp("progress");
        let w = wav(&d, 30, &[(1.0, 4.0), (10.0, 13.0), (20.0, 23.0)], &[]);
        let r = rig(w, "one two three", None);
        let progress = r.params.progress.clone();
        run(r.params).unwrap();
        let total = progress.total_ms.load(Ordering::Relaxed);
        assert!(total >= 9_000, "{total}");
        assert_eq!(progress.done_ms.load(Ordering::Relaxed), total);
        assert_eq!(progress.percent(Duration::from_secs(5)).0, 100);
        // half done after 10 s: about 10 s left
        let half = PassProgress::default();
        half.total_ms.store(20_000, Ordering::Relaxed);
        half.done_ms.store(10_000, Ordering::Relaxed);
        assert_eq!(half.percent(Duration::from_secs(10)), (50, Some(10)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_cancel_flag_ends_the_pass_without_a_result() {
        let d = tmp("cancel");
        let w = wav(&d, 20, &[(1.0, 3.0)], &[]);
        let r = rig(w, "x", None);
        r.params.cancel.store(true, Ordering::Relaxed);
        assert_eq!(run(r.params), Err(PassError::Cancelled));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_piece_fails_the_pass_with_the_reason() {
        let d = tmp("fail");
        let w = wav(&d, 20, &[(1.0, 3.0), (10.0, 12.0)], &[]);
        let e = run(rig(w, "x", Some(1)).params).unwrap_err();
        assert_eq!(e, PassError::Failed("speech: model broke".into()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_that_is_not_16k_stereo_is_refused() {
        let d = tmp("format");
        let p = d.join("audio.wav");
        let mut w = WavAppender::create(&p, 1, 48_000).unwrap();
        w.write_f32(&[0.0; 480]).unwrap();
        w.finish().unwrap();
        let e = run(rig(p, "x", None).params).unwrap_err();
        assert!(matches!(e, PassError::Failed(m) if m.contains("16 kHz stereo")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn repeats_are_collapsed_and_counted_when_the_tracks_are_merged() {
        let seg = |t: f64, text: &str| RawSegment {
            start: t,
            end: t + 1.0,
            text: text.into(),
            lang: Some("en".into()),
            no_speech_prob: 0.0,
        };
        let you = (0..4).map(|i| seg(i as f64 * 2.0, "Thank you.")).collect();
        let others = vec![seg(1.0, "Welcome everyone")];
        let out = finish([you, others], CleanStats::default(), 5);
        assert_eq!(out.dropped.repeats, 3);
        assert_eq!(out.segments.len(), 2);
        assert_eq!(out.segments[0].speaker, Speaker::You);
        assert_eq!(out.segments[1].text, "Welcome everyone");
    }
}
