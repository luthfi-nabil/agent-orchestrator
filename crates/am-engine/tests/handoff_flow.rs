//! Integration tests for M23d (Job Handoff, `docs/plan-m23b-d.md` §4, M23d.1a–M23d.4b) plus
//! `review-m23c.md` S2 & S3.

mod common;
use common::{cfg, project, shell_cmd, tmp, Rig};

use am_core::automation::Schedule;
use am_core::board::{with_board, Card, HumanQa, Status};
use am_core::eventlog::{self, EventKind};
use am_core::handoff::{HandoffJournal, JournalStage, LeadLimitFallback};
use am_core::layout::LEAD_ID;
use am_core::limits::{LimitStatus, LimitWindowRecord, LimitsFile, ProviderLimitRecord};
use am_core::message::{self, Act, MessageDraft};
use am_core::queue::{Delivery, ItemState, PauseKind, Queue, QueueItem, QueueSource};
use am_core::registry::{AgentPatch, NewAgent, Registry};
use am_core::FloorLayout;
use am_engine::automations::MissionSave;
use am_engine::provider::{LaunchCtx, LaunchSpec, Provider, ProviderError, Telemetry};
use am_engine::webhooks::WebhookSave;
use am_engine::{
    EngineCommand, EngineEvent, GenericProvider, GuardCommand, GuardView, HandoffEvent,
    HandoffPreviewView, HandoffTarget, StopReason,
};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct FakeTeleProvider {
    name: &'static str,
}

impl Provider for FakeTeleProvider {
    fn name(&self) -> &str {
        self.name
    }

    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        GenericProvider {
            name: self.name.to_owned(),
        }
        .launch(ctx)
    }

    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }

    fn uses_telemetry(&self) -> bool {
        true
    }

    fn supports_session_resume(&self) -> bool {
        self.name == "claude"
    }

    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        let ev = v.get("ev")?.as_str()?;
        let p = v.get("payload").cloned().unwrap_or(serde_json::Value::Null);
        match ev {
            "session" | "SessionStart" => Some(Telemetry::Session {
                source: p
                    .get("source")
                    .and_then(|s| s.as_str())
                    .unwrap_or("startup")
                    .to_owned(),
                model: None,
                session_id: p
                    .get("session_id")
                    .and_then(|s| s.as_str())
                    .map(str::to_owned),
            }),
            "prompt" | "UserPromptSubmit" => Some(Telemetry::Prompt {
                text: p.get("prompt").and_then(|s| s.as_str()).map(str::to_owned),
            }),
            "stop" | "Stop" => Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::None,
            }),
            "status" => Some(Telemetry::Status {
                tokens: p.get("tokens").and_then(|x| x.as_u64()),
                cost_usd: None,
                context_pct: None,
                model: None,
                model_name: None,
                current_usage: p.get("tokens").and_then(|x| x.as_u64()).map(|tok| {
                    am_core::budget::CallUsage {
                        input_tokens: tok,
                        output_tokens: 0,
                        cache_creation_input_tokens: 0,
                        cache_read_input_tokens: 0,
                    }
                }),
                rate_limits: vec![],
            }),
            "tool" => Some(Telemetry::Tool {
                name: p
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Read")
                    .to_owned(),
                input: p
                    .get("input")
                    .and_then(|x| x.as_str())
                    .unwrap_or("same")
                    .to_owned(),
            }),
            "tool_done" => Some(Telemetry::ToolDone {
                name: p
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Bash")
                    .to_owned(),
                error: p.get("error").and_then(|x| x.as_bool()).unwrap_or(true),
            }),
            _ => None,
        }
    }
}

fn push_tele(layout: &FloorLayout, agent: &str, line: serde_json::Value) {
    let p = layout.agent(agent).telemetry_events();
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
        .unwrap();
    writeln!(f, "{line}").unwrap();
}

fn settle_tele(r: &mut Rig, id: &str, session_id: &str) {
    r.wait(&format!("{id} running"), |r| r.running(id));
    push_tele(
        r.h.layout(),
        id,
        json!({ "ev": "SessionStart", "payload": { "source": "startup", "session_id": session_id } }),
    );
    r.wait(&format!("{id} brief delivering"), |r| {
        r.queue(id).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.state == ItemState::Delivering)
        })
    });
    r.wait(&format!("{id} inject finished"), |r| {
        !r.h.terminal(id).is_some_and(|t| t.inject_pending())
    });
    push_tele(
        r.h.layout(),
        id,
        json!({ "ev": "UserPromptSubmit", "payload": { "prompt": "boot" } }),
    );
    r.wait(&format!("{id} active"), |r| {
        r.state(id) == Some(am_core::registry::AgentState::Active)
    });
    push_tele(
        r.h.layout(),
        id,
        json!({ "ev": "Stop", "payload": { "background_tasks": [], "session_crons": [] } }),
    );
    r.wait(&format!("{id} tele ready"), |r| {
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == id)
            .is_some_and(|a| a.running && !a.brief_unconfirmed && a.queue_len == 0)
            && r.state(id) == Some(am_core::registry::AgentState::Idle)
    });
}

fn wait_handoff_event<T: Clone>(
    r: &mut Rig,
    what: &str,
    mut f: impl FnMut(&HandoffEvent) -> Option<T>,
) -> T {
    let t = Instant::now();
    let mut start = 0;
    while t.elapsed() < Duration::from_secs(25) {
        r.drain();
        for ev in &r.events[start..] {
            if let EngineEvent::Handoff(he) = ev {
                if let Some(v) = f(he) {
                    return v;
                }
            }
        }
        start = r.events.len();
        std::thread::sleep(Duration::from_millis(40));
    }
    panic!("timed out waiting for: {what}");
}

fn guard_view(r: &mut Rig) -> GuardView {
    r.drain();
    r.events
        .iter()
        .rev()
        .find_map(|e| match e {
            EngineEvent::Guard(g) => Some((**g).clone()),
            _ => None,
        })
        .expect("no guard view yet")
}

fn set_limits_file(limits_path: &std::path::Path, records: Vec<(&str, u8, u8, Option<&str>)>) {
    let mut lf = LimitsFile::default();
    for (prov, pct, pause_pct, group) in records {
        let mut r = ProviderLimitRecord {
            provider: prov.into(),
            status: LimitStatus::Ok,
            pause_pct,
            warn_pct: pause_pct.saturating_sub(10),
            checked_at: Some("2026-12-20T12:00:00Z".into()),
            ..Default::default()
        };
        r.windows.push(LimitWindowRecord {
            group: group.map(str::to_owned),
            window: "5h".into(),
            used_pct: pct,
            resets_at: Some("2099-01-01T00:00:00Z".into()),
        });
        lf.providers.insert(prov.into(), r);
    }
    lf.save(limits_path).unwrap();
}

