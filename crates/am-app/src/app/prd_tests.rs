//! Frontend unit & FakeBackend integration tests for Milestone 25 (M25-F05, plan-m25.md §§7-8).
//!
//! Covers:
//! - PRD CRUD (template + blank), 12-section catalog, custom sections, ### sub-sections,
//!   byte-exact metadata preservation, preview, SHA-256 disk-conflict compare + reload, refused open,
//!   and delete modal with linked-card unlink vs archive.
//! - Composer Normal vs PRD dev mode (Send, Steer, Chat top-level, empty state, archived/done
//!   warning, persistence, and clean prompt history/queue preview).
//! - Strict M24b multi-window isolation across Main, Moved Floor Window, and Pop-out.
//! - Board parent strip, PRD filter, Columns | By PRD view, card assign/clear, New Card modal,
//!   Plan PRD panel & milestone matching, and M24-HF1 external-open guard.

use super::headless_ui::Headed;
use std::path::PathBuf;
use std::sync::Arc;

use iced::widget::text_editor;
use iced::window::Id;

use super::*;
use crate::composer::{ComposerMsg, NoticeKind, SendMode};
use crate::fake::FakeBackend;
use crate::moved_win::{FloorWinMsg, OpenInMainTarget};
use crate::prd::{
    find_plan_milestones, open_prd_external, open_prd_external_with, PrdMsg, PrdStage, PrdStatus,
    PrdStatusFilter, PromptInjectMode,
};
use crate::screens;
use crate::screens::board::{BoardViewMode, UNLINKED_PRD};
use crate::workflow::EditorMode;

fn mk_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "am-m25-fe-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Rig {
    app: App,
    fid: FloorId,
    dir: PathBuf,
}

impl Rig {
    fn new(tag: &str) -> Self {
        let dir = mk_dir(tag);
        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        app.main_win = Some(Id::unique());
        app.win_save = false;
        app.open_path(dir.clone());
        for _ in 0..4 {
            let _ = app.update(Message::Tick);
        }
        let fid = app.active_floor_id().unwrap();
        Self { app, fid, dir }
    }

    fn tick(&mut self) {
        let _ = self.app.update(Message::Tick);
    }

    fn send_prd(&mut self, msg: PrdMsg) {
        let _ = self.app.update(Message::Prd(msg));
        self.tick();
    }

    fn demo_prd(&mut self) -> &mut crate::fake_prd::DemoPrd {
        let fid = self.fid;
        self.app
            .backend
            .as_any_mut()
            .and_then(|a| a.downcast_mut::<FakeBackend>())
            .expect("FakeBackend")
            .prd_mut(fid)
            .unwrap()
    }

    fn ui(&self) -> &crate::prd::PrdUi {
        self.app.prd_ui.get(&self.fid).expect("prd ui")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn prd_empty_state_template_blank_catalog_custom_sub_preview_and_save() {
    let mut rig = Rig::new("crud");
    // Start with 0 PRDs to exercise empty state.
    rig.demo_prd().files.clear();
    rig.app.floor.as_mut().unwrap().prds.items.clear();
    let _ = rig.app.update(Message::Nav(Screen::Prds));
    rig.tick();
    assert!(rig.app.floor.as_ref().unwrap().prds.items.is_empty());
    let _ = screens::prd::view(&rig.app);

    // Create from template via modal -> opens straight in editor with 13 sections (meta + 12 catalog).
    rig.send_prd(PrdMsg::OpenCreateModal(true));
    assert!(matches!(rig.app.modal, Some(Modal::PrdCreate(_))));
    // Empty title validation keeps modal open.
    rig.send_prd(PrdMsg::CreateSubmit);
    assert!(matches!(rig.app.modal, Some(Modal::PrdCreate(_))));

    rig.send_prd(PrdMsg::CreateTitle("SSO & Passkeys".into()));
    rig.send_prd(PrdMsg::CreateOwner("alice".into()));
    rig.send_prd(PrdMsg::CreateMilestone("M26".into()));
    rig.send_prd(PrdMsg::CreateSubmit);
    assert!(rig.app.modal.is_none());
    assert_eq!(rig.app.screen, Screen::Prds);
    assert_eq!(rig.ui().stage, PrdStage::Editing);
    assert_eq!(rig.ui().open_id.as_deref(), Some("PRD-3"));

    let doc = rig.ui().doc.as_ref().unwrap();
    assert_eq!(doc.sections.len(), 15); // 1 meta + 12 catalog + 2 Scope ### sub-sections
    assert!(doc
        .sections
        .iter()
        .any(|s| s.level == 3 && s.title == "In Scope (MVP)"));
    assert!(doc
        .sections
        .iter()
        .any(|s| s.level == 3 && s.title == "Out of Scope / Future Phases"));
    assert!(!rig.ui().is_dirty());

    // Preview mode renders cleanly.
    rig.send_prd(PrdMsg::SetMode(EditorMode::Preview));
    assert!(rig
        .ui()
        .rendered_preview()
        .contains("# PRD-3: SSO & Passkeys"));
    let _ = screens::prd::view(&rig.app);

    // Clean back to list works immediately without dirty confirmation.
    rig.send_prd(PrdMsg::BackToList);
    assert_eq!(rig.ui().stage, PrdStage::List);

    // Create blank PRD -> add from 12-section catalog + custom section + ### sub-section -> save.
    rig.send_prd(PrdMsg::OpenCreateModal(false));
    rig.send_prd(PrdMsg::CreateMode(false));
    rig.send_prd(PrdMsg::CreateTitle("Webhook Replay".into()));
    rig.send_prd(PrdMsg::CreateSubmit);
    assert_eq!(rig.ui().open_id.as_deref(), Some("PRD-4"));
    assert_eq!(rig.ui().doc.as_ref().unwrap().sections.len(), 1);

    rig.send_prd(PrdMsg::ToggleCatalog);
    assert!(rig.ui().catalog_open);
    let _ = screens::prd::view(&rig.app);
    rig.send_prd(PrdMsg::AddCatalogSection("goals_metrics".into()));
    assert!(!rig.ui().catalog_open);
    assert!(rig.ui().is_dirty());

    rig.send_prd(PrdMsg::ToggleCustomForm);
    rig.send_prd(PrdMsg::CustomTitle("Rollout Checklist".into()));
    rig.send_prd(PrdMsg::CustomKind(false));
    rig.send_prd(PrdMsg::AddCustomSection);
    assert!(rig
        .ui()
        .doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .any(|s| s.level == 2 && s.title == "Rollout Checklist"));

    rig.send_prd(PrdMsg::AddSubSection);
    assert!(rig
        .ui()
        .doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .any(|s| s.level == 3));

    // Dirty BackToList prompts confirm_back instead of discarding.
    rig.send_prd(PrdMsg::BackToList);
    assert!(rig.ui().confirm_back);
    let _ = screens::prd::view(&rig.app);
    rig.send_prd(PrdMsg::CancelDiscardBack);
    assert!(!rig.ui().confirm_back);

    // Save persists changes and clears dirty flag.
    rig.send_prd(PrdMsg::MetaStatus(PrdStatus::Active));
    rig.send_prd(PrdMsg::Save);
    assert!(!rig.ui().is_dirty());
    let saved = rig
        .app
        .floor
        .as_ref()
        .unwrap()
        .prds
        .find("PRD-4")
        .expect("PRD-4 in summary list");
    assert_eq!(saved.status, PrdStatus::Active);

    // Editing one body item keeps metadata_changed == false and preserves untouched sections byte-exact.
    let goals_id = rig.ui().doc.as_ref().unwrap().sections[1].id.clone();
    rig.send_prd(PrdMsg::SelectSection(goals_id));
    rig.send_prd(PrdMsg::ListItemEdit(0, "Goal: zero lost webhooks".into()));
    assert!(!rig.ui().metadata_changed());
    assert!(rig.ui().kept_exact_count() >= 1);
    rig.send_prd(PrdMsg::Save);
    assert!(!rig.ui().is_dirty());
}

#[test]
fn prd_conflict_compare_reload_refused_and_delete_unlink_vs_archive() {
    let mut rig = Rig::new("conflict-del");
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    assert_eq!(rig.ui().stage, PrdStage::Editing);

    // Make an edit in UI, then simulate external disk change.
    let sec_id = rig.ui().doc.as_ref().unwrap().sections[1].id.clone();
    rig.send_prd(PrdMsg::SelectSection(sec_id));
    rig.send_prd(PrdMsg::DescAction(text_editor::Action::Edit(
        text_editor::Edit::Paste(Arc::new("UI edit line".into())),
    )));
    rig.demo_prd().simulate_external_edit(
        "PRD-1",
        "# PRD-1: Invoice Totals & VAT Migration\n\n## Executive Summary / Overview\n\nExternal disk edit line\n",
    );

    rig.send_prd(PrdMsg::Save);
    assert!(rig.ui().conflict.is_some());
    rig.send_prd(PrdMsg::ToggleCompare);
    assert!(rig.ui().compare_open);
    let _ = screens::prd::view(&rig.app);

    // Reload clears conflict and picks up disk content.
    rig.send_prd(PrdMsg::Reload);
    assert!(rig.ui().conflict.is_none());
    assert!(rig.ui().raw_text.contains("External disk edit line"));

    // Refused open renders cleanly.
    rig.demo_prd()
        .simulate_refused("PRD-2", "PRD file is too large to edit here");
    rig.send_prd(PrdMsg::Open("PRD-2".into()));
    assert!(matches!(rig.ui().stage, PrdStage::Refused { .. }));
    let _ = screens::prd::view(&rig.app);
    rig.send_prd(PrdMsg::BackToList);
    assert_eq!(rig.ui().stage, PrdStage::List);

    // Status filter + search.
    rig.send_prd(PrdMsg::StatusFilter(PrdStatusFilter::Active));
    rig.send_prd(PrdMsg::Search("Invoice".into()));
    let _ = screens::prd::view(&rig.app);
    rig.send_prd(PrdMsg::StatusFilter(PrdStatusFilter::All));
    rig.send_prd(PrdMsg::Search(String::new()));

    // Delete modal shows exact linked card count; Archive instead keeps links; Delete clears links.
    let linked_before = rig
        .app
        .floor
        .as_ref()
        .unwrap()
        .board
        .cards
        .iter()
        .filter(|c| c.prd.as_deref() == Some("PRD-1"))
        .count();
    assert!(linked_before >= 1);

    rig.send_prd(PrdMsg::OpenDeleteModal("PRD-1".into()));
    match &rig.app.modal {
        Some(Modal::PrdDelete(d)) => assert_eq!(d.linked_cards, linked_before),
        _ => panic!("expected Modal::PrdDelete"),
    }
    let _ = rig.app.view(Id::unique());

    // Archive instead preserves card links and archives PRD-1.
    rig.send_prd(PrdMsg::DeleteArchiveInstead("PRD-1".into()));
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .prds
            .find("PRD-1")
            .unwrap()
            .status,
        PrdStatus::Archived
    );
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .board
            .cards
            .iter()
            .filter(|c| c.prd.as_deref() == Some("PRD-1"))
            .count(),
        linked_before
    );

