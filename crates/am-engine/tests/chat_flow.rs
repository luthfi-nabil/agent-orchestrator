//! Milestone 7: the shared chat in the engine (F17.1 to F17.9).
mod common;

use am_core::attachment::AttachmentRef;
use am_core::chat::{ChatBox, ChatStore, Tag};
use am_engine::{
    AskSource, ChatEvent, EngineCommand, EngineEvent, PostDeliveryState, PostView, QuestionState,
};
use common::*;
use serde_json::json;
use std::path::PathBuf;

fn post(r: &Rig, to: &[&str], text: &str, reply: Option<&str>) {
    r.h.send(EngineCommand::ChatPost {
        to: to.iter().map(|s| s.to_string()).collect(),
        text: text.into(),
        attachments: vec![],
        in_reply_to: reply.map(str::to_owned),
        chosen: vec![],
        prd_id: None,
    });
}

fn store(r: &Rig) -> ChatStore {
    ChatStore::load(r.h.layout())
}

fn chat_events(r: &mut Rig) -> Vec<ChatEvent> {
    r.drain();
    r.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Chat(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn last_post_view(r: &mut Rig, id: &str) -> Option<PostView> {
    chat_events(r).into_iter().rev().find_map(|c| match c {
        ChatEvent::Post(p) if p.post.id == id => Some(p),
        _ => None,
    })
}

fn inbox_files(r: &Rig, agent: &str) -> Vec<PathBuf> {
    am_core::message::json_files(&r.h.layout().agent(agent).inbox())
}

fn refusals(r: &mut Rig) -> Vec<String> {
    chat_events(r)
        .into_iter()
        .filter_map(|c| match c {
            ChatEvent::Refused { reason } => Some(reason),
            _ => None,
        })
        .collect()
}

fn agent_exists(r: &mut Rig, id: &str) {
    r.wait("agent exists", |r| {
        r.view().agents.iter().any(|a| a.record.id == id)
    });
}

fn temp_file(name: &str, body: &str) -> String {
    let d = tmp("att");
    let p = d.join(name);
    std::fs::write(&p, body).unwrap();
    p.to_string_lossy().into_owned()
}

#[test]
fn a_post_without_an_address_goes_to_the_orchestrator_as_one_message() {
    let p = project();
    let mut r = Rig::open(&p);
    post(&r, &[], "Please check the build\n\nit fails on CI", None);
    r.wait("post written", |r| store(r).len() == 1);
    let s = store(&r);
    let post = &s.posts()[0];
    assert_eq!(post.from, "user");
    assert_eq!(post.to, vec!["lead".to_string()]);
    assert_eq!(post.tag, Tag::Post);
    assert_eq!(post.subject, "Please check the build");
    assert_eq!(post.deliveries.len(), 1);
    // One message from `user`, carrying the post id, in the orchestrator's inbox or its done
    // folder (the agent may already have been woken).
    let l = r.h.layout().clone();
    let mut all = am_core::message::list_inbox(&l, "lead").unwrap();
    all.extend(am_core::message::list_inbox_done(&l, "lead").unwrap());
    let m = all.iter().find(|m| m.from == "user").expect("message");
    assert_eq!(m.chat_post.as_deref(), Some(post.id.as_str()));
    assert_eq!(post.deliveries[0].message, m.id);
    assert!(refusals(&mut r).is_empty());
    let pv = last_post_view(&mut r, &post.id).expect("post event");
    assert!(pv.in_you);
    assert_eq!(pv.deliveries[0].agent, "lead");
}

#[test]
fn the_wake_text_tells_the_agent_how_to_answer_the_user() {
    let mut m = am_core::message::stamp(
        &am_core::MessageDraft::parse(r#"{"to":"lead","act":"request","subject":"s","body":"b"}"#)
            .unwrap(),
        "user",
        "lead",
        1,
    );
    m.chat_post = Some("p1".into());
    let t = am_core::message::render_for_wake(&[m.clone()]);
    assert!(t.contains("\"to\": \"user\""), "{t}");
    assert!(t.contains(&format!("\"in_reply_to\": \"{}\"", m.id)), "{t}");
    m.chat_post = None;
    assert!(!am_core::message::render_for_wake(&[m]).contains("reply: to answer"));
}

#[test]
fn a_whole_floor_post_reaches_every_agent_that_is_not_archived() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    agent_exists(&mut r, "ann");
    agent_exists(&mut r, "bob");
    post(&r, &["all"], "stand-up in five", None);
    r.wait("post written", |r| store(r).len() == 1);
    let s = store(&r);
    assert_eq!(s.posts()[0].to, vec!["all".to_string()]);
    assert_eq!(s.posts()[0].deliveries.len(), 3);
}

#[test]
fn an_unknown_address_is_refused_and_nothing_is_written() {
    let p = project();
    let mut r = Rig::open(&p);
    post(&r, &["nobody"], "hello", None);
    r.wait("refused", |r| !refusals(r).is_empty());
    assert!(store(&r).is_empty());
    post(&r, &[], "   ", None);
    r.wait("empty refused", |r| {
        refusals(r).iter().any(|m| m.contains("nothing to send"))
    });
}

#[test]
fn an_agent_post_to_the_user_wakes_nobody_and_has_a_tag_from_its_act() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    r.send_file(
        "ann",
        "a.json",
        json!({"to":"user","act":"inform","subject":"status","body":"all green"}),
    );
    r.send_file(
        "ann",
        "b.json",
        json!({"to":"inbox","act":"query","subject":"may I?","body":"ship it?"}),
    );
    r.wait("two posts", |r| store(r).len() == 2);
    let s = store(&r);
    let tags: Vec<Tag> = s.posts().iter().map(|p| p.tag).collect();
    assert!(
        tags.contains(&Tag::Report) && tags.contains(&Tag::Question),
        "{tags:?}"
    );
    assert!(s
        .posts()
        .iter()
        .all(|p| p.to == vec!["user".to_string()] && p.from == "ann"));
    // no message in anybody's inbox, the outbox files are filed
    assert!(inbox_files(&r, "lead").is_empty());
    assert!(inbox_files(&r, "ann").is_empty());
    let l = r.h.layout().clone();
    // The post is saved before its outbox file is filed (a crash must not lose it), so wait.
    r.wait("outbox files filed", |_| {
        am_core::message::pending_outbox(&l, "ann").is_empty()
    });
    assert!(am_core::message::pending_outbox(&l, "ann").is_empty());
    assert_eq!(am_core::message::list_sent(&l, "ann").unwrap().len(), 2);
    assert_eq!(s.unread().you, 2);
}

#[test]
fn a_reply_to_an_agent_post_joins_its_thread_and_goes_back_to_that_agent() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    r.send_file(
        "ann",
        "q.json",
        json!({"to":"user","act":"query","subject":"which one?","body":"A or B?","work":"AMN-5"}),
    );
    r.wait("question", |r| store(r).len() == 1);
    let q = store(&r).posts()[0].clone();
    assert!(store(&r).is_open_question(&q));
    post(&r, &[], "take A", Some(&q.id));
    r.wait("reply", |r| store(r).len() == 2);
    let s = store(&r);
    let reply = &s.posts()[1];
    assert_eq!(reply.thread.as_deref(), Some(q.id.as_str()));
    assert_eq!(reply.in_reply_to.as_deref(), Some(q.id.as_str()));
    assert_eq!(reply.to, vec!["ann".to_string()]);
    assert_eq!(reply.work.as_deref(), Some("AMN-5"));
    assert!(
        s.is_closed(&q.id),
        "the first reply closes a question with no card"
    );
    let l = r.h.layout().clone();
    let mut all = am_core::message::list_inbox(&l, "ann").unwrap();
    all.extend(am_core::message::list_inbox_done(&l, "ann").unwrap());
    let m = all
        .iter()
        .find(|m| m.from == "user")
        .expect("message to ann");
    assert_eq!(
        m.in_reply_to, q.message,
        "answers the agent's own message id"
    );
    let qv = last_post_view(&mut r, &q.id).expect("question sent again");
    assert_eq!(qv.question, Some(QuestionState::Answered));
}

