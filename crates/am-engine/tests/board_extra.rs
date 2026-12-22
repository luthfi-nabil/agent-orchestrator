//! Milestone 3 tester additions (M3-T01): edge cases of Features 4 and 5 on a real floor.

mod common;

use am_core::board::{Board, Status};
use am_core::message;
use am_core::registry::NewAgent;
use am_engine::{BoardView, EngineCommand, EngineConfig, EngineEvent, EngineHandle, PlanView};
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

fn card_on_disk(r: &Rig, key: &str) -> am_core::board::Card {
    Board::load(r.h.layout())
        .unwrap()
        .card(key)
        .cloned()
        .unwrap()
}

fn saw_error(r: &mut Rig, needle: &str) -> bool {
    r.drain();
    r.events
        .iter()
        .any(|e| matches!(e, EngineEvent::Error(m) if m.contains(needle)))
}

fn cmd_create(title: &str) -> EngineCommand {
    EngineCommand::BoardCreate {
        title: title.into(),
        status: Status::Todo,
        assignee: None,
        priority: None,
        deps: vec![],
        prd: None,
    }
}

fn tele_line(r: &Rig, agent: &str, tool: &str, input: serde_json::Value) {
    let tele = r.floor().join("agents").join(agent).join(".telemetry");
    std::fs::create_dir_all(&tele).unwrap();
    let line = serde_json::json!({"ev":"PreToolUse","t":"x","payload":{
        "tool_name": tool, "tool_input": input}});
    std::fs::write(tele.join("events.jsonl"), format!("{line}\n")).unwrap();
    std::thread::sleep(Duration::from_millis(300));
}

#[test]
fn f4_1_duplicate_keys_are_rekeyed_and_the_counter_passes_the_highest_key() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-7","title":"a"},{"id":"AMN-7","title":"dup"},{"title":"fresh"}]}));
    r.wait("three distinct keys", |r| {
        r.board().is_some_and(|b| {
            let mut ids: Vec<_> = b.cards.iter().map(|c| c.id.clone()).collect();
            ids.sort();
            ids.dedup();
            ids.len() == 3 && b.cards.iter().all(|c| !c.id.is_empty())
        })
    });
    let b = r.board().unwrap();
    assert_eq!(b.cards[0].id, "AMN-7", "the first holder keeps the key");
    assert!(b.next_ticket > 7, "counter {} must pass 7", b.next_ticket);
}

#[test]
fn f4_1_a_bare_array_file_keeps_its_shape_and_unknown_fields() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!([
        {"title":"bare","status":"todo","labels":["x"],"estimate":3}]));
    r.wait("keyed", |r| {
        r.board()
            .is_some_and(|b| b.cards.first().is_some_and(|c| c.id == "AMN-1"))
    });
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(r.floor().join("tasks.json")).unwrap())
            .unwrap();
    assert!(raw.is_array(), "shape changed: {raw}");
    assert_eq!(raw[0]["id"], "AMN-1");
    assert_eq!(raw[0]["labels"][0], "x");
    assert_eq!(raw[0]["estimate"], 3);
}

#[test]
fn f4_1_statuses_in_other_words_land_in_the_four_columns() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"title":"a","status":"Backlog"},{"title":"b","status":"WIP"},
        {"title":"c","status":"On hold"},{"title":"d","status":"Closed"},
        {"title":"e","status":"weird"}]}));
    r.wait("five", |r| r.board().is_some_and(|b| b.cards.len() == 5));
    let st: Vec<Status> = r.board().unwrap().cards.iter().map(|c| c.status).collect();
    assert_eq!(
        st,
        vec![
            Status::Todo,
            Status::Doing,
            Status::Blocked,
            Status::Done,
            Status::Todo
        ]
    );
}