    // Confirm delete removes PRD-1 and unlinks all linked cards.
    rig.send_prd(PrdMsg::OpenDeleteModal("PRD-1".into()));
    rig.send_prd(PrdMsg::DeleteConfirm("PRD-1".into()));
    assert!(rig.app.floor.as_ref().unwrap().prds.find("PRD-1").is_none());
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .board
            .cards
            .iter()
            .filter(|c| c.prd.as_deref() == Some("PRD-1"))
            .count(),
        0
    );
}

#[test]
fn composer_prd_dev_send_steer_chat_archived_empty_and_persistence() {
    let mut rig = Rig::new("composer");
    let _ = rig.app.update(Message::OpenDetail("api-dev".into()));

    // Normal mode: zero prd_id attached.
    let _ = rig.app.update(Message::Composer(ComposerMsg::Edit(
        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("normal task".into()))),
    )));
    let _ = rig.app.update(Message::Composer(ComposerMsg::Send));
    rig.tick();
    let q_normal = rig.app.floor.as_ref().unwrap().queues["api-dev"]
        .items
        .iter()
        .find(|i| i.text == "normal task")
        .unwrap()
        .clone();
    assert_eq!(q_normal.prd_id, None);

    // Switch to PRD dev mode (defaults to PRD-1 Active).
    let _ = rig.app.update(Message::Composer(ComposerMsg::SetPrdMode(
        PromptInjectMode::PrdDev,
    )));
    rig.tick();
    let pref = rig.app.floor.as_ref().unwrap().prds.pref_for("api-dev");
    assert_eq!(pref.mode, PromptInjectMode::PrdDev);
    assert_eq!(pref.prd_id.as_deref(), Some("PRD-1"));

    // Send in PRD dev mode -> queued with prd_id: Some("PRD-1"), clean text, mode kept after send!
    let _ = rig.app.update(Message::Composer(ComposerMsg::Edit(
        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("implement vat".into()))),
    )));
    let _ = rig.app.update(Message::Composer(ComposerMsg::Send));
    rig.tick();
    let q_prd = rig.app.floor.as_ref().unwrap().queues["api-dev"]
        .items
        .iter()
        .find(|i| i.text == "implement vat")
        .unwrap()
        .clone();
    assert_eq!(q_prd.prd_id.as_deref(), Some("PRD-1"));
    assert!(!q_prd.steer);
    assert!(!q_prd.text.contains("Development Mode"));
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .prds
            .pref_for("api-dev")
            .mode,
        PromptInjectMode::PrdDev,
        "clear_after_send preserves PRD dev mode across turns"
    );

    // Steer in PRD dev mode -> steer: true + prd_id: Some("PRD-1"), SendMode resets to Send, PRD dev kept.
    let _ = rig
        .app
        .update(Message::Composer(ComposerMsg::SetMode(SendMode::Steer)));
    let _ = rig.app.update(Message::Composer(ComposerMsg::Edit(
        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("urgent fix".into()))),
    )));
    let _ = rig.app.update(Message::Composer(ComposerMsg::Send));
    rig.tick();
    let q_steer = rig.app.floor.as_ref().unwrap().queues["api-dev"]
        .items
        .iter()
        .find(|i| i.text == "urgent fix")
        .unwrap()
        .clone();
    assert!(q_steer.steer);
    assert_eq!(q_steer.prd_id.as_deref(), Some("PRD-1"));
    assert_eq!(rig.app.draft_mut("api-dev").mode, SendMode::Send);

    // Queue screen renders PRD badges cleanly.
    let _ = rig.app.update(Message::OpenQueue("api-dev".into()));
    let _ = rig.app.view(Id::unique());

    // Archiving PRD-1 blocks sending in PRD dev mode until switched or set to Normal.
    rig.send_prd(PrdMsg::SetStatus("PRD-1".into(), PrdStatus::Archived));
    let _ = rig.app.update(Message::OpenDetail("api-dev".into()));
    let _ = rig.app.update(Message::Composer(ComposerMsg::Edit(
        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("should block".into()))),
    )));
    let _ = rig.app.update(Message::Composer(ComposerMsg::Send));
    rig.tick();
    assert!(rig.app.floor.as_ref().unwrap().queues["api-dev"]
        .items
        .iter()
        .all(|i| i.text != "should block"));
    assert_eq!(
        rig.app.draft_mut("api-dev").notice.as_ref().map(|n| n.kind),
        Some(NoticeKind::Refused)
    );

    // Switching to Draft PRD-2 unblocks sending.
    let _ = rig
        .app
        .update(Message::Composer(ComposerMsg::PickPrd("PRD-2".into())));
    rig.tick();
    let _ = rig.app.update(Message::Composer(ComposerMsg::Send));
    rig.tick();
    assert!(rig.app.floor.as_ref().unwrap().queues["api-dev"]
        .items
        .iter()
        .any(|i| i.text == "should block" && i.prd_id.as_deref() == Some("PRD-2")));

    // Chat top-level composer in PRD dev mode tags post & wraps routed agent message.
    let _ = rig.app.update(Message::Nav(Screen::Chat));
    rig.tick();
    let _ = rig.app.update(Message::Chat(crate::chat::ChatMsg::Compose(
        "chat".into(),
        ComposerMsg::SetPrdMode(PromptInjectMode::PrdDev),
    )));
    let _ = rig.app.update(Message::Chat(crate::chat::ChatMsg::Compose(
        "chat".into(),
        ComposerMsg::Edit(text_editor::Action::Edit(text_editor::Edit::Paste(
            Arc::new("kick off prd-2".into()),
        ))),
    )));
    let _ = rig.app.update(Message::Chat(crate::chat::ChatMsg::Compose(
        "chat".into(),
        ComposerMsg::Send,
    )));
    rig.tick();
    let chat_post = rig
        .app
        .chat_ui
        .floor(rig.fid)
        .you
        .iter()
        .find(|p| p.body == "kick off prd-2")
        .expect("chat post with clean body");
    assert_eq!(chat_post.prd_id.as_deref(), Some("PRD-2"));
    assert!(rig
        .app
        .floor
        .as_ref()
        .unwrap()
        .messages
        .iter()
        .any(|m| m.body.contains("[PRD-2 Development Mode]") && m.body.contains("kick off prd-2")));

    // Empty state: archive PRD-2 so 0 targetable PRDs remain -> blocked.
    rig.send_prd(PrdMsg::SetStatus("PRD-2".into(), PrdStatus::Done));
    let _ = rig.app.update(Message::OpenDetail("ui-dev".into()));
    let _ = rig.app.update(Message::Composer(ComposerMsg::SetPrdMode(
        PromptInjectMode::PrdDev,
    )));
    rig.tick();
    let _ = rig.app.update(Message::Composer(ComposerMsg::Edit(
        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("blocked empty".into()))),
    )));
    let _ = rig.app.update(Message::Composer(ComposerMsg::Send));
    rig.tick();
    assert!(rig.app.floor.as_ref().unwrap().queues["ui-dev"]
        .items
        .iter()
        .all(|i| i.text != "blocked empty"));
}

