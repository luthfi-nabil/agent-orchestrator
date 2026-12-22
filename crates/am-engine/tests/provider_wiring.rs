//! Milestone 2: the provider registry wired into the floor (F13, F15): launch brief, permission
//! prompt hold, API keys stripped, provider default model, no `god` alias.

mod common;
use common::{cfg, project, tmp};

use am_core::queue::QueueKind;
use am_core::registry::{AgentState, NewAgent, Registry};
use am_engine::provider::{
    BriefAtLaunch, Capabilities, LaunchCtx, LaunchSpec, ProviderError, Telemetry, TokenSource,
};
use am_engine::{
    EngineCommand, EngineConfig, EngineEvent, EngineHandle, FloorView, Provider, QueueView,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

/// A shell that takes its first prompt at launch (echoes it), and treats the text `APPROVE?` on
/// the screen as a permission prompt.
#[derive(Default)]
struct Launchy {
    brief_at_launch: bool,
    /// Takes the launch prompt but never shows it (no proof can come).
    ignore_brief: bool,
    /// `Some`: the provider has a login check that answers this.
    login: Option<am_engine::provider_login::LoginState>,
    /// Registered under this name instead of "launchy" (F15.6 tests pose as "claude").
    as_name: Option<&'static str>,
    /// Shows Claude Code's "Adding a new directory" dialog at start (F15.6 fallback).
    add_dir_dialog: bool,
}

impl Provider for Launchy {
    fn name(&self) -> &str {
        self.as_name.unwrap_or("launchy")
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        self.launch_with_brief(ctx, None)
    }
    fn launch_with_brief(
        &self,
        _ctx: &LaunchCtx,
        brief: Option<&str>,
    ) -> Result<LaunchSpec, ProviderError> {
        let mut args: Vec<String> = vec![];
        if self.add_dir_dialog {
            let lines = [
                "Adding a new directory:",
                "D:/x/.agentmonitor",
                "Is this a directory you created or one you trust?",
                // the real dialog has a cursor marker on the selected row; the startup detector
                // needs it (`^>` is cmd's escape for `>`, which would redirect)
                if cfg!(windows) {
                    "^> No, exit"
                } else {
                    "> No, exit"
                },
                "  Yes, add it",
                "Enter to confirm",
            ];
            return Ok(if cfg!(windows) {
                LaunchSpec {
                    program: "cmd.exe".into(),
                    args: vec!["/k".into(), lines.map(|l| format!("echo {l}")).join(" & ")],
                    env: vec![],
                    env_remove: vec![],
                }
            } else {
                LaunchSpec {
                    program: "sh".into(),
                    args: vec![
                        "-c".into(),
                        format!("printf '%s\n' '{}'; sleep 60", lines.join("' '")),
                    ],
                    env: vec![],
                    env_remove: vec![],
                }
            });
        }
        if self.ignore_brief {
            // A program that never reads the console: typed text is not echoed, no proof.
            return Ok(LaunchSpec {
                program: if cfg!(windows) {
                    "powershell.exe"
                } else {
                    "sleep"
                }
                .into(),
                args: if cfg!(windows) {
                    vec![
                        "-NoProfile".into(),
                        "-Command".into(),
                        "Start-Sleep 120".into(),
                    ]
                } else {
                    vec!["120".into()]
                },
                env: vec![],
                env_remove: vec![],
            });
        }
        let program = if cfg!(windows) {
            args.push("/k".into());
            if let (Some(b), false) = (brief, self.ignore_brief) {
                args.push(format!("echo {b}"));
            }
            "cmd.exe"
        } else {
            "sh"
        };
        Ok(LaunchSpec {
            program: program.into(),
            args,
            env: vec![],
            env_remove: vec![],
        })
    }
    fn uses_telemetry(&self) -> bool {
        // A hook CLI waits for its first hook before anything is typed.
        self.add_dir_dialog
    }
    fn parse_telemetry(&self, _l: &str) -> Option<Telemetry> {
        None
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            brief_at_launch: if self.brief_at_launch {
                BriefAtLaunch::Positional
            } else {
                BriefAtLaunch::No
            },
            bracketed_paste: false,
            hooks: false,
            tokens: TokenSource::None,
            resume: false,
            resume_by_id: false,
            login_check: self.login.is_some(),
            screen_detection: false,
            verified: false,
        }
    }
    fn at_permission_prompt(&self, screen: &str) -> bool {
        screen.contains("APPROVE?")
            || am_engine::provider_screen::startup_prompt("claude", screen).is_some()
    }
    fn check_login(
        &self,
        _command: &str,
        _runner: &dyn am_engine::provider_login::Runner,
    ) -> am_engine::provider_login::LoginState {
        self.login
            .clone()
            .unwrap_or(am_engine::provider_login::LoginState::NotRequired)
    }
}

