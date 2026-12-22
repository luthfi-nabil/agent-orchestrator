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