#[test]
fn m24b_multi_window_prd_isolation_across_main_moved_and_popout() {
    let dir_a = mk_dir("iso-a");
    let dir_b = mk_dir("iso-b");
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    let main = Id::unique();
    app.main_win = Some(main);
    app.win_save = false;
    app.open_path(dir_a.clone());
    app.open_path(dir_b.clone());
    for _ in 0..4 {
        let _ = app.update(Message::Tick);
    }

    let key_b = app.tabs[1].key;
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();

    // Customize Floor B PRDs so Floor A and Floor B are unmistakably distinct.
    {
        let fake = app
            .backend
            .as_any_mut()
            .and_then(|a| a.downcast_mut::<FakeBackend>())
            .unwrap();
        let prd_b = fake.prd_mut(fid_b).unwrap();
        prd_b.files.clear();
        prd_b.next_id = 1;
    }
    app.backend.send(
        fid_b,
        EngineCommand::PrdCreate {
            title: "Folder B Exclusive Spec".into(),
            owner: "bob".into(),
            target_milestone: "M99".into(),
            from_template: true,
        },
    );
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }

    // Move Tab B to its own window, activate Tab A in Main.
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).expect("moved window").win;
    assert_eq!(app.active_floor_id(), Some(fid_a));

    // Render Moved Window B — must show Folder B Exclusive Spec, NOT Folder A's PRDs.
    let mw_b = app.moved_windows.get(&win_b).unwrap();
    let _ = screens::floor_win::window(&app, mw_b);

    // Toggle PRD dev mode in Moved Window B for "lead".
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Composer(
            "lead".into(),
            ComposerMsg::SetPrdMode(PromptInjectMode::PrdDev),
        ),
    ));
    let _ = app.update(Message::Tick);

    // Floor B's composer_prefs has PrdDev, Floor A's remains Normal!
    let snap_b = app.floor_snapshot_by_id(fid_b).unwrap();
    let snap_a = app.floor_snapshot_by_id(fid_a).unwrap();
    assert_eq!(snap_b.prds.pref_for("lead").mode, PromptInjectMode::PrdDev);
    assert_eq!(
        snap_b
            .prds
            .find(snap_b.prds.pref_for("lead").prd_id.as_deref().unwrap())
            .unwrap()
            .title,
        "Folder B Exclusive Spec"
    );
    assert_eq!(snap_a.prds.pref_for("lead").mode, PromptInjectMode::Normal);

    // Send prompt in Moved Window B -> queues on Floor B only, never Floor A.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Composer(
            "lead".into(),
            ComposerMsg::Edit(text_editor::Action::Edit(text_editor::Edit::Paste(
                Arc::new("window b only prompt".into()),
            ))),
        ),
    ));
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Composer("lead".into(), ComposerMsg::Send),
    ));
    let _ = app.update(Message::Tick);
    assert!(app.floor_snapshot_by_id(fid_b).unwrap().queues["lead"]
        .items
        .iter()
        .any(|i| i.text == "window b only prompt" && i.prd_id.as_deref() == Some("PRD-1")));
    assert!(app
        .floor_snapshot_by_id(fid_a)
        .unwrap()
        .queues
        .get("lead")
        .is_none_or(|q| q.items.iter().all(|i| i.text != "window b only prompt")));

    // Pop-out for Floor B agent renders cleanly using Floor B's PRDs.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::PopOut("api-dev".into()),
    ));
    if let Some(p) = &app.popout {
        let _ = screens::popout::window(&app, p);
    }

    // Open ↗ from Moved Window B rejoins/activates Floor B in Main on Screen::Prds!
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::OpenInMain(OpenInMainTarget::Prd(Some("PRD-1".into()))),
    ));
    let _ = app.update(Message::Tick);
    assert_eq!(app.active_floor_id(), Some(fid_b));
    assert_eq!(app.screen, Screen::Prds);
    assert_eq!(
        app.prd_ui.get(&fid_b).and_then(|u| u.open_id.as_deref()),
        Some("PRD-1")
    );

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn board_and_plan_prd_linkage_and_external_open_guard() {
    let mut rig = Rig::new("board-plan");

    // With PRDs present: Board renders summary strip, filter, Columns | By PRD, detail, new card.
    let _ = rig.app.update(Message::Nav(Screen::Board));
    let _ = screens::board::view(&rig.app);

    let _ = rig.app.update(Message::BoardPrdFilter("PRD-1".into()));
    assert_eq!(rig.app.board_ui.prd_filter, "PRD-1");
    let _ = screens::board::view(&rig.app);

    let _ = rig.app.update(Message::BoardViewMode(BoardViewMode::ByPrd));
    let _ = rig.app.update(Message::BoardTogglePrdGroup("PRD-1".into()));
    let _ = screens::board::view(&rig.app);
    let _ = rig.app.update(Message::BoardTogglePrdGroup("PRD-1".into()));
    let _ = rig
        .app
        .update(Message::BoardViewMode(BoardViewMode::Columns));

    // NewCardOpen pre-populates active PRD filter ("PRD-1").
    let _ = rig.app.update(Message::NewCardOpen);
    match &rig.app.modal {
        Some(Modal::NewCard(c)) => assert_eq!(c.prd.as_deref(), Some("PRD-1")),
        _ => panic!("expected NewCard modal"),
    }
    let _ = rig
        .app
        .update(Message::NewCard(NewCardMsg::Title("SSO Audit Card".into())));
    let _ = rig.app.update(Message::NewCard(NewCardMsg::Submit));
    rig.tick();
    assert!(rig
        .app
        .floor
        .as_ref()
        .unwrap()
        .board
        .cards
        .iter()
        .any(|c| c.title == "SSO Audit Card" && c.prd.as_deref() == Some("PRD-1")));

    // Assign & clear PRD on existing card via BoardPrd.
    let card_id = rig.app.floor.as_ref().unwrap().board.cards[0].id.clone();
    let _ = rig.app.update(Message::BoardSelect(Some(card_id.clone())));
    let _ = rig.app.update(Message::BoardPrd {
        card: card_id.clone(),
        prd: Some("PRD-2".into()),
    });
    rig.tick();
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .board
            .card(&card_id)
            .unwrap()
            .prd
            .as_deref(),
        Some("PRD-2")
    );
    let _ = rig.app.update(Message::BoardPrd {
        card: card_id.clone(),
        prd: None,
    });
    rig.tick();
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .board
            .card(&card_id)
            .unwrap()
            .prd,
        None
    );

    // Filter Unlinked renders cleanly.
    let _ = rig.app.update(Message::BoardPrdFilter(UNLINKED_PRD.into()));
    let _ = screens::board::view(&rig.app);

    // Plan screen PRD panel & milestone matching + Develop with lead.
    let _ = rig.app.update(Message::Nav(Screen::Plan));
    let plan_txt = &rig.app.floor.as_ref().unwrap().plan.text;
    assert_eq!(
        find_plan_milestones(plan_txt, "PRD-1"),
        vec!["M1 | Core Billing (PRD-1)".to_owned()]
    );
    let _ = screens::plan::view(&rig.app);

    let _ = rig.app.update(Message::PlanDevelopWithLead("PRD-1".into()));
    rig.tick();
    assert_eq!(rig.app.screen, Screen::Agents);
    assert_eq!(rig.app.selected.as_deref(), Some("lead"));
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .prds
            .pref_for("lead")
            .prd_id
            .as_deref(),
        Some("PRD-1")
    );

    // Clean 0-PRD state on Board & Plan renders without panicking.
    rig.demo_prd().files.clear();
    rig.app.floor.as_mut().unwrap().prds.items.clear();
    let _ = rig.app.update(Message::Nav(Screen::Board));
    let _ = screens::board::view(&rig.app);
    let _ = rig.app.update(Message::Nav(Screen::Plan));
    let _ = screens::plan::view(&rig.app);

    // M24-HF1 external-open guard: never launches external editor in tests, passes path in prod helper.
    let fake_path = rig.dir.join(".agentmonitor").join("prds").join("PRD-1.md");
    assert!(open_prd_external(&fake_path).is_ok());
    let seen = std::cell::RefCell::new(None);
    open_prd_external_with(&fake_path, &|p| {
        *seen.borrow_mut() = Some(p.to_path_buf());
        Ok(())
    })
    .unwrap();
    assert_eq!(seen.borrow().as_deref(), Some(fake_path.as_path()));
}

#[test]
fn m25r1_template_and_reloaded_prd_add_sections_never_collide_with_section_1() {
    let mut rig = Rig::new("m25r1-sec-id");
    rig.send_prd(PrdMsg::OpenCreateModal(true));
    rig.send_prd(PrdMsg::CreateTitle("Template Collision Spec".into()));
    rig.send_prd(PrdMsg::CreateSubmit);
    assert_eq!(rig.ui().stage, PrdStage::Editing);

    let initial_len = rig.ui().doc.as_ref().unwrap().sections.len();
    assert_eq!(initial_len, 15);
    assert_eq!(
        rig.ui().doc.as_ref().unwrap().sections[1].title,
        "Executive Summary / Overview"
    );
    let sec1_body_before = rig.ui().doc.as_ref().unwrap().sections[1].body.clone();

    // Add a custom section and a catalog section to the 15-section template PRD.
    rig.send_prd(PrdMsg::ToggleCustomForm);
    rig.send_prd(PrdMsg::CustomTitle("Migration Strategy".into()));
    rig.send_prd(PrdMsg::CustomKind(false));
    rig.send_prd(PrdMsg::AddCustomSection);

    let custom_id = rig.ui().selected_sec.clone().unwrap();
    assert_ne!(custom_id, "s1");

    // Edit the newly added custom section's title & body; section 1 must stay untouched.
    rig.send_prd(PrdMsg::SectionTitle("Migration Strategy v2".into()));
    rig.send_prd(PrdMsg::DescAction(text_editor::Action::Edit(
        text_editor::Edit::Paste(Arc::new("Zero-downtime rollout steps.".into())),
    )));

    rig.send_prd(PrdMsg::AddCatalogSection("risks_dependencies".into()));
    let catalog_id = rig.ui().selected_sec.clone().unwrap();
    assert_ne!(catalog_id, "s1");
    assert_ne!(catalog_id, custom_id);

    let doc = rig.ui().doc.as_ref().unwrap();
    let unique_ids: std::collections::HashSet<&str> =
        doc.sections.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(unique_ids.len(), doc.sections.len());

    // Section 1 is still Executive Summary / Overview with its original body.
    assert_eq!(doc.sections[1].title, "Executive Summary / Overview");
    assert_eq!(doc.sections[1].body, sec1_body_before);
    assert!(!doc.sections[1].is_dirty());

    // Custom section holds both title and body edits.
    let custom_sec = doc.sections.iter().find(|s| s.id == custom_id).unwrap();
    assert_eq!(custom_sec.title, "Migration Strategy v2");
    assert_eq!(
        custom_sec.body,
        crate::workflow::SectionBody::Description {
            text: "Zero-downtime rollout steps.".into(),
            kept_verbatim: false,
        }
    );

    // Save and reload via a fresh PrdUi entry (simulating reopening after restart), then add again.
    rig.send_prd(PrdMsg::Save);
    let open_id = rig.ui().open_id.clone().unwrap();
    rig.app.prd_ui.remove(&rig.fid);
    rig.send_prd(PrdMsg::Open(open_id));
    assert!(rig.ui().next_sec_seq >= rig.ui().doc.as_ref().unwrap().sections.len());

    rig.send_prd(PrdMsg::CustomTitle("Post-Reload Section".into()));
    rig.send_prd(PrdMsg::CustomKind(false));
    rig.send_prd(PrdMsg::AddCustomSection);
    let reloaded_doc = rig.ui().doc.as_ref().unwrap();
    let reloaded_unique: std::collections::HashSet<&str> = reloaded_doc
        .sections
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(reloaded_unique.len(), reloaded_doc.sections.len());
}

#[test]
fn m25r2_stale_board_prd_filter_cleared_on_delete_and_normalized_for_archived_or_missing() {
    let mut rig = Rig::new("m25r2-board-filter");

    // 1. Deleting the actively filtered PRD clears board_ui.prd_filter and collapsed_prd_groups.
    let _ = rig.app.update(Message::Nav(Screen::Board));
    let _ = rig.app.update(Message::BoardPrdFilter("PRD-1".into()));
    let _ = rig.app.update(Message::BoardTogglePrdGroup("PRD-1".into()));
    assert_eq!(rig.app.board_ui.prd_filter, "PRD-1");
    assert!(rig.app.board_ui.collapsed_prd_groups.contains("PRD-1"));

    rig.send_prd(PrdMsg::DeleteConfirm("PRD-1".into()));
    assert_eq!(rig.app.board_ui.prd_filter, "");
    assert!(!rig.app.board_ui.collapsed_prd_groups.contains("PRD-1"));

    // 2. ViewCards on an Archived PRD enables show_archived_prds so the dropdown/strip stay in sync.
    rig.send_prd(PrdMsg::SetStatus("PRD-2".into(), PrdStatus::Archived));
    assert!(!rig.app.board_ui.show_archived_prds);
    rig.send_prd(PrdMsg::ViewCards("PRD-2".into()));
    assert_eq!(rig.app.screen, Screen::Board);
    assert_eq!(rig.app.board_ui.prd_filter, "PRD-2");
    assert!(rig.app.board_ui.show_archived_prds);
    let _ = screens::board::view(&rig.app);

    // 3. A stale/missing PRD filter (e.g. from another folder tab) normalizes to "" ("All PRDs")
    // so cards are never hidden behind an "All PRDs" dropdown.
    let _ = rig.app.update(Message::BoardPrdFilter("PRD-999".into()));
    let floor = rig.app.floor.as_ref().unwrap();
    let eff = screens::board::effective_prd_filter(&rig.app.board_ui, &floor.prds.items);
    assert_eq!(eff, "");
    assert!(!floor.board.cards.is_empty());
    assert!(floor
        .board
        .cards
        .iter()
        .all(|c| screens::board::matches(&rig.app.board_ui, c, eff)));
    let _ = screens::board::view(&rig.app);
}

