//! Milestone 2 engine tests: the per-agent message queue (F12), with a plain shell standing in
//! for a CLI (generic adapter) and a scripted-telemetry provider for the proof-of-submit paths.

mod common;
use common::{cfg, project};

use am_core::queue::{ItemState, MoveTo, QueueKind, QueueSource};
use am_core::registry::{AgentState, NewAgent};
use am_engine::{
    DeliveryStatus, EngineCommand, EngineConfig, EngineEvent, EngineHandle, FloorView, QueueView,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

/// A provider whose state comes from scripted telemetry lines ("session", "prompt", "stop").
struct TeleFake;

impl am_engine::Provider for TeleFake {
    fn name(&self) -> &str {
        "tele"
    }
    fn launch(
        &self,
        ctx: &am_engine::provider::LaunchCtx,
    ) -> Result<am_engine::provider::LaunchSpec, am_engine::provider::ProviderError> {
        am_engine::GenericProvider {
            name: "tele".into(),
        }
        .launch(ctx)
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
            "prompt" => Some(Telemetry::Prompt { text: None }),
            "stop" => Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::None,
            }),
            _ => None,
        }
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
}

struct Rig {
    h: EngineHandle,
    rx: UnboundedReceiver<EngineEvent>,
    events: Vec<EngineEvent>,
    project: PathBuf,
}

impl Rig {
    fn open_with(project: &Path, c: EngineConfig) -> Rig {
        let (h, rx) = EngineHandle::open(project, c).unwrap();
        Rig {
            h,
            rx,
            events: vec![],
            project: project.to_path_buf(),
        }
    }
    fn open(project: &Path) -> Rig {
        Self::open_with(project, cfg())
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
    fn errors(&mut self) -> Vec<String> {
        self.drain();
        self.events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Error(m) => Some(m.clone()),
                // A composer refusal (queue full, unknown item) is shown in the composer.
                EngineEvent::Composer(am_engine::api::ComposerEvent::Refused {
                    reason, ..
                }) => Some(reason.clone()),
                _ => None,
            })
            .collect()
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
    fn create(&self, name: &str, provider: &str) {
        self.h.send(EngineCommand::CreateAgent(NewAgent {
            name: name.into(),
            cwd: self.project.clone(),
            provider: provider.into(),
            model: "m".into(),
            role: "tester".into(),
            goal: "test".into(),
            ..Default::default()
        }));
    }
    /// Wait until the agent has no open queue items (its start brief went in) and is idle.
    fn settle(&mut self, id: &str) {
        self.wait("agent running", |r| r.running(id));
        self.wait("queue empty and idle", |r| {
            r.queue(id)
                .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
                && r.state(id) == Some(AgentState::Idle)
        });
    }
    fn open_ids(&mut self, agent: &str) -> Vec<String> {
        self.queue(agent)
            .map(|q| {
                q.items
                    .iter()
                    .filter(|i| i.item.state.is_open())
                    .map(|i| i.item.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    fn send_file(&self, from: &str, name: &str, json: serde_json::Value) {
        let dir = self.h.layout().agent(from).outbox();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), json.to_string()).unwrap();
    }
}

#[test]
fn user_prompt_is_typed_when_idle_and_counted_delivered() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "echo QMARK_ONE".into(),
        prd_id: None,
    });
    r.wait("prompt delivered", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Delivered)
        })
    });
    r.wait("output in the terminal", |r| {
        r.text("ann").matches("QMARK_ONE").count() >= 2
    });
    let q = r.queue("ann").unwrap();
    let it = q
        .items
        .iter()
        .find(|i| i.item.kind == QueueKind::Prompt)
        .unwrap();
    assert_eq!(it.item.source, QueueSource::User);
    assert_eq!(it.item.attempts, 1);
    assert!(it.item.delivered_at.is_some());
    // the queue file was written
    assert!(r.h.layout().agent("ann").queue().exists());
    // the submit is in the event log with its proof
    let log = am_core::eventlog::read_all(r.h.layout()).unwrap();
    assert!(log
        .iter()
        .any(|e| e.kind == am_core::eventlog::EventKind::Submit
            && e.data["outcome"] == "ok"
            && e.agent.as_deref() == Some("ann")));
}