#[test]
fn lead_switch_preserves_identity_and_clears_limit_breaker_keeping_user_and_budget() {
    let p = project();
    let limits_path = tmp("limits").join("limits.json");
    // claude is at 95% (over 90% pause); antigravity Gemini 4 Neon is at 95% (limited);
    // antigravity Claude and GPT models group is at 10% (available!).
    let mut lf = LimitsFile::default();
    let mut claude_lim = ProviderLimitRecord {
        provider: "claude".into(),
        status: LimitStatus::Ok,
        pause_pct: 90,
        warn_pct: 80,
        checked_at: Some("2026-12-20T12:00:00Z".into()),
        ..Default::default()
    };
    claude_lim.windows.push(LimitWindowRecord {
        group: None,
        window: "5h".into(),
        used_pct: 50,
        resets_at: Some("2099-01-01T00:00:00Z".into()),
    });
    lf.providers.insert("claude".into(), claude_lim);

    let mut agy_lim = ProviderLimitRecord {
        provider: "antigravity".into(),
        status: LimitStatus::Ok,
        pause_pct: 90,
        warn_pct: 80,
        checked_at: Some("2026-12-20T12:00:00Z".into()),
        ..Default::default()
    };
    agy_lim.windows.push(LimitWindowRecord {
        group: Some("Gemini 4 Neon".into()),
        window: "5h".into(),
        used_pct: 95,
        resets_at: Some("2099-01-01T00:00:00Z".into()),
    });
    agy_lim.windows.push(LimitWindowRecord {
        group: Some("Claude and GPT models".into()),
        window: "5h".into(),
        used_pct: 10,
        resets_at: Some("2099-01-01T00:00:00Z".into()),
    });
    lf.providers.insert("antigravity".into(), agy_lim);
    lf.save(&limits_path).unwrap();

    std::fs::write(
        p.join(".agentmonitor").join("settings.json"),
        json!({
            "leadProvider": "claude",
            "leadModel": "sonnet-5.5",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "providerCommands": {
                "claude": shell_cmd(),
                "antigravity": shell_cmd(),
                "fake": shell_cmd()
            }
        })
        .to_string(),
    )
    .unwrap();

    let mut c = cfg();
    c.limits_path = Some(limits_path.clone());
    c.providers = vec![
        Arc::new(FakeTeleProvider { name: "claude" }),
        Arc::new(FakeTeleProvider {
            name: "antigravity",
        }),
    ];
    let mut r = Rig::open_with(&p, c);
    settle_tele(&mut r, LEAD_ID, "lead-sess-1");

    // Seed lead memory, handoff, activity, board, card, queue, inbox, and a running temp.
    let lead_al = r.h.layout().agent(LEAD_ID);
    std::fs::write(
        lead_al.memory(),
        "## Rules (never moved)\n- Keep id lead.\n\n## Notes\n- Switched once.\n",
    )
    .unwrap();
    std::fs::write(
        lead_al.handoff(),
        "## AMN-1 | Lead work\n_touched: 2026-12-20T00:00:00Z_\nState: in progress\n",
    )
    .unwrap();
    std::fs::write(
        r.h.layout().board_md(),
        "# Plan board\n\n## M23d\nSwitch lead cleanly.\n",
    )
    .unwrap();
    r.h.send(EngineCommand::BoardCreate {
        title: "Open lead card".into(),
        status: Status::Doing,
        assignee: Some(LEAD_ID.into()),
        priority: Some(1),
        deps: vec![],
        prd: None,
    });
    r.h.send(EngineCommand::QueuePause(LEAD_ID.into()));
    r.h.send(EngineCommand::Guard(GuardCommand::LimitPause {
        provider: "claude".into(),
        pct: 40,
    }));
    // Trigger PauseKind::Budget via low floor limit + status usage, and PauseKind::BreakerStop
    // via loop_n=2 (6 identical tool calls escalate Steer -> Constrain -> Stop).
    r.h.send(EngineCommand::Guard(GuardCommand::Rule(
        am_core::breaker::RuleKey::Loop,
        2,
    )));
    r.h.send(EngineCommand::Guard(GuardCommand::FloorLimit(1000)));
    push_tele(
        r.h.layout(),
        LEAD_ID,
        json!({ "ev": "status", "payload": { "tokens": 5000 } }),
    );
    for _ in 0..6 {
        push_tele(
            r.h.layout(),
            LEAD_ID,
            json!({ "ev": "tool", "payload": { "name": "Read", "input": "same" } }),
        );
    }
    r.h.send(EngineCommand::QueueAdd {
        agent: LEAD_ID.into(),
        text: "QUEUED_LEAD_WORK".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait(
        "lead gets User, Limit, Budget, and BreakerStop pauses",
        |r| {
            let g = guard_view(r);
            g.agents.get(LEAD_ID).is_some_and(|a| {
                a.pause.contains(&PauseKind::User)
                    && a.pause.contains(&PauseKind::Limit)
                    && a.pause.contains(&PauseKind::Budget)
                    && a.pause.contains(&PauseKind::BreakerStop)
            })
        },
    );
    // Simulate a running temp owned by lead.
    let spawn_dir = r.h.layout().spawn_requests();
    std::fs::create_dir_all(&spawn_dir).unwrap();
    std::fs::write(
        spawn_dir.join("t1.json"),
        json!({
            "objective": "Temp helper work",
            "cwd": p,
            "name": "helper-temp",
            "provider": "fake",
            "model": "m",
            "isolate": false
        })
        .to_string(),
    )
    .unwrap();
    r.wait("temp running", |r| r.running("helper-temp"));

    // 1. Refusal when target model is at usage limit (`gemini-4-neon-high` is at 95%).
    r.h.send(EngineCommand::HandoffLead {
        provider: "antigravity".into(),
        model: "gemini-4-neon-high".into(),
        note: "should fail".into(),
        summarize: false,
    });
    let reason = wait_handoff_event(&mut r, "target limited failure", |he| match he {
        HandoffEvent::Failed {
            kind,
            source,
            reason,
        } if kind == "lead" && source == LEAD_ID => Some(reason.clone()),
        _ => None,
    });
    assert!(
        reason.contains("limit reached"),
        "unexpected reason: {reason}"
    );
    assert_eq!(
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == LEAD_ID)
            .unwrap()
            .record
            .provider,
        "claude"
    );

    // 2. Valid switch to `antigravity` / `claude-sonnet-5-5-medium` (10% limit).
    r.h.send(EngineCommand::HandoffLead {
        provider: "antigravity".into(),
        model: "Claude Sonnet 5.5 (Medium)".into(),
        note: "Continue M23d verification".into(),
        summarize: true,
    });
    let (prov, model, summary_note) =
        wait_handoff_event(&mut r, "lead switch done", |he| match he {
            HandoffEvent::Done {
                kind,
                source,
                target,
                provider,
                model,
                summary_note,
            } if kind == "lead" && source == LEAD_ID && target == LEAD_ID => {
                Some((provider.clone(), model.clone(), summary_note.clone()))
            }
            _ => None,
        });
    assert_eq!(prov.as_deref(), Some("antigravity"));
    assert_eq!(model.as_deref(), Some("claude-sonnet-5-5-medium"));
    // Lead was paused by User, so summary must be skipped immediately without waiting 45s.
    assert!(
        summary_note
            .as_deref()
            .is_some_and(|s| s.contains("skipped")),
        "expected skipped summary note, got {summary_note:?}"
    );

    let v = r.view();
    let lead = v.agents.iter().find(|a| a.record.id == LEAD_ID).unwrap();
    assert_eq!(lead.record.provider, "antigravity");
    assert_eq!(lead.record.model, "claude-sonnet-5-5-medium");
    // User & Budget pauses are kept; Limit & BreakerStop pauses are cleared!
    assert!(lead
        .pause_reasons
        .iter()
        .any(|p| p.reason == PauseKind::User));
    assert!(lead
        .pause_reasons
        .iter()
        .any(|p| p.reason == PauseKind::Budget));
    assert!(!lead
        .pause_reasons
        .iter()
        .any(|p| p.reason == PauseKind::Limit || p.reason == PauseKind::BreakerStop));
    assert_eq!(
        guard_view(&mut r).agents.get(LEAD_ID).unwrap().level,
        am_core::breaker::BreakerLevel::None
    );
    assert!(!r
        .h
        .layout()
        .agent(LEAD_ID)
        .telemetry()
        .join("session-id")
        .exists());
    assert!(r.running("helper-temp"));
    assert!(r.queue(LEAD_ID).is_some_and(|q| q
        .items
        .iter()
        .any(|i| i.item.text.as_deref() == Some("QUEUED_LEAD_WORK"))));

    let brief_text = std::fs::read_to_string(lead_al.handoff_brief()).unwrap();
    assert!(brief_text.contains("Keep id lead."), "{brief_text}");
    assert!(brief_text.contains("Switched once."), "{brief_text}");
    assert!(
        brief_text.contains("Continue M23d verification"),
        "{brief_text}"
    );
    assert!(brief_text.contains("Open lead card"), "{brief_text}");
    assert!(brief_text.contains("helper-temp"), "{brief_text}");

    let log = eventlog::read_all(r.h.layout()).unwrap();
    assert!(log
        .iter()
        .any(|e| e.kind == EventKind::Handoff && e.data["kind"] == "lead-switch"));

    r.h.shutdown();
}

#[test]
fn lead_switch_summary_timeout_includes_queue_wait_and_preserves_budget_pause() {
    let p = project();
    std::fs::write(
        p.join(".agentmonitor").join("settings.json"),
        json!({
            "leadProvider": "claude",
            "leadModel": "sonnet-5.5",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "providerCommands": {
                "claude": shell_cmd(),
                "antigravity": shell_cmd()
            }
        })
        .to_string(),
    )
    .unwrap();

    let mut c = cfg();
    c.handoff_summary_timeout = Duration::from_millis(250);
    c.providers = vec![
        Arc::new(FakeTeleProvider { name: "claude" }),
        Arc::new(FakeTeleProvider {
            name: "antigravity",
        }),
    ];
    let mut r = Rig::open_with(&p, c);
    settle_tele(&mut r, LEAD_ID, "lead-sess-2");

    // Put a blocking queued prompt ahead so summary waits in queue, and keep lead idle/active
    // without completing the summary within 250ms.
    r.h.send(EngineCommand::QueueAdd {
        agent: LEAD_ID.into(),
        text: "FIRST_ITEM_HOLDS_QUEUE".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.h.send(EngineCommand::HandoffLead {
        provider: "antigravity".into(),
        model: "gemini-4-neon-high".into(),
        note: "timed summary".into(),
        summarize: true,
    });

    let t0 = Instant::now();
    let note = wait_handoff_event(&mut r, "lead switch after summary timeout", |he| match he {
        HandoffEvent::Done {
            kind, summary_note, ..
        } if kind == "lead" => Some(summary_note.clone()),
        _ => None,
    });
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert_eq!(note.as_deref(), Some("summary timed out"));

    r.h.shutdown();
}

#[test]
fn automatic_lead_fallback_parses_agents_md_handles_none_and_anti_ping_pong() {
    let p = project();
    let limits_path = tmp("limits").join("limits.json");
    set_limits_file(
        &limits_path,
        vec![
            ("claude", 50, 90, None),
            ("antigravity", 10, 90, Some("Gemini 4 Neon")),
        ],
    );
    std::fs::write(
        p.join(".agentmonitor").join("settings.json"),
        json!({
            "leadProvider": "claude",
            "leadModel": "sonnet-5.5",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "leadLimitFallback": "automatic",
            "providerCommands": {
                "claude": shell_cmd(),
                "antigravity": shell_cmd()
            }
        })
        .to_string(),
    )
    .unwrap();

    let mut c = cfg();
    c.limits_path = Some(limits_path.clone());
    c.providers = vec![
        Arc::new(FakeTeleProvider { name: "claude" }),
        Arc::new(FakeTeleProvider {
            name: "antigravity",
        }),
    ];
    let mut r = Rig::open_with(&p, c);
    settle_tele(&mut r, LEAD_ID, "lead-auto-1");

    // Trigger limit pause on lead (50% >= 40%) with NO AGENTS.md backup defined -> never guesses or loops.
    r.h.send(EngineCommand::Guard(GuardCommand::LimitPause {
        provider: "claude".into(),
        pct: 40,
    }));
    r.wait("fallback status populated when no backup defined", |r| {
        let g = guard_view(r);
        g.lead_limit_fallback == LeadLimitFallback::Automatic
            && g.lead_fallback_status
                .as_deref()
                .is_some_and(|s| s.contains("no backup model was found"))
            && g.banner.is_some()
    });
    let log = eventlog::read_all(r.h.layout()).unwrap();
    assert_eq!(
        log.iter()
            .filter(|e| e.kind == EventKind::Handoff && e.data["kind"] == "lead-auto-skipped")
            .count(),
        1
    );

    // Now write AGENTS.md with an ordered backup chain -> automatic fallback picks first backup.
    std::fs::write(
        p.join("AGENTS.md"),
        "Orchestrator backup: `antigravity` / `Gemini 4 Neon (High)`, `claude` / `opus-5.5`\n",
    )
    .unwrap();
    r.h.send(EngineCommand::WorkflowStatus);
    let (prov, model) = wait_handoff_event(&mut r, "auto fallback switches lead", |he| match he {
        HandoffEvent::Done {
            kind,
            provider,
            model,
            ..
        } if kind == "lead" => Some((provider.clone(), model.clone())),
        _ => None,
    });
    assert_eq!(prov.as_deref(), Some("antigravity"));
    assert_eq!(model.as_deref(), Some("gemini-4-neon-high"));

    // Restore claude below threshold (pause 90%), settle antigravity, then trigger antigravity limit ->
    // switches to second backup claude/opus-5.5.
    r.h.send(EngineCommand::Guard(GuardCommand::LimitPause {
        provider: "claude".into(),
        pct: 90,
    }));
    settle_tele(&mut r, LEAD_ID, "lead-auto-2");
    r.h.send(EngineCommand::Guard(GuardCommand::LimitPause {
        provider: "antigravity".into(),
        pct: 5,
    }));
    let (prov2, model2) =
        wait_handoff_event(&mut r, "auto fallback tries second backup", |he| match he {
            HandoffEvent::Done {
                kind,
                provider,
                model,
                ..
            } if kind == "lead" && provider.as_deref() == Some("claude") => {
                Some((provider.clone(), model.clone()))
            }
            _ => None,
        });
    assert_eq!(prov2.as_deref(), Some("claude"));
    assert_eq!(model2.as_deref(), Some("opus-5.5"));

    // Now claude hits limit too while antigravity is back below 90% -> antigravity/gemini-4-neon-high
    // was tried <10m ago, so anti-ping-pong skips it and sets lead_fallback_status!
    r.h.send(EngineCommand::Guard(GuardCommand::LimitPause {
        provider: "antigravity".into(),
        pct: 90,
    }));
    settle_tele(&mut r, LEAD_ID, "lead-auto-3");
    r.h.send(EngineCommand::Guard(GuardCommand::LimitPause {
        provider: "claude".into(),
        pct: 40,
    }));
    r.wait("anti-ping-pong blocks immediate bounce back", |r| {
        let g = guard_view(r);
        g.lead_fallback_status
            .as_deref()
            .is_some_and(|s| s.contains("every backup model"))
    });
    assert_eq!(
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == LEAD_ID)
            .unwrap()
            .record
            .provider,
        "claude"
    );

    r.h.shutdown();
}

#[test]
fn worker_handoff_moves_items_attachments_cards_asks_excluding_delivering_and_done() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running(LEAD_ID));
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    r.wait("ann and bob running", |r| {
        r.running("ann") && r.running("bob")
    });
    r.settle("ann");
    r.settle("bob");

    // Seed an attachment file to send via Composer to ann.
    let src_file = tmp("att").join("spec.txt");
    std::fs::write(&src_file, "important attachment").unwrap();

    // Pause ann so we can stage Delivering + Queued + Failed + Brief/Clear/Delivered items cleanly.
    r.h.send(EngineCommand::QueuePause("ann".into()));
    r.wait("ann paused", |r| r.queue("ann").is_some_and(|q| q.paused));

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "CARRIED_PROMPT_WITH_ATT".into(),
        attachments: vec![am_core::attachment::AttachmentRef::new(
            src_file.to_string_lossy().into_owned(),
        )],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("queued item with attachment added to ann", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.text.as_deref() == Some("CARRIED_PROMPT_WITH_ATT"))
        })
    });

    // Also deliver an inbox message + attachment to ann, and add open/done cards & open ask.
    let msg_att_dir = r.h.layout().agent("ann").attachments_of("m-carry-1");
    std::fs::create_dir_all(&msg_att_dir).unwrap();
    let msg_att_file = msg_att_dir.join("note.txt");
    std::fs::write(&msg_att_file, "msg att").unwrap();
    let mut msg = message::stamp(
        &MessageDraft {
            to: "ann".into(),
            act: Act::Inform,
            subject: "CARRIED_INBOX_MSG".into(),
            body: "body".into(),
            work: None,
            in_reply_to: None,
            attachments: vec![],
            delivery: Delivery::Idle,
        },
        LEAD_ID,
        "ann",
        1,
    );
    msg.id = "m-carry-1".into();
    msg.attachments = vec![am_core::attachment::Attachment {
        kind: am_core::attachment::AttachmentKind::File,
        name: "note.txt".into(),
        path: msg_att_file.to_string_lossy().into_owned(),
        size: Some(7),
        source: None,
    }];
    am_core::fsutil::atomic_write_json(
        &r.h.layout().agent("ann").inbox().join("m-carry-1.json"),
        &msg,
    )
    .unwrap();

    // Add a Failed item and a Delivered item to ann's queue, and verify neither moves.
    let mut ann_q = Queue::load(r.h.layout(), "ann").unwrap();
    let mut deliv = QueueItem::prompt(QueueSource::User, "ALREADY_DELIVERED");
    deliv.state = ItemState::Delivered;
    ann_q.items.push(deliv);
    let mut failed_it = QueueItem::prompt(QueueSource::User, "FAILED_STAY_SOURCE");
    failed_it.state = ItemState::Failed;
    ann_q.items.push(failed_it);
    ann_q.save(r.h.layout(), "ann").unwrap();

    with_board(r.h.layout(), |b| {
        b.cards.push(Card {
            id: "AMN-10".into(),
            title: "Ann open work".into(),
            status: Status::Doing,
            assignee: Some("ann".into()),
            priority: Some(json!(1)),
            human_qa: vec![HumanQa {
                q: "**Need user input**".into(),
                asked_at: Some("2026-12-20T00:00:00Z".into()),
                from: Some("ann".into()),
                ..Default::default()
            }],
            ..Default::default()
        });
        b.cards.push(Card {
            id: "AMN-11".into(),
            title: "Ann finished work".into(),
            status: Status::Done,
            assignee: Some("ann".into()),
            priority: Some(json!(2)),
            ..Default::default()
        });
        Ok(((), true))
    })
    .unwrap();

    r.h.send(EngineCommand::HandoffWorker {
        source: "ann".into(),
        target: HandoffTarget::Existing("bob".into()),
        carry_queue: true,
        carry_cards: true,
        summarize: false,
        note: "Take over Ann's tasks".into(),
    });

    wait_handoff_event(&mut r, "worker handoff done", |he| match he {
        HandoffEvent::Done {
            kind,
            source,
            target,
            ..
        } if kind == "worker" && source == "ann" && target == "bob" => Some(()),
        _ => None,
    });

    // Source is stopped & marked handedOffTo (NOT archived).
    let v = r.view();
    let ann = v.agents.iter().find(|a| a.record.id == "ann").unwrap();
    assert!(!ann.running);
    assert!(!ann.record.archived);
    assert_eq!(ann.record.handed_off_to.as_deref(), Some("bob"));
    assert_eq!(ann.stop_reason, Some(StopReason::HandedOff));
    assert!(!r.h.layout().handoff_journal().exists());

    // Bob has the moved queue item with rewritten attachment path, moved inbox msg, and brief.
    let bob_q = Queue::load(r.h.layout(), "bob").unwrap();
    let moved_prompt = bob_q
        .items
        .iter()
        .find(|i| i.text.as_deref() == Some("CARRIED_PROMPT_WITH_ATT"))
        .expect("carried prompt must be in bob's queue");
    assert_eq!(moved_prompt.attachments.len(), 1);
    assert!(
        moved_prompt.attachments[0].path.contains("bob"),
        "attachment path must be rewritten to bob: {}",
        moved_prompt.attachments[0].path
    );
    assert!(std::path::Path::new(&moved_prompt.attachments[0].path).is_file());
    assert!(!bob_q
        .items
        .iter()
        .any(|i| i.text.as_deref() == Some("FAILED_STAY_SOURCE")
            || i.text.as_deref() == Some("ALREADY_DELIVERED")));
    assert!(r
        .h
        .layout()
        .agent("bob")
        .handoff_from_brief("ann")
        .is_file());

    // Open card & open humanQA moved to bob; Done card kept ann!
    let board = am_core::board::Board::load(r.h.layout()).unwrap();
    let open_c = board
        .cards
        .iter()
        .find(|c| c.title == "Ann open work")
        .unwrap();
    assert_eq!(open_c.assignee.as_deref(), Some("bob"));
    assert_eq!(open_c.human_qa[0].from.as_deref(), Some("bob"));
    let done_c = board
        .cards
        .iter()
        .find(|c| c.title == "Ann finished work")
        .unwrap();
    assert_eq!(done_c.assignee.as_deref(), Some("ann"));

    // Answering the open ask routes to bob, not ann!
    r.h.send(EngineCommand::AnswerAsk {
        card: open_c.id.clone(),
        index: 0,
        text: "Go ahead".into(),
        chosen: vec![],
    });
    r.wait("bob receives answer to reassigned ask", |r| {
        message::list_inbox(r.h.layout(), "bob")
            .unwrap_or_default()
            .iter()
            .chain(
                message::list_inbox_done(r.h.layout(), "bob")
                    .unwrap_or_default()
                    .iter(),
            )
            .any(|m| m.subject.contains(&open_c.id))
    });

    r.h.shutdown();
}

