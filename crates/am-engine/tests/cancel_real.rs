//! M23a-T02 real-CLI cancel verification harness (`#[ignore]`, run by hand).
//!
//! Exercises real `agy` (Antigravity) and `claude` (Claude Code) processes in an isolated
//! `%TEMP%` scratch project folder with isolated `app.json`, `limits.json`, and `.claude.json`.
//!
//! Run:
//! `cargo test -p am-engine --test cancel_real -- --ignored --nocapture --test-threads=1`

mod common;

use am_core::activity::{self as act, Record};
use am_core::eventlog::{self, EventKind};
use am_core::message;
use am_core::queue::{Delivery, ItemState, PauseKind, QueueKind};
use am_core::registry::{AgentState, NewAgent, PermissionMode};
use am_core::FloorLayout;
use am_engine::{ComposerEvent, EngineCommand, EngineConfig, EngineEvent};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn real_cfg(scratch: &Path, lead_provider: &str, lead_model: &str) -> (PathBuf, EngineConfig) {
    let proj = scratch.join("proj");
    let floor = proj.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": lead_provider,
        "leadModel": lead_model,
        "defaultProvider": lead_provider,
        "defaultTempModel": lead_model,
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();

    let helper = PathBuf::from(r"D:\Koding\AgentMonitor\app\target\release\am-helper.exe");
    assert!(helper.exists(), "missing helper at {}", helper.display());

    let app_json = scratch.join("app.json");
    let app_json_val = serde_json::json!({
        "ignoreLimit": {
            "providers": {
                "claude": {
                    "haiku-5.5": true,
                    "claude-haiku-5-5": true,
                    "Haiku 5.5": true
                }
            }
        }
    });
    std::fs::write(&app_json, app_json_val.to_string()).unwrap();

    let mut cfg = EngineConfig {
        hook_exe: helper,
        app_json: Some(app_json),
        limits_path: Some(scratch.join("limits.json")),
        claude_config_path: Some(scratch.join("claude.json")),
        poll_limits: false,
        // Keep interrupt_idle long so fast screen cancel (~1-2 s) is unmistakably proven.
        interrupt_idle: Duration::from_secs(60),
        ..EngineConfig::default()
    };
    for m in ["haiku-5.5", "claude-haiku-5-5", "Haiku 5.5", "haiku"] {
        cfg.ignore_limit.set("claude", m, true);
    }
    (proj, cfg)
}

fn drain_composer(rig: &mut common::Rig) -> Vec<ComposerEvent> {
    rig.drain();
    rig.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Composer(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn wait_until_agent(
    rig: &mut common::Rig,
    agent: &str,
    timeout: Duration,
    what: &str,
    pred: impl Fn(&mut common::Rig) -> bool,
) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if pred(rig) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let screen = rig.text(agent);
    let st = rig.state(agent);
    let q = rig.queue(agent);
    let cevs = drain_composer(rig);
    let errs = rig.errors();
    panic!(
        "timed out after {:?} waiting for: {what}\n--- state ---\n{st:?}\n--- queue ---\n{q:#?}\n--- errors ---\n{errs:?}\n--- composer events ---\n{cevs:#?}\n--- {agent} screen ---\n{screen}",
        start.elapsed()
    );
}

fn wait_until(
    rig: &mut common::Rig,
    timeout: Duration,
    what: &str,
    pred: impl Fn(&mut common::Rig) -> bool,
) {
    wait_until_agent(rig, "lead", timeout, what, pred);
}

fn read_activity(layout: &FloorLayout, agent: &str) -> Vec<Record> {
    let raw = std::fs::read_to_string(layout.agent(agent).activity()).unwrap_or_default();
    raw.lines()
        .filter_map(|l| serde_json::from_str::<Record>(l).ok())
        .collect()
}

fn is_genuinely_ready(rig: &mut common::Rig, agent: &str) -> bool {
    if !rig.running(agent) || rig.state(agent) != Some(AgentState::Idle) {
        return false;
    }
    let open = rig
        .queue(agent)
        .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()));
    if !open {
        return false;
    }
    let full = rig.text(agent).to_lowercase();
    let tail: Vec<&str> = full
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .rev()
        .take(6)
        .collect();
    let tail_joined = tail.join("\n");
    let busy = tail_joined.contains("esc to cancel")
        || tail_joined.contains("esc to interrupt")
        || tail_joined.contains("running command...")
        || tail_joined.contains("thinking...")
        || tail_joined.contains("generating...");
    let ready = tail_joined.contains("? for shortcuts")
        || tail_joined.contains("bypass permissions on")
        || tail_joined.contains("accept edits on");
    ready && !busy
}