#[test]
fn m25_should_fix_s1_to_s6_regressions() {
    let mut rig = Rig::new("s1-s6");

    // S1: delete_modal looks up actual PrdStatus (renders cleanly for existing PRD).
    rig.send_prd(PrdMsg::OpenDeleteModal("PRD-1".into()));
    assert!(matches!(rig.app.modal, Some(Modal::PrdDelete(_))));
    let _ = rig.app.view(Id::unique());
    let _ = rig.app.update(Message::CloseModal);

    // S2: Toggling Normal -> PrdDev after previously selected PRD became Archived auto-selects
    // an available targetable PRD (PRD-2 Draft) instead of re-selecting archived PRD-1.
    let _ = rig.app.update(Message::OpenDetail("api-dev".into()));
    let _ = rig.app.update(Message::Composer(ComposerMsg::SetPrdMode(
        PromptInjectMode::PrdDev,
    )));
    rig.tick();
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .prds
            .pref_for("api-dev")
            .prd_id
            .as_deref(),
        Some("PRD-1")
    );
    let _ = rig.app.update(Message::Composer(ComposerMsg::SetPrdMode(
        PromptInjectMode::Normal,
    )));
    rig.tick();
    rig.send_prd(PrdMsg::SetStatus("PRD-1".into(), PrdStatus::Archived));
    let _ = rig.app.update(Message::Composer(ComposerMsg::SetPrdMode(
        PromptInjectMode::PrdDev,
    )));
    rig.tick();
    assert_eq!(
        rig.app
            .floor
            .as_ref()
            .unwrap()
            .prds
            .pref_for("api-dev")
            .prd_id
            .as_deref(),
        Some("PRD-2")
    );

    // S6: Locked composer renders prd_context_strip non-interactively without panicking.
    rig.app.draft_mut("api-dev").sending = Some(crate::composer::Sending { files: 0 });
    let _ = rig.app.view(Id::unique());
    rig.app.draft_mut("api-dev").sending = None;

    // S3: Unsaved metadata edits appear immediately in rendered_preview() (and Compare).
    rig.send_prd(PrdMsg::Open("PRD-2".into()));
    rig.send_prd(PrdMsg::MetaTitle("Live Preview Title".into()));
    rig.send_prd(PrdMsg::MetaStatus(PrdStatus::Active));
    let preview = rig.ui().rendered_preview();
    assert!(preview.contains("# PRD-2: Live Preview Title"));
    assert!(preview.contains("- **Status:** Active"));

    // S4: Board Card Detail picker includes "<id> (missing)" when card carries an unknown PRD key.
    let floor = rig.app.floor.as_mut().unwrap();
    let card_id = floor.board.cards[0].id.clone();
    floor.board.cards[0].prd = Some("PRD-99".into());
    let opts = screens::board::prd_pick_options(&floor.prds.items, Some("PRD-99"));
    assert!(opts
        .iter()
        .any(|o| o.id.as_deref() == Some("PRD-99") && o.label == "PRD-99 (missing)"));
    let _ = rig.app.update(Message::BoardSelect(Some(card_id)));
    let _ = rig.app.update(Message::Nav(Screen::Board));
    let _ = screens::board::view(&rig.app);

    // S5: Closing a folder tab prunes its prd_ui state.
    let fid = rig.fid;
    let key = rig.app.tabs[0].key;
    assert!(rig.app.prd_ui.contains_key(&fid));
    let _ = rig.app.close_tab(key);
    assert!(!rig.app.prd_ui.contains_key(&fid));
}

#[test]
fn m26a_duplicate_saved_keeps_original_dirty_draft() {
    let mut rig = Rig::new("duplicate-saved");
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    rig.tick();
    rig.send_prd(PrdMsg::MetaTitle("Unsaved title".into()));
    rig.send_prd(PrdMsg::Duplicate("PRD-1".into()));
    rig.send_prd(PrdMsg::DuplicateSaved);
    for _ in 0..5 {
        rig.tick();
    }
    assert_eq!(rig.ui().open_id.as_deref(), Some("PRD-1"));
    assert_eq!(rig.ui().title_draft, "Unsaved title");
    assert!(rig.ui().is_dirty());
    let copy = rig.demo_prd().files.get("PRD-3").unwrap();
    assert!(copy.meta.title.starts_with("Copy of "));
    assert_eq!(copy.meta.status, PrdStatus::Draft);
}

#[test]
fn m26a_save_conflict_cancels_duplicate_even_after_reload() {
    let mut rig = Rig::new("duplicate-conflict");
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    rig.send_prd(PrdMsg::MetaTitle("Unsaved title".into()));
    rig.demo_prd()
        .simulate_external_edit("PRD-1", "# External edit\n");
    rig.send_prd(PrdMsg::Duplicate("PRD-1".into()));
    rig.send_prd(PrdMsg::DuplicateAfterSave);
    assert!(rig.ui().conflict.is_some());
    assert!(rig.ui().extended.duplicate.is_none());
    rig.send_prd(PrdMsg::Reload);
    for _ in 0..5 {
        rig.tick();
    }
    assert!(!rig.demo_prd().files.contains_key("PRD-3"));
}

#[test]
fn m26a_template_preview_and_custom_creation_use_fresh_metadata() {
    let mut rig = Rig::new("template");
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    rig.send_prd(PrdMsg::TemplateFromPrd);
    rig.send_prd(PrdMsg::TemplateName("Reusable".into()));
    rig.send_prd(PrdMsg::TemplatePreview);
    assert!(rig.ui().extended.template_preview.is_some());
    rig.send_prd(PrdMsg::TemplateSave);
    for _ in 0..3 {
        rig.tick();
    }
    let id = rig.ui().extended.templates[0].id.clone();
    rig.send_prd(PrdMsg::TemplateClose);
    rig.send_prd(PrdMsg::BackToList);
    rig.send_prd(PrdMsg::OpenCreateModal(true));
    rig.send_prd(PrdMsg::CreateCustom(id));
    rig.send_prd(PrdMsg::CreateTitle("Fresh title".into()));
    rig.send_prd(PrdMsg::CreateOwner("new-owner".into()));
    rig.send_prd(PrdMsg::CreateSubmit);
    for _ in 0..3 {
        rig.tick();
    }
    assert_eq!(rig.ui().open_id.as_deref(), Some("PRD-3"));
    assert_eq!(rig.ui().owner_draft, "new-owner");
    assert_eq!(rig.ui().title_draft, "Fresh title");
}

#[test]
fn m26a_gallery_rejects_stale_inventory_reply_and_inserts_image_markdown() {
    let mut rig = Rig::new("gallery");
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    rig.send_prd(PrdMsg::ImportImages(vec![PathBuf::from("example.png")]));
    for _ in 0..3 {
        rig.tick();
    }
    let key = rig.ui().extended.inventory.as_ref().unwrap().assets[0]
        .key
        .clone();
    let sec = rig
        .ui()
        .doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .find(|s| matches!(s.body, crate::workflow::SectionBody::Description { .. }) && s.level > 0)
        .unwrap()
        .id
        .clone();
    rig.send_prd(PrdMsg::SelectSection(sec));
    rig.send_prd(PrdMsg::InsertImage(key.clone()));
    assert!(rig
        .ui()
        .rendered_preview()
        .contains(&format!("assets/PRD-1/{key}")));
    let stale = am_engine::PrdAssetInventory {
        id: "PRD-1".into(),
        revision: "stale".into(),
        prd_revision: "stale".into(),
        assets: vec![],
    };
    rig.app.apply_prd_note(
        rig.fid,
        crate::prd::PrdNote::Extended(am_engine::PrdEvent::Assets {
            request_id: 0,
            inventory: stale,
            errors: vec![],
        }),
    );
    assert_eq!(
        rig.ui().extended.inventory.as_ref().unwrap().assets.len(),
        1
    );
}

// ---- M27 F4: templates with subsections, Delete at the top, built-in read-only ----

/// Saves a template made of `text` through the UI and returns its id.
fn save_template(rig: &mut Rig, name: &str, text: &str) -> String {
    rig.send_prd(PrdMsg::TemplateNew);
    rig.app
        .prd_ui
        .get_mut(&rig.fid)
        .unwrap()
        .extended
        .load_template_text(text);
    rig.send_prd(PrdMsg::TemplateName(name.into()));
    rig.send_prd(PrdMsg::TemplatePreview);
    rig.send_prd(PrdMsg::TemplateSave);
    for _ in 0..3 {
        rig.tick();
    }
    rig.ui()
        .extended
        .templates
        .iter()
        .find(|t| t.name == name)
        .expect("template saved")
        .id
        .clone()
}

#[test]
fn m27_a4_old_template_without_subsection_count_loads_and_creates_a_prd() {
    let mut rig = Rig::new("m27-tpl-old");
    let id = save_template(&mut rig, "Old", "## Overview\n\nOld body.\n");
    // An entry written before M27 has no subsectionCount: it reads 0.
    let entry: am_engine::PrdTemplateEntry = serde_json::from_value(serde_json::json!({
        "id": "tpl-old", "name": "Old", "sectionCount": 1, "sha256": "x", "revision": "r"
    }))
    .unwrap();
    assert_eq!(entry.subsection_count, 0);
    rig.send_prd(PrdMsg::ManageTemplates);
    rig.send_prd(PrdMsg::TemplateOpen(id.clone()));
    assert!(rig.ui().extended.template_doc.is_some());
    rig.send_prd(PrdMsg::TemplateClose);
    rig.send_prd(PrdMsg::BackToList);
    rig.send_prd(PrdMsg::OpenCreateModal(true));
    rig.send_prd(PrdMsg::CreateCustom(id));
    rig.send_prd(PrdMsg::CreateTitle("From old".into()));
    rig.send_prd(PrdMsg::CreateOwner("o".into()));
    rig.send_prd(PrdMsg::CreateSubmit);
    for _ in 0..3 {
        rig.tick();
    }
    assert!(rig.ui().open_id.is_some());
}

