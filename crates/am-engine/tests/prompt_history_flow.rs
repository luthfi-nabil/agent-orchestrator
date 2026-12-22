//! M14.2 prompt history persistence and recovery flow tests (AC-5).

mod common;
use common::*;

use am_core::queue::{Delivery, ItemState};
use am_engine::{EngineCommand, EngineConfig, EngineEvent};
use std::time::Duration;

fn history_events(r: &mut Rig, target: &str) -> Vec<Vec<String>> {
    r.drain();
    r.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::PromptHistory { target: t, entries } if t == target => {
                Some(entries.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn prompt_history_persists_across_reopen_for_send_steer_and_chat() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");

    // 1. Composer Send (Idle) + duplicate + Steer (Now)
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "  echo FIRST_HIST  ".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("first prompt queued", |r| {
        !history_events(r, "ann").is_empty()
    });
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo SECOND_HIST".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("second prompt history", |r| {
        history_events(r, "ann")
            .last()
            .is_some_and(|v| v.len() == 2)
    });
    // Steer with duplicate of first prompt moves it to most recent.
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo FIRST_HIST".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("steer dedup moves first to most recent", |r| {
        history_events(r, "ann").last().is_some_and(|v| {
            v == &vec![
                "echo SECOND_HIST".to_string(),
                "echo FIRST_HIST".to_string(),
            ]
        })
    });

    // Wait for queue to finish delivering before closing.
    r.wait("ann settled", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .all(|i| i.item.state != ItemState::Delivering)
        })
    });

    // 2. Chat post + thread reply
    r.h.send(EngineCommand::ChatPost {
        to: vec!["ann".into()],
        text: "chat prompt one".into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: None,
    });
    r.wait("chat prompt history recorded", |r| {
        history_events(r, "chat")
            .last()
            .is_some_and(|v| v == &vec!["chat prompt one".to_string()])
    });

    // Close and reopen floor, then verify PromptHistoryLoad restores both histories from disk.
    r.h.shutdown();
    std::thread::sleep(Duration::from_millis(80));

    let mut r2 = Rig::open_with(
        &p,
        EngineConfig {
            start_sessions: false,
            ..cfg()
        },
    );
    r2.h.send(EngineCommand::PromptHistoryLoad("ann".into()));
    r2.h.send(EngineCommand::PromptHistoryLoad("chat".into()));
    r2.wait("reopened history loaded for ann and chat", |r| {
        !history_events(r, "ann").is_empty() && !history_events(r, "chat").is_empty()
    });
    assert_eq!(
        history_events(&mut r2, "ann").last().unwrap(),
        &vec![
            "echo SECOND_HIST".to_string(),
            "echo FIRST_HIST".to_string()
        ]
    );
    assert_eq!(
        history_events(&mut r2, "chat").last().unwrap(),
        &vec!["chat prompt one".to_string()]
    );
    r2.h.shutdown();
}

#[test]
fn corrupt_prompt_history_is_quarantined_on_floor_open() {
    let p = project();
    let layout = am_core::FloorLayout::new(&p);
    std::fs::create_dir_all(layout.chat_dir()).unwrap();
    std::fs::write(layout.chat_prompt_history(), "{ broken json").unwrap();
    let agent_hist = layout.agent("lead").prompt_history();
    std::fs::create_dir_all(agent_hist.parent().unwrap()).unwrap();
    std::fs::write(&agent_hist, "{ also broken").unwrap();

    let mut r = Rig::open_with(
        &p,
        EngineConfig {
            start_sessions: false,
            ..cfg()
        },
    );
    r.h.send(EngineCommand::PromptHistoryLoad("chat".into()));
    r.h.send(EngineCommand::PromptHistoryLoad("lead".into()));
    r.wait("empty history after quarantine", |r| {
        !history_events(r, "chat").is_empty() && !history_events(r, "lead").is_empty()
    });
    assert!(history_events(&mut r, "chat").last().unwrap().is_empty());
    assert!(history_events(&mut r, "lead").last().unwrap().is_empty());
    r.h.shutdown();
}
