//! UI and FakeBackend tests for the project workflow file feature (M24a-F05, plan-m24.md §8).

use std::path::PathBuf;

use iced::widget::text_editor;

use super::*;
use crate::bridge::Backend;
use crate::fake::FakeBackend;
use crate::screens;
use crate::workflow::{
    can_convert_to_list, compute_post_save_reach, doc_diff_hunks, doc_render, list_to_description,
    ContentKind, EditorMode, ListStyle, ReachState, SectionBody, WorkflowMsg, WorkflowStage,
    WorkflowTarget,
};

struct Rig {
    app: App,
    fid: FloorId,
    dir: PathBuf,
}

impl Rig {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("am-app-wf-{}-{tag}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut fake = FakeBackend::new();
        let fid = fake.open_floor(dir.clone()).unwrap();
        let (mut app, _) = App::new(Box::new(fake));
        let mut tab = Tab::new(1, dir.clone());
        tab.id = Some(fid);
        tab.ready = true;
        app.tabs = vec![tab];
        app.active = 0;
        let _ = app.update(Message::Tick);
        Self { app, fid, dir }
    }

    fn tick(&mut self) {
        let _ = self.app.update(Message::Tick);
    }

    fn send(&mut self, msg: WorkflowMsg) {
        let _ = self.app.update(Message::Workflow(msg));
        self.tick();
    }

