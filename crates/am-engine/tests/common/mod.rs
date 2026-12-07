//! Shared test rig for the milestone 5 engine tests (plain shell standing in for a CLI).
#![allow(dead_code)]

use am_core::registry::{AgentState, NewAgent};
use am_engine::{EngineCommand, EngineConfig, EngineEvent, EngineHandle, FloorView, QueueView};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

static N: AtomicU64 = AtomicU64::new(0);

pub fn tmp(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-q-{}-{}-{label}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

pub fn shell_cmd() -> &'static str {
    if cfg!(windows) {
        "cmd.exe"
    } else {
        "sh -i"
    }
}

pub fn cfg() -> EngineConfig {
    EngineConfig {
        tick: Duration::from_millis(30),
        scan_every: 2,
        quiet: Duration::from_millis(700),
        typing_guard: Duration::from_millis(0),
        note_wake_after: Duration::from_secs(3600),
        // Never the real ~/.claude.json: a "claude"-named provider would mark folders trusted there.
        claude_config_path: Some(tmp("claude-json-default").join(".claude.json")),
        ..EngineConfig::default()
    }
}

pub fn project() -> PathBuf {
    let p = tmp("proj");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": shell_cmd(), "tele": shell_cmd() }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    p
}

pub struct Rig {
    pub h: EngineHandle,
    pub rx: UnboundedReceiver<EngineEvent>,
    pub events: Vec<EngineEvent>,
    pub project: PathBuf,
}

impl Rig {
    pub fn open_with(project: &Path, c: EngineConfig) -> Rig {
        let (h, rx) = EngineHandle::open(project, c).unwrap();
        Rig {
            h,
            rx,
            events: vec![],
            project: project.to_path_buf(),
        }
    }
    pub fn open(project: &Path) -> Rig {
        Self::open_with(project, cfg())
    }
    pub fn drain(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            self.events.push(e);
        }
    }
    pub fn view(&mut self) -> FloorView {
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
    pub fn queue(&mut self, agent: &str) -> Option<QueueView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Queue(q) if q.agent == agent => Some(q.clone()),
            _ => None,
        })
    }
    pub fn errors(&mut self) -> Vec<String> {
        self.drain();
        self.events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Error(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }
    pub fn wait(&mut self, what: &str, f: impl Fn(&mut Rig) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(25) {
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("timed out waiting for: {what}");
    }
    pub fn running(&mut self, id: &str) -> bool {
        self.view()
            .agents
            .iter()
            .any(|a| a.record.id == id && a.running)
    }
    pub fn state(&mut self, id: &str) -> Option<AgentState> {
        self.view()
            .agents
            .iter()
            .find(|a| a.record.id == id)
            .map(|a| a.state)
    }
    pub fn text(&self, id: &str) -> String {
        self.h
            .terminal(id)
            .map(|t| t.full_text().replace(char::from(10), ""))
            .unwrap_or_default()
    }
    pub fn create(&self, name: &str, provider: &str) {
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
    pub fn settle(&mut self, id: &str) {
        self.wait("agent running", |r| r.running(id));
        self.wait("queue empty and idle", |r| {
            r.queue(id)
                .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
                && r.state(id) == Some(AgentState::Idle)
        });
    }
    pub fn open_ids(&mut self, agent: &str) -> Vec<String> {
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
    pub fn send_file(&self, from: &str, name: &str, json: serde_json::Value) {
        let dir = self.h.layout().agent(from).outbox();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), json.to_string()).unwrap();
    }
}

/// Wait for a `Fault` with this code and return it.
pub fn fault_with(r: &mut Rig, code: &str) -> am_engine::ErrorView {
    r.wait(&format!("fault {code}"), |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Fault(f) if f.code == code))
    });
    r.events
        .iter()
        .find_map(|e| match e {
            EngineEvent::Fault(f) if f.code == code => Some(f.clone()),
            _ => None,
        })
        .unwrap()
}
