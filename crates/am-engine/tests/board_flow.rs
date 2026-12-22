//! Milestone 3 (Features 4 and 5): task board, plan board and questions for the user, end to end
//! on a real floor with a plain shell standing in for the CLI.

mod common;

use am_core::board::{Board, Status};
use am_core::eventlog::{self, EventKind};
use am_core::message;
use am_core::registry::NewAgent;
use am_engine::{
    AnswerDelivery, BoardView, EngineCommand, EngineConfig, EngineEvent, EngineHandle, PlanView,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

static N: AtomicU64 = AtomicU64::new(0);

fn board_project() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-board-{}-{}",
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
    fn plan(&mut self) -> Option<PlanView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Plan(p) => Some(p.clone()),
            _ => None,
        })
    }
    fn floor(&self) -> PathBuf {
        self.project.join(".agentmonitor")
    }
    fn write_tasks(&self, json: serde_json::Value) {
        std::fs::write(self.floor().join("tasks.json"), json.to_string()).unwrap();
    }
    fn create_agent(&mut self, name: &str) {
        self.h.send(EngineCommand::CreateAgent(NewAgent {
            name: name.into(),
            cwd: self.project.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "tester".into(),
            goal: "test".into(),
            ..Default::default()
        }));
        let id = name.to_ascii_lowercase();
        self.wait("agent exists", |r| {
            r.floor()
                .join("agents")
                .join(&id)
                .join("memory.md")
                .exists()
        });
        // Let a few scans run so the app has taken its first look at the agent.
        std::thread::sleep(Duration::from_millis(400));
    }
    fn inbox_all(&self, id: &str) -> Vec<am_core::Message> {
        let l = self.h.layout();
        message::list_inbox(l, id)
            .unwrap()
            .into_iter()
            .chain(message::list_inbox_done(l, id).unwrap())
            .collect()
    }
}

#[test]
fn new_cards_from_an_agent_get_sequential_keys_and_the_counter_survives_a_restart() {
    let p = board_project();
    {
        let mut r = Rig::open(&p);
        r.wait("initial board", |r| r.board().is_some());
        r.write_tasks(serde_json::json!({"tasks":[
            {"title":"first","status":"todo"},
            {"title":"second","status":"In Progress","assignee":"lead"}]}));
        r.wait("keys", |r| {
            r.board()
                .is_some_and(|b| b.cards.iter().any(|c| c.id == "AMN-2"))
        });
        let b = r.board().unwrap();
        assert_eq!(b.cards[0].id, "AMN-1");
        assert_eq!(b.cards[1].status, Status::Doing);
        assert_eq!(b.next_ticket, 3);
        // The file itself carries the keys (agents read it).
        let on_disk = Board::load(r.h.layout()).unwrap();
        assert_eq!(on_disk.cards[0].id, "AMN-1");
        r.h.shutdown();
    }
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"first"},{"id":"AMN-2","title":"second"},{"title":"third"}]}));
    r.wait("third key", |r| {
        r.board()
            .is_some_and(|b| b.cards.iter().any(|c| c.id == "AMN-3"))
    });
}

#[test]
fn user_creates_and_moves_cards_and_the_assignee_stays_on_done() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.h.send(EngineCommand::BoardCreate {
        title: "Wire the queue".into(),
        status: Status::Todo,
        assignee: Some("lead".into()),
        priority: Some(1),
        deps: vec![],
        prd: None,
    });
    r.wait("created", |r| r.board().is_some_and(|b| b.cards.len() == 1));
    let key = r.board().unwrap().cards[0].id.clone();
    assert_eq!(key, "AMN-1");
    for to in [Status::Doing, Status::Blocked, Status::Done] {
        r.h.send(EngineCommand::BoardMove {
            card: key.clone(),
            to,
        });
        r.wait("moved", |r| {
            r.board().is_some_and(|b| b.cards[0].status == to)
        });
    }
    let b = r.board().unwrap();
    assert_eq!(b.cards[0].assignee.as_deref(), Some("lead"));
    assert!(eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .any(|e| e.kind == EventKind::Board));
}