#[test]
fn an_agent_reply_to_a_user_message_lands_in_the_same_thread() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    post(&r, &["ann"], "status?", None);
    r.wait("post", |r| store(r).len() == 1);
    let first = store(&r).posts()[0].clone();
    let msg_id = first.deliveries[0].message.clone();
    r.send_file(
        "ann",
        "r.json",
        json!({"to":"user","act":"inform","subject":"re","body":"done soon","in_reply_to": msg_id}),
    );
    r.wait("reply", |r| store(r).len() == 2);
    let s = store(&r);
    assert_eq!(s.posts()[1].thread.as_deref(), Some(first.id.as_str()));
    assert_eq!(s.replies(&first.id), 1);
    assert_eq!(s.thread(&first.id).len(), 2);
}

#[test]
fn marking_read_up_to_a_thread_reply_clears_the_unread_count() {
    // M7-3: the reply is newer than every row, so the marker has to be able to pass it
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    post(&r, &["ann"], "status?", None);
    r.wait("post", |r| store(r).len() == 1);
    let first = store(&r).posts()[0].clone();
    let msg_id = first.deliveries[0].message.clone();
    r.send_file(
        "ann",
        "r.json",
        json!({"to":"user","act":"inform","subject":"re","body":"soon","in_reply_to": msg_id}),
    );
    r.wait("reply", |r| store(r).len() == 2);
    let reply = store(&r).posts()[1].id.clone();
    r.wait("unread shows", |r| r.view().chat_unread.you == 1);
    // marking up to the first post (the newest row) leaves the reply unread
    r.h.send(EngineCommand::ChatMarkRead {
        box_: ChatBox::You,
        upto: first.id.clone(),
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(store(&r).unread().you, 1);
    r.h.send(EngineCommand::ChatMarkRead {
        box_: ChatBox::You,
        upto: reply,
    });
    r.wait("read", |r| r.view().chat_unread.you == 0);
    assert_eq!(store(&r).unread().you, 0);
}

#[test]
fn a_done_is_mirrored_once_in_done_reports_and_a_done_to_the_user_shows_in_both_boxes() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    r.send_file(
        "ann",
        "d.json",
        json!({"to":"lead","act":"done","subject":"built","body":"ok","work":"AMN-1"}),
    );
    r.wait("mirror", |r| store(r).len() == 1);
    let s = store(&r);
    assert_eq!(s.posts()[0].tag, Tag::Done);
    assert!(s.posts()[0].in_reports() && !s.posts()[0].in_you());
    // the message itself is still delivered
    assert!(r.wait_inbox_has("lead", "ann"));
    r.send_file(
        "ann",
        "e.json",
        json!({"to":"user","act":"done","subject":"all","body":"fin"}),
    );
    r.wait("second", |r| store(r).len() == 2);
    let s = store(&r);
    let p2 = &s.posts()[1];
    assert!(p2.in_reports() && p2.in_you());
    assert_eq!(s.unread().you, 1, "counted once, in You");
    assert_eq!(s.unread().reports, 1);
    let page = s.page(ChatBox::Reports, None, 10);
    assert_eq!(page.rows.len(), 2);
}

trait InboxHas {
    fn wait_inbox_has(&mut self, agent: &str, from: &str) -> bool;
}
impl InboxHas for Rig {
    fn wait_inbox_has(&mut self, agent: &str, from: &str) -> bool {
        let l = self.h.layout().clone();
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(10) {
            let mut all = am_core::message::list_inbox(&l, agent).unwrap_or_default();
            all.extend(am_core::message::list_inbox_done(&l, agent).unwrap_or_default());
            if all.iter().any(|m| m.from == from) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        false
    }
}

#[test]
fn a_temp_done_to_the_user_is_a_post_and_still_tears_the_temp_down() {
    let p = project();
    let mut r = Rig::open(&p);
    let spawn = r.h.layout().spawn_requests();
    std::fs::create_dir_all(&spawn).unwrap();
    std::fs::write(
        spawn.join("t1.json"),
        json!({"objective":"do a thing","cwd": p.to_string_lossy(), "name":"Tempy","provider":"fake","model":"m","isolate":false})
            .to_string(),
    )
    .unwrap();
    r.wait("temp running", |r| {
        r.view().agents.iter().any(|a| a.record.is_temp)
    });
    let id = r
        .view()
        .agents
        .iter()
        .find(|a| a.record.is_temp)
        .unwrap()
        .record
        .id
        .clone();
    r.send_file(
        &id,
        "d.json",
        json!({"to":"user","act":"done","subject":"temp done","body":"finished"}),
    );
    r.wait("post", |r| store(r).len() == 1);
    let s = store(&r);
    assert!(s.posts()[0].in_reports() && s.posts()[0].in_you());
    r.wait("temp gone", |r| {
        !r.view()
            .agents
            .iter()
            .any(|a| a.record.id == id && a.running)
    });
}

#[test]
fn a_card_question_is_one_post_and_never_two() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("view", |r| r.drain_ok());
    write_tasks(
        &r,
        json!({"tasks":[
        {"id":"AMN-1","title":"Currency","status":"blocked","assignee":"lead","humanQA":[
            {"q":"**Which currency?**","from":"lead","askedAt":"2026-11-14T10:00:00Z",
             "options":[{"label":"EUR"},{"label":"USD"}],"recommended":0}]}]}),
    );
    r.wait("question post", |r| store(r).len() == 1);
    // a rescan of the same file adds nothing
    write_tasks(
        &r,
        json!({"tasks":[
        {"id":"AMN-1","title":"Currency","status":"blocked","assignee":"lead","humanQA":[
            {"q":"**Which currency?**","from":"lead","askedAt":"2026-11-14T10:00:00Z",
             "options":[{"label":"EUR"},{"label":"USD"}],"recommended":0}]}]}),
    );
    std::thread::sleep(std::time::Duration::from_millis(500));
    let s = store(&r);
    assert_eq!(s.len(), 1);
    let q = &s.posts()[0];
    assert_eq!(q.tag, Tag::Question);
    assert_eq!(q.ask.as_ref().unwrap().card, "AMN-1");
    assert_eq!(q.work.as_deref(), Some("AMN-1"));
    // the board's ask carries the post and its source
    r.wait("ask with post", |r| {
        r.board().is_some_and(|b| {
            b.asks
                .iter()
                .any(|a| a.post.as_deref() == Some(q.id.as_str()))
        })
    });
    let pv = last_post_view(&mut r, &q.id).unwrap();
    assert_eq!(pv.question, Some(QuestionState::Open));
    assert_eq!(pv.ask.as_ref().unwrap().options.len(), 2);
}

trait DrainOk {
    fn drain_ok(&mut self) -> bool;
    fn board(&mut self) -> Option<am_engine::BoardView>;
}
impl DrainOk for Rig {
    fn drain_ok(&mut self) -> bool {
        self.drain();
        self.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Board(_)))
    }
    fn board(&mut self) -> Option<am_engine::BoardView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Board(b) => Some((**b).clone()),
            _ => None,
        })
    }
}

