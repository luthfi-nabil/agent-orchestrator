//! M22: "session ID not found" on resume. A shell stands in for the CLI; scripted telemetry
//! lines play the hooks.

mod common;
use common::{cfg, project, tmp, Rig};

use am_core::registry::AgentPatch;
use am_engine::provider::{LaunchCtx, LaunchSpec, ProviderError, Telemetry};
use am_engine::{EngineCommand, EngineConfig, GenericProvider, Provider};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MISSING: &str = "No conversation found with session ID: dead-1";

/// A CLI with hooks. Telemetry lines: `session <source> <id>`, `prompt`, `tool`, `stop`.
#[derive(Default)]
struct Cli {
    /// The `--resume` value of each launch (`None` = a fresh start).
    launches: Arc<Mutex<Vec<Option<String>>>>,
    /// What a resuming launch prints before it exits with code 1 (`None` = it runs).
    resume_fails: Option<&'static str>,
    /// The same for a fresh launch that follows a resuming one.
    fresh_fails: Option<&'static str>,
}

impl Provider for Cli {
    fn name(&self) -> &str {
        "res"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        let mut spec = GenericProvider { name: "res".into() }.launch(ctx)?;
        let mut launches = self.launches.lock().unwrap();
        let fails = if ctx.resume {
            self.resume_fails
        } else if launches.iter().any(Option::is_some) {
            self.fresh_fails
        } else {
            None
        };
        launches.push(ctx.session_id.clone().filter(|_| ctx.resume));
        if let Some(text) = fails {
            let flag = if cfg!(windows) { "/c" } else { "-c" };
            spec.args = vec![flag.into(), format!("echo {text}&& exit 1")];
        }
        Ok(spec)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        let mut words = line.split_whitespace();
        match words.next()? {
            "session" => Some(Telemetry::Session {
                source: words.next()?.into(),
                model: None,
                session_id: words.next().map(str::to_owned),
            }),
            "prompt" => Some(Telemetry::Prompt { text: None }),
            "tool" => Some(Telemetry::Tool {
                name: "Read".into(),
                input: "{}".into(),
            }),
            "stop" => Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::None,
            }),
            _ => None,
        }
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
    fn supports_session_resume(&self) -> bool {
        true
    }
}

struct T {
    r: Rig,
    launches: Arc<Mutex<Vec<Option<String>>>>,
}

fn open(cli: Cli) -> T {
    let p = project();
    let settings = p.join(".agentmonitor").join("settings.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    v["providerCommands"]["res"] = common::shell_cmd().into();
    std::fs::write(&settings, v.to_string()).unwrap();
    let launches = cli.launches.clone();
    let c = EngineConfig {
        providers: vec![Arc::new(cli)],
        ..cfg()
    };
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "res");
    r.wait("running", |r| r.running("ann"));
    T { r, launches }
}

impl T {
    fn sid(&self) -> PathBuf {
        self.r
            .h
            .layout()
            .agent("ann")
            .telemetry()
            .join("session-id")
    }
    fn saved(&self) -> Option<String> {
        std::fs::read_to_string(self.sid()).ok()
    }
    fn save(&self, id: &str) {
        std::fs::create_dir_all(self.sid().parent().unwrap()).unwrap();
        std::fs::write(self.sid(), id).unwrap();
    }
    fn launches(&self) -> Vec<Option<String>> {
        self.launches.lock().unwrap().clone()
    }
    /// Play one hook line and wait until the engine has read it.
    fn tele(&mut self, line: &str) {
        use std::io::Write;
        let p = self.r.h.layout().agent("ann").telemetry_events();
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .unwrap();
        writeln!(f, "{line}").unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }
    /// End the process the way a user would.
    fn exit_cli(&mut self) {
        let term = self.r.h.terminal("ann").unwrap();
        term.write_user(b"exit\r").unwrap();
        self.r.wait("process gone", |r| !r.running("ann"));
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.r.h.layout().log()).unwrap_or_default()
    }
    fn edit(&mut self, patch: AgentPatch) {
        self.r.h.send(EngineCommand::EditAgent {
            id: "ann".into(),
            patch,
        });
        std::thread::sleep(Duration::from_millis(400));
    }
}

