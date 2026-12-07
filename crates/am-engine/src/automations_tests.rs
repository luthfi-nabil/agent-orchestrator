//! Milestone 8 (M8-B02): missions on a floor, driven with a clock the test moves.
#![allow(clippy::all)]

use crate::automations::MissionSave;
use crate::floor::Floor;
use crate::{EngineCommand, EngineConfig, EngineEvent, FloorEvent};
use am_core::automation::{Approval, AutomationStore, RunOutcome, Schedule};
use am_core::eventlog::{self, EventKind};
use am_core::queue::{ItemState, Queue, QueueSource};
use am_core::registry::NewAgent;
use am_core::FloorLayout;
use chrono::{DateTime, Duration, Utc};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static N: AtomicU64 = AtomicU64::new(0);

fn tmp(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-m8-{}-{}-{label}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

struct Rig {
    f: Option<Floor>,
    clock: Arc<Mutex<DateTime<Utc>>>,
    project: PathBuf,
    app: PathBuf,
    errors: Arc<Mutex<Vec<String>>>,
}

fn cfg(app: &Path, clock: &Arc<Mutex<DateTime<Utc>>>) -> EngineConfig {
    let c = clock.clone();
    EngineConfig {
        start_sessions: false,
        scan_every: 1,
        app_json: Some(app.join("app.json")),
        automations_dir: Some(app.to_path_buf()),
        clock: Some(Arc::new(move || *c.lock().unwrap())),
        ..EngineConfig::default()
    }
}

impl Rig {
    fn new() -> Rig {
        let project = tmp("proj");
        let app = tmp("app");
        let clock = Arc::new(Mutex::new(Utc::now()));
        let floor = project.join(".agentmonitor");
        std::fs::create_dir_all(&floor).unwrap();
        let settings = serde_json::json!({
            "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
            "providerCommands": { "fake": "cmd.exe" }
        });
        std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
        let mut r = Rig {
            f: None,
            clock,
            project,
            app,
            errors: Arc::default(),
        };
        r.open();
        r
    }

    fn open(&mut self) {
        let errors = self.errors.clone();
        let sink: crate::floor::EventSink = Arc::new(move |e: FloorEvent| {
            if let EngineEvent::Error(m) = e.event {
                errors.lock().unwrap().push(m);
            }
        });
        let f = Floor::open(
            "f1".into(),
            self.project.clone(),
            cfg(&self.app, &self.clock),
            sink,
            Arc::new(Mutex::new(HashMap::new())),
            Arc::default(),
            true,
        )
        .expect("open floor");
        self.f = Some(f);
    }

    /// Close the floor (releases the lock) and open it again: an app restart.
    fn restart(&mut self) {
        {
            let mut old = self.f.take().unwrap();
            old.close();
        }
        self.open();
    }

    fn f(&mut self) -> &mut Floor {
        self.f.as_mut().unwrap()
    }
    fn layout(&self) -> FloorLayout {
        FloorLayout::new(&self.project)
    }
    fn advance(&self, d: Duration) {
        let mut c = self.clock.lock().unwrap();
        *c += d;
    }
    fn tick(&mut self) {
        self.f().tick();
    }
    fn cmd(&mut self, c: EngineCommand) {
        self.f().handle(c);
        self.f().tick();
    }
    fn add_mission(&mut self, label: &str, to: &str, minutes: u32) -> String {
        self.cmd(EngineCommand::MissionSave(MissionSave {
            id: None,
            label: label.into(),
            to: to.into(),
            body: "Run your board update.".into(),
            schedule: Schedule::Interval {
                every_minutes: minutes,
            },
            enabled: true,
        }));
        self.store().missions.last().unwrap().id.clone()
    }
    fn store(&mut self) -> AutomationStore {
        self.f().automations_view();
        let folder = self.project.to_string_lossy().into_owned();
        AutomationStore::load(
            &am_core::automation::store_path(&self.app, &folder),
            &folder,
        )
        .unwrap()
    }
    fn queue(&self, agent: &str) -> Queue {
        Queue::load(&self.layout(), agent).unwrap()
    }
    fn errors(&self) -> Vec<String> {
        self.errors.lock().unwrap().clone()
    }
    fn mission_events(&self, action: &str) -> usize {
        eventlog::read_all(&self.layout())
            .unwrap()
            .iter()
            .filter(|e| e.kind == EventKind::Mission && e.data["action"] == action)
            .count()
    }
}

fn automation_items(q: &Queue) -> Vec<String> {
    q.items
        .iter()
        .filter(|i| i.source == QueueSource::Automation)
        .map(|i| i.text.clone().unwrap_or_default())
        .collect()
}

// F10.1a, F10.1c
#[test]
fn an_interval_mission_puts_one_item_in_the_queue_when_due() {
    let mut r = Rig::new();
    r.add_mission("Board update", "", 60);
    assert!(r.errors().is_empty(), "{:?}", r.errors());
    r.tick();
    assert!(automation_items(&r.queue("lead")).is_empty(), "not due yet");
    r.advance(Duration::minutes(60) + Duration::seconds(10));
    r.tick();
    assert_eq!(
        automation_items(&r.queue("lead")),
        ["[mission Board update] Run your board update."]
    );
    let m = r.store().missions[0].clone();
    assert_eq!(m.last_run.as_ref().unwrap().outcome, RunOutcome::Queued);
    assert!(m.pending.is_none());
    assert_eq!(r.mission_events("run"), 1);
    // no double run in the same tick round
    r.tick();
    assert_eq!(automation_items(&r.queue("lead")).len(), 1);
    // the item is a normal prompt typed when idle
    let item = &r.queue("lead").items[0];
    assert_eq!(item.state, ItemState::Queued);
}

// F10.1c: edit, switch off, remove take effect with no restart
#[test]
fn edits_switch_and_remove_take_effect_at_once() {
    let mut r = Rig::new();
    let id = r.add_mission("A", "", 60);
    r.cmd(EngineCommand::MissionSave(MissionSave {
        id: Some(id.clone()),
        label: "A".into(),
        to: "".into(),
        body: "x".into(),
        schedule: Schedule::Interval { every_minutes: 60 },
        enabled: false,
    }));
    r.advance(Duration::minutes(61));
    r.tick();
    assert!(
        automation_items(&r.queue("lead")).is_empty(),
        "switched off"
    );
    assert!(
        r.store().missions[0].pending.is_none(),
        "an off mission never becomes pending"
    );
    r.cmd(EngineCommand::MissionRemove(id));
    assert!(r.store().missions.is_empty());
}

// F10.1d
#[test]
fn a_run_is_skipped_while_the_previous_one_is_still_queued() {
    let mut r = Rig::new();
    r.add_mission("A", "", 15);
    r.advance(Duration::minutes(16));
    r.tick();
    r.advance(Duration::minutes(15));
    r.tick();
    assert_eq!(automation_items(&r.queue("lead")).len(), 1, "no pile-up");
    let m = r.store().missions[0].clone();
    assert_eq!(
        m.last_run.as_ref().unwrap().outcome,
        RunOutcome::SkippedPreviousQueued
    );
    assert_eq!(r.mission_events("skip"), 1);
    // once the item is done a new run is delivered again
    let layout = r.layout();
    let mut q = r.queue("lead");
    let id = q.items[0].id.clone();
    q.mark_delivering(&id).unwrap();
    q.mark_delivered(&id).unwrap();
    q.save(&layout, "lead").unwrap();
    // the floor holds its own copy of the queue: reload by restarting
    r.restart();
    r.advance(Duration::minutes(15));
    r.tick();
    assert_eq!(automation_items(&r.queue("lead")).len(), 2);
}

// F10.1e: failed runs and the single note
#[test]
fn a_missing_or_archived_target_fails_with_one_note() {
    let mut r = Rig::new();
    r.add_mission("A", "ghost", 15);
    for _ in 0..3 {
        r.advance(Duration::minutes(16));
        r.tick();
    }
    let m = r.store().missions[0].clone();
    assert_eq!(m.last_run.as_ref().unwrap().outcome, RunOutcome::Failed);
    assert!(m
        .last_run
        .as_ref()
        .unwrap()
        .detail
        .as_deref()
        .unwrap()
        .contains("ghost"));
    assert_eq!(r.mission_events("fail"), 3);
    let notes = std::fs::read_dir(r.layout().agent("lead").inbox())
        .unwrap()
        .flatten()
        .filter(|e| {
            std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("Mission \\\"A\\\" failed"))
        })
        .count();
    assert_eq!(notes, 1, "one note per streak");

    // archived target
    let mut r = Rig::new();
    r.cmd(EngineCommand::CreateAgent(NewAgent {
        name: "api-dev".into(),
        cwd: r.project.clone(),
        provider: "fake".into(),
        model: "m".into(),
        role: "worker".into(),
        goal: "work".into(),
        ..Default::default()
    }));
    let id = r
        .f()
        .registry
        .agents
        .iter()
        .find(|a| a.name == "api-dev")
        .unwrap()
        .id
        .clone();
    r.cmd(EngineCommand::ArchiveAgent(id.clone()));
    r.add_mission("B", &id, 15);
    r.advance(Duration::minutes(16));
    r.tick();
    let m = r.store().missions[0].clone();
    assert_eq!(m.last_run.as_ref().unwrap().outcome, RunOutcome::Failed);
    assert!(m.last_run.unwrap().detail.unwrap().contains("archived"));
}

