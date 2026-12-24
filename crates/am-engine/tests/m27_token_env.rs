//! M27 tester (AMN-178), A8.3: an agent starts with a dummy `FOO_TOKEN` set in the app's
//! environment and does not see it, while `GITHUB_TOKEN` and `GH_TOKEN` pass. Dummy values only.

mod common;
use common::{cfg, project, Rig};

use am_core::registry::AgentState;
use am_engine::EngineCommand;

#[test]
fn a8_3_an_agent_starts_without_foo_token_but_keeps_the_git_tokens() {
    let p = project();
    // SAFETY: only this test in this binary reads these variables; the child copies them at spawn.
    unsafe {
        std::env::set_var("FOO_TOKEN", "DUMMYFOO123");
        std::env::set_var("GITHUB_TOKEN", "DUMMYGH456");
        std::env::set_var("GH_TOKEN", "DUMMYGHCLI789");
    }
    let mut r = Rig::open_with(&p, cfg());
    r.create("Ann", "fake");
    r.wait("running", |r| r.running("ann"));
    r.wait("idle", |r| {
        r.queue("ann")
            .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
            && r.state("ann") == Some(AgentState::Idle)
    });
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "echo SEE=%FOO_TOKEN%/%GITHUB_TOKEN%/%GH_TOKEN%".into(),
        prd_id: None,
    });
    r.wait("echoed", |r| r.text("ann").matches("SEE=").count() >= 2);
    let txt = r.text("ann");
    println!("TERMINAL: {txt}");
    assert!(!txt.contains("DUMMYFOO123"), "FOO_TOKEN leaked: {txt}");
    assert!(txt.contains("DUMMYGH456"), "GITHUB_TOKEN stripped: {txt}");
    assert!(txt.contains("DUMMYGHCLI789"), "GH_TOKEN stripped: {txt}");
    unsafe {
        std::env::remove_var("FOO_TOKEN");
        std::env::remove_var("GITHUB_TOKEN");
        std::env::remove_var("GH_TOKEN");
    }
}