struct Rig {
    h: EngineHandle,
    rx: UnboundedReceiver<EngineEvent>,
    events: Vec<EngineEvent>,
    project: PathBuf,
}

impl Rig {
    fn open(
        project: &Path,
        providers: Vec<Arc<dyn Provider>>,
        tweak: impl Fn(&mut EngineConfig),
    ) -> Rig {
        let mut c = cfg();
        c.providers = providers;
        tweak(&mut c);
        let (h, rx) = EngineHandle::open(project, c).unwrap();
        Rig {
            h,
            rx,
            events: vec![],
            project: project.to_path_buf(),
        }
    }
    fn drain(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            self.events.push(e);
        }
    }
    fn view(&mut self) -> FloorView {
        self.drain();
        self.events
            .iter()
            .rev()
            .find_map(|e| match e {
                EngineEvent::Floor(v) => Some((**v).clone()),
                _ => None,
            })
            .expect("no floor view yet")
    }
    fn queue(&mut self, agent: &str) -> Option<QueueView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Queue(q) if q.agent == agent => Some(q.clone()),
            _ => None,
        })
    }
    fn wait(&mut self, what: &str, f: impl Fn(&mut Rig) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(25) {
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("timed out waiting for: {what}");
    }
    fn running(&mut self, id: &str) -> bool {
        self.view()
            .agents
            .iter()
            .any(|a| a.record.id == id && a.running)
    }
    fn state(&mut self, id: &str) -> Option<AgentState> {
        self.view()
            .agents
            .iter()
            .find(|a| a.record.id == id)
            .map(|a| a.state)
    }
    fn text(&self, id: &str) -> String {
        self.h
            .terminal(id)
            .map(|t| t.full_text().replace(char::from(10), ""))
            .unwrap_or_default()
    }
    fn create(&self, name: &str, provider: &str, allow_keys: bool) {
        self.h.send(EngineCommand::CreateAgent(NewAgent {
            name: name.into(),
            cwd: self.project.clone(),
            provider: provider.into(),
            model: "m".into(),
            role: "t".into(),
            goal: "g".into(),
            allow_api_keys: allow_keys,
            ..Default::default()
        }));
    }
}

#[test]
fn brief_passed_at_launch_is_proven_by_screen_and_makes_no_queue_item() {
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            brief_at_launch: true,
            ..Default::default()
        })],
        |_| {},
    );
    r.create("Ann", "launchy", false);
    r.wait("ann running", |r| r.running("ann"));
    // The brief is on the launch line, so its code shows on screen: proof, ready.
    r.wait("brief confirmed in the log", |r| {
        am_core::eventlog::read_all(r.h.layout())
            .unwrap()
            .iter()
            .any(|e| {
                e.kind == am_core::eventlog::EventKind::Brief
                    && e.data["event"] == "confirmed"
                    && e.agent.as_deref() == Some("ann")
            })
    });
    let q = r.queue("ann").unwrap();
    assert!(
        !q.items.iter().any(|i| i.item.kind == QueueKind::Brief),
        "a launch brief is not typed again"
    );
    assert!(
        !r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .unwrap()
            .brief_unconfirmed
    );
    // After the proof a user prompt is delivered as usual.
    r.wait("idle", |r| r.state("ann") == Some(AgentState::Idle));
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "echo AFTER_BRIEF".into(),
        prd_id: None,
    });
    r.wait("typed", |r| {
        r.text("ann").matches("AFTER_BRIEF").count() >= 2
    });
}