// F10.1e: target temp
#[test]
fn a_temp_target_makes_a_spawn_request_or_fails_when_temps_are_off() {
    let mut r = Rig::new();
    r.add_mission("T", "temp", 15);
    r.advance(Duration::minutes(16));
    r.tick();
    let m = r.store().missions[0].clone();
    let last = m.last_run.unwrap();
    assert_eq!(last.outcome, RunOutcome::Queued, "{last:?}");
    let file = r
        .layout()
        .agent("lead")
        .spawn_requests()
        .join(last.item.unwrap());
    let req: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(req["objective"], "[mission T] Run your board update.");

    let mut r = Rig::new();
    let mut s = r.f().settings.clone();
    s.temps_enabled = false;
    r.f().settings = s;
    r.add_mission("T", "temp", 15);
    r.advance(Duration::minutes(16));
    r.tick();
    let last = r.store().missions[0].last_run.clone().unwrap();
    assert_eq!(last.outcome, RunOutcome::Failed);
    assert_eq!(last.detail.as_deref(), Some("temps are off"));
}

// F10.4a, F10.4b, F10.4f: a mission due while the app was closed
#[test]
fn a_mission_due_while_closed_is_pending_and_run_now_delivers_one_run() {
    let mut r = Rig::new();
    let id = r.add_mission("A", "", 60);
    let due_before = r.store().missions[0].next_due_at.clone();
    {
        let mut old = r.f.take().unwrap();
        old.close();
    }
    r.advance(Duration::hours(5)); // the app was closed over 5 due times
    r.open();
    r.tick();
    let m = r.store().missions[0].clone();
    let p = m.pending.clone().expect("pending");
    assert_eq!(p.due_at, due_before);
    assert_eq!(p.missed, 5);
    assert!(
        automation_items(&r.queue("lead")).is_empty(),
        "nothing delivered"
    );
    assert_eq!(r.f().automations_view().pending_count, 1);
    // the mark survives a restart (F10.4f)
    r.restart();
    assert!(r.store().missions[0].pending.is_some());
    let timetable = r.store().missions[0].next_due_at.clone();
    r.cmd(EngineCommand::MissionRunNow(id));
    assert_eq!(
        automation_items(&r.queue("lead")).len(),
        1,
        "exactly one run"
    );
    let m = r.store().missions[0].clone();
    assert!(m.pending.is_none());
    assert_eq!(m.next_due_at, timetable, "the timetable is unchanged");
}

