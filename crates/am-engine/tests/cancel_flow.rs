//! Integration tests for M23a.7 (Cancel turn, per-provider cancel keys, Esc guards,
//! `PauseKind::Cancelled`, `ResendCancelled` / Send again) and AMN-67 (L1 interrupt bounds).

mod common;
use common::{cfg, project, tmp, Rig};

use am_core::activity::{self as act, Record};
use am_core::attachment::AttachmentRef;
use am_core::eventlog::{self, EventKind};
use am_core::message;
use am_core::queue::{Delivery, ItemState, PauseKind, QueueKind, QueueSource};
use am_core::registry::AgentState;
use am_core::FloorLayout;
use am_engine::provider::{
    Capabilities, LaunchCtx, LaunchSpec, Provider, ProviderError, Telemetry, TokenSource,
};
use am_engine::provider_screen::ScreenState;
use am_engine::{ComposerEvent, EngineCommand, EngineConfig, EngineEvent};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn cancel_cfg() -> EngineConfig {
    EngineConfig {
        cancel_settle: Duration::from_millis(80),
        cancel_quiet: Duration::from_millis(120),
        cancel_timeout: Duration::from_millis(1200),
        submit_timeout: Duration::from_secs(3),
        screen_quiet: Duration::from_millis(200),
        ..cfg()
    }
}

/// Configurable fake provider for cancel flow tests (supports both telemetry and screen modes,
/// custom launch scripts, and controllable ScreenState).
struct CancelFake {
    name: &'static str,
    telemetry: bool,
    screen_det: bool,
    cancel_key: Vec<u8>,
    cancel_ok: bool,
    clear_verified: bool,
    mid_turn: am_engine::provider::MidTurnInput,
    use_real_screen: bool,
    state: Arc<Mutex<ScreenState>>,
    ps_script: Option<PathBuf>,
    script_args: Vec<String>,
}

impl CancelFake {
    fn telemetry(name: &'static str, state: Arc<Mutex<ScreenState>>) -> Self {
        Self {
            name,
            telemetry: true,
            screen_det: true,
            cancel_key: vec![0x1b],
            cancel_ok: true,
            clear_verified: true,
            mid_turn: am_engine::provider::MidTurnInput::Join,
            use_real_screen: false,
            state,
            ps_script: None,
            script_args: vec![],
        }
    }

    fn screen(name: &'static str, cancel_key: Vec<u8>, state: Arc<Mutex<ScreenState>>) -> Self {
        Self {
            name,
            telemetry: false,
            screen_det: true,
            cancel_key,
            cancel_ok: true,
            clear_verified: true,
            mid_turn: am_engine::provider::MidTurnInput::Interrupt,
            use_real_screen: false,
            state,
            ps_script: None,
            script_args: vec![],
        }
    }
}

impl Provider for CancelFake {
    fn name(&self) -> &str {
        self.name
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        if let Some(script) = &self.ps_script {
            let mut args = vec![script.to_string_lossy().into_owned()];
            args.extend(self.script_args.clone());
            return Ok(LaunchSpec {
                program: "node".into(),
                args,
                env: vec![],
                env_remove: vec![],
            });
        }
        let mut c = LaunchCtx {
            layout: ctx.layout,
            agent: ctx.agent,
            resume: ctx.resume,
            command: Some(common::shell_cmd().into()),
            hook_exe: ctx.hook_exe,
            session_id: ctx.session_id.clone(),
        };
        if !self.telemetry {
            c.command = Some(common::shell_cmd().into());
        }
        am_engine::GenericProvider {
            name: self.name.into(),
        }
        .launch(&c)
    }
    fn uses_telemetry(&self) -> bool {
        self.telemetry
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        if !self.telemetry {
            return None;
        }
        match line.trim() {
            "session" => Some(Telemetry::Session {
                source: "startup".into(),
                model: Some("m".into()),
                session_id: Some("s1".into()),
            }),
            "prompt" => Some(Telemetry::Prompt { text: None }),
            "stop" => Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::None,
            }),
            _ => None,
        }
    }
    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            hooks: self.telemetry,
            screen_detection: self.screen_det,
            tokens: TokenSource::None,
            ..Capabilities::GENERIC
        }
    }
    fn screen_state(&self, screen: &str) -> ScreenState {
        if self.use_real_screen {
            am_engine::provider_screen::classify(self.name, screen)
        } else {
            *self.state.lock().unwrap()
        }
    }
    fn mid_turn_input(&self) -> am_engine::provider::MidTurnInput {
        self.mid_turn
    }
    fn cancel_key(&self) -> Vec<u8> {
        self.cancel_key.clone()
    }
    fn cancel_supported(&self) -> bool {
        self.cancel_ok
    }
    fn clear_input_verified(&self) -> bool {
        self.clear_verified
    }
}

fn append_tele(layout: &FloorLayout, agent: &str, line: &str) {
    use std::io::Write;
    let p = layout.agent(agent).telemetry_events();
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
        .unwrap();
    writeln!(f, "{line}").unwrap();
}

fn composer_events(r: &mut Rig) -> Vec<ComposerEvent> {
    r.drain();
    r.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Composer(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn read_activity(layout: &FloorLayout, agent: &str) -> Vec<Record> {
    let p = layout.agent(agent).activity();
    let raw = std::fs::read_to_string(p).unwrap_or_default();
    raw.lines()
        .filter_map(|l| serde_json::from_str::<Record>(l).ok())
        .collect()
}

#[test]
fn cancel_turn_fast_idle_without_stop_hook_on_telemetry_provider() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    // Long interrupt_idle proves CancelTurn finishes via screen in ~200 ms, NOT 60 s!
    c.interrupt_idle = Duration::from_secs(60);
    c.providers = vec![Arc::new(CancelFake::telemetry("claude", state.clone()))];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief delivered", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("ann idle after brief", |r| {
        r.state("ann") == Some(AgentState::Idle)
    });

    // Send a user prompt with a real file attachment.
    let att_file = p.join("note.txt");
    std::fs::write(&att_file, "hello attachment").unwrap();
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "please fix bug".into(),
        attachments: vec![AttachmentRef::new(att_file.to_string_lossy().into_owned())],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("prompt active and delivered", |r| {
        r.state("ann") == Some(AgentState::Active)
            && r.queue("ann").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivering
                })
            })
    });
    // Wait for inject_finish (paste -> Enter) before sending Telemetry::Prompt & CancelTurn.
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("prompt proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == QueueKind::Prompt
                    && i.item.text.as_deref() == Some("please fix bug")
                    && i.item.state == ItemState::Delivered
            })
        })
    });
    *state.lock().unwrap() = ScreenState::Busy;

    // Click Cancel (NO Stop hook will arrive).
    r.h.send(EngineCommand::CancelTurn("ann".into()));
    r.wait("cancelling view flag", |r| {
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .is_some_and(|a| a.cancelling)
    });

    // Transition screen to Ready (simulates Claude printing Interrupted + prompt box).
    std::thread::sleep(Duration::from_millis(60));
    *state.lock().unwrap() = ScreenState::Ready;

    r.wait("TurnCancelled emitted quickly", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::TurnCancelled { agent, can_resend: true, .. } if agent == "ann"
            )
        })
    });

    // Verify TurnCancelled payload (user prompt text + attachment returned for Send again).
    let tc = composer_events(&mut r)
        .into_iter()
        .find_map(|e| match e {
            ComposerEvent::TurnCancelled {
                agent,
                item,
                can_resend,
                text,
                attachments,
                input_warning,
            } if agent == "ann" => Some((item, can_resend, text, attachments, input_warning)),
            _ => None,
        })
        .unwrap();
    assert!(tc.0.is_some());
    assert!(tc.1);
    assert_eq!(tc.2.as_deref(), Some("please fix bug"));
    assert_eq!(tc.3.len(), 1);
    assert!(std::path::Path::new(&tc.3[0].path).exists());
    assert!(tc.4.is_none());

    // Agent is Idle, cancelling is false, queue has PauseKind::Cancelled. The engine emits
    // `TurnCancelled` first and the floor view and the queue snapshot right after it (the queue
    // on its next tick), so the test waits for the snapshots instead of reading the cached ones
    // the moment the first event arrives (that raced when the test binary ran in parallel).
    r.wait("idle view and the Cancelled pause arrive", |r| {
        let idle = r
            .view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .is_some_and(|a| a.state == AgentState::Idle && !a.cancelling);
        idle && r.queue("ann").is_some_and(|q| {
            q.pause_reasons
                .iter()
                .any(|p| p.reason == PauseKind::Cancelled)
        })
    });

    // Event log has Cancel (sent + cancelled) and activity.jsonl has turn-end: interrupted.
    let logs = eventlog::read_all(r.h.layout()).unwrap();
    assert!(logs
        .iter()
        .any(|e| e.kind == EventKind::Cancel && e.data["phase"] == "sent"));
    assert!(logs
        .iter()
        .any(|e| e.kind == EventKind::Cancel && e.data["outcome"] == "cancelled"));
    r.wait("activity turn-end interrupted", |r| {
        read_activity(r.h.layout(), "ann")
            .iter()
            .any(|e| e.kind == act::kind::TURN_END && e.str("end") == Some("interrupted"))
    });
}

#[test]
fn cancel_turn_screen_provider_opencode_esc_esc_and_files_messages_cancelled() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::screen(
        "opencode",
        b"\x1b\x1b".to_vec(),
        state.clone(),
    ))];
    let mut r = Rig::open_with(&p, c);
    r.create("Oc", "opencode");
    r.settle("oc");

    // Wake Oc with a message from lead.
    r.send_file(
        "lead",
        "m1.json",
        serde_json::json!({"to":"oc","act":"request","subject":"run task"}),
    );
    r.wait("oc wake active", |r| {
        r.state("oc") == Some(AgentState::Active) && !r.h.terminal("oc").unwrap().inject_pending()
    });
    *state.lock().unwrap() = ScreenState::Busy;

    r.h.send(EngineCommand::CancelTurn("oc".into()));
    // Wait past the 200 ms esc+esc gap, then flip screen to Ready.
    std::thread::sleep(Duration::from_millis(280));
    *state.lock().unwrap() = ScreenState::Ready;

    r.wait("oc TurnCancelled", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::TurnCancelled { agent, can_resend: true, text: None, .. } if agent == "oc"
            )
        })
    });

    // Message moved to inbox/.cancelled/, never re-queued, never in .done/.
    assert!(message::list_inbox(r.h.layout(), "oc").unwrap().is_empty());
    assert!(message::list_inbox_done(r.h.layout(), "oc")
        .unwrap()
        .is_empty());
    assert_eq!(
        std::fs::read_dir(r.h.layout().agent("oc").inbox_cancelled())
            .unwrap()
            .count(),
        1
    );

    // ResendCancelled on cancelled Messages restores back to inbox/, lifts Cancelled pause, and delivers!
    let cancelled_item = composer_events(&mut r)
        .into_iter()
        .find_map(|e| match e {
            ComposerEvent::TurnCancelled { agent, item, .. } if agent == "oc" => item,
            _ => None,
        })
        .unwrap();
    r.h.send(EngineCommand::ResendCancelled {
        agent: "oc".into(),
        item: cancelled_item,
    });
    r.wait("messages re-queued and delivered", |r| {
        !message::list_inbox_done(r.h.layout(), "oc")
            .unwrap()
            .is_empty()
            && !r
                .queue("oc")
                .unwrap()
                .pause_reasons
                .iter()
                .any(|p| p.reason == PauseKind::Cancelled)
    });
}

