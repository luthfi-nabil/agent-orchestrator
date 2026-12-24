//! UI and FakeBackend tests for the project workflow file feature (M24a-F05, plan-m24.md §8).

use super::headless_ui::Headed;
use std::path::PathBuf;

use iced::widget::text_editor;

use super::*;
use crate::bridge::Backend;
use crate::fake::FakeBackend;
use crate::screens;
use crate::workflow::{
    can_convert_to_list, compute_post_save_reach, doc_diff_hunks, doc_render, list_to_description,
    ContentKind, EditorMode, ListStyle, ReachState, ReplicaAction, ReplicaChoice, ReplicaPlan,
    SectionBody, WorkflowMsg, WorkflowStage, WorkflowTarget,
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

    // Dismiss hides flag & banner, keeping dismissed = true and sidebar yellow flag visible.
    rig.send(WorkflowMsg::DismissFlag(true));
    let wf = &rig.app.floor.as_ref().unwrap().workflow;
    assert!(!wf.flagged);
    assert!(wf.dismissed);
    assert!(!wf.has_any_file);
    let _ = screens::floor::view(&rig.app);
    let _ = rig.app.view(iced::window::Id::unique());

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
                prds: Default::default(),
                auto_sleep_minutes: 30,
                sleep_background_tabs_on_start: true,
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
                    stopping: false,
                    stop_reason: None,
                    sleep_at: None,
                    wake_failed: None,
                    handed_off_to: None,
                    handed_off_at: None,
                    handed_off_from: None,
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

    // Folder tab restores full title char budget (no workflow mark shrinkage).
    assert_eq!(crate::screens::tabs::tab_title_max_chars(true, true), 8);
    assert_eq!(crate::screens::tabs::tab_title_max_chars(false, true), 12);
    assert_eq!(crate::screens::tabs::tab_title_max_chars(false, false), 8);

    let _ = screens::tabs::bar(&app);
    let _ = screens::tabs::menu_layer(&app, TabMenu::More);
}

#[test]
fn creator_template_and_empty_flows_save_with_bridge_and_clear_flag() {
    let mut rig = Rig::new("creator");

    // Open creator -> Missing SavedConfigMd -> CreateChoice
    rig.send(WorkflowMsg::OpenCreator);
    assert_eq!(rig.app.screen, Screen::Workflow);
    assert!(matches!(
        rig.ui().stage,
        WorkflowStage::CreateChoice {
            target: WorkflowTarget::SavedConfigMd,
            ..
        }
    ));
    let _ = screens::workflow::view(&rig.app);

    // Start Empty
    rig.send(WorkflowMsg::StartEmpty);
    assert!(matches!(rig.ui().stage, WorkflowStage::Editing));
    assert!(rig.ui().is_new);
    assert_eq!(rig.ui().target, Some(WorkflowTarget::SavedConfigMd));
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

    // Open Save Review modal: replicas for AGENTS.md and CLAUDE.md are checked by default.
    rig.send(WorkflowMsg::OpenSaveReview);
    assert!(matches!(rig.app.modal, Some(Modal::WorkflowSaveReview)));
    let sr = rig.ui().save_review.as_ref().unwrap();
    assert!(sr
        .replicas
        .iter()
        .any(|r| r.plan.target == WorkflowTarget::AgentsMd && r.checked));
    assert!(sr
        .replicas
        .iter()
        .any(|r| r.plan.target == WorkflowTarget::ClaudeMd && r.checked));
    assert!(sr.notify_running);
    let _ = screens::workflow::save_review_modal(&rig.app);

    rig.send(WorkflowMsg::ConfirmSave);
    assert!(rig.app.modal.is_none());
    assert!(!rig.ui().is_dirty());
    let toast = rig.ui().toast.as_deref().unwrap();
    assert!(
        toast.contains("Saved .agentmonitor/savedconfig.md"),
        "{toast}"
    );
    assert!(toast.contains("AGENTS.md"), "{toast}");
    assert!(toast.contains("CLAUDE.md"), "{toast}");
    let wf = &rig.app.floor.as_ref().unwrap().workflow;
    assert!(!wf.flagged);
    assert!(wf.has_any_file);
    assert!(!wf.half_covered);
    assert_eq!(wf.primary_target, Some(WorkflowTarget::SavedConfigMd));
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

    // Seed existing SavedConfigMd via creator save.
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
                WorkflowTarget::SavedConfigMd,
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
        Some("Could not save .agentmonitor/savedconfig.md: Access is denied (os error 5)")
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
            w.set_file(WorkflowTarget::AgentsMd, "# Different\n");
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

    // Dismissing the half-covered banner hides it on floor while keeping dismissed = true.
    rig.send(WorkflowMsg::DismissFlag(true));
    assert!(rig.app.floor.as_ref().unwrap().workflow.dismissed);
    let _ = screens::floor::view(&rig.app);
    let _ = rig.app.view(iced::window::Id::unique());

    // Refused target renders refused card cleanly.
    rig.send(WorkflowMsg::OpenTarget(WorkflowTarget::DotClaudeMd));
    assert!(matches!(rig.ui().stage, WorkflowStage::Refused { .. }));
    let _ = screens::workflow::view(&rig.app);
}

