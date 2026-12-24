//! Milestone 10 engine tests (M10-B06 recording, M10-B07 final pass) with no sound hardware: the
//! microphone and the system audio are WAV files (`FileSource`), the speech model is a fake backend.
//!
//! Criteria covered: F18.1e F18.2a F18.3b F18.4g F18.5a F18.5b F18.5c F18.6a F18.6b F18.9a F18.9c
//! F18.9d F18.9e F18.10a F18.10b (F18.6c is in `meeting_files.rs`). NOT RUN here (hardware): F18.1a-d,
//! F18.2d, F18.2e, F18.3a, F18.3c, F18.4a-f, F18.9b.
#![cfg(feature = "media")]

mod common;
use common::{shell_cmd, tmp};

use am_core::meeting::{FailedStep, MeetingFile, MeetingState};
use am_engine::media::{MediaConfig, MediaHandle};
use am_engine::{
    Assist, DeleteWhat, Engine, EngineCommand, EngineConfig, EngineEvent, FloorEvent, MeetingEvent,
    MeetingMode, MeetingView, MeetingWait,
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

const WORDS: &str = "secret words of the test";

/// Says one line for every piece; sleeps `delay_ms` first (a slow model).
struct Fake {
    delay_ms: Arc<AtomicU64>,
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
        Ok(vec![("en".into(), 0.9), ("id".into(), 0.05)])
    }
    fn transcribe(
        &mut self,
        a: &[f32],
        _l: Option<&str>,
        _p: &str,
    ) -> am_media::Result<Vec<Segment>> {
        std::thread::sleep(Duration::from_millis(self.delay_ms.load(Ordering::Relaxed)));
        Ok(vec![Segment {
            start: 0.0,
            end: a.len() as f64 / 16_000.0,
            text: WORDS.into(),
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

/// A file that looks like a speech model to `ModelUseFile`.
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
    media: MediaHandle,
    free: Arc<AtomicU64>,
    delay: Arc<AtomicU64>,
    dir: PathBuf,
}

fn world() -> World {
    world_with(&[(1.0, 3.0), (8.0, 10.0)], &[(4.5, 7.0)])
}

fn world_with(mic: &[(f64, f64)], sys: &[(f64, f64)]) -> World {
    let dir = tmp("meet");
    tone_file(&dir.join("mic.wav"), 12, mic);
    tone_file(&dir.join("sys.wav"), 12, sys);
    let free = Arc::new(AtomicU64::new(500 * 1024 * 1024 * 1024));
    let delay = Arc::new(AtomicU64::new(0));
    let (f2, d2) = (free.clone(), delay.clone());
    let media = MediaHandle::new(MediaConfig {
        settings_path: Some(dir.join("media.json")),
        models_dir: Some(dir.join("models")),
        backend: Some(Arc::new(move || {
            Box::new(Fake {
                delay_ms: d2.clone(),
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
        free_bytes: Some(Arc::new(move |_| f2.load(Ordering::Relaxed))),
        check_every: Duration::from_millis(150),
        real_lists: false,
        ..Default::default()
    });
    let cfg = EngineConfig {
        tick: Duration::from_millis(30),
        scan_every: 2,
        start_sessions: false,
        media: Some(media.clone()),
        ..EngineConfig::default()
    };
    let (e, rx) = Engine::start(cfg);
    World {
        e,
        rx,
        events: vec![],
        media,
        free,
        delay,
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
    fn open(&self, p: &Path) -> String {
        self.e.open_folder(p).unwrap()
    }
    fn drain(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            self.events.push(e);
        }
    }
    fn until(&mut self, what: &str, f: impl Fn(&mut World) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(40) {
            self.drain();
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("timed out waiting for: {what}");
    }
    /// The meeting the floor view of this floor shows now.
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
    fn latest_list(&mut self, floor: &str) -> Option<Vec<am_core::meeting::MeetingRow>> {
        self.drain();
        self.events.iter().rev().find_map(|e| match &e.event {
            EngineEvent::Meeting(MeetingEvent::List(l)) if e.floor == floor => Some(l.clone()),
            _ => None,
        })
    }
    fn latest_detail(&mut self, floor: &str) -> Option<am_engine::MeetingDetail> {
        self.drain();
        self.events.iter().rev().find_map(|e| match &e.event {
            EngineEvent::Meeting(MeetingEvent::Detail(d)) if e.floor == floor => {
                Some((**d).clone())
            }
            _ => None,
        })
    }
    fn use_model(&mut self, floor: &str, name: &str) {
        let f = model_file(&self.dir, name);
        self.e.send(floor, EngineCommand::ModelUseFile { path: f });
        std::thread::sleep(Duration::from_millis(200));
    }
    fn start(&self, floor: &str, title: &str) {
        self.start_as(floor, title, MeetingMode::Audio, Assist::After);
    }
    fn start_as(&self, floor: &str, title: &str, mode: MeetingMode, assist: Assist) {
        self.e.send(
            floor,
            EngineCommand::MeetingStart {
                title: title.into(),
                mode,
                assist,
                source: None,
                notes: false,
                assistant: None,
            },
        );
    }
    fn recording(&mut self, floor: &str) {
        self.until("recording", |w| {
            w.view(floor)
                .is_some_and(|v| v.state == MeetingState::Recording)
        });
    }
    /// The id of the newest meeting folder of a project.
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

fn log_text(p: &Path) -> String {
    std::fs::read_to_string(p.join(".agentmonitor").join("log.jsonl")).unwrap_or_default()
}

/// F18.1e F18.5a F18.5b F18.5c F18.6a F18.6b F18.9a F18.10b, and the whole path of one meeting.
#[test]
fn a_meeting_goes_from_start_to_a_transcript_and_a_second_start_is_refused() {
    let mut w = world();
    let a = project(&w, "alpha-app");
    let b = project(&w, "beta-app");
    std::fs::create_dir_all(a.join(".git").join("info")).unwrap();
    let (fa, fb) = (w.open(&a), w.open(&b));
    w.use_model(&fa, "fake-model");

    w.start(&fa, "Weekly Sync!");
    w.recording(&fa);
    // F18.9a: the recording shows on the floor that records, not on the other one
    assert!(w.view(&fb).is_none());
    // F18.1e: a second start on another tab is refused and names the tab that records
    w.start(&fb, "Other");
    w.until("a refusal", |w| !w.refusals(&fb).is_empty());
    let why = w.refusals(&fb).remove(0);
    assert!(why.contains("alpha-app"), "{why}");
    assert!(
        !b.join("meetings").exists(),
        "nothing was written in tab B's folder"
    );
    // the first recording keeps running while the other floor ticks
    std::thread::sleep(Duration::from_secs(11));
    assert_eq!(w.view(&fa).unwrap().state, MeetingState::Recording);
    assert!(w.view(&fa).unwrap().seconds >= 10);
    w.e.send(&fa, EngineCommand::MeetingStop);
    let id = w.id_in(&a);
    w.until_state(&a, &id, MeetingState::Done);

    // F18.5a: a dated folder in the tab's folder; F18.3b: audio only
    let re_ok =
        id.len() > 17 && id.ends_with("_weekly-sync") && &id[4..5] == "-" && &id[10..11] == "_";
    assert!(re_ok, "{id}");
    let dir = a.join("meetings").join(&id);
    assert!(dir.join("audio.wav").exists());
    assert!(!std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("video-")));
    // F18.5b: meeting.json holds title, times, mode, devices, model and state
    let m = w.file(&a, &id);
    assert_eq!(
        (m.title.as_str(), m.mode, m.state),
        ("Weekly Sync!", MeetingMode::Audio, MeetingState::Done)
    );
    assert!(m.ended_at.is_some() && !m.started_at.is_empty());
    assert!(m.seconds >= 3, "{}", m.seconds);
    assert_eq!(
        (m.speech.model.as_str(), m.speech.language.as_str()),
        ("fake-model", "auto-id-en")
    );
    assert!(m.speech.gpu);
    // F18.6b: the readable transcript, both speakers in time order
    let jsonl = std::fs::read_to_string(dir.join("transcript.jsonl")).unwrap();
    let segs = am_core::meeting::parse_segments(&jsonl);
    assert!(segs.len() >= 3, "{jsonl}");
    assert!(segs.windows(2).all(|p| p[0].t0 <= p[1].t0));
    assert!(segs
        .iter()
        .any(|s| s.speaker == am_core::meeting::Speaker::You));
    assert!(segs
        .iter()
        .any(|s| s.speaker == am_core::meeting::Speaker::Others));
    let md = std::fs::read_to_string(dir.join("transcript.md")).unwrap();
    assert!(
        md.contains("You:") && md.contains("Others:") && md.contains(WORDS),
        "{md}"
    );
    // F18.5c: recordings are excluded from git, the text files are not
    let ex = std::fs::read_to_string(a.join(".git/info/exclude")).unwrap();
    assert!(ex.contains("meetings/**/*.wav") && ex.contains("meetings/**/*.mp4"));
    assert!(!ex.contains(".md"));
    // F18.10b: start, stop and transcribed are in the log, and none of the words
    let log = log_text(&a);
    for k in ["meeting-start", "meeting-stop", "meeting-transcribed"] {
        assert!(log.contains(k), "no {k} in the log");
    }
    assert!(!log.contains(WORDS), "no transcript text in the log");
    // F18.9a: the bar goes away at the end
    w.until("bar gone", |w| w.view(&fa).is_none());
    // F18.5b: the list survives a restart of the floor
    w.e.close_floor(&fa).unwrap();
    let fa2 = w.open(&a);
    w.e.send(&fa2, EngineCommand::MeetingList);
    w.until("the list", |w| {
        w.latest_list(&fa2).is_some_and(|l| {
            l.iter()
                .any(|r| r.id == id && r.state == MeetingState::Done)
        })
    });
    w.e.shutdown();
}

/// F18.2a, F18.6a: "Transcribe again" with another model; F18.6a: the step can be stopped.
#[test]
fn transcribing_again_uses_the_chosen_model_and_the_step_can_be_stopped() {
    let mut w = world();
    let a = project(&w, "again");
    let fa = w.open(&a);
    w.use_model(&fa, "first-model");
    w.start(&fa, "Redo");
    w.recording(&fa);
    std::thread::sleep(Duration::from_secs(10));
    w.e.send(&fa, EngineCommand::MeetingStop);
    let id = w.id_in(&a);
    w.until_state(&a, &id, MeetingState::Done);
    assert_eq!(w.file(&a, &id).speech.model, "first-model");

    w.use_model(&fa, "second-model");
    w.e.send(
        &fa,
        EngineCommand::MeetingTranscribe {
            id: id.clone(),
            model: None,
        },
    );
    {
        let (a, id) = (a.clone(), id.clone());
        w.until("done with the second model", move |w| {
            let m = w.file(&a, &id);
            m.state == MeetingState::Done && m.speech.model == "second-model"
        });
    }

    // a slow model: stopping the step leaves the meeting failed at the transcribe step
    w.delay.store(1500, Ordering::Relaxed);
    w.e.send(
        &fa,
        EngineCommand::MeetingTranscribe {
            id: id.clone(),
            model: None,
        },
    );
    w.until_state(&a, &id, MeetingState::Transcribing);
    assert_eq!(
        w.view(&fa).map(|v| v.state),
        Some(MeetingState::Transcribing)
    );
    std::thread::sleep(Duration::from_millis(600));
    w.e.send(&fa, EngineCommand::MeetingStopStep { id: id.clone() });
    w.until_state(&a, &id, MeetingState::Failed);
    let m = w.file(&a, &id);
    assert_eq!(m.failed_step, Some(FailedStep::Transcribe));
    assert!(
        m.error.as_deref().unwrap_or("").contains("stopped"),
        "{:?}",
        m.error
    );
    // `meeting.json` is saved a moment before the engine writes its log lines: wait for the line
    {
        let a = a.clone();
        w.until("the meeting-failed log line", move |_| {
            log_text(&a).contains("meeting-failed")
        });
    }
    // and it can be run again
    w.delay.store(0, Ordering::Relaxed);
    w.e.send(
        &fa,
        EngineCommand::MeetingTranscribe {
            id: id.clone(),
            model: None,
        },
    );
    w.until_state(&a, &id, MeetingState::Done);
    w.e.shutdown();
}

/// The pass waits for a model that is not on the PC yet, then runs by itself.
#[test]
fn the_pass_waits_for_a_model_that_is_not_there_yet() {
    let mut w = world();
    let a = project(&w, "waits");
    let fa = w.open(&a);
    w.use_model(&fa, "have-model");
    w.start(&fa, "Wait");
    w.recording(&fa);
    std::thread::sleep(Duration::from_secs(6));
    w.e.send(&fa, EngineCommand::MeetingStop);
    let id = w.id_in(&a);
    w.until_state(&a, &id, MeetingState::Done);

    w.e.send(
        &fa,
        EngineCommand::MeetingTranscribe {
            id: id.clone(),
            model: Some("late-model".into()),
        },
    );
    w.until_state(&a, &id, MeetingState::Transcribing);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        w.file(&a, &id).state,
        MeetingState::Transcribing,
        "still waiting"
    );
    w.e.send(&fa, EngineCommand::MeetingOpen { id: id.clone() });
    w.until("detail", |w| w.latest_detail(&fa).is_some());
    let d = w.latest_detail(&fa).unwrap();
    assert!(
        matches!(&d.wait, Some(MeetingWait::Model { name, .. }) if name == "late-model"),
        "{:?}",
        d.wait
    );
    // the model arrives (a file the user chose): the pass starts without a new command
    w.use_model(&fa, "late-model");
    w.until_state(&a, &id, MeetingState::Done);
    assert_eq!(w.file(&a, &id).speech.model, "late-model");
    w.e.shutdown();
}

/// F18.4g: no speech on either track gives no segment, and the meeting still ends `done`.
#[test]
fn a_silent_meeting_has_no_segments() {
    let mut w = world_with(&[], &[]);
    let a = project(&w, "silent");
    let fa = w.open(&a);
    w.use_model(&fa, "m1");
    w.start(&fa, "Quiet");
    w.recording(&fa);
    std::thread::sleep(Duration::from_secs(4));
    w.e.send(&fa, EngineCommand::MeetingStop);
    let id = w.id_in(&a);
    w.until_state(&a, &id, MeetingState::Done);
    let dir = a.join("meetings").join(&id);
    assert_eq!(
        std::fs::read_to_string(dir.join("transcript.jsonl")).unwrap(),
        ""
    );
    assert!(!std::fs::read_to_string(dir.join("transcript.md"))
        .unwrap()
        .contains("You:"));
    w.e.shutdown();
}

/// F18.9c: a recording cut off at the app's end is listed as interrupted, repaired and transcribed.
#[test]
fn a_cut_off_recording_is_listed_as_interrupted_and_repaired() {
    let mut w = world();
    let a = project(&w, "cut-off");
    let id = "2026-11-18_10-00_cut-off";
    let dir = a.join("meetings").join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("meeting.json"),
        r#"{"id":"2026-11-18_10-00_cut-off","title":"Cut off","state":"recording","mode":"audio","startedAt":"2026-11-18T03:00:00Z"}"#,
    )
    .unwrap();
    let mut wv = WavAppender::create(&dir.join("audio.wav"), 2, 16_000).unwrap();
    let burst: Vec<f32> = (0..32_000)
        .map(|i| {
            if i % 2 == 0 {
                0.5 * ((i / 2) as f32 * 0.03).sin()
            } else {
                0.0
            }
        })
        .collect();
    for _ in 0..6 {
        wv.write_f32(&burst).unwrap();
    }
    wv.flush().unwrap();
    std::mem::forget(wv); // the writer died with the app
    let fa = w.open(&a);
    w.e.send(&fa, EngineCommand::MeetingList);
    w.until("listed", |w| {
        w.latest_list(&fa).is_some_and(|l| {
            l.iter()
                .any(|r| r.id == id && r.state == MeetingState::Interrupted)
        })
    });
    assert_eq!(w.file(&a, id).state, MeetingState::Interrupted);
    w.use_model(&fa, "m1");
    w.e.send(&fa, EngineCommand::MeetingRepair { id: id.into() });
    w.until_state(&a, id, MeetingState::Done);
    let m = w.file(&a, id);
    assert!((5..=7).contains(&m.seconds), "{}", m.seconds);
    assert!(std::fs::read_to_string(dir.join("transcript.md"))
        .unwrap()
        .contains("You:"));
    // only an interrupted meeting can be repaired
    w.e.send(&fa, EngineCommand::MeetingRepair { id: id.into() });
    w.until("refused", |w| !w.refusals(&fa).is_empty());
    w.e.shutdown();
}

/// F18.9d: under 500 MB the start is refused with the reason. F18.9e: under 300 MB while recording it
/// stops by itself, the files are closed, and the same at the longest recording time.
#[test]
fn the_disk_and_the_longest_time_guard_the_recording() {
    let mut w = world();
    let a = project(&w, "disk");
    let fa = w.open(&a);
    w.use_model(&fa, "m1");
    w.free.store(100 * 1024 * 1024, Ordering::Relaxed);
    w.start(&fa, "No room");
    w.until("refused", |w| !w.refusals(&fa).is_empty());
    assert!(
        w.refusals(&fa)[0].contains("500 MB"),
        "{:?}",
        w.refusals(&fa)
    );
    assert!(
        !a.join("meetings").exists() || std::fs::read_dir(a.join("meetings")).unwrap().count() == 0
    );
    assert!(w.view(&fa).is_none());

    w.free.store(500 * 1024 * 1024 * 1024, Ordering::Relaxed);
    w.start(&fa, "Fills up");
    w.recording(&fa);
    std::thread::sleep(Duration::from_secs(2));
    w.free.store(200 * 1024 * 1024, Ordering::Relaxed);
    let id = w.id_in(&a);
    w.until_state(&a, &id, MeetingState::Done);
    let m = w.file(&a, &id);
    assert!(
        m.stop_reason.as_deref().unwrap_or("").contains("disk"),
        "{:?}",
        m.stop_reason
    );
    let blocks =
        am_media::wav::WavBlocks::open(&a.join("meetings").join(&id).join("audio.wav")).unwrap();
    assert!(
        blocks.seconds() >= 1.5,
        "the file plays: {}",
        blocks.seconds()
    );

    // the longest recording time
    w.free.store(500 * 1024 * 1024 * 1024, Ordering::Relaxed);
    let mut s = w.media.lock().settings().clone();
    s.longest_recording_seconds = 2;
    w.e.send(&fa, EngineCommand::MediaSet(Box::new(s)));
    std::thread::sleep(Duration::from_millis(300));
    std::thread::sleep(Duration::from_millis(1100)); // another folder name (the minute is the same: -2)
    w.start(&fa, "Fills up");
    w.until("recording", |w| w.view(&fa).is_some());
    w.until("stopped by itself", |w| {
        a.join("meetings")
            .read_dir()
            .map(|d| d.count())
            .unwrap_or(0)
            == 2
            && w.view(&fa)
                .is_none_or(|v| v.state != MeetingState::Recording)
    });
    let id2 = w.id_in(&a);
    assert_ne!(id, id2);
    w.until_state(&a, &id2, MeetingState::Done);
    assert!(w
        .file(&a, &id2)
        .stop_reason
        .as_deref()
        .unwrap_or("")
        .contains("longest"));
    w.e.shutdown();
}

/// Delete: the recording only, then the whole folder; never while the meeting runs; never outside.
#[test]
fn delete_removes_the_recording_or_everything_and_checks_the_id() {
    let mut w = world();
    let a = project(&w, "del");
    let fa = w.open(&a);
    w.use_model(&fa, "m1");
    w.start(&fa, "To delete");
    w.recording(&fa);
    let id = w.id_in(&a);
    w.e.send(
        &fa,
        EngineCommand::MeetingDelete {
            id: id.clone(),
            what: DeleteWhat::All,
        },
    );
    w.until("refused while recording", |w| !w.refusals(&fa).is_empty());
    assert!(a.join("meetings").join(&id).exists());
    std::thread::sleep(Duration::from_secs(2));
    w.e.send(&fa, EngineCommand::MeetingStop);
    w.until_state(&a, &id, MeetingState::Done);
    let dir = a.join("meetings").join(&id);
    w.e.send(
        &fa,
        EngineCommand::MeetingDelete {
            id: id.clone(),
            what: DeleteWhat::Recording,
        },
    );
    w.until("sound gone", |_| !dir.join("audio.wav").exists());
    assert!(dir.join("transcript.md").exists() && dir.join("meeting.json").exists());
    // a transcript cannot be made from a deleted recording
    w.e.send(
        &fa,
        EngineCommand::MeetingTranscribe {
            id: id.clone(),
            model: None,
        },
    );
    w.until("refused", |w| {
        w.refusals(&fa).iter().any(|r| r.contains("deleted"))
    });
    // an id that leaves the folder is refused and nothing outside is touched
    std::fs::write(w.dir.join("keep.txt"), "x").unwrap();
    w.e.send(
        &fa,
        EngineCommand::MeetingDelete {
            id: "..".into(),
            what: DeleteWhat::All,
        },
    );
    w.until("refused id", |w| {
        w.refusals(&fa).iter().any(|r| r.contains("not a meeting"))
    });
    assert!(w.dir.join("keep.txt").exists() && a.exists());
    w.e.send(
        &fa,
        EngineCommand::MeetingDelete {
            id: id.clone(),
            what: DeleteWhat::All,
        },
    );
    w.until("folder gone", |_| !dir.exists());
    w.e.shutdown();
}

/// F18.10a: a floor with no `meetings` folder shows an empty list. Also the refusals of the start.
#[test]
fn a_new_floor_has_an_empty_list_and_a_bad_start_is_refused() {
    let mut w = world();
    let a = project(&w, "fresh");
    let fa = w.open(&a);
    w.e.send(&fa, EngineCommand::MeetingList);
    w.until("empty list", |w| {
        w.latest_list(&fa).is_some_and(|l| l.is_empty())
    });
    assert!(!a.join("meetings").exists());
    // Realtime exists since milestone 11; with no speech model on this PC the start is refused
    w.start_as(&fa, "Live", MeetingMode::Audio, Assist::Realtime);
    w.until("realtime refused", |w| {
        w.refusals(&fa).iter().any(|r| r.contains("speech model"))
    });
    w.start_as(&fa, "Video", MeetingMode::Video, Assist::After);
    w.until("no source", |w| {
        w.refusals(&fa)
            .iter()
            .any(|r| r.contains("screen or a window"))
    });
    assert!(w.view(&fa).is_none());
    assert!(
        !a.join("meetings").exists() || std::fs::read_dir(a.join("meetings")).unwrap().count() == 0
    );
    w.e.shutdown();
}

/// Closing the tab while recording saves the recording; the next open transcribes it by itself.
#[test]
fn closing_the_tab_saves_the_recording_and_the_next_open_transcribes_it() {
    let mut w = world();
    let a = project(&w, "closes");
    let fa = w.open(&a);
    w.use_model(&fa, "m1");
    w.start(&fa, "Closing");
    w.recording(&fa);
    std::thread::sleep(Duration::from_secs(3));
    let id = w.id_in(&a);
    w.e.close_floor(&fa).unwrap();
    let m = w.file(&a, &id);
    assert_eq!(
        m.state,
        MeetingState::Transcribing,
        "saved, not interrupted"
    );
    assert!(a.join("meetings").join(&id).join("audio.wav").exists());
    assert!(m.seconds >= 2, "{}", m.seconds);
    let fa2 = w.open(&a);
    let _ = fa2;
    w.until_state(&a, &id, MeetingState::Done);
    // the slot is free again for a new meeting anywhere
    assert!(w.media.lock().claimed().is_none());
    w.e.shutdown();
}
