//! M27.5 (board drag and drop): `BoardDrop` moves a card only when it is still in the `from` column.

mod common;

use am_core::board::{Board, Status};
use am_engine::{BoardView, EngineCommand, EngineConfig, EngineEvent, EngineHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

static N: AtomicU64 = AtomicU64::new(0);

fn board_project() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-board-x-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let shell = if cfg!(windows) { "cmd.exe" } else { "sh -i" };
    let settings = serde_json::json!({
        "keyPrefix": "AMN", "leadProvider": "fake", "leadModel": "m",
        "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": shell }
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
    fn open(project: &Path) -> Rig {
        let cfg = EngineConfig {
            tick: Duration::from_millis(30),
            scan_every: 2,
            quiet: Duration::from_millis(700),
            typing_guard: Duration::from_millis(0),
            ..EngineConfig::default()
        };
        let (h, rx) = EngineHandle::open(project, cfg).unwrap();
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
    fn board(&mut self) -> Option<BoardView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Board(b) => Some((**b).clone()),
            _ => None,
        })
    }
    fn floor(&self) -> PathBuf {
        self.project.join(".agentmonitor")
    }
    fn write_tasks(&self, json: serde_json::Value) {
        std::fs::write(self.floor().join("tasks.json"), json.to_string()).unwrap();
    }
}

fn card_on_disk(r: &Rig, key: &str) -> am_core::board::Card {
    Board::load(r.h.layout())
        .unwrap()
        .card(key)
        .cloned()
        .unwrap()
}

fn saw_notice(r: &mut Rig, needle: &str) -> bool {
    r.drain();
    r.events.iter().any(|e| match e {
        EngineEvent::Fault(v) => v.text.contains(needle),
        EngineEvent::Error(m) => m.contains(needle),
        _ => false,
    })
}

fn open_with(cards: serde_json::Value) -> Rig {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({ "tasks": cards }));
    r.wait("cards seen", |r| {
        r.board().is_some_and(|b| !b.cards.is_empty())
    });
    r
}

/// A5.1 and A5.5: a drop moves the card; the assignee stays also on done.
#[test]
fn a5_1_a_drop_moves_the_card_and_keeps_the_assignee_on_done() {
    let mut r = open_with(serde_json::json!([
        {"id":"AMN-1","title":"x","status":"todo","assignee":"ann"}]));
    r.h.send(EngineCommand::BoardDrop {
        card: "AMN-1".into(),
        from: Status::Todo,
        to: Status::Doing,
    });
    r.wait("moved", |r| {
        r.board()
            .is_some_and(|b| b.cards[0].status == Status::Doing)
    });
    r.h.send(EngineCommand::BoardDrop {
        card: "AMN-1".into(),
        from: Status::Doing,
        to: Status::Done,
    });
    r.wait("done", |r| {
        r.board().is_some_and(|b| b.cards[0].status == Status::Done)
    });
    let c = card_on_disk(&r, "AMN-1");
    assert_eq!(c.status, Status::Done);
    assert_eq!(c.assignee.as_deref(), Some("ann"));
}

/// A5.3: the card was changed from outside during the drag: refused, the outside value stays.
#[test]
fn a5_3_a_card_moved_elsewhere_refuses_the_drop_and_keeps_the_outside_value() {
    let mut r = open_with(serde_json::json!([
        {"id":"AMN-12","title":"x","status":"todo"}]));
    // an agent moves the card to doing while the user drags it from todo
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-12","title":"x","status":"doing"}]}));
    r.h.send(EngineCommand::BoardDrop {
        card: "AMN-12".into(),
        from: Status::Todo,
        to: Status::Done,
    });
    r.wait("refused", |r| {
        saw_notice(r, "AMN-12 moved to doing elsewhere. Not moved.")
    });
    assert_eq!(card_on_disk(&r, "AMN-12").status, Status::Doing);
}

#[test]
fn a5_3_a_card_that_no_longer_exists_refuses_the_drop() {
    let mut r = open_with(serde_json::json!([
        {"id":"AMN-1","title":"x","status":"todo"}]));
    r.h.send(EngineCommand::BoardDrop {
        card: "AMN-12".into(),
        from: Status::Todo,
        to: Status::Done,
    });
    r.wait("refused", |r| saw_notice(r, "AMN-12 no longer exists"));
    assert_eq!(card_on_disk(&r, "AMN-1").status, Status::Todo);
}
