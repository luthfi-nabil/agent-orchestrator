//! M5-B00 (I5): event log kinds added in M5 (`archive`, `restore`, `settings`, `temp-held`,
//! `pause`, `resume`, `app-stop`) land in `log.jsonl` when those actions happen.

mod common;

use am_core::eventlog::{self, EventKind};
use am_engine::EngineCommand;
use common::{project, Rig};
use serde_json::json;

#[test]
fn m5_b00_eventlog_kinds_written_on_actions() {
    let p = project();
    let mut r = Rig::open(&p);
    let layout = r.h.layout().clone();

    r.wait("lead running", |r| r.running("lead"));

    // 1. pause & resume
    r.h.send(EngineCommand::QueuePause("lead".into()));
    r.wait("lead paused", |r| r.queue("lead").is_some_and(|q| q.paused));
    r.h.send(EngineCommand::QueueResume("lead".into()));
    r.wait("lead resumed", |r| {
        r.queue("lead").is_some_and(|q| !q.paused)
    });

    // 2. settings & temp-held
    r.h.send(EngineCommand::SetTemps {
        enabled: false,
        max: 2,
    });
    r.wait("temps disabled in settings", |r| {
        !r.view().settings.temps_enabled
    });

    let req = json!({
        "objective": "held job",
        "cwd": p,
        "isolate": false
    });
    std::fs::write(layout.spawn_requests().join("held.json"), req.to_string()).unwrap();
    r.wait("held request appears", |r| !r.view().held.is_empty());

    // 3. archive & restore
    r.create("worker", "fake");
    r.wait("worker running", |r| r.running("worker"));
    r.h.send(EngineCommand::ArchiveAgent("worker".into()));
    r.wait("worker archived", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "worker" && a.record.archived)
    });
    r.h.send(EngineCommand::RestoreAgent("worker".into()));
    r.wait("worker restored", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "worker" && !a.record.archived)
    });

    // 4. app-stop on shutdown
    r.h.shutdown();

    let events = eventlog::read_all(&layout).unwrap();
    let has = |k: EventKind| events.iter().any(|e| e.kind == k);

    assert!(has(EventKind::Pause), "expected `pause` in log.jsonl");
    assert!(has(EventKind::Resume), "expected `resume` in log.jsonl");
    assert!(has(EventKind::Settings), "expected `settings` in log.jsonl");
    assert!(
        has(EventKind::TempHeld),
        "expected `temp-held` in log.jsonl"
    );
    assert!(has(EventKind::Archive), "expected `archive` in log.jsonl");
    assert!(has(EventKind::Restore), "expected `restore` in log.jsonl");
    assert!(has(EventKind::AppStop), "expected `app-stop` in log.jsonl");
}
