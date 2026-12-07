//! Milestone 9 board fixes on a real floor: a checked answer (M3-R5) and an unknown status word
//! (M3-R10).

mod common;

use am_core::board::Board;
use am_engine::EngineCommand;
use common::*;

fn write_board(p: &std::path::Path, v: serde_json::Value) {
    std::fs::write(p.join(".agentmonitor").join("tasks.json"), v.to_string()).unwrap();
}

#[test]
fn an_answer_for_a_question_that_moved_is_refused_and_the_right_one_is_saved() {
    let p = project();
    write_board(
        &p,
        serde_json::json!({"tasks":[{"id":"AMN-1","title":"t","status":"blocked","humanQA":[
            {"q":"first?","from":"lead","askedAt":"2026-11-17T10:00:00.000Z"}]}]}),
    );
    let mut r = Rig::open(&p);
    r.wait("board is read", |r| {
        r.drain();
        Board::load(&am_core::layout::FloorLayout::new(&r.project))
            .map(|b| !b.cards.is_empty())
            .unwrap_or(false)
    });
    // An answer that names another question's time must not land on this one.
    r.h.send(EngineCommand::AnswerAskChecked {
        card: "AMN-1".into(),
        index: 0,
        text: "yes".into(),
        chosen: vec![],
        asked_at: "2026-11-17T09:00:00.000Z".into(),
    });
    r.wait("refusal reported", |r| {
        r.errors()
            .iter()
            .any(|e| e.contains("changed while you were answering"))
    });
    let b = Board::load(&am_core::layout::FloorLayout::new(&p)).unwrap();
    assert!(b.cards[0].human_qa[0].a.is_none());
    r.h.send(EngineCommand::AnswerAskChecked {
        card: "AMN-1".into(),
        index: 0,
        text: "yes".into(),
        chosen: vec![],
        asked_at: "2026-11-17T10:00:00.000Z".into(),
    });
    r.wait("answer saved", |_| {
        Board::load(&am_core::layout::FloorLayout::new(&p))
            .map(|b| b.cards[0].human_qa[0].a.as_deref() == Some("yes"))
            .unwrap_or(false)
    });
    r.h.shutdown();
}

#[test]
fn an_unknown_status_word_survives_the_apps_own_save() {
    let p = project();
    write_board(
        &p,
        serde_json::json!({"tasks":[{"id":"AMN-1","title":"t","status":"review"},{"title":"no key"}]}),
    );
    let mut r = Rig::open(&p);
    r.wait("keys assigned", |_| {
        std::fs::read_to_string(p.join(".agentmonitor").join("tasks.json"))
            .map(|t| t.contains("AMN-2"))
            .unwrap_or(false)
    });
    let text = std::fs::read_to_string(p.join(".agentmonitor").join("tasks.json")).unwrap();
    assert!(text.contains("\"statusWord\""), "{text}");
    r.h.shutdown();
}