fn write_tasks(r: &Rig, v: serde_json::Value) {
    std::fs::write(r.h.layout().tasks(), v.to_string()).unwrap();
}

#[test]
fn answering_a_card_question_from_the_thread_saves_it_on_the_card_and_adds_the_reply() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("view", |r| r.drain_ok());
    write_tasks(
        &r,
        json!({"tasks":[
        {"id":"AMN-1","title":"Currency","status":"blocked","assignee":"lead","humanQA":[
            {"q":"**Which?**","from":"lead","askedAt":"2026-11-14T10:00:00Z",
             "options":[{"label":"EUR"},{"label":"USD"}]}]}]}),
    );
    r.wait("question post", |r| store(r).len() == 1);
    let q = store(&r).posts()[0].clone();
    r.h.send(EngineCommand::ChatPost {
        to: vec![],
        text: String::new(),
        attachments: vec![],
        in_reply_to: Some(q.id.clone()),
        chosen: vec![1],
        prd_id: None,
    });
    r.wait("reply post", |r| store(r).len() == 2);
    let s = store(&r);
    let reply = &s.posts()[1];
    assert_eq!(reply.thread.as_deref(), Some(q.id.as_str()));
    assert!(reply.body.contains("USD"), "{}", reply.body);
    let board = am_core::board::Board::load(r.h.layout()).unwrap();
    let qa = &board.card("AMN-1").unwrap().human_qa[0];
    assert!(!qa.is_open());
    assert_eq!(qa.chosen, vec![1]);
    assert!(qa.answer_message.is_some(), "the agent got its message");
    let qv = last_post_view(&mut r, &q.id).unwrap();
    assert_eq!(qv.question, Some(QuestionState::Answered));
    // M7-2: the reply carries the card answer's delivery, never a false "failed" chip
    let reply_id = reply.id.clone();
    let rv = last_post_view(&mut r, &reply_id).expect("reply view");
    assert!(
        !rv.deliveries.is_empty()
            && rv
                .deliveries
                .iter()
                .all(|d| d.state != PostDeliveryState::Failed),
        "{:?}",
        rv.deliveries
    );
    // answering again is refused
    r.h.send(EngineCommand::ChatPost {
        to: vec![],
        text: "again".into(),
        attachments: vec![],
        in_reply_to: Some(q.id.clone()),
        chosen: vec![],
        prd_id: None,
    });
    r.wait("refused", |r| {
        refusals(r).iter().any(|m| m.contains("already answered"))
    });
    assert_eq!(store(&r).len(), 2);
}