#[test]
fn m27_a4_added_subsection_survives_save_reopen_and_creating_a_prd() {
    let mut rig = Rig::new("m27-tpl-sub");
    rig.send_prd(PrdMsg::ManageTemplates);
    rig.send_prd(PrdMsg::TemplateNew);
    rig.send_prd(PrdMsg::TemplateName("With subs".into()));
    // "## Overview" is selected; add a subsection under it.
    let first = rig
        .ui()
        .extended
        .template_doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .position(|s| s.level == 2)
        .unwrap();
    rig.send_prd(PrdMsg::TemplateSelectSection(first));
    rig.send_prd(PrdMsg::TemplateAddSubsection);
    let ext = &rig.ui().extended;
    let doc = ext.template_doc.as_ref().unwrap();
    let sel = ext.template_section.unwrap();
    assert_eq!(doc.sections[sel].level, 3);
    assert_eq!(doc.sections[sel - 1].level, 2);
    rig.send_prd(PrdMsg::TemplateSectionTitle("Why now".into()));
    assert!(rig
        .ui()
        .extended
        .template_text
        .text()
        .contains("### Why now"));
    rig.send_prd(PrdMsg::TemplatePreview);
    rig.send_prd(PrdMsg::TemplateSave);
    for _ in 0..3 {
        rig.tick();
    }
    let entry = rig
        .ui()
        .extended
        .templates
        .iter()
        .find(|t| t.name == "With subs")
        .unwrap()
        .clone();
    assert_eq!(entry.subsection_count, 1);
    // Reopen: the subsection is a ### under its ##.
    rig.send_prd(PrdMsg::TemplateOpen(entry.id.clone()));
    let doc = rig.ui().extended.template_doc.as_ref().unwrap();
    let at = doc
        .sections
        .iter()
        .position(|s| s.title == "Why now")
        .unwrap();
    assert_eq!(doc.sections[at].level, 3);
    assert_eq!(doc.sections[at - 1].level, 2);
    // Create a PRD from it: the ### carries over.
    rig.send_prd(PrdMsg::TemplateClose);
    rig.send_prd(PrdMsg::BackToList);
    rig.send_prd(PrdMsg::OpenCreateModal(true));
    rig.send_prd(PrdMsg::CreateCustom(entry.id));
    rig.send_prd(PrdMsg::CreateTitle("Has sub".into()));
    rig.send_prd(PrdMsg::CreateOwner("o".into()));
    rig.send_prd(PrdMsg::CreateSubmit);
    for _ in 0..3 {
        rig.tick();
    }
    let preview = rig.ui().rendered_preview();
    assert!(preview.contains("### Why now"), "{preview}");
}

#[test]
fn m27_a4_removing_a_section_with_subsections_asks_first() {
    let mut rig = Rig::new("m27-tpl-remove");
    rig.send_prd(PrdMsg::ManageTemplates);
    rig.send_prd(PrdMsg::TemplateNew);
    rig.app
        .prd_ui
        .get_mut(&rig.fid)
        .unwrap()
        .extended
        .load_template_text("## A\n\n### A1\n\n### A2\n\n## B\n");
    let a = rig
        .ui()
        .extended
        .template_doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .position(|s| s.title == "A")
        .unwrap();
    rig.send_prd(PrdMsg::TemplateSelectSection(a));
    rig.send_prd(PrdMsg::TemplateRemoveSection);
    // Nothing is removed yet; the page asks.
    assert!(rig.ui().extended.template_remove_confirm);
    assert!(rig
        .ui()
        .extended
        .template_doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .any(|s| s.title == "A1"));
    rig.send_prd(PrdMsg::TemplateRemoveCancel);
    assert!(!rig.ui().extended.template_remove_confirm);
    assert!(rig
        .ui()
        .extended
        .template_doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .any(|s| s.title == "A"));
    rig.send_prd(PrdMsg::TemplateRemoveSection);
    rig.send_prd(PrdMsg::TemplateRemoveConfirm);
    let titles: Vec<_> = rig
        .ui()
        .extended
        .template_doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .map(|s| s.title.clone())
        .collect();
    assert!(
        !titles.iter().any(|t| t == "A" || t == "A1" || t == "A2"),
        "{titles:?}"
    );
    assert!(titles.iter().any(|t| t == "B"));
    // A section without subsections goes at once.
    let b = titles.iter().position(|t| t == "B").unwrap();
    rig.send_prd(PrdMsg::TemplateSelectSection(b));
    rig.send_prd(PrdMsg::TemplateRemoveSection);
    assert!(!rig.ui().extended.template_remove_confirm);
}

#[test]
fn m27_a4_delete_template_confirms_cancel_keeps_and_prds_stay() {
    let mut rig = Rig::new("m27-tpl-delete");
    rig.send_prd(PrdMsg::ManageTemplates);
    let id = save_template(&mut rig, "Doomed", "## Overview\n\nBody.\n");
    rig.send_prd(PrdMsg::TemplateOpen(id.clone()));
    // The built-in template has no Delete: asking is ignored.
    rig.send_prd(PrdMsg::TemplateOpenBuiltin);
    assert!(rig.ui().extended.template_builtin);
    rig.send_prd(PrdMsg::TemplateDelete);
    assert!(rig.app.modal.is_none());
    rig.send_prd(PrdMsg::TemplateOpen(id.clone()));
    rig.tick();
    assert!(!rig.ui().extended.template_builtin);
    // Delete opens a dialog naming the template; Cancel keeps everything.
    rig.send_prd(PrdMsg::TemplateDelete);
    assert!(matches!(
        &rig.app.modal,
        Some(Modal::PrdTemplateDelete(n)) if n == "Doomed"
    ));
    let _ = screens::prd_templates::delete_modal(&rig.app, "Doomed");
    rig.send_prd(PrdMsg::TemplateCancelDelete);
    assert!(rig.app.modal.is_none());
    assert!(rig.ui().extended.templates.iter().any(|t| t.id == id));
    // A PRD made from the template stays after the template is deleted.
    rig.send_prd(PrdMsg::TemplateClose);
    rig.send_prd(PrdMsg::BackToList);
    rig.send_prd(PrdMsg::OpenCreateModal(true));
    rig.send_prd(PrdMsg::CreateCustom(id.clone()));
    rig.send_prd(PrdMsg::CreateTitle("Kept".into()));
    rig.send_prd(PrdMsg::CreateOwner("o".into()));
    rig.send_prd(PrdMsg::CreateSubmit);
    for _ in 0..3 {
        rig.tick();
    }
    let made = rig.ui().open_id.clone().expect("PRD created");
    rig.send_prd(PrdMsg::BackToList);
    rig.send_prd(PrdMsg::ManageTemplates);
    rig.send_prd(PrdMsg::TemplateOpen(id.clone()));
    rig.send_prd(PrdMsg::TemplateDelete);
    rig.send_prd(PrdMsg::TemplateConfirmDelete);
    for _ in 0..3 {
        rig.tick();
    }
    assert!(rig.app.modal.is_none());
    assert!(!rig.ui().extended.templates.iter().any(|t| t.id == id));
    assert!(rig.demo_prd().files.contains_key(&made));
}

#[test]
fn m27_a4_delete_refused_by_a_revision_conflict_says_so_and_refreshes() {
    let mut rig = Rig::new("m27-tpl-conflict");
    rig.send_prd(PrdMsg::ManageTemplates);
    let id = save_template(&mut rig, "Shared", "## Overview\n");
    rig.send_prd(PrdMsg::TemplateOpen(id.clone()));
    // Someone else changed the template: the revision the page holds is stale.
    rig.app
        .prd_ui
        .get_mut(&rig.fid)
        .unwrap()
        .extended
        .template
        .as_mut()
        .unwrap()
        .entry
        .revision = "stale-revision".into();
    rig.send_prd(PrdMsg::TemplateDelete);
    rig.send_prd(PrdMsg::TemplateConfirmDelete);
    for _ in 0..3 {
        rig.tick();
    }
    assert!(rig.app.modal.is_none());
    let error = rig.ui().extended.template_delete_error.clone();
    assert!(error.is_some_and(|e| e.contains("changed elsewhere")));
    assert!(!rig.ui().extended.template_delete);
}

// ---- M27 F3: PRD review with AI and AI Assisted PRD Generation ----

fn pick_logged_in(rig: &mut Rig, which: crate::ai_job::AiUse) {
    use crate::ai_job::AiJobMsg;
    let (provider, model) = rig
        .app
        .providers
        .iter()
        .find(|p| p.login == crate::model::LoginState::LoggedIn && !p.models.is_empty())
        .map(|p| (p.cfg.provider, p.models[0].clone()))
        .expect("demo logged-in provider");
    let _ = rig
        .app
        .update(Message::AiJob(AiJobMsg::PickProvider(which, provider)));
    let _ = rig
        .app
        .update(Message::AiJob(AiJobMsg::PickModel(which, model)));
}

fn send_ai(rig: &mut Rig, m: crate::prd_ai::PrdAiMsg) {
    let _ = rig.app.update(Message::PrdAi(m));
    rig.tick();
}

fn run_ticks(rig: &mut Rig, n: usize) {
    for _ in 0..n {
        rig.tick();
    }
}

fn ai_state(rig: &Rig) -> &crate::prd_ai::PrdAiUi {
    rig.app.prd_ai.get(&rig.fid).expect("prd ai state")
}

#[test]
fn m27_a2_review_is_offered_in_the_list_and_editor_and_runs_to_a_report() {
    use crate::ai_job::AiUse;
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new("m27-prd-review");
    pick_logged_in(&mut rig, AiUse::PrdReview);
    // From a list row: the PRD opens, then the panel.
    send_ai(&mut rig, PrdAiMsg::ReviewRow("PRD-1".into()));
    run_ticks(&mut rig, 3);
    assert_eq!(
        ai_state(&rig).review.as_ref().map(|p| p.id.as_str()),
        Some("PRD-1")
    );
    assert!(!ai_state(&rig).review.as_ref().unwrap().use_draft);
    // The panel and the editor button render.
    let _ = screens::prd_ai::review_panel(&rig.app, rig.ui());
    send_ai(&mut rig, PrdAiMsg::ReviewStart);
    run_ticks(&mut rig, 200);
    let job = ai_state(&rig).review.as_ref().unwrap().job.clone().unwrap();
    let ev = rig.app.ai_ui[&rig.fid].jobs[&job].clone();
    assert_eq!(ev.phase, crate::ai_job::AiJobPhase::Completed);
    assert!(ev.result.unwrap().markdown.contains("## Gaps"));
    // The history lists the saved report and opens it.
    let history = ai_state(&rig).review.as_ref().unwrap().history.clone();
    assert_eq!(history.len(), 1);
    send_ai(
        &mut rig,
        PrdAiMsg::ReviewOpenHistory(history[0].name.clone()),
    );
    assert!(ai_state(&rig).review.as_ref().unwrap().shown.is_some());
}

#[test]
fn m27_a2_second_prd_review_is_refused_while_one_runs_but_a_workflow_review_is_not() {
    use crate::ai_job::{AiJobKind, AiUse};
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new("m27-prd-review-two");
    pick_logged_in(&mut rig, AiUse::PrdReview);
    send_ai(&mut rig, PrdAiMsg::ReviewRow("PRD-1".into()));
    run_ticks(&mut rig, 3);
    send_ai(&mut rig, PrdAiMsg::ReviewStart);
    run_ticks(&mut rig, 12);
    assert!(rig.app.ai_ui[&rig.fid]
        .active(AiJobKind::PrdReview)
        .is_some());
    // The UI does not even send a second start (Review is off and the start is ignored)...
    let before = rig.app.ai_ui[&rig.fid].jobs.len();
    send_ai(&mut rig, PrdAiMsg::ReviewStart);
    run_ticks(&mut rig, 3);
    assert_eq!(rig.app.ai_ui[&rig.fid].jobs.len(), before);
    // ...and a workflow review is a different slot: it is not blocked by the PRD review.
    assert!(rig.app.ai_ui[&rig.fid]
        .active(AiJobKind::WorkflowReview)
        .is_none());
}

