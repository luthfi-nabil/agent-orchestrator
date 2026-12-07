//! Milestone 9 (H6d): the "Retry" command of a screen whose data could not load. Each target
//! reads its data again from disk and sends the screen's event; a failure that remains is a
//! fault again.

mod common;

use am_core::automation;
use am_engine::{EngineCommand, EngineConfig, EngineEvent, RetryTarget};
use common::*;

fn last_board_error(r: &mut Rig) -> Option<Option<String>> {
    r.drain();
    r.events.iter().rev().find_map(|e| match e {
        EngineEvent::Board(b) => Some(b.error.clone()),
        _ => None,
    })
}

#[test]
fn retry_board_reads_tasks_json_again_and_clears_the_error() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    let tasks = p.join(".agentmonitor").join("tasks.json");
    std::fs::write(&tasks, "{ this is not json").unwrap();
    r.h.send(EngineCommand::Retry(RetryTarget::Board));
    r.wait("board error shown", |r| {
        matches!(last_board_error(r), Some(Some(_)))
    });
    fault_with(&mut r, "board.tasks_file");
    std::fs::write(&tasks, "{\n  \"tasks\": []\n}\n").unwrap();
    r.h.send(EngineCommand::Retry(RetryTarget::Board));
    r.wait("board error gone", |r| {
        matches!(last_board_error(r), Some(None))
    });
    r.h.shutdown();
}

#[test]
fn retry_memory_sends_the_view_and_an_unknown_agent_is_a_fault() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    r.events.clear();
    r.h.send(EngineCommand::Retry(RetryTarget::Memory("lead".into())));
    r.wait("memory event", |r| {
        r.drain();
        r.events.iter().any(|e| matches!(e, EngineEvent::Memory(_)))
    });
    r.h.send(EngineCommand::Retry(RetryTarget::Memory("nobody".into())));
    fault_with(&mut r, "floor.unknown_agent");
    r.h.shutdown();
}

#[test]
fn retry_automations_reads_a_broken_store_again() {
    let p = project();
    let app = tmp("app");
    let store = automation::store_path(&app, &p.to_string_lossy());
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    std::fs::write(&store, "{ not json").unwrap();
    let mut r = Rig::open_with(
        &p,
        EngineConfig {
            automations_dir: Some(app),
            ..cfg()
        },
    );
    r.wait("lead running", |r| r.running("lead"));
    fault_with(&mut r, "automations.load");
    // still broken: Retry reports it again
    r.events.clear();
    r.h.send(EngineCommand::Retry(RetryTarget::Automations));
    fault_with(&mut r, "automations.load");
    // repaired: Retry sends the view and no new fault
    std::fs::remove_file(&store).unwrap();
    r.events.clear();
    r.h.send(EngineCommand::Retry(RetryTarget::Automations));
    r.wait("automations event", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Automations(_)))
    });
    assert!(!r
        .events
        .iter()
        .any(|e| matches!(e, EngineEvent::Fault(f) if f.code == "automations.load")));
    r.h.shutdown();
}