// F10.4c
#[test]
fn skip_delivers_nothing_and_clears_the_mark() {
    let mut r = Rig::new();
    let id = r.add_mission("A", "", 60);
    r.advance(Duration::hours(3));
    r.tick();
    assert!(r.store().missions[0].pending.is_some());
    r.cmd(EngineCommand::MissionSkip(id.clone()));
    let m = r.store().missions[0].clone();
    assert!(m.pending.is_none());
    assert_eq!(m.last_run.unwrap().outcome, RunOutcome::SkippedByUser);
    assert!(automation_items(&r.queue("lead")).is_empty());
    assert_eq!(r.mission_events("skip"), 1);
    // skipping a mission that is not pending is an error, nothing changes
    r.cmd(EngineCommand::MissionSkip(id));
    assert!(!r.errors().is_empty());
}

// F10.4d: late by more than 5 minutes is pending; within 5 minutes runs normally
#[test]
fn five_minutes_late_runs_and_later_is_pending() {
    let mut r = Rig::new();
    r.add_mission("A", "", 60);
    r.advance(Duration::minutes(60) + Duration::minutes(4));
    r.tick();
    assert_eq!(automation_items(&r.queue("lead")).len(), 1);
    assert!(r.store().missions[0].pending.is_none());

    let mut r = Rig::new();
    r.add_mission("A", "", 60);
    r.advance(Duration::minutes(60) + Duration::minutes(6)); // a sleeping PC
    r.tick();
    assert!(automation_items(&r.queue("lead")).is_empty());
    assert_eq!(r.store().missions[0].pending.as_ref().unwrap().missed, 1);
}