#[test]
fn m27_a2_unsaved_edits_ask_which_version_and_a_rewrite_loads_as_an_unsaved_draft() {
    use crate::ai_job::AiUse;
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new("m27-prd-rewrite");
    pick_logged_in(&mut rig, AiUse::PrdReview);
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    for _ in 0..3 {
        rig.tick();
    }
    rig.send_prd(PrdMsg::MetaOwner("someone-new".into()));
    assert!(rig.ui().is_dirty());
    send_ai(&mut rig, PrdAiMsg::ReviewAsk);
    // A dirty editor asks first.
    assert!(matches!(rig.app.modal, Some(Modal::PrdAi)));
    assert!(ai_state(&rig).ask.is_some());
    let _ = screens::prd_ai::modal(&rig.app);
    send_ai(&mut rig, PrdAiMsg::ReviewSource(true));
    assert!(rig.app.modal.is_none());
    assert!(ai_state(&rig).review.as_ref().unwrap().use_draft);
    send_ai(&mut rig, PrdAiMsg::ReviewStart);
    run_ticks(&mut rig, 200);
    let saved_before = rig.demo_prd().files["PRD-1"].text.clone();
    // The rewrite diff opens, then loads into the editor as an unsaved draft.
    send_ai(&mut rig, PrdAiMsg::ReviewDiff(true));
    let _ = screens::prd_ai::review_panel(&rig.app, rig.ui());
    send_ai(&mut rig, PrdAiMsg::ReviewLoadRewrite);
    assert!(ai_state(&rig).review.is_none());
    assert!(rig.ui().is_dirty());
    assert!(rig
        .ui()
        .rendered_preview()
        .contains("Demo goal with a metric"));
    // The PRD file is unchanged until Save.
    assert_eq!(rig.demo_prd().files["PRD-1"].text, saved_before);
    rig.send_prd(PrdMsg::Save);
    run_ticks(&mut rig, 3);
    assert!(rig.demo_prd().files["PRD-1"]
        .text
        .contains("Demo goal with a metric"));
}

#[test]
fn m27_a3_generation_writes_a_draft_that_is_not_a_prd_until_accepted() {
    use crate::ai_job::AiUse;
    use crate::prd_ai::{GenTemplate, PrdAiMsg};
    let mut rig = Rig::new("m27-prd-gen");
    pick_logged_in(&mut rig, AiUse::PrdWriter);
    pick_logged_in(&mut rig, AiUse::PrdReviewer);
    send_ai(&mut rig, PrdAiMsg::GenOpen);
    let _ = screens::prd_ai::generate_page(&rig.app);
    // No text: Generate does nothing.
    send_ai(&mut rig, PrdAiMsg::GenStart);
    assert!(rig
        .app
        .ai_ui
        .get(&rig.fid)
        .is_none_or(|a| a.jobs.is_empty()));
    let area = rig
        .app
        .prd_ai
        .get_mut(&rig.fid)
        .unwrap()
        .gen
        .as_mut()
        .unwrap();
    area.prompt = text_editor::Content::with_text("Sign in with a passkey");
    send_ai(&mut rig, PrdAiMsg::GenTemplate(GenTemplate::Blank));
    let prds_before = rig.app.floor.as_ref().unwrap().prds.items.len();
    send_ai(&mut rig, PrdAiMsg::GenStart);
    run_ticks(&mut rig, 400);
    // The draft shows under AI drafts, reviewed, and nothing joined the PRD list.
    let drafts = rig.app.ai_ui[&rig.fid].drafts.clone();
    assert_eq!(drafts.len(), 1);
    assert!(drafts[0].review.is_some());
    assert_eq!(
        rig.app.floor.as_ref().unwrap().prds.items.len(),
        prds_before
    );
    assert!(screens::prd_ai::drafts_strip(&rig.app).is_some());
    // Preview with the review notes and the reviewer's revision.
    send_ai(&mut rig, PrdAiMsg::DraftOpen(drafts[0].draft.clone()));
    let _ = screens::prd_ai::preview_page(&rig.app);
    let writer_text = rig.app.draft_text(rig.fid);
    send_ai(&mut rig, PrdAiMsg::DraftApplyRevision(true));
    assert_ne!(rig.app.draft_text(rig.fid), writer_text);
    assert!(rig.app.draft_text(rig.fid).contains("with a metric"));
    send_ai(&mut rig, PrdAiMsg::DraftApplyRevision(false));
    assert_eq!(rig.app.draft_text(rig.fid), writer_text);
}

#[test]
fn m27_a3_accept_creates_the_next_prd_with_the_same_sections_and_removes_the_draft() {
    use crate::ai_job::AiUse;
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new("m27-prd-accept");
    pick_logged_in(&mut rig, AiUse::PrdWriter);
    send_ai(&mut rig, PrdAiMsg::GenOpen);
    rig.app
        .prd_ai
        .get_mut(&rig.fid)
        .unwrap()
        .gen
        .as_mut()
        .unwrap()
        .prompt = text_editor::Content::with_text("Passkeys");
    send_ai(&mut rig, PrdAiMsg::GenNoReview(true));
    send_ai(&mut rig, PrdAiMsg::GenStart);
    run_ticks(&mut rig, 400);
    let draft = rig.app.ai_ui[&rig.fid].drafts[0].clone();
    assert!(draft.review.is_none());
    send_ai(&mut rig, PrdAiMsg::DraftOpen(draft.draft.clone()));
    send_ai(&mut rig, PrdAiMsg::AcceptOpen);
    // The title is suggested; owner and milestone are asked.
    let form = ai_state(&rig).accept.clone().unwrap();
    assert_eq!(form.title, "Demo generated PRD");
    let _ = screens::prd_ai::modal(&rig.app);
    send_ai(&mut rig, PrdAiMsg::AcceptOwner("lead".into()));
    send_ai(&mut rig, PrdAiMsg::AcceptMilestone("M27".into()));
    let next = format!("PRD-{}", rig.demo_prd().files.len() + 1);
    send_ai(&mut rig, PrdAiMsg::AcceptConfirm);
    run_ticks(&mut rig, 5);
    let file = rig.demo_prd().files.get(&next).cloned().expect("new PRD");
    assert_eq!(file.meta.owner, "lead");
    assert_eq!(file.meta.target_milestone, "M27");
    // Sections and the ### subsection match the preview.
    assert!(file.text.contains("## Goal") && file.text.contains("### Why"));
    assert!(file.text.contains("## Requirements"));
    // The draft is gone, the PRD is open in the editor, the dialog closed.
    assert!(rig.app.ai_ui[&rig.fid].drafts.is_empty());
    assert!(ai_state(&rig).preview.is_none());
    assert!(rig.app.modal.is_none());
    assert_eq!(rig.ui().open_id.as_deref(), Some(next.as_str()));
}

#[test]
fn m27_a3_discard_asks_first_and_edit_text_is_what_gets_accepted() {
    use crate::ai_job::AiUse;
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new("m27-prd-discard");
    pick_logged_in(&mut rig, AiUse::PrdWriter);
    send_ai(&mut rig, PrdAiMsg::GenOpen);
    rig.app
        .prd_ai
        .get_mut(&rig.fid)
        .unwrap()
        .gen
        .as_mut()
        .unwrap()
        .prompt = text_editor::Content::with_text("Audit log export");
    send_ai(&mut rig, PrdAiMsg::GenNoReview(true));
    send_ai(&mut rig, PrdAiMsg::GenStart);
    run_ticks(&mut rig, 400);
    let draft = rig.app.ai_ui[&rig.fid].drafts[0].draft.clone();
    send_ai(&mut rig, PrdAiMsg::DraftOpen(draft.clone()));
    // Edit: the text can be changed, and Accept sends the edited text.
    send_ai(&mut rig, PrdAiMsg::DraftEdit);
    assert!(ai_state(&rig).preview.as_ref().unwrap().edit.is_some());
    rig.app
        .prd_ai
        .get_mut(&rig.fid)
        .unwrap()
        .preview
        .as_mut()
        .unwrap()
        .edit = Some(text_editor::Content::with_text("## Only\n\nMy words.\n"));
    assert_eq!(rig.app.draft_text(rig.fid), "## Only\n\nMy words.\n");
    let _ = screens::prd_ai::preview_page(&rig.app);
    // Regenerate opens its dialog; cancel closes it.
    send_ai(&mut rig, PrdAiMsg::RegenOpen);
    assert!(ai_state(&rig).regen.is_some());
    send_ai(&mut rig, PrdAiMsg::DialogCancel);
    assert!(ai_state(&rig).regen.is_none() && rig.app.modal.is_none());
    // Discard asks; cancel keeps the draft; confirm removes it.
    send_ai(&mut rig, PrdAiMsg::DiscardAsk);
    assert!(ai_state(&rig).discard.is_some());
    let _ = screens::prd_ai::modal(&rig.app);
    send_ai(&mut rig, PrdAiMsg::DialogCancel);
    assert_eq!(rig.app.ai_ui[&rig.fid].drafts.len(), 1);
    send_ai(&mut rig, PrdAiMsg::DiscardAsk);
    send_ai(&mut rig, PrdAiMsg::DiscardConfirm);
    run_ticks(&mut rig, 3);
    assert!(rig.app.ai_ui[&rig.fid].drafts.is_empty());
    assert!(ai_state(&rig).preview.is_none());
}

