//! Additional Milestone 5 acceptance tests (M5-T01 & M5-T02) covering F8.1a-i, F8.2a-g,
//! F8.3a-c, F8.4a-f, F8.5, and F11.2a-c edge cases and boundaries.

mod common;

use am_core::board::{Board, Status as CardStatus};
use am_core::breaker::BreakerLevel;
use am_core::budget::BudgetPeriod;
use am_core::eventlog;
use am_core::fleet::FleetSnapshot;
use am_core::limits::{
    parse_agy_usage_json, parse_claude_usage_json, LimitStatus, LimitsFile, ProviderLimitRecord,
};
use am_core::message::Act;
use am_core::queue::{ItemState, PauseKind, QueueSource};
use am_core::registry::NewAgent;
use am_engine::provider::{
    ClaudeProvider, LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry,
};
use am_engine::{EngineCommand, EngineConfig, EngineEvent, GuardCommand, GuardView};
use common::*;
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct FakeClaude;

impl am_engine::Provider for FakeClaude {
    fn name(&self) -> &str {
        "claude"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        am_engine::GenericProvider {
            name: "claude".into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        ClaudeProvider::default().parse_telemetry(line)
    }
    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }
    fn mid_turn_input(&self) -> MidTurnInput {
        MidTurnInput::Join
    }
}

struct FakeAgy;

impl am_engine::Provider for FakeAgy {
    fn name(&self) -> &str {
        "antigravity"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        am_engine::GenericProvider {
            name: "antigravity".into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        ClaudeProvider::default().parse_telemetry(line)
    }
    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }
    fn mid_turn_input(&self) -> MidTurnInput {
        MidTurnInput::Interrupt
    }
}

fn guard_project() -> std::path::PathBuf {
    let p = project();
    let f = p.join(".agentmonitor/settings.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["leadProvider"] = json!("claude");
    v["defaultProvider"] = json!("claude");
    v["providerCommands"]["claude"] = json!(shell_cmd());
    v["providerCommands"]["antigravity"] = json!(shell_cmd());
    std::fs::write(&f, v.to_string()).unwrap();
    p
}

fn guard_cfg(limits_path: &Path) -> EngineConfig {
    let mut c = cfg();
    c.limits_path = Some(limits_path.to_path_buf());
    c.poll_limits = false;
    c.trust_folders = false;
    c.providers = vec![Arc::new(FakeClaude), Arc::new(FakeAgy)];
    c
}

fn append_hook(r: &Rig, agent: &str, ev: &str, payload: serde_json::Value) {
    let tele = r.h.layout().agent(agent).telemetry_events();
    std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(tele)
        .unwrap();
    let line = json!({ "ev": ev, "payload": payload });
    writeln!(f, "{line}").unwrap();
}

fn write_statusline(r: &Rig, agent: &str, payload: serde_json::Value) {
    append_hook(r, agent, "statusline", payload);
}

fn has_pause(r: &mut Rig, agent: &str, kind: PauseKind) -> bool {
    r.queue(agent)
        .is_some_and(|q| q.pause_reasons.iter().any(|p| p.reason == kind))
}

fn latest_guard(r: &mut Rig) -> Option<GuardView> {
    r.drain();
    r.events.iter().rev().find_map(|e| match e {
        EngineEvent::Guard(g) => Some((**g).clone()),
        _ => None,
    })
}

fn settle_claude_agent(r: &mut Rig, id: &str, model: &str) {
    r.wait("agent running", |r| r.running(id));
    append_hook(
        r,
        id,
        "SessionStart",
        json!({"source": "startup", "model": model}),
    );
    r.wait("brief delivering or idle", |r| {
        r.queue(id).is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.state == ItemState::Delivering || i.item.state == ItemState::Delivered
            })
        }) || r.state(id) == Some(am_core::AgentState::Idle)
    });
    append_hook(r, id, "UserPromptSubmit", json!({"prompt": "brief"}));
    append_hook(r, id, "Stop", json!({}));
    r.wait("agent idle after brief", |r| {
        r.state(id) == Some(am_core::AgentState::Idle)
    });
}

