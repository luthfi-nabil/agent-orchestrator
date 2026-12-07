//! Milestone 9 (H2a, H2d): an engine error reaches the UI with a code, a severity and the agent,
//! and is one `error` line in `log.jsonl`.

mod common;

use am_core::eventlog::{self, EventKind};
use am_engine::{EngineCommand, EngineEvent};
use common::*;

#[test]
fn an_unknown_agent_gives_a_coded_fault_and_one_log_line() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    r.h.send(EngineCommand::InstallSkill {
        agent: "nobody".into(),
        source: p.clone(),
        replace: false,
    });
    r.wait("fault arrives", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Fault(f) if f.code == "floor.unknown_agent"))
    });
    let f = r
        .events
        .iter()
        .find_map(|e| match e {
            EngineEvent::Fault(f) if f.code == "floor.unknown_agent" => Some(f.clone()),
            _ => None,
        })
        .unwrap();
    assert!(am_core::errcode::known(&f.code));
    assert_eq!(f.severity, am_core::errcode::Severity::Error);
    assert!(f.text.contains("nobody"));
    // the same failure is still sent as text for the old UI
    assert!(r.errors().iter().any(|t| t.contains("nobody")));
    let lines = eventlog::read_all(r.h.layout()).unwrap();
    let n = lines
        .iter()
        .filter(|e| e.kind == EventKind::Error && e.data["code"] == "floor.unknown_agent")
        .count();
    assert_eq!(n, 1);
    r.h.shutdown();
}