#[test]
fn handoff_excludes_delivering_items_before_stopping_source() {
    let p = project();
    let mut c = cfg();
    c.providers = vec![Arc::new(FakeTeleProvider { name: "tele" })];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "tele");
    r.create("Bob", "tele");
    settle_tele(&mut r, "ann", "ann-s1");
    settle_tele(&mut r, "bob", "bob-s1");

    // Stage one Delivering item (in_flight) and one Queued item directly in ann's queue.json
    // before reopening, or simulate Delivering by letting tele prompt go in-flight without Stop hook.
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "IN_FLIGHT_DELIVERING".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("first item becomes delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("IN_FLIGHT_DELIVERING")
                    && i.item.state == ItemState::Delivering
            })
        })
    });
    r.wait("ann inject finished", |r| {
        !r.h.terminal("ann").is_some_and(|t| t.inject_pending())
    });
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "QUEUED_SECOND".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("second item queued", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("QUEUED_SECOND") && i.item.state == ItemState::Queued
            })
        })
    });

    r.h.send(EngineCommand::HandoffWorker {
        source: "ann".into(),
        target: HandoffTarget::Existing("bob".into()),
        carry_queue: true,
        carry_cards: true,
        summarize: false,
        note: String::new(),
    });
    wait_handoff_event(&mut r, "handoff done", |he| match he {
        HandoffEvent::Done { kind, .. } if kind == "worker" => Some(()),
        _ => None,
    });

    let bob_q = Queue::load(r.h.layout(), "bob").unwrap();
    assert!(!bob_q
        .items
        .iter()
        .any(|i| i.text.as_deref() == Some("IN_FLIGHT_DELIVERING")));
    assert!(bob_q
        .items
        .iter()
        .any(|i| i.text.as_deref() == Some("QUEUED_SECOND")));

    r.h.shutdown();
}