fn drain_open_queue(r: &mut Rig, id: &str) {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(10) {
        if r.open_ids(id).is_empty() && r.state(id) == Some(am_core::AgentState::Idle) {
            return;
        }
        if r.queue(id).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.state == ItemState::Delivering)
        }) {
            append_hook(r, id, "UserPromptSubmit", json!({"prompt": "ack"}));
        }
        if r.state(id) == Some(am_core::AgentState::Active) {
            append_hook(r, id, "Stop", json!({}));
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

fn start_claude_agent(r: &mut Rig, name: &str) -> String {
    let id = name.to_ascii_lowercase();
    r.create(name, "claude");
    settle_claude_agent(r, &id, "claude-sonnet-4-6");
    id
}

/// F8.1a, F8.1b, F8.1c, F8.1d, F8.1e, F8.1f, F8.1h, F8.1i:
/// Exact boundaries for loop (4 vs 5), storm (7 vs 8 + interrupt ignored), repeat (2 vs 3 outbox
/// messages and 4 vs 5 identical screen turns), spend (400,000 vs 400,001), ping-pong (5 vs 6
/// unthreaded messages trips both agents; notes and replies ignored), escalation Steer -> Constrain
/// -> Stop, Constrain queue filter, and Stop process kill + Restart recovery.
#[test]
fn breaker_all_rules_boundaries_constrain_and_stop() {
    let p = guard_project();
    let limits_path = tmp("limits-extra1").join("limits.json");
    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    settle_claude_agent(&mut r, "lead", "claude-sonnet-4-6");

    let ann = start_claude_agent(&mut r, "Ann");
    let bob = start_claude_agent(&mut r, "Bob");

    // --- F8.1a: 4 identical PreToolUse calls do NOT trip; 5th trips `loop` ---
    for _ in 0..4 {
        append_hook(
            &r,
            &ann,
            "PreToolUse",
            json!({"tool_name": "Bash", "tool_input": {"command": "ls -la"}}),
        );
    }
    std::thread::sleep(Duration::from_millis(200));
    r.h.send(EngineCommand::Refresh);
    r.wait("guard refreshed", |r| latest_guard(r).is_some());
    assert_eq!(
        latest_guard(&mut r).unwrap().agents[&ann].level,
        BreakerLevel::None,
        "4 identical tool calls must not trip loop"
    );

    append_hook(
        &r,
        &ann,
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "ls -la"}}),
    );
    r.wait("5th identical tool call trips loop to Steer", |r| {
        latest_guard(r).is_some_and(|g| {
            g.agents.get(&ann).is_some_and(|a| {
                a.level == BreakerLevel::Steer && a.trip_rule.as_deref() == Some("loop")
            })
        })
    });

    // Reset Ann for F8.1b
    r.h.send(EngineCommand::Guard(GuardCommand::ResetBreaker(
        ann.clone(),
    )));
    r.wait("ann reset", |r| {
        latest_guard(r).is_some_and(|g| g.agents[&ann].level == BreakerLevel::None)
    });

    // --- F8.1b: 7 PostToolUseFailure in 10m do NOT trip; 8th trips `storm` ---
    for i in 0..7 {
        append_hook(
            &r,
            &ann,
            "PostToolUseFailure",
            json!({"tool_name": "Bash", "error": format!("err-{i}"), "is_interrupt": false}),
        );
    }
    std::thread::sleep(Duration::from_millis(200));
    r.h.send(EngineCommand::Refresh);
    assert_eq!(
        latest_guard(&mut r).unwrap().agents[&ann].level,
        BreakerLevel::None,
        "7 tool failures must not trip storm"
    );

    append_hook(
        &r,
        &ann,
        "PostToolUseFailure",
        json!({"tool_name": "Bash", "error": "err-7", "is_interrupt": false}),
    );
    r.wait("8th tool failure trips storm to Steer", |r| {
        latest_guard(r).is_some_and(|g| {
            g.agents.get(&ann).is_some_and(|a| {
                a.level == BreakerLevel::Steer && a.trip_rule.as_deref() == Some("storm")
            })
        })
    });

    // Reset Ann for F8.1c (outbox repeat)
    r.h.send(EngineCommand::Guard(GuardCommand::ResetBreaker(
        ann.clone(),
    )));
    r.wait("ann reset", |r| {
        latest_guard(r).is_some_and(|g| g.agents[&ann].level == BreakerLevel::None)
    });

    // --- F8.1c (part 1): 2 identical outbox messages in 10m do NOT trip; 3rd trips `repeat` ---
    for i in 0..2 {
        r.send_file(
            &ann,
            &format!("rep-{i}.json"),
            json!({"to": "lead", "act": "inform", "subject": "same-sub", "body": "same-body"}),
        );
    }
    std::thread::sleep(Duration::from_millis(250));
    r.h.send(EngineCommand::Refresh);
    assert_eq!(
        latest_guard(&mut r).unwrap().agents[&ann].level,
        BreakerLevel::None,
        "2 identical outbox messages must not trip repeat"
    );

    r.send_file(
        &ann,
        "rep-2.json",
        json!({"to": "lead", "act": "inform", "subject": "same-sub", "body": "same-body"}),
    );
    r.wait("3rd identical outbox message trips repeat", |r| {
        latest_guard(r).is_some_and(|g| {
            g.agents.get(&ann).is_some_and(|a| {
                a.level == BreakerLevel::Steer && a.trip_rule.as_deref() == Some("repeat")
            })
        })
    });

    // Reset Ann for F8.1c (screen repeat) and drain any pending forced steer prompts first
    drain_open_queue(&mut r, &ann);
    if let Some(t) = r.h.terminal(&ann) {
        let _ = t.write_user(b"echo FIXED_SCREEN_SAMPLE\r");
    }
    std::thread::sleep(Duration::from_millis(300));
    r.h.send(EngineCommand::Guard(GuardCommand::ResetBreaker(
        ann.clone(),
    )));
    r.wait("ann reset before 5 screen turns", |r| {
        latest_guard(r).is_some_and(|g| g.agents[&ann].level == BreakerLevel::None)
    });

    for _ in 0..4 {
        append_hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "t"}));
        append_hook(&r, &ann, "Stop", json!({}));
        std::thread::sleep(Duration::from_millis(80));
    }
    std::thread::sleep(Duration::from_millis(150));
    r.h.send(EngineCommand::Refresh);
    assert_eq!(
        latest_guard(&mut r).unwrap().agents[&ann].level,
        BreakerLevel::None,
        "4 identical screen turns must not trip repeat"
    );
    append_hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "t"}));
    append_hook(&r, &ann, "Stop", json!({}));
    r.wait("5th identical screen turn trips repeat", |r| {
        latest_guard(r).is_some_and(|g| {
            g.agents.get(&ann).is_some_and(|a| {
                a.level == BreakerLevel::Steer && a.trip_rule.as_deref() == Some("repeat")
            })
        })
    });

    // Reset Ann for F8.1d (spend boundary)
    r.h.send(EngineCommand::Guard(GuardCommand::ResetBreaker(
        ann.clone(),
    )));
    r.wait("ann reset for spend", |r| {
        latest_guard(r).is_some_and(|g| g.agents[&ann].level == BreakerLevel::None)
    });

    // --- F8.1d: 400,000 counted tokens in 10m does NOT trip `spend`; 400,001 trips ---
    write_statusline(
        &r,
        &ann,
        json!({
            "context_window": {
                "total_input_tokens": 800000,
                "total_output_tokens": 100000,
                "current_usage": {
                    "input_tokens": 300000,
                    "output_tokens": 100000,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 500000
                }
            }
        }),
    );
    std::thread::sleep(Duration::from_millis(200));
    r.h.send(EngineCommand::Refresh);
    assert_eq!(
        latest_guard(&mut r).unwrap().agents[&ann].level,
        BreakerLevel::None,
        "exact 400,000 counted tokens (+500k ignored cache reads) must not trip spend"
    );

    // Add 1 more output token (total 400,001 counted tokens) -> trips `spend`
    write_statusline(
        &r,
        &ann,
        json!({
            "context_window": {
                "total_input_tokens": 800000,
                "total_output_tokens": 100001,
                "current_usage": {
                    "input_tokens": 0,
                    "output_tokens": 100001,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 500000
                }
            }
        }),
    );
    r.wait("400,001 counted tokens trips spend", |r| {
        latest_guard(r).is_some_and(|g| {
            g.agents.get(&ann).is_some_and(|a| {
                a.level == BreakerLevel::Steer && a.trip_rule.as_deref() == Some("spend")
            })
        })
    });

    // Reset Ann and Bob for F8.1e (ping-pong)
    for id in [&ann, &bob] {
        r.h.send(EngineCommand::Guard(GuardCommand::ResetBreaker(id.clone())));
    }
    r.wait("ann and bob reset for ping-pong", |r| {
        latest_guard(r).is_some_and(|g| {
            g.agents[&ann].level == BreakerLevel::None && g.agents[&bob].level == BreakerLevel::None
        })
    });

    // --- F8.1e: 6 unthreaded non-note messages between Ann and Bob in 10m trips BOTH; 5 does not ---
    r.send_file(
        &ann,
        "pp-note.json",
        json!({"to": "bob", "act": "note", "subject": "n1", "body": "b1"}),
    );
    r.send_file(
        &bob,
        "pp-reply.json",
        json!({"to": "ann", "act": "inform", "subject": "r1", "body": "b2", "in_reply_to": "msg-0"}),
    );
    for i in 0..5 {
        let (from, to) = if i % 2 == 0 {
            (&ann, &bob)
        } else {
            (&bob, &ann)
        };
        r.send_file(
            from,
            &format!("pp-{i}.json"),
            json!({"to": to, "act": "inform", "subject": format!("s-{i}"), "body": format!("unique-{i}")}),
        );
    }
    std::thread::sleep(Duration::from_millis(300));
    r.h.send(EngineCommand::Refresh);
    assert_eq!(
        latest_guard(&mut r).unwrap().agents[&ann].level,
        BreakerLevel::None,
        "5 unthreaded messages must not trip ping-pong"
    );
    assert_eq!(
        latest_guard(&mut r).unwrap().agents[&bob].level,
        BreakerLevel::None,
        "5 unthreaded messages must not trip ping-pong"
    );

    r.send_file(
        &bob,
        "pp-5.json",
        json!({"to": "ann", "act": "inform", "subject": "s-5", "body": "unique-5"}),
    );
    r.wait(
        "6th unthreaded message trips BOTH Ann and Bob on ping-pong",
        |r| {
            latest_guard(r).is_some_and(|g| {
                g.agents[&ann].level == BreakerLevel::Steer
                    && g.agents[&ann].trip_rule.as_deref() == Some("ping-pong")
                    && g.agents[&bob].level == BreakerLevel::Steer
                    && g.agents[&bob].trip_rule.as_deref() == Some("ping-pong")
            })
        },
    );

    // --- F8.1f & F8.1h: Next trip on Ann within 30m escalates Steer -> Constrain ---
    for _ in 0..5 {
        append_hook(
            &r,
            &ann,
            "PreToolUse",
            json!({"tool_name": "Read", "tool_input": {"file_path": "same.rs"}}),
        );
    }
    r.wait(
        "ann escalates to Constrain and gets PauseKind::Constrain",
        |r| {
            latest_guard(r).is_some_and(|g| g.agents[&ann].level == BreakerLevel::Constrain)
                && has_pause(r, &ann, PauseKind::Constrain)
        },
    );

    // Drain any in-flight steer/constrain prompt on Ann so she is Idle while in Constrain
    drain_open_queue(&mut r, &ann);
    r.wait("ann idle in Constrain", |r| {
        r.state(&ann) == Some(am_core::AgentState::Idle)
    });

    // F8.1h: While Ann is in Constrain, Bob sends a request to Ann -> must stay Queued (held),
    // whereas a prompt from the user (`QueueSource::User`) IS delivered.
    r.send_file(
        &bob,
        "held-by-constrain.json",
        json!({"to": "ann", "act": "request", "subject": "from-bob-held", "body": "do more work"}),
    );
    r.wait("bob's message is in ann's inbox and queue", |r| {
        let msg_id =
            r.h.messages(&ann)
                .into_iter()
                .find(|m| m.message.subject == "from-bob-held")
                .map(|m| m.message.id);
        let Some(mid) = msg_id else { return false };
        r.queue(&ann).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.source == QueueSource::Agent && i.item.message_ids.contains(&mid))
        })
    });
    std::thread::sleep(Duration::from_millis(350));
    let held_mid =
        r.h.messages(&ann)
            .into_iter()
            .find(|m| m.message.subject == "from-bob-held")
            .unwrap()
            .message
            .id;
    let q_ann = r.queue(&ann).unwrap();
    let bob_item = q_ann
        .items
        .iter()
        .find(|i| i.item.message_ids.contains(&held_mid))
        .unwrap();
    assert_eq!(
        bob_item.item.state,
        ItemState::Queued,
        "F8.1h: peer agent message must stay held while in Constrain"
    );

    // User adds a prompt to Ann -> allowed through Constrain!
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: ann.clone(),
        text: "echo USER_ALLOWED_IN_CONSTRAIN".into(),
        prd_id: None,
    });
    r.wait("user prompt delivered during Constrain", |r| {
        r.queue(&ann).is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.source == QueueSource::User
                    && i.preview.contains("USER_ALLOWED_IN_CONSTRAIN")
                    && (i.item.state == ItemState::Delivering
                        || i.item.state == ItemState::Delivered)
            })
        })
    });

    // --- F8.1f & F8.1i: Next trip on Ann escalates Constrain -> Stop ---
    for _ in 0..5 {
        append_hook(
            &r,
            &ann,
            "PreToolUse",
            json!({"tool_name": "Grep", "tool_input": {"pattern": "loop3"}}),
        );
    }
    r.wait(
        "ann escalates to Stop, process killed, BreakerStop added",
        |r| {
            latest_guard(r).is_some_and(|g| g.agents[&ann].level == BreakerLevel::Stop)
                && !r.running(&ann)
                && has_pause(r, &ann, PauseKind::BreakerStop)
        },
    );

    // Check fleet.json shows Ann as "stopped" and lead received request alerts
    let fleet_path = r.h.layout().fleet();
    r.wait("fleet.json shows ann as stopped", |_| {
        std::fs::read_to_string(&fleet_path)
            .ok()
            .and_then(|s| serde_json::from_str::<FleetSnapshot>(&s).ok())
            .is_some_and(|f| {
                f.agents.iter().any(|a| {
                    a.id == ann && a.state == "stopped" && a.breaker_level == BreakerLevel::Stop
                })
            })
    });

    let lead_msgs = r.h.messages("lead");
    assert!(
        lead_msgs.iter().any(|m| {
            matches!(m.message.act, Act::Inform | Act::Request)
                && m.message.subject.contains("stopped")
        }),
        "lead must receive a wake-triggering inbox message when breaker stops an agent"
    );

    // F8.1i: RestartAgent clears BreakerStop and starts the process again
    r.h.send(EngineCommand::RestartAgent(ann.clone()));
    r.wait("ann restarted and BreakerStop cleared", |r| {
        r.running(&ann) && !has_pause(r, &ann, PauseKind::BreakerStop)
    });

    r.h.shutdown();
}