#[test]
fn cancel_turn_refusals_and_timeout_never_double_presses() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut prov = CancelFake::screen("antigravity", vec![0x1b], state.clone());
    prov.clear_verified = true;
    let mut c = cancel_cfg();
    c.cancel_timeout = Duration::from_millis(350);
    c.screen_quiet = Duration::from_secs(2);
    c.providers = vec![
        Arc::new(prov),
        Arc::new(CancelFake {
            name: "untested",
            telemetry: false,
            screen_det: true,
            cancel_key: vec![0x1b],
            cancel_ok: false,
            clear_verified: false,
            mid_turn: am_engine::provider::MidTurnInput::Interrupt,
            use_real_screen: false,
            state: Arc::new(Mutex::new(ScreenState::Ready)),
            ps_script: None,
            script_args: vec![],
        }),
    ];
    let mut r = Rig::open_with(&p, c);
    r.create("Agy", "antigravity");
    r.create("Unt", "untested");
    r.settle("agy");
    r.settle("unt");

    // 1. Refused when idle.
    r.h.send(EngineCommand::CancelTurn("agy".into()));
    r.wait("refused idle", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::CancelRefused { agent, reason }
                    if agent == "agy" && reason.contains("idle")
            )
        })
    });

    // 2. Refused when provider cancel_supported == false.
    r.h.send(EngineCommand::CancelTurn("unt".into()));
    r.wait("refused unsupported", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::CancelRefused { agent, reason }
                    if agent == "unt" && reason.contains("not enabled")
            )
        })
    });

    // 3. Refused during Brief turn (Section 10 L2).
    r.create("Brf", "antigravity");
    r.wait("brf running and active", |r| {
        r.running("brf") && r.state("brf") == Some(AgentState::Active)
    });
    *state.lock().unwrap() = ScreenState::Busy;
    r.h.send(EngineCommand::CancelTurn("brf".into()));
    r.wait("refused during brief", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::CancelRefused { agent, reason }
                    if agent == "brf" && reason.contains("brief")
            )
        })
    });
    *state.lock().unwrap() = ScreenState::Ready;

    // 4. Refused at permission prompt (Section 4.3 / 7e).
    *state.lock().unwrap() = ScreenState::Ready;
    r.h.send(EngineCommand::QueueAdd {
        agent: "agy".into(),
        text: "run tool".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("agy active", |r| r.state("agy") == Some(AgentState::Active));
    *state.lock().unwrap() = ScreenState::PermissionPrompt;
    r.h.send(EngineCommand::CancelTurn("agy".into()));
    r.wait("refused permission prompt", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::CancelRefused { agent, reason }
                    if agent == "agy" && reason.contains("permission")
            )
        })
    });

    // 5. Timeout while staying Busy emits CancelFailed and NEVER presses Esc a second time.
    *state.lock().unwrap() = ScreenState::Ready;
    r.settle("agy");
    r.h.send(EngineCommand::QueueAdd {
        agent: "agy".into(),
        text: "hang forever".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("hang forever delivering", |r| {
        r.state("agy") == Some(AgentState::Active)
            && r.queue("agy").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("hang forever")
                        && matches!(i.item.state, ItemState::Delivering | ItemState::Delivered)
                })
            })
    });
    r.wait("hang forever enter sent", |r| {
        !r.h.terminal("agy").unwrap().inject_pending()
    });
    *state.lock().unwrap() = ScreenState::Busy;
    assert_eq!(r.state("agy"), Some(AgentState::Active));
    r.h.send(EngineCommand::CancelTurn("agy".into()));
    // Second click while cancelling is refused.
    r.h.send(EngineCommand::CancelTurn("agy".into()));
    r.wait("CancelFailed on timeout", |r| {
        composer_events(r)
            .iter()
            .any(|e| matches!(e, ComposerEvent::CancelFailed { agent, .. } if agent == "agy"))
    });
    let sent_count = eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .filter(|e| {
            e.kind == EventKind::Cancel
                && e.agent.as_deref() == Some("agy")
                && e.data["phase"] == "sent"
        })
        .count();
    assert_eq!(sent_count, 1, "Esc must be sent only once even on timeout");
}

#[test]
fn cancel_pause_holds_mail_while_steer_and_resend_lift_it() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::telemetry("claude", state.clone()))];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief delivered", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle", |r| r.state("ann") == Some(AgentState::Idle));

    // Send user prompt, then cancel it -> queue gets PauseKind::Cancelled.
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "first prompt".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("active", |r| {
        r.state("ann") == Some(AgentState::Active) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");
    *state.lock().unwrap() = ScreenState::Busy;
    r.h.send(EngineCommand::CancelTurn("ann".into()));
    std::thread::sleep(Duration::from_millis(60));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("TurnCancelled", |r| {
        composer_events(r)
            .iter()
            .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "ann"))
    });
    let cancelled_id = composer_events(&mut r)
        .into_iter()
        .find_map(|e| match e {
            ComposerEvent::TurnCancelled { agent, item, .. } if agent == "ann" => item,
            _ => None,
        })
        .unwrap();

    // Agent mail arriving while paused by Cancelled is held (not delivered).
    r.send_file(
        "lead",
        "m1.json",
        serde_json::json!({"to":"ann","act":"request","subject":"wait"}),
    );
    std::thread::sleep(Duration::from_millis(350));
    assert_eq!(r.state("ann"), Some(AgentState::Idle));
    assert_eq!(message::list_inbox(r.h.layout(), "ann").unwrap().len(), 1);

    // ResendCancelled on a User prompt lifts PauseKind::Cancelled and emits PromptRestored (NOT auto-queued).
    r.h.send(EngineCommand::ResendCancelled {
        agent: "ann".into(),
        item: cancelled_id,
    });
    r.wait("PromptRestored emitted", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::PromptRestored { agent, text, .. }
                    if agent == "ann" && text == "first prompt"
            )
        })
    });
    assert!(
        !r.queue("ann")
            .unwrap()
            .pause_reasons
            .iter()
            .any(|p| p.reason == PauseKind::Cancelled),
        "ResendCancelled must lift PauseKind::Cancelled"
    );
    // Wait for held mail m1 to be delivered now that Cancelled pause was lifted, then finish turn.
    r.wait("held mail delivered after resume", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle after m1", |r| {
        r.state("ann") == Some(AgentState::Idle)
    });

    // Second cancel, then test that Steer is NOT refused by PauseKind::Cancelled and lifts it!
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "second prompt".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("active 2", |r| {
        r.state("ann") == Some(AgentState::Active) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");
    *state.lock().unwrap() = ScreenState::Busy;
    r.h.send(EngineCommand::CancelTurn("ann".into()));
    std::thread::sleep(Duration::from_millis(60));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("TurnCancelled 2", |r| {
        composer_events(r)
            .iter()
            .filter(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "ann"))
            .count()
            == 2
    });

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "steer override".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("steer queued and delivered", |r| {
        !r.queue("ann")
            .unwrap()
            .pause_reasons
            .iter()
            .any(|p| p.reason == PauseKind::Cancelled)
            && !composer_events(r)
                .iter()
                .any(|e| matches!(e, ComposerEvent::Refused { steer: true, .. }))
    });
}

#[test]
fn cancel_leftover_input_box_warns_and_blocks_delivery_until_cleared() {
    let p = project();
    let script = tmp("node-leftover").join("cli.js");
    std::fs::write(
        &script,
        r#"
process.stdin.setRawMode(true);
process.stdin.resume();
let box = "";
function draw(status) {
  process.stdout.write("\x1b[2J\x1b[H");
  process.stdout.write("header\r\n");
  process.stdout.write("────────\r\n");
  process.stdout.write(box ? ("❯ " + box + "\r\n") : "❯\r\n");
  process.stdout.write("────────\r\n");
  process.stdout.write("  " + status + "\r\n");
}
draw("bypass permissions on");
let ignoreCtrlU = true;
process.stdin.on("data", (buf) => {
  for (const b of buf) {
    if (b === 0x1b) {
      box = "sticky leftover";
      draw("Interrupted - bypass permissions on");
    } else if (b === 0x15) {
      if (!ignoreCtrlU) {
        box = "";
        draw("bypass permissions on");
      }
    } else if (b === 0x0c) {
      // Ctrl+L simulates user manually clearing the box in terminal
      box = "";
      draw("bypass permissions on");
    } else if (b === 0x0d) {
      box = "";
      draw("esc to interrupt");
    }
  }
});
"#,
    )
    .unwrap();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut prov = CancelFake::telemetry("claude", state.clone());
    prov.ps_script = Some(script);
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(prov)];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle", |r| r.state("ann") == Some(AgentState::Idle));

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "sticky leftover".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("prompt delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivering)
        })
    });
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("prompt proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == QueueKind::Prompt
                    && i.item.text.as_deref() == Some("sticky leftover")
                    && i.item.state == ItemState::Delivered
            })
        })
    });
    *state.lock().unwrap() = ScreenState::Busy;

    r.h.send(EngineCommand::CancelTurn("ann".into()));
    std::thread::sleep(Duration::from_millis(60));
    *state.lock().unwrap() = ScreenState::Ready;

    r.wait("TurnCancelled with input_warning", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::TurnCancelled { agent, input_warning: Some(w), .. }
                    if agent == "ann" && w.contains("Leftover text")
            )
        })
    });

    // Next user prompt lifts Cancelled pause, but dirty-input guard MUST block delivery!
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "fresh prompt".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        r.state("ann"),
        Some(AgentState::Idle),
        "dirty input box must block can_deliver"
    );
    assert_eq!(r.open_ids("ann").len(), 1);

    // User manually clears the terminal input box (Ctrl+L in node fixture) -> delivery resumes!
    r.h.terminal("ann").unwrap().write_raw(b"\x0c").unwrap();
    r.wait("fresh prompt delivered after input cleared", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
}

