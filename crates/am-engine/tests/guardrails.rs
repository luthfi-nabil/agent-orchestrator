//! Milestone 5 backend integration tests: M5-B03 (Token budgets & usage.json), M5-B04/B05
//! (Subscription usage limits & meter-as-budget), M5-B06 (Circuit breaker), M5-B07 (Orchestrator
//! banner & blocked card), and M5-B08 (fleet.json snapshot & PROTOCOL.md).

mod common;

use am_core::breaker::{BreakerLevel, RuleKey};
use am_core::budget::UsageFile;
use am_core::eventlog::{self, EventKind};
use am_core::fleet::FleetSnapshot;
use am_core::limits::{LimitStatus, LimitsFile};
use am_core::queue::{ItemState, PauseKind};
use am_engine::provider::{
    ClaudeProvider, LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry,
};
use am_engine::{EngineCommand, EngineConfig, EngineEvent, GuardCommand, GuardView};
use common::*;
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

/// A test provider that runs a plain shell (`cmd.exe` / `sh -i`) without real CLI login checks,
/// while parsing Claude Code hook & status-line JSON through `ClaudeProvider`.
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

fn guard_project() -> std::path::PathBuf {
    let p = project();
    let f = p.join(".agentmonitor/settings.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["providerCommands"]["claude"] = json!(shell_cmd());
    std::fs::write(&f, v.to_string()).unwrap();
    p
}

fn guard_cfg(limits_path: &Path) -> EngineConfig {
    let mut c = cfg();
    c.limits_path = Some(limits_path.to_path_buf());
    c.poll_limits = false;
    c.trust_folders = false;
    c.providers = vec![Arc::new(FakeClaude)];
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

/// Start `ann` on `FakeClaude` and complete its start brief so it sits idle.
fn start_claude_agent(r: &mut Rig, name: &str) -> String {
    let id = name.to_ascii_lowercase();
    r.create(name, "claude");
    r.wait("agent running", |r| r.running(&id));
    append_hook(
        r,
        &id,
        "SessionStart",
        json!({"source": "startup", "model": "claude-sonnet-4-6"}),
    );
    r.wait("brief delivering", |r| {
        r.queue(&id).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.state == ItemState::Delivering)
        })
    });
    append_hook(r, &id, "UserPromptSubmit", json!({"prompt": "brief"}));
    append_hook(r, &id, "Stop", json!({}));
    r.wait("agent idle after brief", |r| {
        r.state(&id) == Some(am_core::AgentState::Idle)
    });
    id
}