fn seed_two_workers_on_disk(p: &std::path::Path) -> FloorLayout {
    let layout = FloorLayout::new(p);
    let mut reg = Registry::default();
    reg.add(
        &layout,
        NewAgent {
            name: "Orchestrator".into(),
            cwd: p.to_path_buf(),
            provider: "fake".into(),
            model: "m".into(),
            role: "Orchestrator".into(),
            goal: "lead".into(),
            fixed_id: Some(LEAD_ID.into()),
            ..Default::default()
        },
    )
    .unwrap();
    reg.add(
        &layout,
        NewAgent {
            name: "Ann".into(),
            cwd: p.to_path_buf(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        },
    )
    .unwrap();
    reg.add(
        &layout,
        NewAgent {
            name: "Bob".into(),
            cwd: p.to_path_buf(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        },
    )
    .unwrap();
    layout
}

#[test]
fn crash_recovery_stopping_stage_rolls_back_cleanly() {
    let p = project();
    let layout = seed_two_workers_on_disk(&p);

    let mut q = Queue::default();
    q.add(QueueItem::prompt(QueueSource::User, "KEEP_ON_ANN"))
        .unwrap();
    q.save(&layout, "ann").unwrap();

    let j = HandoffJournal {
        id: "ho-crash-stop".into(),
        source: "ann".into(),
        target: "bob".into(),
        target_is_new: false,
        stage: JournalStage::Stopping,
        started_at: "2026-12-20T00:00:00Z".into(),
        carry_queue: true,
        carry_cards: true,
        note: String::new(),
        source_was_temp: false,
        source_parent: None,
        move_worktree: false,
        excluded_item_ids: vec![],
        move_message_ids: vec![],
        move_queue_items: vec![],
        move_attachment_dirs: vec![],
        reassign_cards: vec![],
        reassign_asks: vec![],
    };
    j.save(&layout).unwrap();

    let mut r = Rig::open(&p);
    r.wait("ann and bob start because stopping rolled back", |r| {
        r.running("ann") && r.running("bob")
    });
    assert!(!layout.handoff_journal().exists());
    assert!(Queue::load(&layout, "ann")
        .unwrap()
        .items
        .iter()
        .any(|i| i.text.as_deref() == Some("KEEP_ON_ANN")));
    let log = eventlog::read_all(&layout).unwrap();
    assert!(log
        .iter()
        .any(|e| e.kind == EventKind::Recovery && e.data["rule"] == 11));
    r.h.shutdown();
}

#[test]
fn crash_recovery_moving_files_stage_finishes_steps_4_to_6() {
    let p = project();
    let layout = seed_two_workers_on_disk(&p);
    let mut reg = Registry::load(&layout).unwrap();
    reg.set_handed_off(
        &layout,
        "ann",
        Some("bob".into()),
        Some("2026-12-20T00:00:00Z".into()),
    )
    .unwrap();
    reg.set_sleeping(&layout, "bob", true, Some("2026-12-20T00:00:00Z".into()))
        .unwrap();

    let mut item = QueueItem::prompt(QueueSource::User, "RECOVER_MOVED_ITEM");
    let item_id = item.id.clone();
    let att_dir = layout.agent("ann").attachments_of(&item_id);
    std::fs::create_dir_all(&att_dir).unwrap();
    let att_file = att_dir.join("doc.txt");
    std::fs::write(&att_file, "crash-safe").unwrap();
    item.attachments.push(am_core::attachment::Attachment {
        kind: am_core::attachment::AttachmentKind::File,
        name: "doc.txt".into(),
        path: att_file.to_string_lossy().into_owned(),
        size: Some(10),
        source: None,
    });
    let mut src_q = Queue::default();
    src_q.add(item.clone()).unwrap();
    src_q.save(&layout, "ann").unwrap();

    let msg = message::stamp(
        &MessageDraft {
            to: "ann".into(),
            act: Act::Inform,
            subject: "RECOVER_MSG".into(),
            body: "b".into(),
            work: None,
            in_reply_to: None,
            attachments: vec![],
            delivery: Delivery::Idle,
        },
        LEAD_ID,
        "ann",
        1,
    );
    let mid = msg.id.clone();
    am_core::fsutil::atomic_write_json(
        &layout.agent("ann").inbox().join(format!("{mid}.json")),
        &msg,
    )
    .unwrap();

    with_board(&layout, |b| {
        b.cards.push(Card {
            id: "AMN-1".into(),
            title: "Crash open card".into(),
            status: Status::Todo,
            assignee: Some("ann".into()),
            priority: Some(json!(1)),
            human_qa: vec![HumanQa {
                q: "Ask?".into(),
                from: Some("ann".into()),
                ..Default::default()
            }],
            ..Default::default()
        });
        Ok(((), true))
    })
    .unwrap();

    let j = HandoffJournal {
        id: "ho-crash-move".into(),
        source: "ann".into(),
        target: "bob".into(),
        target_is_new: false,
        stage: JournalStage::MovingFiles,
        started_at: "2026-12-20T00:00:00Z".into(),
        carry_queue: true,
        carry_cards: true,
        note: "crash at MovingFiles".into(),
        source_was_temp: false,
        source_parent: None,
        move_worktree: false,
        excluded_item_ids: vec![],
        move_message_ids: vec![mid.clone()],
        move_queue_items: vec![item],
        move_attachment_dirs: vec![item_id.clone()],
        reassign_cards: vec!["AMN-1".into()],
        reassign_asks: vec![("AMN-1".into(), 0)],
    };
    j.save(&layout).unwrap();

    let mut r = Rig::open(&p);
    r.wait("bob wakes and starts while ann stays handed-off", |r| {
        r.running("bob") && !r.running("ann")
    });
    assert!(!layout.handoff_journal().exists());
    let bob_q = Queue::load(&layout, "bob").unwrap();
    let moved = bob_q
        .items
        .iter()
        .find(|i| i.text.as_deref() == Some("RECOVER_MOVED_ITEM"))
        .unwrap();
    assert!(moved.attachments[0].path.contains("bob"));
    assert!(std::path::Path::new(&moved.attachments[0].path).is_file());
    assert_eq!(bob_q.items.iter().filter(|i| i.id == item_id).count(), 1);
    assert!(Queue::load(&layout, "ann").unwrap().items.is_empty());
    let board = am_core::board::Board::load(&layout).unwrap();
    assert_eq!(board.cards[0].assignee.as_deref(), Some("bob"));
    assert_eq!(board.cards[0].human_qa[0].from.as_deref(), Some("bob"));
    assert!(layout.agent("bob").handoff_from_brief("ann").is_file());
    r.h.shutdown();
}

#[test]
fn crash_recovery_reassigning_board_and_starting_target_stages() {
    // Stage 1: ReassigningBoard
    let p1 = project();
    let l1 = seed_two_workers_on_disk(&p1);
    let mut reg1 = Registry::load(&l1).unwrap();
    reg1.set_handed_off(
        &l1,
        "ann",
        Some("bob".into()),
        Some("2026-12-20T00:00:00Z".into()),
    )
    .unwrap();
    with_board(&l1, |b| {
        b.cards.push(Card {
            id: "AMN-7".into(),
            title: "Card at ReassigningBoard".into(),
            status: Status::Doing,
            assignee: Some("ann".into()),
            priority: Some(json!(1)),
            ..Default::default()
        });
        Ok(((), true))
    })
    .unwrap();
    HandoffJournal {
        id: "ho-rb".into(),
        source: "ann".into(),
        target: "bob".into(),
        target_is_new: false,
        stage: JournalStage::ReassigningBoard,
        started_at: "2026-12-20T00:00:00Z".into(),
        carry_queue: true,
        carry_cards: true,
        note: String::new(),
        source_was_temp: false,
        source_parent: None,
        move_worktree: false,
        excluded_item_ids: vec![],
        move_message_ids: vec![],
        move_queue_items: vec![],
        move_attachment_dirs: vec![],
        reassign_cards: vec!["AMN-7".into()],
        reassign_asks: vec![],
    }
    .save(&l1)
    .unwrap();

    let mut r1 = Rig::open(&p1);
    r1.wait("bob starts on ReassigningBoard recovery", |r| {
        r.running("bob")
    });
    assert!(!r1.running("ann"));
    assert!(!l1.handoff_journal().exists());
    assert_eq!(
        am_core::board::Board::load(&l1).unwrap().cards[0]
            .assignee
            .as_deref(),
        Some("bob")
    );
    r1.h.shutdown();

    // Stage 2: StartingTarget (idempotent even if prompt already queued)
    let p2 = project();
    let l2 = seed_two_workers_on_disk(&p2);
    let mut reg2 = Registry::load(&l2).unwrap();
    reg2.set_handed_off(
        &l2,
        "ann",
        Some("bob".into()),
        Some("2026-12-20T00:00:00Z".into()),
    )
    .unwrap();
    reg2.set_sleeping(&l2, "bob", true, Some("2026-12-20T00:00:00Z".into()))
        .unwrap();
    HandoffJournal {
        id: "ho-st".into(),
        source: "ann".into(),
        target: "bob".into(),
        target_is_new: false,
        stage: JournalStage::StartingTarget,
        started_at: "2026-12-20T00:00:00Z".into(),
        carry_queue: true,
        carry_cards: true,
        note: "resume at target start".into(),
        source_was_temp: false,
        source_parent: None,
        move_worktree: false,
        excluded_item_ids: vec![],
        move_message_ids: vec![],
        move_queue_items: vec![],
        move_attachment_dirs: vec![],
        reassign_cards: vec![],
        reassign_asks: vec![],
    }
    .save(&l2)
    .unwrap();
    let mut r2 = Rig::open(&p2);
    r2.wait("bob wakes on StartingTarget recovery", |r| r.running("bob"));
    assert!(!r2.running("ann"));
    assert!(!l2.handoff_journal().exists());
    assert!(l2.agent("bob").handoff_from_brief("ann").is_file());
    r2.h.shutdown();
}

#[test]
fn temp_handoff_before_vs_after_done_preserves_parent_and_worktree() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running(LEAD_ID));
    r.settle(LEAD_ID);

    let spawn_dir = r.h.layout().spawn_requests();
    std::fs::create_dir_all(&spawn_dir).unwrap();
    std::fs::write(
        spawn_dir.join("t1.json"),
        json!({
            "objective": "Temp task 1",
            "cwd": p,
            "name": "worker-temp",
            "provider": "fake",
            "model": "m",
            "isolate": false
        })
        .to_string(),
    )
    .unwrap();
    r.wait("worker-temp running", |r| r.running("worker-temp"));
    r.settle("worker-temp");

    // Seed fake worktree.json on worker-temp to prove Step 4 transfers it to New target.
    am_core::fsutil::atomic_write_json(
        &r.h.layout().agent("worker-temp").worktree_json(),
        &json!({ "repo": p, "baseCommit": "abc", "branch": "temp/worker-temp", "path": p }),
    )
    .unwrap();

    r.h.send(EngineCommand::HandoffWorker {
        source: "worker-temp".into(),
        target: HandoffTarget::New(NewAgent {
            name: "TempSuccessor".into(),
            cwd: p.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "Temp".into(),
            goal: "Finish temp task 1".into(),
            ..Default::default()
        }),
        carry_queue: true,
        carry_cards: true,
        summarize: false,
        note: "Carry temp job".into(),
    });

    wait_handoff_event(&mut r, "temp handoff done", |he| match he {
        HandoffEvent::Done {
            kind,
            source,
            target,
            ..
        } if kind == "worker" && source == "worker-temp" && target == "tempsuccessor" => Some(()),
        _ => None,
    });
    let v = r.view();
    let succ = v
        .agents
        .iter()
        .find(|a| a.record.id == "tempsuccessor")
        .unwrap();
    assert!(succ.record.is_temp);
    assert_eq!(succ.record.parent.as_deref(), Some(LEAD_ID));
    assert_eq!(succ.record.handed_off_from.as_deref(), Some("worker-temp"));
    assert!(r
        .h
        .layout()
        .agent("tempsuccessor")
        .worktree_json()
        .is_file());
    assert!(!r.h.layout().agent("worker-temp").worktree_json().exists());

    // Now test refusing handoff AFTER temp starts tearing down (StopTemp).
    std::fs::write(
        spawn_dir.join("t2.json"),
        json!({
            "objective": "Temp task 2",
            "cwd": p,
            "name": "done-temp",
            "provider": "fake",
            "model": "m",
            "isolate": false
        })
        .to_string(),
    )
    .unwrap();
    r.wait("done-temp running", |r| r.running("done-temp"));
    r.h.send(EngineCommand::StopTemp("done-temp".into()));
    r.h.send(EngineCommand::HandoffWorker {
        source: "done-temp".into(),
        target: HandoffTarget::Existing(LEAD_ID.into()),
        carry_queue: true,
        carry_cards: true,
        summarize: false,
        note: String::new(),
    });
    let reason = wait_handoff_event(&mut r, "tearing down temp refused", |he| match he {
        HandoffEvent::Failed {
            kind,
            source,
            reason,
        } if kind == "worker" && source == "done-temp" => Some(reason.clone()),
        _ => None,
    });
    assert!(reason.contains("tearing down"), "{reason}");

    r.h.shutdown();
}