#[test]
fn a_card_answered_from_ask_me_also_adds_the_reply_post() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("view", |r| r.drain_ok());
    write_tasks(
        &r,
        json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"blocked","assignee":"lead","humanQA":[
            {"q":"Ship?","from":"lead","askedAt":"2026-11-14T10:00:00Z"}]}]}),
    );
    r.wait("question post", |r| store(r).len() == 1);
    r.h.send(EngineCommand::AnswerAsk {
        card: "AMN-1".into(),
        index: 0,
        text: "yes".into(),
        chosen: vec![],
    });
    r.wait("reply post", |r| store(r).len() == 2);
    assert_eq!(store(&r).posts()[1].body, "yes");
}

#[test]
fn a_question_removed_with_its_card_reads_card_removed() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("view", |r| r.drain_ok());
    write_tasks(
        &r,
        json!({"tasks":[
        {"id":"AMN-1","title":"x","status":"blocked","assignee":"lead","humanQA":[
            {"q":"Ship?","from":"lead","askedAt":"2026-11-14T10:00:00Z"}]}]}),
    );
    r.wait("question post", |r| store(r).len() == 1);
    let id = store(&r).posts()[0].id.clone();
    write_tasks(&r, json!({"tasks":[]}));
    r.wait("removed", |r| {
        last_post_view(r, &id).is_some_and(|v| v.question == Some(QuestionState::CardRemoved))
    });
}

