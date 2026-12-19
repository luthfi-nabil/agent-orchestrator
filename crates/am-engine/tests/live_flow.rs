//! Milestone 11 engine tests of the live pass (M11-B03, `live.rs`) with no sound hardware: the
//! microphone and the system audio are WAV files (`FileSource`, played at the speed of the clock) and the
//! speech model is a fake backend.
//!
//! Criteria covered: F19.2a F19.2b F19.2c F19.2d F19.2e F19.2f. Delays are measured on the fake model, so
//! the figure says what the pass itself adds; M11-T02 repeats it with the real model and the card.
#![cfg(feature = "media")]

mod common;
use common::{shell_cmd, tmp};

use am_core::meeting::{parse_segments, MeetingFile, MeetingState, Pass, Speaker};
use am_engine::media::{MediaConfig, MediaHandle};
use am_engine::{
    Assist, Engine, EngineCommand, EngineConfig, EngineEvent, FloorEvent, MeetingEvent,
    MeetingMode, MeetingView,
};
use am_media::capture::FileSource;
use am_media::speech::{Backend, LoadInfo, LoadRequest, Segment};
use am_media::wav::WavAppender;
use am_media::Source;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

/// Says "sentence N" (N counts the calls), one line per piece, in Indonesian and English by turns;
/// sleeps `delay_ms` first (a slow model).
struct Fake {
    delay_ms: Arc<AtomicU64>,
    calls: Arc<AtomicU64>,
}

impl Backend for Fake {
    fn load(&mut self, _r: &LoadRequest) -> am_media::Result<LoadInfo> {
        Ok(LoadInfo {
            gpu: true,
            device: "fake card".into(),
            memory_bytes: 8 * 1024 * 1024 * 1024,
        })
    }
    fn lang_probs(&mut self, _a: &[f32]) -> am_media::Result<Vec<(String, f32)>> {
        let n = self.calls.load(Ordering::Relaxed);
        Ok(if n % 2 == 0 {
            vec![("en".into(), 0.9), ("id".into(), 0.05)]
        } else {
            vec![("id".into(), 0.9), ("en".into(), 0.05)]
        })
    }
    fn transcribe(
        &mut self,
        a: &[f32],
        _l: Option<&str>,
        _p: &str,
    ) -> am_media::Result<Vec<Segment>> {
        std::thread::sleep(Duration::from_millis(self.delay_ms.load(Ordering::Relaxed)));
        let n = self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(vec![Segment {
            start: 0.0,
            end: a.len() as f64 / 16_000.0,
            text: format!("sentence {n}"),
            lang: None,
            no_speech_prob: 0.0,
        }])
    }
    fn unload(&mut self) {}
}

/// A mono 16 kHz file of `secs` with tone bursts at the given spans.
fn tone_file(path: &Path, secs: u32, spans: &[(f64, f64)]) {
    let mut w = WavAppender::create(path, 1, 16_000).unwrap();
    for s in 0..secs {
        let b: Vec<f32> = (0..16_000)
            .map(|i| {
                let t = s as f64 + i as f64 / 16_000.0;
                if spans.iter().any(|(a, z)| t >= *a && t < *z) {
                    0.5 * (t * 2.0 * std::f64::consts::PI * 220.0).sin() as f32
                } else {
                    0.0
                }
            })
            .collect();
        w.write_f32(&b).unwrap();
    }
    w.finish().unwrap();
}

fn model_file(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(format!("{name}.bin"));
    let mut b = b"lmgg".to_vec();
    b.resize(11_000_000, 0);
    std::fs::write(&p, b).unwrap();
    p
}

struct World {
    e: Engine,
    rx: UnboundedReceiver<FloorEvent>,
    events: Vec<FloorEvent>,
    /// When each event of `events` was read.
    stamps: Vec<Instant>,
    delay: Arc<AtomicU64>,
    calls: Arc<AtomicU64>,
    dir: PathBuf,
}

