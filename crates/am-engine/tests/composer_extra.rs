//! Milestone 6 tester additions (F16.2a, F16.2b, F16.4d, F16.5a, F16.6, F16.7): ordering of Send
//! and Steer, deletion of orphaned copies, edit refusals, restart survival, and the `steer` event
//! for a join and an interrupt.

mod common;
use am_core::attachment::AttachmentRef;
use am_core::eventlog::{read_all, EventKind};
use am_core::queue::{Delivery, ItemState};
use am_engine::api::{ComposerEvent, EngineEvent};
use am_engine::provider::{LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry};
use am_engine::{EngineCommand, EngineConfig};
use common::*;
use std::path::PathBuf;
use std::sync::Arc;

struct Scripted {
    name: &'static str,
    join: bool,
}
impl am_engine::Provider for Scripted {
    fn name(&self) -> &str {
        self.name
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        am_engine::GenericProvider {
            name: self.name.into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        match line.trim() {
            "session" => Some(Telemetry::Session {
                source: "startup".into(),
                model: None,
                session_id: None,
            }),
            "prompt" => Some(Telemetry::Prompt { text: None }),
            "stop" => Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::None,
            }),
            _ => None,
        }
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
    fn mid_turn_input(&self) -> MidTurnInput {
        if self.join {
            MidTurnInput::Join
        } else {
            MidTurnInput::Interrupt
        }
    }
}

fn scripted_project() -> PathBuf {
    let p = project();
    let f = p.join(".agentmonitor/settings.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["providerCommands"]["joiner"] = serde_json::json!(shell_cmd());
    v["providerCommands"]["breaker"] = serde_json::json!(shell_cmd());
    std::fs::write(&f, v.to_string()).unwrap();
    p
}
fn scripted_cfg() -> EngineConfig {
    let mut c = cfg();
    c.providers = vec![
        Arc::new(Scripted {
            name: "joiner",
            join: true,
        }),
        Arc::new(Scripted {
            name: "breaker",
            join: false,
        }),
    ];
    c
}
fn append(r: &Rig, agent: &str, line: &str) {
    use std::io::Write;
    let tele = r.h.layout().agent(agent).telemetry_events();
    std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(tele)
        .unwrap();
    writeln!(f, "{line}").unwrap();
}
fn state_of(r: &mut Rig, text: &str) -> Option<ItemState> {
    r.queue("ann").and_then(|q| {
        q.items
            .iter()
            .find(|i| i.item.text.as_deref() == Some(text))
            .map(|i| i.item.state)
    })
}
fn add(r: &Rig, text: &str, atts: Vec<AttachmentRef>, delivery: Delivery) {
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        agent: "ann".into(),
        text: text.into(),
        attachments: atts,
        delivery,
        prd_id: None,
    });
}
fn busy_agent(r: &mut Rig, provider: &str) {
    r.create("Ann", provider);
    r.wait("ann running", |r| r.running("ann"));
    append(r, "ann", "session");
    r.wait("brief typed", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.state == ItemState::Delivering)
        })
    });
    append(r, "ann", "prompt");
    append(r, "ann", "stop");
    r.wait("idle", |r| {
        r.state("ann") == Some(am_core::AgentState::Idle)
    });
    add(r, "echo BUSY_WORK", vec![], Delivery::Idle);
    r.wait("work typed", |r| {
        state_of(r, "echo BUSY_WORK") == Some(ItemState::Delivering)
    });
    append(r, "ann", "prompt");
    r.wait("busy", |r| {
        r.state("ann") == Some(am_core::AgentState::Active)
            && state_of(r, "echo BUSY_WORK") == Some(ItemState::Delivered)
    });
}
fn src(name: &str, n: usize) -> AttachmentRef {
    let d = tmp("m6tx");
    let p = d.join(name);
    std::fs::write(&p, vec![b'y'; n]).unwrap();
    AttachmentRef::new(p.to_string_lossy())
}
fn refused_with(r: &mut Rig, needle: &str) -> bool {
    r.drain();
    r.events
        .iter()
        .any(|e| matches!(e, EngineEvent::Composer(ComposerEvent::Refused { reason, .. }) if reason.contains(needle)))
}

/// F16.2a + F16.2b: a Send waits while the agent is busy; a Steer sent after it is listed ahead.
#[test]
fn send_waits_for_idle_and_a_steer_is_queued_ahead_of_it() {
    let p = scripted_project();
    let mut r = Rig::open_with(&p, scripted_cfg());
    busy_agent(&mut r, "breaker");
    add(&r, "echo SEND_FIRST", vec![], Delivery::Idle);
    r.wait("send queued", |r| state_of(r, "echo SEND_FIRST").is_some());
    add(&r, "echo STEER_AFTER", vec![], Delivery::Now);
    r.wait("steer queued", |r| {
        state_of(r, "echo STEER_AFTER").is_some()
    });
    let q = r.queue("ann").unwrap();
    let pos = |t: &str| {
        q.items
            .iter()
            .position(|i| i.item.text.as_deref() == Some(t))
            .unwrap()
    };
    assert!(
        pos("echo STEER_AFTER") < pos("echo SEND_FIRST"),
        "the Steer is ahead of the Send"
    );
    assert_eq!(
        state_of(&mut r, "echo SEND_FIRST"),
        Some(ItemState::Queued),
        "Send waits while busy"
    );
    append(&r, "ann", "stop");
    r.wait("steer typed first", |r| {
        matches!(
            state_of(r, "echo STEER_AFTER"),
            Some(ItemState::Delivering | ItemState::Delivered)
        )
    });
}