#[test]
fn m5_b03_budget_counting_warn_pause_after_turn_persistence_and_resume() {
    let p = guard_project();
    let limits_path = tmp("limits").join("limits.json");
    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    r.wait("lead running", |r| r.running("lead"));

    let ann = start_claude_agent(&mut r, "Ann");

    // Set Ann's budget limit to 10,000 tokens.
    r.h.send(EngineCommand::Guard(GuardCommand::AgentLimit {
        agent: ann.clone(),
        limit: Some(10_000),
    }));
    r.wait("ann budget_limit is 10_000", |r| {
        latest_guard(r).and_then(|g| g.agents.get(&ann).and_then(|a| a.budget_limit))
            == Some(10_000)
    });

    // Start a turn on Ann and report 8,500 counted tokens (85% -> triggers 80% warn) plus
    // 50,000 cache_read_input_tokens (which must NOT be counted).
    append_hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "work"}));
    r.wait("ann active", |r| {
        r.state(&ann) == Some(am_core::AgentState::Active)
    });

    write_statusline(
        &r,
        &ann,
        json!({
            "context_window": {
                "total_input_tokens": 58000,
                "total_output_tokens": 500,
                "used_percentage": 12.0,
                "current_usage": {
                    "input_tokens": 5000,
                    "output_tokens": 500,
                    "cache_creation_input_tokens": 3000,
                    "cache_read_input_tokens": 50000
                }
            }
        }),
    );

    r.wait("counted is 8500", |r| {
        latest_guard(r).and_then(|g| g.agents.get(&ann).and_then(|a| a.counted)) == Some(8_500)
    });

    // Now report a second model call in the SAME turn that crosses 10,000 (100%):
    // call 2 has input_tokens=2000, cache_creation=0, cache_read=58000, total_output=1000 (+500).
    // New counted delta = 2000 + 500 = 2500 -> total counted = 11,000.
    // Because Ann is still mid-turn (Active), she must NOT be paused until Stop arrives.
    write_statusline(
        &r,
        &ann,
        json!({
            "context_window": {
                "total_input_tokens": 60000,
                "total_output_tokens": 1000,
                "used_percentage": 15.0,
                "current_usage": {
                    "input_tokens": 2000,
                    "output_tokens": 500,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 58000
                }
            }
        }),
    );

    r.wait("counted is 11000 while still active", |r| {
        latest_guard(r).and_then(|g| g.agents.get(&ann).and_then(|a| a.counted)) == Some(11_000)
    });
    assert!(
        !has_pause(&mut r, &ann, PauseKind::Budget),
        "agent must finish its running turn before budget pause takes effect"
    );

    // Finish the turn -> Budget pause takes effect and a note goes to lead.
    append_hook(&r, &ann, "Stop", json!({}));
    r.wait("ann paused by budget after turn finishes", |r| {
        has_pause(r, &ann, PauseKind::Budget)
    });

    // Check log.jsonl has `budget` events (80% warn and 100% pause).
    let events = eventlog::read_all(r.h.layout()).unwrap();
    assert!(
        events.iter().any(|e| e.kind == EventKind::Budget),
        "expected `budget` event in log.jsonl"
    );

    // Resume Ann for this window ("Resume anyway") -> clears Budget pause.
    r.h.send(EngineCommand::Guard(GuardCommand::Resume(ann.clone())));
    r.wait("ann budget pause cleared by Resume override", |r| {
        !has_pause(r, &ann, PauseKind::Budget)
    });

    // Shutdown flushes `<floor>/usage.json`.
    let layout = r.h.layout().clone();
    r.h.shutdown();
    let saved = UsageFile::load(&layout).expect("usage.json saved on shutdown");
    let sum: u64 = saved.agents[&ann].iter().map(|b| b.tokens).sum();
    assert_eq!(sum, 11_000);
}

#[test]
fn m5_b04_b05_statusline_limits_warn_pause_and_persistence() {
    let p = guard_project();
    let limits_path = tmp("limits-b05").join("limits.json");
    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    r.wait("lead running", |r| r.running("lead"));

    let ann = start_claude_agent(&mut r, "Ann");

    // Start a turn and feed statusline rate_limits at 92% (crosses 80% warn and 90% pause).
    append_hook(
        &r,
        &ann,
        "UserPromptSubmit",
        json!({"prompt": "heavy work"}),
    );
    r.wait("ann active", |r| {
        r.state(&ann) == Some(am_core::AgentState::Active)
    });

    let resets_at = chrono::Utc::now().timestamp() + 3600;
    write_statusline(
        &r,
        &ann,
        json!({
            "rate_limits": {
                "five_hour": {
                    "used_percentage": 92.0,
                    "resets_at": resets_at
                },
                "seven_day": {
                    "used_percentage": 40.0,
                    "resets_at": resets_at + 86400
                }
            }
        }),
    );

    r.wait("guard view shows claude limits ok at 92%", |r| {
        latest_guard(r).is_some_and(|g| {
            g.limits
                .iter()
                .any(|l| l.provider == "claude" && l.status == LimitStatus::Ok)
                && g.agents.get(&ann).and_then(|a| a.limit_pct) == Some(92)
        })
    });

    // Finish the turn -> Limit pause takes effect.
    append_hook(&r, &ann, "Stop", json!({}));
    r.wait("ann paused by limit after turn ends", |r| {
        has_pause(r, &ann, PauseKind::Limit)
    });

    // limits.json is persisted on disk.
    let lf = LimitsFile::load(&limits_path).expect("limits.json written");
    assert_eq!(lf.providers["claude"].status, LimitStatus::Ok);

    // EventKind::Limit is recorded in log.jsonl.
    let events = eventlog::read_all(r.h.layout()).unwrap();
    assert!(
        events.iter().any(|e| e.kind == EventKind::Limit),
        "expected `limit` event in log.jsonl"
    );

    // Lower reading clears the limit pause automatically.
    write_statusline(
        &r,
        &ann,
        json!({
            "rate_limits": {
                "five_hour": {
                    "used_percentage": 15.0,
                    "resets_at": resets_at + 7200
                }
            }
        }),
    );
    r.wait("lower limit reading clears Limit pause", |r| {
        !has_pause(r, &ann, PauseKind::Limit)
    });

    r.h.shutdown();
}