#[test]
fn a_startup_session_is_saved_only_after_conversation_activity() {
    for activity in ["prompt", "tool", "stop"] {
        let mut t = open(Cli::default());
        t.tele("session startup s-1");
        assert_eq!(t.saved(), None, "saved without a conversation");
        t.tele(activity);
        assert_eq!(t.saved().as_deref(), Some("s-1"), "after {activity}");
    }
}

#[test]
fn clear_deletes_the_old_session_at_once_and_saves_the_new_one_on_activity() {
    let mut t = open(Cli::default());
    t.save("old");
    t.tele("session clear s-2");
    assert_eq!(t.saved(), None);
    t.tele("prompt");
    assert_eq!(t.saved().as_deref(), Some("s-2"));
}

#[test]
fn resume_and_compact_sessions_are_saved_at_once() {
    let mut t = open(Cli::default());
    t.tele("session resume s-3");
    assert_eq!(t.saved().as_deref(), Some("s-3"));
    t.tele("session compact s-4");
    assert_eq!(t.saved().as_deref(), Some("s-4"));
}

#[test]
fn a_restart_before_any_turn_starts_fresh() {
    let mut t = open(Cli::default());
    t.tele("session startup s-1");
    t.r.h.send(EngineCommand::RestartAgent("ann".into()));
    t.r.wait("second launch", |_| t.launches.lock().unwrap().len() == 2);
    assert_eq!(t.launches(), vec![None, None]);
}

fn restart_on(t: &mut T, id: &str) {
    t.save(id);
    t.r.h.send(EngineCommand::RestartAgent("ann".into()));
}

#[test]
fn a_missing_session_is_recovered_by_one_fresh_start() {
    let mut t = open(Cli {
        resume_fails: Some(MISSING),
        ..Cli::default()
    });
    restart_on(&mut t, "dead-1");
    let launches = t.launches.clone();
    t.r.wait("fresh start", |r| {
        launches.lock().unwrap().len() == 3 && r.running("ann")
    });
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(t.launches(), vec![None, Some("dead-1".into()), None]);
    assert_eq!(t.saved(), None);
    let log = t.log();
    assert!(log.contains("resume-fallback"), "{log}");
    assert!(log.contains("dead-1") && log.contains("session-not-found"));
}

#[test]
fn the_recovery_does_not_loop_when_the_fresh_start_fails_too() {
    let mut t = open(Cli {
        resume_fails: Some(MISSING),
        fresh_fails: Some(MISSING),
        ..Cli::default()
    });
    restart_on(&mut t, "dead-1");
    let launches = t.launches.clone();
    t.r.wait("fresh start gone", |r| {
        launches.lock().unwrap().len() == 3 && !r.running("ann")
    });
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(t.launches().len(), 3);
}

#[test]
fn an_unrelated_error_keeps_the_session_and_does_not_restart() {
    let mut t = open(Cli {
        resume_fails: Some("API Error: overloaded"),
        ..Cli::default()
    });
    restart_on(&mut t, "keep-1");
    let launches = t.launches.clone();
    t.r.wait("resume gone", |r| {
        launches.lock().unwrap().len() == 2 && !r.running("ann")
    });
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(t.launches().len(), 2);
    assert_eq!(t.saved().as_deref(), Some("keep-1"));
    assert!(!t.log().contains("resume-fallback"));
}

#[test]
fn editing_folder_or_provider_of_a_stopped_agent_forgets_the_session() {
    let mut t = open(Cli::default());
    t.exit_cli();
    t.save("old");
    // Nothing that scopes a session changed.
    let same = t.r.project.clone();
    t.edit(AgentPatch {
        cwd: Some(same),
        model: Some("other".into()),
        provider: Some("res".into()),
        ..Default::default()
    });
    assert_eq!(t.saved().as_deref(), Some("old"));
    t.edit(AgentPatch {
        cwd: Some(tmp("elsewhere")),
        ..Default::default()
    });
    assert_eq!(t.saved(), None);
    t.save("old");
    t.edit(AgentPatch {
        provider: Some("fake".into()),
        ..Default::default()
    });
    assert_eq!(t.saved(), None);
}