#[test]
fn f4_1_board_edit_changes_fields_and_can_clear_them() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"one","assignee":"ann","priority":2},{"id":"AMN-2","title":"two"}]}));
    r.wait("two", |r| r.board().is_some_and(|b| b.cards.len() == 2));
    r.h.send(EngineCommand::BoardEdit {
        card: "AMN-2".into(),
        patch: am_core::board::CardPatch {
            title: Some("  two renamed ".into()),
            assignee: Some(Some("bob".into())),
            priority: Some(Some(1)),
            deps: Some(vec!["AMN-1".into()]),
            prd: None,
        },
    });
    r.wait("edited", |r| {
        r.board().is_some_and(|b| b.cards[1].title == "two renamed")
    });
    let c = card_on_disk(&r, "AMN-2");
    assert_eq!(c.assignee.as_deref(), Some("bob"));
    assert_eq!(c.priority, Some(serde_json::json!(1)));
    assert_eq!(c.deps, vec!["AMN-1".to_string()]);
    r.h.send(EngineCommand::BoardEdit {
        card: "AMN-1".into(),
        patch: am_core::board::CardPatch {
            assignee: Some(None),
            priority: Some(None),
            ..Default::default()
        },
    });
    r.wait("cleared", |r| {
        Board::load(r.h.layout())
            .unwrap()
            .card("AMN-1")
            .is_some_and(|c| c.assignee.is_none())
    });
    assert!(card_on_disk(&r, "AMN-1").priority.is_none());
    r.h.send(EngineCommand::BoardEdit {
        card: "AMN-1".into(),
        patch: am_core::board::CardPatch {
            title: Some("   ".into()),
            ..Default::default()
        },
    });
    r.wait("empty title refused", |r| saw_error(r, "needs a title"));
    assert_eq!(card_on_disk(&r, "AMN-1").title, "one");
}

#[test]
fn f4_1_bad_commands_are_reported_and_do_not_burn_a_ticket() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.h.send(EngineCommand::BoardMove {
        card: "NOPE-9".into(),
        to: Status::Done,
    });
    r.wait("move error", |r| saw_error(r, "cannot move NOPE-9"));
    r.h.send(cmd_create("   "));
    r.wait("create error", |r| saw_error(r, "cannot create card"));
    assert!(r.board().unwrap().cards.is_empty());
    r.h.send(cmd_create("ok"));
    r.wait("one card", |r| {
        r.board().is_some_and(|b| b.cards.len() == 1)
    });
    assert_eq!(r.board().unwrap().cards[0].id, "AMN-1");
}

#[test]
fn f4_2_assignee_survives_moves_into_and_out_of_done() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"doing","assignee":"ann"}]}));
    r.wait("seen", |r| {
        r.board()
            .is_some_and(|b| b.cards.first().is_some_and(|c| c.assignee.is_some()))
    });
    for to in [Status::Done, Status::Doing] {
        r.h.send(EngineCommand::BoardMove {
            card: "AMN-1".into(),
            to,
        });
        r.wait("moved", |r| {
            r.board().is_some_and(|b| b.cards[0].status == to)
        });
    }
    assert_eq!(card_on_disk(&r, "AMN-1").assignee.as_deref(), Some("ann"));
}

#[test]
fn f5_1_asks_get_asked_at_open_asks_skip_done_cards_and_open_ones_sort_oldest_first() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"a","status":"blocked","humanQA":[{"q":"no stamp"}]},
        {"id":"AMN-2","title":"b","status":"done","humanQA":[
            {"q":"stale","askedAt":"2026-01-01T00:00:00Z"}]},
        {"id":"AMN-3","title":"c","status":"doing","humanQA":[
            {"q":"later","askedAt":"2026-11-14T12:00:00Z"},
            {"q":"earlier","askedAt":"2026-11-14T08:00:00Z"}]}]}));
    r.wait("asks", |r| r.board().is_some_and(|b| b.asks.len() == 4));
    let b = r.board().unwrap();
    assert_eq!(b.open_asks, 3, "the ask on the done card is not open");
    r.wait("stamped", |r| {
        card_on_disk(r, "AMN-1").human_qa[0].asked_at.is_some()
    });
    let qs: Vec<&str> = b.asks.iter().map(|a| a.q.as_str()).collect();
    let pos = |s: &str| qs.iter().position(|q| *q == s).unwrap();
    assert!(pos("earlier") < pos("later"), "{qs:?}");
}

