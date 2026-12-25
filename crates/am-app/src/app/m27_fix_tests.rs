//! Regression tests for the M27 review findings in the UI (docs/review-m27.md: M1, M3). They
//! drive the real views through [`super::headless_ui::Headed`].

use std::path::PathBuf;

use iced::window::Id;
use iced::Point;

use super::headless_ui::Headed;
use super::*;
use crate::fake::FakeBackend;

struct Rig {
    app: App,
    ui: Headed,
    dirs: Vec<PathBuf>,
}

impl Rig {
    fn new(tag: &str) -> Self {
        let dir = temp_dir(tag);
        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        app.main_win = Some(Id::unique());
        app.win_save = false;
        app.open_path(dir.clone());
        let ui = Headed::new(&mut app);
        let mut r = Self {
            app,
            ui,
            dirs: vec![dir],
        };
        r.ticks();
        r
    }

    fn ticks(&mut self) {
        for _ in 0..4 {
            let _ = self.app.update(Message::Tick);
        }
    }

    fn send(&mut self, m: Message) {
        let _ = self.app.update(m);
        self.ui.redraw(&mut self.app);
    }

    fn type_into(&mut self, text: &str, changed: impl Fn(&App) -> bool) -> Point {
        self.ui.type_into(&mut self.app, text, changed)
    }