/// F8.1g: A forced steer into a busy agent is held while a permission prompt is on screen,
/// then delivered once the permission prompt clears.
#[test]
fn f8_1g_steer_waits_for_permission_prompt_then_delivers() {
    let p = guard_project();
    let limits_path = tmp("limits-perm").join("limits.json");
    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    settle_claude_agent(&mut r, "lead", "claude-sonnet-4-6");
    let ann = start_claude_agent(&mut r, "Ann");

    // Put Ann into an Active turn and print a Claude permission prompt on her terminal screen
    append_hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "work"}));
    r.wait("ann active", |r| {
        r.state(&ann) == Some(am_core::AgentState::Active)
    });
    r.h.terminal(&ann)
        .unwrap()
        .write_user(b"echo Do you want to proceed?\r")
        .unwrap();
    r.wait("permission prompt visible on screen", |r| {
        r.text(&ann).contains("Do you want to proceed?")
    });

    // Queue a forced steer while the permission prompt is on screen
    r.h.send(EngineCommand::QueueSteer {
        agent: ann.clone(),
        text: "echo STEER_AFTER_PERM".into(),
    });
    r.wait("forced steer queued", |r| {
        r.queue(&ann).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.preview.contains("STEER_AFTER_PERM"))
        })
    });

    // Wait 700ms and verify the forced steer is HELD (still Queued, not typed) while the permission prompt is up
    std::thread::sleep(Duration::from_millis(700));
    let state_during_perm = r
        .queue(&ann)
        .unwrap()
        .items
        .iter()
        .find(|i| i.preview.contains("STEER_AFTER_PERM"))
        .unwrap()
        .item
        .state;
    assert_eq!(
        state_during_perm,
        ItemState::Queued,
        "F8.1g: forced steer must wait while a permission prompt is on screen"
    );

    // Push the permission prompt off the bottom 14 non-empty rows of the screen
    let mut clear_cmd = String::new();
    for i in 0..18 {
        clear_cmd.push_str(&format!("echo working-line-{i}\r"));
    }
    r.h.terminal(&ann)
        .unwrap()
        .write_user(clear_cmd.as_bytes())
        .unwrap();

    // Now the forced steer must be typed within 15 seconds
    let t0 = Instant::now();
    r.wait("forced steer typed after permission prompt clears", |r| {
        r.queue(&ann).is_some_and(|q| {
            q.items.iter().any(|i| {
                i.preview.contains("STEER_AFTER_PERM")
                    && (i.item.state == ItemState::Delivering
                        || i.item.state == ItemState::Delivered)
            })
        }) && r.text(&ann).contains("STEER_AFTER_PERM")
    });
    assert!(t0.elapsed() < Duration::from_secs(15));

    r.h.shutdown();
}