#[test]
fn cancel_leftover_input_box_cleared_by_ctrl_u_leaves_no_warning() {
    let p = project();
    let script = tmp("node-ctrl-u-ok").join("cli.js");
    std::fs::write(
        &script,
        r#"
process.stdin.setRawMode(true);
process.stdin.resume();
let box = "";
function draw(status) {
  process.stdout.write("\x1b[2J\x1b[H");
  process.stdout.write("header\r\n");
  process.stdout.write("────────\r\n");
  process.stdout.write(box ? ("❯ " + box + "\r\n") : "❯\r\n");
  process.stdout.write("────────\r\n");
  process.stdout.write("  " + status + "\r\n");
}
draw("bypass permissions on");
process.stdin.on("data", (buf) => {
  for (const b of buf) {
    if (b === 0x1b) {
      box = "restored text";
      draw("Interrupted - bypass permissions on");
    } else if (b === 0x15) {
      box = "";
      draw("bypass permissions on");
    } else if (b === 0x0d) {
      box = "";
      draw("esc to interrupt");
    }
  }
});
"#,
    )
    .unwrap();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut prov = CancelFake::telemetry("claude", state.clone());
    prov.ps_script = Some(script);
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(prov)];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle", |r| r.state("ann") == Some(AgentState::Idle));

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "restored text".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("prompt delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivering)
        })
    });
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("prompt proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == QueueKind::Prompt
                    && i.item.text.as_deref() == Some("restored text")
                    && i.item.state == ItemState::Delivered
            })
        })
    });
    *state.lock().unwrap() = ScreenState::Busy;

    r.h.send(EngineCommand::CancelTurn("ann".into()));
    std::thread::sleep(Duration::from_millis(60));
    *state.lock().unwrap() = ScreenState::Ready;

    r.wait("TurnCancelled without warning after Ctrl+U", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::TurnCancelled { agent, input_warning: None, .. } if agent == "ann"
            )
        })
    });

    // Next user prompt delivers immediately without dirty-input block.
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "clean next".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("next prompt delivered cleanly", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
}

#[test]
fn amn67_unrequested_interrupt_preserves_source_and_fails_on_second_interrupt_blocking_mode() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.interrupt_idle = Duration::from_millis(700);
    c.queue_continue_on_failure = false;
    c.providers = vec![Arc::new(CancelFake::telemetry("claude", state.clone()))];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle", |r| r.state("ann") == Some(AgentState::Idle));

    // Send a message from `agent-monitor` (APP_SENDER -> QueueSource::App).
    let mut app_msg = message::stamp(
        &am_core::MessageDraft::parse(
            r#"{"to":"ann","act":"request","subject":"keep source app"}"#,
        )
        .unwrap(),
        "agent-monitor",
        "ann",
        1,
    );
    message::write_inbox(r.h.layout(), &mut app_msg).unwrap();
    r.wait("first wake active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    // No Stop hook -> first interrupt_idle fires -> re-queued ONCE with source == App.
    r.wait("second wake queued with interrupt_retried", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == QueueKind::Messages
                    && i.item.interrupt_retried
                    && i.item.source == QueueSource::App
            })
        })
    });
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    // Second interrupt_idle fires -> marks Failed and pauses with DeliveryFailed.
    r.wait("second recover fails and pauses", |r| {
        r.queue("ann").is_some_and(|q| {
            q.pause_reasons
                .iter()
                .any(|p| p.reason == PauseKind::DeliveryFailed)
                && q.items
                    .iter()
                    .any(|i| i.item.state == ItemState::Failed && i.item.source == QueueSource::App)
        })
    });
    assert!(
        !message::list_inbox(r.h.layout(), "ann").unwrap().is_empty(),
        "messages stay in inbox/ on Failed"
    );
}

#[test]
fn screen_provider_queued_turn_cancelled_records_start_and_interrupted_end() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::screen(
        "antigravity",
        vec![0x1b],
        state.clone(),
    ))];
    let mut r = Rig::open_with(&p, c);
    r.create("Agy", "antigravity");
    r.settle("agy");
    std::thread::sleep(Duration::from_millis(120));
    let before = read_activity(r.h.layout(), "agy").len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "agy".into(),
        text: "run queued task".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("agy prompt delivered", |r| {
        r.state("agy") == Some(AgentState::Active)
            && r.queue("agy").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivered
                })
            })
            && !r.h.terminal("agy").unwrap().inject_pending()
    });
    *state.lock().unwrap() = ScreenState::Busy;

    r.h.send(EngineCommand::CancelTurn("agy".into()));
    std::thread::sleep(Duration::from_millis(60));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("agy TurnCancelled", |r| {
        composer_events(r)
            .iter()
            .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "agy"))
    });
    // Wait past one engine tick so flush_activity writes activity.jsonl after cancel_tick.
    std::thread::sleep(Duration::from_millis(120));

    let acts = read_activity(r.h.layout(), "agy");
    let new_acts = &acts[before..];
    let starts: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_START)
        .collect();
    let ends: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_END)
        .collect();
    assert_eq!(
        starts.len(),
        1,
        "expected exactly 1 turn-start for cancelled queued turn: {new_acts:#?}"
    );
    assert_eq!(starts[0].src, "screen");
    assert_eq!(starts[0].str("by"), Some("queue"));
    assert_eq!(
        ends.len(),
        1,
        "expected exactly 1 turn-end for cancelled queued turn: {new_acts:#?}"
    );
    assert_eq!(ends[0].str("end"), Some("interrupted"));
    assert_eq!(ends[0].u64("ref"), Some(starts[0].seq));
}

#[test]
fn screen_provider_queued_turn_ending_normally_records_one_start_and_stop_end() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::screen(
        "antigravity",
        vec![0x1b],
        state.clone(),
    ))];
    let mut r = Rig::open_with(&p, c);
    r.create("Agy", "antigravity");
    r.settle("agy");
    std::thread::sleep(Duration::from_millis(120));
    let before = read_activity(r.h.layout(), "agy").len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "agy".into(),
        text: "normal queued turn".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("agy prompt delivered", |r| {
        r.state("agy") == Some(AgentState::Active)
            && r.queue("agy").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivered
                })
            })
            && !r.h.terminal("agy").unwrap().inject_pending()
    });
    *state.lock().unwrap() = ScreenState::Busy;
    std::thread::sleep(Duration::from_millis(80));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("agy settled idle", |r| {
        r.state("agy") == Some(AgentState::Idle)
    });
    std::thread::sleep(Duration::from_millis(120));

    let acts = read_activity(r.h.layout(), "agy");
    let new_acts = &acts[before..];
    let starts: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_START)
        .collect();
    let ends: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_END)
        .collect();
    assert_eq!(
        starts.len(),
        1,
        "expected exactly 1 turn-start for normal queued turn: {new_acts:#?}"
    );
    assert_eq!(starts[0].src, "screen");
    assert_eq!(starts[0].str("by"), Some("queue"));
    assert_eq!(
        ends.len(),
        1,
        "expected exactly 1 turn-end for normal queued turn: {new_acts:#?}"
    );
    assert_eq!(ends[0].str("end"), Some("stop"));
    assert_eq!(ends[0].u64("ref"), Some(starts[0].seq));
}

#[test]
fn screen_provider_user_typed_turn_still_records_one_start_and_one_end() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::screen(
        "antigravity",
        vec![0x1b],
        state.clone(),
    ))];
    let mut r = Rig::open_with(&p, c);
    r.create("Agy", "antigravity");
    r.settle("agy");
    std::thread::sleep(Duration::from_millis(120));
    let before = read_activity(r.h.layout(), "agy").len();

    *state.lock().unwrap() = ScreenState::Busy;
    r.h.terminal("agy")
        .unwrap()
        .write_user(b"echo user_typed\r")
        .unwrap();
    r.wait("agy active from user typed turn", |r| {
        r.state("agy") == Some(AgentState::Active)
    });
    std::thread::sleep(Duration::from_millis(80));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("agy idle after user typed turn", |r| {
        r.state("agy") == Some(AgentState::Idle)
    });
    std::thread::sleep(Duration::from_millis(120));

    let acts = read_activity(r.h.layout(), "agy");
    let new_acts = &acts[before..];
    let starts: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_START)
        .collect();
    let ends: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_END)
        .collect();
    assert_eq!(
        starts.len(),
        1,
        "expected exactly 1 turn-start for user-typed turn: {new_acts:#?}"
    );
    assert_eq!(starts[0].src, "screen");
    assert_eq!(starts[0].str("by"), Some("unknown"));
    assert_eq!(
        ends.len(),
        1,
        "expected exactly 1 turn-end for user-typed turn: {new_acts:#?}"
    );
    assert_eq!(ends[0].str("end"), Some("stop"));
    assert_eq!(ends[0].u64("ref"), Some(starts[0].seq));
}

#[test]
fn telemetry_provider_queued_turn_unchanged_one_start_and_one_end() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::telemetry("claude", state.clone()))];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle", |r| r.state("ann") == Some(AgentState::Idle));
    std::thread::sleep(Duration::from_millis(120));
    let before = read_activity(r.h.layout(), "ann").len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "telemetry queued turn".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("prompt delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivering)
        })
    });
    r.wait("enter sent", |r| {
        !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("prompt proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == QueueKind::Prompt
                    && i.item.text.as_deref() == Some("telemetry queued turn")
                    && i.item.state == ItemState::Delivered
            })
        })
    });
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("ann idle after stop", |r| {
        r.state("ann") == Some(AgentState::Idle)
    });
    std::thread::sleep(Duration::from_millis(120));

    let acts = read_activity(r.h.layout(), "ann");
    let new_acts = &acts[before..];
    let starts: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_START)
        .collect();
    let ends: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_END)
        .collect();
    assert_eq!(
        starts.len(),
        1,
        "expected exactly 1 turn-start for telemetry turn: {new_acts:#?}"
    );
    assert_eq!(starts[0].src, "hook");
    assert_eq!(starts[0].str("by"), Some("queue"));
    assert_eq!(
        ends.len(),
        1,
        "expected exactly 1 turn-end for telemetry turn: {new_acts:#?}"
    );
    assert_eq!(ends[0].str("end"), Some("stop"));
    assert_eq!(ends[0].u64("ref"), Some(starts[0].seq));
    assert!(
        !new_acts.iter().any(|e| e.kind == act::kind::GAP),
        "telemetry provider must not record telemetry-lost gap: {new_acts:#?}"
    );
}

// ---- AMN-82: Claude question dialog & permission prompt holds ----

const CLAUDE_READY_SCREEN: &str =
    " ▐▛███▛█   Claude Code\n────\n❯\n────\n  ⏵⏵ bypass permissions on (shift+tab to cycle)";

// Captured from real Claude Code 2.1.353 in a %TEMP% PTY (personal data removed).
const CLAUDE_QUESTION_SINGLE_SCREEN: &str = "\
────────────────────────────────────────────────────────────────────────────────────────────────────
  Ask · Color

  What is your favorite color?
  > 1. Red
       Choose red as your favorite color.
    2. Blue
       Choose blue as your favorite color.
    3. Type something else

  ↑/↓ to navigate · enter to select · esc to cancel";

// Captured from real Claude Code 2.1.353 multi-question AskUserQuestion (personal data removed).
const CLAUDE_QUESTION_MULTI_SCREEN: &str = "\
────────────────────────────────────────────────────────────────────────────────────────────────────
  Ask  Color   Size   Submit

  Which color do you want?
  > 1. Red
       Choose red.
    2. Blue
       Choose blue.
    3. Type something else

  ↑/↓ to navigate · ←/→ to switch · enter to select · esc to cancel";

// Captured from real Claude Code 2.1.353 ExitPlanMode (personal data removed).
const CLAUDE_EXIT_PLAN_SCREEN: &str = "\
  ────────────────────────────────────────────────────────────────────────────────────────────────
   Would you like to proceed?

   > 1. Yes, and switch to BYPASS PERMISSIONS (no further prompts) for this session
     2. Yes, manually approve edits
     3. Tell Claude what to change
        shift+tab to approve with this feedback

   ctrl+g to edit in Notepad · plan.md · esc to cancel";

