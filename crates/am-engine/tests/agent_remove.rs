//! Milestone 18: removing an archived agent for good, and the refusals.

mod common;

use am_core::eventlog::{self, EventKind};
use am_core::registry::Registry;
use am_engine::EngineCommand;
use common::*;

fn archived_ann() -> (std::path::PathBuf, Rig) {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.wait("ann", |r| r.running("ann"));
    r.h.send(EngineCommand::ArchiveAgent("ann".into()));
    r.wait("archived", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.record.archived)
    });
    (p, r)
}

#[test]
fn removing_an_archived_agent_deletes_record_folder_and_persists() {
    let (p, mut r) = archived_ann();
    let dir = r.h.layout().agent("ann").dir().to_path_buf();
    assert!(dir.exists());
    r.h.send(EngineCommand::RemoveAgent("ann".into()));
    r.wait("gone from the view", |r| {
        !r.view().agents.iter().any(|a| a.record.id == "ann")
    });
    assert!(!dir.exists(), "agents/ann/ must be deleted");
    let layout = r.h.layout().clone();
    assert!(Registry::load(&layout).unwrap().get("ann").is_none());
    assert!(Registry::load(&layout).unwrap().get("lead").is_some());
    r.h.shutdown();
    let events = eventlog::read_all(&layout).unwrap();
    assert!(events
        .iter()
        .any(|e| e.kind == EventKind::Remove && e.agent.as_deref() == Some("ann")));
    // reopen: still gone
    let mut r2 = Rig::open(&p);
    r2.wait("lead", |r| r.running("lead"));
    assert!(!r2.view().agents.iter().any(|a| a.record.id == "ann"));
    assert!(!r2.h.layout().agent("ann").dir().to_path_buf().exists());
    r2.h.shutdown();
}

#[test]
fn removing_a_non_archived_agent_is_refused_and_keeps_everything() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.wait("ann", |r| r.running("ann"));
    let dir = r.h.layout().agent("ann").dir().to_path_buf();
    r.h.send(EngineCommand::RemoveAgent("ann".into()));
    let f = fault_with(&mut r, "floor.agent_remove");
    assert_eq!(f.agent.as_deref(), Some("ann"));
    assert!(dir.exists());
    assert!(r.view().agents.iter().any(|a| a.record.id == "ann"));
    assert!(Registry::load(r.h.layout()).unwrap().get("ann").is_some());
    r.h.shutdown();
}

#[test]
fn removing_lead_or_a_missing_agent_is_refused() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead", |r| r.running("lead"));
    r.h.send(EngineCommand::RemoveAgent("lead".into()));
    let f = fault_with(&mut r, "floor.agent_remove");
    assert_eq!(f.agent.as_deref(), Some("lead"));
    assert!(r.h.layout().agent("lead").dir().to_path_buf().exists());
    r.events.clear();
    r.h.send(EngineCommand::RemoveAgent("nobody".into()));
    let f = fault_with(&mut r, "floor.agent_remove");
    assert_eq!(f.agent.as_deref(), Some("nobody"));
    assert!(Registry::load(r.h.layout()).unwrap().get("lead").is_some());
    r.h.shutdown();
}

#[test]
fn removing_an_agent_drops_its_budget_entry_from_usage_json() {
    let (p, mut r) = archived_ann();
    r.h.send(EngineCommand::Guard(am_engine::GuardCommand::AgentLimit {
        agent: "ann".into(),
        limit: Some(10_000),
    }));
    let layout = r.h.layout().clone();
    r.wait("limit saved", |_| {
        std::fs::read_to_string(layout.usage()).is_ok_and(|t| t.contains("\"ann\""))
    });
    r.h.send(EngineCommand::RemoveAgent("ann".into()));
    r.wait("usage.json drops ann", |_| {
        std::fs::read_to_string(layout.usage()).is_ok_and(|t| !t.contains("\"ann\""))
    });
    r.h.shutdown();
    let mut r2 = Rig::open(&p);
    r2.wait("lead", |r| r.running("lead"));
    let t = std::fs::read_to_string(layout.usage()).unwrap_or_default();
    assert!(!t.contains("\"ann\""));
    r2.h.shutdown();
}