#[test]
fn no_text_is_typed_while_the_screen_shows_a_permission_prompt() {
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            brief_at_launch: false,
            ..Default::default()
        })],
        |_| {},
    );
    r.create("Ann", "launchy", false);
    r.wait("ann running", |r| r.running("ann"));
    r.wait("brief done", |r| {
        r.queue("ann")
            .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
            && r.state("ann") == Some(AgentState::Idle)
    });
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "echo APPROVE?".into(),
        prd_id: None,
    });
    r.wait("prompt appeared", |r| {
        r.text("ann").matches("APPROVE?").count() >= 2
    });
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "echo HELD_BY_PROMPT".into(),
        prd_id: None,
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        !r.text("ann").contains("HELD_BY_PROMPT"),
        "typed at a permission prompt"
    );
    assert_eq!(
        r.queue("ann")
            .unwrap()
            .items
            .iter()
            .filter(|i| i.item.state.is_open())
            .count(),
        1
    );
}

#[test]
fn inherited_api_keys_are_stripped_even_when_the_agent_allows_explicit_keys() {
    let p = project();
    // SAFETY: only this test in this binary reads the variable, and the child copies it at spawn.
    unsafe { std::env::set_var("AM_REVIEW_SENTINEL_API_KEY", "SECRETVAL123") };
    let mut r = Rig::open(&p, vec![], |_| {});
    r.create("Ann", "fake", false);
    r.create("Bob", "fake", true);
    for id in ["ann", "bob"] {
        r.wait("running", |r| r.running(id));
        r.wait("brief done", |r| {
            r.queue(id)
                .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
                && r.state(id) == Some(AgentState::Idle)
        });
        let cmd = if cfg!(windows) {
            "echo SHOW=%AM_REVIEW_SENTINEL_API_KEY%"
        } else {
            "echo SHOW=$AM_REVIEW_SENTINEL_API_KEY"
        };
        r.h.send(EngineCommand::QueueAdd {
            top: false,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
            agent: id.into(),
            text: cmd.into(),
            prd_id: None,
        });
    }
    r.wait("ann echoed", |r| {
        r.text("ann").matches("SHOW=").count() >= 2
    });
    r.wait("bob echoed", |r| {
        r.text("bob").matches("SHOW=").count() >= 2
    });
    assert!(
        !r.text("ann").contains("SECRETVAL123"),
        "key leaked to a default agent"
    );
    assert!(
        !r.text("bob").contains("SECRETVAL123"),
        "opt-out agent must not inherit it"
    );
    unsafe { std::env::remove_var("AM_REVIEW_SENTINEL_API_KEY") };
}

/// F15.6: run a "claude" agent against a fixture config; returns the fixture path and project.
fn trust_run(trust_folders: bool) -> (PathBuf, PathBuf) {
    let p = project();
    let fixture = tmp("claude-json").join(".claude.json");
    std::fs::write(&fixture, r#"{"numStartups":3,"projects":{}}"#).unwrap();
    let fx = fixture.clone();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            as_name: Some("claude"),
            ..Default::default()
        })],
        move |c| {
            c.claude_config_path = Some(fx.clone());
            c.trust_folders = trust_folders;
        },
    );
    r.create("Ann", "claude", false);
    r.wait("running", |r| r.running("ann"));
    (fixture, p)
}

#[test]
fn f15_6_claude_agent_folder_is_marked_trusted_before_launch() {
    let (fixture, p) = trust_run(true);
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&fixture).unwrap()).unwrap();
    let back = p.to_string_lossy().replace('/', "\\");
    let back = back.strip_prefix(r"\\?\").unwrap_or(&back).to_owned();
    let fwd = back.replace('\\', "/");
    assert_eq!(v["projects"][&fwd]["hasTrustDialogAccepted"], true);
    assert_eq!(v["numStartups"], 3, "other keys untouched");
    if cfg!(windows) {
        assert_eq!(v["projects"][&back]["hasTrustDialogAccepted"], true);
    }
}