// Captured from real Claude Code 2.1.353 right after pressing Esc in AskUserQuestion.
const CLAUDE_AFTER_ESC_SCREEN: &str = "\
● Declined to answer Claude's questions:
  ⎿  · What is your favorite color? (Red / Blue)

────────────────────────────────────────────────────────────────────────────────────────────────────
>
────────────────────────────────────────────────────────────────────────────────────────────────────
  proj  ⏵⏵ bypass permissions on (shift+tab to cycle)";

const CLAUDE_PERMISSION_SCREEN: &str = "\
  Bash command
   ping -n 2 127.0.0.1
  Do you want to proceed?
  ❯ 1. Yes
    2. Yes, and don't ask again for ping commands
    3. No
  Esc to cancel";

struct ClaudeNodeFake {
    inner: am_engine::provider::ClaudeProvider,
    script: PathBuf,
    screen_file: PathBuf,
    rx_log: PathBuf,
}

impl Provider for ClaudeNodeFake {
    fn name(&self) -> &str {
        "claude"
    }
    fn launch(&self, _ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        Ok(LaunchSpec {
            program: "node".into(),
            args: vec![
                self.script.to_string_lossy().into_owned(),
                self.screen_file.to_string_lossy().into_owned(),
                self.rx_log.to_string_lossy().into_owned(),
            ],
            env: vec![],
            env_remove: vec![],
        })
    }
    fn uses_telemetry(&self) -> bool {
        self.inner.uses_telemetry()
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        self.inner.parse_telemetry(line)
    }
    fn parse_telemetry_timed(&self, line: &str) -> Option<am_engine::provider::TimedTelemetry> {
        self.inner.parse_telemetry_timed(line)
    }
    fn clear_text(&self) -> Option<&'static str> {
        self.inner.clear_text()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    fn mid_turn_input(&self) -> am_engine::provider::MidTurnInput {
        self.inner.mid_turn_input()
    }
    fn cancel_key(&self) -> Vec<u8> {
        self.inner.cancel_key()
    }
    fn cancel_supported(&self) -> bool {
        self.inner.cancel_supported()
    }
    fn clear_input_verified(&self) -> bool {
        self.inner.clear_input_verified()
    }
    fn supports_session_resume(&self) -> bool {
        self.inner.supports_session_resume()
    }
}

fn setup_claude_node_rig(interrupt_idle_ms: u64) -> (PathBuf, PathBuf, PathBuf, Rig) {
    let dir = tmp("claude-q-node");
    let script = dir.join("cli.cjs");
    let screen_file = dir.join("screen.txt");
    let rx_log = dir.join("rx.log");
    std::fs::write(&screen_file, CLAUDE_READY_SCREEN).unwrap();
    std::fs::write(&rx_log, "").unwrap();
    std::fs::write(
        &script,
        r#"
const fs = require("fs");
const screenPath = process.argv[2];
const rxPath = process.argv[3];
if (process.stdin.isTTY) process.stdin.setRawMode(true);
process.stdin.resume();
let last = "";
function redraw() {
  let next = "";
  try { next = fs.readFileSync(screenPath, "utf8"); } catch { return; }
  if (next !== last) {
    last = next;
    process.stdout.write("\x1b[2J\x1b[H" + next.replace(/\r?\n/g, "\r\n") + "\r\n");
  }
}
redraw();
setInterval(redraw, 25);
process.stdin.on("data", (buf) => {
  fs.appendFileSync(rxPath, buf);
});
"#,
    )
    .unwrap();

    let p = project();
    let prov = ClaudeNodeFake {
        inner: am_engine::provider::ClaudeProvider::default(),
        script,
        screen_file: screen_file.clone(),
        rx_log: rx_log.clone(),
    };
    let mut c = EngineConfig {
        interrupt_idle: Duration::from_millis(interrupt_idle_ms),
        submit_timeout: Duration::from_secs(3),
        screen_quiet: Duration::from_millis(150),
        quiet: Duration::from_millis(150),
        cancel_settle: Duration::from_millis(80),
        cancel_quiet: Duration::from_millis(120),
        cancel_timeout: Duration::from_millis(1200),
        ..cfg()
    };
    c.providers = vec![Arc::new(prov)];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"SessionStart","payload":{"source":"startup","session_id":"s-q1"}})
            .to_string(),
    );
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"UserPromptSubmit","payload":{"prompt":"brief"}}).to_string(),
    );
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"Stop","payload":{}}).to_string(),
    );
    r.wait("idle after brief", |r| {
        r.state("ann") == Some(AgentState::Idle)
    });
    r.wait("brief paste finished", |r| {
        !r.h.terminal("ann").unwrap().inject_pending()
    });
    (p, screen_file, rx_log, r)
}

fn start_turn_on_claude(r: &mut Rig, text: &str) {
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: text.into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("prompt delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == QueueKind::Prompt
                    && i.item.text.as_deref() == Some(text)
                    && i.item.state == ItemState::Delivering
            })
        })
    });
    r.wait("enter sent", |r| {
        !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"UserPromptSubmit","payload":{"prompt":text}}).to_string(),
    );
    r.wait("prompt proven", |r| {
        r.state("ann") == Some(AgentState::Active)
            && r.queue("ann").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.kind == QueueKind::Prompt
                        && i.item.text.as_deref() == Some(text)
                        && i.item.state == ItemState::Delivered
                })
            })
    });
}

fn pre_tool_line(tool: &str, id: &str) -> String {
    serde_json::json!({
        "ev": "PreToolUse",
        "payload": { "tool_name": tool, "tool_use_id": id, "tool_input": {} }
    })
    .to_string()
}

fn post_tool_line(tool: &str, id: &str) -> String {
    serde_json::json!({
        "ev": "PostToolUse",
        "payload": { "tool_name": tool, "tool_use_id": id, "tool_response": {} }
    })
    .to_string()
}

#[test]
fn question_open_longer_than_interrupt_idle_holds_queue_and_delivers_once_when_answered() {
    let (_p, screen_file, rx_log, mut r) = setup_claude_node_rig(800);
    start_turn_on_claude(&mut r, "ask something");

    std::fs::write(&screen_file, CLAUDE_QUESTION_SINGLE_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &pre_tool_line("AskUserQuestion", "tu-q1"),
    );
    std::thread::sleep(Duration::from_millis(120));
    let rx_before = std::fs::read(&rx_log).unwrap().len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "FOLLOWUP_AFTER_ANSWER".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });

    // Wait longer than interrupt_idle (800 ms): must stay Active and type ZERO bytes.
    std::thread::sleep(Duration::from_millis(1400));
    assert_eq!(
        r.state("ann"),
        Some(AgentState::Active),
        "open AskUserQuestion must prevent interrupt recovery"
    );
    assert_eq!(
        std::fs::read(&rx_log).unwrap().len(),
        rx_before,
        "nothing may be typed while AskUserQuestion is open"
    );
    assert!(
        r.queue("ann").unwrap().items.iter().any(|i| {
            i.item.text.as_deref() == Some("FOLLOWUP_AFTER_ANSWER")
                && i.item.state == ItemState::Queued
        }),
        "queued message must stay Queued while question is open"
    );

    // Answer the question and finish the turn.
    std::fs::write(&screen_file, CLAUDE_READY_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &post_tool_line("AskUserQuestion", "tu-q1"),
    );
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"Stop","payload":{}}).to_string(),
    );
    r.wait("followup delivered once", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("FOLLOWUP_AFTER_ANSWER")
                    && i.item.state == ItemState::Delivering
            })
        })
    });
    r.wait("followup enter sent", |r| {
        !r.h.terminal("ann").unwrap().inject_pending()
    });
    let typed = String::from_utf8_lossy(&std::fs::read(&rx_log).unwrap()[rx_before..]).into_owned();
    assert_eq!(
        typed.matches("FOLLOWUP_AFTER_ANSWER").count(),
        1,
        "followup must be delivered exactly once, got: {typed:?}"
    );
}

#[test]
fn two_questions_open_one_answered_stays_held_until_both_answered() {
    let (_p, screen_file, rx_log, mut r) = setup_claude_node_rig(800);
    start_turn_on_claude(&mut r, "ask two");

    std::fs::write(&screen_file, CLAUDE_QUESTION_MULTI_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &pre_tool_line("AskUserQuestion", "tu-1"),
    );
    append_tele(
        r.h.layout(),
        "ann",
        &pre_tool_line("AskUserQuestion", "tu-2"),
    );
    std::thread::sleep(Duration::from_millis(120));
    let rx_before = std::fs::read(&rx_log).unwrap().len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "WAIT_FOR_BOTH".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });

    // Answer only the first question.
    append_tele(
        r.h.layout(),
        "ann",
        &post_tool_line("AskUserQuestion", "tu-1"),
    );
    std::thread::sleep(Duration::from_millis(1300));
    assert_eq!(
        r.state("ann"),
        Some(AgentState::Active),
        "must remain Active while second question tu-2 is still open"
    );
    assert_eq!(
        std::fs::read(&rx_log).unwrap().len(),
        rx_before,
        "nothing may be typed while tu-2 is still open"
    );

    // Now answer the second question and stop.
    std::fs::write(&screen_file, CLAUDE_READY_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &post_tool_line("AskUserQuestion", "tu-2"),
    );
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"Stop","payload":{}}).to_string(),
    );
    r.wait("wait_for_both delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("WAIT_FOR_BOTH")
                    && i.item.state == ItemState::Delivering
            })
        })
    });
}

#[test]
fn question_dismissed_by_esc_without_hook_releases_hold_and_recovers() {
    let (_p, screen_file, rx_log, mut r) = setup_claude_node_rig(800);
    start_turn_on_claude(&mut r, "exit plan");

    std::fs::write(&screen_file, CLAUDE_EXIT_PLAN_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &pre_tool_line("ExitPlanMode", "tu-plan1"),
    );
    // Wait until the screen marker is seen and longer than interrupt_idle.
    std::thread::sleep(Duration::from_millis(1300));
    let rx_before = std::fs::read(&rx_log).unwrap().len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "AFTER_ESC_MSG".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(r.state("ann"), Some(AgentState::Active));
    assert_eq!(std::fs::read(&rx_log).unwrap().len(), rx_before);

    // Simulate user pressing Esc in the dialog: dialog disappears from screen, NO hook arrives.
    std::fs::write(&screen_file, CLAUDE_AFTER_ESC_SCREEN).unwrap();
    r.wait("delivered after esc released hold", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("AFTER_ESC_MSG")
                    && i.item.state == ItemState::Delivering
            })
        })
    });
}