#[test]
fn save_review_replica_toggle_updates_read_by_dynamically() {
    let mut rig = Rig::new("reach");
    rig.send(WorkflowMsg::OpenCreator);
    rig.send(WorkflowMsg::StartFromTemplate);
    rig.send(WorkflowMsg::OpenSaveReview);

    let ui = rig.ui();
    let doc = ui.doc.as_ref().unwrap();

    let replicas_on = vec![
        ReplicaChoice {
            plan: ReplicaPlan {
                target: WorkflowTarget::AgentsMd,
                file_name: "AGENTS.md".into(),
                action: ReplicaAction::Create,
            },
            checked: true,
        },
        ReplicaChoice {
            plan: ReplicaPlan {
                target: WorkflowTarget::ClaudeMd,
                file_name: "CLAUDE.md".into(),
                action: ReplicaAction::Create,
            },
            checked: true,
        },
        ReplicaChoice {
            plan: ReplicaPlan {
                target: WorkflowTarget::GeminiMd,
                file_name: "GEMINI.md".into(),
                action: ReplicaAction::Create,
            },
            checked: true,
        },
    ];
    let mut status_with_gemini = ui.status.clone();
    status_with_gemini
        .summary
        .reach
        .push(crate::workflow::ProviderReach {
            provider: "gemini".into(),
            label: "Gemini".into(),
            state: ReachState::NotRead,
            detail: "Gemini reads GEMINI.md".into(),
        });
    let reach_on = compute_post_save_reach(
        WorkflowTarget::SavedConfigMd,
        doc,
        &status_with_gemini,
        &replicas_on,
    );
    assert_eq!(
        reach_on
            .iter()
            .find(|r| r.provider == "claude")
            .unwrap()
            .state,
        ReachState::Reads
    );
    assert_eq!(
        reach_on
            .iter()
            .find(|r| r.provider == "antigravity")
            .unwrap()
            .state,
        ReachState::Reads
    );
    assert_eq!(
        reach_on
            .iter()
            .find(|r| r.provider == "gemini")
            .unwrap()
            .state,
        ReachState::Reads
    );

    // Unchecking CLAUDE.md (with parent CLAUDE.md) and AGENTS.md and GEMINI.md flips them to NotRead.
    status_with_gemini.summary.parent_file = Some(PathBuf::from("D:\\Koding\\CLAUDE.md"));
    let replicas_off: Vec<ReplicaChoice> = replicas_on
        .into_iter()
        .map(|mut r| {
            r.checked = false;
            r
        })
        .collect();
    let reach_off = compute_post_save_reach(
        WorkflowTarget::SavedConfigMd,
        doc,
        &status_with_gemini,
        &replicas_off,
    );
    assert_eq!(
        reach_off
            .iter()
            .find(|r| r.provider == "claude")
            .unwrap()
            .state,
        ReachState::NotRead
    );
    assert_eq!(
        reach_off
            .iter()
            .find(|r| r.provider == "antigravity")
            .unwrap()
            .state,
        ReachState::NotRead
    );
    assert_eq!(
        reach_off
            .iter()
            .find(|r| r.provider == "gemini")
            .unwrap()
            .state,
        ReachState::NotRead
    );
}

#[test]
fn fake_backend_auto_replicates_missing_needed_files_and_skips_diverged() {
    let mut rig = Rig::new("autorep");
    let fid = rig.fid;
    if let Some(fake) = rig
        .app
        .backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
    {
        if let Some(w) = fake.workflow_mut(fid) {
            w.set_file(WorkflowTarget::SavedConfigMd, "# Master\n\n- Rule 1\n");
        }
    }
    rig.send(WorkflowMsg::OpenTarget(WorkflowTarget::SavedConfigMd));
    let wf = &rig.app.floor.as_ref().unwrap().workflow;
    assert!(!wf.half_covered);
    assert!(rig
        .ui()
        .status
        .files
        .iter()
        .any(|f| f.target == WorkflowTarget::AgentsMd));
    assert!(rig
        .ui()
        .status
        .files
        .iter()
        .any(|f| f.target == WorkflowTarget::ClaudeMd));

    // Diverged CLAUDE.md is preserved as SkipDiverged and unchecked by default in Save Review.
    if let Some(fake) = rig
        .app
        .backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
    {
        if let Some(w) = fake.workflow_mut(fid) {
            w.set_file(WorkflowTarget::ClaudeMd, "# Diverged\n");
        }
    }
    rig.send(WorkflowMsg::OpenTarget(WorkflowTarget::SavedConfigMd));
    let rules_id = rig.ui().doc.as_ref().unwrap().sections[0].id.clone();
    rig.send(WorkflowMsg::SelectSection(rules_id));
    rig.send(WorkflowMsg::ListItemEdit(0, "Rule 1 edited".into()));
    rig.send(WorkflowMsg::OpenSaveReview);
    let sr = rig.ui().save_review.as_ref().unwrap();
    let claude_choice = sr
        .replicas
        .iter()
        .find(|r| r.plan.target == WorkflowTarget::ClaudeMd)
        .unwrap();
    assert_eq!(claude_choice.plan.action, ReplicaAction::SkipDiverged);
    assert!(!claude_choice.checked);

    // Toggling SkipDiverged ON updates it on save.
    rig.send(WorkflowMsg::ToggleReplica(WorkflowTarget::ClaudeMd, true));
    assert!(
        rig.ui()
            .save_review
            .as_ref()
            .unwrap()
            .replicas
            .iter()
            .find(|r| r.plan.target == WorkflowTarget::ClaudeMd)
            .unwrap()
            .checked
    );
}