#[test]
fn editing_the_folder_of_a_running_agent_restarts_it_fresh() {
    let mut t = open(Cli::default());
    t.save("old");
    t.edit(AgentPatch {
        cwd: Some(tmp("elsewhere")),
        ..Default::default()
    });
    t.r.wait("second launch", |_| t.launches.lock().unwrap().len() == 2);
    assert_eq!(t.launches(), vec![None, None]);
    assert_eq!(t.saved(), None);
}

#[test]
fn a_restart_based_clear_forgets_the_session() {
    let mut t = open(Cli::default());
    t.save("old");
    // A paused queue: no summary turn, the reset runs at once.
    t.r.h.send(EngineCommand::QueuePause("ann".into()));
    t.r.h.send(EngineCommand::ClearAgent("ann".into()));
    t.r.wait("restarted", |_| t.launches.lock().unwrap().len() == 2);
    let sid = t.sid();
    t.r.wait("forgotten", |_| !sid.exists());
}

fn missing(t: &mut T, id: &str) -> bool {
    t.r.view()
        .agents
        .iter()
        .find(|a| a.record.id == id)
        .is_some_and(|a| a.session_missing)
}

#[test]
fn start_fresh_forgets_the_session_and_launches_without_resume() {
    let mut t = open(Cli::default());
    t.save("old-1");
    t.r.h.send(EngineCommand::StartFreshAgent("ann".into()));
    t.r.wait("second launch", |_| t.launches.lock().unwrap().len() == 2);
    assert_eq!(t.launches(), vec![None, None]);
    assert_eq!(t.saved(), None);
    let log = t.log();
    assert!(log.contains("manual-fresh-start"), "{log}");
    t.r.wait("running", |r| r.running("ann"));
}

#[test]
fn start_fresh_clears_session_missing_after_an_unrecovered_exit() {
    // The resume fails with the missing-session text and the fresh start fails too: unrecovered.
    let mut t = open(Cli {
        resume_fails: Some(MISSING),
        fresh_fails: Some(MISSING),
        ..Cli::default()
    });
    restart_on(&mut t, "dead-1");
    t.r.wait("flag set", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.session_missing && !a.running)
    });
    assert!(missing(&mut t, "ann"));
    // Manual recovery: the next launch is fresh and the flag is gone.
    t.r.h.send(EngineCommand::StartFreshAgent("ann".into()));
    let launches = t.launches.clone();
    t.r.wait("fourth launch", |_| launches.lock().unwrap().len() == 4);
    assert_eq!(t.launches().last(), Some(&None));
    assert!(t.log().contains("manual-fresh-start"));
    t.r.wait("flag cleared", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && !a.session_missing)
    });
}

#[test]
fn an_auto_recovered_missing_session_does_not_set_the_flag() {
    let mut t = open(Cli {
        resume_fails: Some(MISSING),
        ..Cli::default()
    });
    restart_on(&mut t, "dead-1");
    let launches = t.launches.clone();
    t.r.wait("fresh start", |r| {
        launches.lock().unwrap().len() == 3 && r.running("ann")
    });
    assert!(!missing(&mut t, "ann"));
}

#[test]
fn an_unrelated_error_does_not_set_the_flag() {
    let mut t = open(Cli {
        resume_fails: Some("API Error: overloaded"),
        ..Cli::default()
    });
    restart_on(&mut t, "keep-1");
    let launches = t.launches.clone();
    t.r.wait("resume gone", |r| {
        launches.lock().unwrap().len() == 2 && !r.running("ann")
    });
    assert!(!missing(&mut t, "ann"));
}

#[test]
fn start_fresh_ignores_unknown_and_archived_agents() {
    let mut t = open(Cli::default());
    t.save("keep-me");
    t.r.h.send(EngineCommand::StartFreshAgent("nobody".into()));
    t.r.h.send(EngineCommand::ArchiveAgent("ann".into()));
    t.r.wait("archived", |r| !r.running("ann"));
    t.r.h.send(EngineCommand::StartFreshAgent("ann".into()));
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(t.launches().len(), 1);
    assert_eq!(t.saved().as_deref(), Some("keep-me"));
    assert!(!t.log().contains("manual-fresh-start"));
}