#[test]
fn cancel_steer_and_clear_are_refused_while_question_is_open() {
    let (_p, screen_file, rx_log, mut r) = setup_claude_node_rig(800);
    start_turn_on_claude(&mut r, "open question");

    std::fs::write(&screen_file, CLAUDE_QUESTION_SINGLE_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &pre_tool_line("AskUserQuestion", "tu-refuse"),
    );
    std::thread::sleep(Duration::from_millis(200));
    let rx_before = std::fs::read(&rx_log).unwrap().len();

    r.h.send(EngineCommand::CancelTurn("ann".into()));
    r.wait("cancel refused", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::CancelRefused { agent, reason }
                    if agent == "ann" && reason.contains("a question is waiting in the terminal")
            )
        })
    });

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "STEER_REFUSED".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("steer refused", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::Refused { agent, steer: true, reason }
                    if agent == "ann" && reason.contains("question")
            )
        })
    });

    r.h.send(EngineCommand::QueueSteer {
        agent: "ann".into(),
        text: "STEER_REFUSED_2".into(),
    });
    r.wait("queue_steer refused", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Error(msg) if msg.contains("question")))
    });

    r.h.send(EngineCommand::ClearAgent("ann".into()));
    r.wait("clear refused", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Error(msg) if msg.contains("question")))
    });

    assert_eq!(
        std::fs::read(&rx_log).unwrap().len(),
        rx_before,
        "zero bytes may be written to PTY on refused cancel/steer/clear"
    );
}

#[test]
fn restart_with_question_dialog_on_screen_stops_typing_until_gone() {
    let (p, screen_file, rx_log, r) = setup_claude_node_rig(800);
    r.h.send(EngineCommand::Shutdown);
    drop(r);

    // Seed a queued prompt and put the question dialog on screen before restarting (hook missed).
    let q_path = p.join(".agentmonitor/agents/ann/queue.json");
    std::fs::write(
        &q_path,
        serde_json::json!({
            "items": [{
                "id": "q-restart-1",
                "source": "user",
                "kind": "prompt",
                "text": "AFTER_RESTART_MSG",
                "state": "queued",
                "added_at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                "delivery": "idle"
            }]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(&screen_file, CLAUDE_QUESTION_SINGLE_SCREEN).unwrap();
    std::fs::write(&rx_log, "").unwrap();

    let prov = ClaudeNodeFake {
        inner: am_engine::provider::ClaudeProvider::default(),
        script: screen_file.parent().unwrap().join("cli.cjs"),
        screen_file: screen_file.clone(),
        rx_log: rx_log.clone(),
    };
    let mut c = EngineConfig {
        interrupt_idle: Duration::from_millis(800),
        submit_timeout: Duration::from_secs(3),
        screen_quiet: Duration::from_millis(150),
        quiet: Duration::from_millis(150),
        ..cfg()
    };
    c.providers = vec![Arc::new(prov)];
    let mut r = Rig::open_with(&p, c);
    r.wait("ann running after restart", |r| r.running("ann"));
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"SessionStart","payload":{"source":"resume","session_id":"s-q1"}})
            .to_string(),
    );
    std::thread::sleep(Duration::from_millis(1100));
    assert!(
        std::fs::read(&rx_log).unwrap().is_empty(),
        "nothing may be typed after restart while question dialog is on screen; typed: {:?}",
        String::from_utf8_lossy(&std::fs::read(&rx_log).unwrap())
    );
    assert!(r
        .queue("ann")
        .unwrap()
        .items
        .iter()
        .any(|i| { i.item.id == "q-restart-1" && i.item.state == ItemState::Queued }));

    // Dismiss dialog on screen -> queued item delivers.
    std::fs::write(&screen_file, CLAUDE_READY_SCREEN).unwrap();
    r.wait("queued item delivers once dialog is gone", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.id == "q-restart-1" && i.item.state == ItemState::Delivering)
        })
    });
}

#[test]
fn permission_prompt_open_longer_than_interrupt_idle_holds_turn_and_queue() {
    let (_p, screen_file, rx_log, mut r) = setup_claude_node_rig(800);
    start_turn_on_claude(&mut r, "run bash");

    std::fs::write(&screen_file, CLAUDE_PERMISSION_SCREEN).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let rx_before = std::fs::read(&rx_log).unwrap().len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "AFTER_PERMISSION_MSG".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });

    // Wait longer than interrupt_idle (800 ms): must stay Active and type ZERO bytes.
    std::thread::sleep(Duration::from_millis(1400));
    assert_eq!(
        r.state("ann"),
        Some(AgentState::Active),
        "open permission prompt must prevent interrupt recovery past interrupt_idle"
    );
    assert_eq!(
        std::fs::read(&rx_log).unwrap().len(),
        rx_before,
        "nothing may be typed while permission prompt is open past interrupt_idle"
    );

    // Approve permission and finish turn.
    std::fs::write(&screen_file, CLAUDE_READY_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"Stop","payload":{}}).to_string(),
    );
    r.wait("delivered after permission prompt cleared", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("AFTER_PERMISSION_MSG")
                    && i.item.state == ItemState::Delivering
            })
        })
    });
}

// ---- M23aR-1..M23aR-5 regression tests ----

const CLAUDE_QUESTION_SUBMIT_TAB_SCREEN: &str = "\
────────────────────────────────────────────────────────────────────────────────────────────────────
  Ask  Color   Size   ✓ Submit

  Review your answers

  > 1. Submit answers
       Color: Red, Size: Large
    2. Cancel

  Enter to confirm · Esc to cancel";

const CLAUDE_QUESTION_WRAPPED_FOOTER_SCREEN: &str = "\
────────────────────────────────────────
  Ask · Color
  What is your favorite color?
  > 1. Red
    2. Blue
    3. Type something else
  ↑/↓ to navigate · enter to
  select · esc to
  cancel";

const CLAUDE_QUESTION_CUSTOM_ANSWER_LONG_SCREEN: &str = "\
────────────────────────────────────────
  Ask · Color
  Type your custom answer:
  line 1 of a long custom answer
  line 2 of a long custom answer
  line 3 of a long custom answer
  line 4 of a long custom answer
  line 5 of a long custom answer
  line 6 of a long custom answer";

const CLAUDE_AFTER_ESC_ACCEPT_EDITS_SCREEN: &str = "\
● Declined to answer Claude's questions:
  ⎿  · What is your favorite color? (Red / Blue)

────────────────────────────────────────────────────────────────────────────────────────────────────
>
────────────────────────────────────────────────────────────────────────────────────────────────────
  proj  ⏵⏵ accept edits on (shift+tab to cycle)";

const CLAUDE_AFTER_ESC_ASK_MODE_SCREEN: &str = "\
● Declined to answer Claude's questions:
  ⎿  · What is your favorite color? (Red / Blue)

────────────────────────────────────────────────────────────────────────────────────────────────────
>
────────────────────────────────────────────────────────────────────────────────────────────────────
  proj";

fn write_screen_rx_script(dir: &std::path::Path) -> (PathBuf, PathBuf, PathBuf) {
    let script = dir.join("cli.cjs");
    let screen_file = dir.join("screen.txt");
    let rx_log = dir.join("rx.log");
    std::fs::write(&screen_file, "").unwrap();
    std::fs::write(&rx_log, "").unwrap();
    std::fs::write(
        &script,
        r#"
const fs = require("fs");
const screenPath = process.argv[2];
const rxPath = process.argv[3];
if (process.stdin.isTTY) process.stdin.setRawMode(true);
process.stdin.resume();
let lastFile = "";
let hist = [];
let box = "";
function drawNow(overrideText) {
  process.stdout.write("\x1b[2J\x1b[H");
  if (overrideText) {
    process.stdout.write(overrideText.replace(/\r?\n/g, "\r\n") + "\r\n");
    return;
  }
  const tail = hist.slice(-6).join("\r\n");
  if (tail) process.stdout.write(tail + "\r\n");
  process.stdout.write("────────\r\n> " + box + "\r\n────────\r\n");
}
function pollFile() {
  let next = "";
  try { next = fs.readFileSync(screenPath, "utf8"); } catch { return; }
  if (next !== lastFile) {
    lastFile = next;
    drawNow(next);
  }
}
drawNow("");
setInterval(pollFile, 20);
process.stdin.on("data", (buf) => {
  fs.appendFileSync(rxPath, buf);
  for (const b of buf) {
    if (b === 0x0d || b === 0x0a) {
      if (box.trim()) hist.push("> " + box);
      box = "";
      if (!lastFile) drawNow("");
    } else if (b === 0x15) {
      box = "";
      if (!lastFile) drawNow("");
    } else if (b >= 0x20 && b < 0x7f) {
      box += String.fromCharCode(b);
      if (!lastFile) drawNow("");
    }
  }
});
"#,
    )
    .unwrap();
    (script, screen_file, rx_log)
}

#[test]
fn amn82_submit_tab_after_seeing_question_must_not_type_into_dialog() {
    let (_p, screen_file, rx_log, mut r) = setup_claude_node_rig(500);
    start_turn_on_claude(&mut r, "ask multi");

    // Step 1: initial question page observed on screen (saw_on_screen = true).
    std::fs::write(&screen_file, CLAUDE_QUESTION_MULTI_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &pre_tool_line("AskUserQuestion", "tu-sub1"),
    );
    std::thread::sleep(Duration::from_millis(120));

    // Step 2: user advances to the multi-question Review/Submit tab.
    std::fs::write(&screen_file, CLAUDE_QUESTION_SUBMIT_TAB_SCREEN).unwrap();
    let rx_before = std::fs::read(&rx_log).unwrap().len();
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "INTRUDER_IN_SUBMIT_DIALOG".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });

    // Wait well past quiet (150ms) + interrupt_idle (500ms): must NOT type into Submit tab!
    std::thread::sleep(Duration::from_millis(900));
    let typed = String::from_utf8_lossy(&std::fs::read(&rx_log).unwrap()[rx_before..]).into_owned();
    assert!(
        !typed.contains("INTRUDER_IN_SUBMIT_DIALOG"),
        "queued message was typed into open Submit dialog! typed={typed:?}"
    );
    assert_eq!(r.state("ann"), Some(AgentState::Active));

    // Answer & Stop -> delivers once.
    std::fs::write(&screen_file, CLAUDE_READY_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &post_tool_line("AskUserQuestion", "tu-sub1"),
    );
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"Stop","payload":{}}).to_string(),
    );
    r.wait("delivered after submit", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("INTRUDER_IN_SUBMIT_DIALOG")
                    && i.item.state == ItemState::Delivering
            })
        })
    });
}