#[test]
fn subsection_add_edit_rename_move_delete_and_always_description() {
    let mut rig = Rig::new("subsec");
    rig.send(WorkflowMsg::OpenCreator);
    rig.send(WorkflowMsg::StartFromTemplate);

    // Select ## Rules (index 1) and add two ### sub-sections.
    let rules_id = rig.ui().doc.as_ref().unwrap().sections[1].id.clone();
    rig.send(WorkflowMsg::SelectSection(rules_id.clone()));
    rig.send(WorkflowMsg::AddSubSection);
    let sub1_id = rig.ui().selected_sec.clone().unwrap();
    assert_eq!(rig.ui().selected_section().unwrap().level, 3);
    assert!(matches!(
        rig.ui().selected_section().unwrap().body,
        SectionBody::Description { .. }
    ));

    // Rename sub1 and edit description; level == 3 must refuse switching to ContentKind::List.
    rig.send(WorkflowMsg::SectionTitle("First sub".into()));
    rig.send(WorkflowMsg::DescAction(text_editor::Action::Edit(
        text_editor::Edit::Insert('X'),
    )));
    rig.send(WorkflowMsg::SetContentKind(ContentKind::List));
    assert!(matches!(
        rig.ui().selected_section().unwrap().body,
        SectionBody::Description { .. }
    ));
    let _ = screens::workflow::view(&rig.app);

    // Add second ### sub-section under the same ## parent.
    rig.send(WorkflowMsg::AddSubSection);
    let sub2_id = rig.ui().selected_sec.clone().unwrap();
    rig.send(WorkflowMsg::SectionTitle("Second sub".into()));

    let titles = |rig: &Rig| -> Vec<String> {
        rig.ui()
            .doc
            .as_ref()
            .unwrap()
            .sections
            .iter()
            .map(|s| format!("{}:{}", s.level, s.title))
            .collect()
    };
    let t0 = titles(&rig);
    assert_eq!(t0[1], "2:Rules");
    assert_eq!(t0[2], "3:First sub");
    assert_eq!(t0[3], "3:Second sub");
    assert_eq!(t0[4], "2:Agents");

    // Moving sub2 up swaps within ## Rules; moving sub1 up further is a no-op (bounded by parent).
    rig.send(WorkflowMsg::MoveSectionUp(3));
    let t1 = titles(&rig);
    assert_eq!(t1[2], "3:Second sub");
    assert_eq!(t1[3], "3:First sub");
    rig.send(WorkflowMsg::MoveSectionUp(2));
    assert_eq!(titles(&rig), t1);

    // Moving parent ## Rules down moves the whole subtree (Rules + Second sub + First sub) past ## Agents!
    rig.send(WorkflowMsg::MoveSectionDown(1));
    let t2 = titles(&rig);
    assert_eq!(t2[1], "2:Agents");
    assert_eq!(t2[2], "2:Rules");
    assert_eq!(t2[3], "3:Second sub");
    assert_eq!(t2[4], "3:First sub");

    // Removing parent ## Rules removes its entire subtree (including both ### children).
    rig.send(WorkflowMsg::SelectSection(sub1_id.clone()));
    rig.send(WorkflowMsg::RemoveSection(2));
    let t3 = titles(&rig);
    assert!(!t3
        .iter()
        .any(|s| s.contains("Rules") || s.contains("First sub") || s.contains("Second sub")));
    assert_ne!(rig.ui().selected_sec.as_deref(), Some(sub1_id.as_str()));
    assert_ne!(rig.ui().selected_sec.as_deref(), Some(sub2_id.as_str()));
}

#[test]
fn drift_preview_adoption_and_dismissal_are_explicit() {
    use crate::workflow::WorkflowResolveAction;
    let mut rig = Rig::new("m26b-drift");
    let fid = rig.fid;
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    let wf = fake.workflow_mut(fid).unwrap();
    wf.set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    wf.set_file(WorkflowTarget::AgentsMd, "# New agents\n");
    wf.set_file(WorkflowTarget::ClaudeMd, "# New Claude\n");
    rig.send(WorkflowMsg::OpenScreen);
    assert_eq!(rig.ui().status.drift.len(), 2);
    let drift = rig
        .ui()
        .status
        .drift
        .iter()
        .find(|d| d.target == WorkflowTarget::AgentsMd.to_core())
        .unwrap()
        .clone();
    rig.send(WorkflowMsg::PreviewDrift(drift.clone()));
    assert!(rig.ui().drift_preview.is_some());
    rig.send(WorkflowMsg::ChooseDriftAction(
        WorkflowResolveAction::Dismiss,
    ));
    rig.send(WorkflowMsg::CloseDrift);
    assert_eq!(rig.ui().status.drift.len(), 2);
    rig.send(WorkflowMsg::PreviewDrift(drift));
    rig.send(WorkflowMsg::ChooseDriftAction(
        WorkflowResolveAction::Dismiss,
    ));
    rig.send(WorkflowMsg::ConfirmDrift);
    assert_eq!(rig.ui().status.drift.len(), 1);
    let drift = rig.ui().status.drift[0].clone();
    rig.send(WorkflowMsg::PreviewDrift(drift));
    rig.send(WorkflowMsg::ChooseDriftAction(
        WorkflowResolveAction::UseNew,
    ));
    let _ = screens::workflow::view(&rig.app);
    rig.send(WorkflowMsg::ConfirmDrift);
    rig.tick(); // Resolution requests a fresh asynchronous editor load.
    assert_eq!(rig.ui().raw_text, "# New Claude\n");
    assert!(rig.ui().drift_result.as_ref().unwrap().error.is_none());
}

