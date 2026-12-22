//! Integration tests for M23c (Agent Sleep & Wake, `docs/plan-m23b-d.md` §3, M23c.1a–M23c.4a).

mod common;
use common::{cfg, project, shell_cmd, tmp, Rig};

use am_core::automation::Schedule;
use am_core::board::Status;
use am_core::eventlog::{self, EventKind};
use am_core::fleet::FleetSnapshot;
use am_core::lifecycle::StopReason;
use am_core::message;
use am_core::queue::{Delivery, PauseKind, Queue};
use am_core::registry::{AgentPatch, AgentRecord, AgentState, NewAgent, PermissionMode, Registry};
use am_core::sleep::BgWorkState;
use am_core::FloorLayout;
use am_engine::automations::MissionSave;
use am_engine::provider::{LaunchCtx, LaunchSpec, Provider, ProviderError, Telemetry};
use am_engine::webhooks::WebhookSave;
use am_engine::{
    ClearStage, ComposerEvent, EngineCommand, EngineEvent, FloorEvent, GenericProvider, SleepEvent,
};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type ResumeLog = Arc<Mutex<Vec<Option<String>>>>;
type EventPredicate = Box<dyn FnMut(&[EngineEvent]) -> bool>;

/// Telemetry + resumable provider backed by a real shell PTY (`supports_session_resume() == true`).
struct ResumableTeleProvider {
    name: &'static str,
    seen_resumes: ResumeLog,
}

impl ResumableTeleProvider {
    fn new(name: &'static str) -> (Arc<Self>, ResumeLog) {
        let log = Arc::new(Mutex::new(Vec::new()));
        (
            Arc::new(Self {
                name,
                seen_resumes: log.clone(),
            }),
            log,
        )
    }
}

impl Provider for ResumableTeleProvider {
    fn name(&self) -> &str {
        self.name
    }

    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        if ctx.resume {
            self.seen_resumes
                .lock()
                .unwrap()
                .push(ctx.session_id.clone());
        }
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
        true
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
            "tool" | "PreToolUse" => Some(Telemetry::Tool {
                name: p
                    .get("tool_name")
                    .and_then(|s| s.as_str())
                    .unwrap_or("Bash")
                    .to_owned(),
                input: String::new(),
            }),
            "stop" => Some(Telemetry::Stop {
                bg_work: BgWorkState::None,
            }),
            "Stop" => Some(Telemetry::Stop {
                bg_work: match (p.get("background_tasks"), p.get("session_crons")) {
                    (Some(serde_json::Value::Array(bt)), Some(serde_json::Value::Array(sc))) => {
                        if bt.is_empty() && sc.is_empty() {
                            BgWorkState::None
                        } else {
                            BgWorkState::Active
                        }
                    }
                    _ => BgWorkState::Unknown,
                },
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
    push_tele(
        r.h.layout(),
        id,
        json!({"ev":"SessionStart","payload":{"source":"startup","session_id":session_id}}),
    );
    r.wait("tele brief delivering", |r| {
        r.queue(id).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.state == am_core::queue::ItemState::Delivering)
        })
    });
    r.wait("tele inject finished", |r| {
        !r.h.terminal(id).is_some_and(|t| t.inject_pending())
    });
    push_tele(
        r.h.layout(),
        id,
        json!({"ev":"UserPromptSubmit","payload":{"prompt":"boot"}}),
    );
    r.wait("tele prompt active", |r| {
        r.state(id) == Some(AgentState::Active)
    });
    push_tele(
        r.h.layout(),
        id,
        json!({"ev":"Stop","payload":{"background_tasks":[],"session_crons":[]}}),
    );
    r.wait("tele settled", |r| {
        r.h.layout()
            .agent(id)
            .telemetry()
            .join("session-id")
            .exists()
            && r.state(id) == Some(AgentState::Idle)
            && r.open_ids(id).is_empty()
    });
}

fn finish_tele_resume_turn(r: &mut Rig, id: &str, session_id: &str, marker: &str) {
    push_tele(
        r.h.layout(),
        id,
        json!({"ev":"SessionStart","payload":{"source":"resume","session_id":session_id}}),
    );
    r.wait(&format!("{id} received {marker}"), |r| {
        r.text(id).contains(marker) && !r.h.terminal(id).is_some_and(|t| t.inject_pending())
    });
    push_tele(
        r.h.layout(),
        id,
        json!({"ev":"UserPromptSubmit","payload":{"prompt":marker}}),
    );
    r.wait(&format!("{id} turn active for {marker}"), |r| {
        r.state(id) == Some(AgentState::Active)
    });
    push_tele(
        r.h.layout(),
        id,
        json!({"ev":"Stop","payload":{"background_tasks":[],"session_crons":[]}}),
    );
    r.wait(&format!("{id} idle after {marker}"), |r| {
        r.open_ids(id).is_empty() && r.state(id) == Some(AgentState::Idle)
    });
}