#[test]
fn f15_6_every_add_dir_folder_is_trusted_without_a_verbatim_prefix() {
    // Claude Code asks "Adding a new directory" for an --add-dir folder it cannot match to a
    // trusted one (spike 2026-11-19): the agent folder and the floor folder are trusted too.
    let (fixture, _p) = trust_run(true);
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&fixture).unwrap()).unwrap();
    let keys: Vec<&String> = v["projects"].as_object().unwrap().keys().collect();
    assert!(
        keys.iter().all(|k| !k.contains('?')),
        "no verbatim-prefix key: {keys:?}"
    );
    assert!(
        keys.iter().any(|k| k.ends_with("/.agentmonitor")),
        "floor folder: {keys:?}"
    );
    assert!(
        keys.iter()
            .any(|k| k.ends_with("/.agentmonitor/agents/ann")),
        "agent folder: {keys:?}"
    );
    assert_eq!(v["numStartups"], 3, "other keys untouched");
}

#[test]
fn f15_6_claude_add_dir_dialog_is_answered_on_screen_and_logged() {
    let p = project();
    // A fixture config: never the real ~/.claude.json.
    let fixture = tmp("claude-json-dialog").join(".claude.json");
    std::fs::write(&fixture, r#"{"projects":{}}"#).unwrap();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            as_name: Some("claude"),
            add_dir_dialog: true,
            ..Default::default()
        })],
        |c| c.claude_config_path = Some(fixture.clone()),
    );
    r.create("Ann", "claude", false);
    r.wait("ann running", |r| r.running("ann"));
    r.wait("dialog answered and logged", |r| {
        am_core::eventlog::read_all(r.h.layout())
            .unwrap()
            .iter()
            .any(|e| {
                e.kind == am_core::eventlog::EventKind::Brief
                    && e.data["event"] == "trust-accepted"
                    && e.data["prompt"] == "add-dir"
                    && e.agent.as_deref() == Some("ann")
            })
    });
    let ev = am_core::eventlog::read_all(r.h.layout()).unwrap();
    assert!(ev.iter().any(
        |e| e.kind == am_core::eventlog::EventKind::TrustAccepted && e.data["via"] == "screen"
    ));
}

#[test]
fn f15_6_setting_off_leaves_the_config_alone() {
    let (fixture, _p) = trust_run(false);
    assert_eq!(
        std::fs::read_to_string(&fixture).unwrap(),
        r#"{"numStartups":3,"projects":{}}"#
    );
}

#[test]
fn lead_created_agent_gets_the_provider_default_model_not_the_temp_model() {
    let p = project();
    let mut c = cfg();
    c.start_sessions = false;
    c.provider_settings.insert(
        "claude".into(),
        am_engine::ProviderSetting {
            default_model: "opus-5.5".into(),
            ..Default::default()
        },
    );
    let (h, rx) = EngineHandle::open(&p, c).unwrap();
    let mut r = Rig {
        h,
        rx,
        events: vec![],
        project: p.clone(),
    };
    let dir = r.h.layout().agent("lead").agent_requests();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("c.json"),
        serde_json::json!({"action":"create","name":"Cora","cwd":p,"provider":"claude"})
            .to_string(),
    )
    .unwrap();
    r.wait("cora created", |r| {
        Registry::load(r.h.layout()).unwrap().get("cora").is_some()
    });
    let m = Registry::load(r.h.layout())
        .unwrap()
        .get("cora")
        .unwrap()
        .model
        .clone();
    assert_eq!(m, "opus-5.5");
    let _ = r.view();
}

#[test]
fn the_god_alias_is_gone() {
    let p = project();
    let mut r = Rig::open(&p, vec![], |_| {});
    r.create("Ann", "fake", false);
    r.wait("ann running", |r| r.running("ann"));
    let out = r.h.layout().agent("ann").outbox();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join("g.json"),
        r#"{"to":"god","act":"inform","subject":"hi"}"#,
    )
    .unwrap();
    r.wait("refused", |r| {
        r.h.layout()
            .agent("ann")
            .outbox_failed()
            .join("g.json")
            .exists()
    });
}

fn agent_view(r: &mut Rig, id: &str) -> am_engine::AgentView {
    r.view()
        .agents
        .iter()
        .find(|a| a.record.id == id)
        .cloned()
        .expect("agent missing")
}