#[test]
fn rewrite_requires_current_editor_and_changes_only_the_draft() {
    use crate::workflow::{WorkflowReviewReport, WorkflowReviewTarget, WorkflowRevision};
    let mut rig = Rig::new("m26b-rewrite");
    let fid = rig.fid;
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    fake.workflow_mut(fid)
        .unwrap()
        .set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    rig.send(WorkflowMsg::OpenScreen);
    let hash = rig.ui().hash.clone();
    let report = WorkflowReviewReport {
        target: WorkflowReviewTarget::File(WorkflowTarget::SavedConfigMd.to_core()),
        expected_hashes: vec![WorkflowRevision {
            target: WorkflowTarget::SavedConfigMd.to_core(),
            hash: hash.clone(),
            modified: None,
        }],
        draft_hash: None,
        provider: "codex".into(),
        model: "test".into(),
        time: String::new(),
        markdown: "```workflow-rewrite\n# Rewritten\n```".into(),
    };
    rig.app.workflow_ui.get_mut(&fid).unwrap().review_report = Some(report);
    rig.send(WorkflowMsg::PreviewRewrite);
    assert!(rig.ui().review_rewrite_open);
    rig.send(WorkflowMsg::ConfirmRewrite);
    assert_eq!(rig.ui().hash, hash);
    assert_eq!(rig.ui().raw_text, "# Master\n");
    assert_eq!(doc_render(rig.ui().doc.as_ref().unwrap()), "# Rewritten\n");
    assert!(rig.ui().is_dirty());
    assert!(rig.ui().suggested_rewrite().is_none());
    rig.send(WorkflowMsg::UndoRewrite);
    assert_eq!(doc_render(rig.ui().doc.as_ref().unwrap()), "# Master\n");
    // A disk change between preview and confirmation is rejected by the fresh read.
    rig.send(WorkflowMsg::PreviewRewrite);
    assert!(rig.ui().review_rewrite_open);
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    fake.workflow_mut(fid)
        .unwrap()
        .set_file(WorkflowTarget::SavedConfigMd, "# Concurrent edit\n");
    rig.send(WorkflowMsg::ConfirmRewrite);
    assert_eq!(doc_render(rig.ui().doc.as_ref().unwrap()), "# Master\n");
    assert!(rig.ui().review_stale_source);
    assert!(rig.ui().suggested_rewrite().is_none());
}

#[test]
fn selecting_review_files_preserves_editor_and_previews_exact_input() {
    use crate::workflow::WorkflowReviewTarget;
    let mut rig = Rig::new("m26b-review-input");
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    let wf = fake.workflow_mut(rig.fid).unwrap();
    wf.set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    wf.set_file(WorkflowTarget::AgentsMd, "# Agent rules\n");
    rig.send(WorkflowMsg::OpenScreen);
    rig.send(WorkflowMsg::AddSection);
    let draft = doc_render(rig.ui().doc.as_ref().unwrap());
    assert!(rig.ui().is_dirty());
    rig.send(WorkflowMsg::OpenReview);
    let input = rig.ui().review_outbound_text().unwrap();
    let value: serde_json::Value = serde_json::from_str(&input).unwrap();
    assert_eq!(value["before"], "# Master\n");
    assert_eq!(value["after"], draft);
    rig.send(WorkflowMsg::SelectReviewFile(WorkflowTarget::AgentsMd));
    assert_eq!(
        rig.ui().review_outbound_text().as_deref(),
        Some("# Agent rules\n")
    );
    assert_eq!(rig.ui().target, Some(WorkflowTarget::SavedConfigMd));
    assert_eq!(doc_render(rig.ui().doc.as_ref().unwrap()), draft);
    rig.send(WorkflowMsg::SelectReviewTarget(WorkflowReviewTarget::Draft));
    assert_eq!(
        rig.ui().review_outbound_text().as_deref(),
        Some(input.as_str())
    );
}