// F10.4e
#[test]
fn an_unanswered_pending_mark_is_superseded_by_the_next_regular_run() {
    let mut r = Rig::new();
    r.add_mission("A", "", 60);
    r.advance(Duration::minutes(70));
    r.tick();
    assert!(r.store().missions[0].pending.is_some());
    // the next regular time passes on time
    let due: DateTime<Utc> =
        am_core::automation::parse_time(&r.store().missions[0].next_due_at).unwrap();
    *r.clock.lock().unwrap() = due + Duration::seconds(5);
    r.tick();
    let m = r.store().missions[0].clone();
    assert!(m.pending.is_none());
    assert_eq!(automation_items(&r.queue("lead")).len(), 1);
    assert!(m.runs.iter().any(|x| x.outcome == RunOutcome::Superseded));
    assert_eq!(m.runs[0].outcome, RunOutcome::Queued);
    assert_eq!(r.mission_events("superseded"), 1);
}

// F10.4g
#[test]
fn waiting_and_refused_missions_never_become_pending() {
    let mut r = Rig::new();
    r.add_mission("A", "", 60);
    r.f().automations.store.missions[0].approval = Approval::Waiting;
    r.advance(Duration::hours(3));
    r.tick();
    assert!(r.f().automations.store.missions[0].pending.is_none());
    r.f().automations.store.missions[0].approval = Approval::Refused;
    r.advance(Duration::hours(3));
    r.tick();
    assert!(r.f().automations.store.missions[0].pending.is_none());
    assert!(automation_items(&r.queue("lead")).is_empty());
}

// F10.1f: the due time survives a restart; an interval is not restarted
#[test]
fn the_due_time_survives_a_restart() {
    let mut r = Rig::new();
    r.add_mission("A", "", 60);
    let due = r.store().missions[0].next_due_at.clone();
    r.advance(Duration::minutes(30));
    r.restart();
    r.tick();
    assert_eq!(r.store().missions[0].next_due_at, due);
    r.advance(Duration::minutes(31));
    r.tick();
    assert_eq!(automation_items(&r.queue("lead")).len(), 1);
}

// R7: a clock set back
#[test]
fn a_clock_set_back_does_not_freeze_a_mission() {
    let mut r = Rig::new();
    r.add_mission("A", "", 60);
    r.advance(Duration::minutes(30));
    r.tick();
    // the PC clock goes back 3 days, then time passes an hour
    r.advance(-Duration::days(3));
    r.tick();
    r.advance(Duration::minutes(61));
    r.tick();
    assert_eq!(automation_items(&r.queue("lead")).len(), 1);
}

// F10.1n: the floor copy
#[test]
fn the_floor_copy_matches_the_store_and_an_edit_is_put_back() {
    let mut r = Rig::new();
    let copy = r.layout().automations_copy();
    r.tick();
    assert!(!copy.exists(), "no file while there is nothing to show");
    r.add_mission("A", "", 60);
    let text = std::fs::read_to_string(&copy).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["missions"][0]["label"], "A");
    assert!(v["missions"][0]["runs"].as_array().unwrap().is_empty());
    // F10.5g: an agent edits the copy to add a mission
    let mut forged: serde_json::Value = v.clone();
    forged["missions"][0]["label"] = "Forged".into();
    let first = forged["missions"][0].clone();
    forged["missions"].as_array_mut().unwrap().push(first);
    std::fs::write(&copy, forged.to_string()).unwrap();
    r.tick();
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        text,
        "restored within one scan"
    );
    assert_eq!(
        r.store().missions.len(),
        1,
        "no mission was added by the edit"
    );
    let restored = eventlog::read_all(&r.layout())
        .unwrap()
        .iter()
        .filter(|e| e.kind == EventKind::Connection && e.data["action"] == "mirror-restored")
        .count();
    assert_eq!(restored, 1);
    // an edit of an empty floor's copy is also removed back to the store
    let mut r2 = Rig::new();
    std::fs::write(
        r2.layout().automations_copy(),
        r#"{"missions":[{"id":"m_x"}]}"#,
    )
    .unwrap();
    r2.tick();
    let c: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(r2.layout().automations_copy()).unwrap())
            .unwrap();
    assert!(c["missions"].as_array().unwrap().is_empty());
}

