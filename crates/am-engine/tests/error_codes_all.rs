//! Milestone 9 (H2b): every error code that a user command can reach is raised by a test, with
//! the code in the table and the agent when there is one. Codes that only a failing disk or a
//! panic reaches are raised in `error_codes_plumbing` (in the crate) through `Floor::fault`.

mod common;

use am_core::automation::Schedule;
use am_core::board::{CardPatch, Status};
use am_core::queue::Delivery;
use am_core::registry::{AgentPatch, NewAgent};
use am_engine::automations::MissionSave;
use am_engine::webhooks::WebhookSave;
use am_engine::EngineCommand;
use common::*;

fn open() -> Rig {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    r
}

fn check(r: &mut Rig, code: &str) -> am_engine::ErrorView {
    let f = fault_with(r, code);
    assert!(am_core::errcode::known(&f.code));
    assert_eq!(f.severity, am_core::errcode::severity(code));
    assert!(!f.text.is_empty());
    f
}

#[test]
fn board_commands_on_a_missing_card_or_a_bad_prefix_have_their_own_codes() {
    let mut r = open();
    r.h.send(EngineCommand::BoardMove {
        card: "AMN-999".into(),
        to: Status::Done,
    });
    check(&mut r, "board.card_move");
    r.h.send(EngineCommand::BoardEdit {
        card: "AMN-999".into(),
        patch: CardPatch::default(),
    });
    check(&mut r, "board.card_edit");
    r.h.send(EngineCommand::SetKeyPrefix("1".into()));
    check(&mut r, "board.key_prefix");
    r.h.shutdown();
}

#[test]
fn agent_commands_on_a_missing_agent_have_their_own_codes() {
    let mut r = open();
    r.h.send(EngineCommand::ArchiveAgent("nobody".into()));
    let f = check(&mut r, "floor.agent_archive");
    assert_eq!(f.agent.as_deref(), Some("nobody"));
    r.h.send(EngineCommand::RestoreAgent("nobody".into()));
    check(&mut r, "floor.agent_restore");
    r.h.send(EngineCommand::RemoveAgent("nobody".into()));
    check(&mut r, "floor.agent_remove");
    r.h.send(EngineCommand::EditAgent {
        id: "nobody".into(),
        patch: AgentPatch::default(),
    });
    check(&mut r, "floor.agent_edit");
    r.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "".into(),
        ..NewAgent::default()
    }));
    check(&mut r, "floor.agent_create");
    r.h.shutdown();
}

#[test]
fn composer_skills_memory_and_held_requests_have_their_own_codes() {
    let mut r = open();
    r.h.send(EngineCommand::QueueAdd {
        agent: "nobody".into(),
        text: "hi".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    check(&mut r, "composer.unknown_agent");
    r.h.send(EngineCommand::StartHeld("none".into()));
    check(&mut r, "spawner.held_missing");
    r.h.send(EngineCommand::RemoveSkill {
        agent: "lead".into(),
        name: "no-such-skill".into(),
    });
    check(&mut r, "skills.remove");
    r.h.send(EngineCommand::ReadArchive {
        agent: "lead".into(),
        file: "no-such-file.md".into(),
    });
    check(&mut r, "memory.archive_read");
    r.h.shutdown();
}

#[test]
fn a_refused_mission_or_webhook_change_has_its_own_code() {
    let mut r = open();
    r.h.send(EngineCommand::MissionSave(MissionSave {
        id: None,
        label: "x".into(),
        to: "lead".into(),
        body: "b".into(),
        schedule: Schedule::Interval { every_minutes: 1 },
        enabled: true,
    }));
    check(&mut r, "automations.rejected");
    r.h.send(EngineCommand::WebhookSave(WebhookSave {
        id: None,
        name: "".into(),
        description: "".into(),
        to: "lead".into(),
        prompt: "p".into(),
        auth: Default::default(),
        hold: false,
        enabled: true,
    }));
    check(&mut r, "webhooks.rejected");
    r.h.shutdown();
}
