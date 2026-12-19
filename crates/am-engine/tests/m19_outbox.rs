//! M19: tolerant outbox JSON and bounce notifications for failed outbox messages.

mod common;
use common::{cfg, project};

use am_core::message;
use am_core::registry::NewAgent;
use am_engine::{EngineCommand, EngineHandle};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Rig {
    h: EngineHandle,
    _rx: tokio::sync::mpsc::UnboundedReceiver<am_engine::EngineEvent>,
    project: PathBuf,
}

impl Rig {
    fn open(p: &Path) -> Rig {
        let (h, rx) = EngineHandle::open(p, cfg()).unwrap();
        Rig {
            h,
            _rx: rx,
            project: p.to_path_buf(),
        }
    }
    fn dir(&self, id: &str) -> PathBuf {
        self.project.join(".agentmonitor").join("agents").join(id)
    }
    fn write(&self, from: &str, name: &str, text: &str) {
        let d = self.dir(from).join("outbox");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(name), text).unwrap();
    }
    fn wait(&self, what: &str, f: impl Fn(&Rig) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(25) {
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for: {what}");
    }
    fn create(&self, name: &str) {
        self.h.send(EngineCommand::CreateAgent(NewAgent {
            name: name.into(),
            cwd: self.project.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "tester".into(),
            goal: "test".into(),
            ..Default::default()
        }));
    }
    fn all_inbox(&self, id: &str) -> Vec<am_core::Message> {
        let l = self.h.layout();
        let mut v = message::list_inbox(l, id).unwrap_or_default();
        v.extend(message::list_inbox_done(l, id).unwrap_or_default());
        v
    }
    fn bounces(&self, id: &str) -> Vec<am_core::Message> {
        self.all_inbox(id)
            .into_iter()
            .filter(|m| m.subject.starts_with("Outbox message failed"))
            .collect()
    }
}

#[test]
fn unescaped_windows_path_is_delivered() {
    let p = project();
    let r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.h.layout().agent("ann").dir().is_dir());
    r.write(
        "lead",
        "win.json",
        r#"{"to":"ann","act":"inform","subject":"paths","body":"C:\msys64\mingw64\bin and D:\Koding\AgentMonitor\app\target-m18-be"}"#,
    );
    r.wait("delivered", |r| {
        r.all_inbox("ann").iter().any(|m| {
            m.body == r"C:\msys64\mingw64\bin and D:\Koding\AgentMonitor\app\target-m18-be"
        })
    });
    assert!(r.bounces("lead").is_empty());
}

#[test]
fn failed_outbox_files_bounce_to_the_sender() {
    let p = project();
    let r = Rig::open(&p);
    r.write("lead", "bad.json", "not json at all");
    r.write(
        "lead",
        "ghost.json",
        r#"{"to":"nobody","act":"inform","subject":"s","body":"b"}"#,
    );
    r.wait("bounces", |r| r.bounces("lead").len() >= 2);
    let b = r.bounces("lead");
    assert!(b.iter().all(|m| m.from == "agent-monitor"));
    assert!(b.iter().any(|m| m.subject.contains("ghost.json")
        && m.body.contains("unknown recipient")
        && m.body.contains("Fix the reported problem")));
    assert!(b.iter().any(|m| m.subject.contains("bad.json")
        && m.body.contains("bad message JSON")
        && m.body.contains("escape backslashes")));
    let f = r.dir("lead").join("outbox/.failed");
    assert!(f.join("bad.json").exists() && f.join("ghost.json").exists());
}

#[test]
fn no_bounce_for_archived_sender_or_to_app() {
    let p = project();
    let r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.h.layout().agent("ann").dir().is_dir());
    r.h.send(EngineCommand::ArchiveAgent("ann".into()));
    r.wait("archived", |r| {
        am_core::registry::Registry::load(r.h.layout())
            .ok()
            .and_then(|g| g.get("ann").map(|a| a.archived))
            .unwrap_or(false)
    });
    // an unknown sender folder is never scanned, and an archived agent gets no bounce
    r.write("ann", "x.json", r#"{"to":"nobody","subject":"s"}"#);
    r.write("lead", "bad.json", "{");
    r.wait("lead bounce", |r| !r.bounces("lead").is_empty());
    std::thread::sleep(Duration::from_millis(1500));
    assert!(r.bounces("ann").is_empty());
    // the bounce itself is from the app and never bounced again
    assert!(r.bounces("agent-monitor").is_empty());
}

#[test]
fn hop_limit_bounce_tells_the_sender_to_start_a_new_message() {
    let p = project();
    let r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.h.layout().agent("ann").dir().is_dir());
    let draft =
        message::MessageDraft::parse(r#"{"to":"lead","act":"inform","subject":"deep","body":"b"}"#)
            .unwrap();
    let mut m = message::stamp(&draft, "ann", "lead", 8);
    message::write_inbox(r.h.layout(), &mut m).unwrap();
    r.write(
        "lead",
        "reply.json",
        &format!(
            r#"{{"to":"ann","act":"inform","subject":"re","body":"b","in_reply_to":"{}"}}"#,
            m.id
        ),
    );
    r.wait("hop bounce", |r| {
        r.bounces("lead")
            .iter()
            .any(|b| b.subject.contains("reply.json"))
    });
    let b = r
        .bounces("lead")
        .into_iter()
        .find(|b| b.subject.contains("reply.json"))
        .unwrap();
    assert!(b.body.contains("hop limit"));
    assert!(b.body.contains("without `in_reply_to`"));
    assert!(!b.body.contains("escape backslashes"));
}