#[test]
fn f5_2_bad_answers_are_refused_and_multi_picks_are_joined() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.create_agent("Ann");
    r.wait("board", |r| r.board().is_some());
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"blocked","assignee":"ann","humanQA":[
            {"q":"Pick","from":"ann","askedAt":"2026-11-14T10:00:00Z","multi":true,
             "options":[{"label":"A"},{"label":"B"},{"label":"C"}]},
            {"q":"Single","from":"ann","askedAt":"2026-11-14T10:01:00Z",
             "options":[{"label":"X"},{"label":"Y"}]}]}]}));
    r.wait("asks", |r| r.board().is_some_and(|b| b.open_asks == 2));
    for (idx, text, chosen, needle) in [
        (0usize, "  ", vec![], "answer is empty"),
        (0, "", vec![9], "does not exist"),
        (1, "", vec![0, 1], "takes one option"),
        (5, "x", vec![], "question 5"),
    ] {
        r.h.send(EngineCommand::AnswerAsk {
            card: "AMN-1".into(),
            index: idx,
            text: text.into(),
            chosen,
        });
        r.wait(needle, |r| saw_error(r, needle));
    }
    assert_eq!(r.board().unwrap().open_asks, 2, "nothing was saved");
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-9".into(),
        index: 0,
        text: "x".into(),
        chosen: vec![],
    });
    r.wait("unknown card", |r| saw_error(r, "card AMN-9"));
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-1".into(),
        index: 0,
        text: String::new(),
        chosen: vec![0, 2],
    });
    r.wait("answered", |r| r.board().is_some_and(|b| b.open_asks == 1));
    assert_eq!(
        card_on_disk(&r, "AMN-1").human_qa[0].a.as_deref(),
        Some("A; C")
    );
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-1".into(),
        index: 1,
        text: "Y, because of cost".into(),
        chosen: vec![1],
    });
    r.wait("second", |r| r.board().is_some_and(|b| b.open_asks == 0));
    let qa = card_on_disk(&r, "AMN-1").human_qa[1].clone();
    assert_eq!(qa.a.as_deref(), Some("Y, because of cost"));
    assert_eq!(qa.chosen, vec![1]);
    r.wait("two messages to ann", |r| {
        r.inbox_all("ann")
            .iter()
            .filter(|m| m.from == "user" && m.work.as_deref() == Some("AMN-1"))
            .count()
            == 2
    });
    r.wait("answerMessage recorded", |r| {
        card_on_disk(r, "AMN-1")
            .human_qa
            .iter()
            .all(|q| q.answer_message.is_some())
    });
}

#[test]
fn f5_2_answer_survives_an_agent_writing_back_a_stale_copy_of_the_file() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    let stale = serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"blocked","humanQA":[
            {"q":"Go?","askedAt":"2026-11-14T10:00:00Z"}]}]});
    r.write_tasks(stale.clone());
    r.wait("ask", |r| r.board().is_some_and(|b| b.open_asks == 1));
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-1".into(),
        index: 0,
        text: "go".into(),
        chosen: vec![],
    });
    r.wait("answered", |r| r.board().is_some_and(|b| b.open_asks == 0));
    r.write_tasks(stale);
    std::thread::sleep(Duration::from_millis(800));
    let qa = card_on_disk(&r, "AMN-1").human_qa[0].clone();
    assert_eq!(
        qa.a.as_deref(),
        Some("go"),
        "the answer is gone after an agent wrote back its old copy"
    );
}

#[test]
fn m3_r1_answer_survives_a_stale_write_that_has_no_asked_at() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    let stale = serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"blocked","humanQA":[{"q":"Go?"}]}]});
    r.write_tasks(stale.clone());
    r.wait("ask", |r| r.board().is_some_and(|b| b.open_asks == 1));
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-1".into(),
        index: 0,
        text: "go".into(),
        chosen: vec![],
    });
    r.wait("answered", |r| r.board().is_some_and(|b| b.open_asks == 0));
    r.write_tasks(stale);
    std::thread::sleep(Duration::from_millis(800));
    let qa = card_on_disk(&r, "AMN-1").human_qa[0].clone();
    assert_eq!(
        qa.a.as_deref(),
        Some("go"),
        "answer lost: askedAt re-stamped"
    );
    assert!(r.board().is_some_and(|b| b.open_asks == 0));
}

