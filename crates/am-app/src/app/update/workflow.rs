//! `App::update` handlers for the project workflow file feature (M24a, plan-m24.md §5).

#![allow(unused_imports)]

use crate::app::*;
use crate::bridge::EngineCommand;
use crate::workflow::{
    add_subsection, can_convert_to_list, doc_default_template, doc_empty_template, doc_render,
    list_to_description, move_section_down, move_section_up, remove_section_subtree, BridgeAction,
    ContentKind, EditorMode, LineEnding, ListStyle, ReplicaAction, ReplicaChoice, ReplicaPlan,
    SaveReviewState, Section, SectionBody, WorkflowMsg, WorkflowNote, WorkflowStage,
    WorkflowTarget, WorkflowUi,
};
use iced::Task;

impl App {
    pub(crate) fn workflow_ui_active(&self) -> Option<&WorkflowUi> {
        let fid = self.active_floor_id()?;
        self.workflow_ui.get(&fid)
    }

    pub(crate) fn ensure_workflow_screen_loaded(&mut self) {
        let Some(fid) = self.active_floor_id() else {
            return;
        };
        if let Some(summary) = self.floor.as_ref().map(|f| f.workflow.clone()) {
            let ui = self.workflow_ui.entry(fid).or_default();
            ui.status.summary = summary;
        }
        let ui = self.workflow_ui.entry(fid).or_default();
        ui.floor_menu_open = false;
        let already_open = ui.is_dirty()
            || matches!(
                ui.stage,
                WorkflowStage::Editing
                    | WorkflowStage::CreateChoice { .. }
                    | WorkflowStage::Refused { .. }
                    | WorkflowStage::PickFile
            );
        if already_open {
            self.backend.send(fid, EngineCommand::WorkflowStatus);
            return;
        }
        let target = ui
            .status
            .summary
            .primary_target
            .unwrap_or(WorkflowTarget::SavedConfigMd);
        self.backend.send(fid, EngineCommand::WorkflowStatus);
        self.backend.send(
            fid,
            EngineCommand::WorkflowOpen {
                target: target.to_core(),
            },
        );
    }

    pub(crate) fn sync_workflow_summary(
        &mut self,
        fid: FloorId,
        summary: crate::workflow::WorkflowSummary,
    ) {
        let ui = self.workflow_ui.entry(fid).or_default();
        ui.status.summary = summary;
    }