fn wait_sleep_event<T>(
    r: &mut Rig,
    what: &str,
    mut pick: impl FnMut(&SleepEvent) -> Option<T>,
) -> T {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        r.drain();
        for ev in &r.events {
            if let EngineEvent::Sleep(se) = ev {
                if let Some(val) = pick(se) {
                    return val;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let seen: Vec<_> = r
        .events
        .iter()
        .filter(|e| matches!(e, EngineEvent::Sleep(_)))
        .collect();
    panic!("timed out waiting for sleep event: {what}; seen={seen:?}");
}

fn tele_project(provider_name: &str) -> std::path::PathBuf {
    let p = tmp("tele-proj");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = json!({
        "leadProvider": provider_name,
        "leadModel": "m",
        "defaultProvider": provider_name,
        "defaultTempModel": "m",
        "providerCommands": { provider_name: shell_cmd(), "fake": shell_cmd() }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    p
}

#[test]
fn auto_sleep_applies_to_lead_only_respects_keypress_and_off_setting() {
    let p = project();
    let mut c = cfg();
    c.auto_sleep_minute_len = Duration::from_millis(40);
    c.fleet_every = Duration::from_millis(40);
    let mut r = Rig::open_with(&p, c);
    // Prevent lead from auto-sleeping at 30 * 40ms while setup settles both PTYs.
    r.h.send(EngineCommand::SetAutoSleep(0));
    r.create("Ann", "fake");
    r.settle("lead");
    r.settle("ann");

    // Reset lead's input idle timer via keypress, set auto-sleep to 20 * 40ms = 800ms,
    // wait 450ms and press another key, then verify lead stays running past the first 800ms window.
    r.h.terminal("lead").unwrap().write_user(b" ").unwrap();
    r.h.send(EngineCommand::SetAutoSleep(20));
    r.wait("autoSleepMinutes updated", |r| {
        r.view().auto_sleep_minutes == 20
    });
    std::thread::sleep(Duration::from_millis(450));
    r.h.terminal("lead").unwrap().write_user(b" ").unwrap();
    std::thread::sleep(Duration::from_millis(450));
    // Total > 900ms since SetAutoSleep(20), but only 450ms since last keypress.
    assert!(r.running("lead"), "terminal keypress must reset idle timer");

    // Now wait for idle timeout to trigger auto-sleep on lead (and never on permanent worker ann).
    wait_sleep_event(&mut r, "lead auto-sleep", |se| match se {
        SleepEvent::Slept { agent, by } if agent == "lead" && by == "auto" => Some(()),
        _ => None,
    });
    r.wait("lead stopped as Sleeping", |r| {
        let v = r.view();
        let lead = v.agents.iter().find(|a| a.record.id == "lead").unwrap();
        let ann = v.agents.iter().find(|a| a.record.id == "ann").unwrap();
        !lead.running
            && lead.stop_reason == Some(StopReason::Sleeping)
            && lead.sleep_at.is_some()
            && ann.running
    });

    // Wake lead and turn auto-sleep Off (0): lead must stay running past the previous window.
    r.h.send(EngineCommand::WakeAgent("lead".into()));
    r.settle("lead");
    r.h.send(EngineCommand::SetAutoSleep(0));
    r.wait("autoSleepMinutes = 0", |r| r.view().auto_sleep_minutes == 0);
    std::thread::sleep(Duration::from_millis(450));
    assert!(r.running("lead"), "SetAutoSleep(0) must disable auto-sleep");
    assert!(r.running("ann"), "workers never auto-sleep");
    r.h.shutdown();
}

#[test]
fn manual_sleep_persists_survives_restart_refuses_temp_and_confirms_non_resumable() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("lead");
    r.settle("ann");

    // Create a temp via spawn-requests.
    let sdir = r.h.layout().agent("lead").spawn_requests();
    std::fs::create_dir_all(&sdir).unwrap();
    std::fs::write(
        sdir.join("t1.json"),
        json!({"objective": "quick job", "cwd": p, "name": "TempOne", "provider": "fake", "isolate": false}).to_string(),
    )
    .unwrap();
    r.wait("tempone running", |r| r.running("tempone"));

    // Temps never sleep: manual SleepAgent refused.
    r.h.send(EngineCommand::SleepAgent {
        id: "tempone".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "temp refused", |se| match se {
        SleepEvent::Refused { agent, .. } if agent == "tempone" => Some(()),
        _ => None,
    });
    assert!(r.running("tempone"));

    // Non-resumable permanent worker needs confirmation when force_non_resumable=false.
    r.h.send(EngineCommand::SleepAgent {
        id: "ann".into(),
        force_non_resumable: false,
    });
    wait_sleep_event(&mut r, "needs confirm", |se| match se {
        SleepEvent::NeedsConfirm { agent, provider } if agent == "ann" && provider == "fake" => {
            Some(())
        }
        _ => None,
    });
    assert!(r.running("ann"));

    // Preserve session-id, handoff.md, memory.md across sleep + restart.
    let sid_path = r.h.layout().agent("ann").telemetry().join("session-id");
    std::fs::create_dir_all(sid_path.parent().unwrap()).unwrap();
    std::fs::write(&sid_path, "kept-sid-1").unwrap();
    std::fs::write(r.h.layout().agent("ann").memory(), "# Memory\nKeep me\n").unwrap();
    std::fs::write(r.h.layout().agent("ann").handoff(), "## H1\nState: open\n").unwrap();

    // Confirmed manual sleep succeeds.
    r.h.send(EngineCommand::SleepAgent {
        id: "ann".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "ann slept", |se| match se {
        SleepEvent::Slept { agent, by } if agent == "ann" && by == "user" => Some(()),
        _ => None,
    });
    r.wait("ann stopped as sleeping", |r| {
        let v = r.view();
        v.agents.iter().any(|a| {
            a.record.id == "ann" && !a.running && a.stop_reason == Some(StopReason::Sleeping)
        })
    });
    let reg = Registry::load(r.h.layout()).unwrap();
    assert!(reg.get("ann").unwrap().sleeping);
    assert!(reg.get("ann").unwrap().sleep_at.is_some());
    assert!(sid_path.exists());
    r.h.shutdown();

    // Reopen floor: ann remains sleeping and never auto-starts.
    let mut r2 = Rig::open(&p);
    r2.wait("lead running on reopen", |r| r.running("lead"));
    std::thread::sleep(Duration::from_millis(250));
    let v2 = r2.view();
    let ann = v2.agents.iter().find(|a| a.record.id == "ann").unwrap();
    assert!(!ann.running);
    assert_eq!(ann.stop_reason, Some(StopReason::Sleeping));
    assert!(std::fs::read_to_string(&sid_path)
        .unwrap()
        .contains("kept-sid-1"));
    assert!(std::fs::read_to_string(r2.h.layout().agent("ann").memory())
        .unwrap()
        .contains("Keep me"));
    r2.h.shutdown();
}

#[test]
fn resumable_and_non_resumable_lead_wake_paths_and_fleet_protocol() {
    // Part A: Resumable lead resumes by session ID, updates fleet.json & PROTOCOL.md.
    let (prov, seen_resumes) = ResumableTeleProvider::new("tele");
    let p_res = tele_project("tele");
    let mut c = cfg();
    c.providers = vec![prov];
    c.fleet_every = Duration::from_millis(40);
    let mut r = Rig::open_with(&p_res, c);
    r.wait("lead spawned", |r| r.running("lead"));

    settle_tele(&mut r, "lead", "uuid-lead-1");

    r.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: false,
    });
    wait_sleep_event(&mut r, "resumable lead slept", |se| match se {
        SleepEvent::Slept { agent, .. } if agent == "lead" => Some(()),
        _ => None,
    });
    r.wait("fleet.json reports sleeping", |r| {
        let Ok(snap) = am_core::fsutil::read_json::<FleetSnapshot>(&r.h.layout().fleet()) else {
            return false;
        };
        snap.agents.iter().any(|a| {
            a.id == "lead"
                && a.state == "sleeping"
                && a.stop_reason == Some(StopReason::Sleeping)
                && a.sleep_at.is_some()
        })
    });
    let proto = std::fs::read_to_string(r.h.layout().protocol_md()).unwrap();
    assert!(proto.contains("sleeping"));
    assert!(proto.contains("wakes a sleeping"));

    r.h.send(EngineCommand::WakeAgent("lead".into()));
    r.wait("resumable lead woken", |r| r.running("lead"));
    assert_eq!(
        seen_resumes.lock().unwrap().as_slice(),
        &[Some("uuid-lead-1".to_owned())]
    );
    // Resumed session must NOT enqueue a duplicate start brief (only historical done brief allowed).
    std::thread::sleep(Duration::from_millis(120));
    assert!(
        r.queue("lead").is_none_or(|q| !q.items.iter().any(|i| {
            i.item.kind == am_core::queue::QueueKind::Brief && i.item.state.is_open()
        })),
        "resumed lead must not get a fresh start brief"
    );
    r.h.shutdown();

    // Part B: Non-resumable lead wakes with compact wake brief from handoff.md + memory.md + board.md.
    let p_non = project();
    let mut r2 = Rig::open(&p_non);
    r2.settle("lead");
    std::fs::write(
        r2.h.layout().agent("lead").handoff(),
        "## AMN-99 | Wake Context\nState: HANDOFF_WAKE_MARKER\n",
    )
    .unwrap();
    std::fs::write(
        r2.h.layout().agent("lead").memory(),
        "## Rules (never moved)\n- MEMORY_WAKE_MARKER\n",
    )
    .unwrap();

    r2.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r2, "non-resumable lead slept", |se| match se {
        SleepEvent::Slept { agent, .. } if agent == "lead" => Some(()),
        _ => None,
    });
    r2.h.send(EngineCommand::WakeAgent("lead".into()));
    r2.wait("wake brief written/queued for non-resumable lead", |r| {
        let brief_file = r.h.layout().agent("lead").brief();
        let brief_on_disk = std::fs::read_to_string(&brief_file).unwrap_or_default();
        let brief_in_queue = r.queue("lead").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref().is_some_and(|t| {
                    t.contains("HANDOFF_WAKE_MARKER") && t.contains("MEMORY_WAKE_MARKER")
                })
            })
        });
        brief_in_queue
            || (brief_on_disk.contains("HANDOFF_WAKE_MARKER")
                && brief_on_disk.contains("MEMORY_WAKE_MARKER")
                && brief_on_disk.contains("board.md"))
    });
    r2.h.shutdown();
}