fn world(mic: &[(f64, f64)], sys: &[(f64, f64)], secs: u32) -> World {
    let dir = tmp("live");
    tone_file(&dir.join("mic.wav"), secs, mic);
    tone_file(&dir.join("sys.wav"), secs, sys);
    let delay = Arc::new(AtomicU64::new(0));
    let calls = Arc::new(AtomicU64::new(0));
    let (d2, c2) = (delay.clone(), calls.clone());
    let media = MediaHandle::new(MediaConfig {
        settings_path: Some(dir.join("media.json")),
        models_dir: Some(dir.join("models")),
        backend: Some(Arc::new(move || {
            Box::new(Fake {
                delay_ms: d2.clone(),
                calls: c2.clone(),
            })
        })),
        mic: Some(Source::File(FileSource {
            path: dir.join("mic.wav"),
            realtime: true,
        })),
        loopback: Some(Source::File(FileSource {
            path: dir.join("sys.wav"),
            realtime: true,
        })),
        free_bytes: Some(Arc::new(|_| 500 * 1024 * 1024 * 1024)),
        check_every: Duration::from_millis(150),
        real_lists: false,
        ..Default::default()
    });
    let cfg = EngineConfig {
        tick: Duration::from_millis(30),
        scan_every: 2,
        start_sessions: false,
        media: Some(media),
        ..EngineConfig::default()
    };
    let (e, rx) = Engine::start(cfg);
    World {
        e,
        rx,
        events: vec![],
        stamps: vec![],
        delay,
        calls,
        dir,
    }
}

fn project(w: &World, name: &str) -> PathBuf {
    let p = w.dir.join(name);
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    std::fs::write(
        floor.join("settings.json"),
        serde_json::json!({
            "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake",
            "defaultTempModel": "m", "providerCommands": { "fake": shell_cmd() }
        })
        .to_string(),
    )
    .unwrap();
    p
}