#[test]
fn an_agent_that_clears_the_assignee_on_done_gets_it_back() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"doing","assignee":"api-dev"}]}));
    r.wait("seen", |r| {
        r.board()
            .is_some_and(|b| b.cards.first().and_then(|c| c.assignee.clone()).is_some())
    });
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"done"}]}));
    r.wait("restored", |r| {
        let b = Board::load(r.h.layout()).unwrap();
        b.cards[0].status == Status::Done && b.cards[0].assignee.as_deref() == Some("api-dev")
    });
}

#[test]
fn a_bad_tasks_file_is_reported_and_the_last_good_board_stays() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[{"title":"keep"}]}));
    r.wait("one card", |r| {
        r.board().is_some_and(|b| b.cards.len() == 1)
    });
    std::fs::write(r.floor().join("tasks.json"), r#"{"tasks":[{"title":"x""#).unwrap();
    r.wait("error", |r| r.board().is_some_and(|b| b.error.is_some()));
    assert_eq!(r.board().unwrap().cards.len(), 1);
    r.write_tasks(serde_json::json!({"tasks":[{"title":"keep"},{"title":"two"}]}));
    r.wait("recovered", |r| {
        r.board()
            .is_some_and(|b| b.error.is_none() && b.cards.len() == 2)
    });
}

#[test]
fn plan_board_edit_by_another_agent_is_reverted_and_logged_the_lead_edit_stands() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.create_agent("Ann");
    let plan = r.floor().join("board.md");
    r.wait("plan", |r| r.plan().is_some());

    // The orchestrator writes: accepted.
    std::fs::write(&plan, "# Plan\n\nship m3\n").unwrap();
    r.wait("accepted", |r| {
        r.plan().is_some_and(|p| p.text.contains("ship m3"))
    });

    // Ann writes (her hook saw a Write on board.md): undone.
    let tele = r.floor().join("agents/ann/.telemetry");
    std::fs::create_dir_all(&tele).unwrap();
    let line = serde_json::json!({"ev":"PreToolUse","t":"x","payload":{
        "tool_name":"Write","tool_input":{"file_path": plan.display().to_string(), "content":"hijack"}}});
    std::fs::write(tele.join("events.jsonl"), format!("{line}\n")).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    std::fs::write(&plan, "hijack").unwrap();
    r.wait("reverted", |_| {
        std::fs::read_to_string(&plan)
            .unwrap_or_default()
            .contains("ship m3")
    });
    r.wait("revert reported", |r| {
        r.plan().is_some_and(|p| !p.reverts.is_empty())
    });
    let rev = r.plan().unwrap().reverts.pop().unwrap();
    assert_eq!(rev.agent.as_deref(), Some("ann"));
    let kept = std::fs::read_to_string(rev.kept_at.unwrap()).unwrap();
    assert_eq!(kept, "hijack");
    assert!(eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .any(|e| e.kind == EventKind::PlanRevert && e.agent.as_deref() == Some("ann")));
    r.wait("ann told, lead told", |r| {
        r.inbox_all("ann")
            .iter()
            .any(|m| m.subject.contains("board.md"))
            && r.inbox_all("lead")
                .iter()
                .any(|m| m.subject.contains("ann edited board.md"))
    });

    // The lead writes again later: accepted (no foreign touch is pending any more).
    std::fs::write(&plan, "# Plan\n\nship m3, then m4\n").unwrap();
    r.wait("lead edit accepted", |r| {
        r.plan().is_some_and(|p| p.text.contains("then m4"))
    });
    std::thread::sleep(Duration::from_millis(400));
    assert!(std::fs::read_to_string(&plan).unwrap().contains("then m4"));
}