#[test]
fn f15_3_not_logged_in_blocks_the_start_and_is_shown() {
    use am_engine::provider_login::LoginState;
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            login: Some(LoginState::NotLoggedIn("please sign in".into())),
            ..Default::default()
        })],
        |_| {},
    );
    r.create("Ann", "launchy", false);
    r.wait("not logged in shown", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.not_logged_in.is_some())
    });
    let a = agent_view(&mut r, "ann");
    assert!(!a.running, "agent must not start when not logged in");
    assert_eq!(a.not_logged_in.as_deref(), Some("please sign in"));
    assert!(a
        .start_error
        .as_deref()
        .unwrap_or("")
        .contains("not logged in"));
    assert!(
        r.h.terminal("ann").is_none(),
        "no pseudo-terminal was opened"
    );
    // The login log record says started: false.
    assert!(am_core::eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .any(|e| e.kind == am_core::eventlog::EventKind::LoginCheck && e.data["started"] == false));
}

#[test]
fn f15_3_logged_in_provider_starts_after_the_check() {
    use am_engine::provider_login::LoginState;
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            login: Some(LoginState::LoggedIn),
            ..Default::default()
        })],
        |_| {},
    );
    r.create("Ann", "launchy", false);
    r.wait("ann running", |r| r.running("ann"));
    assert!(agent_view(&mut r, "ann").not_logged_in.is_none());
}

#[test]
fn f15_3_test_login_command_answers_with_login_checked() {
    use am_engine::provider_login::LoginState;
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            login: Some(LoginState::NotLoggedIn("nope".into())),
            ..Default::default()
        })],
        |_| {},
    );
    r.h.send(EngineCommand::TestLogin("launchy".into()));
    r.wait("login checked event", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(e, EngineEvent::LoginChecked(l)
                if l.provider == "launchy" && l.status == am_engine::LoginStatus::NotLoggedIn && l.detail == "nope")
        })
    });
}

#[test]
fn f15_4_unproven_launch_brief_retries_then_is_unconfirmed_and_reported_to_the_lead() {
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            brief_at_launch: true,
            ignore_brief: true,
            ..Default::default()
        })],
        |c| c.brief_timeout = Duration::from_millis(900),
    );
    r.create("Ann", "launchy", false);
    r.wait("ann running", |r| r.running("ann"));
    r.wait("brief unconfirmed on the row", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.brief_unconfirmed)
    });
    let kinds: Vec<String> = am_core::eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .filter(|e| e.kind == am_core::eventlog::EventKind::Brief)
        .filter_map(|e| e.data["event"].as_str().map(str::to_owned))
        .collect();
    assert!(
        kinds.contains(&"retry".to_owned()),
        "one retry first: {kinds:?}"
    );
    assert!(kinds.contains(&"unconfirmed".to_owned()), "{kinds:?}");
    assert!(!kinds.contains(&"confirmed".to_owned()), "{kinds:?}");
    // The orchestrator is told.
    let l = r.h.layout().clone();
    r.wait("report reached the lead", |_| {
        let mut all = am_core::message::list_inbox(&l, "lead").unwrap();
        all.extend(am_core::message::list_inbox_done(&l, "lead").unwrap());
        all.iter().any(|m| m.subject.contains("unconfirmed brief"))
    });
}

#[test]
fn f15_4_provider_without_launch_brief_gets_it_as_the_first_queue_item_with_a_code() {
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            brief_at_launch: false,
            ..Default::default()
        })],
        |_| {},
    );
    r.create("Ann", "launchy", false);
    r.wait("ann running", |r| r.running("ann"));
    r.wait("brief item delivered", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Brief && !i.item.state.is_open())
        })
    });
    let q = r.queue("ann").unwrap();
    let brief = q
        .items
        .iter()
        .find(|i| i.item.kind == QueueKind::Brief)
        .unwrap();
    assert!(brief.item.code.is_some(), "brief carries the one-time code");
    let code = brief.item.code.clone().unwrap();
    assert!(
        r.text("ann").contains(&code),
        "code was typed into the terminal"
    );
}

fn brief_tested(r: &mut Rig) -> Option<am_engine::BriefTestResult> {
    r.drain();
    r.events.iter().find_map(|e| match e {
        EngineEvent::BriefTested(b) => Some(b.clone()),
        _ => None,
    })
}