#[test]
fn late_review_events_cannot_replace_the_last_success() {
    use crate::ai_job::{AiJobEvent, AiJobKind, AiJobNote, AiJobPhase, AiJobResult};
    use crate::workflow::{WorkflowReviewReport, WorkflowReviewTarget};
    let mut rig = Rig::new("m26b-review-late");
    let fid = rig.fid;
    rig.send(WorkflowMsg::OpenReview);
    let report = WorkflowReviewReport {
        target: WorkflowReviewTarget::Draft,
        expected_hashes: Vec::new(),
        draft_hash: None,
        provider: "codex".into(),
        model: "demo".into(),
        time: String::new(),
        markdown: "last successful report".into(),
    };
    let ui = rig.app.workflow_ui.get_mut(&fid).unwrap();
    ui.review_report = Some(report.clone());
    ui.review_run = Some("new".into());
    ui.review_pending = Some(crate::workflow::ReviewPending {
        job: "new".into(),
        target: WorkflowReviewTarget::Draft,
        expected: Vec::new(),
        draft_hash: None,
    });
    let ev = |job: &str, phase, result: Option<AiJobResult>| AiJobEvent {
        job: job.into(),
        kind: AiJobKind::WorkflowReview,
        phase,
        step: None,
        reason: None,
        temp: None,
        started_at: None,
        provider: "codex".into(),
        model: "demo".into(),
        result,
        warnings: Vec::new(),
        prd: None,
        generate: None,
    };
    // A finished job that is not the current one changes nothing.
    rig.app.apply_ai_job_note(
        fid,
        AiJobNote::Event(Box::new(ev(
            "old",
            AiJobPhase::Completed,
            Some(AiJobResult {
                markdown: "late".into(),
                ..Default::default()
            }),
        ))),
    );
    assert_eq!(rig.ui().review_report.as_ref(), Some(&report));
    assert_eq!(rig.ui().review_run.as_deref(), Some("new"));
    // The current job being cancelled keeps the last success as well.
    rig.app.apply_ai_job_note(
        fid,
        AiJobNote::Event(Box::new(ev("new", AiJobPhase::Cancelled, None))),
    );
    assert_eq!(rig.ui().review_report.as_ref(), Some(&report));
    assert!(rig.ui().review_pending.is_none());
}

#[test]
fn non_drift_root_revision_changes_disable_review_and_rewrite() {
    use crate::workflow::{WorkflowReviewReport, WorkflowReviewTarget};
    let mut rig = Rig::new("m26b-nondrift-revision");
    let fid = rig.fid;
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    let wf = fake.workflow_mut(fid).unwrap();
    wf.set_file(WorkflowTarget::AgentsMd, "# Original root\n");
    wf.set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    rig.send(WorkflowMsg::OpenTarget(WorkflowTarget::AgentsMd));
    rig.send(WorkflowMsg::OpenReview);
    let revision = rig
        .ui()
        .status
        .revisions
        .iter()
        .find(|r| r.target == WorkflowTarget::AgentsMd.to_core())
        .unwrap()
        .clone();
    let report = WorkflowReviewReport {
        target: WorkflowReviewTarget::File(revision.target),
        expected_hashes: vec![revision],
        draft_hash: None,
        provider: "codex".into(),
        model: "demo".into(),
        time: String::new(),
        markdown: "```workflow-rewrite\n# Proposed\n```".into(),
    };
    rig.app.workflow_ui.get_mut(&fid).unwrap().review_report = Some(report);
    assert!(rig.ui().review_outbound_text().is_some());
    assert!(rig.ui().suggested_rewrite().is_some());
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    let wf = fake.workflow_mut(fid).unwrap();
    wf.set_file(WorkflowTarget::AgentsMd, "# Changed root\n");
    wf.set_file(WorkflowTarget::SavedConfigMd, "# Later master\n");
    rig.app
        .backend
        .send(fid, crate::bridge::EngineCommand::WorkflowStatus);
    rig.tick();
    assert!(rig.ui().status.drift.is_empty());
    assert!(rig.ui().review_outbound_text().is_none());
    assert!(rig.ui().suggested_rewrite().is_none());
    assert_eq!(rig.ui().raw_text, "# Original root\n");
}

fn logged_in_choice(rig: &Rig) -> (crate::model::Provider, String) {
    rig.app
        .providers
        .iter()
        .find(|p| p.login == LoginState::LoggedIn && !p.models.is_empty())
        .map(|p| (p.cfg.provider, p.models[0].clone()))
        .expect("demo logged-in provider")
}

#[test]
fn review_job_runs_to_a_report_and_leaves_the_draft_alone() {
    use crate::ai_job::{AiJobMsg, AiJobPhase, AiUse};
    let mut rig = Rig::new("m27-review-job");
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    fake.workflow_mut(rig.fid)
        .unwrap()
        .set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    rig.send(WorkflowMsg::OpenScreen);
    rig.send(WorkflowMsg::AddSection);
    rig.send(WorkflowMsg::OpenReview);
    let draft = doc_render(rig.ui().doc.as_ref().unwrap());
    let outbound = rig.ui().review_outbound_text().unwrap();
    let (provider, model) = logged_in_choice(&rig);
    let _ = rig.app.update(Message::AiJob(AiJobMsg::PickProvider(
        AiUse::WorkflowReview,
        provider,
    )));
    let _ = rig.app.update(Message::AiJob(AiJobMsg::PickModel(
        AiUse::WorkflowReview,
        model.clone(),
    )));
    assert_eq!(
        rig.app.ai_choice(AiUse::WorkflowReview),
        (provider, model.clone())
    );
    rig.send(WorkflowMsg::StartReview);
    let job = rig.ui().review_run.clone().expect("job id");
    assert!(rig.ui().review_pending.is_some());
    // The fake walks Starting, Running, Completed on timers (about 9 s of ticks).
    for _ in 0..200 {
        rig.tick();
    }
    let ev = rig.app.ai_ui[&rig.fid].jobs.get(&job).expect("job event");
    assert_eq!(ev.phase, AiJobPhase::Completed);
    let report = rig.ui().review_report.as_ref().expect("report");
    assert_eq!(report.provider, provider.id());
    assert_eq!(report.model, model);
    assert!(report.markdown.contains("workflow-rewrite"));
    assert!(rig.ui().review_pending.is_none());
    // Nothing touched the editor or the exact input.
    assert_eq!(doc_render(rig.ui().doc.as_ref().unwrap()), draft);
    assert!(rig.ui().is_dirty());
    assert_eq!(
        rig.ui().review_outbound_text().as_deref(),
        Some(outbound.as_str())
    );
    let _ = screens::workflow::view(&rig.app);
}