#[test]
fn m3_r2_answer_and_key_survive_a_stale_write_that_has_no_id() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.wait("board", |r| r.board().is_some());
    let stale = serde_json::json!({"tasks":[
        {"title":"Deploy","status":"blocked","humanQA":[{"q":"Go?"}]}]});
    r.write_tasks(stale.clone());
    r.wait("key assigned", |r| {
        r.board().is_some_and(|b| b.open_asks == 1)
    });
    let key = Board::load(r.h.layout()).unwrap().cards[0].id.clone();
    assert!(!key.is_empty());
    r.h.send(EngineCommand::AnswerAsk {
        card: key.clone(),
        index: 0,
        text: "go".into(),
        chosen: vec![],
    });
    r.wait("answered", |r| r.board().is_some_and(|b| b.open_asks == 0));
    r.write_tasks(stale);
    std::thread::sleep(Duration::from_millis(800));
    let b = Board::load(r.h.layout()).unwrap();
    assert_eq!(b.cards.len(), 1);
    assert_eq!(b.cards[0].id, key, "the card got a new key");
    assert_eq!(b.cards[0].human_qa[0].a.as_deref(), Some("go"));
}

#[test]
fn f5_2_ask_from_an_archived_agent_goes_to_the_orchestrator() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.create_agent("Ann");
    r.h.send(EngineCommand::ArchiveAgent("ann".into()));
    r.wait("archived", |r| {
        r.drain();
        r.events.iter().rev().any(|e| match e {
            EngineEvent::Floor(v) => v
                .agents
                .iter()
                .any(|a| a.record.id == "ann" && a.record.archived),
            _ => false,
        })
    });
    r.write_tasks(serde_json::json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"blocked","assignee":"ann","humanQA":[
            {"q":"Continue?","from":"ann","askedAt":"2026-11-14T10:00:00Z"}]}]}));
    r.wait("ask", |r| r.board().is_some_and(|b| b.open_asks == 1));
    assert_eq!(r.board().unwrap().asks[0].agent, "lead");
}

#[test]
fn f4_3_a_hand_edit_with_no_agent_involved_is_accepted_and_shown() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.create_agent("Ann");
    r.wait("plan", |r| r.plan().is_some());
    std::fs::write(r.floor().join("board.md"), "# By hand\n").unwrap();
    r.wait("shown", |r| {
        r.plan().is_some_and(|p| p.text.contains("By hand"))
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(std::fs::read_to_string(r.floor().join("board.md"))
        .unwrap()
        .contains("By hand"));
    assert!(r.plan().unwrap().reverts.is_empty());
}

#[test]
fn f4_3_a_shell_write_to_the_plan_by_another_agent_is_reverted() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.create_agent("Ann");
    let plan = r.floor().join("board.md");
    std::fs::write(&plan, "# Plan\n\nkeep me\n").unwrap();
    r.wait("accepted", |r| {
        r.plan().is_some_and(|p| p.text.contains("keep me"))
    });
    tele_line(
        &r,
        "ann",
        "Bash",
        serde_json::json!({"command": format!("echo hi >> {}", plan.display())}),
    );
    std::fs::write(&plan, "# Plan\n\nkeep me\nannotated by ann\n").unwrap();
    r.wait("reverted", |_| {
        !std::fs::read_to_string(&plan)
            .unwrap_or_default()
            .contains("annotated")
    });
}

#[test]
fn f4_3_an_agent_writing_other_files_does_not_cause_a_revert() {
    let p = board_project();
    let mut r = Rig::open(&p);
    r.create_agent("Ann");
    let plan = r.floor().join("board.md");
    std::fs::write(&plan, "v1").unwrap();
    r.wait("v1", |r| r.plan().is_some_and(|p| p.text == "v1"));
    tele_line(
        &r,
        "ann",
        "Write",
        serde_json::json!({"file_path":"D:/x/notes.md","content":"n"}),
    );
    std::fs::write(&plan, "v2 by lead").unwrap();
    r.wait("v2", |r| r.plan().is_some_and(|p| p.text == "v2 by lead"));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(std::fs::read_to_string(&plan).unwrap(), "v2 by lead");
}