#[test]
fn paused_queue_holds_items_reorder_edit_cancel_then_resume_keeps_order() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    r.h.send(EngineCommand::QueuePause("ann".into()));
    for t in ["echo ZZ_ONE", "echo ZZ_TWO", "echo ZZ_THREE"] {
        r.h.send(EngineCommand::QueueAdd {
            top: false,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
            agent: "ann".into(),
            text: t.into(),
            prd_id: None,
        });
    }
    r.wait("three queued", |r| r.open_ids("ann").len() == 3);
    std::thread::sleep(Duration::from_millis(800));
    assert!(
        !r.text("ann").contains("ZZ_"),
        "a paused queue must type nothing"
    );
    assert!(r.queue("ann").unwrap().paused);
    assert_eq!(
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .unwrap()
            .queue_len,
        3
    );
    let ids = r.open_ids("ann");
    // move the last to the top; edit the middle; cancel the first-added
    r.h.send(EngineCommand::QueueMove {
        agent: "ann".into(),
        item: ids[2].clone(),
        to: MoveTo::Top,
    });
    r.h.send(EngineCommand::QueueEdit {
        attachments: None,
        agent: "ann".into(),
        item: ids[1].clone(),
        text: "echo ZZ_EDITED".into(),
    });
    r.h.send(EngineCommand::QueueCancel {
        agent: "ann".into(),
        item: ids[0].clone(),
    });
    r.wait("order applied", |r| {
        let q = r.queue("ann").unwrap();
        let open: Vec<_> = q
            .items
            .iter()
            .filter(|i| i.item.state.is_open())
            .map(|i| i.item.text.clone().unwrap_or_default())
            .collect();
        open == ["echo ZZ_THREE", "echo ZZ_EDITED"]
    });
    // positions are 1-based among open items
    let q = r.queue("ann").unwrap();
    assert_eq!(q.items[0].position, 1);
    assert_eq!(q.items[1].position, 2);
    // an agent item cannot be edited, an unknown one is refused with a reason
    r.h.send(EngineCommand::QueueEdit {
        attachments: None,
        agent: "ann".into(),
        item: "q-nope".into(),
        text: "x".into(),
    });
    r.wait("error shown", |r| !r.errors().is_empty());

    r.h.send(EngineCommand::QueueResume("ann".into()));
    r.wait("both typed", |r| {
        let t = r.text("ann");
        t.matches("ZZ_THREE").count() >= 2 && t.matches("ZZ_EDITED").count() >= 2
    });
    let t = r.text("ann");
    assert!(
        t.find("ZZ_THREE").unwrap() < t.find("ZZ_EDITED").unwrap(),
        "moved item goes first"
    );
    assert!(
        !t.contains("ZZ_ONE") && !t.contains("ZZ_TWO"),
        "cancelled item is never typed"
    );
}

#[test]
fn agent_messages_in_a_row_become_one_item_and_cancel_files_them() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    r.settle("ann");
    r.settle("bob");
    r.h.send(EngineCommand::QueuePause("ann".into()));
    r.wait("paused", |r| r.queue("ann").is_some_and(|q| q.paused));
    for (i, n) in ["a.json", "b.json"].iter().enumerate() {
        r.send_file(
            "bob",
            n,
            serde_json::json!({"to":"ann","act":"inform","subject":format!("m{i}")}),
        );
    }
    r.wait("one messages item with two ids", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Messages && i.item.message_ids.len() == 2)
        })
    });
    let q = r.queue("ann").unwrap();
    let item = q
        .items
        .iter()
        .find(|i| i.item.kind == QueueKind::Messages)
        .unwrap()
        .item
        .clone();
    assert_eq!(item.source, QueueSource::Agent);
    r.wait("inbox backlog 2", |r| {
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .is_some_and(|a| a.inbox_backlog == 2)
    });
    // the engine's message index knows both, as pending
    let recs = r.h.messages("ann");
    assert_eq!(
        recs.iter()
            .filter(|m| m.status == DeliveryStatus::WakePending)
            .count(),
        2
    );
    // cancel: the files move to inbox/.cancelled and the sender is not told
    r.h.send(EngineCommand::QueueCancel {
        agent: "ann".into(),
        item: item.id.clone(),
    });
    r.wait("messages cancelled", |r| {
        r.h.messages("ann")
            .iter()
            .filter(|m| m.status == DeliveryStatus::Cancelled)
            .count()
            == 2
    });
    let cancelled = r.h.layout().agent("ann").inbox_cancelled();
    assert_eq!(std::fs::read_dir(&cancelled).unwrap().count(), 2);
    assert!(am_core::message::list_inbox(r.h.layout(), "ann")
        .unwrap()
        .is_empty());
    assert_eq!(
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .unwrap()
            .inbox_backlog,
        0
    );
}

#[test]
fn a_message_wakes_through_the_queue_and_is_filed_when_the_turn_ends() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    r.settle("ann");
    r.settle("bob");
    r.send_file(
        "bob",
        "m.json",
        serde_json::json!({"to":"ann","act":"request","subject":"QSUBJ please"}),
    );
    r.wait("wake printed", |r| r.text("ann").contains("QSUBJ please"));
    r.wait("filed as handled", |r| {
        r.h.messages("ann")
            .iter()
            .any(|m| m.status == DeliveryStatus::Handled && m.message.subject == "QSUBJ please")
    });
    assert!(am_core::message::list_inbox(r.h.layout(), "ann")
        .unwrap()
        .is_empty());
}