#[test]
fn amn82_wrapped_footer_past_10x_interrupt_idle_must_not_type_into_dialog() {
    // Use short interrupt_idle (250 ms) so 10x is 2500 ms; wait 2700 ms to prove >10x holds.
    let (_p, screen_file, rx_log, mut r) = setup_claude_node_rig(250);
    start_turn_on_claude(&mut r, "ask narrow");

    std::fs::write(&screen_file, CLAUDE_QUESTION_WRAPPED_FOOTER_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &pre_tool_line("AskUserQuestion", "tu-wrap1"),
    );
    std::thread::sleep(Duration::from_millis(120));
    let rx_before = std::fs::read(&rx_log).unwrap().len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "INTRUDER_AFTER_10X_CAP".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });

    std::thread::sleep(Duration::from_millis(2700));
    let typed = String::from_utf8_lossy(&std::fs::read(&rx_log).unwrap()[rx_before..]).into_owned();
    assert!(
        !typed.contains("INTRUDER_AFTER_10X_CAP"),
        "queued message was typed into open dialog after 10*interrupt_idle! typed={typed:?}"
    );
    assert_eq!(r.state("ann"), Some(AgentState::Active));

    // Also test non-matching long custom answer screen past >10x interrupt_idle: must STILL hold!
    std::fs::write(&screen_file, CLAUDE_QUESTION_CUSTOM_ANSWER_LONG_SCREEN).unwrap();
    std::thread::sleep(Duration::from_millis(2700));
    let typed2 =
        String::from_utf8_lossy(&std::fs::read(&rx_log).unwrap()[rx_before..]).into_owned();
    assert!(
        !typed2.contains("INTRUDER_AFTER_10X_CAP"),
        "long custom answer without markers must NOT release hold! typed={typed2:?}"
    );
    assert_eq!(r.state("ann"), Some(AgentState::Active));

    std::fs::write(&screen_file, CLAUDE_READY_SCREEN).unwrap();
    append_tele(
        r.h.layout(),
        "ann",
        &post_tool_line("AskUserQuestion", "tu-wrap1"),
    );
    append_tele(
        r.h.layout(),
        "ann",
        &serde_json::json!({"ev":"Stop","payload":{}}).to_string(),
    );
    r.wait("delivered after answer", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("INTRUDER_AFTER_10X_CAP")
                    && i.item.state == ItemState::Delivering
            })
        })
    });
}

#[test]
fn amn82_esc_without_hook_in_accept_edits_and_ask_mode_releases_hold() {
    for (label, post_esc_screen) in [
        ("accept-edits", CLAUDE_AFTER_ESC_ACCEPT_EDITS_SCREEN),
        ("ask-mode", CLAUDE_AFTER_ESC_ASK_MODE_SCREEN),
    ] {
        let (_p, screen_file, _rx_log, mut r) = setup_claude_node_rig(500);
        start_turn_on_claude(&mut r, &format!("ask {label}"));

        std::fs::write(&screen_file, CLAUDE_QUESTION_SINGLE_SCREEN).unwrap();
        append_tele(
            r.h.layout(),
            "ann",
            &pre_tool_line("AskUserQuestion", &format!("tu-{label}")),
        );
        std::thread::sleep(Duration::from_millis(750));

        r.h.send(EngineCommand::QueueAdd {
            agent: "ann".into(),
            text: format!("AFTER_ESC_{label}"),
            attachments: vec![],
            delivery: Delivery::Idle,
            top: false,
            prd_id: None,
        });
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(r.state("ann"), Some(AgentState::Active));

        // Esc dismissed dialog without hook: positive prompt evidence releases after quiet ticks.
        std::fs::write(&screen_file, post_esc_screen).unwrap();
        r.wait(&format!("delivered in {label} mode"), |r| {
            r.queue("ann").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some(&format!("AFTER_ESC_{label}"))
                        && i.item.state == ItemState::Delivering
                })
            })
        });
    }
}

#[test]
fn opencode_esc_esc_aborts_on_dialog_and_skips_second_esc_on_turn_end() {
    // Part A: permission / question / modal dialog opens in the 200 ms gap -> Esc #2 NOT sent.
    for (label, dialog_state, dialog_screen) in [
        (
            "permission",
            ScreenState::PermissionPrompt,
            "Permission required",
        ),
        ("question", ScreenState::QuestionPrompt, "Ask · Color"),
    ] {
        let p = project();
        let dir = tmp(&format!("oc-esc-{label}"));
        let (script, screen_file, rx_log) = write_screen_rx_script(&dir);
        let state = Arc::new(Mutex::new(ScreenState::Ready));
        let mut prov = CancelFake::screen("opencode", b"\x1b\x1b".to_vec(), state.clone());
        prov.ps_script = Some(script);
        prov.script_args = vec![
            screen_file.to_string_lossy().into_owned(),
            rx_log.to_string_lossy().into_owned(),
        ];
        let mut c = cancel_cfg();
        c.providers = vec![Arc::new(prov)];
        let mut r = Rig::open_with(&p, c);
        r.create("Oc", "opencode");
        r.settle("oc");

        r.h.send(EngineCommand::QueueAdd {
            agent: "oc".into(),
            text: "work".into(),
            attachments: vec![],
            delivery: Delivery::Idle,
            top: false,
            prd_id: None,
        });
        r.wait("oc active", |r| r.state("oc") == Some(AgentState::Active));
        r.wait("oc enter sent", |r| {
            !r.h.terminal("oc").unwrap().inject_pending()
        });
        *state.lock().unwrap() = ScreenState::Busy;
        let rx_before = std::fs::read(&rx_log).unwrap().len();

        r.h.send(EngineCommand::CancelTurn("oc".into()));
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(&screen_file, dialog_screen).unwrap();
        *state.lock().unwrap() = dialog_state;

        std::thread::sleep(Duration::from_millis(260));
        let sent = &std::fs::read(&rx_log).unwrap()[rx_before..];
        let esc_count = sent.iter().filter(|b| **b == 0x1b).count();
        assert_eq!(
            esc_count, 1,
            "{label}: esc+esc must NOT send Esc #2 when dialog opens, bytes={sent:?}"
        );
        r.wait(&format!("CancelRefused on {label}"), |r| {
            composer_events(r)
                .iter()
                .any(|e| matches!(e, ComposerEvent::CancelRefused { agent, .. } if agent == "oc"))
        });
    }

    // Part A2: modal dialog (antigravity Rewind Conversation) with esc+esc aborts Esc #2.
    {
        let p = project();
        let dir = tmp("agy-esc-modal");
        let (script, screen_file, rx_log) = write_screen_rx_script(&dir);
        let state = Arc::new(Mutex::new(ScreenState::Ready));
        let mut prov = CancelFake::screen("antigravity", b"\x1b\x1b".to_vec(), state.clone());
        prov.ps_script = Some(script);
        prov.script_args = vec![
            screen_file.to_string_lossy().into_owned(),
            rx_log.to_string_lossy().into_owned(),
        ];
        let mut c = cancel_cfg();
        c.providers = vec![Arc::new(prov)];
        let mut r = Rig::open_with(&p, c);
        r.create("Agy", "antigravity");
        r.settle("agy");

        r.h.send(EngineCommand::QueueAdd {
            agent: "agy".into(),
            text: "work".into(),
            attachments: vec![],
            delivery: Delivery::Idle,
            top: false,
            prd_id: None,
        });
        r.wait("agy active", |r| {
            r.state("agy") == Some(AgentState::Active)
                && !r.h.terminal("agy").unwrap().inject_pending()
        });
        r.wait("agy enter sent", |r| {
            !r.h.terminal("agy").unwrap().inject_pending()
        });
        *state.lock().unwrap() = ScreenState::Busy;
        let rx_before = std::fs::read(&rx_log).unwrap().len();

        r.h.send(EngineCommand::CancelTurn("agy".into()));
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(
            &screen_file,
            "Rewind Conversation\nSelect a checkpoint\n> 1. Turn 1\nEsc to cancel",
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(260));
        let sent = &std::fs::read(&rx_log).unwrap()[rx_before..];
        let esc_count = sent.iter().filter(|b| **b == 0x1b).count();
        assert_eq!(
            esc_count, 1,
            "modal dialog must abort Esc #2, bytes={sent:?}"
        );
        r.wait("CancelRefused on modal", |r| {
            composer_events(r)
                .iter()
                .any(|e| matches!(e, ComposerEvent::CancelRefused { agent, .. } if agent == "agy"))
        });
    }

    // Part B: turn already ended (ScreenState::Ready) within 200 ms -> skips Esc #2!
    {
        let p = project();
        let dir = tmp("oc-esc-ended");
        let (script, screen_file, rx_log) = write_screen_rx_script(&dir);
        let state = Arc::new(Mutex::new(ScreenState::Ready));
        let mut prov = CancelFake::screen("opencode", b"\x1b\x1b".to_vec(), state.clone());
        prov.ps_script = Some(script);
        prov.script_args = vec![
            screen_file.to_string_lossy().into_owned(),
            rx_log.to_string_lossy().into_owned(),
        ];
        let mut c = cancel_cfg();
        c.providers = vec![Arc::new(prov)];
        let mut r = Rig::open_with(&p, c);
        r.create("Oc", "opencode");
        r.settle("oc");

        r.h.send(EngineCommand::QueueAdd {
            agent: "oc".into(),
            text: "work".into(),
            attachments: vec![],
            delivery: Delivery::Idle,
            top: false,
            prd_id: None,
        });
        r.wait("oc active", |r| r.state("oc") == Some(AgentState::Active));
        r.wait("oc enter sent", |r| {
            !r.h.terminal("oc").unwrap().inject_pending()
        });
        *state.lock().unwrap() = ScreenState::Busy;
        let rx_before = std::fs::read(&rx_log).unwrap().len();

        r.h.send(EngineCommand::CancelTurn("oc".into()));
        std::thread::sleep(Duration::from_millis(50));
        *state.lock().unwrap() = ScreenState::Ready;
        r.wait("TurnCancelled after turn ended", |r| {
            composer_events(r)
                .iter()
                .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "oc"))
        });
        let sent = &std::fs::read(&rx_log).unwrap()[rx_before..];
        let esc_count = sent.iter().filter(|b| **b == 0x1b).count();
        assert_eq!(
            esc_count, 1,
            "when turn already ended before 200ms, Esc #2 must NOT be sent, bytes={sent:?}"
        );
    }
}

