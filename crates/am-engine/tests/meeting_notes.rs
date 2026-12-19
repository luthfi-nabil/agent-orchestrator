//! Milestone 10 notes tests (M10-B08): the notes temp, its checks and the proposed cards, with no
//! hardware (the sound is a WAV file, the speech model a fake backend, the temp a plain shell).
//!
//! Criteria covered: F18.6d F18.7a F18.7b F18.7c F18.7d F18.7e F18.7f F18.8a.
#![cfg(feature = "media")]
#![allow(dead_code)]

mod common;
use common::{shell_cmd, tmp};

use am_core::meeting::{FailedStep, MeetingFile, MeetingState};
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
        notes_limit: Duration::from_secs(NOTES_SECS.load(Ordering::Relaxed)),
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

/// The time limit of the notes temp for the next `world()` (seconds).
static NOTES_SECS: AtomicU64 = AtomicU64::new(1200);

const GOOD: &str = "# T\n\n## Summary\nWe met.\n\n## Decisions\nNone\n\n## Action items\nNone\n\n## Proposed cards\n\n```proposed-cards\n[{\"title\":\"Fix login\",\"detail\":\"the form\",\"assignee\":\"\",\"priority\":\"high\",\"at\":\"00:01:00\"},{\"title\":\"Write docs\"}]\n```\n\n## Links to cards and work\nNone\n\n## Open questions\nNone\n";

fn start_with_notes(w: &World, floor: &str, title: &str, notes: bool) {
    w.e.send(
        floor,
        EngineCommand::MeetingStart {
            title: title.into(),
            mode: MeetingMode::Audio,
            assist: Assist::After,
            source: None,
            notes,
            assistant: None,
        },
    );
}

/// Records about two seconds and stops; returns the id.
fn record(w: &mut World, floor: &str, p: &Path, title: &str, notes: bool) -> String {
    start_with_notes(w, floor, title, notes);
    w.recording(floor);
    std::thread::sleep(Duration::from_secs(2));
    w.e.send(floor, EngineCommand::MeetingStop);
    w.id_in(p)
}

fn no_temps(p: &Path) {
    let f = p.join(".agentmonitor").join("settings.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["tempsEnabled"] = serde_json::json!(false);
    std::fs::write(f, v.to_string()).unwrap();
}

fn layout(p: &Path) -> am_core::FloorLayout {
    am_core::FloorLayout::new(p)
}

/// The notes temp reports done to the user.
fn temp_done(p: &Path, temp: &str) {
    let out = layout(p).agent(temp).outbox();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join("d.json"),
        serde_json::json!({"to":"user","act":"done","subject":"notes","body":"written"})
            .to_string(),
    )
    .unwrap();
}

fn write_notes(p: &Path, id: &str, text: &str) {
    std::fs::write(p.join("meetings").join(id).join("notes.md"), text).unwrap();
}

fn temp_goal(w: &mut World, floor: &str) -> Option<String> {
    w.drain();
    w.events.iter().rev().find_map(|e| match &e.event {
        EngineEvent::Floor(v) if e.floor == floor => v
            .agents
            .iter()
            .find(|a| a.record.is_temp)
            .map(|a| a.record.goal.clone()),
        _ => None,
    })
}

fn until_notes_temp(w: &mut World, p: &Path, id: &str) -> String {
    let (pp, ii) = (p.to_path_buf(), id.to_owned());
    w.until("the notes temp", move |w| {
        let f = w.file(&pp, &ii);
        f.state == MeetingState::WritingNotes && f.notes.temp.is_some()
    });
    w.file(p, id).notes.temp.unwrap()
}