/// v0.2.3: the finished generation page opens the draft's preview itself.
#[test]
fn a_finished_generation_offers_open_preview_on_its_own_page() {
    use crate::ai_job::{AiJobPhase, AiUse};
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new("v023-gen-preview");
    pick_logged_in(&mut rig, AiUse::PrdWriter);
    pick_logged_in(&mut rig, AiUse::PrdReviewer);
    send_ai(&mut rig, PrdAiMsg::GenOpen);
    let mut ui = headed_prd(&mut rig);
    let shows =
        |ui: &mut Headed, rig: &Rig, want: &str| ui.texts(&rig.app).iter().any(|t| t == want);
    rig.app
        .prd_ai
        .get_mut(&rig.fid)
        .unwrap()
        .gen
        .as_mut()
        .unwrap()
        .prompt = text_editor::Content::with_text("Passkeys");
    send_ai(&mut rig, PrdAiMsg::GenStart);
    ui.redraw(&mut rig.app);
    assert!(!shows(&mut ui, &rig, "Open preview"), "still running");
    run_ticks(&mut rig, 400);
    ui.redraw(&mut rig.app);
    assert!(shows(&mut ui, &rig, "The draft is written and reviewed."));

    // A review that was cancelled leaves the writer's draft, named after the job.
    let fid = rig.fid;
    let job = ai_state(&rig).gen.as_ref().unwrap().job.clone().unwrap();
    let kept = rig.app.ai_ui[&fid].drafts.clone();
    let done = rig.app.ai_ui[&fid].jobs[&job].clone();
    let state = rig.app.ai_ui.get_mut(&fid).unwrap();
    state.drafts[0].draft = job.clone();
    state.drafts[0].review = None;
    let e = state.jobs.get_mut(&job).unwrap();
    e.phase = AiJobPhase::Cancelled;
    e.result = None;
    ui.redraw(&mut rig.app);
    assert!(shows(
        &mut ui,
        &rig,
        "The draft is written, but its review did not finish."
    ));
    assert!(shows(&mut ui, &rig, "Open preview"));

    // A discarded draft leaves no button behind.
    rig.app.ai_ui.get_mut(&fid).unwrap().drafts.clear();
    ui.redraw(&mut rig.app);
    assert!(!shows(&mut ui, &rig, "Open preview"));

    let state = rig.app.ai_ui.get_mut(&fid).unwrap();
    state.drafts = kept.clone();
    state.jobs.insert(job, done);
    ui.redraw(&mut rig.app);
    ui.click_text(&mut rig.app, "Open preview");
    assert_eq!(
        ai_state(&rig).preview.as_ref().unwrap().draft,
        kept[0].draft
    );
    assert!(shows(&mut ui, &rig, "Review notes"));
}

#[test]
fn m27_a3_a_failed_writer_keeps_the_users_text() {
    use crate::ai_job::{AiJobPhase, AiUse};
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new("m27-prd-gen-fail");
    pick_logged_in(&mut rig, AiUse::PrdWriter);
    send_ai(&mut rig, PrdAiMsg::GenOpen);
    rig.app
        .prd_ai
        .get_mut(&rig.fid)
        .unwrap()
        .gen
        .as_mut()
        .unwrap()
        .prompt = text_editor::Content::with_text("please fail this one");
    send_ai(&mut rig, PrdAiMsg::GenNoReview(true));
    send_ai(&mut rig, PrdAiMsg::GenStart);
    run_ticks(&mut rig, 400);
    let job = ai_state(&rig).gen.as_ref().unwrap().job.clone().unwrap();
    assert_eq!(rig.app.ai_ui[&rig.fid].jobs[&job].phase, AiJobPhase::Failed);
    // The page and the user's request are still there; no draft was made.
    assert_eq!(
        ai_state(&rig).gen.as_ref().unwrap().prompt.text().trim(),
        "please fail this one"
    );
    assert!(rig.app.ai_ui[&rig.fid].drafts.is_empty());
    let _ = screens::prd_ai::generate_page(&rig.app);
}

// ---- M27 F7 integration (AMN-183): programmatic changes are one undo step, scopes end ----

fn undo_editor_step(rig: &mut Rig, id: String, redo: bool, current: String) {
    let _ = rig.app.update(Message::Undo(crate::undo::UndoMsg::Step {
        id,
        redo,
        current,
    }));
}

/// The PRD screen in a headless window, tall enough that no box is scrolled out.
fn headed_prd(rig: &mut Rig) -> Headed {
    rig.app.screen = Screen::Prds;
    let mut ui = Headed::new(&mut rig.app);
    ui.resize(1600.0, 2000.0);
    ui.redraw(&mut rig.app);
    ui
}

/// Opens PRD-1, runs a review and loads its rewrite into the editor (`before_load` runs first).
fn load_prd_rewrite(tag: &str, before_load: impl FnOnce(&mut Rig, &mut Headed)) -> (Rig, Headed) {
    use crate::ai_job::AiUse;
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new(tag);
    pick_logged_in(&mut rig, AiUse::PrdReview);
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    run_ticks(&mut rig, 3);
    let mut ui = headed_prd(&mut rig);
    before_load(&mut rig, &mut ui);
    send_ai(&mut rig, PrdAiMsg::ReviewAsk);
    if rig.app.modal.is_some() {
        send_ai(&mut rig, PrdAiMsg::ReviewSource(true));
    }
    send_ai(&mut rig, PrdAiMsg::ReviewStart);
    run_ticks(&mut rig, 200);
    send_ai(&mut rig, PrdAiMsg::ReviewLoadRewrite);
    ui.redraw(&mut rig.app);
    (rig, ui)
}

fn prd_text(rig: &Rig) -> String {
    crate::workflow::doc_render(rig.ui().doc.as_ref().unwrap())
}

fn title_box(rig: &Rig) -> String {
    format!("prd.title@f{}/prd:PRD-1/", rig.fid)
}

fn desc_box(rig: &Rig) -> (String, String) {
    let sec = rig
        .ui()
        .doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .find(|s| matches!(s.body, crate::workflow::SectionBody::Description { .. }) && s.level > 0)
        .unwrap()
        .id
        .clone();
    (format!("prd.desc@f{}/prd:PRD-1/{sec}", rig.fid), sec)
}

#[test]
fn m27_fe3_loading_a_prd_rewrite_is_one_undo_step() {
    let mut before = String::new();
    let (mut rig, mut ui) =
        load_prd_rewrite("m27-fe3-prd-rewrite", |rig, _| before = prd_text(rig));
    assert!(rig.ui().is_dirty());
    let after = prd_text(&rig);
    assert_ne!(before, after);
    assert!(!ui.any_focused(&rig.app));
    // One Ctrl+Z puts the whole document back, and it counts as unchanged again.
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), before);
    assert!(
        !rig.ui().is_dirty(),
        "the saved text is back: nothing to save"
    );
    // Ctrl+Y loads the rewrite again, and so does Ctrl+Shift+Z.
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig), after);
    assert!(rig.ui().is_dirty());
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), before);
    ui.key(
        &mut rig.app,
        "Z",
        iced::keyboard::Modifiers::CTRL | iced::keyboard::Modifiers::SHIFT,
    );
    assert_eq!(prd_text(&rig), after);
}

#[test]
fn a6_5_a_focused_box_without_its_own_step_still_takes_the_prd_rewrite_back() {
    let mut before = String::new();
    let (mut rig, mut ui) = load_prd_rewrite("a6-5-prd-focus", |rig, _| before = prd_text(rig));
    let after = prd_text(&rig);
    // A one-line input, then a multi-line editor (its own key binding answers there).
    let title = title_box(&rig);
    ui.click_box(&mut rig.app, &title);
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), before);
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig), after);
    let (desc, _) = desc_box(&rig);
    ui.click_box(&mut rig.app, &desc);
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), before);
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig), after);
}

#[test]
fn a6_5_newer_typing_is_undone_first_and_older_unsaved_edits_come_back_exactly() {
    let mut typed = String::new();
    let mut unedited = String::new();
    let mut before = None;
    let (mut rig, mut ui) = load_prd_rewrite("a6-5-prd-order", |rig, ui| {
        unedited = prd_text(rig);
        let (desc, _) = desc_box(rig);
        ui.click_box(&mut rig.app, &desc);
        ui.type_text(&mut rig.app, "mine");
        typed = prd_text(rig);
        before = rig.ui().doc.clone();
    });
    assert_ne!(typed, unedited);
    let after = prd_text(&rig);
    let title = title_box(&rig);
    let old_title = rig.ui().title_draft.clone();
    ui.click_box(&mut rig.app, &title);
    ui.type_text(&mut rig.app, "Q");
    let new_title = rig.ui().title_draft.clone();
    assert_ne!(old_title, new_title);
    // The newest first: the title (focused), then the rewrite, then the typing before it.
    ui.undo(&mut rig.app, false);
    assert_eq!(rig.ui().title_draft, old_title);
    assert_eq!(prd_text(&rig), after);
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), typed);
    assert_eq!(rig.ui().doc, before, "ids, dirty flags and text are exact");
    ui.unfocus(&mut rig.app);
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), unedited);
    // Redo walks the same way forward.
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig), typed);
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig), after);
    ui.undo(&mut rig.app, true);
    assert_eq!(rig.ui().title_draft, new_title);
}

#[test]
fn a6_5_with_no_box_focused_typing_in_another_section_is_undone_before_the_rewrite() {
    let mut before = String::new();
    let (mut rig, mut ui) = load_prd_rewrite("a6-5-prd-cross", |rig, _| before = prd_text(rig));
    let after = prd_text(&rig);
    let (desc, sec) = desc_box(&rig);
    rig.send_prd(PrdMsg::SelectSection(sec.clone()));
    ui.click_box(&mut rig.app, &desc);
    ui.type_text(&mut rig.app, "w");
    let typed = prd_text(&rig);
    // Look at another section, with nothing focused.
    let other = rig.ui().doc.as_ref().unwrap().sections[0].id.clone();
    rig.send_prd(PrdMsg::SelectSection(other));
    ui.unfocus(&mut rig.app);
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), after);
    assert_eq!(rig.ui().selected_sec.as_deref(), Some(sec.as_str()));
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), before);
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig), after);
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig), typed);
}

#[test]
fn a6_5_the_prd_editor_has_an_undo_suggested_rewrite_button() {
    let mut before = String::new();
    let (mut rig, mut ui) = load_prd_rewrite("a6-5-prd-button", |rig, _| before = prd_text(rig));
    let after = prd_text(&rig);
    ui.click_text(&mut rig.app, "Undo suggested rewrite");
    assert_eq!(prd_text(&rig), before);
    assert!(!ui
        .texts(&rig.app)
        .iter()
        .any(|t| t == "Undo suggested rewrite"));
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig), after);
    assert!(ui
        .texts(&rig.app)
        .iter()
        .any(|t| t == "Undo suggested rewrite"));
}

#[test]
fn a6_5_ctrl_z_on_another_screen_leaves_the_loaded_rewrite_alone() {
    let (mut rig, mut ui) = load_prd_rewrite("a6-5-prd-elsewhere", |_, _| {});
    let after = prd_text(&rig);
    rig.app.screen = Screen::Board;
    ui.redraw(&mut rig.app);
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), after);
}

#[test]
fn a6_5_an_image_reference_is_taken_back_with_no_box_focused() {
    let mut rig = Rig::new("a6-5-image");
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    rig.send_prd(PrdMsg::ImportImages(vec![PathBuf::from("example.png")]));
    run_ticks(&mut rig, 3);
    let key = rig.ui().extended.inventory.as_ref().unwrap().assets[0]
        .key
        .clone();
    let (_, sec) = desc_box(&rig);
    rig.send_prd(PrdMsg::SelectSection(sec));
    let mut ui = headed_prd(&mut rig);
    let before = prd_text(&rig);
    rig.send_prd(PrdMsg::InsertImage(key));
    let after = prd_text(&rig);
    assert_ne!(before, after);
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig).trim_end(), before.trim_end());
    ui.undo(&mut rig.app, true);
    assert_eq!(prd_text(&rig).trim_end(), after.trim_end());
}