    fn ui(&self) -> &crate::workflow::WorkflowUi {
        self.app.workflow_ui.get(&self.fid).expect("workflow ui")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn flag_visibility_dismiss_and_show_again_round_trip() {
    let mut rig = Rig::new("flag");
    let wf = &rig.app.floor.as_ref().unwrap().workflow;
    assert!(wf.flagged);
    assert!(!wf.dismissed);
    assert!(!wf.has_any_file);

    // Render floor banner & welcome screen (welcome never shows workflow flag).
    let _ = screens::floor::view(&rig.app);
    let _ = screens::welcome::view(&rig.app);

    // Dismiss hides flag & banner, keeping dismissed = true.
    rig.send(WorkflowMsg::DismissFlag(true));
    let wf = &rig.app.floor.as_ref().unwrap().workflow;
    assert!(!wf.flagged);
    assert!(wf.dismissed);
    let _ = screens::floor::view(&rig.app);

    // Toggle floor overflow menu and "Show workflow flag again".
    rig.send(WorkflowMsg::ToggleFloorMenu);
    assert!(rig.ui().floor_menu_open);
    let _ = screens::floor::view(&rig.app);

    rig.send(WorkflowMsg::DismissFlag(false));
    let wf = &rig.app.floor.as_ref().unwrap().workflow;
    assert!(wf.flagged);
    assert!(!wf.dismissed);
    assert!(!rig.ui().floor_menu_open);
}

#[test]
fn tab_badge_never_collides_with_m23_6_or_m17_and_keeps_close_unclipped_at_20_tabs() {
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    app.window_w = 1200.0;
    app.tabs = (0..MAX_TABS)
        .map(|i| {
            let mut t = Tab::new(
                (i + 1) as TabKey,
                PathBuf::from(format!("very-long-folder-name-{i}")),
            );
            t.id = Some((i + 1) as FloorId);
            t.ready = true;
            let mut snap = FloorSnapshot {
                folder_name: format!("very-long-folder-name-{i}"),
                folder_path: PathBuf::from(format!("very-long-folder-name-{i}")),
                ticket_prefix: "APP".into(),
                agents: vec![],
                messages: vec![],
                temps: TempSettings {
                    allowed: true,
                    cap: 3,
                },
                held: vec![],
                finished: vec![],
                tokens_today: 0,
                queues: Default::default(),
                board: BoardData::default(),
                plan: PlanData::default(),
                guard: GuardData::default(),
                chat_unread: (if i % 2 == 0 { 2 } else { 0 }, 0),
                chat_confirm: false,
                workflow: crate::workflow::WorkflowSummary {
                    flagged: true,
                    ..Default::default()
                },
            };
            if i == 0 {
                snap.agents.push(AgentInfo {
                    id: "lead".into(),
                    name: "lead".into(),
                    role: "lead".into(),
                    goal: String::new(),
                    kind: AgentKind::Lead,
                    provider: Provider::ClaudeCode,
                    model: "opus-5.5".into(),
                    cwd: ".".into(),
                    permission: PermissionMode::Ask,
                    skip_override: None,
                    skip_effective: true,
                    skip_launched: Some(true),
                    assist: false,
                    state: AgentState::Active,
                    state_age_min: Some(0),
                    last_tool: None,
                    tokens: Some(0),
                    cost_usd: Some(0.0),
                    context_pct: Some(0),
                    branch: None,
                    objective: None,
                    from: None,
                    inbox_waiting: 0,
                    queue: QueueSummary::default(),
                    health: Health::Ok,
                    session_missing: false,
                    cancelling: false,
                });
            }
            t.snap = Some(snap);
            t
        })
        .collect();
    app.active = 0;
    app.floor = app.tabs[0].snap.take();

    // Flagged workflow never inflates M17 combined notifications.
    let tab1_stats = crate::screens::tabs::TabStats {
        unread: 2,
        ..Default::default()
    };
    let combined = crate::screens::tabs::combine_notifications(tab1_stats).unwrap();
    assert_eq!(combined.total, 2);

    // Narrower character budget when both M17 and workflow flag are present (plus M24b `⋯` button).
    assert_eq!(
        crate::screens::tabs::tab_title_max_chars_with_workflow(true, true, true),
        6
    );
    assert_eq!(
        crate::screens::tabs::tab_title_max_chars_with_workflow(false, true, true),
        9
    );

    let _ = screens::tabs::bar(&app);
    let _ = screens::tabs::menu_layer(&app, TabMenu::More);
}

#[test]
fn creator_template_and_empty_flows_save_with_bridge_and_clear_flag() {
    let mut rig = Rig::new("creator");

    // Open creator -> Missing -> CreateChoice
    rig.send(WorkflowMsg::OpenCreator);
    assert_eq!(rig.app.screen, Screen::Workflow);
    assert!(matches!(rig.ui().stage, WorkflowStage::CreateChoice { .. }));
    let _ = screens::workflow::view(&rig.app);

    // Start Empty
    rig.send(WorkflowMsg::StartEmpty);
    assert!(matches!(rig.ui().stage, WorkflowStage::Editing));
    assert!(rig.ui().is_new);
    assert!(rig.ui().can_save());
    assert_eq!(rig.ui().doc.as_ref().unwrap().sections.len(), 1);

    // Switch to From template
    rig.send(WorkflowMsg::OpenCreator);
    rig.send(WorkflowMsg::StartFromTemplate);
    assert!(matches!(rig.ui().stage, WorkflowStage::Editing));
    let doc = rig.ui().doc.as_ref().unwrap();
    assert_eq!(doc.sections.len(), 6);
    assert!(crate::workflow::doc_has_placeholder(doc));

    // Preview renders cleanly via screens/md.rs
    rig.send(WorkflowMsg::SetMode(EditorMode::Preview));
    let _ = screens::workflow::view(&rig.app);
    rig.send(WorkflowMsg::SetMode(EditorMode::Edit));

    // Open Save Review modal and confirm save
    rig.send(WorkflowMsg::OpenSaveReview);
    assert!(matches!(rig.app.modal, Some(Modal::WorkflowSaveReview)));
    assert!(rig.ui().save_review.as_ref().unwrap().write_claude_bridge);
    assert!(rig.ui().save_review.as_ref().unwrap().notify_running);
    let _ = screens::workflow::save_review_modal(&rig.app);

    rig.send(WorkflowMsg::ConfirmSave);
    assert!(rig.app.modal.is_none());
    assert!(!rig.ui().is_dirty());
    assert!(rig
        .ui()
        .toast
        .as_deref()
        .unwrap()
        .contains("Saved AGENTS.md"));
    assert!(!rig.app.floor.as_ref().unwrap().workflow.flagged);
    assert!(rig.app.floor.as_ref().unwrap().workflow.has_any_file);
}

#[test]
fn list_and_description_conversion_guards_and_dirty_tracking() {
    let mut rig = Rig::new("convert");
    rig.send(WorkflowMsg::OpenCreator);
    rig.send(WorkflowMsg::StartFromTemplate);

    // Section 1 ("Rules") is a Dash List.
    let rules_id = rig.ui().doc.as_ref().unwrap().sections[1].id.clone();
    rig.send(WorkflowMsg::SelectSection(rules_id.clone()));
    assert!(matches!(
        rig.ui().selected_section().unwrap().body,
        SectionBody::List {
            style: ListStyle::Dash,
            ..
        }
    ));

    // List -> Description works and preserves items as `- ...`.
    rig.send(WorkflowMsg::SetContentKind(ContentKind::Description));
    match &rig.ui().selected_section().unwrap().body {
        SectionBody::Description { text, .. } => {
            assert!(text.starts_with("- Code goes in"));
            assert!(can_convert_to_list(text).is_some());
        }
        _ => panic!("expected description"),
    }

    // Description -> List converts back cleanly.
    rig.send(WorkflowMsg::SetContentKind(ContentKind::List));
    assert!(matches!(
        rig.ui().selected_section().unwrap().body,
        SectionBody::List {
            style: ListStyle::Dash,
            ..
        }
    ));

    // Section 4 ("Features and acceptance criteria") has nested bullets -> List disabled.
    let feat_id = rig.ui().doc.as_ref().unwrap().sections[4].id.clone();
    rig.send(WorkflowMsg::SelectSection(feat_id));
    if let SectionBody::Description {
        text,
        kept_verbatim,
    } = &rig.ui().selected_section().unwrap().body
    {
        assert!(*kept_verbatim);
        assert!(can_convert_to_list(text).is_none());
    } else {
        panic!("expected description");
    }
    // Attempting conversion does nothing.
    rig.send(WorkflowMsg::SetContentKind(ContentKind::List));
    assert!(matches!(
        rig.ui().selected_section().unwrap().body,
        SectionBody::Description { .. }
    ));

    // Cursor/selection action in text_editor without text change must NOT dirty unedited section.
    // First save so sections start clean.
    rig.send(WorkflowMsg::OpenSaveReview);
    rig.send(WorkflowMsg::ConfirmSave);
    assert!(!rig.ui().is_dirty());

    let feat_id = rig.ui().doc.as_ref().unwrap().sections[4].id.clone();
    rig.send(WorkflowMsg::SelectSection(feat_id));
    rig.send(WorkflowMsg::DescAction(text_editor::Action::Move(
        text_editor::Motion::Right,
    )));
    assert!(!rig.ui().is_dirty());

    // Add item / edit item marks section dirty, and tab switch preserves unsaved edits.
    let rules_id = rig.ui().doc.as_ref().unwrap().sections[1].id.clone();
    rig.send(WorkflowMsg::SelectSection(rules_id));
    rig.send(WorkflowMsg::ListItemEdit(0, "Code goes in src/.".into()));
    assert!(rig.ui().is_dirty());

    // Add a second tab, switch to it, and switch back: unsaved edit stays intact.
    let dir2 = std::env::temp_dir().join(format!("am-app-wf-{}-second", std::process::id()));
    let _ = std::fs::create_dir_all(&dir2);
    rig.app.open_path(dir2.clone());
    rig.tick();
    assert_eq!(rig.app.active, 1);
    let _ = rig.app.update(Message::CycleTab(false));
    assert_eq!(rig.app.active, 0);
    assert!(rig.ui().is_dirty());
    let _ = std::fs::remove_dir_all(&dir2);

    // Pure helper round-trip sanity.
    let desc = list_to_description(ListStyle::Numbered, &["One".into(), "Two".into()]);
    assert_eq!(desc, "1. One\n2. Two");
    assert_eq!(
        can_convert_to_list(&desc),
        Some((ListStyle::Numbered, vec!["One".into(), "Two".into()]))
    );
}

#[test]
fn conflict_reload_and_compare_and_read_only_save_failed() {
    let mut rig = Rig::new("conflict");

    // Seed existing AGENTS.md via creator save.
    rig.send(WorkflowMsg::OpenCreator);
    rig.send(WorkflowMsg::StartFromTemplate);
    rig.send(WorkflowMsg::OpenSaveReview);
    rig.send(WorkflowMsg::ConfirmSave);
    assert!(!rig.ui().is_dirty());

    // Edit locally.
    let rules_id = rig.ui().doc.as_ref().unwrap().sections[1].id.clone();
    rig.send(WorkflowMsg::SelectSection(rules_id));
    rig.send(WorkflowMsg::ListItemEdit(0, "Local edit.".into()));
    assert!(rig.ui().can_save());

    // Simulate external change on disk via FakeBackend.
    let fid = rig.fid;
    if let Some(fake) = rig
        .app
        .backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
    {
        if let Some(w) = fake.workflow_mut(fid) {
            w.set_file(
                WorkflowTarget::AgentsMd,
                "# External change\n\n## Rules\n\n- Disk edit.\n",
            );
        }
    }

    // Attempt save -> hits SaveConflict, disables saving, opens conflict banner.
    rig.send(WorkflowMsg::OpenSaveReview);
    rig.send(WorkflowMsg::ConfirmSave);
    assert!(rig.app.modal.is_none());
    assert!(rig.ui().conflict.is_some());
    assert!(!rig.ui().can_save());

    // Toggle Compare view and verify diff hunks render cleanly.
    rig.send(WorkflowMsg::ToggleCompare);
    assert!(rig.ui().compare_open);
    let _ = screens::workflow::view(&rig.app);
    let hunks = doc_diff_hunks(
        rig.ui()
            .conflict
            .as_ref()
            .unwrap()
            .disk_text
            .as_deref()
            .unwrap(),
        &doc_render(rig.ui().doc.as_ref().unwrap()),
        3,
    );
    assert!(!hunks.is_empty());

    // Reload discards local edits and clears conflict.
    rig.send(WorkflowMsg::Reload);
    assert!(rig.ui().conflict.is_none());
    assert!(!rig.ui().compare_open);
    assert!(!rig.ui().is_dirty());
    assert!(rig.ui().raw_text.contains("Disk edit."));

    // Now simulate read-only SaveFailed.
    if let Some(fake) = rig
        .app
        .backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
    {
        if let Some(w) = fake.workflow_mut(fid) {
            w.read_only_reason = Some("Access is denied (os error 5)".into());
        }
    }
    let rules_id = rig.ui().doc.as_ref().unwrap().sections[1].id.clone();
    rig.send(WorkflowMsg::SelectSection(rules_id));
    rig.send(WorkflowMsg::ListItemEdit(0, "Blocked edit.".into()));
    rig.send(WorkflowMsg::OpenSaveReview);
    rig.send(WorkflowMsg::ConfirmSave);

    assert!(matches!(rig.app.modal, Some(Modal::WorkflowSaveReview)));
    let sr = rig.ui().save_review.as_ref().unwrap();
    assert!(!sr.saving);
    assert_eq!(
        sr.error.as_deref(),
        Some("Could not save AGENTS.md: Access is denied (os error 5)")
    );
    let _ = screens::workflow::save_review_modal(&rig.app);
}

#[test]
fn half_covered_parent_note_and_refused_file_states_render() {
    let mut rig = Rig::new("half");
    let fid = rig.fid;
    if let Some(fake) = rig
        .app
        .backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
    {
        if let Some(w) = fake.workflow_mut(fid) {
            w.parent_file = Some(PathBuf::from("D:\\Koding\\CLAUDE.md"));
            w.set_file(WorkflowTarget::ClaudeMd, "# Local\n");
            w.refused.insert(
                WorkflowTarget::DotClaudeMd,
                "File is larger than 1 MB.".into(),
            );
        }
    }
    // Refresh status so half-covered + parent_file propagate to FloorSnapshot.
    rig.send(WorkflowMsg::OpenTarget(WorkflowTarget::ClaudeMd));
    let wf = &rig.app.floor.as_ref().unwrap().workflow;
    assert!(wf.has_any_file);
    assert!(wf.half_covered);
    assert!(!wf.flagged);
    assert_eq!(
        wf.parent_file.as_deref(),
        Some(std::path::Path::new("D:\\Koding\\CLAUDE.md"))
    );
    let _ = screens::floor::view(&rig.app);
    let _ = screens::tabs::bar(&rig.app);

    // Refused target renders refused card cleanly.
    rig.send(WorkflowMsg::OpenTarget(WorkflowTarget::DotClaudeMd));
    assert!(matches!(rig.ui().stage, WorkflowStage::Refused { .. }));
    let _ = screens::workflow::view(&rig.app);
}

#[test]
fn save_review_bridge_toggle_updates_read_by_dynamically() {
    let mut rig = Rig::new("reach");
    rig.send(WorkflowMsg::OpenCreator);
    rig.send(WorkflowMsg::StartFromTemplate);
    rig.send(WorkflowMsg::OpenSaveReview);

    let ui = rig.ui();
    let doc = ui.doc.as_ref().unwrap();

    // Bridge ON: Claude Reads via @AGENTS.md, Antigravity (agy) Reads AGENTS.md.
    let reach_on = compute_post_save_reach(
        WorkflowTarget::AgentsMd,
        doc,
        &ui.status,
        ui.claude_bridge.as_ref(),
        ui.gemini_bridge.as_ref(),
        true,
        false,
    );
    let claude_on = reach_on.iter().find(|r| r.provider == "claude").unwrap();
    assert_eq!(claude_on.state, ReachState::Reads);

    // Simulate parent CLAUDE.md present, and toggle bridge OFF -> Claude becomes NotRead!
    let mut status_with_parent = ui.status.clone();
    status_with_parent.summary.parent_file = Some(PathBuf::from("D:\\Koding\\CLAUDE.md"));
    let reach_off = compute_post_save_reach(
        WorkflowTarget::AgentsMd,
        doc,
        &status_with_parent,
        ui.claude_bridge.as_ref(),
        ui.gemini_bridge.as_ref(),
        false,
        false,
    );
    let claude_off = reach_off.iter().find(|r| r.provider == "claude").unwrap();
    assert_eq!(claude_off.state, ReachState::NotRead);
}
