//! Milestone 4 review fixes (AMN-20): the clear flow for a busy, stopped and full-queue agent,
//! the stage events, and the reset going ahead of work that arrives during the summary.
//! A shell stands in for the CLI; scripted telemetry lines play the hooks.

mod common;
use common::{shell_cmd, tmp};

use am_core::queue::{ItemState, QueueKind};
use am_core::registry::{AgentState, NewAgent};
use am_engine::{
    ClearStage, EngineCommand, EngineConfig, EngineEvent, EngineHandle, FloorView, QueueView,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

fn exit_cmd() -> &'static str {
    if cfg!(windows) {
        "cmd.exe /c exit 0"
    } else {
        "sh -c true"
    }
}

/// A CLI with hooks and an injectable `/clear`: telemetry lines "session", "clear" (a session
/// start with source `clear`), "prompt", "stop".
struct ClearFake;

impl am_engine::Provider for ClearFake {
    fn name(&self) -> &str {
        "clr"
    }
    fn launch(
        &self,
        ctx: &am_engine::provider::LaunchCtx,
    ) -> Result<am_engine::provider::LaunchSpec, am_engine::provider::ProviderError> {
        am_engine::GenericProvider { name: "clr".into() }.launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<am_engine::provider::Telemetry> {
        use am_engine::provider::Telemetry;
        match line.trim() {
            "session" => Some(Telemetry::Session {
                source: "startup".into(),
                model: None,
                session_id: None,
            }),
            "clear" => Some(Telemetry::Session {
                source: "clear".into(),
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
        Some("/clear")
    }
}

fn clear_project(timeout_cmd_dead: bool) -> PathBuf {
    let p = tmp("proj");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let clr = if timeout_cmd_dead {
        exit_cmd()
    } else {
        shell_cmd()
    };
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": shell_cmd(), "clr": clr }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    p
}

struct Rig {
    h: EngineHandle,
    rx: UnboundedReceiver<EngineEvent>,
    events: Vec<EngineEvent>,
    project: PathBuf,
}

impl Rig {
    fn open(project: &Path, summary_timeout: Duration) -> Rig {
        let c = EngineConfig {
            tick: Duration::from_millis(30),
            scan_every: 2,
            quiet: Duration::from_millis(700),
            typing_guard: Duration::from_millis(0),
            note_wake_after: Duration::from_secs(3600),
            clear_summary_timeout: summary_timeout,
            memory_check_every: Duration::from_secs(3600),
            providers: vec![std::sync::Arc::new(ClearFake)],
            ..EngineConfig::default()
        };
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
    fn wait(&mut self, what: &str, f: impl Fn(&mut Rig) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(25) {
            self.drain();
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("timed out waiting for: {what}");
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
    fn queue(&mut self) -> Option<QueueView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Queue(q) if q.agent == "ann" => Some(q.clone()),
            _ => None,
        })
    }
    fn state(&mut self) -> Option<AgentState> {
        self.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .map(|a| a.state)
    }
    fn running(&mut self) -> bool {
        self.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.running)
    }
    fn stages(&self) -> Vec<(ClearStage, Option<String>)> {
        self.events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Clear(c) if c.agent == "ann" => Some((c.stage, c.result.clone())),
                _ => None,
            })
            .collect()
    }
    fn errors(&self) -> Vec<String> {
        self.events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Error(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }
    fn create(&self) {
        self.h.send(EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: self.project.clone(),
            provider: "clr".into(),
            model: "m".into(),
            role: "tester".into(),
            goal: "test".into(),
            ..Default::default()
        }));
    }
    fn tele(&self, line: &str) {
        use std::io::Write;
        let p = self.h.layout().agent("ann").telemetry_events();
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .unwrap();
        writeln!(f, "{line}").unwrap();
    }
    /// Start the agent and run its start brief through one finished turn.
    fn settle(&mut self) {
        self.create();
        self.wait("running", |r| r.running());
        self.tele("session");
        self.wait("boot typed", |r| r.state() == Some(AgentState::Active));
        self.tele("prompt");
        self.tele("stop");
        self.wait("idle", |r| {
            r.state() == Some(AgentState::Idle)
                && r.queue()
                    .is_none_or(|q| q.items.iter().all(|i| !i.item.state.is_open()))
        });
    }
    fn open_kinds(&mut self) -> Vec<(QueueKind, ItemState)> {
        self.queue()
            .map(|q| {
                q.items
                    .iter()
                    .filter(|i| i.item.state.is_open())
                    .map(|i| (i.item.kind, i.item.state))
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn handoff(r: &Rig) -> String {
    std::fs::read_to_string(r.h.layout().agent("ann").handoff()).unwrap_or_default()
}

/// M4-R1: a busy agent is not given up on while its summary prompt waits in the queue.
#[test]
fn busy_agent_still_gets_its_summary_turn_after_the_timeout_would_have_passed() {
    let p = clear_project(false);
    let mut r = Rig::open(&p, Duration::from_millis(1500));
    r.settle();
    r.tele("prompt"); // a long turn is running
    r.wait("busy", |r| r.state() == Some(AgentState::Active));
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    // longer than the timeout: the old code gave up here and threw the summary away
    std::thread::sleep(Duration::from_millis(2600));
    r.drain();
    assert!(
        r.open_kinds()
            .iter()
            .any(|(k, s)| *k == QueueKind::Prompt && *s == ItemState::Queued),
        "summary prompt must still be waiting: {:?}",
        r.open_kinds()
    );
    assert!(
        !r.stages().iter().any(|(s, _)| *s == ClearStage::Reset),
        "no reset yet: {:?}",
        r.stages()
    );
    // the turn ends; the summary prompt is typed; the hook proves it; its turn ends
    r.tele("stop");
    r.wait("summary typed", |r| {
        r.open_kinds()
            .iter()
            .any(|(k, s)| *k == QueueKind::Prompt && *s == ItemState::Delivering)
    });
    r.tele("prompt");
    r.tele("stop");
    r.wait("reset stage", |r| {
        r.stages().iter().any(|(s, _)| *s == ClearStage::Reset)
    });
    let st = r.stages();
    assert_eq!(st[0].0, ClearStage::Summary);
    let reset = st.iter().find(|(s, _)| *s == ClearStage::Reset).unwrap();
    assert_eq!(reset.1.as_deref(), Some("summary saved"), "{st:?}");
}

/// M4-R4 and M4-R3: work queued during the summary waits behind the reset; stages are reported
/// to the end.
#[test]
fn reset_goes_ahead_of_work_that_arrived_during_the_summary_and_stages_are_reported() {
    let p = clear_project(false);
    let mut r = Rig::open(&p, Duration::from_secs(20));
    r.settle();
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    r.wait("summary typed", |r| {
        r.open_kinds()
            .iter()
            .any(|(k, s)| *k == QueueKind::Prompt && *s == ItemState::Delivering)
    });
    r.tele("prompt");
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "later work".into(),
        prd_id: None,
    });
    r.wait("later work queued", |r| {
        r.queue().is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.text.as_deref() == Some("later work") && i.item.state.is_open())
        })
    });
    r.tele("stop"); // the summary turn is over
    r.wait("clear queued", |r| {
        r.queue().is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Clear && i.item.state.is_open())
        })
    });
    let q = r.queue().unwrap();
    let open: Vec<_> = q.items.iter().filter(|i| i.item.state.is_open()).collect();
    let clear_at = open
        .iter()
        .position(|i| i.item.kind == QueueKind::Clear)
        .unwrap();
    let work_at = open
        .iter()
        .position(|i| i.item.text.as_deref() == Some("later work"))
        .unwrap();
    assert!(clear_at < work_at, "clear must go first: {open:?}");
    // the reset is confirmed by the hook; then the brief; then done
    r.wait("clear typed", |r| {
        r.open_kinds()
            .iter()
            .any(|(k, s)| *k == QueueKind::Clear && *s == ItemState::Delivering)
    });
    r.tele("clear");
    r.wait("brief stage", |r| {
        r.stages().iter().any(|(s, _)| *s == ClearStage::Brief)
    });
    r.wait("brief typed", |r| {
        r.open_kinds()
            .iter()
            .any(|(k, s)| *k == QueueKind::Brief && *s == ItemState::Delivering)
    });
    r.tele("prompt");
    r.tele("stop");
    r.wait("done stage", |r| {
        r.stages().iter().any(|(s, _)| *s == ClearStage::Done)
    });
    let order: Vec<ClearStage> = r.stages().into_iter().map(|(s, _)| s).collect();
    let pos = |s: ClearStage| order.iter().position(|x| *x == s).unwrap();
    assert!(pos(ClearStage::Summary) < pos(ClearStage::Reset));
    assert!(pos(ClearStage::Reset) < pos(ClearStage::Brief));
    assert!(pos(ClearStage::Brief) < pos(ClearStage::Done));
}