#[test]
fn m5_b06_circuit_breaker_loop_storm_spend_and_reset() {
    let p = guard_project();
    let limits_path = tmp("limits-b06").join("limits.json");
    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    r.wait("lead running", |r| r.running("lead"));

    let ann = start_claude_agent(&mut r, "Ann");

    // 1. Loop rule: 5 identical PreToolUse calls -> Steer (level 1).
    for _ in 0..5 {
        append_hook(
            &r,
            &ann,
            "PreToolUse",
            json!({
                "tool_name": "Bash",
                "tool_input": {"command": "cargo test"}
            }),
        );
    }
    r.wait("ann breaker level is Steer", |r| {
        latest_guard(r).and_then(|g| g.agents.get(&ann).map(|a| a.level))
            == Some(BreakerLevel::Steer)
    });

    // 2. Storm rule: 8 PostToolUseFailure calls -> escalates to Constrain (level 2) + PauseKind::Constrain.
    for i in 0..8 {
        append_hook(
            &r,
            &ann,
            "PostToolUseFailure",
            json!({
                "tool_name": "Bash",
                "tool_input": {"command": format!("fail {i}")}
            }),
        );
    }
    r.wait(
        "ann breaker level is Constrain and queue has Constrain pause",
        |r| {
            latest_guard(r).and_then(|g| g.agents.get(&ann).map(|a| a.level))
                == Some(BreakerLevel::Constrain)
                && has_pause(r, &ann, PauseKind::Constrain)
        },
    );

    // Reset breaker clears level and removes Constrain pause.
    r.h.send(EngineCommand::Guard(GuardCommand::ResetBreaker(
        ann.clone(),
    )));
    r.wait("ann breaker reset to None and Constrain removed", |r| {
        latest_guard(r).and_then(|g| g.agents.get(&ann).map(|a| a.level))
            == Some(BreakerLevel::None)
            && !has_pause(r, &ann, PauseKind::Constrain)
    });

    // 3. Escalate to Stop: set loop_n=2, trip twice (Steer -> Constrain), then lower spend threshold
    // to 5,000 and report 6,000 tokens -> Stop (level 3) stops process and adds BreakerStop.
    r.h.send(EngineCommand::Guard(GuardCommand::Rule(RuleKey::Loop, 2)));
    r.h.send(EngineCommand::Guard(GuardCommand::Rule(
        RuleKey::Spend,
        5_000,
    )));
    r.wait("rules updated", |r| {
        latest_guard(r).is_some_and(|g| g.rules.loop_n == 2 && g.rules.spend_tokens == 5_000)
    });

    for tool in ["Read", "Write"] {
        for _ in 0..2 {
            append_hook(
                &r,
                &ann,
                "PreToolUse",
                json!({
                    "tool_name": tool,
                    "tool_input": {"file_path": "a.rs"}
                }),
            );
        }
    }
    r.wait("ann back at Constrain", |r| {
        latest_guard(r).and_then(|g| g.agents.get(&ann).map(|a| a.level))
            == Some(BreakerLevel::Constrain)
    });

    // Report 6,000 tokens -> trips Spend at level 3 (Stop).
    write_statusline(
        &r,
        &ann,
        json!({
            "context_window": {
                "total_input_tokens": 5000,
                "total_output_tokens": 1000,
                "current_usage": {
                    "input_tokens": 5000,
                    "output_tokens": 1000,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 0
                }
            }
        }),
    );

    r.wait("ann stopped by BreakerStop", |r| {
        !r.running(&ann) && has_pause(r, &ann, PauseKind::BreakerStop)
    });

    // Check EventKind::Breaker in log.jsonl.
    let events = eventlog::read_all(r.h.layout()).unwrap();
    assert!(
        events.iter().any(|e| e.kind == EventKind::Breaker),
        "expected `breaker` event in log.jsonl"
    );

    r.h.shutdown();
}