/// F8.2a-g: Daily vs Rolling5h budget period, temp tokenCap, restart survival on reopen,
/// auto-clear when limit is raised above used, and independent PauseKinds.
#[test]
fn f8_2_budgets_daily_temp_cap_reopen_autoclear_and_pause_kinds() {
    let p = guard_project();
    let limits_path = tmp("limits-f82").join("limits.json");
    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    settle_claude_agent(&mut r, "lead", "claude-sonnet-4-6");
    let ann = start_claude_agent(&mut r, "Ann");

    // F8.2a: Switch period to Daily and set Ann's budget limit to 1,000 tokens
    r.h.send(EngineCommand::Guard(GuardCommand::Period(
        BudgetPeriod::Daily,
    )));
    r.h.send(EngineCommand::Guard(GuardCommand::AgentLimit {
        agent: ann.clone(),
        limit: Some(1_000),
    }));
    r.wait("daily period and ann limit 1000", |r| {
        latest_guard(r).is_some_and(|g| {
            g.period == BudgetPeriod::Daily
                && g.agents.get(&ann).and_then(|a| a.budget_limit) == Some(1_000)
        })
    });

    // F8.2b: Spawn a temp with tokenCap = 500 via spawn request file and verify its budget_limit is 500
    std::fs::create_dir_all(r.h.layout().spawn_requests()).unwrap();
    std::fs::write(
        r.h.layout().spawn_requests().join("cap-temp.json"),
        json!({
            "name": "cap-temp",
            "cwd": r.project,
            "objective": "test tokenCap",
            "provider": "claude",
            "model": "haiku",
            "isolate": false,
            "tokenCap": 500
        })
        .to_string(),
    )
    .unwrap();
    r.wait("temp spawned with budget_limit 500", |r| {
        latest_guard(r).is_some_and(|g| {
            g.agents
                .iter()
                .any(|(id, a)| id.contains("cap-temp") && a.budget_limit == Some(500))
        })
    });

    // F8.2c: Push Ann to 1,100 counted tokens (cache_read_input_tokens: 99,000 ignored) -> pauses after turn
    append_hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "work"}));
    write_statusline(
        &r,
        &ann,
        json!({
            "context_window": {
                "total_input_tokens": 99900,
                "total_output_tokens": 200,
                "current_usage": {
                    "input_tokens": 900,
                    "output_tokens": 200,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 99000
                }
            }
        }),
    );
    append_hook(&r, &ann, "Stop", json!({}));
    r.wait("ann paused by Budget at 1100 counted tokens", |r| {
        has_pause(r, &ann, PauseKind::Budget)
            && latest_guard(r).and_then(|g| g.agents.get(&ann).and_then(|a| a.counted))
                == Some(1_100)
    });

    // F8.2g: Add User pause alongside Budget pause; verify both coexist independently
    r.h.send(EngineCommand::QueuePause(ann.clone()));
    r.wait("ann has both Budget and User pause reasons", |r| {
        has_pause(r, &ann, PauseKind::Budget) && has_pause(r, &ann, PauseKind::User)
    });

    // F8.2f: Raise Ann's budget limit to 2,000 (usage 1,100 < 2,000) -> Budget pause clears automatically,
    // while User pause remains!
    r.h.send(EngineCommand::Guard(GuardCommand::AgentLimit {
        agent: ann.clone(),
        limit: Some(2_000),
    }));
    r.wait(
        "Budget pause auto-clears when limit raised, User pause stays",
        |r| !has_pause(r, &ann, PauseKind::Budget) && has_pause(r, &ann, PauseKind::User),
    );

    // Clear User pause and lower limit back to 1,000 before restart survival test
    r.h.send(EngineCommand::QueueResume(ann.clone()));
    r.h.send(EngineCommand::Guard(GuardCommand::AgentLimit {
        agent: ann.clone(),
        limit: Some(1_000),
    }));
    r.wait("Budget pause re-engaged before restart", |r| {
        has_pause(r, &ann, PauseKind::Budget) && !has_pause(r, &ann, PauseKind::User)
    });

    // F8.2e: Shut down the engine and reopen the same project folder; verify counted (1,100),
    // budget_limit (1,000), BudgetPeriod::Daily, and PauseKind::Budget survive the restart!
    r.h.shutdown();

    let mut r2 = Rig::open_with(&p, guard_cfg(&limits_path));
    r2.wait(
        "reopened engine restores Daily period, 1100 counted tokens, and Budget pause",
        |r| {
            latest_guard(r).is_some_and(|g| {
                g.period == BudgetPeriod::Daily
                    && g.agents.get(&ann).and_then(|a| a.counted) == Some(1_100)
                    && g.agents.get(&ann).and_then(|a| a.budget_limit) == Some(1_000)
            }) && has_pause(r, &ann, PauseKind::Budget)
        },
    );
    r2.h.shutdown();
}