#[test]
fn review_does_not_start_for_a_logged_out_provider_or_unknown_model() {
    use crate::ai_job::{AiJobMsg, AiUse};
    let mut rig = Rig::new("m27-review-blocked");
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    fake.workflow_mut(rig.fid)
        .unwrap()
        .set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    rig.send(WorkflowMsg::OpenScreen);
    rig.send(WorkflowMsg::OpenReview);
    assert!(rig.ui().review_outbound_text().is_some());
    let (provider, _) = logged_in_choice(&rig);
    // An unknown model is refused with a reason and nothing starts.
    let _ = rig.app.update(Message::AiJob(AiJobMsg::PickModel(
        AiUse::WorkflowReview,
        "no-such-model".into(),
    )));
    rig.send(WorkflowMsg::StartReview);
    assert!(rig.ui().review_run.is_none());
    assert!(crate::screens::ai_pick::blocker(&rig.app, AiUse::WorkflowReview).is_some());
    // A logged-out provider is refused too.
    let _ = rig.app.update(Message::AiJob(AiJobMsg::PickProvider(
        AiUse::WorkflowReview,
        provider,
    )));
    for p in &mut rig.app.providers {
        if p.cfg.provider == provider {
            p.login = LoginState::NotLoggedIn;
        }
    }
    rig.send(WorkflowMsg::StartReview);
    assert!(rig.ui().review_run.is_none());
    let reason = crate::screens::ai_pick::blocker(&rig.app, AiUse::WorkflowReview).unwrap();
    assert!(reason.contains("Not logged in"), "{reason}");
    let _ = screens::workflow::view(&rig.app);
}

#[test]
fn saving_dirty_master_refreshes_drift_even_after_master_becomes_newer() {
    use crate::workflow::WorkflowResolveAction;
    let mut rig = Rig::new("m26b-save-refresh");
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    let wf = fake.workflow_mut(rig.fid).unwrap();
    wf.set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    wf.set_file(WorkflowTarget::AgentsMd, "# New agents\n");
    rig.send(WorkflowMsg::OpenScreen);
    let original = rig.ui().status.drift[0].clone();
    rig.send(WorkflowMsg::AddSection);
    rig.send(WorkflowMsg::PreviewDrift(original.clone()));
    rig.send(WorkflowMsg::ChooseDriftAction(
        WorkflowResolveAction::UseNew,
    ));
    rig.send(WorkflowMsg::ConfirmDrift);
    assert!(rig.ui().is_dirty());
    assert!(rig.ui().drift_error.is_some());
    rig.send(WorkflowMsg::SaveDraftForDrift);
    assert!(rig.ui().save_review.is_some());
    assert!(rig.ui().drift_resume.is_some());
    rig.send(WorkflowMsg::ConfirmSave);
    rig.tick();
    rig.tick();
    let preview = rig.ui().drift_preview.as_ref().expect("fresh comparison");
    assert_ne!(preview.drift.master.hash, original.master.hash);
    assert_eq!(preview.drift.root, original.root);
    assert!(rig.ui().status.drift.is_empty());
    assert!(rig.ui().drift_action.is_none());
    assert!(!rig.ui().is_dirty());
}

#[test]
fn incomplete_revision_coverage_disables_review_and_preserves_editor() {
    use crate::workflow::{WorkflowReviewReport, WorkflowReviewTarget};
    let mut rig = Rig::new("m26b-incomplete-revisions");
    let fid = rig.fid;
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    let wf = fake.workflow_mut(fid).unwrap();
    wf.set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    wf.set_file(WorkflowTarget::AgentsMd, "# New agents\n");
    rig.send(WorkflowMsg::OpenScreen);
    let drift = rig.ui().status.drift[0].clone();
    rig.send(WorkflowMsg::PreviewDrift(drift.clone()));
    rig.send(WorkflowMsg::OpenReview);
    let target = WorkflowReviewTarget::Drift(drift.target);
    rig.send(WorkflowMsg::SelectReviewTarget(target));
    rig.send(WorkflowMsg::SelectRewriteDestination(
        WorkflowTarget::SavedConfigMd,
    ));
    let report = WorkflowReviewReport {
        target,
        expected_hashes: vec![drift.master.clone(), drift.root.clone()],
        draft_hash: None,
        provider: "codex".into(),
        model: "demo".into(),
        time: String::new(),
        markdown: "```workflow-rewrite\n# Proposed\n```".into(),
    };
    let ui = rig.app.workflow_ui.get_mut(&fid).unwrap();
    ui.review_report = Some(report);
    assert!(ui.review_outbound_text().is_some());
    assert!(ui.suggested_rewrite().is_some());
    ui.status.revisions.retain(|r| r.target != drift.target);
    assert!(ui.review_outbound_text().is_none());
    assert!(ui.suggested_rewrite().is_none());
    ui.status.revisions.clear();
    assert!(ui.review_outbound_text().is_none());
    assert!(ui.suggested_rewrite().is_none());
    assert_eq!(ui.raw_text, "# Master\n");
    assert_eq!(doc_render(ui.doc.as_ref().unwrap()), "# Master\n");
}