    /// Clicks the box at `p` and presses Ctrl+Z.
    fn undo_at(&mut self, p: Point) {
        self.ui.click(&mut self.app, p);
        self.ui.undo(&mut self.app, false);
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        for d in &self.dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "am-m27fix-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// ---- M3: undo history ends with its dialog or document ------------------------------------------

fn new_card_title(a: &App) -> &str {
    match &a.modal {
        Some(Modal::NewCard(c)) => &c.title,
        _ => "",
    }
}

/// Type, Ctrl+Z, Ctrl+Y in a dialog box: the harness and the normal undo both work.
#[test]
fn m3_undo_and_redo_still_work_inside_a_dialog() {
    let mut r = Rig::new("m3-normal");
    r.send(Message::Nav(Screen::Board));
    r.send(Message::NewCardOpen);
    let p = r.type_into("abc", |a| new_card_title(a).contains('a'));
    assert_eq!(new_card_title(&r.app), "abc");
    r.undo_at(p);
    assert_eq!(new_card_title(&r.app), "");
    r.ui.undo(&mut r.app, true);
    assert_eq!(new_card_title(&r.app), "abc");
}

#[test]
fn m3_a_reopened_new_card_dialog_has_no_old_history() {
    let mut r = Rig::new("m3-card");
    r.send(Message::Nav(Screen::Board));
    r.send(Message::NewCardOpen);
    let p = r.type_into("ab cd", |a| new_card_title(a).contains('a'));
    r.send(Message::Escape);
    r.send(Message::NewCardOpen);
    assert_eq!(new_card_title(&r.app), "");
    r.undo_at(p);
    assert_eq!(
        new_card_title(&r.app),
        "",
        "text of the closed dialog came back"
    );
}

fn form_name(a: &App) -> &str {
    match &a.modal {
        Some(Modal::Form(f)) => &f.name,
        _ => "",
    }
}

#[test]
fn m3_a_reopened_agent_form_has_no_old_history() {
    let mut r = Rig::new("m3-form");
    r.send(Message::NewAgent);
    let before = form_name(&r.app).to_owned();
    let p = r.type_into("zq xy", |a| form_name(a).contains('z'));
    r.send(Message::Escape);
    assert!(r.app.modal.is_none());
    r.send(Message::NewAgent);
    r.undo_at(p);
    assert_eq!(form_name(&r.app), before);
}

fn lead_note(a: &App) -> &str {
    match &a.modal {
        Some(Modal::HandoffLead(m)) => &m.note,
        _ => "",
    }
}

#[test]
fn m3_a_reopened_handoff_dialog_has_no_old_history() {
    let mut r = Rig::new("m3-handoff");
    r.send(Message::OpenHandoffLead);
    let p = r.type_into("my note", |a| lead_note(a).contains('n'));
    r.send(Message::Escape);
    assert!(r.app.modal.is_none(), "dialog closed");
    r.send(Message::OpenHandoffLead);
    r.undo_at(p);
    assert_eq!(lead_note(&r.app), "");
}

fn mission_label(a: &App) -> &str {
    match &a.auto.ui.dialog {
        Some(crate::automations::Dialog::Mission(f)) => &f.label,
        _ => "",
    }
}

#[test]
fn m3_a_reopened_automations_dialog_has_no_old_history() {
    use crate::automations::AutoMsg;
    let mut r = Rig::new("m3-auto");
    r.send(Message::Nav(Screen::Automations));
    r.send(Message::Auto(AutoMsg::NewMission));
    let p = r.type_into("night job", |a| mission_label(a).contains('n'));
    r.send(Message::Auto(AutoMsg::Close));
    assert!(r.app.auto.ui.dialog.is_none(), "dialog closed");
    r.send(Message::Auto(AutoMsg::NewMission));
    r.undo_at(p);
    assert_eq!(mission_label(&r.app), "");
}

fn template_text(a: &App) -> String {
    a.active_floor_id()
        .and_then(|f| a.prd_ui.get(&f))
        .map(|u| u.extended.template_text.text())
        .unwrap_or_default()
}

#[test]
fn m3_the_template_editor_of_another_template_keeps_its_own_history() {
    use crate::prd::PrdMsg;
    let mut r = Rig::new("m3-template");
    r.send(Message::Nav(Screen::Prds));
    r.send(Message::Prd(PrdMsg::ManageTemplates));
    r.send(Message::Prd(PrdMsg::TemplateNew));
    let first = template_text(&r.app);
    let p = r.type_into("AAA", |a| template_text(a).contains('A'));
    assert_ne!(template_text(&r.app), first);
    // Template B: another document in the same box.
    r.send(Message::Prd(PrdMsg::TemplateNew));
    let fid = r.app.active_floor_id().unwrap();
    r.app
        .prd_ui
        .get_mut(&fid)
        .unwrap()
        .extended
        .load_template_text("## B section\n\nB body\n");
    r.ui.redraw(&mut r.app);
    let b = template_text(&r.app);
    r.undo_at(p);
    assert_eq!(
        template_text(&r.app),
        b,
        "template A's text reached template B"
    );
}

fn composer_text(a: &mut App) -> String {
    a.draft_mut("lead").text.text().trim_end().to_owned()
}

#[test]
fn m3_the_composer_history_restarts_on_send() {
    use crate::composer::ComposerMsg;
    let mut r = Rig::new("m3-composer");
    r.send(Message::SelectAgent("lead".into()));
    let p = r.type_into("hello world", |a| {
        a.composer
            .drafts
            .values()
            .any(|d| d.text.text().contains('h'))
    });
    assert_eq!(composer_text(&mut r.app), "hello world");
    r.send(Message::Composer(ComposerMsg::Send));
    r.ticks();
    r.ui.redraw(&mut r.app);
    assert_eq!(composer_text(&mut r.app), "", "sent");
    // The box is shorter now, so find it again: it is the widest one.
    let q =
        r.ui.boxes(&r.app)
            .into_iter()
            .max_by(|a, b| a.width.total_cmp(&b.width))
            .map(|b| b.center())
            .unwrap_or(p);
    r.undo_at(q);
    assert!(r.ui.focused(&r.app).is_some(), "Ctrl+Z reached a box");
    assert_eq!(composer_text(&mut r.app), "", "the sent message came back");
}

#[test]
fn m3_closing_a_folder_tab_drops_the_histories_of_its_boxes() {
    let mut r = Rig::new("m3-tab");
    let other = temp_dir("m3-tab-b");
    r.dirs.push(other.clone());
    r.app.open_path(other);
    r.ticks();
    r.send(Message::Nav(Screen::Messages));
    r.type_into("zz", |a| a.msg_ui.search.contains('z'));
    assert!(!r.app.undo.is_empty());
    let key = r.app.tabs[r.app.active].key;
    r.send(Message::CloseTabConfirmed(key));
    let left: Vec<String> = r.app.undo.ids().collect();
    assert!(left.is_empty(), "kept: {left:?}");
}

// ---- M1: the board keeps every column's scroll offset -------------------------------------------

use crate::board_drag::column_scroll_id;
use crate::model::CardStatus;

fn long_board(tag: &str) -> Rig {
    let mut r = Rig::new(tag);
    r.send(Message::Nav(Screen::Board));
    let board = &mut r.app.floor.as_mut().unwrap().board;
    let base = board.cards[0].clone();
    for (i, st) in CardStatus::ALL.into_iter().enumerate() {
        for n in 0..40 {
            let mut c = base.clone();
            c.id = format!("AMN-{}", 500 + i * 100 + n);
            c.status = st;
            c.title = format!("card {n}");
            board.cards.push(c);
        }
    }
    r.ui.redraw(&mut r.app);
    r
}

fn offsets(r: &mut Rig) -> Vec<f32> {
    CardStatus::ALL
        .into_iter()
        .map(|st| r.ui.offset(&r.app, column_scroll_id(st)).y)
        .collect()
}

/// Scrolls every column to its own offset and returns them.
fn scroll_columns(r: &mut Rig) -> Vec<f32> {
    for (i, st) in CardStatus::ALL.into_iter().enumerate() {
        let p = r.ui.bounds_of(&r.app, column_scroll_id(st)).center();
        r.ui.wheel(&mut r.app, p, -(200.0 + 40.0 * i as f32));
    }
    let o = offsets(r);
    assert!(o.iter().all(|y| *y > 100.0), "scrolled: {o:?}");
    o
}

/// A point on a card in the middle of the Todo column.
fn on_a_card(r: &mut Rig) -> Point {
    r.ui.bounds_of(&r.app, column_scroll_id(CardStatus::Todo))
        .center()
}

#[test]
fn m1_press_drag_release_and_cancel_keep_the_scroll_offsets() {
    let mut r = long_board("m1-drag");
    let want = scroll_columns(&mut r);
    let p = on_a_card(&mut r);

    // Press.
    r.ui.move_to(&mut r.app, p);
    r.ui.press(&mut r.app);
    assert!(r.app.board_drag.drag.is_some(), "the press armed a card");
    r.ui.redraw(&mut r.app);
    assert_eq!(offsets(&mut r), want, "press");
    // Drag start, then over another column.
    r.ui.move_to(&mut r.app, p + iced::Vector::new(3.0, 3.0));
    r.ui.move_to(&mut r.app, p + iced::Vector::new(30.0, 10.0));
    assert!(r.app.board_drag.dragging());
    r.ui.redraw(&mut r.app);
    assert_eq!(offsets(&mut r), want, "drag start");
    // Cancel with Esc (a notice appears).
    let win = r.app.main_win.unwrap();
    r.send(Message::WindowEscape(win));
    assert!(r.app.board_drag.notice.is_some(), "notice shown");
    assert_eq!(offsets(&mut r), want, "cancel with a notice");
    r.ui.release(&mut r.app);
    r.send(Message::BoardDrag(
        crate::board_drag::DragMsg::DismissNotice,
    ));
    assert_eq!(offsets(&mut r), want, "notice dismissed");
    // A click that only selects.
    r.ui.click(&mut r.app, p);
    let _ = r.app.update(Message::WindowDragEnd(win));
    r.ui.redraw(&mut r.app);
    assert!(r.app.board_ui.selected.is_some(), "selected");
    assert_eq!(offsets(&mut r), want, "release after a click");
    // A release of a real drag.
    r.ui.move_to(&mut r.app, p);
    r.ui.press(&mut r.app);
    r.ui.move_to(&mut r.app, p + iced::Vector::new(3.0, 3.0));
    r.ui.move_to(&mut r.app, p + iced::Vector::new(40.0, 10.0));
    r.ui.release(&mut r.app);
    let _ = r.app.update(Message::WindowDragEnd(win));
    r.ui.redraw(&mut r.app);
    assert_eq!(offsets(&mut r), want, "release");
}

#[test]
fn m1_notices_and_the_prd_strip_keep_the_scroll_offsets() {
    let mut r = long_board("m1-notice");
    let want = scroll_columns(&mut r);
    r.app.board_drag.notice = Some("AMN-1 moved elsewhere. Not moved.".into());
    r.ui.redraw(&mut r.app);
    assert_eq!(offsets(&mut r), want, "drop notice");
    r.app.board_drag.notice = None;
    r.ui.redraw(&mut r.app);
    r.app.floor.as_mut().unwrap().board.error = Some("broken".into());
    r.ui.redraw(&mut r.app);
    assert_eq!(offsets(&mut r), want, "tasks.json warning");
    r.app.floor.as_mut().unwrap().board.error = None;
    r.ui.redraw(&mut r.app);
    assert_eq!(offsets(&mut r), want, "warning gone");
}

// ---- M1, other screens: a strip or notice must not rebuild what is below it ---------------------

/// Focuses the first box for which typing changes what `changed` reads.
fn focus_box(r: &mut Rig, changed: impl Fn(&App) -> bool) {
    r.type_into("q", changed);
    assert!(r.ui.focused(&r.app).is_some(), "a box has the focus");
}

#[test]
fn m1_a_prd_list_notice_keeps_the_search_box_focused() {
    let mut r = Rig::new("m1-prdlist");
    r.send(Message::Nav(Screen::Prds));
    focus_box(&mut r, |a| {
        a.prd_ui_active().is_some_and(|u| u.search.contains('q'))
    });
    let fid = r.app.active_floor_id().unwrap();
    r.app.prd_ai.entry(fid).or_default().notice = Some("Draft saved.".into());
    r.ui.redraw(&mut r.app);
    assert!(r.ui.focused(&r.app).is_some(), "the notice took the focus");
}

#[test]
fn m1_a_generate_page_notice_keeps_the_prompt_focused() {
    use crate::prd_ai::PrdAiMsg;
    let mut r = Rig::new("m1-gen");
    r.send(Message::Nav(Screen::Prds));
    r.send(Message::PrdAi(PrdAiMsg::GenOpen));
    let fid = r.app.active_floor_id().unwrap();
    focus_box(&mut r, move |a| {
        a.prd_ai
            .get(&fid)
            .and_then(|s| s.gen.as_ref())
            .is_some_and(|g| g.prompt.text().contains('q'))
    });
    r.app.prd_ai.entry(fid).or_default().notice = Some("The writer is busy.".into());
    r.ui.redraw(&mut r.app);
    assert!(r.ui.focused(&r.app).is_some(), "the notice took the focus");
}

#[test]
fn m1_the_workflow_banner_keeps_the_agents_list_scroll() {
    let mut r = Rig::new("m1-agents");
    r.ui.resize(1600.0, 500.0);
    let agents = &mut r.app.floor.as_mut().unwrap().agents;
    let base = agents.last().unwrap().clone();
    for n in 0..30 {
        let mut a = base.clone();
        a.id = format!("extra-{n}");
        a.name = a.id.clone();
        agents.push(a);
    }
    r.app.floor.as_mut().unwrap().workflow.dismissed = true;
    r.send(Message::Nav(Screen::Agents));
    let body =
        r.ui.scrolls(&r.app)
            .into_iter()
            .map(|s| s.0)
            .max_by(|a, b| a.width.total_cmp(&b.width))
            .expect("the list scrolls");
    r.ui.wheel(&mut r.app, body.center(), -60.0);
    let before: Vec<f32> = r.ui.scrolls(&r.app).iter().map(|s| s.1.y).collect();
    assert!(before.iter().any(|y| *y > 0.0), "scrolled: {before:?}");
    let w = &mut r.app.floor.as_mut().unwrap().workflow;
    w.dismissed = false;
    w.has_any_file = false;
    r.ui.redraw(&mut r.app);
    let after: Vec<f32> = r.ui.scrolls(&r.app).iter().map(|s| s.1.y).collect();
    assert_eq!(after, before);
}

// ---- S2 and S6: AI job news ---------------------------------------------------------------------

fn job_event(
    job: &str,
    kind: crate::ai_job::AiJobKind,
    phase: crate::ai_job::AiJobPhase,
    prd: Option<&str>,
) -> crate::ai_job::AiJobEvent {
    crate::ai_job::AiJobEvent {
        job: job.into(),
        kind,
        phase,
        step: None,
        reason: None,
        temp: None,
        started_at: (phase != crate::ai_job::AiJobPhase::Waiting)
            .then(|| "2026-12-24T01:00:00Z".to_owned()),
        provider: "claude".into(),
        model: "default".into(),
        result: None,
        warnings: Vec::new(),
        prd: prd.map(str::to_owned),
        generate: None,
    }
}

#[test]
fn s2_a_draft_shows_at_once_when_its_reviewer_fails_or_is_cancelled() {
    use crate::ai_job::{AiJobKind, AiJobNote, AiJobPhase};
    for phase in [AiJobPhase::Failed, AiJobPhase::Cancelled] {
        let mut r = Rig::new("s2");
        let fid = r.app.active_floor_id().unwrap();
        // The writer's draft is saved by the engine; the UI has not heard of it yet.
        r.app.backend.send(
            fid,
            crate::bridge::EngineCommand::AiJobStart(Box::new(crate::ai_job::AiJobRequest {
                job: "prw-s2".into(),
                kind: AiJobKind::PrdWrite,
                provider: "claude".into(),
                model: "default".into(),
                input: crate::ai_job::AiJobInput::Generate {
                    prompt: "login page".into(),
                    template: crate::ai_job::TemplateRef::from_code("builtin"),
                    reviewer: None,
                    regenerate_of: None,
                },
            })),
        );
        for _ in 0..400 {
            let _ = r.app.update(Message::Tick);
        }
        r.app.ai_ui.entry(fid).or_default().drafts.clear();
        r.app.apply_ai_job_note(
            fid,
            AiJobNote::Event(Box::new(job_event(
                "prw-s2",
                AiJobKind::PrdWrite,
                phase,
                None,
            ))),
        );
        r.ticks();
        assert!(!r.app.ai_ui[&fid].drafts.is_empty(), "{phase:?}");
    }
}

#[test]
fn s6_a_new_run_removes_the_old_interrupted_job() {
    use crate::ai_job::{AiJobKind, AiJobNote, AiJobPhase, AiJobUi};
    let note = |e| AiJobNote::Event(Box::new(e));
    let mut ui = AiJobUi::default();
    ui.apply(AiJobNote::List(vec![
        job_event("old-w", AiJobKind::PrdWrite, AiJobPhase::Interrupted, None),
        job_event(
            "old-1",
            AiJobKind::PrdReview,
            AiJobPhase::Interrupted,
            Some("PRD-1"),
        ),
        job_event(
            "old-2",
            AiJobKind::PrdReview,
            AiJobPhase::Interrupted,
            Some("PRD-2"),
        ),
    ]));
    // A refused start replaces nothing.
    ui.apply(note(job_event(
        "no",
        AiJobKind::PrdWrite,
        AiJobPhase::Refused,
        None,
    )));
    assert!(ui.jobs.contains_key("old-w"));
    // Run again (it may have to wait for a slot): the old one is gone, others stay.
    ui.apply(note(job_event(
        "new-w",
        AiJobKind::PrdWrite,
        AiJobPhase::Waiting,
        None,
    )));
    assert!(!ui.jobs.contains_key("old-w"));
    ui.apply(note(job_event(
        "new-1",
        AiJobKind::PrdReview,
        AiJobPhase::Running,
        Some("PRD-1"),
    )));
    assert!(!ui.jobs.contains_key("old-1"));
    assert!(ui.jobs.contains_key("old-2"), "another PRD's review stays");
}

// ---- S3: a held restored item says why ----------------------------------------------------------

#[test]
fn s3_a_held_queued_item_shows_why_it_waits() {
    use crate::model::{QueueItem, QueueKind, QueueSource, QueueState, QueueView};
    let mut r = Rig::new("s3");
    r.send(Message::OpenQueue("lead".into()));
    let item = QueueItem {
        bot: None,
        id: "q1".into(),
        source: QueueSource::User,
        who: "you".into(),
        kind: QueueKind::Prompt,
        acts: Vec::new(),
        text: "restored prompt".into(),
        copy_text: None,
        age_secs: 5,
        state: QueueState::Queued,
        confirmed_by: None,
        error: Some("Held: the terminal is still blank.".into()),
        attachments: Vec::new(),
        steer: false,
        prd_id: None,
    };
    r.app.floor.as_mut().unwrap().queues.insert(
        "lead".into(),
        QueueView {
            items: vec![item],
            ..Default::default()
        },
    );
    let texts = r.ui.texts(&r.app);
    assert!(
        texts
            .iter()
            .any(|t| t == "Held: the terminal is still blank."),
        "{texts:?}"
    );
}

// ---- S7: a history review of an older PRD text is stale -----------------------------------------

#[test]
fn s7_a_history_review_of_an_older_prd_text_counts_as_stale() {
    use crate::prd::PrdMsg;
    use crate::prd_ai::ReviewPanel;
    let mut r = Rig::new("s7");
    r.send(Message::Nav(Screen::Prds));
    r.send(Message::Prd(PrdMsg::Open("PRD-1".into())));
    r.ticks();
    let fid = r.app.active_floor_id().unwrap();
    let hash = r.app.prd_ui[&fid].hash.clone().expect("PRD-1 is open");
    let item = |prd_hash: &str, stale: bool| am_engine::PrdReviewItem {
        name: "PRD-1-20261224-010000.md".into(),
        time: "2026-12-24T01:00:00Z".into(),
        provider: "claude".into(),
        model: "default".into(),
        stale,
        prd_hash: prd_hash.into(),
    };
    for (saved, stale_flag, want) in [
        ("an-older-hash", false, true),
        (hash.as_str(), false, false),
        // A report saved before the hash existed keeps its own flag.
        ("", false, false),
        ("", true, true),
    ] {
        r.app.prd_ai.entry(fid).or_default().review = Some(ReviewPanel {
            id: "PRD-1".into(),
            use_draft: false,
            draft_text: String::new(),
            hash: hash.clone(),
            history: vec![item(saved, stale_flag)],
            shown: Some(("PRD-1-20261224-010000.md".into(), "## Gaps".into())),
            job: None,
            diff_open: false,
        });
        assert_eq!(r.app.review_is_stale(fid), want, "{saved:?} {stale_flag}");
        let tagged = r.ui.texts(&r.app).iter().any(|t| t == "stale");
        assert_eq!(tagged, want, "history tag for {saved:?} {stale_flag}");
    }
}

// ---- re-review note: a letter typed into the memory cap box keeps its history ----------------

#[test]
fn a_typed_letter_does_not_clear_the_memory_cap_boxs_history() {
    let mut r = Rig::new("memcap-letter");
    r.send(Message::MemCapOpen);
    let cap = |a: &App| match &a.modal {
        Some(Modal::MemCap(c)) => c.clone(),
        _ => panic!("the cap dialog is closed"),
    };
    let start = cap(&r.app);
    let p = r.type_into("1", |a| cap(a) != start);
    r.ui.type_text(&mut r.app, "x");
    assert!(!cap(&r.app).contains('x'));
    r.undo_at(p);
    assert_eq!(cap(&r.app), start);
}