#[test]
fn a6_5_a_template_section_change_is_taken_back_with_and_without_focus() {
    let mut rig = Rig::new("a6-5-template");
    rig.send_prd(PrdMsg::TemplateNew);
    let mut ui = headed_prd(&mut rig);
    let markdown = |rig: &Rig| rig.ui().extended.template_text.text();
    let start = markdown(&rig);
    // A button: no box has a step of its own.
    rig.send_prd(PrdMsg::TemplateAddSection);
    let added = markdown(&rig);
    ui.undo(&mut rig.app, false);
    assert_eq!(markdown(&rig), start);
    ui.undo(&mut rig.app, true);
    assert_eq!(markdown(&rig), added);
    // Typing a section title rewrites the Markdown: one step, focused or not.
    let scope = crate::screens::prd_templates::template_scope(&rig.ui().extended);
    let sel = rig.ui().extended.template_section.unwrap_or(0);
    let title = format!("prd.template.section_title@f{}/{scope}{sel}", rig.fid);
    ui.click_box(&mut rig.app, &title);
    ui.type_text(&mut rig.app, "z");
    let typed = markdown(&rig);
    assert_ne!(typed, added);
    ui.undo(&mut rig.app, false);
    assert_eq!(markdown(&rig), added);
    ui.undo(&mut rig.app, true);
    assert_eq!(markdown(&rig), typed);
    ui.unfocus(&mut rig.app);
    ui.undo(&mut rig.app, false);
    assert_eq!(markdown(&rig), added);
    ui.undo(&mut rig.app, false);
    assert_eq!(markdown(&rig), start);
    ui.undo(&mut rig.app, true);
    assert_eq!(markdown(&rig), added);
    ui.undo(&mut rig.app, true);
    assert_eq!(markdown(&rig), typed);
}

#[test]
fn m27_fe3_inserting_an_image_reference_is_one_undo_step() {
    let mut rig = Rig::new("m27-fe3-image");
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    rig.send_prd(PrdMsg::ImportImages(vec![PathBuf::from("example.png")]));
    run_ticks(&mut rig, 3);
    let key = rig.ui().extended.inventory.as_ref().unwrap().assets[0]
        .key
        .clone();
    let sec = rig
        .ui()
        .doc
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .find(|s| matches!(s.body, crate::workflow::SectionBody::Description { .. }) && s.level > 0)
        .unwrap()
        .id
        .clone();
    rig.send_prd(PrdMsg::SelectSection(sec.clone()));
    let before = rig.ui().desc_editor.text();
    rig.send_prd(PrdMsg::InsertImage(key.clone()));
    let after = rig.ui().desc_editor.text();
    assert!(after.contains(&format!("assets/PRD-1/{key}")));
    let id = format!("prd.desc@f{}/prd:PRD-1/{sec}", rig.fid);
    undo_editor_step(&mut rig, id.clone(), false, after.clone());
    assert_eq!(rig.ui().desc_editor.text().trim_end(), before.trim_end());
    assert!(!rig
        .ui()
        .rendered_preview()
        .contains(&format!("assets/PRD-1/{key}")));
    let cur = rig.ui().desc_editor.text();
    undo_editor_step(&mut rig, id, true, cur);
    assert!(rig
        .ui()
        .rendered_preview()
        .contains(&format!("assets/PRD-1/{key}")));
}

#[test]
fn m27_fe3_a_template_section_edit_that_rewrites_the_markdown_is_one_undo_step() {
    let mut rig = Rig::new("m27-fe3-template");
    rig.send_prd(PrdMsg::TemplateNew);
    let scope = crate::screens::prd_templates::template_scope(&rig.ui().extended);
    let id = format!("prd.template.markdown@f{}/{scope}", rig.fid);
    let start = rig.ui().extended.template_text.text();
    rig.send_prd(PrdMsg::TemplateAddSection);
    let added = rig.ui().extended.template_text.text();
    assert_ne!(start, added);
    undo_editor_step(&mut rig, id.clone(), false, added.clone());
    assert_eq!(rig.ui().extended.template_text.text(), start);
    undo_editor_step(&mut rig, id, true, start);
    assert_eq!(rig.ui().extended.template_text.text(), added);
}

#[test]
fn m27_fe3_closing_a_prd_or_a_dialog_drops_its_histories() {
    use crate::undo::{InputFn, UndoKey};
    let mut rig = Rig::new("m27-fe3-scopes");
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    run_ticks(&mut rig, 3);
    let fid = rig.fid;
    let f = InputFn(Arc::new(Message::FilterText));
    let record = |rig: &mut Rig, key: &UndoKey| {
        let _ = rig.app.update(Message::Undo(crate::undo::UndoMsg::Input {
            id: key.id(),
            before: String::new(),
            after: "x".into(),
            f: f.clone(),
        }));
    };
    let title = UndoKey::new("prd.title", format!("f{fid}/prd:PRD-1/"));
    let list_search = UndoKey::new("prd.search", format!("f{fid}/"));
    record(&mut rig, &title);
    record(&mut rig, &list_search);
    assert!(rig.app.undo.has(&title.id()));
    // Going back to the list closes the PRD: its boxes lose their history, the list's stays.
    rig.send_prd(PrdMsg::BackToList);
    assert!(!rig.app.undo.has(&title.id()));
    assert!(rig.app.undo.has(&list_search.id()));
    // The create dialog: closing it drops the typed history.
    rig.send_prd(PrdMsg::OpenCreateModal(false));
    let create = UndoKey::new("prd.create.title", format!("f{fid}/"));
    record(&mut rig, &create);
    assert!(rig.app.undo.has(&create.id()));
    let _ = rig.app.update(Message::Escape);
    assert!(rig.app.modal.is_none());
    assert!(!rig.app.undo.has(&create.id()));
    assert!(rig.app.undo.has(&list_search.id()));
}

#[test]
fn m27_fe3_closing_a_folder_tab_drops_only_that_floors_histories() {
    use crate::undo::{InputFn, UndoKey};
    let a = mk_dir("m27-fe3-tab-a");
    let b = mk_dir("m27-fe3-tab-b");
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    app.main_win = Some(Id::unique());
    app.win_save = false;
    app.open_path(a.clone());
    app.open_path(b.clone());
    for _ in 0..4 {
        let _ = app.update(Message::Tick);
    }
    let (ka, kb) = (app.tabs[0].key, app.tabs[1].key);
    let (fa, fb) = (app.tabs[0].id.unwrap(), app.tabs[1].id.unwrap());
    let f = InputFn(Arc::new(Message::FilterText));
    let rec = |app: &mut App, fid: FloorId| {
        // The keys the screens build: `field@f<floor>/...`.
        let key = UndoKey::new("agents.filter", format!("f{fid}/"));
        let _ = app.update(Message::Undo(crate::undo::UndoMsg::Input {
            id: key.id(),
            before: String::new(),
            after: "x".into(),
            f: f.clone(),
        }));
        key.id()
    };
    let (ida, idb) = (rec(&mut app, fa), rec(&mut app, fb));
    // Floor 1 and floor 10 share a prefix as text: closing one must not touch the other.
    let id10 = rec(&mut app, fa * 10 + 100);
    assert!(app.undo.has(&ida) && app.undo.has(&idb));
    let _ = app.update(Message::CloseTabConfirmed(ka));
    assert!(!app.undo.has(&ida), "the closed floor's history is gone");
    assert!(app.undo.has(&idb), "the other floor keeps its history");
    assert!(app.undo.has(&id10));
    let _ = app.update(Message::CloseTabConfirmed(kb));
    assert!(!app.undo.has(&idb));
    let _ = std::fs::remove_dir_all(a);
    let _ = std::fs::remove_dir_all(b);
}

#[test]
fn a6_5_reloading_the_prd_from_disk_forgets_the_rewrite_step() {
    let (mut rig, mut ui) = load_prd_rewrite("a6-5-prd-reload", |rig, ui| {
        let (desc, _) = desc_box(rig);
        ui.click_box(&mut rig.app, &desc);
        ui.type_text(&mut rig.app, "discarded");
    });
    rig.send_prd(PrdMsg::Reload);
    run_ticks(&mut rig, 3);
    ui.redraw(&mut rig.app);
    let reloaded = prd_text(&rig);
    ui.undo(&mut rig.app, false);
    assert_eq!(prd_text(&rig), reloaded);
    assert!(!rig.ui().is_dirty());
}

/// R2 (plan 1.10, mockup "Closed while running"): the editor toolbar keeps the running review.
#[test]
fn r2_a_running_prd_review_stays_in_the_editor_toolbar_after_close() {
    use crate::ai_job::{AiJobPhase, AiUse};
    use crate::prd_ai::PrdAiMsg;
    let mut rig = Rig::new("r2-prd-strip");
    pick_logged_in(&mut rig, AiUse::PrdReview);
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    run_ticks(&mut rig, 3);
    let mut ui = headed_prd(&mut rig);
    let shows = |ui: &mut Headed, rig: &Rig, t: &str| ui.texts(&rig.app).iter().any(|x| x == t);
    assert!(!shows(&mut ui, &rig, "Show"));
    send_ai(&mut rig, PrdAiMsg::ReviewAsk);
    send_ai(&mut rig, PrdAiMsg::ReviewStart);
    let job = ai_state(&rig).review.as_ref().unwrap().job.clone().unwrap();
    send_ai(&mut rig, PrdAiMsg::ReviewClose);
    assert!(!rig.app.ai_ui[&rig.fid].jobs[&job].phase.is_final());
    ui.redraw(&mut rig.app);
    assert!(shows(&mut ui, &rig, "Cancel"), "{:?}", ui.texts(&rig.app));
    // Show opens the panel on the same job.
    ui.click_text(&mut rig.app, "Show");
    assert_eq!(
        ai_state(&rig).review.as_ref().and_then(|p| p.job.clone()),
        Some(job.clone())
    );
    send_ai(&mut rig, PrdAiMsg::ReviewClose);
    // Another PRD's editor does not show this job.
    let other = rig
        .app
        .floor
        .as_ref()
        .unwrap()
        .prds
        .items
        .iter()
        .find(|p| p.id != "PRD-1")
        .unwrap()
        .id
        .clone();
    rig.send_prd(PrdMsg::Open(other));
    ui.redraw(&mut rig.app);
    assert!(!shows(&mut ui, &rig, "Show"));
    rig.send_prd(PrdMsg::Open("PRD-1".into()));
    ui.redraw(&mut rig.app);
    // Cancel stops it, and the strip goes.
    ui.click_text(&mut rig.app, "Cancel");
    run_ticks(&mut rig, 3);
    assert_eq!(
        rig.app.ai_ui[&rig.fid].jobs[&job].phase,
        AiJobPhase::Cancelled
    );
    ui.redraw(&mut rig.app);
    assert!(!shows(&mut ui, &rig, "Show"));
}