/// The workflow editor in a headless window with a suggested rewrite ready to load;
/// `before_load` runs before it is loaded.
fn load_workflow_rewrite(
    tag: &str,
    before_load: impl FnOnce(&mut Rig, &mut Headed),
) -> (Rig, Headed) {
    use crate::workflow::{WorkflowReviewReport, WorkflowReviewTarget, WorkflowRevision};
    let mut rig = Rig::new(tag);
    let fid = rig.fid;
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    fake.workflow_mut(fid).unwrap().set_file(
        WorkflowTarget::SavedConfigMd,
        "# Master\n\n## Rules\n\nbody\n",
    );
    rig.send(WorkflowMsg::OpenScreen);
    let mut ui = Headed::new(&mut rig.app);
    ui.resize(1600.0, 2000.0);
    ui.redraw(&mut rig.app);
    before_load(&mut rig, &mut ui);
    let target = WorkflowReviewTarget::File(WorkflowTarget::SavedConfigMd.to_core());
    let draft = rig.ui().is_dirty();
    let report = WorkflowReviewReport {
        target: if draft {
            WorkflowReviewTarget::Draft
        } else {
            target
        },
        expected_hashes: vec![WorkflowRevision {
            target: WorkflowTarget::SavedConfigMd.to_core(),
            hash: rig.ui().hash.clone(),
            modified: None,
        }],
        draft_hash: draft.then(|| {
            am_core::prd_template::sha(doc_render(rig.ui().doc.as_ref().unwrap()).as_bytes())
        }),
        provider: "codex".into(),
        model: "test".into(),
        time: String::new(),
        markdown: "````workflow-rewrite\n# Rewritten\n\n## Rules\n\nnew body\n````".into(),
    };
    let wf = rig.app.workflow_ui.get_mut(&fid).unwrap();
    if draft {
        wf.review_target = Some(WorkflowReviewTarget::Draft);
    }
    wf.review_report = Some(report);
    rig.send(WorkflowMsg::PreviewRewrite);
    rig.send(WorkflowMsg::ConfirmRewrite);
    ui.redraw(&mut rig.app);
    (rig, ui)
}

fn workflow_text(rig: &Rig) -> String {
    doc_render(rig.ui().doc.as_ref().unwrap())
}

/// The description box of the section "Rules", after selecting it.
fn workflow_desc(rig: &mut Rig) -> String {
    let id = rig.ui().doc.as_ref().unwrap().sections[1].id.clone();
    rig.send(WorkflowMsg::SelectSection(id.clone()));
    format!("workflow.desc@f{}/{id}", rig.fid)
}

/// M27 F7 (AMN-183): "Load rewrite into editor" is one undo step: Ctrl+Z puts the document back.
#[test]
fn m27_fe3_loading_a_workflow_rewrite_is_one_undo_step() {
    let mut before = String::new();
    let (mut rig, mut ui) =
        load_workflow_rewrite("m27-fe3-rewrite", |rig, _| before = workflow_text(rig));
    let after = workflow_text(&rig);
    assert!(after.contains("# Rewritten"), "{after}");
    assert!(rig.ui().is_dirty());
    assert!(!ui.any_focused(&rig.app));
    ui.undo(&mut rig.app, false);
    assert_eq!(workflow_text(&rig), before);
    assert!(!rig.ui().is_dirty(), "the saved text is back");
    ui.undo(&mut rig.app, true);
    assert_eq!(workflow_text(&rig), after);
    assert!(rig.ui().is_dirty());
    // With the description box focused.
    let desc = workflow_desc(&mut rig);
    ui.click_box(&mut rig.app, &desc);
    ui.undo(&mut rig.app, false);
    assert_eq!(workflow_text(&rig), before);
    ui.undo(&mut rig.app, true);
    assert_eq!(workflow_text(&rig), after);
}