/// M4-R2 case 2: a full queue does not skip the summary or the reset.
#[test]
fn full_queue_still_gets_the_summary_prompt_and_the_reset() {
    let p = clear_project(false);
    let mut r = Rig::open(&p, Duration::from_secs(20));
    r.settle();
    r.tele("prompt"); // busy, so the queue keeps what is added
    r.wait("busy", |r| r.state() == Some(AgentState::Active));
    for i in 0..am_core::queue::QUEUE_CAP {
        r.h.send(EngineCommand::QueueAdd {
            top: false,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
            agent: "ann".into(),
            text: format!("filler {i}"),
            prd_id: None,
        });
    }
    r.wait("queue full", |r| {
        r.queue().is_some_and(|q| {
            q.items.iter().filter(|i| i.item.state.is_open()).count() >= am_core::queue::QUEUE_CAP
        })
    });
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    r.wait("summary prompt added past the cap", |r| {
        r.queue().is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item
                    .text
                    .as_deref()
                    .is_some_and(|t| t.contains("about to be cleared"))
                    && i.item.state.is_open()
            })
        })
    });
    assert!(
        r.stages().iter().any(|(s, _)| *s == ClearStage::Summary),
        "{:?}",
        r.stages()
    );
    assert!(
        !r.errors().iter().any(|e| e.contains("full")),
        "{:?}",
        r.errors()
    );
}