#[test]
fn a_question_with_no_card_is_listed_in_ask_me_and_can_be_dismissed() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    r.send_file(
        "ann",
        "q.json",
        json!({"to":"user","act":"request","subject":"need a decision","body":"Which port?"}),
    );
    r.wait("post", |r| store(r).len() == 1);
    let id = store(&r).posts()[0].id.clone();
    r.wait("in ask me", |r| {
        r.board().is_some_and(|b| {
            b.open_asks == 1
                && b.asks.iter().any(|a| {
                    a.source == AskSource::Chat
                        && a.post.as_deref() == Some(id.as_str())
                        && a.agent == "ann"
                })
        })
    });
    r.h.send(EngineCommand::ChatClose { post: id.clone() });
    r.wait("closed", |r| store(r).is_closed(&id));
    assert!(store(&r).closed(&id).unwrap().by.is_none());
    r.wait("no longer open", |r| {
        r.board().is_some_and(|b| b.open_asks == 0)
    });
    let v = last_post_view(&mut r, &id).unwrap();
    assert_eq!(v.question, Some(QuestionState::Dismissed));
    // closing a post that is not an open question is refused
    r.h.send(EngineCommand::ChatClose { post: id });
    r.wait("refused", |r| !refusals(r).is_empty());
}

#[test]
fn a_user_post_with_a_file_keeps_one_copy_and_links_it_for_every_recipient() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    let f = temp_file("shot.png", "png-bytes");
    r.h.send(EngineCommand::ChatPost {
        to: vec!["lead".into(), "ann".into()],
        text: "see the file".into(),
        attachments: vec![AttachmentRef::new(f.clone())],
        in_reply_to: None,
        chosen: vec![],
        prd_id: None,
    });
    r.wait("post", |r| store(r).len() == 1);
    let s = store(&r);
    let post = &s.posts()[0];
    assert_eq!(post.attachments.len(), 1);
    let chat_copy = r.h.layout().chat_attachments(&post.id).join("shot.png");
    assert!(chat_copy.exists(), "the chat keeps its copy");
    assert!(
        std::path::Path::new(&f).exists(),
        "the original is untouched"
    );
    let l = r.h.layout().clone();
    for agent in ["lead", "ann"] {
        let d = post.deliveries.iter().find(|d| d.agent == agent).unwrap();
        let link = l.agent(agent).attachments_of(&d.message).join("shot.png");
        assert_eq!(
            std::fs::read_to_string(&link).unwrap(),
            "png-bytes",
            "{agent}"
        );
    }
}

