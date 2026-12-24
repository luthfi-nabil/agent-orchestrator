//! M16 non-blocking failed queue flow tests (AC-8, AC-9).

mod common;

use am_core::queue::{Delivery, ItemState, PauseKind};
use am_core::registry::{AgentState, NewAgent};
use am_engine::provider::{LaunchCtx, LaunchSpec, ProviderError, Telemetry};
use am_engine::{Engine, EngineCommand, EngineConfig, EngineEvent, FloorEvent, QueueView};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct TeleStrict;

impl am_engine::Provider for TeleStrict {
    fn name(&self) -> &str {
        "tele-strict"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        am_engine::GenericProvider {
            name: "tele-strict".into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        match v["ev"].as_str()? {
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

fn append_tele(project: &Path, agent: &str, ev: &str) {
    let p = am_core::FloorLayout::new(project)
        .agent(agent)
        .telemetry_events();
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
        .unwrap();
    writeln!(f, "{}", json!({ "ev": ev })).unwrap();
}

struct MultiRig {
    engine: Engine,
    floor: String,
    project: PathBuf,
    rx: tokio::sync::mpsc::UnboundedReceiver<EngineEvent>,
    events: Vec<EngineEvent>,
}

impl MultiRig {
    fn open(app_json: PathBuf, project: PathBuf) -> Self {
        let cfg = EngineConfig {
            tick: Duration::from_millis(25),
            scan_every: 2,
            submit_timeout: Duration::from_millis(220),
            telemetry_fallback: Duration::from_secs(60),
            typing_guard: Duration::from_millis(0),
            providers: vec![Arc::new(TeleStrict)],
            poll_limits: false,
            trust_folders: false,
            claude_config_path: Some(common::tmp("claude-cfg").join(".claude.json")),
            ..EngineConfig::default()
        };
        let (engine, mut frx) = Engine::start_with_state(cfg, app_json).unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            while let Some(FloorEvent { event, .. }) = frx.blocking_recv() {
                if tx.send(event).is_err() {
                    break;
                }
            }
        });
        let floor = engine.open_folder(&project).unwrap();
        Self {
            engine,
            floor,
            project,
            rx,
            events: Vec::new(),
        }
    }

    fn drain(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            self.events.push(e);
        }
    }

    fn queue(&mut self, agent: &str) -> Option<QueueView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Queue(q) if q.agent == agent => Some(q.clone()),
            _ => None,
        })
    }

    fn agent_view(&mut self, agent: &str) -> Option<am_engine::AgentView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Floor(f) => f.agents.iter().find(|a| a.record.id == agent).cloned(),
            _ => None,
        })
    }

    fn wait(&mut self, what: &str, f: impl Fn(&mut Self) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("timed out waiting for: {what}");
    }
}

fn tele_project() -> PathBuf {
    let p = common::tmp("m16-proj");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = json!({
        "leadProvider": "tele-strict",
        "leadModel": "m",
        "defaultProvider": "tele-strict",
        "defaultTempModel": "m",
        "providerCommands": { "tele-strict": common::shell_cmd() }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    p
}

fn settle_tele(r: &mut MultiRig, id: &str) {
    r.wait("running", |r| r.agent_view(id).is_some_and(|a| a.running));
    append_tele(&r.project, id, "session");
    r.wait("brief delivering", |r| {
        r.queue(id).is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.state == ItemState::Delivering || i.item.state == ItemState::Delivered
            })
        })
    });
    append_tele(&r.project, id, "prompt");
    append_tele(&r.project, id, "stop");
    r.wait("settled idle", |r| {
        r.agent_view(id)
            .is_some_and(|a| a.state == AgentState::Idle)
            && r.queue(id)
                .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
    });
}