#[test]
fn sleeping_source_stays_asleep_sleeping_target_wakes_preview_and_clear_handed_off() {
    let p = project();
    let mut c = cfg();
    c.providers = vec![Arc::new(FakeTeleProvider { name: "claude" })];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.create("Bob", "claude");
    settle_tele(&mut r, "ann", "ann-slp");
    settle_tele(&mut r, "bob", "bob-slp");

    // Put both Ann and Bob to sleep.
    r.h.send(EngineCommand::SleepAgent {
        id: "ann".into(),
        force_non_resumable: true,
    });
    r.h.send(EngineCommand::SleepAgent {
        id: "bob".into(),
        force_non_resumable: true,
    });
    r.wait("ann and bob asleep", |r| {
        let v = r.view();
        let a = v.agents.iter().find(|a| a.record.id == "ann").unwrap();
        let b = v.agents.iter().find(|a| a.record.id == "bob").unwrap();
        !a.running
            && !a.stopping
            && a.stop_reason == Some(StopReason::Sleeping)
            && !b.running
            && !b.stopping
            && b.stop_reason == Some(StopReason::Sleeping)
    });

    // Add a mission and a webhook targeting Ann, then check HandoffPreview("ann").
    r.h.send(EngineCommand::MissionSave(MissionSave {
        id: None,
        label: "Ann hourly check".into(),
        to: "ann".into(),
        body: "check".into(),
        schedule: Schedule::Interval { every_minutes: 60 },
        enabled: true,
    }));
    r.h.send(EngineCommand::WebhookSave(WebhookSave {
        id: None,
        name: "Ann hook".into(),
        description: String::new(),
        to: "ann".into(),
        prompt: "run".into(),
        auth: Default::default(),
        hold: false,
        enabled: true,
    }));
    r.wait("automations saved", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(
                e,
                EngineEvent::Automations(a) if a.view.missions.len() == 1 && a.view.webhooks.len() == 1
            )
        })
    });

    r.h.send(EngineCommand::HandoffPreview("ann".into()));
    let preview: HandoffPreviewView =
        wait_handoff_event(&mut r, "handoff preview", |he| match he {
            HandoffEvent::Preview(pv) if pv.source == "ann" => Some(pv.clone()),
            _ => None,
        });
    assert!(preview.sleeping);
    assert_eq!(preview.automations.len(), 2);
    assert!(preview.candidates.iter().any(|c| c.id == LEAD_ID));
    assert!(preview
        .candidates
        .iter()
        .any(|c| c.id == "bob" && c.sleeping));

    // Hand off sleeping Ann -> sleeping Bob: Ann stays asleep (0 wakes), Bob wakes!
    r.h.send(EngineCommand::HandoffWorker {
        source: "ann".into(),
        target: HandoffTarget::Existing("bob".into()),
        carry_queue: true,
        carry_cards: true,
        summarize: false,
        note: "wake bob".into(),
    });
    wait_handoff_event(&mut r, "handoff done", |he| match he {
        HandoffEvent::Done {
            kind,
            source,
            target,
            ..
        } if kind == "worker" && source == "ann" && target == "bob" => Some(()),
        _ => None,
    });
    r.wait("bob woke up", |r| r.running("bob"));
    assert!(!r.running("ann"));
    let log = eventlog::read_all(r.h.layout()).unwrap();
    assert!(!log
        .iter()
        .any(|e| e.kind == EventKind::Wake && e.agent.as_deref() == Some("ann")));

    // StartAllAgents & WakeAgent must NOT start handed-off Ann; ClearHandedOffAndStart DOES!
    r.h.send(EngineCommand::StartAllAgents);
    r.h.send(EngineCommand::WakeAgent("ann".into()));
    std::thread::sleep(Duration::from_millis(120));
    assert!(!r.running("ann"));

    r.h.send(EngineCommand::ClearHandedOffAndStart("ann".into()));
    r.wait("ann clears handedOffTo and starts", |r| {
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .is_some_and(|a| a.running && a.record.handed_off_to.is_none())
    });

    r.h.shutdown();
}