/// F18.7a F18.7b F18.7c F18.7f F18.8a F18.6d: the temp runs with the temps switch off, `done` with a
/// good `notes.md` finishes the step, cards are made once by the user's click.
#[test]
fn notes_temp_runs_outside_the_temps_switch_and_a_card_is_made_once() {
    let mut w = world();
    let a = project(&w, "notes-app");
    no_temps(&a);
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    // board files the notes temp must not touch
    std::fs::write(layout(&a).tasks(), r#"{"tasks":[]}"#).unwrap();
    std::fs::write(layout(&a).board_md(), "# plan\n").unwrap();
    let (t0, b0) = (
        std::fs::read(layout(&a).tasks()).unwrap(),
        std::fs::read(layout(&a).board_md()).unwrap(),
    );
    let id = record(&mut w, &f, &a, "Notes A", true);
    let temp = until_notes_temp(&mut w, &a, &id);
    assert_eq!(temp, "meeting-notes");
    // the brief names the files and the rules
    let goal = temp_goal(&mut w, &f).expect("the temp is on the floor");
    for must in [
        "transcript.md",
        "proposed-cards",
        "Do not change tasks.json",
        "## Open questions",
        "\"act\":\"done\"",
    ] {
        assert!(goal.contains(must), "{must} missing in {goal}");
    }
    assert!(goal.contains(a.join("meetings").join(&id).to_string_lossy().as_ref()));
    // a transcript exists while the notes are written
    assert!(a.join("meetings").join(&id).join("transcript.md").exists());
    let m = w.file(&a, &id);
    assert_eq!(m.notes.state, am_core::meeting::NotesState::Running);

    write_notes(&a, &id, GOOD);
    temp_done(&a, &temp);
    w.until_state(&a, &id, MeetingState::Done);
    let m = w.file(&a, &id);
    assert_eq!(m.notes.state, am_core::meeting::NotesState::Done);
    assert_eq!(m.proposals.len(), 2);
    assert_eq!(m.proposals[0].title, "Fix login");
    assert!(m.proposals.iter().all(|p| p.card.is_none()));
    // the temp is torn down
    assert!(!layout(&a).agent("meeting-notes").dir().exists());
    // F18.7f: the done report and one post for the user
    let posts = std::fs::read_to_string(layout(&a).chat_posts()).unwrap();
    assert!(posts.contains("\"tag\":\"done\""), "{posts}");
    assert!(posts.contains("Notes for Notes A are ready"), "{posts}");
    assert!(posts.contains(&format!("meeting:{id}")));
    // F18.7b: nothing on the board changed
    assert_eq!(std::fs::read(layout(&a).tasks()).unwrap(), t0);
    assert_eq!(std::fs::read(layout(&a).board_md()).unwrap(), b0);
    // F18.8a: the page carries the notes without a file open
    w.e.send(&f, EngineCommand::MeetingOpen { id: id.clone() });
    w.until("the detail", |w| {
        w.latest_detail(&f)
            .is_some_and(|d| d.notes_md.is_some_and(|n| n.contains("## Summary")))
    });
    // F18.7c: one click, one card, once
    w.e.send(
        &f,
        EngineCommand::MeetingCreateCard {
            id: id.clone(),
            index: 0,
        },
    );
    let (pp, ii) = (a.clone(), id.clone());
    w.until("the card key", move |w| {
        w.file(&pp, &ii).proposals[0].card.is_some()
    });
    let key = w.file(&a, &id).proposals[0].card.clone().unwrap();
    let board = am_core::board::Board::load(&layout(&a)).unwrap();
    let c = board.cards.iter().find(|c| c.id == key).expect("the card");
    assert_eq!(c.title, "Fix login");
    assert_eq!(c.status, am_core::board::Status::Todo);
    assert_eq!(
        c.extra.get("detail").and_then(|d| d.as_str()),
        Some("the form")
    );
    let notes = std::fs::read_to_string(a.join("meetings").join(&id).join("notes.md")).unwrap();
    assert!(notes.contains("## Cards created") && notes.contains(&format!("- {key}: Fix login")));
    w.e.send(
        &f,
        EngineCommand::MeetingCreateCard {
            id: id.clone(),
            index: 0,
        },
    );
    w.until("the second click is refused", |w| {
        w.refusals(&f).iter().any(|r| r.contains("already"))
    });
    let board = am_core::board::Board::load(&layout(&a)).unwrap();
    assert_eq!(board.cards.len(), 1, "no second card");
    // the other proposal still works and gets the next key
    w.e.send(
        &f,
        EngineCommand::MeetingCreateCard {
            id: id.clone(),
            index: 1,
        },
    );
    let (pp, ii) = (a.clone(), id.clone());
    w.until("the second proposal", move |w| {
        w.file(&pp, &ii).proposals[1].card.is_some()
    });
    assert_ne!(w.file(&a, &id).proposals[1].card.clone().unwrap(), key);
    assert!(log_text(&a).contains("meeting-card"));
    w.e.send(&f, EngineCommand::MeetingList);
    let id_for_list = id.clone();
    w.until("the list with card counts and size", move |w| {
        w.latest_list(&f).is_some_and(|l| {
            l.iter().any(|r| {
                r.id == id_for_list
                    && r.notes_wanted
                    && r.cards_created == 2
                    && r.cards_proposed == 2
                    && r.recording_bytes > 0
                    && !r.recording_deleted
            })
        })
    });
}

/// F18.7d F18.6d: a missing section fails the step with the transcript kept; "Write notes again"
/// starts a new temp.
#[test]
fn notes_with_a_missing_section_fail_and_write_again_starts_a_new_temp() {
    let mut w = world();
    let a = project(&w, "notes-b");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    let id = record(&mut w, &f, &a, "Notes B", true);
    let temp = until_notes_temp(&mut w, &a, &id);
    write_notes(&a, &id, "# T\n\n## Summary\nonly this\n");
    temp_done(&a, &temp);
    w.until_state(&a, &id, MeetingState::Failed);
    let m = w.file(&a, &id);
    assert_eq!(m.failed_step, Some(FailedStep::Notes));
    assert!(
        m.error.unwrap().contains("Decisions"),
        "names the missing section"
    );
    assert!(a.join("meetings").join(&id).join("transcript.md").exists());
    assert!(
        !layout(&a).agent(&temp).dir().exists(),
        "the temp is torn down"
    );
    // again: a new temp, the earlier text is set aside, then a good file finishes it
    w.e.send(&f, EngineCommand::MeetingNotes { id: id.clone() });
    let temp2 = until_notes_temp(&mut w, &a, &id);
    assert!(a
        .join("meetings")
        .join(&id)
        .join("notes-previous.md")
        .exists());
    assert!(!a.join("meetings").join(&id).join("notes.md").exists());
    write_notes(&a, &id, GOOD);
    temp_done(&a, &temp2);
    w.until_state(&a, &id, MeetingState::Done);
    assert_eq!(w.file(&a, &id).proposals.len(), 2);
}

/// F18.7d: no `done` within the limit.
#[test]
fn a_notes_temp_that_does_not_finish_is_torn_down_and_the_step_fails() {
    NOTES_SECS.store(2, Ordering::Relaxed);
    let mut w = world();
    NOTES_SECS.store(1200, Ordering::Relaxed);
    let a = project(&w, "notes-c");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    let id = record(&mut w, &f, &a, "Notes C", true);
    let temp = until_notes_temp(&mut w, &a, &id);
    w.until_state(&a, &id, MeetingState::Failed);
    let m = w.file(&a, &id);
    assert_eq!(m.failed_step, Some(FailedStep::Notes));
    assert!(m.notes.seconds >= 1, "{}", m.notes.seconds);
    assert!(m.error.unwrap().contains("20 minutes"));
    assert!(!layout(&a).agent(&temp).dir().exists());
}

/// M10-5: "Stop writing notes" tears the temp down and fails the notes step at once.
#[test]
fn stop_writing_notes_tears_the_temp_down_and_fails_the_step() {
    let mut w = world();
    let a = project(&w, "notes-stop");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    let id = record(&mut w, &f, &a, "Notes Stop", true);
    let temp = until_notes_temp(&mut w, &a, &id);
    w.e.send(&f, EngineCommand::MeetingStopStep { id: id.clone() });
    w.until_state(&a, &id, MeetingState::Failed);
    let m = w.file(&a, &id);
    assert_eq!(m.failed_step, Some(FailedStep::Notes));
    assert!(!layout(&a).agent(&temp).dir().exists(), "the temp is gone");
}

/// F18.7e: no tick, no temp; "Write notes" starts one later.
#[test]
fn without_the_tick_no_temp_runs_and_write_notes_starts_one_later() {
    let mut w = world();
    let a = project(&w, "notes-d");
    let f = w.open(&a);
    w.use_model(&f, "fake-model");
    let id = record(&mut w, &f, &a, "Notes D", false);
    w.until_state(&a, &id, MeetingState::Done);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!layout(&a).agent("meeting-notes").dir().exists());
    assert_eq!(
        w.file(&a, &id).notes.state,
        am_core::meeting::NotesState::None
    );
    assert!(temp_goal(&mut w, &f).is_none());
    w.e.send(&f, EngineCommand::MeetingNotes { id: id.clone() });
    let temp = until_notes_temp(&mut w, &a, &id);
    write_notes(&a, &id, GOOD);
    temp_done(&a, &temp);
    w.until_state(&a, &id, MeetingState::Done);
    // a meeting without a transcript gets a refusal
    w.e.send(
        &f,
        EngineCommand::MeetingNotes {
            id: "2000-01-01_none".into(),
        },
    );
    w.until("a refusal", |w| !w.refusals(&f).is_empty());
}