#[test]
fn a6_5_workflow_typing_and_rewrite_undo_in_the_order_they_happened() {
    let mut unedited = String::new();
    let mut typed = String::new();
    let (mut rig, mut ui) = load_workflow_rewrite("a6-5-wf-order", |rig, ui| {
        unedited = workflow_text(rig);
        let desc = workflow_desc(rig);
        ui.click_box(&mut rig.app, &desc);
        ui.type_text(&mut rig.app, "mine");
        typed = workflow_text(rig);
    });
    assert_ne!(unedited, typed);
    let after = workflow_text(&rig);
    let desc = workflow_desc(&mut rig);
    ui.click_box(&mut rig.app, &desc);
    ui.type_text(&mut rig.app, "w");
    let newer = workflow_text(&rig);
    ui.unfocus(&mut rig.app);
    for want in [&after, &typed, &unedited] {
        ui.undo(&mut rig.app, false);
        assert_eq!(&workflow_text(&rig), want);
    }
    for want in [&typed, &after, &newer] {
        ui.undo(&mut rig.app, true);
        assert_eq!(&workflow_text(&rig), want);
    }
}

#[test]
fn a6_5_the_workflow_button_and_the_keys_share_one_step() {
    let mut before = String::new();
    let (mut rig, mut ui) =
        load_workflow_rewrite("a6-5-wf-button", |rig, _| before = workflow_text(rig));
    let after = workflow_text(&rig);
    ui.click_text(&mut rig.app, "Undo suggested rewrite");
    assert_eq!(workflow_text(&rig), before);
    ui.undo(&mut rig.app, true);
    assert_eq!(workflow_text(&rig), after);
    ui.undo(&mut rig.app, false);
    assert_eq!(workflow_text(&rig), before);
}

/// A1.13 (m27-fix2): Close returns to the editor while the review keeps running; the toolbar
/// strip shows the job; "Show review" opens the panel on the same job; the job finishes by itself.
#[test]
fn a1_13_close_while_a_review_runs_keeps_the_job_and_show_reopens_it() {
    use crate::ai_job::{AiJobMsg, AiJobPhase, AiUse};
    let mut rig = Rig::new("a1-13-close");
    let fake = rig
        .app
        .backend
        .as_any_mut()
        .unwrap()
        .downcast_mut::<FakeBackend>()
        .unwrap();
    fake.workflow_mut(rig.fid)
        .unwrap()
        .set_file(WorkflowTarget::SavedConfigMd, "# Master\n");
    rig.send(WorkflowMsg::OpenScreen);
    rig.send(WorkflowMsg::OpenReview);
    let (provider, model) = logged_in_choice(&rig);
    let _ = rig.app.update(Message::AiJob(AiJobMsg::PickProvider(
        AiUse::WorkflowReview,
        provider,
    )));
    let _ = rig.app.update(Message::AiJob(AiJobMsg::PickModel(
        AiUse::WorkflowReview,
        model,
    )));
    rig.send(WorkflowMsg::StartReview);
    let job = rig.ui().review_run.clone().expect("job id");
    let phase = |rig: &Rig| rig.app.ai_ui[&rig.fid].jobs.get(&job).map(|e| e.phase);
    let mut guard = 0;
    while !matches!(phase(&rig), Some(AiJobPhase::Running)) {
        rig.tick();
        guard += 1;
        assert!(guard < 400, "the fake job never reached Running");
    }
    assert!(rig.ui().review_open);

    // Close: the editor is back, the job is not cancelled, the toolbar strip is there.
    rig.send(WorkflowMsg::CloseReview);
    assert!(!rig.ui().review_open);
    assert_eq!(rig.ui().review_run.as_deref(), Some(job.as_str()));
    assert_eq!(
        phase(&rig),
        Some(AiJobPhase::Running),
        "Close must not cancel"
    );
    let shown = screens::workflow::toolbar_job(&rig.app, rig.ui()).expect("toolbar job");
    assert!(!shown.phase.is_final());
    let _ = screens::workflow::view(&rig.app);

    // Show review: the panel opens on the same, still running job.
    rig.send(WorkflowMsg::OpenReview);
    assert!(rig.ui().review_open);
    assert_eq!(rig.ui().review_run.as_deref(), Some(job.as_str()));
    assert_eq!(phase(&rig), Some(AiJobPhase::Running));
    let _ = screens::workflow::view(&rig.app);

    // Close again and let it finish: the report arrives without the panel being open.
    rig.send(WorkflowMsg::CloseReview);
    for _ in 0..400 {
        rig.tick();
        if phase(&rig) == Some(AiJobPhase::Completed) {
            break;
        }
    }
    assert_eq!(phase(&rig), Some(AiJobPhase::Completed));
    assert!(!rig.ui().review_open);
    assert!(
        rig.ui().review_report.is_some(),
        "the report is kept for Show review"
    );
    let done = screens::workflow::toolbar_job(&rig.app, rig.ui()).expect("job event");
    assert!(
        done.phase.is_final(),
        "a finished job draws no running strip"
    );
    let _ = screens::workflow::view(&rig.app);
}

#[test]
fn a6_5_reloading_the_workflow_file_forgets_the_rewrite_step() {
    let (mut rig, mut ui) = load_workflow_rewrite("a6-5-wf-reload", |rig, ui| {
        let desc = workflow_desc(rig);
        ui.click_box(&mut rig.app, &desc);
        ui.type_text(&mut rig.app, "discarded");
    });
    rig.send(WorkflowMsg::Reload);
    rig.tick();
    ui.redraw(&mut rig.app);
    let reloaded = workflow_text(&rig);
    assert!(!rig.ui().is_dirty());
    ui.undo(&mut rig.app, false);
    assert_eq!(workflow_text(&rig), reloaded);
}