// F10.1n: history and the store file
#[test]
fn history_keeps_twenty_runs_across_a_restart() {
    let mut r = Rig::new();
    r.add_mission("A", "ghost", 15); // fails each time: no queue pile-up to skip
    for _ in 0..25 {
        r.advance(Duration::minutes(16));
        r.tick();
    }
    r.restart();
    let m = r.store().missions[0].clone();
    assert_eq!(m.runs.len(), 20);
    assert_eq!(m.created_by, "user");
}

// F10.3d, F10.3f: a secret never reaches the log; its use is logged by name
#[test]
fn secrets_are_masked_and_a_use_is_logged_by_name_only() {
    let mut r = Rig::new();
    let store = crate::secrets::MemoryStore::new();
    let secrets = Arc::new(crate::secrets::Secrets::new(
        Arc::new(store.clone()),
        r.app.join("app.json"),
    ));
    // a floor with this secret manager
    {
        let mut old = r.f.take().unwrap();
        old.close();
    }
    let errors = r.errors.clone();
    let mut c = cfg(&r.app, &r.clock);
    c.secrets = Some(secrets.clone());
    let sink: crate::floor::EventSink = Arc::new(move |e: FloorEvent| {
        if let EngineEvent::Error(m) = e.event {
            errors.lock().unwrap().push(m);
        }
    });
    r.f = Some(
        Floor::open(
            "f1".into(),
            r.project.clone(),
            c,
            sink,
            Arc::new(Mutex::new(HashMap::new())),
            Arc::default(),
            true,
        )
        .unwrap(),
    );
    r.tick();
    r.cmd(EngineCommand::SecretSave {
        name: "MY_TOKEN".into(),
        value: crate::Redacted("tok-value-777777".into()),
    });
    r.cmd(EngineCommand::SecretSave {
        name: "short".into(),
        value: crate::Redacted("x".into()),
    });
    assert!(
        !r.errors().is_empty(),
        "a bad name and a short value are refused"
    );
    assert_eq!(r.f().secrets_view().secrets[0].name, "MY_TOKEN");
    // the helper runs inside the lead's terminal: it writes the use line
    let lead_dir = r.layout().agent("lead").dir().to_path_buf();
    let cmd: Vec<String> = if cfg!(windows) {
        vec![
            "run".into(),
            "MY_TOKEN".into(),
            "--".into(),
            "cmd".into(),
            "/c".into(),
            "echo hi".into(),
        ]
    } else {
        vec![
            "run".into(),
            "MY_TOKEN".into(),
            "--".into(),
            "sh".into(),
            "-c".into(),
            "echo hi".into(),
        ]
    };
    let (mut o, mut e) = (vec![], vec![]);
    crate::secrets::run_helper_with(
        &store,
        &r.app.join("app.json"),
        &cmd,
        Some(&lead_dir),
        &mut o,
        &mut e,
    );
    r.tick();
    r.tick();
    let ev = eventlog::read_all(&r.layout()).unwrap();
    let uses: Vec<_> = ev
        .iter()
        .filter(|x| x.kind == EventKind::Secret && x.data["action"] == "use")
        .collect();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].agent.as_deref(), Some("lead"));
    assert_eq!(uses[0].data["names"][0], "MY_TOKEN");
    // a value in an agent message subject or anywhere in the log is masked
    r.f().log(
        EventKind::Message,
        Some("lead"),
        serde_json::json!({"subject": "tok-value-777777"}),
    );
    let raw = std::fs::read_to_string(r.layout().log()).unwrap();
    assert!(!raw.contains("tok-value-777777"), "{raw}");
    assert!(raw.contains("\"action\":\"save\""));
    // F10.3a: the value is in no file under the floor or the app folder
    for dir in [r.project.clone(), r.app.clone()] {
        assert!(!tree_contains(&dir, "tok-value-777777"), "found in {dir:?}");
    }
    eventlog::unregister_mask("tok-value-777777");
}

fn tree_contains(dir: &Path, needle: &str) -> bool {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            if tree_contains(&p, needle) {
                return true;
            }
        } else if std::fs::read(&p).is_ok_and(|b| String::from_utf8_lossy(&b).contains(needle)) {
            return true;
        }
    }
    false
}