#[test]
fn a_refused_attachment_posts_and_delivers_nothing() {
    let p = project();
    let mut r = Rig::open(&p);
    r.h.send(EngineCommand::ChatPost {
        to: vec![],
        text: "x".into(),
        attachments: vec![AttachmentRef::new(
            r.project.join("missing.txt").to_string_lossy(),
        )],
        in_reply_to: None,
        chosen: vec![],
        prd_id: None,
    });
    r.wait("refused", |r| !refusals(r).is_empty());
    assert!(store(&r).is_empty());
    assert!(inbox_files(&r, "lead").is_empty());
}

#[test]
fn an_agent_post_with_a_file_is_copied_into_the_chat_and_a_bad_path_fails_the_file() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    let f = temp_file("report.txt", "numbers");
    r.send_file(
        "ann",
        "ok.json",
        json!({"to":"user","act":"inform","subject":"r","body":"see","attachments":[{"path": f}]}),
    );
    r.wait("post", |r| store(r).len() == 1);
    let s = store(&r);
    let post = &s.posts()[0];
    assert_eq!(post.attachments.len(), 1);
    assert_eq!(
        std::fs::read_to_string(r.h.layout().chat_attachments(&post.id).join("report.txt"))
            .unwrap(),
        "numbers"
    );
    r.send_file("ann", "bad.json", json!({"to":"user","act":"inform","subject":"r","body":"see","attachments":[{"path":"C:\\no\\such\\file.txt"}]}));
    r.wait("failed", |r| {
        std::fs::read_dir(r.h.layout().agent("ann").outbox().join(".failed"))
            .map(|d| d.count() > 0)
            .unwrap_or(false)
    });
    assert_eq!(store(&r).len(), 1);
}