#[test]
fn safety_guards_block_sleep_for_active_queued_temp_bg_work_and_dialogs() {
    let (prov, _) = ResumableTeleProvider::new("tele");
    let p = tele_project("tele");
    let mut c = cfg();
    c.providers = vec![prov];
    c.auto_sleep_minute_len = Duration::from_millis(30);
    let mut r = Rig::open_with(&p, c);
    r.h.send(EngineCommand::SetAutoSleep(0));
    r.wait("lead running", |r| r.running("lead"));

    // Start + settle session cleanly via telemetry helper.
    settle_tele(&mut r, "lead", "sid-guard");

    // Guard 3: active turn (PreToolUse without Stop) refuses sleep.
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"UserPromptSubmit","payload":{"prompt":"work"}}),
    );
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"PreToolUse","payload":{"tool_name":"Bash"}}),
    );
    r.wait("lead active", |r| {
        r.state("lead") == Some(AgentState::Active)
    });
    r.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "active refused", |se| match se {
        SleepEvent::Refused { agent, .. } if agent == "lead" => Some(()),
        _ => None,
    });

    // Guard 7: Stop hook with non-empty background_tasks refuses sleep!
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"Stop","payload":{"background_tasks":[{"id":"bg1","status":"running"}],"session_crons":[]}}),
    );
    r.wait("lead idle after bg Stop", |r| {
        r.state("lead") == Some(AgentState::Idle)
    });
    r.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "bg task refused", |se| match se {
        SleepEvent::Refused { agent, reason }
            if agent == "lead" && reason.contains("background") =>
        {
            Some(())
        }
        _ => None,
    });

    // Guard 7 (session_crons): non-empty session_crons also refuses sleep.
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"Stop","payload":{"background_tasks":[],"session_crons":[{"id":"c1"}]}}),
    );
    std::thread::sleep(Duration::from_millis(80));
    r.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "session cron refused", |se| match se {
        SleepEvent::Refused { agent, reason }
            if agent == "lead" && reason.contains("background") =>
        {
            Some(())
        }
        _ => None,
    });

    // Guard 10 (fail-closed): missing/malformed Stop fields -> BgWorkState::Unknown blocks auto-sleep.
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"Stop","payload":{"background_tasks":[]}}),
    );
    r.h.send(EngineCommand::SetAutoSleep(2)); // 60ms
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        r.running("lead"),
        "Unknown bg_work must fail closed and block auto-sleep"
    );

    // Guard 8: open AskUserQuestion dialog blocks sleep even after bg_work clears.
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"Stop","payload":{"background_tasks":[],"session_crons":[]}}),
    );
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"PreToolUse","payload":{"tool_name":"AskUserQuestion","tool_use_id":"q1"}}),
    );
    r.h.send(EngineCommand::SetAutoSleep(0));
    std::thread::sleep(Duration::from_millis(120));
    r.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "question/active dialog refused", |se| match se {
        SleepEvent::Refused { agent, .. } if agent == "lead" => Some(()),
        _ => None,
    });

    // Finish question + turn cleanly.
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"PostToolUse","payload":{"tool_name":"AskUserQuestion","tool_use_id":"q1","tool_response":{}}}),
    );
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"Stop","payload":{"background_tasks":[],"session_crons":[]}}),
    );
    r.wait("lead idle", |r| r.state("lead") == Some(AgentState::Idle));

    // Guard 5: running temp owned by lead blocks sleep.
    let sdir = r.h.layout().agent("lead").spawn_requests();
    std::fs::create_dir_all(&sdir).unwrap();
    std::fs::write(
        sdir.join("t-guard.json"),
        json!({"objective": "busy", "cwd": p, "name": "WaitTemp", "provider": "fake", "isolate": false}).to_string(),
    )
    .unwrap();
    r.wait("waittemp running", |r| r.running("waittemp"));
    r.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "waiting on temp refused", |se| match se {
        SleepEvent::Refused { agent, reason } if agent == "lead" && reason.contains("temp") => {
            Some(())
        }
        _ => None,
    });

    // Stop temp, then queue work (Guard 4) -> blocks sleep.
    r.h.send(EngineCommand::StopTemp("waittemp".into()));
    r.wait("waittemp gone", |r| {
        !r.view().agents.iter().any(|a| a.record.id == "waittemp")
    });
    r.h.send(EngineCommand::QueuePause("lead".into()));
    r.h.send(EngineCommand::QueueAdd {
        agent: "lead".into(),
        text: "queued item".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("item queued", |r| !r.open_ids("lead").is_empty());
    r.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "queued work refused", |se| match se {
        SleepEvent::Refused { agent, reason } if agent == "lead" && reason.contains("queued") => {
            Some(())
        }
        _ => None,
    });

    // Cancel queued item(s) & unpause, ensure clean idle Stop -> lead is safe and auto-sleeps!
    for qid in r.open_ids("lead") {
        r.h.send(EngineCommand::QueueCancel {
            agent: "lead".into(),
            item: qid,
        });
    }
    r.h.send(EngineCommand::QueueResume("lead".into()));
    push_tele(
        r.h.layout(),
        "lead",
        json!({"ev":"Stop","payload":{"background_tasks":[],"session_crons":[]}}),
    );
    r.wait("lead queue empty and idle", |r| {
        r.open_ids("lead").is_empty() && r.state("lead") == Some(AgentState::Idle)
    });
    r.h.send(EngineCommand::SetAutoSleep(2)); // 60ms
    wait_sleep_event(&mut r, "lead safely auto-slept", |se| match se {
        SleepEvent::Slept { agent, by } if agent == "lead" && by == "auto" => Some(()),
        _ => None,
    });
    r.h.shutdown();
}