#[test]
fn queue_survives_an_app_restart_including_the_pause() {
    let p = project();
    {
        let mut r = Rig::open(&p);
        r.create("Ann", "fake");
        r.settle("ann");
        r.h.send(EngineCommand::QueuePause("ann".into()));
        r.h.send(EngineCommand::QueueAdd {
            top: false,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
            agent: "ann".into(),
            text: "echo SURVIVOR".into(),
            prd_id: None,
        });
        r.wait("queued", |r| r.open_ids("ann").len() == 1);
        r.h.send(EngineCommand::Refresh);
        std::thread::sleep(Duration::from_millis(200));
        r.h.shutdown();
    }
    let mut r = Rig::open(&p);
    r.wait("queue restored", |r| {
        r.queue("ann").is_some_and(|q| {
            q.paused
                && q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("echo SURVIVOR")
                        && i.item.state == ItemState::Queued
                })
        })
    });
    // still paused: nothing typed after the restart brief
    r.wait("ann running again", |r| r.running("ann"));
    std::thread::sleep(Duration::from_millis(900));
    assert!(!r.text("ann").contains("SURVIVOR"));
    r.h.send(EngineCommand::QueueResume("ann".into()));
    r.wait("typed after resume", |r| {
        r.text("ann").matches("SURVIVOR").count() >= 2
    });
}

#[test]
fn queue_cap_is_100_and_item_101_is_refused() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    r.h.send(EngineCommand::QueuePause("ann".into()));
    for i in 0..101 {
        r.h.send(EngineCommand::QueueAdd {
            top: false,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
            agent: "ann".into(),
            text: format!("p{i}"),
            prd_id: None,
        });
    }
    r.wait("refusal reported", |r| {
        r.errors().iter().any(|e| e.contains("queue is full"))
    });
    r.wait("100 open items", |r| r.open_ids("ann").len() == 100);
}

#[test]
fn missing_proof_retries_once_then_fails_pauses_and_retry_works() {
    let p = project();
    let mut c = cfg();
    c.providers = vec![std::sync::Arc::new(TeleFake)];
    c.submit_timeout = Duration::from_millis(700);
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "tele");
    r.wait("ann running", |r| r.running("ann"));
    let tele = r.h.layout().agent("ann").telemetry_events();
    std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
    let append = |line: &str| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&tele)
            .unwrap();
        writeln!(f, "{line}").unwrap();
    };
    append("session");
    // The start brief is typed but the hook never reports it: one retry, then it fails.
    r.wait("brief item failed and queue paused", |r| {
        r.queue("ann").is_some_and(|q| {
            q.paused
                && q.items
                    .iter()
                    .any(|i| i.item.kind == QueueKind::Brief && i.item.state == ItemState::Failed)
        })
    });
    let q = r.queue("ann").unwrap();
    let failed = q
        .items
        .iter()
        .find(|i| i.item.state == ItemState::Failed)
        .unwrap();
    assert!(failed
        .item
        .error
        .as_deref()
        .unwrap()
        .contains("no proof the prompt was submitted"));
    assert!(q.pause_reason.is_some());
    assert!(r.errors().iter().any(|e| e.contains("no proof")));
    let log = am_core::eventlog::read_all(r.h.layout()).unwrap();
    assert!(log
        .iter()
        .any(|e| e.kind == am_core::eventlog::EventKind::Submit && e.data["outcome"] == "failed"));

    // A user prompt added now waits behind the failed item.
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "echo BEHIND".into(),
        prd_id: None,
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(!r.text("ann").contains("BEHIND"));

    // Retry: this time the hook reports the prompt, so the brief is proven.
    let id = failed.item.id.clone();
    r.h.send(EngineCommand::QueueRetry {
        agent: "ann".into(),
        item: id.clone(),
    });
    r.wait("retried item typed again", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.id == id && i.item.state == ItemState::Delivering)
        })
    });
    append("prompt");
    r.wait("brief delivered", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.id == id && i.item.state == ItemState::Delivered)
        })
    });
    append("stop");
    r.wait("the user prompt follows once the turn ended", |r| {
        r.text("ann").contains("BEHIND")
    });
}

#[test]
fn nothing_is_typed_while_the_agent_is_busy() {
    let p = project();
    let mut c = cfg();
    c.providers = vec![std::sync::Arc::new(TeleFake)];
    c.submit_timeout = Duration::from_secs(30);
    let mut r = Rig::open_with(&p, c);
    r.create("Ann", "tele");
    r.wait("ann running", |r| r.running("ann"));
    let tele = r.h.layout().agent("ann").telemetry_events();
    std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
    let append = |line: &str| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&tele)
            .unwrap();
        writeln!(f, "{line}").unwrap();
    };
    append("session");
    r.wait("brief typed", |r| {
        r.state("ann") == Some(AgentState::Active)
    });
    append("prompt");
    // The brief's turn is running (no stop yet): a user prompt must wait.
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        agent: "ann".into(),
        text: "echo HELD_BACK".into(),
        prd_id: None,
    });
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!r.text("ann").contains("HELD_BACK"), "typed while busy");
    assert_eq!(r.open_ids("ann").len(), 1);
    append("stop");
    r.wait("typed after the turn ends", |r| {
        r.text("ann").contains("HELD_BACK")
    });
}