#[test]
fn read_markers_move_forward_survive_a_restart_and_show_in_the_floor_view() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    agent_exists(&mut r, "ann");
    r.send_file(
        "ann",
        "a.json",
        json!({"to":"user","act":"inform","subject":"1","body":"one"}),
    );
    r.send_file(
        "ann",
        "b.json",
        json!({"to":"user","act":"inform","subject":"2","body":"two"}),
    );
    r.wait("two posts", |r| store(r).len() == 2);
    r.wait("view shows unread", |r| r.view().chat_unread.you == 2);
    let first = store(&r).posts()[0].id.clone();
    r.h.send(EngineCommand::ChatMarkRead {
        box_: ChatBox::You,
        upto: first.clone(),
    });
    r.wait("one unread", |r| r.view().chat_unread.you == 1);
    // never back
    let before = store(&r).marker(ChatBox::You).map(str::to_owned);
    r.h.send(EngineCommand::ChatMarkRead {
        box_: ChatBox::You,
        upto: "0000".into(),
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(store(&r).marker(ChatBox::You).map(str::to_owned), before);
    drop(r);
    let mut r2 = Rig::open(&p);
    assert_eq!(r2.view().chat_unread.you, 1, "survives a restart");
}

#[test]
fn load_pages_a_box_and_a_thread() {
    let p = project();
    let mut r = Rig::open(&p);
    for i in 0..5 {
        post(&r, &[], &format!("msg {i}"), None);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    r.wait("five", |r| store(r).len() == 5);
    r.h.send(EngineCommand::ChatLoad {
        box_: ChatBox::You,
        before: None,
        limit: 3,
    });
    r.wait("page", |r| {
        chat_events(r).iter().any(
            |c| matches!(c, ChatEvent::Page { posts, has_older: true, .. } if posts.len() == 3),
        )
    });
    let first = store(&r).posts()[0].id.clone();
    r.h.send(EngineCommand::ChatLoadThread {
        thread: first.clone(),
    });
    r.wait("thread", |r| {
        chat_events(r).iter().any(|c| matches!(c, ChatEvent::Thread { thread, posts } if thread == &first && posts.len() == 1))
    });
}

#[test]
fn a_post_whose_line_was_never_written_is_rebuilt_from_its_message_at_open() {
    let p = project();
    {
        let r = Rig::open(&p);
        drop(r);
    }
    // a crash between the inbox write and the post line: a message with `chatPost` and no post
    let l = am_core::FloorLayout::new(&p);
    let draft = am_core::MessageDraft::parse(
        r#"{"to":"lead","act":"request","subject":"lost","body":"was never posted"}"#,
    )
    .unwrap();
    let mut m = am_core::message::stamp(&draft, "user", "lead", 1);
    m.chat_post = Some("2026-11-16T10-00-00-000Z-aaaaaa".into());
    am_core::message::write_inbox(&l, &mut m).unwrap();
    let r = Rig::open(&p);
    r.wait_posts(1);
    let s = store(&r);
    assert_eq!(s.posts()[0].id, "2026-11-16T10-00-00-000Z-aaaaaa");
    assert_eq!(s.posts()[0].body, "was never posted");
    assert_eq!(s.posts()[0].deliveries[0].message, m.id);
}

trait WaitPosts {
    fn wait_posts(&self, n: usize);
}
impl WaitPosts for Rig {
    fn wait_posts(&self, n: usize) {
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(10) {
            if store(self).len() >= n {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        panic!("posts not rebuilt");
    }
}

#[test]
fn attachment_copies_expire_after_the_configured_days_and_an_expire_line_is_written() {
    let p = project();
    let l = am_core::FloorLayout::new(&p);
    std::fs::create_dir_all(l.chat_dir()).unwrap();
    let old = "2026-01-01T00-00-00-000Z-aaaaaa";
    let new_id = am_core::message::new_id();
    let dir = l.chat_attachments(old);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "x").unwrap();
    let dir2 = l.chat_attachments(&new_id);
    std::fs::create_dir_all(&dir2).unwrap();
    std::fs::write(dir2.join("b.txt"), "y").unwrap();
    let mk = |id: &str, time: &str, name: &str, path: &std::path::Path| {
        json!({"type":"post","id":id,"time":time,"from":"ann","fromName":"Ann","to":["user"],"tag":"report",
               "body":"b","attachments":[{"kind":"file","name":name,"path":path.join(name).to_string_lossy(),"size":1}]})
        .to_string()
    };
    let text = format!(
        "{}\n{}\n",
        mk(old, "2026-01-01T00:00:00.000Z", "a.txt", &dir),
        mk(&new_id, &chrono::Utc::now().to_rfc3339(), "b.txt", &dir2)
    );
    std::fs::write(l.chat_posts(), text).unwrap();
    let r = Rig::open(&p);
    let t = std::time::Instant::now();
    while !store(&r).is_expired(old) && t.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    let s = store(&r);
    assert!(s.is_expired(old));
    assert!(!dir.exists(), "the old copies are removed");
    assert!(!s.is_expired(&new_id));
    assert!(dir2.join("b.txt").exists());
}

#[test]
fn chat_events_are_logged() {
    let p = project();
    let mut r = Rig::open(&p);
    post(&r, &[], "log me", None);
    r.wait("post", |r| store(r).len() == 1);
    post(&r, &["nobody"], "x", None);
    r.wait("refused", |r| !refusals(r).is_empty());
    let log = std::fs::read_to_string(r.h.layout().log()).unwrap();
    assert!(log.contains("chat-post"), "{log}");
    assert!(log.contains("chat-refused"));
    let _ = PostDeliveryState::Queued;
}