impl World {
    fn drain(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            self.events.push(e);
            self.stamps.push(Instant::now());
        }
    }
    fn until(&mut self, what: &str, f: impl Fn(&mut World) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(60) {
            self.drain();
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("timed out waiting for: {what}");
    }
    fn view(&mut self, floor: &str) -> Option<MeetingView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match &e.event {
            EngineEvent::Floor(v) if e.floor == floor => Some(v.meeting.clone()),
            _ => None,
        })?
    }
    fn refusals(&mut self, floor: &str) -> Vec<String> {
        self.drain();
        self.events
            .iter()
            .filter(|e| e.floor == floor)
            .filter_map(|e| match &e.event {
                EngineEvent::Meeting(MeetingEvent::Refused { reason }) => Some(reason.clone()),
                _ => None,
            })
            .collect()
    }
    /// The live lines the engine sent so far, with the time each one was read.
    fn segment_events(&mut self, floor: &str) -> Vec<(Instant, am_core::meeting::SegmentView)> {
        self.drain();
        self.events
            .iter()
            .zip(&self.stamps)
            .filter(|(e, _)| e.floor == floor)
            .filter_map(|(e, t)| match &e.event {
                EngineEvent::Meeting(MeetingEvent::Segment(s)) => Some((*t, s.clone())),
                _ => None,
            })
            .collect()
    }
    fn use_model(&mut self, floor: &str, name: &str) {
        let f = model_file(&self.dir, name);
        self.e.send(floor, EngineCommand::ModelUseFile { path: f });
        std::thread::sleep(Duration::from_millis(200));
    }
    fn start(&self, floor: &str, assist: Assist) {
        self.e.send(
            floor,
            EngineCommand::MeetingStart {
                title: "Live".into(),
                mode: MeetingMode::Audio,
                assist,
                source: None,
                notes: false,
                assistant: None,
            },
        );
    }
    fn recording(&mut self, floor: &str) -> Instant {
        self.until("recording", |w| {
            w.view(floor)
                .is_some_and(|v| v.state == MeetingState::Recording)
        });
        Instant::now()
    }
    fn id_in(&self, p: &Path) -> String {
        let mut v: Vec<String> = std::fs::read_dir(p.join("meetings"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v.pop().expect("a meeting folder")
    }
    fn file(&self, p: &Path, id: &str) -> MeetingFile {
        MeetingFile::read(&p.join("meetings").join(id)).unwrap()
    }
    fn until_state(&mut self, p: &Path, id: &str, st: MeetingState) {
        let (p, id) = (p.to_path_buf(), id.to_owned());
        self.until(&format!("meeting {st:?}"), move |w| {
            w.file(&p, &id).state == st
        });
    }
}

fn read_segments(dir: &Path) -> Vec<am_core::meeting::Segment> {
    parse_segments(&std::fs::read_to_string(dir.join("transcript.jsonl")).unwrap_or_default())
}

/// F19.2a, F19.2b, F19.2c: while the recording runs, each sentence shows up as a line within 15 s of its
/// end, with its time and "You" or "Others", in its own language; `transcript.jsonl` holds live lines
/// while recording and only final lines after the stop.
#[test]
fn a_realtime_meeting_gives_live_lines_while_recording_and_final_lines_after() {
    // you: 1-3 s and 8-10 s; others: 4.5-7 s
    let mut w = world(&[(1.0, 3.0), (8.0, 10.0)], &[(4.5, 7.0)], 12);
    let a = project(&w, "realtime");
    let fa = w.e.open_folder(&a).unwrap();
    w.use_model(&fa, "fake-model");
    w.start(&fa, Assist::Realtime);
    let t0 = w.recording(&fa);
    let id = w.id_in(&a);
    let dir = a.join("meetings").join(&id);
    assert_eq!(w.file(&a, &id).assist, Assist::Realtime);

    // three sentences, three live lines, while the recording still runs
    w.until("three live lines", |w| w.segment_events(&fa).len() >= 3);
    assert_eq!(
        w.view(&fa).map(|v| v.state),
        Some(MeetingState::Recording),
        "the lines came before the stop"
    );
    let lines = w.segment_events(&fa);
    assert!(lines.iter().all(|(_, s)| s.pass == Pass::Live));
    // F19.2a: seen within 15 s of the end of the sentence (the clip's own clock)
    let ends = [3.0, 7.0, 10.0];
    let mut sorted = lines.clone();
    sorted.sort_by(|a, b| a.1.t0.total_cmp(&b.1.t0));
    for ((seen, s), end) in sorted.iter().zip(ends) {
        let late = seen.duration_since(t0).as_secs_f64() - end;
        assert!(
            late < 15.0,
            "line at {} shown {late:.1} s after its end",
            s.t0
        );
    }
    // F19.2b: time, speaker, language
    assert_eq!(
        sorted.iter().map(|(_, s)| s.speaker).collect::<Vec<_>>(),
        vec![Speaker::You, Speaker::Others, Speaker::You]
    );
    assert!(
        sorted[0].1.t0 > 0.5 && sorted[0].1.t1 < 3.8,
        "{:?}",
        sorted[0].1
    );
    assert!(sorted
        .iter()
        .all(|(_, s)| !s.lang.is_empty() && !s.text.is_empty()));
    let mut langs: Vec<_> = sorted.iter().map(|(_, s)| s.lang.clone()).collect();
    langs.sort();
    langs.dedup();
    assert!(
        langs.len() >= 2,
        "each piece in its own language: {langs:?}"
    );
    // F19.2c: while recording, the file has live lines
    let live = read_segments(&dir);
    assert!(
        live.len() >= 3 && live.iter().all(|s| s.pass == Pass::Live),
        "{live:?}"
    );

    w.until("the recording ends by itself or by the stop", |w| {
        w.e.send(&fa, EngineCommand::MeetingStop);
        w.file(&a, &id).state != MeetingState::Recording
    });
    w.until_state(&a, &id, MeetingState::Done);
    // F19.2c: after the stop only final lines
    let fin = read_segments(&dir);
    assert!(fin.len() >= 3, "{fin:?}");
    assert!(fin.iter().all(|s| s.pass == Pass::Final), "{fin:?}");
    let m = w.file(&a, &id);
    let live_info = m.live.expect("the live block of meeting.json");
    assert_eq!(live_info.state, am_core::assist::LiveState::Ended);
    assert!(live_info.segments >= 3, "{live_info:?}");
    w.e.shutdown();
}

/// An After finished meeting has no live pass: no live lines, no `live` block.
#[test]
fn after_finished_has_no_live_pass() {
    let mut w = world(&[(1.0, 3.0)], &[(4.5, 7.0)], 9);
    let a = project(&w, "after");
    let fa = w.e.open_folder(&a).unwrap();
    w.use_model(&fa, "fake-model");
    w.start(&fa, Assist::After);
    w.recording(&fa);
    std::thread::sleep(Duration::from_secs(8));
    assert!(w.segment_events(&fa).is_empty());
    let id = w.id_in(&a);
    assert!(!a
        .join("meetings")
        .join(&id)
        .join("transcript.jsonl")
        .exists());
    w.e.send(&fa, EngineCommand::MeetingStop);
    w.until_state(&a, &id, MeetingState::Done);
    assert!(w.file(&a, &id).live.is_none());
    assert!(w.segment_events(&fa).is_empty());
    w.e.shutdown();
}

/// Realtime needs the speech model on this PC: the start is refused and says why; nothing is recorded.
#[test]
fn realtime_without_a_speech_model_is_refused() {
    let mut w = world(&[], &[], 4);
    let a = project(&w, "nomodel");
    let fa = w.e.open_folder(&a).unwrap();
    w.start(&fa, Assist::Realtime);
    w.until("a refusal", |w| !w.refusals(&fa).is_empty());
    assert!(w.refusals(&fa)[0].contains("speech model"));
    assert!(!a.join("meetings").exists());
    w.e.shutdown();
}

/// F19.2e: silence on both tracks gives no live line and the model is never asked.
#[test]
fn silence_gives_no_live_line_and_no_work() {
    let mut w = world(&[], &[], 10);
    let a = project(&w, "silent");
    let fa = w.e.open_folder(&a).unwrap();
    w.use_model(&fa, "fake-model");
    w.start(&fa, Assist::Realtime);
    w.recording(&fa);
    std::thread::sleep(Duration::from_secs(9));
    assert!(w.segment_events(&fa).is_empty());
    assert_eq!(w.calls.load(Ordering::Relaxed), 0, "the model was asked");
    let id = w.id_in(&a);
    assert!(read_segments(&a.join("meetings").join(&id)).is_empty());
    w.e.send(&fa, EngineCommand::MeetingStop);
    w.until_state(&a, &id, MeetingState::Done);
    w.e.shutdown();
}

/// A muted microphone gives no `you` lines (the PC's sound still does).
#[test]
fn a_muted_microphone_gives_no_you_lines() {
    let mut w = world(&[(1.0, 3.0), (5.0, 7.0)], &[(3.5, 4.5)], 9);
    let a = project(&w, "muted");
    let fa = w.e.open_folder(&a).unwrap();
    w.use_model(&fa, "fake-model");
    w.start(&fa, Assist::Realtime);
    w.recording(&fa);
    w.e.send(&fa, EngineCommand::MeetingMute { on: true });
    w.until("a line of the others", |w| {
        !w.segment_events(&fa).is_empty()
    });
    std::thread::sleep(Duration::from_secs(7));
    let lines = w.segment_events(&fa);
    assert!(
        lines.iter().all(|(_, s)| s.speaker == Speaker::Others),
        "{lines:?}"
    );
    let id = w.id_in(&a);
    w.e.send(&fa, EngineCommand::MeetingStop);
    w.until_state(&a, &id, MeetingState::Done);
    w.e.shutdown();
}

/// F19.2d: with the speech model busy the live text falls behind and the log says by how much; the
/// recording and the final transcript are complete.
#[test]
fn a_busy_model_falls_behind_and_the_final_transcript_is_complete() {
    // both speakers talk in sentences of 3 s with a pause of 2 s, for 30 s; the model needs 8 s a piece
    let spans: Vec<(f64, f64)> = (0..6)
        .map(|i| (i as f64 * 5.0 + 0.5, i as f64 * 5.0 + 3.5))
        .collect();
    let others: Vec<(f64, f64)> = spans.iter().map(|(a, b)| (a + 0.2, b + 0.2)).collect();
    let mut w = world(&spans, &others, 34);
    w.delay.store(8000, Ordering::Relaxed);
    let a = project(&w, "busy");
    let fa = w.e.open_folder(&a).unwrap();
    w.use_model(&fa, "fake-model");
    w.start(&fa, Assist::Realtime);
    w.recording(&fa);
    let id = w.id_in(&a);
    let dir = a.join("meetings").join(&id);
    // the log says "behind" with a number above 20
    w.until("a behind note", |_| {
        std::fs::read_to_string(a.join(".agentmonitor").join("log.jsonl"))
            .unwrap_or_default()
            .contains("live-behind")
    });
    // the recording goes on at its own pace while the text is behind
    w.until("30 s recorded", |w| {
        w.view(&fa).is_some_and(|v| v.seconds >= 30)
    });
    // the model is free again for the final pass; the one live piece in work ends first
    w.delay.store(0, Ordering::Relaxed);
    w.e.send(&fa, EngineCommand::MeetingStop);
    w.until_state(&a, &id, MeetingState::Done);
    let m = w.file(&a, &id);
    let live = m.live.expect("live block");
    assert!(live.max_behind_seconds > 20, "{live:?}");
    // the sound is complete and so is the final transcript: every sentence of both tracks
    assert!(m.seconds >= 30, "{}", m.seconds);
    let fin = read_segments(&dir);
    assert!(fin.iter().all(|s| s.pass == Pass::Final));
    let others_n = fin.iter().filter(|s| s.speaker == Speaker::Others).count();
    assert!(others_n >= 5, "{others_n} lines of the others: {fin:?}");
    assert!(std::fs::metadata(dir.join("audio.wav")).unwrap().len() > 500_000);
    w.e.shutdown();
}

/// F19.2f: the app goes away in the middle of a Realtime meeting: the live lines written so far are
/// there and readable, a half last line is skipped (the loader of milestone 10 repairs the rest).
#[test]
fn a_cut_off_realtime_meeting_leaves_readable_live_lines() {
    let mut w = world(&[(1.0, 3.0), (8.0, 10.0)], &[(4.5, 7.0)], 12);
    let a = project(&w, "cut");
    let fa = w.e.open_folder(&a).unwrap();
    w.use_model(&fa, "fake-model");
    w.start(&fa, Assist::Realtime);
    w.recording(&fa);
    w.until("two live lines", |w| w.segment_events(&fa).len() >= 2);
    let id = w.id_in(&a);
    let dir = a.join("meetings").join(&id);
    // the app is killed while it writes the next line
    let path = dir.join("transcript.jsonl");
    let mut text = std::fs::read_to_string(&path).unwrap();
    let whole = parse_segments(&text).len();
    text.push_str("{\"seq\":9,\"t0\":11.0,\"t1\":12.0,\"speaker\":\"you\",\"te");
    std::fs::write(&path, text).unwrap();
    let after = read_segments(&dir);
    assert_eq!(after.len(), whole, "the half line is skipped");
    assert!(after.len() >= 2 && after.iter().all(|s| s.pass == Pass::Live));
    w.e.close_floor(&fa).unwrap();
    w.e.shutdown();
}