/// M4-R2 case 1: a stopped agent is not "cleared" by a queue item that is dropped at the next
/// start; its saved session is forgotten so the next start is fresh.
#[test]
fn stopped_agent_forgets_its_saved_session_and_queues_no_reset() {
    let p = clear_project(true);
    let mut r = Rig::open(&p, Duration::from_secs(20));
    r.create();
    r.wait("agent exists", |r| {
        r.view().agents.iter().any(|a| a.record.id == "ann")
    });
    r.wait("process gone", |r| !r.running());
    let sid = r.h.layout().agent("ann").telemetry().join("session-id");
    std::fs::create_dir_all(sid.parent().unwrap()).unwrap();
    std::fs::write(&sid, "old-session").unwrap();
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    r.wait("done stage", |r| {
        r.stages().iter().any(|(s, _)| *s == ClearStage::Done)
    });
    assert!(!sid.exists(), "saved session must be deleted");
    assert!(
        !r.open_kinds().iter().any(|(k, _)| *k == QueueKind::Clear),
        "{:?}",
        r.open_kinds()
    );
    assert!(handoff(&r).contains("## context-clear |"));
}

/// M4-R2 case 3: with the queue paused the stamp says "clear requested" and the reset is queued
/// (it waits for the resume).
#[test]
fn paused_queue_stamp_says_requested_and_the_reset_is_queued_first() {
    let p = clear_project(false);
    let mut r = Rig::open(&p, Duration::from_secs(20));
    r.settle();
    r.h.send(EngineCommand::QueuePause("ann".into()));
    std::thread::sleep(Duration::from_millis(300));
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "waiting".into(),
        prd_id: None,
    });
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    r.wait("reset stage", |r| {
        r.stages().iter().any(|(s, _)| *s == ClearStage::Reset)
    });
    assert!(
        handoff(&r).contains("context clear requested"),
        "{}",
        handoff(&r)
    );
    r.wait("clear item queued", |r| {
        r.open_kinds()
            .first()
            .is_some_and(|(k, _)| *k == QueueKind::Clear)
    });
}
