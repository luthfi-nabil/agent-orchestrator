//! Milestone 10 voice input tests (M10-B09): `VoiceStart`, `VoiceStop` and `VoiceCancel` with the
//! microphone as a WAV file and a fake speech backend.
//!
//! Criteria covered (no hardware): F16.8a (record, stop, text with the draft file), F16.8c (the time
//! to the text is measured with the fake model; the real delay is M10-T02), F16.8e (the draft is an
//! `audio` attachment kind and is left out of the prompt lines), F16.8f (Esc keeps nothing), F16.8g
//! (no model, or a meeting recording: refused with the reason), F16.8h (under 0.3 s ignored, the
//! longest time stops it, silence gives "nothing"). NOT RUN: the shortcut, the button, the focus
//! rules (UI) and the real microphone.
#![cfg(feature = "media")]
#![allow(dead_code)]

mod common;
use common::{shell_cmd, tmp};

use am_core::meeting::{MeetingFile, MeetingState};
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

/// How long the voice detector takes to load (the M10-6 test makes it slow).
static VAD_MS: AtomicU64 = AtomicU64::new(0);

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
        vad: Some(Arc::new(|_| {
            std::thread::sleep(Duration::from_millis(VAD_MS.load(Ordering::Relaxed)));
            Box::new(am_media::chunker::EnergyVad::default())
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

use am_engine::VoiceEvent;

fn voice_events(w: &mut World, floor: &str) -> Vec<VoiceEvent> {
    w.drain();
    w.events
        .iter()
        .filter(|e| e.floor == floor)
        .filter_map(|e| match &e.event {
            EngineEvent::Voice(v) => Some(v.clone()),
            _ => None,
        })
        .collect()
}

fn text_of(w: &mut World, floor: &str) -> Option<VoiceEvent> {
    voice_events(w, floor)
        .into_iter()
        .find(|e| matches!(e, VoiceEvent::Text { .. }))
}

fn say(w: &World, floor: &str, secs: f64) {
    w.e.send(
        floor,
        EngineCommand::VoiceStart {
            target: "draft-1".into(),
        },
    );
    std::thread::sleep(Duration::from_secs_f64(secs));
    w.e.send(floor, EngineCommand::VoiceStop);
}

/// F16.8a F16.8c F16.8e: hold, speak, release: the words and the draft file come back, the file is an
/// `audio` attachment that is not listed in the prompt, and the log holds no words.
#[test]
fn a_voice_input_gives_text_and_a_kept_draft() {
    let mut w = world_with(&[(0.2, 2.8)], &[]);
    let a = project(&w, "voice-a");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    say(&w, &f, 3.0);
    let t0 = Instant::now();
    w.until("the text", |w| text_of(w, &f).is_some());
    // the fake model answers at once: the delay is the app's own part
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    let evs = voice_events(&mut w, &f);
    // the level shows while recording (F16.8a: the button turns red with a timer and a meter)
    assert!(evs
        .iter()
        .any(|e| matches!(e, VoiceEvent::Recording { .. })));
    let Some(VoiceEvent::Text {
        target,
        text,
        audio,
        size,
        seconds,
        ..
    }) = text_of(&mut w, &f)
    else {
        unreachable!()
    };
    assert_eq!(target, "draft-1");
    assert_eq!(text, WORDS);
    assert!(audio.is_file() && size > 1000, "{audio:?}");
    assert!((2..=4).contains(&seconds), "{seconds}");
    // F16.8e: the draft is an audio attachment, and no prompt line names it
    let name = audio.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("voice-") && name.ends_with(".wav"),
        "{name}"
    );
    assert_eq!(
        am_core::attachment::kind_of_file(&audio),
        am_core::attachment::AttachmentKind::Audio
    );
    let att = am_core::attachment::Attachment {
        kind: am_core::attachment::AttachmentKind::Audio,
        name,
        path: audio.to_string_lossy().into_owned(),
        size: Some(size),
        source: None,
    };
    assert_eq!(am_core::attachment::prompt_block(&[att]), "");
    // F18.10b: one voice-input line, with numbers and no words
    std::thread::sleep(Duration::from_millis(300));
    let log = log_text(&a);
    assert!(log.contains("voice-input"), "{log}");
    assert!(!log.contains(WORDS));
    let _ = std::fs::remove_file(audio);
}

/// F16.8h: a hold under 0.3 seconds does nothing, silence gives "nothing" and no file.
#[test]
fn a_short_hold_and_silence_give_nothing_and_leave_no_file() {
    let mut w = world_with(&[], &[]);
    let a = project(&w, "voice-b");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    let before = drafts();
    say(&w, &f, 0.05);
    w.until("nothing for the short hold", |w| {
        voice_events(w, &f)
            .iter()
            .any(|e| matches!(e, VoiceEvent::Nothing { .. }))
    });
    let n = voice_events(&mut w, &f)
        .iter()
        .filter(|e| matches!(e, VoiceEvent::Nothing { .. }))
        .count();
    say(&w, &f, 2.0);
    w.until("nothing for the silence", |w| {
        voice_events(w, &f)
            .iter()
            .filter(|e| matches!(e, VoiceEvent::Nothing { .. }))
            .count()
            > n
    });
    assert!(text_of(&mut w, &f).is_none());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(drafts(), before, "no draft file is left");
}

fn drafts() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(am_engine::composer::drafts_dir())
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("voice-"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// F16.8f: Esc keeps no text and no file.
#[test]
fn escape_keeps_nothing() {
    let mut w = world_with(&[(0.2, 2.8)], &[]);
    let a = project(&w, "voice-c");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    let before = drafts();
    w.e.send(
        &f,
        EngineCommand::VoiceStart {
            target: "draft-1".into(),
        },
    );
    std::thread::sleep(Duration::from_secs(1));
    w.e.send(&f, EngineCommand::VoiceCancel);
    std::thread::sleep(Duration::from_millis(1200));
    assert!(text_of(&mut w, &f).is_none());
    assert_eq!(drafts(), before);
    // the microphone is free again
    say(&w, &f, 1.0);
    w.until("a text after the cancel", |w| text_of(w, &f).is_some());
}

/// F16.8g: no model, and a meeting that records, are refused with the reason.
#[test]
fn no_model_and_a_recording_meeting_refuse_voice_input() {
    let mut w = world();
    let a = project(&w, "voice-d");
    let f = w.open(&a);
    w.e.send(
        &f,
        EngineCommand::VoiceStart {
            target: "draft-1".into(),
        },
    );
    w.until("a refusal", |w| {
        voice_events(w, &f)
            .iter()
            .any(|e| matches!(e, VoiceEvent::Failed { reason } if reason.contains("speech model")))
    });
    w.use_model(&f, "fake-model");
    w.start(&f, "Standup");
    w.recording(&f);
    w.e.send(
        &f,
        EngineCommand::VoiceStart {
            target: "draft-1".into(),
        },
    );
    w.until("a refusal for the meeting", |w| {
        voice_events(w, &f).iter().any(
            |e| matches!(e, VoiceEvent::Failed { reason } if reason.contains("recording a meeting")),
        )
    });
    w.e.send(&f, EngineCommand::MeetingStop);
}

/// F16.8h: at the longest time the recording stops by itself and is transcribed.
#[test]
fn the_longest_time_stops_the_recording_and_transcribes_it() {
    let mut w = world_with(&[(0.2, 5.8)], &[]);
    let a = project(&w, "voice-e");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    let mut s = w.media.lock().settings().clone();
    s.voice_max_seconds = 2;
    w.e.send(&f, EngineCommand::MediaSet(Box::new(s)));
    std::thread::sleep(Duration::from_millis(200));
    w.e.send(
        &f,
        EngineCommand::VoiceStart {
            target: "draft-1".into(),
        },
    );
    // no VoiceStop is sent
    w.until("the text at the limit", |w| text_of(w, &f).is_some());
    let Some(VoiceEvent::Text { seconds, audio, .. }) = text_of(&mut w, &f) else {
        unreachable!()
    };
    assert!((1..=3).contains(&seconds), "{seconds}");
    let _ = std::fs::remove_file(audio);
}

/// M10-6: stopping a voice input (recorder join, WAV read, loading the voice detector, cutting) does
/// not stall the engine thread: another command is answered while the detector is still loading.
#[test]
fn stopping_a_voice_input_does_not_stall_the_engine_thread() {
    let mut w = world_with(&[(0.2, 2.8)], &[]);
    let a = project(&w, "voice-slow");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    VAD_MS.store(1500, Ordering::Relaxed);
    say(&w, &f, 1.5);
    w.drain();
    w.events.clear();
    let t0 = Instant::now();
    w.e.send(&f, EngineCommand::MediaSources);
    w.until("the sources", |w| {
        w.events.iter().any(|e| {
            matches!(
                &e.event,
                EngineEvent::Media(am_engine::MediaEvent::Sources(_))
            )
        })
    });
    let took = t0.elapsed();
    VAD_MS.store(0, Ordering::Relaxed);
    assert!(
        took < Duration::from_millis(1000),
        "engine stalled {took:?}"
    );
    // the text still arrives afterwards
    w.until("the text", |w| text_of(w, &f).is_some());
}