#[test]
fn agent_requests_handoff_worker_ok_and_lead_refused_and_protocol_documented() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running(LEAD_ID));
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    r.wait("ann and bob running", |r| {
        r.running("ann") && r.running("bob")
    });

    let proto = std::fs::read_to_string(r.h.layout().protocol_md()).unwrap();
    assert!(proto.contains(r#""action": "handoff""#), "{proto}");

    let req_dir = r.h.layout().agent(LEAD_ID).agent_requests();
    std::fs::create_dir_all(&req_dir).unwrap();

    // Lead request must be refused and moved to .failed/.
    std::fs::write(
        req_dir.join("ho-lead.json"),
        r#"{"action":"handoff","agent":"lead","to":"bob"}"#,
    )
    .unwrap();
    r.wait("ho-lead moved to .failed", |r| {
        r.h.layout()
            .agent(LEAD_ID)
            .agent_requests_failed()
            .join("ho-lead.json")
            .is_file()
    });

    // Worker request ann -> bob must succeed and move to .done/.
    std::fs::write(
        req_dir.join("ho-ann.json"),
        r#"{"action":"handoff","agent":"ann","to":"bob","note":"via req"}"#,
    )
    .unwrap();
    r.wait("ho-ann moved to .done", |r| {
        r.h.layout()
            .agent(LEAD_ID)
            .agent_requests_done()
            .join("ho-ann.json")
            .is_file()
    });
    wait_handoff_event(&mut r, "worker handoff done", |he| match he {
        HandoffEvent::Done {
            kind,
            source,
            target,
            ..
        } if kind == "worker" && source == "ann" && target == "bob" => Some(()),
        _ => None,
    });

    r.h.shutdown();
}

#[test]
fn banner_option_indices_and_open_lead_modal_keep_guardrail_active() {
    let p = project();
    let limits_path = tmp("limits").join("limits.json");
    set_limits_file(&limits_path, vec![("claude", 50, 90, None)]);
    std::fs::write(
        p.join(".agentmonitor").join("settings.json"),
        json!({
            "leadProvider": "claude",
            "leadModel": "sonnet-5.5",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "providerCommands": { "claude": shell_cmd() }
        })
        .to_string(),
    )
    .unwrap();

    let mut c = cfg();
    c.limits_path = Some(limits_path);
    c.providers = vec![Arc::new(FakeTeleProvider { name: "claude" })];
    let mut r = Rig::open_with(&p, c);
    settle_tele(&mut r, LEAD_ID, "lead-banner");

    r.h.send(EngineCommand::Guard(GuardCommand::LimitPause {
        provider: "claude".into(),
        pct: 40,
    }));
    r.wait("limit banner appears with 3 options", |r| {
        guard_view(r)
            .banner
            .is_some_and(|b| b.options.len() == 3 && b.options[2] == "Continue on another model…")
    });
    let card_id = guard_view(&mut r).banner.unwrap().card.unwrap();

    // Choosing idx=2 via banner emits OpenLeadModal while keeping pause + Ask card active.
    r.h.send(EngineCommand::Guard(GuardCommand::BannerAnswer(2)));
    wait_handoff_event(&mut r, "OpenLeadModal from banner", |he| match he {
        HandoffEvent::OpenLeadModal => Some(()),
        _ => None,
    });
    assert!(guard_view(&mut r).banner.is_some());

    // Choosing idx=2 via Ask-me card ALSO emits OpenLeadModal while keeping card open.
    r.h.send(EngineCommand::AnswerAsk {
        card: card_id.clone(),
        index: 0,
        text: String::new(),
        chosen: vec![2],
    });
    wait_handoff_event(&mut r, "OpenLeadModal from ask card", |he| match he {
        HandoffEvent::OpenLeadModal => Some(()),
        _ => None,
    });
    let board = am_core::board::Board::load(r.h.layout()).unwrap();
    let card = board.card(&card_id).unwrap();
    assert_ne!(card.status, Status::Done);
    assert!(card.human_qa[0].is_open());

    // Existing idx=0 ("Resume until the window clears") still keeps identical behavior!
    r.h.send(EngineCommand::Guard(GuardCommand::BannerAnswer(0)));
    r.wait("idx=0 resumes limit pause and closes banner", |r| {
        guard_view(r).banner.is_none()
    });

    // Also verify Budget banner (4 options, idx=3 is "Continue on another model…")
    r.h.send(EngineCommand::Guard(GuardCommand::FloorLimit(1000)));
    push_tele(
        r.h.layout(),
        LEAD_ID,
        json!({ "ev": "status", "payload": { "tokens": 5000 } }),
    );
    r.wait("budget banner appears with 4 options", |r| {
        guard_view(r)
            .banner
            .is_some_and(|b| b.options.len() == 4 && b.options[3] == "Continue on another model…")
    });
    r.h.send(EngineCommand::Guard(GuardCommand::BannerAnswer(3)));
    wait_handoff_event(&mut r, "OpenLeadModal from budget banner", |he| match he {
        HandoffEvent::OpenLeadModal => Some(()),
        _ => None,
    });
    r.h.send(EngineCommand::Guard(GuardCommand::BannerAnswer(0)));
    r.wait("idx=0 resumes budget pause", |r| {
        guard_view(r).banner.is_none()
    });

    // Also verify BreakerStop banner (3 options, idx=2 is "Continue on another model…")
    r.h.send(EngineCommand::Guard(GuardCommand::Rule(
        am_core::breaker::RuleKey::Loop,
        2,
    )));
    for _ in 0..6 {
        push_tele(
            r.h.layout(),
            LEAD_ID,
            json!({ "ev": "tool", "payload": { "name": "Read", "input": "same" } }),
        );
    }
    r.wait("breaker stop banner appears with 3 options", |r| {
        guard_view(r)
            .banner
            .is_some_and(|b| b.options.len() == 3 && b.options[2] == "Continue on another model…")
    });
    r.h.send(EngineCommand::Guard(GuardCommand::BannerAnswer(2)));
    wait_handoff_event(
        &mut r,
        "OpenLeadModal from breaker stop banner",
        |he| match he {
            HandoffEvent::OpenLeadModal => Some(()),
            _ => None,
        },
    );

    r.h.shutdown();
}

#[test]
fn review_m23c_s2_and_s3_paused_sleeping_steer_and_failed_start_request() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running(LEAD_ID));
    r.create("Ann", "fake");
    r.wait("ann running", |r| r.running("ann"));
    r.settle("ann");

    // Put Ann to sleep and pause Ann's queue.
    r.h.send(EngineCommand::SleepAgent {
        id: "ann".into(),
        force_non_resumable: true,
    });
    r.wait("ann asleep", |r| !r.running("ann"));
    r.h.send(EngineCommand::QueuePause("ann".into()));
    r.wait("ann queue paused", |r| {
        r.queue("ann").is_some_and(|q| q.paused)
    });

    // S2: Steer to sleeping agent whose queue is paused reports queue pause reason, not "not started".
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "STEER_WHILE_PAUSED".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("S2 composer refused with queue paused reason", |r| {
        r.drain();
        r.events.iter().any(|e| match e {
            EngineEvent::Composer(am_engine::ComposerEvent::Refused {
                agent,
                reason,
                steer: true,
            }) if agent == "ann" => reason.contains("the queue is paused (user)"),
            _ => false,
        })
    });

    // S3: Edit Ann to a nonexistent binary, then send agent-request "start" -> moves to .failed/.
    r.h.send(EngineCommand::EditAgent {
        id: "ann".into(),
        patch: AgentPatch {
            command: Some("definitely-nonexistent-s3-bin-999".into()),
            ..Default::default()
        },
    });
    std::thread::sleep(Duration::from_millis(80));
    let req_dir = r.h.layout().agent(LEAD_ID).agent_requests();
    std::fs::create_dir_all(&req_dir).unwrap();
    std::fs::write(
        req_dir.join("start-fail.json"),
        r#"{"action":"start","agent":"ann"}"#,
    )
    .unwrap();
    r.wait("S3 failed start request moves to .failed", |r| {
        r.h.layout()
            .agent(LEAD_ID)
            .agent_requests_failed()
            .join("start-fail.json")
            .is_file()
    });
    assert!(!r
        .h
        .layout()
        .agent(LEAD_ID)
        .agent_requests_done()
        .join("start-fail.json")
        .is_file());

    r.h.shutdown();
}