#[test]
#[ignore = "T02 real CLI: Antigravity (agy) cancel, 0.5s Esc, permission refusal, message/pause"]
fn real_agy_cancel_suite() {
    let scratch = common::tmp("real-agy");
    let _guard = TempDirGuard(scratch.clone());
    let (proj, cfg) = real_cfg(&scratch, "antigravity", "gemini-4-hydrogen-low");
    let mut rig = common::Rig::open_with(&proj, cfg);

    // Wait for lead (agy) to boot, accept any startup dialog, prove brief, and settle idle.
    wait_until(&mut rig, Duration::from_secs(90), "agy lead idle", |r| {
        is_genuinely_ready(r, "lead")
    });
    println!("[agy] lead settled idle");

    // 1. Mid-turn Cancel ends the turn within ~2s, logs interrupted, never opens Rewind.
    rig.h.send(EngineCommand::QueueAdd {
        agent: "lead".into(),
        text: "Run: ping -n 20 127.0.0.1".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    wait_until(
        &mut rig,
        Duration::from_secs(30),
        "agy ping active & proven",
        |r| {
            r.state("lead") == Some(AgentState::Active)
                && r.queue("lead").is_some_and(|q| {
                    q.items.iter().any(|i| {
                        i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivered
                    })
                })
                && !r.h.terminal("lead").unwrap().inject_pending()
        },
    );
    std::thread::sleep(Duration::from_secs(2));
    let cancel_t0 = Instant::now();
    rig.h.send(EngineCommand::CancelTurn("lead".into()));
    wait_until(
        &mut rig,
        Duration::from_secs(12),
        "agy TurnCancelled #1",
        |r| {
            drain_composer(r)
                .iter()
                .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "lead"))
        },
    );
    let elapsed_1 = cancel_t0.elapsed();
    let screen_1 = rig.text("lead");
    println!(
        "[agy] #1 mid-turn cancel took {:?}\nscreen tail:\n{}",
        elapsed_1, screen_1
    );
    assert!(
        !screen_1.to_lowercase().contains("rewind conversation"),
        "agy must never open Rewind dialog"
    );
    assert!(
        rig.queue("lead")
            .unwrap()
            .pause_reasons
            .iter()
            .any(|p| p.reason == PauseKind::Cancelled),
        "queue should have PauseKind::Cancelled"
    );

    // 2. Cancel ~0.5 s after Enter (should lift pause first via QueueAdd, then cancel at 0.5s).
    rig.h.send(EngineCommand::QueueAdd {
        agent: "lead".into(),
        text: "Run: ping -n 20 127.0.0.1".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    wait_until(
        &mut rig,
        Duration::from_secs(15),
        "agy #2 enter sent",
        |r| {
            r.state("lead") == Some(AgentState::Active)
                && r.queue("lead").is_some_and(|q| {
                    q.items
                        .iter()
                        .filter(|i| i.item.kind == QueueKind::Prompt)
                        .count()
                        >= 2
                        && q.items
                            .iter()
                            .rfind(|i| i.item.kind == QueueKind::Prompt)
                            .is_some_and(|i| {
                                matches!(i.item.state, ItemState::Delivering | ItemState::Delivered)
                            })
                })
                && !r.h.terminal("lead").unwrap().inject_pending()
        },
    );
    std::thread::sleep(Duration::from_millis(500));
    let cancel_t1 = Instant::now();
    rig.h.send(EngineCommand::CancelTurn("lead".into()));
    wait_until(
        &mut rig,
        Duration::from_secs(12),
        "agy TurnCancelled #2",
        |r| {
            drain_composer(r)
                .iter()
                .filter(
                    |e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "lead"),
                )
                .count()
                >= 2
        },
    );
    let elapsed_2 = cancel_t1.elapsed();
    let tc2 = drain_composer(&mut rig)
        .into_iter()
        .filter(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "lead"))
        .next_back()
        .unwrap();
    println!(
        "[agy] #2 0.5s-after-Enter cancel took {:?}: {:?}",
        elapsed_2, tc2
    );
    assert!(
        !rig.text("lead")
            .to_lowercase()
            .contains("rewind conversation"),
        "agy must never open Rewind dialog on #2"
    );

    // 3. Test cancelled message is not re-sent + Send/Steer lifts cancel pause (with a worker agent on agy).
    rig.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "Worker".into(),
        cwd: proj.clone(),
        provider: "antigravity".into(),
        model: "gemini-4-hydrogen-low".into(),
        role: "helper".into(),
        goal: "run short commands".into(),
        skip_permissions: Some(true),
        ..Default::default()
    }));
    wait_until(&mut rig, Duration::from_secs(90), "worker agy idle", |r| {
        is_genuinely_ready(r, "worker")
    });
    // Send an agent message from lead -> worker and cancel it mid-turn.
    rig.send_file(
        "lead",
        "m1.json",
        serde_json::json!({
            "to": "worker",
            "act": "request",
            "subject": "run ping",
            "body": "Run: ping -n 20 127.0.0.1"
        }),
    );
    wait_until(
        &mut rig,
        Duration::from_secs(30),
        "worker message active",
        |r| {
            r.state("worker") == Some(AgentState::Active)
                && r.queue("worker").is_some_and(|q| {
                    q.items.iter().any(|i| {
                        i.item.kind == QueueKind::Messages && i.item.state == ItemState::Delivered
                    })
                })
                && !r.h.terminal("worker").unwrap().inject_pending()
        },
    );
    std::thread::sleep(Duration::from_secs(1));
    rig.h.send(EngineCommand::CancelTurn("worker".into()));
    wait_until(
        &mut rig,
        Duration::from_secs(12),
        "worker TurnCancelled",
        |r| {
            drain_composer(r).iter().any(
                |e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "worker"),
            )
        },
    );
    assert!(
        message::list_inbox(rig.h.layout(), "worker")
            .unwrap()
            .is_empty(),
        "cancelled message must leave inbox/"
    );
    assert_eq!(
        std::fs::read_dir(rig.h.layout().agent("worker").inbox_cancelled())
            .unwrap()
            .count(),
        1,
        "cancelled message must move to inbox/.cancelled/"
    );
    // Send a second agent message while paused by Cancelled: it must stay held!
    rig.send_file(
        "lead",
        "m2.json",
        serde_json::json!({
            "to": "worker",
            "act": "inform",
            "subject": "queued note",
            "body": "Reply DONE"
        }),
    );
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(rig.state("worker"), Some(AgentState::Idle));
    assert_eq!(
        message::list_inbox(rig.h.layout(), "worker").unwrap().len(),
        1
    );
    // Steer lifts PauseKind::Cancelled!
    rig.h.send(EngineCommand::QueueAdd {
        agent: "worker".into(),
        text: "Reply with just OK".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    wait_until(
        &mut rig,
        Duration::from_secs(15),
        "worker steer lifted cancel pause",
        |r| {
            !r.queue("worker")
                .unwrap()
                .pause_reasons
                .iter()
                .any(|p| p.reason == PauseKind::Cancelled)
        },
    );
    println!("[agy] cancelled message filed + Steer lifted PauseKind::Cancelled");

    // Check activity & event logs for lead.
    let acts = read_activity(rig.h.layout(), "lead");
    let has_interrupted_turn_end = acts
        .iter()
        .any(|r| r.kind == act::kind::TURN_END && r.str("end") == Some("interrupted"));
    println!(
        "[agy] lead activity records={} has_turn_end_interrupted={has_interrupted_turn_end}",
        acts.len()
    );
    for r in &acts {
        println!("[agy] activity: {r:?}");
    }
    let logs = eventlog::read_all(rig.h.layout()).unwrap();
    assert!(
        logs.iter().any(|e| e.kind == EventKind::Cancel
            && e.agent.as_deref() == Some("lead")
            && e.data["outcome"] == "cancelled"),
        "log.jsonl must record Cancel outcome=cancelled"
    );
    assert!(
        has_interrupted_turn_end,
        "M23a.7c bug: lead activity.jsonl missing turn-end: interrupted on screen provider agy"
    );
    println!("[agy] CORE CHECKS PASSED (elapsed_1={elapsed_1:?}, elapsed_2={elapsed_2:?})");
}

#[test]
#[ignore = "T02 real CLI: Antigravity (agy) CancelRefused at permission prompt"]
fn real_agy_permission_refusal() {
    let scratch = common::tmp("real-agy-perm");
    let _guard = TempDirGuard(scratch.clone());
    let (proj, cfg) = real_cfg(&scratch, "antigravity", "gemini-4-hydrogen-low");
    let mut rig = common::Rig::open_with(&proj, cfg);
    wait_until(&mut rig, Duration::from_secs(90), "lead agy idle", |r| {
        is_genuinely_ready(r, "lead")
    });

    // Permission prompt refusal (skip_permissions: Some(false), PermissionMode::AcceptEdits).
    rig.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "AskAgy".into(),
        cwd: proj.clone(),
        provider: "antigravity".into(),
        model: "gemini-4-hydrogen-low".into(),
        role: "helper".into(),
        goal: "execute requested shell commands using your shell tool".into(),
        permission_mode: PermissionMode::AcceptEdits,
        skip_permissions: Some(false),
        ..Default::default()
    }));
    wait_until_agent(
        &mut rig,
        "askagy",
        Duration::from_secs(90),
        "askagy idle",
        |r| is_genuinely_ready(r, "askagy"),
    );
    rig.h.send(EngineCommand::QueueAdd {
        agent: "askagy".into(),
        text: "Run this shell command right now: ping -n 2 127.0.0.1".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    wait_until_agent(
        &mut rig,
        "askagy",
        Duration::from_secs(15),
        "askagy prompt delivered",
        |r| {
            r.state("askagy") == Some(AgentState::Active)
                && r.queue("askagy").is_some_and(|q| {
                    q.items
                        .iter()
                        .any(|i| i.item.kind == QueueKind::Prompt && !i.item.state.is_open())
                })
                && !r.h.terminal("askagy").unwrap().inject_pending()
        },
    );
    let perm_start = Instant::now();
    let mut saw_perm = false;
    while perm_start.elapsed() < Duration::from_secs(45) {
        let scr = rig.text("askagy");
        if am_engine::provider_screen::classify("antigravity", &scr)
            == am_engine::provider_screen::ScreenState::PermissionPrompt
        {
            saw_perm = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    println!(
        "[agy] AskAgy permission prompt reached={saw_perm}\n{}",
        rig.text("askagy")
    );
    assert!(saw_perm, "did not reach a permission prompt on AskAgy");
    rig.h.send(EngineCommand::CancelTurn("askagy".into()));
    wait_until_agent(
        &mut rig,
        "askagy",
        Duration::from_secs(10),
        "askagy CancelRefused",
        |r| {
            drain_composer(r).iter().any(|e| {
                matches!(
                    e,
                    ComposerEvent::CancelRefused { agent, reason }
                        if agent == "askagy" && reason.contains("permission")
                )
            })
        },
    );
    println!("[agy] CancelRefused at permission prompt verified!");
}

#[test]
#[ignore = "T02 real CLI: Claude Code cancel, 0.5s Esc + Ctrl+U, permission refusal"]
fn real_claude_cancel_suite() {
    let scratch = common::tmp("real-claude");
    let _guard = TempDirGuard(scratch.clone());
    let (proj, cfg) = real_cfg(&scratch, "claude", "haiku-5.5");
    let mut rig = common::Rig::open_with(&proj, cfg);

    // Wait for lead (claude) to boot and become idle after brief.
    wait_until(&mut rig, Duration::from_secs(90), "claude lead idle", |r| {
        is_genuinely_ready(r, "lead")
    });
    println!("[claude] lead settled idle\n{}", rig.text("lead"));

    // 1. Mid-turn Cancel ends the turn within ~2s without waiting for 60s interrupt_idle.
    rig.h.send(EngineCommand::QueueAdd {
        agent: "lead".into(),
        text: "Run: ping -n 20 127.0.0.1".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    wait_until(
        &mut rig,
        Duration::from_secs(30),
        "claude ping active & proven",
        |r| {
            r.state("lead") == Some(AgentState::Active)
                && r.queue("lead").is_some_and(|q| {
                    q.items.iter().any(|i| {
                        i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivered
                    })
                })
                && !r.h.terminal("lead").unwrap().inject_pending()
        },
    );
    std::thread::sleep(Duration::from_secs(2));
    let cancel_t0 = Instant::now();
    rig.h.send(EngineCommand::CancelTurn("lead".into()));
    wait_until(
        &mut rig,
        Duration::from_secs(12),
        "claude TurnCancelled #1",
        |r| {
            drain_composer(r)
                .iter()
                .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "lead"))
        },
    );
    let elapsed_1 = cancel_t0.elapsed();
    println!(
        "[claude] #1 mid-turn cancel took {:?}\nscreen:\n{}",
        elapsed_1,
        rig.text("lead")
    );
    assert!(
        elapsed_1 < Duration::from_secs(8),
        "claude cancel must finish fast via screen, not 60s interrupt_idle"
    );

    // 2. Cancel ~0.5s after Enter: leftover text cleared via Ctrl+U or warning emitted.
    rig.h.send(EngineCommand::QueueAdd {
        agent: "lead".into(),
        text: "Run: ping -n 20 127.0.0.1".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    wait_until(
        &mut rig,
        Duration::from_secs(20),
        "claude #2 enter sent",
        |r| {
            r.state("lead") == Some(AgentState::Active)
                && r.queue("lead").is_some_and(|q| {
                    q.items
                        .iter()
                        .filter(|i| i.item.kind == QueueKind::Prompt)
                        .count()
                        >= 2
                        && q.items
                            .iter()
                            .rfind(|i| i.item.kind == QueueKind::Prompt)
                            .is_some_and(|i| {
                                matches!(i.item.state, ItemState::Delivering | ItemState::Delivered)
                            })
                })
                && !r.h.terminal("lead").unwrap().inject_pending()
        },
    );
    std::thread::sleep(Duration::from_millis(500));
    let cancel_t1 = Instant::now();
    rig.h.send(EngineCommand::CancelTurn("lead".into()));
    wait_until(
        &mut rig,
        Duration::from_secs(12),
        "claude TurnCancelled #2",
        |r| {
            drain_composer(r)
                .iter()
                .filter(
                    |e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "lead"),
                )
                .count()
                >= 2
        },
    );
    let elapsed_2 = cancel_t1.elapsed();
    let tc2 = drain_composer(&mut rig)
        .into_iter()
        .filter(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "lead"))
        .next_back()
        .unwrap();
    println!(
        "[claude] #2 0.5s-after-Enter cancel took {:?}: {:?}\nscreen:\n{}",
        elapsed_2,
        tc2,
        rig.text("lead")
    );

    // 3. Send lifts cancel pause (let's verify Send lifts PauseKind::Cancelled cleanly).
    rig.h.send(EngineCommand::QueueAdd {
        agent: "lead".into(),
        text: "Reply with just OK".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    wait_until(
        &mut rig,
        Duration::from_secs(20),
        "claude send lifted cancel pause",
        |r| {
            !r.queue("lead")
                .unwrap()
                .pause_reasons
                .iter()
                .any(|p| p.reason == PauseKind::Cancelled)
        },
    );
    wait_until(
        &mut rig,
        Duration::from_secs(45),
        "claude idle after OK",
        |r| r.state("lead") == Some(AgentState::Idle),
    );

    let acts = read_activity(rig.h.layout(), "lead");
    assert!(
        acts.iter()
            .any(|r| r.kind == act::kind::TURN_END && r.str("end") == Some("interrupted")),
        "claude activity.jsonl must record turn-end: interrupted"
    );
    let logs = eventlog::read_all(rig.h.layout()).unwrap();
    assert!(
        logs.iter().any(|e| e.kind == EventKind::Cancel
            && e.agent.as_deref() == Some("lead")
            && e.data["outcome"] == "cancelled"),
        "log.jsonl must record Cancel outcome=cancelled"
    );
    println!("[claude] CORE CHECKS PASSED (elapsed_1={elapsed_1:?}, elapsed_2={elapsed_2:?})");
}

#[test]
#[ignore = "T02 real CLI: Claude Code CancelRefused at permission prompt"]
fn real_claude_permission_refusal() {
    let scratch = common::tmp("real-claude-perm");
    let _guard = TempDirGuard(scratch.clone());
    let (proj, cfg) = real_cfg(&scratch, "claude", "haiku-5.5");
    let mut rig = common::Rig::open_with(&proj, cfg);

    // 4. Permission prompt refusal on Claude (skip_permissions: Some(false), PermissionMode::AcceptEdits).
    rig.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "AskClaude".into(),
        cwd: proj.clone(),
        provider: "claude".into(),
        model: "haiku-5.5".into(),
        role: "helper".into(),
        goal: "execute requested bash commands directly using the Bash tool".into(),
        permission_mode: PermissionMode::AcceptEdits,
        skip_permissions: Some(false),
        ..Default::default()
    }));
    wait_until_agent(
        &mut rig,
        "askclaude",
        Duration::from_secs(90),
        "askclaude idle",
        |r| is_genuinely_ready(r, "askclaude"),
    );
    rig.h.send(EngineCommand::QueueAdd {
        agent: "askclaude".into(),
        text: "Use the Bash tool to run: ping -n 2 127.0.0.1".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    wait_until_agent(
        &mut rig,
        "askclaude",
        Duration::from_secs(15),
        "askclaude prompt delivered",
        |r| {
            r.state("askclaude") == Some(AgentState::Active)
                && r.queue("askclaude").is_some_and(|q| {
                    q.items
                        .iter()
                        .any(|i| i.item.kind == QueueKind::Prompt && !i.item.state.is_open())
                })
                && !r.h.terminal("askclaude").unwrap().inject_pending()
        },
    );
    let perm_start = Instant::now();
    let mut saw_perm = false;
    while perm_start.elapsed() < Duration::from_secs(45) {
        let scr = rig.text("askclaude");
        if am_engine::provider_screen::classify("claude", &scr)
            == am_engine::provider_screen::ScreenState::PermissionPrompt
        {
            saw_perm = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    println!(
        "[claude] AskClaude permission prompt reached={saw_perm}\n{}",
        rig.text("askclaude")
    );
    assert!(saw_perm, "did not reach a permission prompt on AskClaude");
    rig.h.send(EngineCommand::CancelTurn("askclaude".into()));
    wait_until_agent(
        &mut rig,
        "askclaude",
        Duration::from_secs(10),
        "askclaude CancelRefused",
        |r| {
            drain_composer(r).iter().any(|e| {
                matches!(
                    e,
                    ComposerEvent::CancelRefused { agent, reason }
                        if agent == "askclaude" && reason.contains("permission")
                )
            })
        },
    );
    println!("[claude] CancelRefused at permission prompt verified!");
}
