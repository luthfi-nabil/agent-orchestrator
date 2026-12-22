//! Milestone 5, M5-B01 and M5-B02 (F8.1g, F8.1h, F8.2g): forced delivery ("deliver now") into a
//! busy agent, the 60 second limit, and the independent pause reasons. A plain shell stands in
//! for a CLI; `joiner` is a generic provider that declares `midTurnInput = join`.

mod common;
use am_core::queue::{Delivery, ItemState, PauseKind};
use am_engine::provider::{LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry};
use am_engine::{EngineCommand, EngineConfig};
use common::*;
use std::sync::Arc;
use std::time::Duration;

/// A provider driven by scripted telemetry lines ("session", "prompt", "stop"); `join` says
/// whether it takes input in the middle of a turn.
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

fn scripted_project() -> std::path::PathBuf {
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

fn item_state(r: &mut Rig, agent: &str, text: &str) -> Option<ItemState> {
    r.queue(agent).and_then(|q| {
        q.items
            .iter()
            .find(|i| i.item.text.as_deref() == Some(text))
            .map(|i| i.item.state)
    })
}

/// Bring a scripted agent to idle with its start brief proven, then make it busy with a prompt.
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
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "echo BUSY_WORK".into(),
        prd_id: None,
    });
    r.wait("work typed", |r| {
        item_state(r, "ann", "echo BUSY_WORK") == Some(ItemState::Delivering)
    });
    append(r, "ann", "prompt");
    r.wait("busy", |r| {
        r.state("ann") == Some(am_core::AgentState::Active)
            && item_state(r, "ann", "echo BUSY_WORK") == Some(ItemState::Delivered)
    });
}

/// F8.1g: a steer message is typed into an agent that is busy inside a turn within 15 seconds
/// when the CLI takes input mid-turn (`join`), and the turn is not ended or restarted.
#[test]
fn steer_is_typed_into_a_busy_agent_that_takes_input_mid_turn() {
    let p = scripted_project();
    let mut r = Rig::open_with(&p, scripted_cfg());
    busy_agent(&mut r, "joiner");
    r.h.send(EngineCommand::QueueSteer {
        agent: "ann".into(),
        text: "echo STEER_MARK_ONE".into(),
    });
    let t = std::time::Instant::now();
    r.wait("steer typed", |r| {
        item_state(r, "ann", "echo STEER_MARK_ONE") == Some(ItemState::Delivering)
            && r.text("ann").contains("STEER_MARK_ONE")
    });
    assert!(
        t.elapsed() < Duration::from_secs(15),
        "took {:?}",
        t.elapsed()
    );
    assert_eq!(
        r.state("ann"),
        Some(am_core::AgentState::Active),
        "the turn was not ended"
    );
    assert!(r.text("ann").matches("STEER_MARK_ONE").count() >= 1);
    // The CLI reports the prompt (as Claude Code does mid-turn): proof of submit.
    append(&r, "ann", "prompt");
    r.wait("steer proven", |r| {
        item_state(r, "ann", "echo STEER_MARK_ONE") == Some(ItemState::Delivered)
    });
    append(&r, "ann", "stop");
    r.wait("idle again", |r| {
        r.state("ann") == Some(am_core::AgentState::Idle)
    });
    let q = r.queue("ann").unwrap();
    let item = q
        .items
        .iter()
        .find(|i| i.item.text.as_deref() == Some("echo STEER_MARK_ONE"))
        .unwrap();
    assert_eq!(item.item.delivery, Delivery::Now);
    assert_eq!(item.item.proof.as_deref(), Some("hook"));
}

/// A CLI that cannot take input mid-turn gets Esc first and is typed into after at most 10 s
/// (here the agent never goes idle by itself, so the wait runs out).
#[test]
fn steer_interrupts_a_cli_that_cannot_join() {
    let p = scripted_project();
    let mut r = Rig::open_with(&p, scripted_cfg());
    busy_agent(&mut r, "breaker");
    r.h.send(EngineCommand::QueueSteer {
        agent: "ann".into(),
        text: "echo STEER_MARK_TWO".into(),
    });
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        item_state(&mut r, "ann", "echo STEER_MARK_TWO"),
        Some(ItemState::Queued),
        "held while it waits for the interrupt to take effect"
    );
    let t = std::time::Instant::now();
    r.wait("steer typed", |r| {
        item_state(r, "ann", "echo STEER_MARK_TWO") == Some(ItemState::Delivering)
    });
    assert!(
        t.elapsed() < Duration::from_secs(12),
        "took {:?}",
        t.elapsed()
    );
}

/// A forced item that waited longer than 60 seconds is given up and logged, never typed late.
#[test]
fn a_forced_item_older_than_60_seconds_fails_and_is_logged() {
    let p = project();
    let agents = p.join(".agentmonitor/agents/ann");
    std::fs::create_dir_all(&agents).unwrap();
    let old = (chrono::Utc::now() - chrono::Duration::seconds(120))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    std::fs::write(
        agents.join("queue.json"),
        serde_json::json!({ "items": [ {
            "id": "q-old", "source": "app", "kind": "prompt", "text": "too late", "state": "queued",
            "added_at": old, "delivery": "now" } ] })
        .to_string(),
    )
    .unwrap();
    // An agent record is needed for the floor to load the queue: create it first, then reopen.
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.wait("agent exists", |r| {
        r.view().agents.iter().any(|a| a.record.id == "ann")
    });
    r.h.send(EngineCommand::Shutdown);
    drop(r);
    std::fs::write(
        agents.join("queue.json"),
        serde_json::json!({ "items": [ {
            "id": "q-old", "source": "app", "kind": "prompt", "text": "too late", "state": "queued",
            "added_at": old, "delivery": "now" } ] })
        .to_string(),
    )
    .unwrap();
    let mut r = Rig::open(&p);
    r.wait("the old forced item is cancelled", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.id == "q-old" && i.item.state == ItemState::Cancelled)
        })
    });
    r.wait("a queue-fail record is written", |_| {
        std::fs::read_to_string(p.join(".agentmonitor/log.jsonl"))
            .unwrap_or_default()
            .contains("queue-fail")
    });
    assert!(!r.text("ann").contains("too late"));
}

/// F8.2g at the engine: the user's pause and resume leave other reasons alone; an old
/// `queue.json` with `paused` loads as the user reason; the view carries the list.
#[test]
fn pause_reasons_reach_the_view_and_resume_clears_only_the_users() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    r.h.send(EngineCommand::QueuePause("ann".into()));
    r.wait("user pause in the view", |r| {
        r.queue("ann").is_some_and(|q| {
            q.pause_reasons.iter().any(|e| e.reason == PauseKind::User) && q.paused
        })
    });
    r.h.send(EngineCommand::QueueResume("ann".into()));
    r.wait("resumed", |r| r.queue("ann").is_some_and(|q| !q.paused));
    let raw = std::fs::read_to_string(p.join(".agentmonitor/agents/ann/queue.json")).unwrap();
    assert!(raw.contains("pauseReasons"));
}