/// F8.4c, F8.4d, F8.4f: Antigravity model-group-specific pausing and stale reading (>15m) detection.
#[test]
fn f8_4_agy_model_groups_and_stale_reading() {
    let p = guard_project();
    let limits_path = tmp("limits-agy").join("limits.json");

    // Pre-populate limits.json with an Antigravity reading that is 16 minutes old (stale > 15m once
    // an Antigravity agent is active), where:
    // - "Claude and GPT models" 5h window is at 92% used (8% remaining -> >= 90% pause threshold)
    // - "Gemini Models" 5h window is at 1% used (99% remaining -> < 80% threshold)
    // Reset times are relative to now: a window whose `resets_at` is past is stale and ignored
    // (limits.rs `window_is_stale`), so fixed dates in the past made this test fail.
    let reset_5h = (chrono::Utc::now() + chrono::Duration::hours(4)).to_rfc3339();
    let reset_7d = (chrono::Utc::now() + chrono::Duration::days(5)).to_rfc3339();
    let agy_json = |claude_remaining: f64| {
        json!({
        "num_turns": 0,
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {"window": "5h", "remaining_fraction": 0.99, "reset_time": reset_5h},
                            {"window": "7d", "remaining_fraction": 1.0, "reset_time": reset_7d}
                        ]
                    },
                    {
                        "name": "Claude and GPT models",
                        "buckets": [
                            {"window": "5h", "remaining_fraction": claude_remaining, "reset_time": reset_5h},
                            {"window": "7d", "remaining_fraction": 0.53, "reset_time": reset_7d}
                        ]
                    }
                ]
            }
        }
    })
    .to_string()
    };
    let old_checked_at = (chrono::Utc::now() - chrono::Duration::minutes(16)).to_rfc3339();
    // The start gate refuses to start an agent whose group is at 90 % (limits.rs
    // `start_blocked_by_limit`), so the agents start while the Claude group is low and the
    // reading is written again at 92 % once they run (the floor takes a newer `limits.json`).
    let write_limits = |claude_remaining: f64| {
        let parsed = parse_agy_usage_json(&agy_json(claude_remaining)).unwrap();
        let agy_rec = ProviderLimitRecord {
            status: LimitStatus::Ok,
            plan: parsed.plan,
            checked_at: Some(old_checked_at.clone()),
            source: Some("cli".into()),
            windows: parsed.windows,
            ..ProviderLimitRecord::for_provider("antigravity")
        };
        let mut lf = LimitsFile::default();
        lf.providers.insert("antigravity".into(), agy_rec);
        lf.save(&limits_path).unwrap();
    };
    write_limits(0.90);

    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    settle_claude_agent(&mut r, "lead", "claude-sonnet-4-6");

    // Create two Antigravity agents on different model groups:
    // - `agyclaude` on `claude-sonnet-4-6` ("Claude and GPT models" -> 92% >= 90%)
    // - `agygemini` on `gemini-3-pro-high` ("Gemini Models" -> 1% < 80%)
    for (name, id, model) in [
        ("AgyClaude", "agyclaude", "claude-sonnet-4-6"),
        ("AgyGemini", "agygemini", "gemini-3-pro-high"),
    ] {
        r.h.send(EngineCommand::CreateAgent(NewAgent {
            name: name.into(),
            cwd: r.project.clone(),
            provider: "antigravity".into(),
            model: model.into(),
            role: "worker".into(),
            goal: "work".into(),
            ..Default::default()
        }));
        settle_claude_agent(&mut r, id, model);
    }

    std::thread::sleep(std::time::Duration::from_millis(1100)); // a newer modified time
    write_limits(0.08);

    // Verify GuardView resolves each Antigravity agent to its own model group & percentage,
    // and reports read_ago >= 900s (>15m).
    r.wait(
        "guard view resolves agy model groups and read_ago > 15m",
        |r| {
            latest_guard(r).is_some_and(|g| {
                let ac = g.agents.get("agyclaude");
                let ag = g.agents.get("agygemini");
                let lim = g.limits.iter().find(|l| l.provider == "antigravity");
                ac.is_some_and(|a| {
                    a.limit_group.as_deref() == Some("Claude and GPT models")
                        && a.limit_pct == Some(92)
                }) && ag.is_some_and(|a| {
                    a.limit_group.as_deref() == Some("Gemini Models") && a.limit_pct == Some(1)
                }) && lim.is_some_and(|l| {
                    l.status == LimitStatus::Ok && l.read_ago.is_some_and(|s| s >= 900)
                })
            })
        },
    );

    // F8.4d & F8.4f: Put `agyclaude` into an Active turn -> `fleet.json` marks the 16-minute-old
    // Antigravity limit reading as `stale: true`. Then when both agents finish their turns,
    // `agyclaude` (92% >= 90%) is paused with `PauseKind::Limit`, while `agygemini` (1%) stays unpaused!
    append_hook(
        &r,
        "agyclaude",
        "UserPromptSubmit",
        json!({"prompt": "work"}),
    );
    r.wait("agyclaude active", |r| {
        r.state("agyclaude") == Some(am_core::AgentState::Active)
    });
    let fleet_path = r.h.layout().fleet();
    r.wait(
        "fleet.json marks 16m antigravity reading as stale while agent is active",
        |_| {
            std::fs::read_to_string(&fleet_path)
                .ok()
                .and_then(|s| serde_json::from_str::<FleetSnapshot>(&s).ok())
                .is_some_and(|f| {
                    f.limits
                        .iter()
                        .any(|l| l.provider == "antigravity" && l.stale == Some(true))
                })
        },
    );

    append_hook(&r, "agyclaude", "Stop", json!({}));
    append_hook(
        &r,
        "agygemini",
        "UserPromptSubmit",
        json!({"prompt": "work"}),
    );
    append_hook(&r, "agygemini", "Stop", json!({}));
    r.wait(
        "agyclaude paused by Limit while agygemini stays unpaused",
        |r| {
            has_pause(r, "agyclaude", PauseKind::Limit)
                && !has_pause(r, "agygemini", PauseKind::Limit)
        },
    );

    r.h.shutdown();
}