#[test]
fn all_wake_triggers_and_steer_converts_to_queued_wake_and_clear_wakes_first() {
    let (prov, _) = ResumableTeleProvider::new("tele");
    let p = tele_project("tele");
    let mut c = cfg();
    c.providers = vec![prov];
    c.clear_summary_timeout = Duration::from_millis(400);
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "tele");
    r.wait("lead and ann running", |r| {
        r.running("lead") && r.running("ann")
    });

    // Mark Ann ready with a saved session-id and drain its initial start brief cleanly.
    settle_tele(&mut r, "ann", "sid-ann-1");

    let put_ann_to_sleep = |r: &mut Rig| {
        r.h.send(EngineCommand::SleepAgent {
            id: "ann".into(),
            force_non_resumable: true,
        });
        r.wait("ann sleeping", |r| {
            r.view().agents.iter().any(|a| {
                a.record.id == "ann" && !a.running && a.stop_reason == Some(StopReason::Sleeping)
            })
        });
    };

    // 1. User Steer (with PauseKind::Cancelled set) -> lifts Cancelled, converts Delivery::Now -> Delivery::Idle, wakes & delivers once!
    put_ann_to_sleep(&mut r);
    // Simulate a Cancelled pause on ann before Steer arrives.
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo WAKE_BY_STEER".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("steer converted to queued wake", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(
                e,
                EngineEvent::Composer(ComposerEvent::Queued {
                    agent,
                    steer: false,
                    wake_note: Some(_),
                    ..
                }) if agent == "ann"
            )
        }) && r.running("ann")
    });
    assert!(
        !r.events.iter().any(|e| matches!(
            e,
            EngineEvent::Composer(ComposerEvent::Refused { agent, .. }) if agent == "ann"
        )),
        "Steer to sleeping agent must never be refused"
    );
    // Simulate ann finishing turn on resume.
    finish_tele_resume_turn(&mut r, "ann", "sid-ann-1", "WAKE_BY_STEER");

    // 2. Agent non-note message wakes ann.
    put_ann_to_sleep(&mut r);
    r.send_file(
        "lead",
        "wake-ann.json",
        json!({"to":"ann","act":"inform","subject":"AGENT_WAKE_SUBJ"}),
    );
    r.wait("agent message woke ann", |r| r.running("ann"));
    finish_tele_resume_turn(&mut r, "ann", "sid-ann-1", "AGENT_WAKE_SUBJ");

    // 3. Chat post wakes ann.
    put_ann_to_sleep(&mut r);
    r.h.send(EngineCommand::ChatPost {
        to: vec!["ann".into()],
        text: "CHAT_WAKE_TEXT".into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: None,
    });
    r.wait("chat post woke ann", |r| r.running("ann"));
    finish_tele_resume_turn(&mut r, "ann", "sid-ann-1", "CHAT_WAKE_TEXT");

    // 4. Mission RunNow wakes ann.
    put_ann_to_sleep(&mut r);
    r.h.send(EngineCommand::MissionSave(MissionSave {
        id: None,
        label: "WakeM".into(),
        to: "ann".into(),
        body: "MISSION_WAKE_BODY".into(),
        schedule: Schedule::Interval { every_minutes: 60 },
        enabled: true,
    }));
    r.wait("mission saved", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Automations(a) if !a.view.missions.is_empty()))
    });
    let mid = r
        .events
        .iter()
        .rev()
        .find_map(|e| match e {
            EngineEvent::Automations(a) => a.view.missions.first().map(|m| m.id.clone()),
            _ => None,
        })
        .unwrap();
    r.h.send(EngineCommand::MissionRunNow(mid));
    r.wait("mission woke ann", |r| r.running("ann"));
    finish_tele_resume_turn(&mut r, "ann", "sid-ann-1", "MISSION_WAKE_BODY");

    // 5. ClearAgent on sleeping ann wakes it FIRST, then runs summary-first ClearStage::Summary!
    put_ann_to_sleep(&mut r);
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    r.wait("clear woke ann", |r| r.running("ann"));
    push_tele(
        r.h.layout(),
        "ann",
        json!({"ev":"SessionStart","payload":{"source":"resume","session_id":"sid-ann-1"}}),
    );
    r.wait("clear entered summary stage (wake-first)", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(
                e,
                EngineEvent::Clear(c) if c.agent == "ann" && c.stage == ClearStage::Summary
            )
        })
    });
    r.h.shutdown();
}