#[test]
fn live_handoff_to_busy_existing_target_preserves_delivering_and_unflushed_queue() {
    let p = project();
    let mut c = cfg();
    c.providers = vec![Arc::new(FakeTeleProvider { name: "claude" })];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.create("Bob", "claude");
    settle_tele(&mut r, "ann", "ann-busy");
    settle_tele(&mut r, "bob", "bob-busy");

    // Put Ann to sleep first, then pause its queue and enqueue ANN_MOVED_JOB so Ann stays
    // asleep and handoff executes synchronously in handle() right after QueueAdd on Bob
    // (before end-of-tick flush_queues).
    r.h.send(EngineCommand::SleepAgent {
        id: "ann".into(),
        force_non_resumable: true,
    });
    r.wait("ann asleep", |r| !r.running("ann"));
    r.h.send(EngineCommand::QueuePause("ann".into()));
    r.wait("ann queue paused", |r| {
        r.queue("ann").is_some_and(|q| q.paused)
    });
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "ANN_MOVED_JOB".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("ann has ANN_MOVED_JOB queued", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.text.as_deref() == Some("ANN_MOVED_JOB"))
        })
    });
    assert!(!r.running("ann"));

    // Start an in-flight Steer turn on Bob and wait until it is Delivering (mid-turn).
    r.h.send(EngineCommand::QueueAdd {
        agent: "bob".into(),
        text: "BOB_IN_FLIGHT_STEER".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("bob Delivering BOB_IN_FLIGHT_STEER", |r| {
        r.queue("bob").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("BOB_IN_FLIGHT_STEER")
                    && i.item.state == ItemState::Delivering
            })
        })
    });
    r.wait("bob inject finished", |r| {
        !r.h.terminal("bob").is_some_and(|t| t.inject_pending())
    });

    // Enqueue BOB_UNFLUSHED_ITEM and immediately trigger HandoffWorker in the same command burst.
    r.h.send(EngineCommand::QueueAdd {
        agent: "bob".into(),
        text: "BOB_UNFLUSHED_ITEM".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.h.send(EngineCommand::HandoffWorker {
        source: "ann".into(),
        target: HandoffTarget::Existing("bob".into()),
        carry_queue: true,
        carry_cards: true,
        summarize: false,
        note: "handoff while bob busy".into(),
    });
    wait_handoff_event(&mut r, "worker handoff to busy bob done", |he| match he {
        HandoffEvent::Done {
            kind,
            source,
            target,
            ..
        } if kind == "worker" && source == "ann" && target == "bob" => Some(()),
        _ => None,
    });

    // Verify Bob's Delivering item is STILL Delivering (zero 'app closed' failure, zero requeue),
    // Bob's unflushed item was preserved, and Ann's item moved cleanly.
    std::thread::sleep(Duration::from_millis(120));
    let bob_q_view = r.queue("bob").unwrap();
    let in_flight = bob_q_view
        .items
        .iter()
        .find(|i| i.item.text.as_deref() == Some("BOB_IN_FLIGHT_STEER"))
        .expect("BOB_IN_FLIGHT_STEER present");
    assert_eq!(in_flight.item.state, ItemState::Delivering);
    assert_eq!(in_flight.item.error, None);
    assert_eq!(in_flight.item.attempts, 1);
    assert!(bob_q_view
        .items
        .iter()
        .any(|i| i.item.text.as_deref() == Some("BOB_UNFLUSHED_ITEM")
            && i.item.state == ItemState::Queued));
    assert!(bob_q_view
        .items
        .iter()
        .any(|i| i.item.text.as_deref() == Some("ANN_MOVED_JOB")
            && i.item.state == ItemState::Queued));
    assert!(!bob_q_view
        .items
        .iter()
        .any(|i| i.item.error.as_deref() == Some("app closed")));

    // Complete Bob's in-flight turn via telemetry and confirm clean Delivered transition.
    push_tele(
        r.h.layout(),
        "bob",
        json!({ "ev": "UserPromptSubmit", "payload": { "prompt": "BOB_IN_FLIGHT_STEER" } }),
    );
    push_tele(
        r.h.layout(),
        "bob",
        json!({ "ev": "Stop", "payload": { "background_tasks": [], "session_crons": [] } }),
    );
    r.wait("BOB_IN_FLIGHT_STEER delivered cleanly", |r| {
        r.queue("bob").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("BOB_IN_FLIGHT_STEER")
                    && i.item.state == ItemState::Delivered
                    && i.item.attempts == 1
                    && i.item.error.is_none()
            })
        })
    });

    r.h.shutdown();
}