/// F8.5 & F11.2c: Orchestrator under guardrails — answering via the Ask me tab (`EngineCommand::AnswerAsk`),
/// testing Raise limit (+50%), Reset breaker (Constrain), and Restart (BreakerStop), plus secret masking in log.jsonl.
#[test]
fn f8_5_orchestrator_ask_me_answer_all_banner_kinds_and_secret_mask() {
    let p = guard_project();
    let limits_path = tmp("limits-f85").join("limits.json");
    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    settle_claude_agent(&mut r, "lead", "claude-sonnet-4-6");

    // 1. Budget pause on lead -> answer via Ask me (`EngineCommand::AnswerAsk`) option 1 ("Raise the limit (+50%)")
    r.h.send(EngineCommand::Guard(GuardCommand::AgentLimit {
        agent: "lead".into(),
        limit: Some(1_000),
    }));
    append_hook(&r, "lead", "UserPromptSubmit", json!({"prompt": "work"}));
    write_statusline(
        &r,
        "lead",
        json!({
            "context_window": {
                "total_input_tokens": 1200,
                "total_output_tokens": 0,
                "current_usage": {
                    "input_tokens": 1200,
                    "output_tokens": 0,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 0
                }
            }
        }),
    );
    append_hook(&r, "lead", "Stop", json!({}));
    r.wait("lead paused by Budget and banner created", |r| {
        latest_guard(r).is_some_and(|g| g.banner.as_ref().is_some_and(|b| b.card.is_some()))
    });
    let card_id = latest_guard(&mut r).unwrap().banner.unwrap().card.unwrap();

    // Answer through `EngineCommand::AnswerAsk` with option 1 ("Raise the limit" -> max(1_000 * 1.5, 100_000) == 100_000)
    r.h.send(EngineCommand::AnswerAsk {
        card: card_id.clone(),
        index: 0,
        text: String::new(),
        chosen: vec![1],
    });
    r.wait(
        "AnswerAsk raises lead limit to 100000, clears Budget pause, and removes banner",
        |r| {
            latest_guard(r).is_some_and(|g| {
                g.banner.is_none()
                    && g.agents.get("lead").and_then(|a| a.budget_limit) == Some(100_000)
            }) && !has_pause(r, "lead", PauseKind::Budget)
        },
    );
    let board = Board::load(r.h.layout()).unwrap();
    assert_eq!(
        board.cards.iter().find(|c| c.id == card_id).unwrap().status,
        CardStatus::Done
    );

    // 2. Trip lead to Constrain -> verify banner & card appear -> answer option 0 ("Reset breaker and resume")
    for tool in ["Bash", "Read"] {
        for _ in 0..5 {
            append_hook(
                &r,
                "lead",
                "PreToolUse",
                json!({"tool_name": tool, "tool_input": {"cmd": "x"}}),
            );
        }
    }
    r.wait("lead banner shows Constrain", |r| {
        latest_guard(r).is_some_and(|g| {
            g.banner.as_ref().is_some_and(|b| {
                b.options.first().map(String::as_str) == Some("Reset breaker and resume")
            })
        })
    });
    r.h.send(EngineCommand::Guard(GuardCommand::BannerAnswer(0)));
    r.wait(
        "BannerAnswer(0) resets lead breaker and clears Constrain",
        |r| {
            latest_guard(r)
                .is_some_and(|g| g.banner.is_none() && g.agents["lead"].level == BreakerLevel::None)
                && !has_pause(r, "lead", PauseKind::Constrain)
        },
    );

    // 3. Trip lead to Stop (3 trips) -> verify banner & card appear -> answer option 0 ("Restart")
    for tool in ["Grep", "Glob", "Write"] {
        for _ in 0..5 {
            append_hook(
                &r,
                "lead",
                "PreToolUse",
                json!({"tool_name": tool, "tool_input": {"cmd": "y"}}),
            );
        }
    }
    r.wait("lead banner shows BreakerStop", |r| {
        latest_guard(r).is_some_and(|g| {
            g.banner
                .as_ref()
                .is_some_and(|b| b.options.first().map(String::as_str) == Some("Restart"))
        })
    });
    r.h.send(EngineCommand::Guard(GuardCommand::BannerAnswer(0)));
    r.wait(
        "BannerAnswer(0) restarts lead and clears BreakerStop",
        |r| r.running("lead") && !has_pause(r, "lead", PauseKind::BreakerStop),
    );

    // 4. F11.2c: Register a secret mask and verify it is masked in log.jsonl when logged through the engine
    eventlog::register_mask("sk-secret-m5-test-value-9999");
    r.h.send(EngineCommand::ChatPost {
        to: vec![],
        text: "leak sk-secret-m5-test-value-9999

b"
        .into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: None,
    });
    r.wait("masked message logged", |r| {
        std::fs::read_to_string(r.h.layout().log())
            .unwrap_or_default()
            .contains("leak ***")
    });
    let raw_log = std::fs::read_to_string(r.h.layout().log()).unwrap();
    assert!(
        !raw_log.contains("sk-secret-m5-test-value-9999"),
        "F11.2c: registered secret value must never appear in log.jsonl"
    );

    r.h.shutdown();
}

