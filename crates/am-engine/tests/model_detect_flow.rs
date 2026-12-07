//! The model each agent really runs: from Claude Code's hook and status line (telemetry), from
//! the screen of other CLIs, and "unknown" when nothing says (`docs/spike-models.md`).

mod common;

use am_core::eventlog::{self, EventKind};
use am_core::fleet::FleetSnapshot;
use am_core::registry::NewAgent;
use am_engine::model_detect::ModelSource;
use am_engine::provider::{
    ClaudeProvider, LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry,
};
use am_engine::{EngineCommand, EngineConfig};
use common::*;
use serde_json::json;
use std::io::Write;
use std::sync::Arc;

/// A shell standing in for Claude Code that reads hook JSON through `ClaudeProvider`.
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

fn claude_project() -> std::path::PathBuf {
    let p = project();
    let f = p.join(".agentmonitor/settings.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["providerCommands"]["claude"] = json!(shell_cmd());
    std::fs::write(&f, v.to_string()).unwrap();
    p
}

fn cfg_claude() -> EngineConfig {
    let mut c = cfg();
    c.trust_folders = false; // never the real ~/.claude.json
    c.poll_limits = false;
    c.providers = vec![Arc::new(FakeClaude)];
    c
}

fn hook(r: &Rig, agent: &str, ev: &str, payload: serde_json::Value) {
    let tele = r.h.layout().agent(agent).telemetry_events();
    std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(tele)
        .unwrap();
    writeln!(f, "{}", json!({ "ev": ev, "payload": payload })).unwrap();
}

fn create(r: &Rig, name: &str, provider: &str, model: &str) {
    r.h.send(EngineCommand::CreateAgent(NewAgent {
        name: name.into(),
        cwd: r.project.clone(),
        provider: provider.into(),
        model: model.into(),
        role: "tester".into(),
        goal: "test".into(),
        ..Default::default()
    }));
}

fn detected(r: &mut Rig, id: &str) -> (Option<String>, ModelSource, bool) {
    let a = r
        .view()
        .agents
        .into_iter()
        .find(|a| a.record.id == id)
        .unwrap();
    (a.model_detected, a.model_source, a.model_differs)
}

#[test]
fn claude_model_comes_from_the_status_line_and_a_difference_is_logged_once() {
    let p = claude_project();
    let mut r = Rig::open_with(&p, cfg_claude());
    r.wait("lead running", |r| r.running("lead"));
    create(&r, "Ann", "claude", "opus-5.5");
    r.wait("ann running", |r| r.running("ann"));
    // Before any telemetry: nothing found, the configured model stays (unknown).
    assert_eq!(detected(&mut r, "ann"), (None, ModelSource::Unknown, false));
    hook(
        &r,
        "ann",
        "SessionStart",
        json!({"source":"startup","model":"claude-haiku-5-5"}),
    );
    r.wait("model from the hook", |r| {
        detected(r, "ann").0.as_deref() == Some("claude-haiku-5-5")
    });
    // The status line has the display name: it is what the UI shows.
    hook(
        &r,
        "ann",
        "statusline",
        json!({"model":{"id":"claude-haiku-5-5","display_name":"Haiku 5.5"},
               "context_window":{"used_percentage":3}}),
    );
    r.wait("display name", |r| {
        detected(r, "ann").0.as_deref() == Some("Haiku 5.5")
    });
    let (name, src, differs) = detected(&mut r, "ann");
    assert_eq!(name.as_deref(), Some("Haiku 5.5"));
    assert_eq!(src, ModelSource::Telemetry);
    assert!(differs, "opus-5.5 configured, Haiku 5.5 runs");
    // The old field still holds the model id.
    assert_eq!(
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .unwrap()
            .model_seen
            .as_deref(),
        Some("claude-haiku-5-5")
    );
    // One event, not one per tick.
    std::thread::sleep(std::time::Duration::from_millis(400));
    let log = eventlog::read_all(r.h.layout()).unwrap();
    let ev: Vec<_> = log
        .iter()
        .filter(|e| e.kind == EventKind::ModelMismatch && e.agent.as_deref() == Some("ann"))
        .collect();
    assert_eq!(
        ev.len(),
        2,
        "one for the id, one for the new display name: {ev:?}"
    );
    assert_eq!(ev[0].data["configured"], "opus-5.5");
    assert_eq!(ev[0].data["detected"], "claude-haiku-5-5");
    assert_eq!(ev[0].data["source"], "telemetry");
    assert_eq!(ev[1].data["detected"], "Haiku 5.5");
    // fleet.json carries all three.
    let fleet = r.h.layout().fleet();
    r.wait("fleet.json has the model fields", |_| {
        std::fs::read_to_string(&fleet)
            .ok()
            .and_then(|t| serde_json::from_str::<FleetSnapshot>(&t).ok())
            .and_then(|s| s.agents.into_iter().find(|a| a.id == "ann"))
            .is_some_and(|a| a.model_detected.as_deref() == Some("Haiku 5.5"))
    });
    let snap: FleetSnapshot =
        serde_json::from_str(&std::fs::read_to_string(&fleet).unwrap()).unwrap();
    let a = snap.agents.iter().find(|a| a.id == "ann").unwrap();
    assert_eq!(a.model_configured, "opus-5.5");
    assert_eq!(a.model_source, "telemetry");
}

#[test]
fn a_matching_model_logs_no_event_and_a_cli_without_a_screen_marker_is_unknown() {
    let p = claude_project();
    let mut r = Rig::open_with(&p, cfg_claude());
    r.wait("lead running", |r| r.running("lead"));
    create(&r, "Bob", "claude", "sonnet");
    r.wait("bob running", |r| r.running("bob"));
    hook(
        &r,
        "bob",
        "SessionStart",
        json!({"source":"startup","model":"claude-sonnet-5-5"}),
    );
    r.wait("model from the hook", |r| detected(r, "bob").0.is_some());
    assert!(!detected(&mut r, "bob").2, "sonnet is claude-sonnet-5-5");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let log = eventlog::read_all(r.h.layout()).unwrap();
    assert!(!log
        .iter()
        .any(|e| e.kind == EventKind::ModelMismatch && e.agent.as_deref() == Some("bob")));
    // The orchestrator runs a plain shell here: nothing on its screen names a model.
    assert_eq!(
        detected(&mut r, "lead"),
        (None, ModelSource::Unknown, false)
    );
}

/// A shell that prints the idle screen of Antigravity (header and footer as seen on agy 1.5.x).
struct FakeAgy;

impl am_engine::Provider for FakeAgy {
    fn name(&self) -> &str {
        "antigravity"
    }
    fn launch(&self, _ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        let (program, args) = if cfg!(windows) {
            (
                "cmd.exe",
                vec![
                    "/k".to_owned(),
                    "chcp 65001>nul & echo Antigravity CLI 1.5.11& echo       Gemini 4 Argon (Medium)& echo ? for shortcuts                       Gemini 4 Argon · medium".to_owned(),
                ],
            )
        } else {
            (
                "sh",
                vec![
                    "-c".to_owned(),
                    "printf 'Antigravity CLI 1.5.11\n      Gemini 4 Argon (Medium)\n? for shortcuts                       Gemini 4 Argon · medium\n'; sleep 60".to_owned(),
                ],
            )
        };
        Ok(LaunchSpec {
            program: program.into(),
            args,
            env: vec![],
            env_remove: vec![],
        })
    }
    fn uses_telemetry(&self) -> bool {
        false
    }
    fn parse_telemetry(&self, _l: &str) -> Option<Telemetry> {
        None
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
}

#[test]
fn antigravity_model_comes_from_its_log_first_and_from_the_screen_otherwise() {
    let p = claude_project();
    let mut c = cfg();
    c.poll_limits = false;
    c.providers = vec![Arc::new(FakeAgy)];
    let mut r = Rig::open_with(&p, c);
    r.wait("lead running", |r| r.running("lead"));
    // Configured as a label the CLI does not know: it runs its own default, and says so.
    create(&r, "Cy", "antigravity", "Claude Sonnet 4.6 (Thinking)");
    r.wait("cy running", |r| r.running("cy"));
    r.wait("model from the screen", |r| {
        detected(r, "cy").0.as_deref() == Some("Gemini 4 Argon (Medium)")
    });
    let (name, src, differs) = detected(&mut r, "cy");
    assert_eq!(name.as_deref(), Some("Gemini 4 Argon (Medium)"));
    assert_eq!(src, ModelSource::Screen);
    assert!(differs);
    // The CLI log written after the start names the model for real (telemetry beats the screen).
    let log = am_engine::model_detect::agy_log_path(r.h.layout().agent("cy").dir());
    std::fs::write(
        &log,
        "I1119 09:44:14.629680 1 model_config_manager.go:375] Propagating selected model override to backend: label=\"Claude Sonnet 5.5 (High)\"\n",
    )
    .unwrap();
    r.wait("model from the log", |r| {
        detected(r, "cy").1 == ModelSource::Telemetry
    });
    let (name, src, differs) = detected(&mut r, "cy");
    assert_eq!(name.as_deref(), Some("Claude Sonnet 5.5 (High)"));
    assert_eq!(src, ModelSource::Telemetry);
    assert!(differs, "the configured Sonnet 4.6 is not Sonnet 5.5");
    let events = eventlog::read_all(r.h.layout()).unwrap();
    let n = events
        .iter()
        .filter(|e| e.kind == EventKind::ModelMismatch && e.agent.as_deref() == Some("cy"))
        .count();
    assert_eq!(n, 2, "the screen model, then the log model");
}