#[test]
fn crash_recovery_moving_files_preserves_targets_provable_delivering_item_for_rule2() {
    let p = project();
    let layout = seed_two_workers_on_disk(&p);
    let mut reg = Registry::load(&layout).unwrap();
    reg.set_handed_off(
        &layout,
        "ann",
        Some("bob".into()),
        Some("2026-12-20T00:00:00Z".into()),
    )
    .unwrap();

    // Seed an unrelated provable Delivering Steer item on target Bob prior to crash.
    let mut bob_item = QueueItem::now_prompt(QueueSource::User, "BOB_PROVABLE_DELIVERING");
    bob_item.state = ItemState::Delivering;
    let bob_item_id = bob_item.id.clone();
    let mut bob_q = Queue::default();
    bob_q.items.push(bob_item);
    bob_q.save(&layout, "bob").unwrap();

    // Write a UserPromptSubmit telemetry event stamped after Bob's queue.json save time.
    let submit_ts = (chrono::Utc::now() + chrono::Duration::seconds(2))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    push_tele(
        &layout,
        "bob",
        json!({ "ev": "UserPromptSubmit", "t": submit_ts, "payload": { "prompt": "BOB_PROVABLE_DELIVERING" } }),
    );

    // Seed a queued item on Ann to be carried over in MovingFiles.
    let ann_item = QueueItem::prompt(QueueSource::User, "ANN_CARRIED_ON_CRASH");
    let mut ann_q = Queue::default();
    ann_q.add(ann_item.clone()).unwrap();
    ann_q.save(&layout, "ann").unwrap();

    HandoffJournal {
        id: "ho-crash-target-delivering".into(),
        source: "ann".into(),
        target: "bob".into(),
        target_is_new: false,
        stage: JournalStage::MovingFiles,
        started_at: "2026-12-20T00:00:00Z".into(),
        carry_queue: true,
        carry_cards: false,
        note: "crash with busy target".into(),
        source_was_temp: false,
        source_parent: None,
        move_worktree: false,
        excluded_item_ids: vec![],
        move_message_ids: vec![],
        move_queue_items: vec![ann_item],
        move_attachment_dirs: vec![],
        reassign_cards: vec![],
        reassign_asks: vec![],
    }
    .save(&layout)
    .unwrap();

    let mut r = Rig::open(&p);
    r.wait("bob starts after Rule 11 + Rule 2 recovery", |r| {
        r.running("bob") && !r.running("ann")
    });
    assert!(!layout.handoff_journal().exists());

    let recovered = Queue::load_raw(&layout, "bob").unwrap();
    let bob_rec = recovered
        .items
        .iter()
        .find(|i| i.id == bob_item_id)
        .expect("Bob's Delivering item must remain in queue");
    assert_eq!(bob_rec.state, ItemState::Delivered);
    assert_eq!(bob_rec.proof.as_deref(), Some("hook"));
    assert_eq!(bob_rec.error, None);
    assert!(recovered
        .items
        .iter()
        .any(|i| i.text.as_deref() == Some("ANN_CARRIED_ON_CRASH")));

    r.h.shutdown();
}

#[test]
fn handoff_worker_new_reserved_name_fails_preflight_without_stopping_source() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running(LEAD_ID));
    r.create("Ann", "fake");
    r.wait("ann running", |r| r.running("ann"));
    r.settle("ann");

    for reserved in ["lead", "user", "chat", "meeting"] {
        r.h.send(EngineCommand::HandoffWorker {
            source: "ann".into(),
            target: HandoffTarget::New(NewAgent {
                name: reserved.into(),
                cwd: p.clone(),
                provider: "fake".into(),
                model: "m".into(),
                role: "dev".into(),
                goal: "code".into(),
                ..Default::default()
            }),
            carry_queue: true,
            carry_cards: true,
            summarize: false,
            note: String::new(),
        });
        let reason = wait_handoff_event(&mut r, "reserved name refused", |he| match he {
            HandoffEvent::Failed {
                kind,
                source,
                reason,
            } if kind == "worker" && source == "ann" => Some(reason.clone()),
            _ => None,
        });
        assert!(reason.contains("reserved name"), "{reserved}: {reason}");
    }

    assert!(!r.events.iter().any(|e| matches!(
        e,
        EngineEvent::Handoff(HandoffEvent::Started { kind, source, .. })
            if kind == "worker" && source == "ann"
    )));
    assert!(r.running("ann"));
    assert!(r
        .view()
        .agents
        .iter()
        .find(|a| a.record.id == "ann")
        .is_some_and(|a| a.record.handed_off_to.is_none()));

    r.h.shutdown();
}