#[test]
fn m5_b07_b08_orchestrator_banner_card_and_fleet_snapshot() {
    let p = guard_project();
    let limits_path = tmp("limits-b07").join("limits.json");
    let mut r = Rig::open_with(&p, guard_cfg(&limits_path));
    r.settle("lead");

    // M5-B08: PROTOCOL.md mentions fleet.json and fleet.json is written with schema 1 and nulls.
    let proto = std::fs::read_to_string(r.h.layout().protocol_md()).unwrap();
    assert!(
        proto.contains("fleet.json"),
        "PROTOCOL.md must mention fleet.json"
    );

    let fleet_path = r.h.layout().fleet();
    r.wait("fleet.json exists on disk", |_| fleet_path.is_file());
    let fleet_raw = std::fs::read_to_string(&fleet_path).unwrap();
    let snap: FleetSnapshot = serde_json::from_str(&fleet_raw).unwrap();
    assert_eq!(snap.schema, 1);
    let lead_entry = snap.agents.iter().find(|a| a.id == "lead").unwrap();
    // Lead runs on "fake" provider without telemetry -> budget.used is None (serialized as null).
    assert_eq!(lead_entry.budget.used, None);
    let raw_json: serde_json::Value = serde_json::from_str(&fleet_raw).unwrap();
    let lead_raw = raw_json["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "lead")
        .unwrap();
    assert!(
        lead_raw["budget"]["used"].is_null(),
        "missing token reading must serialize as null, never 0"
    );

    // M5-B07: Put lead under a guardrail pause (Budget via FloorLimit).
    let ann = start_claude_agent(&mut r, "Ann");
    write_statusline(
        &r,
        &ann,
        json!({
            "context_window": {
                "total_input_tokens": 1800,
                "total_output_tokens": 200,
                "current_usage": {
                    "input_tokens": 1800,
                    "output_tokens": 200,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 0
                }
            }
        }),
    );
    r.wait("floor_used is 2000", |r| {
        latest_guard(r).and_then(|g| g.floor_used) == Some(2000)
    });

    // Lower FloorLimit to 1000 -> pauses every idle agent on the floor (including `lead`) with Budget!
    r.h.send(EngineCommand::Guard(GuardCommand::FloorLimit(1000)));
    r.wait(
        "lead paused by Budget and banner + blocked card created",
        |r| {
            latest_guard(r).is_some_and(|g| {
                g.banner
                    .as_ref()
                    .is_some_and(|b| b.card.is_some() && !b.options.is_empty())
            })
        },
    );

    let banner = latest_guard(&mut r).unwrap().banner.unwrap();
    let card_id = banner.card.clone().unwrap();

    // Verify tasks.json has the blocked card assigned to lead with a question from "app".
    let board = am_core::board::Board::load(r.h.layout()).unwrap();
    let card = board.cards.iter().find(|c| c.id == card_id).unwrap();
    assert_eq!(card.status, am_core::board::Status::Blocked);
    assert_eq!(card.assignee.as_deref(), Some("lead"));
    assert_eq!(card.human_qa[0].from.as_deref(), Some("app"));

    // Answer the banner with option 0 ("Resume anyway for this window") -> clears lead's Budget pause,
    // removes the banner, and marks the card Done.
    r.h.send(EngineCommand::Guard(GuardCommand::BannerAnswer(0)));
    r.wait("banner cleared and lead resumed", |r| {
        latest_guard(r).is_some_and(|g| g.banner.is_none())
            && !has_pause(r, "lead", PauseKind::Budget)
    });

    let board_after = am_core::board::Board::load(r.h.layout()).unwrap();
    let card_after = board_after.cards.iter().find(|c| c.id == card_id).unwrap();
    assert_eq!(card_after.status, am_core::board::Status::Done);

    r.h.shutdown();
}