#[test]
fn mid_cancel_steer_never_sends_second_esc_on_interrupt_or_injects_on_join() {
    // Part A: Interrupt provider (codex) — Delivery::Now Steer during cancel must NOT send 2nd Esc.
    {
        let p = project();
        let dir = tmp("mid-cancel-int");
        let (script, screen_file, rx_log) = write_screen_rx_script(&dir);
        let state = Arc::new(Mutex::new(ScreenState::Ready));
        let mut prov = CancelFake::screen("codex", vec![0x1b], state.clone());
        prov.mid_turn = am_engine::provider::MidTurnInput::Interrupt;
        prov.ps_script = Some(script);
        prov.script_args = vec![
            screen_file.to_string_lossy().into_owned(),
            rx_log.to_string_lossy().into_owned(),
        ];
        let mut c = cancel_cfg();
        c.providers = vec![Arc::new(prov)];
        let mut r = Rig::open_with(&p, c);
        r.create("Cod", "codex");
        r.settle("cod");

        r.h.send(EngineCommand::QueueAdd {
            agent: "cod".into(),
            text: "turn 1".into(),
            attachments: vec![],
            delivery: Delivery::Idle,
            top: false,
            prd_id: None,
        });
        r.wait("cod active", |r| r.state("cod") == Some(AgentState::Active));
        r.wait("cod enter sent", |r| {
            !r.h.terminal("cod").unwrap().inject_pending()
        });
        *state.lock().unwrap() = ScreenState::Busy;
        let rx_before = std::fs::read(&rx_log).unwrap().len();

        // CancelTurn sends Esc #1, then immediately send Delivery::Now Steer (both user & lead).
        r.h.send(EngineCommand::CancelTurn("cod".into()));
        r.wait("cod cancelling", |r| {
            r.view()
                .agents
                .iter()
                .find(|a| a.record.id == "cod")
                .is_some_and(|a| a.cancelling)
        });
        r.h.send(EngineCommand::QueueAdd {
            agent: "cod".into(),
            text: "STEER_DURING_CANCEL".into(),
            attachments: vec![],
            delivery: Delivery::Now,
            top: false,
            prd_id: None,
        });
        r.send_file(
            "lead",
            "now.json",
            serde_json::json!({"to":"cod","act":"request","subject":"lead now","delivery":"now"}),
        );
        std::thread::sleep(Duration::from_millis(250));
        let sent = &std::fs::read(&rx_log).unwrap()[rx_before..];
        let esc_count = sent.iter().filter(|b| **b == 0x1b).count();
        assert_eq!(
            esc_count, 1,
            "mid-cancel Delivery::Now must NOT send a 2nd Esc on Interrupt provider, bytes={sent:?}"
        );
        assert!(composer_events(&mut r).iter().any(
            |e| matches!(e, ComposerEvent::Refused { agent, steer: true, .. } if agent == "cod")
        ));
    }

    // Part B: Join provider (claude) — Delivery::Now Steer during cancel must NOT inject mid-cancel.
    {
        let (_p, _screen_file, rx_log, mut r) = setup_claude_node_rig(5000);
        start_turn_on_claude(&mut r, "turn join");
        let rx_before = std::fs::read(&rx_log).unwrap().len();

        r.h.send(EngineCommand::CancelTurn("ann".into()));
        r.wait("ann cancelling", |r| {
            r.view()
                .agents
                .iter()
                .find(|a| a.record.id == "ann")
                .is_some_and(|a| a.cancelling)
        });
        r.h.send(EngineCommand::QueueAdd {
            agent: "ann".into(),
            text: "JOIN_STEER_MID_CANCEL".into(),
            attachments: vec![],
            delivery: Delivery::Now,
            top: false,
            prd_id: None,
        });
        r.send_file(
            "lead",
            "now-join.json",
            serde_json::json!({"to":"ann","act":"request","subject":"LEAD_NOW_MID_CANCEL","delivery":"now"}),
        );
        std::thread::sleep(Duration::from_millis(250));
        let typed =
            String::from_utf8_lossy(&std::fs::read(&rx_log).unwrap()[rx_before..]).into_owned();
        assert!(
            !typed.contains("JOIN_STEER_MID_CANCEL") && !typed.contains("LEAD_NOW_MID_CANCEL"),
            "mid-cancel Steer must NOT inject into Join provider! typed={typed:?}"
        );
        assert!(composer_events(&mut r).iter().any(
            |e| matches!(e, ComposerEvent::Refused { agent, steer: true, .. } if agent == "ann")
        ));
    }
}

#[test]
fn restart_agent_during_pending_cancel_clears_cancel_state() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.cancel_timeout = Duration::from_secs(5);
    c.providers = vec![Arc::new(CancelFake::screen(
        "antigravity",
        vec![0x1b],
        state.clone(),
    ))];
    let mut r = Rig::open_with(&p, c);
    r.create("Agy", "antigravity");
    r.settle("agy");

    r.h.send(EngineCommand::QueueAdd {
        agent: "agy".into(),
        text: "before restart".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("agy active", |r| r.state("agy") == Some(AgentState::Active));
    r.wait("agy enter sent", |r| {
        !r.h.terminal("agy").unwrap().inject_pending()
    });
    *state.lock().unwrap() = ScreenState::Busy;

    r.h.send(EngineCommand::CancelTurn("agy".into()));
    r.wait("agy cancelling", |r| {
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "agy")
            .is_some_and(|a| a.cancelling)
    });

    // Restart while cancel is still pending, then let the new session start and settle.
    r.h.send(EngineCommand::RestartAgent("agy".into()));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("restarted session running", |r| r.running("agy"));
    std::thread::sleep(Duration::from_millis(400));

    let av = r
        .view()
        .agents
        .into_iter()
        .find(|a| a.record.id == "agy")
        .unwrap();
    assert!(!av.cancelling, "cancelling flag must be cleared on restart");
    assert!(
        !composer_events(&mut r)
            .iter()
            .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "agy")),
        "old pending cancel must NOT finalize on the restarted session"
    );
    assert!(
        !r.queue("agy")
            .unwrap()
            .pause_reasons
            .iter()
            .any(|p| p.reason == PauseKind::Cancelled),
        "restarted session must NOT inherit PauseKind::Cancelled"
    );
    r.settle("agy");
}

#[test]
fn mid_turn_restart_on_screen_provider_closes_turn_with_exit_and_records_next_turn() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::screen(
        "antigravity",
        vec![0x1b],
        state.clone(),
    ))];
    let mut r = Rig::open_with(&p, c);
    r.create("Agy", "antigravity");
    r.settle("agy");
    std::thread::sleep(Duration::from_millis(120));

    // Start turn 2 (queued prompt) and wait for its turn-start to flush.
    r.h.send(EngineCommand::QueueAdd {
        agent: "agy".into(),
        text: "turn before restart".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("agy prompt delivered", |r| {
        r.state("agy") == Some(AgentState::Active)
            && r.queue("agy").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("turn before restart")
                        && i.item.state == ItemState::Delivered
                })
            })
    });
    *state.lock().unwrap() = ScreenState::Busy;
    r.wait("pre-restart turn-start written", |r| {
        read_activity(r.h.layout(), "agy")
            .iter()
            .filter(|e| e.kind == act::kind::TURN_START)
            .count()
            >= 2
    });
    let before = read_activity(r.h.layout(), "agy");
    let pre_restart_start_seq = before
        .iter()
        .rev()
        .find(|e| e.kind == act::kind::TURN_START)
        .unwrap()
        .seq;

    // Mid-turn RestartAgent!
    r.h.send(EngineCommand::RestartAgent("agy".into()));
    r.wait("pre-restart turn closed with exit", |r| {
        read_activity(r.h.layout(), "agy").iter().any(|e| {
            e.kind == act::kind::TURN_END
                && e.str("end") == Some("exit")
                && e.u64("ref") == Some(pre_restart_start_seq)
        })
    });

    // Let the restarted session settle its brief turn and run a new queued turn.
    *state.lock().unwrap() = ScreenState::Ready;
    r.settle("agy");
    std::thread::sleep(Duration::from_millis(120));
    let before_new = read_activity(r.h.layout(), "agy").len();
    r.h.send(EngineCommand::QueueAdd {
        agent: "agy".into(),
        text: "turn after restart".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("post-restart turn delivered", |r| {
        r.state("agy") == Some(AgentState::Active)
            && r.queue("agy").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("turn after restart")
                        && i.item.state == ItemState::Delivered
                })
            })
    });
    *state.lock().unwrap() = ScreenState::Busy;
    std::thread::sleep(Duration::from_millis(80));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("post-restart turn idle", |r| {
        r.state("agy") == Some(AgentState::Idle)
    });
    std::thread::sleep(Duration::from_millis(120));

    let after = read_activity(r.h.layout(), "agy");
    let post = &after[before_new..];
    let post_starts: Vec<&Record> = post
        .iter()
        .filter(|e| e.kind == act::kind::TURN_START)
        .collect();
    let post_ends: Vec<&Record> = post
        .iter()
        .filter(|e| e.kind == act::kind::TURN_END)
        .collect();
    assert_eq!(
        post_starts.len(),
        1,
        "post-restart turn-start missing: {post:#?}"
    );
    assert_eq!(
        post_ends.len(),
        1,
        "post-restart turn-end missing: {post:#?}"
    );
    assert_eq!(post_ends[0].str("end"), Some("stop"));
    assert_eq!(post_ends[0].u64("ref"), Some(post_starts[0].seq));
}

// ---- S2..S5 regression tests ----

#[test]
fn telemetry_stop_during_pending_cancel_records_interrupted_not_stop() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::telemetry("claude", state.clone()))];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle after brief", |r| {
        r.state("ann") == Some(AgentState::Idle)
    });
    std::thread::sleep(Duration::from_millis(120));
    let before = read_activity(r.h.layout(), "ann").len();

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "cancel with stop hook".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("delivering", |r| {
        r.state("ann") == Some(AgentState::Active) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("proven", |r| {
        r.queue("ann")
            .is_some_and(|q| q.items.iter().any(|i| i.item.state == ItemState::Delivered))
    });
    *state.lock().unwrap() = ScreenState::Busy;

    r.h.send(EngineCommand::CancelTurn("ann".into()));
    r.wait("cancelling", |r| {
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .is_some_and(|a| a.cancelling)
    });
    // Telemetry Stop arrives while cancelling == true -> must NOT record end: "stop".
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("TurnCancelled", |r| {
        composer_events(r)
            .iter()
            .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "ann"))
    });
    std::thread::sleep(Duration::from_millis(120));

    let new_acts = &read_activity(r.h.layout(), "ann")[before..];
    let ends: Vec<&Record> = new_acts
        .iter()
        .filter(|e| e.kind == act::kind::TURN_END)
        .collect();
    assert_eq!(ends.len(), 1, "expected single turn-end: {new_acts:#?}");
    assert_eq!(ends[0].str("end"), Some("interrupted"));
}