#[test]
fn nonblocking_failed_queue_setting_controls_pause_bypass_resume_and_retry() {
    let app_dir = common::tmp("m16-app");
    let app_json = app_dir.join("app.json");
    let project = tele_project();
    let mut r = MultiRig::open(app_json, project.clone());
    settle_tele(&mut r, "lead");

    r.engine.send(
        &r.floor,
        EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: project.clone(),
            provider: "tele-strict".into(),
            model: "m".into(),
            role: "worker".into(),
            goal: "test".into(),
            ..Default::default()
        }),
    );
    settle_tele(&mut r, "ann");

    // 1. Default blocking mode (queueContinueOnFailure = false):
    // Add two prompts; do NOT send `prompt` hook for item 1 -> item 1 fails and pauses queue.
    for text in ["echo ITEM_ONE", "echo ITEM_TWO"] {
        r.engine.send(
            &r.floor,
            EngineCommand::QueueAdd {
                agent: "ann".into(),
                text: text.into(),
                attachments: vec![],
                delivery: Delivery::Idle,
                top: false,
                prd_id: None,
            },
        );
    }
    r.wait("item 1 fails and sets DeliveryFailed pause", |r| {
        r.queue("ann").is_some_and(|q| {
            q.pause_reasons
                .iter()
                .any(|p| p.reason == PauseKind::DeliveryFailed)
                && q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("echo ITEM_ONE")
                        && i.item.state == ItemState::Failed
                })
        })
    });
    // The Floor snapshot is a separate event from the Queue one: wait for it, do not read it once.
    r.wait("floor snapshot shows 1 failed", |r| {
        r.agent_view("ann").is_some_and(|a| a.queue_failed == 1)
    });

    // 2. Toggle queueContinueOnFailure ON: clears DeliveryFailed immediately and delivers ITEM_TWO!
    r.engine.set_queue_continue_on_failure(true);
    r.wait("ITEM_TWO starts delivering past Failed ITEM_ONE", |r| {
        r.queue("ann").is_some_and(|q| {
            !q.paused
                && q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("echo ITEM_TWO")
                        && i.item.state == ItemState::Delivering
                })
        })
    });
    append_tele(&project, "ann", "prompt");
    append_tele(&project, "ann", "stop");
    r.wait("ITEM_TWO delivered while ITEM_ONE stays Failed", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("echo ITEM_TWO")
                    && i.item.state == ItemState::Delivered
            }) && q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("echo ITEM_ONE") && i.item.state == ItemState::Failed
            })
        })
    });

    // 3. Manual Pause (PauseKind::User) + Resume in non-blocking mode must NOT auto-retry ITEM_ONE.
    r.engine
        .send(&r.floor, EngineCommand::QueuePause("ann".into()));
    r.wait("user pause active", |r| {
        r.queue("ann")
            .is_some_and(|q| q.pause_reasons.iter().any(|p| p.reason == PauseKind::User))
    });
    r.engine
        .send(&r.floor, EngineCommand::QueueResume("ann".into()));
    r.wait("user pause cleared", |r| {
        r.queue("ann").is_some_and(|q| !q.paused)
    });
    std::thread::sleep(Duration::from_millis(120));
    let q_after_resume = r.queue("ann").unwrap();
    assert_eq!(
        q_after_resume
            .items
            .iter()
            .find(|i| i.item.text.as_deref() == Some("echo ITEM_ONE"))
            .unwrap()
            .item
            .state,
        ItemState::Failed,
        "QueueResume on User pause in non-blocking mode must not auto-retry Failed items"
    );

    // 4. Fail a new item (ITEM_THREE) in non-blocking mode and verify ITEM_FOUR delivers without pause.
    for text in ["echo ITEM_THREE", "echo ITEM_FOUR"] {
        r.engine.send(
            &r.floor,
            EngineCommand::QueueAdd {
                agent: "ann".into(),
                text: text.into(),
                attachments: vec![],
                delivery: Delivery::Idle,
                top: false,
                prd_id: None,
            },
        );
    }
    r.wait(
        "ITEM_THREE fails without pausing and ITEM_FOUR starts delivering",
        |r| {
            r.queue("ann").is_some_and(|q| {
                !q.paused
                    && q.items.iter().any(|i| {
                        i.item.text.as_deref() == Some("echo ITEM_THREE")
                            && i.item.state == ItemState::Failed
                    })
                    && q.items.iter().any(|i| {
                        i.item.text.as_deref() == Some("echo ITEM_FOUR")
                            && i.item.state == ItemState::Delivering
                    })
            })
        },
    );
    append_tele(&project, "ann", "prompt");
    append_tele(&project, "ann", "stop");
    r.wait("ITEM_FOUR delivered", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("echo ITEM_FOUR")
                    && i.item.state == ItemState::Delivered
            })
        })
    });
    // The Floor snapshot is a separate event from the Queue one: wait for it, do not read it once.
    r.wait("floor snapshot shows 2 failed", |r| {
        r.agent_view("ann").is_some_and(|a| a.queue_failed == 2)
    });

    // 5. Explicit Retry on ITEM_ONE re-enqueues and delivers it while preserving any User pause if set.
    let item1_id = r
        .queue("ann")
        .unwrap()
        .items
        .iter()
        .find(|i| i.item.text.as_deref() == Some("echo ITEM_ONE"))
        .unwrap()
        .item
        .id
        .clone();
    r.engine.send(
        &r.floor,
        EngineCommand::QueueRetry {
            agent: "ann".into(),
            item: item1_id.clone(),
        },
    );
    r.wait("ITEM_ONE retried and delivering", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.id == item1_id && i.item.state == ItemState::Delivering)
        })
    });
    append_tele(&project, "ann", "prompt");
    append_tele(&project, "ann", "stop");
    r.wait("ITEM_ONE delivered after retry", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.id == item1_id && i.item.state == ItemState::Delivered)
        })
    });
    // The Floor snapshot is a separate event from the Queue one: wait for it, do not read it once.
    r.wait("floor snapshot shows 1 failed", |r| {
        r.agent_view("ann").is_some_and(|a| a.queue_failed == 1)
    });

    r.engine.shutdown();
}