#[test]
fn a_question_goes_to_the_asking_agent_and_the_answer_comes_back_through_its_inbox() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.create_agent("Ann");
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"Currency","status":"blocked","assignee":"ann","humanQA":[
            {"q":"## Which currency?\n\n1. EUR\n2. USD","from":"ann","askedAt":"2026-11-14T10:00:00Z",
             "options":[{"label":"EUR"},{"label":"USD","detail":"US only"}],"recommended":0}]},
        {"id":"AMN-2","title":"Release","status":"todo","humanQA":[
            {"q":"Ship without PDF?","askedAt":"2026-11-14T09:00:00Z"}]}]}));
    r.wait("asks", |r| r.board().is_some_and(|b| b.open_asks == 2));
    let b = r.board().unwrap();
    // Oldest open ask first; the floor wide ask belongs to the orchestrator.
    assert_eq!(b.asks[0].card, "AMN-2");
    assert_eq!(b.asks[0].agent, "lead");
    assert_eq!(b.asks[1].agent, "ann");
    assert_eq!(b.asks[1].recommended, Some(0));

    // Picking an option: the answer text is the label, the pick is kept.
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-1".into(),
        index: 0,
        text: String::new(),
        chosen: vec![1],
    });
    r.wait("answered", |r| r.board().is_some_and(|b| b.open_asks == 1));
    let card = Board::load(r.h.layout())
        .unwrap()
        .card("AMN-1")
        .cloned()
        .unwrap();
    let qa = &card.human_qa[0];
    assert_eq!(qa.a.as_deref(), Some("USD"));
    assert_eq!(qa.chosen, vec![1]);
    assert!(qa.answered_at.is_some());
    // The question stays on the card as history.
    assert!(qa.q.contains("Which currency"));

    r.wait("message in ann's inbox", |r| {
        r.inbox_all("ann").iter().any(|m| {
            m.from == "user" && m.work.as_deref() == Some("AMN-1") && m.body.contains("USD")
        })
    });
    r.wait("delivery state known", |r| {
        r.board().is_some_and(|b| {
            b.asks.iter().any(|a| {
                a.card == "AMN-1"
                    && matches!(
                        a.delivery,
                        Some(AnswerDelivery::Queued) | Some(AnswerDelivery::Delivered)
                    )
            })
        })
    });
    assert!(r.events.iter().any(|e| matches!(e, EngineEvent::AskNew(_))));

    // A second answer to the same question is refused.
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-1".into(),
        index: 0,
        text: "EUR".into(),
        chosen: vec![],
    });
    r.wait("error shown", |r| {
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Error(m) if m.contains("already answered")))
    });

    // The floor wide question: free text goes to the orchestrator.
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-2".into(),
        index: 0,
        text: "Yes, ship without it.".into(),
        chosen: vec![],
    });
    r.wait("lead got it", |r| {
        r.inbox_all("lead")
            .iter()
            .any(|m| m.from == "user" && m.body.contains("ship without it"))
    });
    r.wait("no open asks", |r| {
        r.board().is_some_and(|b| b.open_asks == 0)
    });
}

#[test]
fn an_ask_from_an_agent_that_is_gone_goes_to_the_orchestrator() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"blocked","humanQA":[
            {"q":"Continue?","from":"nobody-here","askedAt":"2026-11-14T10:00:00Z"}]}]}));
    r.wait("ask", |r| r.board().is_some_and(|b| b.open_asks == 1));
    assert_eq!(r.board().unwrap().asks[0].agent, "lead");
}

#[test]
fn key_prefix_change_applies_to_new_cards_only() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[{"title":"old"}]}));
    r.wait("old key", |r| {
        r.board()
            .is_some_and(|b| b.cards.len() == 1 && !b.cards[0].id.is_empty())
    });
    r.h.send(EngineCommand::SetKeyPrefix("inv".into()));
    r.wait("prefix", |r| {
        r.board().is_some_and(|b| b.key_prefix == "INV")
    });
    r.h.send(EngineCommand::BoardCreate {
        title: "new".into(),
        status: Status::Todo,
        assignee: None,
        priority: None,
        deps: vec![],
        prd: None,
    });
    r.wait("new card", |r| {
        r.board().is_some_and(|b| b.cards.len() == 2)
    });
    let b = r.board().unwrap();
    assert_eq!(b.cards[0].id, "AMN-1");
    assert_eq!(b.cards[1].id, "INV-2");
    r.h.send(EngineCommand::SetKeyPrefix("1x".into()));
    r.wait("bad prefix refused", |r| {
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Error(m) if m.contains("not valid")))
    });
}

#[test]
fn protocol_text_tells_agents_how_to_use_the_board_and_ask() {
    let p = board_project();
    let r = Rig::open(&p);
    let proto = std::fs::read_to_string(r.floor().join("PROTOCOL.md")).unwrap();
    for needle in [
        "tasks.json",
        "humanQA",
        "board.md",
        "propose",
        "blocked",
        "askedAt",
    ] {
        assert!(proto.contains(needle), "PROTOCOL.md lacks `{needle}`");
    }
}
