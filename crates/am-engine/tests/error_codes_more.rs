//! Milestone 9 (H2b), added by the Tester: more error codes raised by a test, each one a coded
//! `Fault` with the right agent.

mod common;

use am_engine::EngineCommand;
use common::*;

#[test]
fn queue_errors_carry_their_code_and_agent() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    r.h.send(EngineCommand::QueueSteer {
        agent: "nobody".into(),
        text: "hi".into(),
    });
    let f = fault_with(&mut r, "queue.unknown_agent");
    assert!(am_core::errcode::known(&f.code));
    r.h.send(EngineCommand::QueueSteer {
        agent: "lead".into(),
        text: "   ".into(),
    });
    let f = fault_with(&mut r, "queue.empty_prompt");
    assert_eq!(f.agent.as_deref(), Some("lead"));
    r.h.shutdown();
}

#[test]
fn missing_mission_webhook_and_non_temp_have_codes() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    r.h.send(EngineCommand::MissionRemove("m-none".into()));
    fault_with(&mut r, "automations.no_mission");
    r.h.send(EngineCommand::WebhookRemove("w-none".into()));
    fault_with(&mut r, "webhooks.no_webhook");
    r.h.send(EngineCommand::StopTemp("lead".into()));
    let f = fault_with(&mut r, "spawner.not_temp");
    assert_eq!(f.agent.as_deref(), Some("lead"));
    r.h.shutdown();
}