/// F16.7: the `steer` event records the method for a busy joiner and for an interrupt provider.
#[test]
fn steer_event_names_the_method() {
    for (prov, method) in [("joiner", "join"), ("breaker", "interrupt")] {
        let p = scripted_project();
        let mut r = Rig::open_with(&p, scripted_cfg());
        busy_agent(&mut r, prov);
        add(&r, "echo STEER_EVT", vec![], Delivery::Now);
        r.wait("typed", |r| {
            matches!(
                state_of(r, "echo STEER_EVT"),
                Some(ItemState::Delivering | ItemState::Delivered)
            )
        });
        r.wait("steer event", |r| {
            read_all(r.h.layout())
                .unwrap()
                .iter()
                .any(|e| e.kind == EventKind::Steer && e.data["method"] == method)
        });
    }
}

/// F16.4d: an orphaned copy folder (an item that left the finished list) is swept at the next save.
#[test]
fn orphaned_copy_folders_are_swept_when_the_queue_saves() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    let ghost = r.h.layout().agent("ann").attachments_of("q-ghost-trimmed");
    std::fs::create_dir_all(&ghost).unwrap();
    std::fs::write(ghost.join("old.txt"), b"x").unwrap();
    add(
        &r,
        "echo SWEEP_TRIGGER",
        vec![src("keep.txt", 5)],
        Delivery::Idle,
    );
    r.wait("ghost swept", |_| !ghost.exists());
}

/// F16.5a: a Steer cannot be edited, and an item that is no longer queued cannot be edited.
#[test]
fn edit_is_refused_for_a_steer_and_for_a_delivered_item() {
    let p = scripted_project();
    let mut r = Rig::open_with(&p, scripted_cfg());
    busy_agent(&mut r, "breaker");
    add(&r, "echo STEER_NOEDIT", vec![], Delivery::Now);
    r.wait("steer queued", |r| {
        state_of(r, "echo STEER_NOEDIT").is_some()
    });
    let id_of = |r: &mut Rig, t: &str| {
        r.queue("ann")
            .unwrap()
            .items
            .iter()
            .find(|i| i.item.text.as_deref() == Some(t))
            .unwrap()
            .item
            .id
            .clone()
    };
    let id = id_of(&mut r, "echo STEER_NOEDIT");
    r.h.send(EngineCommand::QueueEdit {
        agent: "ann".into(),
        item: id,
        text: "changed".into(),
        attachments: None,
    });
    r.wait("steer refusal", |r| refused_with(r, "Steer"));
    let id2 = id_of(&mut r, "echo BUSY_WORK");
    r.h.send(EngineCommand::QueueEdit {
        agent: "ann".into(),
        item: id2,
        text: "changed".into(),
        attachments: None,
    });
    r.wait("delivered refusal", |r| {
        refused_with(r, "only a queued item")
    });
}

/// F16.6: a queued item with an attachment survives an engine restart, and the copy stays.
#[test]
fn a_queued_item_with_attachments_survives_an_engine_restart() {
    let p = project();
    let copy;
    {
        let mut r = Rig::open(&p);
        r.create("Ann", "fake");
        r.settle("ann");
        r.h.send(EngineCommand::QueuePause("ann".into()));
        r.wait("paused", |r| r.queue("ann").is_some_and(|q| q.paused));
        add(&r, "survive me", vec![src("s.txt", 7)], Delivery::Idle);
        r.wait("queued", |r| state_of(r, "survive me").is_some());
        let it = r
            .queue("ann")
            .unwrap()
            .items
            .into_iter()
            .find(|i| i.item.text.as_deref() == Some("survive me"))
            .unwrap()
            .item;
        copy = PathBuf::from(&it.attachments[0].path);
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    std::thread::sleep(std::time::Duration::from_secs(1));
    let mut r2 = Rig::open(&p);
    r2.wait("item back", |r| state_of(r, "survive me").is_some());
    let it = r2
        .queue("ann")
        .unwrap()
        .items
        .into_iter()
        .find(|i| i.item.text.as_deref() == Some("survive me"))
        .unwrap()
        .item;
    assert_eq!(it.attachments.len(), 1);
    assert!(copy.exists(), "the copy is still in the floor");
}