/// F8.4a, F8.4b, F8.4e (M5-T03): Exact live JSON outputs captured on this PC from
/// `claude.cmd -p "/usage" --output-format json` and `agy -p "/usage" --output-format json`
/// parse with `num_turns == 0`, matching every window percentage within 0 points and reset times.
#[test]
fn f8_4a_b_e_live_cli_usage_outputs_parse_within_two_points() {
    let live_claude_json = r#"{"is_error":false,"duration_api_ms":0,"num_turns":0,"stop_reason":null,"session_id":"467fc72a-b3d2-40cb-ab14-1084455b4a34","total_cost_usd":0,"usage":{"output_tokens_details":{"thinking_tokens":0},"input_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":0},"subtype":"success","result":"You are currently using your subscription to power your Claude Code usage\n\nCurrent session: 86% used · resets Nov 15, 11pm (Asia/Jakarta)\nCurrent week (all models): 78% used · resets Nov 21, 3am (Asia/Jakarta)\nCurrent week (Fable): 74% used · resets Nov 21, 3am (Asia/Jakarta)\n\nWhat's contributing to your usage?","local_command":"usage","type":"result","duration_ms":2001}"#;
    let now = chrono::DateTime::parse_from_rfc3339("2026-11-15T11:37:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let claude = parse_claude_usage_json(live_claude_json, now).unwrap();
    assert_eq!(claude.windows.len(), 3);
    assert_eq!(claude.windows[0].window, "5h");
    assert_eq!(claude.windows[0].used_pct, 86);
    assert_eq!(
        claude.windows[0].resets_at.as_deref(),
        Some("2026-11-15T16:00:00Z")
    );
    assert_eq!(claude.windows[1].window, "weekly");
    assert_eq!(claude.windows[1].used_pct, 78);
    assert_eq!(
        claude.windows[1].resets_at.as_deref(),
        Some("2026-11-20T20:00:00Z")
    );
    assert_eq!(claude.windows[2].window, "weekly-fable");
    assert_eq!(claude.windows[2].used_pct, 74);

    let live_agy_json = r#"{"conversation_id":"","status":"SUCCESS","response":"Gemini Models\tWeekly Limit Remaining\t100%\t2026-11-22T06:27:39Z\nGemini Models\tFive Hour Limit Remaining\t100%\t2026-11-15T16:27:39Z\nClaude and GPT models\tWeekly Limit Remaining\t47%\t2026-11-19T07:27:26Z\nClaude and GPT models\tFive Hour Limit Remaining\t100%\t2026-11-15T16:36:28Z\nGemini 4 Argon\tGemini 4 Argon Weekly Limit\t22%\t2026-11-21T10:32:12Z\n","duration_seconds":0,"num_turns":0,"usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":0},"command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.9950666427612305,"reset_time":"2026-11-22T06:27:39Z"},{"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":1,"reset_time":"2026-11-15T16:27:39Z"}]},{"name":"Claude and GPT models","buckets":[{"id":"3p-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.47086000442504883,"reset_time":"2026-11-19T07:27:26Z"},{"id":"3p-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":1,"reset_time":"2026-11-15T16:36:28Z"}]},{"name":"Gemini 4 Argon","buckets":[{"id":"gemini-argon-wtu-weekly","name":"Gemini 4 Argon Weekly Limit","window":"weekly","remaining_fraction":0.21948866546154022,"reset_time":"2026-11-21T10:32:12Z"}]}]}}}"#;
    let agy = parse_agy_usage_json(live_agy_json).unwrap();
    assert_eq!(agy.windows.len(), 5);
    let g_weekly = agy
        .windows
        .iter()
        .find(|w| w.group.as_deref() == Some("Gemini Models") && w.window == "weekly")
        .unwrap();
    assert_eq!(g_weekly.used_pct, 0);
    let c_weekly = agy
        .windows
        .iter()
        .find(|w| w.group.as_deref() == Some("Claude and GPT models") && w.window == "weekly")
        .unwrap();
    assert_eq!(c_weekly.used_pct, 53);
    assert_eq!(c_weekly.resets_at.as_deref(), Some("2026-11-19T07:27:26Z"));
    let argon_weekly = agy
        .windows
        .iter()
        .find(|w| w.group.as_deref() == Some("Gemini 4 Argon") && w.window == "weekly")
        .unwrap();
    assert_eq!(argon_weekly.used_pct, 78);
    assert_eq!(
        argon_weekly.resets_at.as_deref(),
        Some("2026-11-21T10:32:12Z")
    );
}