#[test]
fn resend_cancelled_restores_riding_notes_and_checks_queue_cap() {
    // S3a: riding note filed to inbox/.cancelled/ is restored by ResendCancelled.
    {
        let p = project();
        let state = Arc::new(Mutex::new(ScreenState::Ready));
        let mut c = cancel_cfg();
        c.providers = vec![Arc::new(CancelFake::screen(
            "opencode",
            b"\x1b\x1b".to_vec(),
            state.clone(),
        ))];
        let mut r = Rig::open_with(&p, c);
        r.create("Oc", "opencode");
        r.settle("oc");

        r.h.send(EngineCommand::QueuePause("oc".into()));
        r.wait("paused", |r| r.queue("oc").is_some_and(|q| q.paused));
        r.send_file(
            "lead",
            "n1.json",
            serde_json::json!({"to":"oc","act":"note","subject":"riding note"}),
        );
        r.send_file(
            "lead",
            "w1.json",
            serde_json::json!({"to":"oc","act":"request","subject":"waking req"}),
        );
        r.wait("both in index", |r| r.h.messages("oc").len() == 2);
        r.h.send(EngineCommand::QueueResume("oc".into()));
        r.wait("oc wake active", |r| {
            r.state("oc") == Some(AgentState::Active)
                && !r.h.terminal("oc").unwrap().inject_pending()
        });
        *state.lock().unwrap() = ScreenState::Busy;

        r.h.send(EngineCommand::CancelTurn("oc".into()));
        std::thread::sleep(Duration::from_millis(260));
        *state.lock().unwrap() = ScreenState::Ready;
        r.wait("oc TurnCancelled", |r| {
            composer_events(r)
                .iter()
                .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "oc"))
        });
        assert_eq!(
            std::fs::read_dir(r.h.layout().agent("oc").inbox_cancelled())
                .unwrap()
                .count(),
            2,
            "both waking request and riding note must be in inbox/.cancelled/"
        );

        let item = composer_events(&mut r)
            .into_iter()
            .find_map(|e| match e {
                ComposerEvent::TurnCancelled { agent, item, .. } if agent == "oc" => item,
                _ => None,
            })
            .unwrap();
        r.h.send(EngineCommand::ResendCancelled {
            agent: "oc".into(),
            item,
        });
        r.wait("both request and note restored and delivered", |r| {
            message::list_inbox_done(r.h.layout(), "oc").unwrap().len() == 2
        });
    }

    // S3b: queue full refuses ResendCancelled before moving files out of inbox/.cancelled/.
    {
        let p = project();
        let state = Arc::new(Mutex::new(ScreenState::Ready));
        let mut c = cancel_cfg();
        c.providers = vec![Arc::new(CancelFake::screen(
            "antigravity",
            vec![0x1b],
            state.clone(),
        ))];
        let mut r = Rig::open_with(&p, c);
        r.create("Agy", "antigravity");
        r.settle("agy");

        r.send_file(
            "lead",
            "m1.json",
            serde_json::json!({"to":"agy","act":"request","subject":"full-test"}),
        );
        r.wait("agy active", |r| {
            r.state("agy") == Some(AgentState::Active)
                && !r.h.terminal("agy").unwrap().inject_pending()
        });
        *state.lock().unwrap() = ScreenState::Busy;

        r.h.send(EngineCommand::CancelTurn("agy".into()));
        std::thread::sleep(Duration::from_millis(80));
        *state.lock().unwrap() = ScreenState::Ready;
        r.wait("agy TurnCancelled", |r| {
            composer_events(r)
                .iter()
                .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "agy"))
        });
        let cancelled_item = composer_events(&mut r)
            .into_iter()
            .find_map(|e| match e {
                ComposerEvent::TurnCancelled { agent, item, .. } if agent == "agy" => item,
                _ => None,
            })
            .unwrap();

        // Fill queue to QUEUE_CAP (100 open items) while paused by Cancelled.
        for i in 0..am_core::queue::QUEUE_CAP {
            r.h.send(EngineCommand::QueueAdd {
                agent: "agy".into(),
                text: format!("fill-{i}"),
                attachments: vec![],
                delivery: Delivery::Idle,
                top: false,
                prd_id: None,
            });
        }
        r.wait("queue full", |r| {
            r.queue("agy").is_some_and(|q| {
                q.items.iter().filter(|i| i.item.state.is_open()).count()
                    == am_core::queue::QUEUE_CAP
            })
        });

        r.h.send(EngineCommand::ResendCancelled {
            agent: "agy".into(),
            item: cancelled_item,
        });
        let f = common::fault_with(&mut r, "queue.op_failed");
        assert!(
            f.text.contains("full"),
            "expected full fault, got: {}",
            f.text
        );
        assert!(
            message::list_inbox(r.h.layout(), "agy").unwrap().is_empty(),
            "no file may be stranded unqueued in inbox/ when queue is full"
        );
        assert_eq!(
            std::fs::read_dir(r.h.layout().agent("agy").inbox_cancelled())
                .unwrap()
                .count(),
            1,
            "cancelled file must remain in inbox/.cancelled/"
        );
    }
}

#[test]
fn cancel_join_steer_with_carried_messages_marks_carried_cancelled_and_allows_resend() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(CancelFake::telemetry("claude", state.clone()))];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle after brief", |r| {
        r.state("ann") == Some(AgentState::Idle)
    });

    // Start Messages turn (m1).
    r.send_file(
        "lead",
        "m1.json",
        serde_json::json!({"to":"ann","act":"request","subject":"carried task"}),
    );
    r.wait("m1 delivering", |r| {
        r.state("ann") == Some(AgentState::Active) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("m1 proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Messages && i.item.state == ItemState::Delivered)
        })
    });
    let msg_item_id = r
        .queue("ann")
        .unwrap()
        .items
        .iter()
        .find(|i| i.item.kind == QueueKind::Messages)
        .unwrap()
        .item
        .id
        .clone();

    // User sends a Join Steer into the active Messages turn.
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "join steer".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("steer delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("join steer")
                    && i.item.state == ItemState::Delivering
            })
        }) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("steer proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("join steer") && i.item.state == ItemState::Delivered
            })
        })
    });
    *state.lock().unwrap() = ScreenState::Busy;

    // Cancel the combined turn!
    r.h.send(EngineCommand::CancelTurn("ann".into()));
    std::thread::sleep(Duration::from_millis(60));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("TurnCancelled", |r| {
        composer_events(r)
            .iter()
            .any(|e| matches!(e, ComposerEvent::TurnCancelled { agent, .. } if agent == "ann"))
    });

    // Original Messages item must be Cancelled (not Delivered) and m1 in inbox/.cancelled/.
    r.wait("original Messages item marked Cancelled", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.id == msg_item_id && i.item.state == ItemState::Cancelled)
        })
    });
    assert_eq!(
        std::fs::read_dir(r.h.layout().agent("ann").inbox_cancelled())
            .unwrap()
            .count(),
        1
    );

    // ResendCancelled on the cancelled Join Steer Prompt restores BOTH the Prompt AND m1!
    let steer_item_id = composer_events(&mut r)
        .into_iter()
        .find_map(|e| match e {
            ComposerEvent::TurnCancelled { agent, item, .. } if agent == "ann" => item,
            _ => None,
        })
        .unwrap();
    r.h.send(EngineCommand::ResendCancelled {
        agent: "ann".into(),
        item: steer_item_id,
    });
    r.wait("PromptRestored and carried m1 restored to inbox", |r| {
        composer_events(r).iter().any(|e| {
            matches!(e, ComposerEvent::PromptRestored { agent, text, .. } if agent == "ann" && text == "join steer")
        }) && !message::list_inbox(r.h.layout(), "ann").unwrap().is_empty()
    });
}

#[test]
fn recover_interrupted_after_join_steer_preserves_carried_source_and_retry_cap() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = cancel_cfg();
    c.interrupt_idle = Duration::from_millis(650);
    c.queue_continue_on_failure = false;
    c.providers = vec![Arc::new(CancelFake::telemetry("claude", state.clone()))];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle after brief", |r| {
        r.state("ann") == Some(AgentState::Idle)
    });

    // App message (QueueSource::App) starts turn 1.
    let mut app_msg = message::stamp(
        &am_core::MessageDraft::parse(r#"{"to":"ann","act":"request","subject":"app task"}"#)
            .unwrap(),
        "agent-monitor",
        "ann",
        1,
    );
    message::write_inbox(r.h.layout(), &mut app_msg).unwrap();
    r.wait("m1 delivering", |r| {
        r.state("ann") == Some(AgentState::Active) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("m1 proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Messages && i.item.state == ItemState::Delivered)
        })
    });

    // User Join Steer joins turn 1.
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "steer 1".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("steer 1 delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("steer 1") && i.item.state == ItemState::Delivering
            })
        }) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");

    // First interrupt_idle fires -> re-queued ONCE with carried source == App (NOT User!).
    r.wait("re-queued with App source", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == QueueKind::Messages
                    && i.item.interrupt_retried
                    && i.item.source == QueueSource::App
            })
        })
    });
    r.wait("retry wake delivering", |r| {
        r.state("ann") == Some(AgentState::Active) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("retry wake proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == QueueKind::Messages
                    && i.item.interrupt_retried
                    && i.item.state == ItemState::Delivered
            })
        })
    });

    // Join again with a second User Join Steer; second interrupt_idle MUST fail (no extra retry!).
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "steer 2".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: None,
    });
    r.wait("steer 2 delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("steer 2") && i.item.state == ItemState::Delivering
            })
        }) && !r.h.terminal("ann").unwrap().inject_pending()
    });
    append_tele(r.h.layout(), "ann", "prompt");

    r.wait("second interrupt marks retried Messages Failed", |r| {
        r.queue("ann").is_some_and(|q| {
            q.pause_reasons
                .iter()
                .any(|p| p.reason == PauseKind::DeliveryFailed)
                && q.items.iter().any(|i| {
                    i.item.kind == QueueKind::Messages
                        && i.item.state == ItemState::Failed
                        && i.item.source == QueueSource::App
                })
        })
    });
}

#[test]
fn clearing_input_unknown_screen_sets_dirty_input_and_warns_conservatively() {
    let p = project();
    let script = tmp("node-ctrl-u-unknown").join("cli.cjs");
    std::fs::write(
        &script,
        r#"
process.stdin.setRawMode(true);
process.stdin.resume();
function draw(lines) {
  process.stdout.write("\x1b[2J\x1b[H" + lines.join("\r\n") + "\r\n");
}
draw(["header", "────────", "❯", "────────", "  bypass permissions on"]);
process.stdin.on("data", (buf) => {
  for (const b of buf) {
    if (b === 0x1b) {
      draw(["header", "────────", "❯ restored text", "────────", "  Interrupted - bypass permissions on"]);
    } else if (b === 0x15) {
      // Simulate mid-redraw blank/unknown screen (no prompt line -> InputBoxCheck::Unknown).
      draw(["redrawing..."]);
    } else if (b === 0x0c) {
      // Ctrl+L simulates screen settling to empty prompt box.
      draw(["header", "────────", "❯", "────────", "  bypass permissions on"]);
    }
  }
});
"#,
    )
    .unwrap();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut prov = CancelFake::telemetry("claude", state.clone());
    prov.ps_script = Some(script);
    let mut c = cancel_cfg();
    c.providers = vec![Arc::new(prov)];
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "claude");
    r.wait("ann running", |r| r.running("ann"));
    append_tele(r.h.layout(), "ann", "session");
    r.wait("brief active", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    append_tele(r.h.layout(), "ann", "stop");
    r.wait("idle", |r| r.state("ann") == Some(AgentState::Idle));

    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "restored text".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    r.wait("prompt delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivering)
        })
    });
    std::thread::sleep(Duration::from_millis(320));
    append_tele(r.h.layout(), "ann", "prompt");
    r.wait("prompt proven", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("restored text")
                    && i.item.state == ItemState::Delivered
            })
        })
    });
    *state.lock().unwrap() = ScreenState::Busy;

    r.h.send(EngineCommand::CancelTurn("ann".into()));
    std::thread::sleep(Duration::from_millis(60));
    *state.lock().unwrap() = ScreenState::Ready;
    r.wait("TurnCancelled with conservative input_warning", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::TurnCancelled { agent, input_warning: Some(w), .. }
                    if agent == "ann" && w.contains("Leftover text")
            )
        })
    });

    // Next prompt must be blocked while screen is Unknown!
    r.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "blocked until empty".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(r.state("ann"), Some(AgentState::Idle));

    // Ctrl+L settles screen to Empty -> delivery proceeds!
    r.h.terminal("ann").unwrap().write_raw(b"\x0c").unwrap();
    r.wait("delivers once Empty observed", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
}
