//! Tests of `board.rs`.

use super::*;
use crate::testutil::tempdir;

fn board(json: &str) -> Board {
    Board::from_value(serde_json::from_str(json).unwrap()).unwrap()
}

#[test]
fn keys_are_assigned_in_sequence_and_the_counter_passes_existing_keys() {
    let mut b = board(
        r#"{"tasks":[{"id":"AMN-7","title":"old"},{"title":"a"},{"title":"b","status":"doing"}]}"#,
    );
    let mut next = 1;
    let n = b.normalize("AMN", &mut next, "t");
    assert_eq!(n.assigned, vec!["AMN-8", "AMN-9"]);
    assert_eq!(next, 10);
    assert_eq!(b.cards[2].status, Status::Doing);
    // A second pass changes nothing.
    assert!(!b.normalize("AMN", &mut next, "t").changed());
}

#[test]
fn duplicate_keys_are_rekeyed_and_the_first_keeps_its_key() {
    let mut b = board(r#"[{"id":"AMN-1","title":"a"},{"id":"AMN-1","title":"b"}]"#);
    let mut next = 1;
    let n = b.normalize("AMN", &mut next, "t");
    assert_eq!(n.rekeyed, vec![("AMN-1".to_string(), "AMN-2".to_string())]);
    assert_eq!(b.cards[0].id, "AMN-1");
}

#[test]
fn lenient_status_and_unknown_fields_survive() {
    let mut b = board(
        r#"{"tasks":[{"id":"AMN-1","title":"a","status":"In Progress","notes":"keep me"}],"owner":"x"}"#,
    );
    assert_eq!(b.cards[0].status, Status::Doing);
    let mut next = 5;
    b.normalize("AMN", &mut next, "t");
    let v = b.to_value();
    assert_eq!(v["owner"], "x");
    assert_eq!(v["tasks"][0]["notes"], "keep me");
    assert_eq!(v["tasks"][0]["status"], "doing");
}

#[test]
fn array_root_is_written_back_as_an_array() {
    let b = board(r#"[{"id":"AMN-1","title":"a"}]"#);
    assert!(b.to_value().is_array());
}

#[test]
fn assignee_stays_when_a_card_is_moved_to_done() {
    let mut b = board(r#"[{"id":"AMN-1","title":"a","status":"doing","assignee":"api-dev"}]"#);
    b.move_to("amn-1", Status::Done).unwrap();
    assert_eq!(b.cards[0].assignee.as_deref(), Some("api-dev"));
}

#[test]
fn a_writer_that_drops_the_assignee_on_done_is_corrected() {
    let before = board(r#"[{"id":"AMN-1","title":"a","status":"doing","assignee":"api-dev"}]"#);
    let last = before.assignee_map();
    let mut after = board(r#"[{"id":"AMN-1","title":"a","status":"done"}]"#);
    assert_eq!(after.keep_assignees(&last), vec!["AMN-1"]);
    assert_eq!(after.cards[0].assignee.as_deref(), Some("api-dev"));
    // A card that is not done may lose its assignee.
    let mut open = board(r#"[{"id":"AMN-1","title":"a","status":"todo"}]"#);
    assert!(open.keep_assignees(&last).is_empty());
}

#[test]
fn answer_is_saved_once_and_options_are_checked() {
    let mut b = board(
        r#"[{"id":"AMN-1","title":"a","status":"blocked","humanQA":[
            {"q":"Pick","from":"api-dev","options":[{"label":"A"},{"label":"B"}]}]}]"#,
    );
    assert!(b.answer("AMN-1", 0, "", &[5], "t").is_err());
    assert!(b.answer("AMN-1", 0, "", &[0, 1], "t").is_err()); // not multi
    assert!(b.answer("AMN-1", 0, "  ", &[], "t").is_err());
    let a = b.answer("AMN-1", 0, "", &[1], "now").unwrap();
    assert_eq!(a, "B");
    let q = &b.cards[0].human_qa[0];
    assert_eq!(q.chosen, vec![1]);
    assert_eq!(q.answered_at.as_deref(), Some("now"));
    assert!(b.answer("AMN-1", 0, "again", &[], "t").is_err());
    assert_eq!(b.open_ask_count(), 0);
}

#[test]
fn a_stale_copy_cannot_erase_a_saved_answer() {
    let mut b =
        board(r#"[{"id":"A-1","status":"blocked","humanQA":[{"q":"Go?","askedAt":"t0"}]}]"#);
    b.answer("A-1", 0, "go", &[], "t1").unwrap();
    let saved = b.answers_map();
    let mut stale =
        board(r#"[{"id":"A-1","status":"blocked","humanQA":[{"q":"Go?","askedAt":"t0"}]}]"#);
    assert_eq!(stale.restore_answers(&saved), vec!["A-1"]);
    assert_eq!(stale.cards[0].human_qa[0].a.as_deref(), Some("go"));
    // A rewritten question (other text) is a new question: not restored.
    let mut other =
        board(r#"[{"id":"A-1","status":"blocked","humanQA":[{"q":"Go now?","askedAt":"t0"}]}]"#);
    assert!(other.restore_answers(&saved).is_empty());
}

#[test]
fn m3_r1_answer_comes_back_when_the_writer_left_askedat_out() {
    let mut b = board(r#"[{"id":"A-1","status":"blocked","humanQA":[{"q":"Go?"}]}]"#);
    let mut next = 2;
    b.normalize("A", &mut next, "T1");
    b.answer("A-1", 0, "go", &[], "T9").unwrap();
    let saved = b.answers_map();
    // The writer's copy has no askedAt and no answer.
    let mut stale = board(r#"[{"id":"A-1","status":"blocked","humanQA":[{"q":"Go?"}]}]"#);
    assert_eq!(stale.restore_answers(&saved), vec!["A-1"]);
    let n = stale.normalize("A", &mut next, "T2");
    assert_eq!(n.stamped, 0, "the saved askedAt is reused, not re-stamped");
    let q = &stale.cards[0].human_qa[0];
    assert_eq!(q.a.as_deref(), Some("go"));
    assert_eq!(q.asked_at.as_deref(), Some("T1"));
}

#[test]
fn m3_r2_a_card_written_without_its_key_gets_the_old_key_back() {
    let mut b = board(
        r#"[{"title":"Ship it","status":"done","assignee":"ann","humanQA":[{"q":"Go?"}]},
            {"title":"Other","status":"todo"}]"#,
    );
    let mut next = 4;
    b.normalize("A", &mut next, "T1");
    assert_eq!(b.cards[0].id, "A-4");
    let sigs = b.card_sigs();
    let last = b.assignee_map();
    // Stale copy: same cards, no ids, no assignee.
    let mut stale = board(
        r#"[{"title":"Ship it","status":"done","humanQA":[{"q":"Go?"}]},
            {"title":"Other","status":"todo"}]"#,
    );
    assert_eq!(stale.reuse_keys(&sigs), vec!["A-4", "A-5"]);
    let n = stale.normalize("A", &mut next, "T2");
    assert!(n.assigned.is_empty(), "no new key");
    assert_eq!(next, 6);
    assert_eq!(stale.keep_assignees(&last), vec!["A-4"]);
    assert_eq!(stale.cards[0].assignee.as_deref(), Some("ann"));
}

#[test]
fn m3_r2_an_ambiguous_title_gets_a_new_key_not_a_guess() {
    let mut b = board(r#"[{"title":"Same"},{"title":"Same"}]"#);
    let mut next = 1;
    b.normalize("A", &mut next, "t");
    let mut stale = board(r#"[{"title":"Same"}]"#);
    assert!(stale.reuse_keys(&b.card_sigs()).is_empty());
}

#[test]
fn open_asks_ignore_done_cards_but_not_other_statuses() {
    let b = board(
        r#"[{"id":"A-1","status":"todo","humanQA":[{"q":"x"}]},
            {"id":"A-2","status":"done","humanQA":[{"q":"y"}]}]"#,
    );
    assert_eq!(b.open_ask_count(), 1);
}

#[test]
fn with_board_rereads_under_the_lock_and_saves() {
    let l = FloorLayout::new(tempdir());
    std::fs::create_dir_all(l.floor()).unwrap();
    std::fs::write(l.tasks(), r#"[{"title":"from an agent"}]"#).unwrap();
    let mut next = 1;
    with_board(&l, |b| {
        let n = b.normalize("AMN", &mut next, "t");
        Ok(((), n.changed()))
    })
    .unwrap();
    let again = Board::load(&l).unwrap();
    assert_eq!(again.cards[0].id, "AMN-1");
    assert!(again.to_value().is_array());
}

#[test]
fn create_uses_the_counter() {
    let mut b = Board::default();
    let mut next = 3;
    let k = b
        .create(
            "AMN",
            &mut next,
            NewCard {
                title: "x".into(),
                ..NewCard::default()
            },
        )
        .unwrap();
    assert_eq!(k, "AMN-3");
    assert_eq!(next, 4);
    assert!(b.create("AMN", &mut next, NewCard::default()).is_err());
}

#[test]
fn an_unknown_status_word_is_kept() {
    let b = Board::from_value(
        serde_json::json!({"tasks":[{"id":"A-1","title":"t","status":"review"}]}),
    )
    .unwrap();
    assert_eq!(b.cards[0].status, Status::Todo);
    let v = b.to_value();
    assert_eq!(v["tasks"][0]["statusWord"], "review");
}

#[test]
fn create_stamps_questions_of_other_cards_with_a_real_time() {
    let mut b = Board::from_value(
        serde_json::json!({"tasks":[{"id":"A-1","title":"t","humanQA":[{"q":"?"}]}]}),
    )
    .unwrap();
    let mut next = 2;
    b.create(
        "A",
        &mut next,
        NewCard {
            title: "x".into(),
            ..NewCard::default()
        },
    )
    .unwrap();
    assert!(!b.cards[0].human_qa[0]
        .asked_at
        .clone()
        .unwrap_or_default()
        .is_empty());
}

#[test]
fn missing_file_is_an_empty_board() {
    let l = FloorLayout::new(tempdir());
    assert!(Board::load(&l).unwrap().cards.is_empty());
}

#[test]
fn a_half_written_file_is_an_error_not_an_empty_board() {
    let l = FloorLayout::new(tempdir());
    std::fs::create_dir_all(l.floor()).unwrap();
    std::fs::write(l.tasks(), r#"[{"title":"x""#).unwrap();
    assert!(Board::load(&l).is_err());
}

#[test]
fn app_question_card_is_blocked_with_one_open_ask() {
    let mut b = Board::default();
    let mut next = 7u64;
    let mut extra = Map::new();
    extra.insert("source".into(), "webhook:wh_1".into());
    let id = b.add_app_question(
        "AMN",
        &mut next,
        "2026-11-16T00:00:00Z",
        AppQuestion {
            title: "Approve mission".into(),
            assignee: Some("lead".into()),
            q: "**Add this mission?**".into(),
            options: vec!["Allow".into(), "Refuse".into()],
            recommended: Some(1),
            priority: Some(1),
            extra,
        },
    );
    assert_eq!(id, "AMN-7");
    assert_eq!(next, 8);
    let c = b.card("AMN-7").unwrap();
    assert_eq!(c.status, Status::Blocked);
    assert_eq!(c.assignee.as_deref(), Some("lead"));
    assert_eq!(c.open_asks(), 1);
    assert_eq!(c.human_qa[0].from.as_deref(), Some("app"));
    assert_eq!(c.human_qa[0].options[1].label, "Refuse");
    assert_eq!(c.extra["source"], "webhook:wh_1");
    // a second one gets the next key
    let id2 = b.add_app_question("AMN", &mut next, "t", AppQuestion::default());
    assert_eq!(id2, "AMN-8");
}

#[test]
fn card_prd_is_backward_compatible_normalizes_and_patches() {
    // Pre-M25 tasks.json loads with prd: None and omits "prd" on serialize.
    let mut b = Board::from_value(serde_json::json!({
        "tasks": [
            {"id": "AMN-1", "title": "legacy", "status": "todo"},
            {"id": "AMN-2", "title": "lower", "status": "doing", "prd": " prd-02 "},
            {"id": "AMN-3", "title": "blank", "status": "todo", "prd": "   "},
            {"id": "AMN-4", "title": "custom", "status": "todo", "prd": "custom-tag"}
        ]
    }))
    .unwrap();
    assert_eq!(b.cards[0].prd, None);
    let ser = b.to_value();
    assert!(ser["tasks"][0].get("prd").is_none());

    let mut next = 5;
    let norm = b.normalize("AMN", &mut next, "2026-12-20T00:00:00Z");
    assert_eq!(norm.prd_normalized, 2);
    assert_eq!(b.cards[1].prd.as_deref(), Some("PRD-2"));
    assert_eq!(b.cards[2].prd, None);
    assert_eq!(b.cards[3].prd.as_deref(), Some("custom-tag"));

    // Create with lowercase prd normalizes it.
    let k = b
        .create(
            "AMN",
            &mut next,
            NewCard {
                title: "new".into(),
                prd: Some("prd-7".into()),
                ..NewCard::default()
            },
        )
        .unwrap();
    assert_eq!(b.card(&k).unwrap().prd.as_deref(), Some("PRD-7"));

    // CardPatch sets, changes, and clears prd.
    b.edit(
        "AMN-1",
        CardPatch {
            prd: Some(Some("prd-1".into())),
            ..CardPatch::default()
        },
    )
    .unwrap();
    assert_eq!(b.card("AMN-1").unwrap().prd.as_deref(), Some("PRD-1"));

    b.edit(
        "AMN-1",
        CardPatch {
            prd: Some(None),
            ..CardPatch::default()
        },
    )
    .unwrap();
    assert_eq!(b.card("AMN-1").unwrap().prd, None);
}

#[test]
fn move_from_moves_only_when_the_card_is_still_in_the_source_column() {
    let mut b = board(r#"[{"id":"AMN-1","title":"a","status":"todo","assignee":"dev"}]"#);
    b.move_from("amn-1", Status::Todo, Status::Done).unwrap();
    assert_eq!(b.cards[0].status, Status::Done);
    // the assignee stays, as for every move
    assert_eq!(b.cards[0].assignee.as_deref(), Some("dev"));
}

#[test]
fn move_from_refuses_a_card_that_moved_elsewhere_and_leaves_it() {
    let mut b = board(r#"[{"id":"AMN-12","title":"a","status":"doing"}]"#);
    let e = b
        .move_from("AMN-12", Status::Todo, Status::Done)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("AMN-12 moved to doing elsewhere. Not moved."),
        "{e}"
    );
    assert_eq!(b.cards[0].status, Status::Doing);
}

#[test]
fn move_from_refuses_a_missing_card() {
    let mut b = board(r#"[{"id":"AMN-1","title":"a"}]"#);
    let e = b
        .move_from("AMN-12", Status::Todo, Status::Done)
        .unwrap_err()
        .to_string();
    assert!(e.contains("AMN-12 no longer exists"), "{e}");
}