#[test]
fn test_brief_command_passes_for_a_provider_that_proves_its_brief_and_removes_the_agent() {
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            brief_at_launch: true,
            ..Default::default()
        })],
        |_| {},
    );
    r.h.send(EngineCommand::TestBrief("launchy".into()));
    r.wait("brief test answered", |r| brief_tested(r).is_some());
    let b = brief_tested(&mut r).unwrap();
    assert!(b.ok, "{b:?}");
    assert_eq!(b.provider, "launchy");
    r.wait("test agent removed", |r| {
        !r.view()
            .agents
            .iter()
            .any(|a| a.record.id.starts_with("brief-test"))
    });
}

#[test]
fn test_brief_command_fails_with_a_reason_when_no_proof_comes() {
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(Launchy {
            brief_at_launch: true,
            ignore_brief: true,
            ..Default::default()
        })],
        |c| c.brief_timeout = Duration::from_millis(900),
    );
    r.h.send(EngineCommand::TestBrief("launchy".into()));
    r.wait("brief test answered", |r| brief_tested(r).is_some());
    let b = brief_tested(&mut r).unwrap();
    assert!(!b.ok, "{b:?}");
    assert!(b.detail.contains("unconfirmed"), "{}", b.detail);
}

#[test]
fn the_default_input_clear_keys_are_ctrl_u() {
    assert_eq!(Launchy::default().clear_input_keys(), Some(&b"\x15"[..]));
}

struct EnvInjector {
    as_name: &'static str,
}

impl Provider for EnvInjector {
    fn name(&self) -> &str {
        self.as_name
    }
    fn launch(&self, _ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        let (program, args) = if cfg!(windows) {
            ("cmd.exe".into(), vec![])
        } else {
            ("sh".into(), vec![])
        };
        Ok(LaunchSpec {
            program,
            args,
            env: vec![
                ("MY_CUSTOM_ENV".into(), "m15-ok".into()),
                ("OPENAI_API_KEY".into(), "sneaky-key".into()),
            ],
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
fn session_defense_in_depth_strips_api_keys_from_spec_env_unless_provider_allows() {
    let p = project();
    let mut r = Rig::open(
        &p,
        vec![Arc::new(EnvInjector { as_name: "envprov" })],
        |_| {},
    );
    r.create("Ann", "envprov", false);
    r.wait("ann running", |r| r.running("ann"));
    r.wait("brief done", |r| {
        r.queue("ann")
            .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
            && r.state("ann") == Some(AgentState::Idle)
    });
    let cmd = if cfg!(windows) {
        "echo ENV=%MY_CUSTOM_ENV% KEY=%OPENAI_API_KEY%"
    } else {
        "echo ENV=$MY_CUSTOM_ENV KEY=$OPENAI_API_KEY"
    };
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: cmd.into(),
        prd_id: None,
    });
    r.wait("ann echoed", |r| {
        r.text("ann").contains("ENV=m15-ok") && r.text("ann").matches("KEY=").count() >= 2
    });
    let txt = r.text("ann");
    assert!(txt.contains("ENV=m15-ok"), "{txt}");
    assert!(
        !txt.contains("sneaky-key"),
        "defense-in-depth failed: {txt}"
    );

    // Now test provider-level `allow_api_keys: true` in `provider_settings` with `rec.allow_api_keys == false`.
    let p2 = project();
    let mut r2 = Rig::open(
        &p2,
        vec![Arc::new(EnvInjector { as_name: "envprov" })],
        |c| {
            c.provider_settings.insert(
                "envprov".into(),
                am_engine::ProviderSetting {
                    allow_api_keys: true,
                    ..Default::default()
                },
            );
        },
    );
    r2.create("Bob", "envprov", false);
    r2.wait("bob running", |r| r.running("bob"));
    r2.wait("bob brief done", |r| {
        r.queue("bob")
            .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
            && r.state("bob") == Some(AgentState::Idle)
    });
    r2.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "bob".into(),
        text: cmd.into(),
        prd_id: None,
    });
    r2.wait("bob echoed", |r| r.text("bob").contains("KEY=sneaky-key"));
    assert!(r2.text("bob").contains("KEY=sneaky-key"));
}