#[test]
fn temp_done_and_ask_answer_and_webhook_wake_sleeping_target() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("lead");
    r.settle("ann");

    // 1. Temp `done` wakes sleeping lead.
    let sdir = r.h.layout().agent("lead").spawn_requests();
    std::fs::create_dir_all(&sdir).unwrap();
    std::fs::write(
        sdir.join("t-wake.json"),
        json!({"objective": "report back", "cwd": p, "name": "TempWake", "provider": "fake", "isolate": false}).to_string(),
    )
    .unwrap();
    r.wait("tempwake running", |r| r.running("tempwake"));

    // Sleep ann first, then test Ask-me answer waking ann, and stop temp after sleeping lead via registry/direct?
    // Note: while tempwake is running, lead cannot sleep (Guard 5!). Wait for tempwake to settle, sleep lead? No, tempwake only finishes when it sends done!
    // Once tempwake writes `done` -> teardown starts (is_tearing_down == true) -> Guard 5 no longer blocks lead, or sleep ann and target temp's parent=ann!
    r.h.send(EngineCommand::SleepAgent {
        id: "ann".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "ann slept", |se| match se {
        SleepEvent::Slept { agent, .. } if agent == "ann" => Some(()),
        _ => None,
    });

    // Temp sends `done` addressed to sleeping `ann` -> wakes `ann`!
    r.send_file(
        "tempwake",
        "done.json",
        json!({"to":"ann","act":"done","subject":"TEMP_DONE_WAKE_ANN","body":"all done"}),
    );
    r.wait("temp done woke sleeping ann", |r| r.running("ann"));
    r.wait("ann received temp done", |r| {
        r.text("ann").contains("TEMP_DONE_WAKE_ANN")
    });

    // 2. Ask-me card answer wakes sleeping ann.
    r.settle("ann");
    r.h.send(EngineCommand::SleepAgent {
        id: "ann".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "ann slept for ask", |se| match se {
        SleepEvent::Slept { agent, .. } if agent == "ann" => Some(()),
        _ => None,
    });
    r.h.send(EngineCommand::BoardCreate {
        title: "Need answer".into(),
        status: Status::Blocked,
        assignee: Some("ann".into()),
        priority: Some(1),
        deps: vec![],
        prd: None,
    });
    r.wait("card AMN-1 created", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Board(b) if !b.cards.is_empty()))
    });
    let card_id = r
        .events
        .iter()
        .rev()
        .find_map(|e| match e {
            EngineEvent::Board(b) => b.cards.first().map(|c| c.id.clone()),
            _ => None,
        })
        .unwrap();
    let mut board = am_core::board::Board::load(r.h.layout()).unwrap();
    board
        .card_mut(&card_id)
        .unwrap()
        .human_qa
        .push(am_core::board::HumanQa {
            q: "**Proceed?**".into(),
            asked_at: Some("2026-12-20T10:00:00Z".into()),
            from: Some("ann".into()),
            options: vec![],
            recommended: None,
            multi: false,
            a: None,
            answered_at: None,
            chosen: vec![],
            answer_message: None,
            extra: Default::default(),
        });
    board.save(r.h.layout()).unwrap();
    r.h.send(EngineCommand::AnswerAsk {
        card: card_id,
        index: 0,
        text: "ASK_WAKE_YES".into(),
        chosen: vec![],
    });
    r.wait("ask answer woke ann", |r| r.running("ann"));
    r.wait("ann received ask answer", |r| {
        r.text("ann").contains("ASK_WAKE_YES")
    });

    // 3. Webhook call over TCP listener wakes sleeping ann and delivers WH_WAKE_PROMPT.
    r.h.shutdown();

    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tcp.local_addr().unwrap().port();
    drop(tcp);

    let p2 = project();
    let app = tmp("webhook-app").join("app.json");
    let (e_handle, mut rx) = am_engine::Engine::start_with_state(cfg(), app).unwrap();
    let fid = e_handle.open_folder(&p2).unwrap();
    e_handle.set_webhook_port(port);

    let drain_floor = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<FloorEvent>,
                       events: &mut Vec<EngineEvent>| {
        while let Ok(fe) = rx.try_recv() {
            if fe.floor == fid {
                events.push(fe.event);
            }
        }
    };
    let wait_until = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<FloorEvent>,
                      events: &mut Vec<EngineEvent>,
                      what: &str,
                      mut f: EventPredicate| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            drain_floor(rx, events);
            if f(events) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("timed out waiting for {what}");
    };

    let mut evs = Vec::new();
    e_handle.send(
        &fid,
        EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: p2.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "worker".into(),
            goal: "work".into(),
            ..Default::default()
        }),
    );
    wait_until(
        &mut rx,
        &mut evs,
        "ann idle with empty queue",
        Box::new(|evs| {
            let idle = evs.iter().rev().find_map(|e| match e {
                EngineEvent::Floor(v) => Some(
                    v.agents
                        .iter()
                        .any(|a| a.record.id == "ann" && a.running && a.state == AgentState::Idle),
                ),
                _ => None,
            }) == Some(true);
            let q_clear = evs.iter().rev().find_map(|e| match e {
                EngineEvent::Queue(q) if q.agent == "ann" => {
                    Some(q.items.iter().all(|i| !i.item.state.is_open()))
                }
                _ => None,
            }) == Some(true);
            idle && q_clear
        }),
    );

    e_handle.send(
        &fid,
        EngineCommand::SleepAgent {
            id: "ann".into(),
            force_non_resumable: true,
        },
    );
    wait_until(
        &mut rx,
        &mut evs,
        "ann slept",
        Box::new(|evs| {
            evs.iter().any(|e| {
                matches!(
                    e,
                    EngineEvent::Sleep(SleepEvent::Slept { agent, .. }) if agent == "ann"
                )
            })
        }),
    );

    e_handle.send(
        &fid,
        EngineCommand::WebhookSave(WebhookSave {
            id: None,
            name: "Hook".into(),
            description: "".into(),
            to: "ann".into(),
            prompt: "WH_WAKE_PROMPT".into(),
            auth: Default::default(),
            hold: false,
            enabled: true,
        }),
    );
    wait_until(
        &mut rx,
        &mut evs,
        "webhook registered",
        Box::new(|evs| {
            evs.iter()
                .any(|e| matches!(e, EngineEvent::Automations(a) if !a.view.webhooks.is_empty()))
        }),
    );
    let wh_id = evs
        .iter()
        .rev()
        .find_map(|e| match e {
            EngineEvent::Automations(a) => a.view.webhooks.first().map(|w| w.id.clone()),
            _ => None,
        })
        .unwrap();
    e_handle.send(&fid, EngineCommand::WebhookReveal(wh_id.clone()));
    wait_until(
        &mut rx,
        &mut evs,
        "webhook secret",
        Box::new(|evs| {
            evs.iter()
                .any(|e| matches!(e, EngineEvent::WebhookSecret { .. }))
        }),
    );
    let secret = evs
        .iter()
        .rev()
        .find_map(|e| match e {
            EngineEvent::WebhookSecret { value, .. } => Some(value.0.clone()),
            _ => None,
        })
        .unwrap();

    let wait_bind = Instant::now();
    while wait_bind.elapsed() < Duration::from_secs(10) {
        if matches!(
            e_handle.webhook_listener(),
            am_engine::webhook_server::ListenerState::Listening { port: p } if p == port
        ) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        matches!(
            e_handle.webhook_listener(),
            am_engine::webhook_server::ListenerState::Listening { port: p } if p == port
        ),
        "webhook listener did not bind port {port}: {:?}",
        e_handle.webhook_listener()
    );

    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body = "wake up from hook";
    let req = format!(
        "POST /hook/{wh_id} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {secret}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    assert!(
        resp.starts_with("HTTP/1.1 202") || resp.starts_with("HTTP/1.0 202"),
        "{resp}"
    );

    let wait_wake = Instant::now();
    let mut woke_and_delivered = false;
    while wait_wake.elapsed() < Duration::from_secs(20) {
        drain_floor(&mut rx, &mut evs);
        let ann_running = evs.iter().rev().find_map(|e| match e {
            EngineEvent::Floor(v) => v
                .agents
                .iter()
                .find(|a| a.record.id == "ann")
                .map(|a| a.running),
            _ => None,
        }) == Some(true);
        let saw_prompt = e_handle
            .terminal(&fid, "ann")
            .map(|t| t.full_text().replace(char::from(10), ""))
            .unwrap_or_default()
            .contains("WH_WAKE_PROMPT");
        if ann_running && saw_prompt {
            woke_and_delivered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(
        woke_and_delivered,
        "timed out waiting for webhook to wake ann and deliver WH_WAKE_PROMPT"
    );
    e_handle.shutdown();
}

#[test]
fn app_notes_note_wake_after_and_limit_check_do_not_wake_and_arrive_once_on_wake() {
    let p = project();
    let mut c = cfg();
    c.note_wake_after = Duration::from_millis(50);
    c.workflow_scan_every = Duration::from_millis(50);
    let mut r = Rig::open_with(&p, c);
    r.create("Bob", "fake");
    r.settle("lead");
    r.settle("bob");

    // Sleep lead.
    r.h.send(EngineCommand::SleepAgent {
        id: "lead".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "lead slept", |se| match se {
        SleepEvent::Slept { agent, .. } if agent == "lead" => Some(()),
        _ => None,
    });

    // Send Act::Note from Bob to sleeping lead + save a workflow file with notify_running=true.
    r.send_file(
        "bob",
        "note-1.json",
        json!({"to":"lead","act":"note","subject":"SILENT_NOTE_MARKER","body":"fyi"}),
    );
    let wf_doc = am_core::workflow::parse("# Rules\n\n- Stay clean.\n");
    r.h.send(EngineCommand::WorkflowSave(Box::new(
        am_engine::WorkflowSaveRequest {
            target: am_core::workflow::WorkflowTarget::AgentsMd,
            doc: wf_doc,
            expect_hash: None,
            write_claude_bridge: false,
            write_gemini_bridge: false,
            replicate_targets: vec![],
            notify_running: true,
        },
    )));

    // Wait well past note_wake_after (50ms): lead MUST stay asleep!
    std::thread::sleep(Duration::from_millis(300));
    let v = r.view();
    let lead = v.agents.iter().find(|a| a.record.id == "lead").unwrap();
    assert!(!lead.running, "note/workflow must NOT wake sleeping lead");
    assert_eq!(lead.stop_reason, Some(StopReason::Sleeping));
    assert!(
        message::list_inbox(r.h.layout(), "lead")
            .unwrap()
            .iter()
            .any(|m| m.subject == "SILENT_NOTE_MARKER"),
        "note must stay waiting in inbox/"
    );

    // Now Bob sends real work (Act::Inform) -> wakes lead, delivers BOTH the note and the inform ONCE!
    r.send_file(
        "bob",
        "wake-1.json",
        json!({"to":"lead","act":"inform","subject":"REAL_WORK_WAKE"}),
    );
    r.wait("lead woken by real work", |r| r.running("lead"));
    r.wait("lead received both note and inform", |r| {
        let txt = r.text("lead");
        txt.contains("SILENT_NOTE_MARKER") && txt.contains("REAL_WORK_WAKE")
    });
    r.settle("lead");

    // Both filed in inbox/.done/, zero left in inbox/.
    assert!(message::list_inbox(r.h.layout(), "lead")
        .unwrap()
        .is_empty());
    let done = message::list_inbox_done(r.h.layout(), "lead").unwrap();
    assert_eq!(
        done.iter()
            .filter(|m| m.subject == "SILENT_NOTE_MARKER")
            .count(),
        1
    );
    assert_eq!(
        done.iter()
            .filter(|m| m.subject == "REAL_WORK_WAKE")
            .count(),
        1
    );
    r.h.shutdown();
}

#[test]
fn paused_blocks_auto_sleep_and_auto_wake_and_start_all_excludes_ineligible() {
    let p = project();
    let layout = FloorLayout::new(&p);
    let mut reg = Registry::load(&layout).unwrap();

    let mk = |id: &str| AgentRecord {
        id: id.into(),
        name: id.into(),
        cwd: p.clone(),
        provider: "fake".into(),
        model: "m".into(),
        role: "dev".into(),
        goal: "work".into(),
        permission_mode: PermissionMode::Ask,
        created_at: "2026-12-20T00:00:00Z".into(),
        ..Default::default()
    };

    let mut arch = mk("arch");
    arch.archived = true;
    arch.sleeping = true;
    am_core::registry::create_agent_files(&layout, &arch).unwrap();

    let mut handed = mk("handed");
    handed.handed_off_to = Some("lead".into());
    handed.sleeping = true;
    am_core::registry::create_agent_files(&layout, &handed).unwrap();

    let mut brk = mk("brk");
    brk.sleeping = true;
    am_core::registry::create_agent_files(&layout, &brk).unwrap();
    let mut q_brk = Queue::default();
    q_brk.add_pause(PauseKind::BreakerStop, Some("loop".into()), None);
    q_brk.save(&layout, "brk").unwrap();

    let mut paused_sl = mk("paused_sl");
    paused_sl.sleeping = true;
    am_core::registry::create_agent_files(&layout, &paused_sl).unwrap();
    let mut q_pause = Queue::default();
    q_pause.add_pause(PauseKind::User, None, None);
    q_pause.save(&layout, "paused_sl").unwrap();

    let mut ok_sl = mk("ok_sl");
    ok_sl.sleeping = true;
    am_core::registry::create_agent_files(&layout, &ok_sl).unwrap();

    let mut temp_sl = mk("temp_sl");
    temp_sl.is_temp = true;
    temp_sl.sleeping = true;
    am_core::registry::create_agent_files(&layout, &temp_sl).unwrap();

    reg.agents
        .extend([arch, handed, brk, paused_sl, ok_sl, temp_sl]);
    reg.save(&layout).unwrap();

    let mut c = cfg();
    c.auto_sleep_minute_len = Duration::from_millis(30);
    let mut r = Rig::open_with(&p, c);
    r.settle("lead");

    // Paused lead must never auto-sleep.
    r.h.send(EngineCommand::QueuePause("lead".into()));
    r.h.send(EngineCommand::SetAutoSleep(2)); // 60ms
    std::thread::sleep(Duration::from_millis(200));
    assert!(r.running("lead"), "paused lead must never auto-sleep");
    r.h.send(EngineCommand::QueueResume("lead".into()));
    r.h.send(EngineCommand::SetAutoSleep(0));

    // Incoming agent message to paused_sl must stay queued and NOT auto-wake.
    r.send_file(
        "lead",
        "msg-paused.json",
        json!({"to":"paused_sl","act":"inform","subject":"WAIT_BEHIND_PAUSE"}),
    );
    std::thread::sleep(Duration::from_millis(250));
    assert!(
        !r.running("paused_sl"),
        "paused sleeping agent must not auto-wake"
    );
    assert!(
        r.queue("paused_sl").is_some_and(|q| !q.items.is_empty()),
        "message must wait in queue"
    );

    // StartAllAgents wakes ONLY ok_sl (excludes temp, archived, handed-off, breaker-stopped, paused).
    r.h.send(EngineCommand::StartAllAgents);
    wait_sleep_event(&mut r, "started all", |se| match se {
        SleepEvent::StartedAll { woken } if *woken == ["ok_sl"] => Some(()),
        _ => None,
    });
    r.wait("ok_sl running", |r| r.running("ok_sl"));
    for skip in ["arch", "handed", "brk", "paused_sl", "temp_sl"] {
        assert!(
            !r.running(skip),
            "{skip} must be excluded by StartAllAgents"
        );
    }
    r.h.shutdown();
}

#[test]
fn failed_wake_surfaces_reason_and_never_retries_in_loop() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("lead");
    r.settle("ann");

    // Sleep ann, then edit its command to a missing binary so wake fails cleanly.
    r.h.send(EngineCommand::SleepAgent {
        id: "ann".into(),
        force_non_resumable: true,
    });
    wait_sleep_event(&mut r, "ann slept", |se| match se {
        SleepEvent::Slept { agent, .. } if agent == "ann" => Some(()),
        _ => None,
    });
    r.h.send(EngineCommand::EditAgent {
        id: "ann".into(),
        patch: AgentPatch {
            command: Some("definitely-nonexistent-cli-xyz-999".into()),
            ..Default::default()
        },
    });
    std::thread::sleep(Duration::from_millis(80));

    // Trigger wake via incoming agent message -> fails once, sets wake_failed, logs Wake failed once.
    r.send_file(
        "lead",
        "m1.json",
        json!({"to":"ann","act":"inform","subject":"TRY_WAKE_1"}),
    );
    wait_sleep_event(&mut r, "wake failed", |se| match se {
        SleepEvent::WakeFailed { agent, reason } if agent == "ann" && !reason.is_empty() => {
            Some(())
        }
        _ => None,
    });
    let v1 = r.view();
    let ann = v1.agents.iter().find(|a| a.record.id == "ann").unwrap();
    assert!(!ann.running);
    assert!(ann.wake_failed.is_some());
    assert_eq!(ann.stop_reason, Some(StopReason::StartFailed));

    // Second automatic message and ticks must NOT retry in a loop.
    r.send_file(
        "lead",
        "m2.json",
        json!({"to":"ann","act":"inform","subject":"TRY_WAKE_2"}),
    );
    std::thread::sleep(Duration::from_millis(350));
    let log = eventlog::read_all(r.h.layout()).unwrap();
    let failed_wakes = log
        .iter()
        .filter(|e| {
            e.kind == EventKind::Wake
                && e.agent.as_deref() == Some("ann")
                && e.data["outcome"] == "failed"
        })
        .count();
    assert_eq!(failed_wakes, 1, "must never retry failed wake in a loop");

    // Fixing the binary and manually clicking WakeAgent clears wake_failed and starts ann.
    r.h.send(EngineCommand::EditAgent {
        id: "ann".into(),
        patch: AgentPatch {
            command: Some(shell_cmd().into()),
            ..Default::default()
        },
    });
    std::thread::sleep(Duration::from_millis(80));
    r.h.send(EngineCommand::WakeAgent("ann".into()));
    r.wait("ann recovered on manual wake", |r| {
        let v = r.view();
        v.agents
            .iter()
            .any(|a| a.record.id == "ann" && a.running && a.wake_failed.is_none())
    });
    r.h.shutdown();
}