    pub(crate) fn update_workflow(&mut self, msg: WorkflowMsg) -> Task<Message> {
        let Some(fid) = self.active_floor_id() else {
            return Task::none();
        };
        match msg {
            WorkflowMsg::OpenScreen => {
                self.screen = Screen::Workflow;
                self.term_focused = false;
                self.tab_menu = None;
                self.ensure_workflow_screen_loaded();
            }
            WorkflowMsg::OpenCreator => {
                self.screen = Screen::Workflow;
                self.term_focused = false;
                self.tab_menu = None;
                self.workflow_ui.entry(fid).or_default().floor_menu_open = false;
                self.backend.send(fid, EngineCommand::WorkflowStatus);
                self.backend.send(
                    fid,
                    EngineCommand::WorkflowOpen {
                        target: WorkflowTarget::SavedConfigMd.to_core(),
                    },
                );
            }
            WorkflowMsg::OpenTarget(target) => {
                self.screen = Screen::Workflow;
                self.term_focused = false;
                self.tab_menu = None;
                self.workflow_ui.entry(fid).or_default().floor_menu_open = false;
                self.backend.send(fid, EngineCommand::WorkflowStatus);
                self.backend.send(
                    fid,
                    EngineCommand::WorkflowOpen {
                        target: target.to_core(),
                    },
                );
            }
            WorkflowMsg::ShowPicker => {
                self.screen = Screen::Workflow;
                self.term_focused = false;
                self.tab_menu = None;
                let ui = self.workflow_ui.entry(fid).or_default();
                ui.floor_menu_open = false;
                ui.stage = WorkflowStage::PickFile;
                self.backend.send(fid, EngineCommand::WorkflowStatus);
            }
            WorkflowMsg::DismissFlag(dismissed) => {
                self.workflow_ui.entry(fid).or_default().floor_menu_open = false;
                self.backend
                    .send(fid, EngineCommand::WorkflowDismissFlag { dismissed });
            }
            WorkflowMsg::ToggleFloorMenu => {
                let ui = self.workflow_ui.entry(fid).or_default();
                ui.floor_menu_open = !ui.floor_menu_open;
            }
            WorkflowMsg::CloseFloorMenu => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.floor_menu_open = false;
                }
            }
            WorkflowMsg::StartFromTemplate | WorkflowMsg::StartEmpty => {
                let project_name = self
                    .floor
                    .as_ref()
                    .map(|f| f.folder_name.clone())
                    .unwrap_or_default();
                let default_path = self
                    .floor
                    .as_ref()
                    .map(|f| f.folder_path.join(".agentmonitor").join("savedconfig.md"))
                    .unwrap_or_else(|| {
                        std::path::PathBuf::from(".agentmonitor").join("savedconfig.md")
                    });
                let ui = self.workflow_ui.entry(fid).or_default();
                let (target, path) = match &ui.stage {
                    WorkflowStage::CreateChoice { target, path, .. } => (*target, path.clone()),
                    _ => (WorkflowTarget::SavedConfigMd, default_path),
                };
                let doc = if matches!(msg, WorkflowMsg::StartFromTemplate) {
                    doc_default_template(&project_name, LineEnding::default_for_os())
                } else {
                    doc_empty_template(&project_name, LineEnding::default_for_os())
                };
                ui.start_draft(target, path, doc);
            }
            WorkflowMsg::SetMode(mode) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.mode = mode;
                    if mode == EditorMode::Preview {
                        ui.compare_open = false;
                    }
                }
            }
            WorkflowMsg::Reload => {
                let target = self
                    .workflow_ui
                    .get(&fid)
                    .and_then(|u| u.target)
                    .unwrap_or(WorkflowTarget::SavedConfigMd);
                self.backend.send(
                    fid,
                    EngineCommand::WorkflowOpen {
                        target: target.to_core(),
                    },
                );
            }
            WorkflowMsg::OpenExternal => {
                if let Some(ui) = self.workflow_ui.get(&fid) {
                    let can_open = !ui.is_new || matches!(ui.stage, WorkflowStage::Refused { .. });
                    if can_open {
                        if let Some(path) = ui.path.as_ref() {
                            // Launch user's OS default editor; non-fatal if desktop handler fails.
                            let _ = open::that(path);
                        }
                    }
                }
            }
            WorkflowMsg::CancelEdit => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.stage = WorkflowStage::Idle;
                    ui.doc = None;
                    ui.conflict = None;
                    ui.compare_open = false;
                    ui.save_review = None;
                    ui.save_error = None;
                    ui.toast = None;
                    ui.structure_dirty = false;
                }
                if matches!(self.modal, Some(Modal::WorkflowSaveReview)) {
                    self.modal = None;
                }
                self.screen = Screen::Agents;
            }
            WorkflowMsg::SelectSection(id) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.select_section(id);
                }
            }
            WorkflowMsg::AddSection => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.next_sec_seq += 1;
                    let id = format!("new-{}", ui.next_sec_seq);
                    if let Some(doc) = ui.doc.as_mut() {
                        doc.sections.push(Section {
                            id: id.clone(),
                            level: 2,
                            title: "New section".to_owned(),
                            body: SectionBody::List {
                                style: ListStyle::Dash,
                                items: vec![String::new()],
                            },
                            raw: String::new(),
                            dirty: true,
                            title_dirty: false,
                        });
                        ui.structure_dirty = true;
                        ui.select_section(id);
                    }
                }
            }
            WorkflowMsg::AddSubSection => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    let after_idx = ui.selected_sec.as_deref().and_then(|sel| {
                        ui.doc.as_ref().and_then(|d| {
                            d.sections
                                .iter()
                                .position(|s| s.id == sel && (s.level == 2 || s.level == 3))
                        })
                    });
                    if let Some(after_idx) = after_idx {
                        ui.next_sec_seq += 1;
                        let id = format!("new-{}", ui.next_sec_seq);
                        if let Some(doc) = ui.doc.as_mut() {
                            add_subsection(&mut doc.sections, after_idx, id.clone());
                            ui.structure_dirty = true;
                            ui.select_section(id);
                        }
                    }
                }
            }
            WorkflowMsg::MoveSectionUp(idx) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(doc) = ui.doc.as_mut() {
                        let min_idx = if doc.sections.first().is_some_and(|s| s.level <= 1) {
                            1
                        } else {
                            0
                        };
                        if move_section_up(&mut doc.sections, idx, min_idx).is_some() {
                            ui.structure_dirty = true;
                        }
                    }
                }
            }
            WorkflowMsg::MoveSectionDown(idx) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(doc) = ui.doc.as_mut() {
                        let min_idx = if doc.sections.first().is_some_and(|s| s.level <= 1) {
                            1
                        } else {
                            0
                        };
                        if move_section_down(&mut doc.sections, idx, min_idx).is_some() {
                            ui.structure_dirty = true;
                        }
                    }
                }
            }
            WorkflowMsg::RemoveSection(idx) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    let prev_sel = ui.selected_sec.clone();
                    let next_sel = if let Some(doc) = ui.doc.as_mut() {
                        let min_idx = if doc.sections.first().is_some_and(|s| s.level <= 1) {
                            1
                        } else {
                            0
                        };
                        if remove_section_subtree(&mut doc.sections, idx, min_idx) {
                            ui.structure_dirty = true;
                            let still_exists = prev_sel
                                .as_deref()
                                .is_some_and(|id| doc.sections.iter().any(|s| s.id == id));
                            if still_exists {
                                None
                            } else {
                                doc.sections
                                    .get(idx.min(doc.sections.len().saturating_sub(1)))
                                    .map(|s| s.id.clone())
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(id) = next_sel {
                        ui.select_section(id);
                    }
                }
            }
            WorkflowMsg::SectionTitle(title) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if sec.level > 0 && sec.title != title {
                            sec.title = title;
                            if sec.raw.is_empty() {
                                sec.dirty = true;
                            } else {
                                sec.title_dirty = true;
                            }
                        }
                    }
                }
            }
            WorkflowMsg::SetContentKind(kind) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    let converted = if let Some(sec) = ui.selected_section_mut() {
                        if sec.level == 3 && kind == ContentKind::List {
                            false
                        } else {
                            match (kind, &sec.body) {
                                (ContentKind::Description, SectionBody::List { style, items }) => {
                                    let text = list_to_description(*style, items);
                                    sec.body = SectionBody::Description {
                                        text,
                                        kept_verbatim: false,
                                    };
                                    sec.dirty = true;
                                    true
                                }
                                (ContentKind::List, SectionBody::Description { text, .. }) => {
                                    if let Some((style, items)) = can_convert_to_list(text) {
                                        sec.body = SectionBody::List { style, items };
                                        sec.dirty = true;
                                        true
                                    } else {
                                        false
                                    }
                                }
                                _ => false,
                            }
                        }
                    } else {
                        false
                    };
                    if converted {
                        ui.sync_desc_editor();
                    }
                }
            }
            WorkflowMsg::SetListStyle(style) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { style: cur, .. } = &mut sec.body {
                            if *cur != style {
                                *cur = style;
                                sec.dirty = true;
                            }
                        }
                    }
                }
            }
            WorkflowMsg::ListItemEdit(idx, value) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            if let Some(slot) = items.get_mut(idx) {
                                if *slot != value {
                                    *slot = value;
                                    sec.dirty = true;
                                }
                            }
                        }
                    }
                }
            }
            WorkflowMsg::ListItemAdd => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            items.push(String::new());
                            sec.dirty = true;
                        }
                    }
                }
            }
            WorkflowMsg::ListItemMoveUp(idx) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            if idx > 0 && idx < items.len() {
                                items.swap(idx, idx - 1);
                                sec.dirty = true;
                            }
                        }
                    }
                }
            }
            WorkflowMsg::ListItemMoveDown(idx) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            if idx + 1 < items.len() {
                                items.swap(idx, idx + 1);
                                sec.dirty = true;
                            }
                        }
                    }
                }
            }
            WorkflowMsg::ListItemRemove(idx) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            if idx < items.len() {
                                items.remove(idx);
                                sec.dirty = true;
                            }
                        }
                    }
                }
            }
            WorkflowMsg::DescAction(action) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.desc_editor.perform(action);
                    let next_text = ui.desc_editor.text();
                    let next_norm = next_text.trim_end_matches('\n').to_owned();
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::Description { text, .. } = &mut sec.body {
                            // Iced's text_editor::Content::text() appends a trailing '\n'.
                            // Compare against both raw and trimmed so selection/cursor moves
                            // never mark unedited verbatim sections dirty.
                            let changed = next_text != *text
                                && !(next_text.ends_with('\n') && next_norm == *text);
                            if changed {
                                *text = next_norm;
                                sec.dirty = true;
                            }
                        }
                    }
                }
            }
            WorkflowMsg::ToggleCompare => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.compare_open = !ui.compare_open;
                }
            }
            WorkflowMsg::OpenSaveReview => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    if ui.can_save() {
                        let content_changed = ui.is_new
                            || ui
                                .doc
                                .as_ref()
                                .is_some_and(|d| doc_render(d) != ui.raw_text);
                        let replicas = ui
                            .replicas
                            .iter()
                            .map(|plan| {
                                let action =
                                    if content_changed && plan.action == ReplicaAction::UpToDate {
                                        ReplicaAction::Update
                                    } else {
                                        plan.action
                                    };
                                let checked = matches!(
                                    action,
                                    ReplicaAction::Create
                                        | ReplicaAction::Update
                                        | ReplicaAction::UpToDate
                                );
                                ReplicaChoice {
                                    plan: ReplicaPlan {
                                        action,
                                        ..plan.clone()
                                    },
                                    checked,
                                }
                            })
                            .collect();
                        let notify_running = ui.running_agents > 0;
                        ui.save_review = Some(SaveReviewState {
                            replicas,
                            notify_running,
                            saving: false,
                            error: None,
                        });
                        ui.save_error = None;
                        self.modal = Some(Modal::WorkflowSaveReview);
                    }
                }
            }
            WorkflowMsg::CloseSaveReview => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.save_review = None;
                }
                if matches!(self.modal, Some(Modal::WorkflowSaveReview)) {
                    self.modal = None;
                }
            }
            WorkflowMsg::ToggleReplica(target, on) => {
                if let Some(sr) = self
                    .workflow_ui
                    .get_mut(&fid)
                    .and_then(|u| u.save_review.as_mut())
                {
                    if let Some(choice) = sr.replicas.iter_mut().find(|r| {
                        r.plan.target == target && r.plan.action != ReplicaAction::UpToDate
                    }) {
                        choice.checked = on;
                    }
                }
            }
            WorkflowMsg::ToggleNotifyRunning(on) => {
                if let Some(sr) = self
                    .workflow_ui
                    .get_mut(&fid)
                    .and_then(|u| u.save_review.as_mut())
                {
                    sr.notify_running = on;
                }
            }
            WorkflowMsg::ConfirmSave => {
                let req = if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    let (Some(target), Some(doc), Some(sr)) =
                        (ui.target, ui.doc.as_ref(), ui.save_review.as_mut())
                    else {
                        return Task::none();
                    };
                    if sr.saving {
                        return Task::none();
                    }
                    sr.saving = true;
                    sr.error = None;
                    let replicate_targets = sr
                        .replicas
                        .iter()
                        .filter(|r| r.checked && r.plan.action != ReplicaAction::UpToDate)
                        .map(|r| r.plan.target.to_core())
                        .collect();
                    Some(am_engine::WorkflowSaveRequest {
                        target: target.to_core(),
                        doc: doc.to_core(),
                        expect_hash: if ui.is_new { None } else { ui.hash.clone() },
                        write_claude_bridge: false,
                        write_gemini_bridge: false,
                        replicate_targets,
                        notify_running: sr.notify_running,
                    })
                } else {
                    None
                };
                if let Some(req) = req {
                    self.backend
                        .send(fid, EngineCommand::WorkflowSave(Box::new(req)));
                }
            }
            WorkflowMsg::DismissToast => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.toast = None;
                }
            }
            WorkflowMsg::DismissSaveError => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.save_error = None;
                }
            }
        }
        Task::none()
    }

    pub(crate) fn apply_workflow_note(&mut self, floor: FloorId, note: WorkflowNote) {
        let is_active = Some(floor) == self.active_floor_id();
        match note {
            WorkflowNote::Status(st) => {
                if is_active {
                    if let Some(f) = self.floor.as_mut() {
                        f.workflow = st.summary.clone();
                    }
                } else if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == Some(floor)) {
                    if let Some(snap) = tab.snap.as_mut() {
                        snap.workflow = st.summary.clone();
                    }
                }
                let ui = self.workflow_ui.entry(floor).or_default();
                ui.status = st;
            }
            WorkflowNote::Loaded {
                target,
                path,
                hash,
                modified_iso,
                raw_text,
                doc,
                running_agents,
                replicas,
                claude_bridge,
                gemini_bridge,
                status,
            } => {
                if is_active {
                    if let Some(f) = self.floor.as_mut() {
                        f.workflow = status.summary.clone();
                    }
                }
                let ui = self.workflow_ui.entry(floor).or_default();
                let prev_sel = ui.selected_sec.clone();
                let keep_sel = prev_sel
                    .filter(|id| doc.sections.iter().any(|s| &s.id == id))
                    .or_else(|| {
                        doc.sections
                            .get(1)
                            .or_else(|| doc.sections.first())
                            .map(|s| s.id.clone())
                    });
                ui.status = status;
                ui.target = Some(target);
                ui.is_new = false;
                ui.path = Some(path);
                ui.hash = Some(hash);
                ui.modified_iso = modified_iso;
                ui.raw_text = raw_text;
                ui.doc = Some(doc);
                ui.stage = WorkflowStage::Editing;
                ui.running_agents = running_agents;
                ui.replicas = replicas;
                ui.claude_bridge = claude_bridge;
                ui.gemini_bridge = gemini_bridge;
                ui.conflict = None;
                ui.compare_open = false;
                ui.save_review = None;
                ui.save_error = None;
                ui.structure_dirty = false;
                ui.selected_sec = keep_sel;
                ui.sync_desc_editor();
            }
            WorkflowNote::Missing {
                target,
                path,
                running_agents,
                replicas,
                claude_bridge,
                gemini_bridge,
                status,
            } => {
                if is_active {
                    if let Some(f) = self.floor.as_mut() {
                        f.workflow = status.summary.clone();
                    }
                }
                let ui = self.workflow_ui.entry(floor).or_default();
                ui.status = status;
                ui.target = Some(target);
                ui.is_new = true;
                ui.path = Some(path.clone());
                ui.hash = None;
                ui.modified_iso = None;
                ui.raw_text.clear();
                ui.doc = None;
                ui.running_agents = running_agents;
                ui.replicas = replicas;
                ui.claude_bridge = claude_bridge.clone();
                ui.gemini_bridge = gemini_bridge.clone();
                ui.conflict = None;
                ui.compare_open = false;
                ui.save_review = None;
                ui.save_error = None;
                ui.structure_dirty = false;
                ui.stage = WorkflowStage::CreateChoice {
                    target,
                    path,
                    running_agents,
                    claude_bridge,
                    gemini_bridge,
                };
            }
            WorkflowNote::Refused {
                target,
                path,
                reason,
            } => {
                let ui = self.workflow_ui.entry(floor).or_default();
                ui.target = Some(target);
                ui.path = Some(path.clone());
                ui.doc = None;
                ui.conflict = None;
                ui.compare_open = false;
                ui.save_review = None;
                ui.save_error = None;
                ui.stage = WorkflowStage::Refused {
                    target,
                    path,
                    reason,
                };
            }
            WorkflowNote::Saved {
                target,
                path,
                hash,
                replicated,
                replicate_warning,
                claude_bridge,
                gemini_bridge,
                bridge_warning,
                notified_agents,
            } => {
                if is_active && matches!(self.modal, Some(Modal::WorkflowSaveReview)) {
                    self.modal = None;
                }
                let ui = self.workflow_ui.entry(floor).or_default();
                ui.is_new = false;
                ui.path = Some(path);
                ui.hash = Some(hash);
                ui.conflict = None;
                ui.compare_open = false;
                ui.save_review = None;
                ui.save_error = None;
                ui.structure_dirty = false;
                if let Some(doc) = ui.doc.as_mut() {
                    ui.raw_text = doc_render(doc);
                    for s in &mut doc.sections {
                        s.dirty = false;
                        s.title_dirty = false;
                    }
                }
                let mut parts = vec![format!("Saved {}", target.default_name())];
                let written: Vec<&str> = replicated
                    .iter()
                    .filter(|r| r.action != ReplicaAction::UpToDate)
                    .map(|r| r.target.default_name())
                    .collect();
                if !written.is_empty() {
                    parts.push(format!("replicated to {}", written.join(", ")));
                }
                match claude_bridge {
                    Some(BridgeAction::Create) => {
                        parts.push("created CLAUDE.md (@AGENTS.md)".into())
                    }
                    Some(BridgeAction::Prepend) => {
                        parts.push("added @AGENTS.md to CLAUDE.md".into())
                    }
                    _ => {}
                }
                match gemini_bridge {
                    Some(BridgeAction::Create) => {
                        parts.push("created GEMINI.md (@AGENTS.md)".into())
                    }
                    Some(BridgeAction::Prepend) => {
                        parts.push("added @AGENTS.md to GEMINI.md".into())
                    }
                    _ => {}
                }
                if notified_agents > 0 {
                    parts.push(format!(
                        "told {notified_agents} running agent{}",
                        if notified_agents == 1 { "" } else { "s" }
                    ));
                }
                if let Some(w) = replicate_warning {
                    parts.push(format!("replication warning: {w}"));
                }
                if let Some(w) = bridge_warning {
                    parts.push(format!("bridge warning: {w}"));
                }
                ui.toast = Some(parts.join(" · "));
                self.backend.send(
                    floor,
                    EngineCommand::WorkflowOpen {
                        target: target.to_core(),
                    },
                );
            }
            WorkflowNote::SaveConflict(conflict) => {
                if is_active && matches!(self.modal, Some(Modal::WorkflowSaveReview)) {
                    self.modal = None;
                }
                let ui = self.workflow_ui.entry(floor).or_default();
                ui.save_review = None;
                ui.conflict = Some(conflict);
            }
            WorkflowNote::SaveFailed { target, reason } => {
                let ui = self.workflow_ui.entry(floor).or_default();
                let msg = format!("Could not save {}: {reason}", target.default_name());
                if let Some(sr) = ui.save_review.as_mut() {
                    sr.saving = false;
                    sr.error = Some(msg.clone());
                }
                ui.save_error = Some(msg);
            }
        }
    }
}
