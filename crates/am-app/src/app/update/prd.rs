//! `App::update` handlers for PRDs (M25-F01..F04, plan-m25.md §4).

use iced::Task;

#[path = "prd_m26.rs"]
mod m26;

use crate::app::*;
use crate::bridge::EngineCommand;
use crate::prd::{
    add_catalog_section, add_custom_section, open_prd_external, PrdCreateState, PrdDeleteState,
    PrdMsg, PrdNote, PrdStage, PrdStatus, PrdUi, PromptInjectMode,
};
use crate::workflow::{
    add_subsection, can_convert_to_list, doc_render, list_to_description, move_section_down,
    move_section_up, remove_section_subtree, ContentKind, EditorMode, SectionBody,
};

impl App {
    pub(crate) fn prd_ui_active(&self) -> Option<&PrdUi> {
        let fid = self.active_floor_id()?;
        self.prd_ui.get(&fid)
    }

    pub(crate) fn close_prd_popovers(&mut self) -> bool {
        if self.screen != Screen::Prds {
            return false;
        }
        let Some(fid) = self.active_floor_id() else {
            return false;
        };
        let Some(ui) = self.prd_ui.get_mut(&fid) else {
            return false;
        };
        if ui.catalog_open {
            ui.catalog_open = false;
            true
        } else if ui.custom_open {
            ui.custom_open = false;
            true
        } else if ui.confirm_back {
            ui.confirm_back = false;
            true
        } else {
            false
        }
    }

    pub(crate) fn ensure_prd_screen_loaded(&mut self) {
        let Some(fid) = self.active_floor_id() else {
            return;
        };
        self.prd_ui.entry(fid).or_default();
        self.backend.send(fid, EngineCommand::PrdList);
        self.backend.send(fid, EngineCommand::PrdDraftList);
    }

    /// Bring Main window to `floor` (rejoining if moved), navigate to `Screen::Prds`, and
    /// optionally open `prd_id` or the Create PRD modal (M24b / M25.2f).
    pub(crate) fn open_prd_in_main(
        &mut self,
        floor: FloorId,
        prd_id: Option<String>,
        open_create: bool,
    ) -> Task<Message> {
        let mut tasks = Vec::new();
        if let Some(moved_win) = self
            .moved_windows
            .iter()
            .find(|(_, mw)| mw.floor == floor)
            .map(|(w, _)| *w)
        {
            tasks.push(self.rejoin_moved_window(moved_win));
        } else if let Some(idx) = self.tabs.iter().position(|t| t.id == Some(floor)) {
            self.activate(idx);
        }
        self.screen = Screen::Prds;
        self.term_focused = false;
        self.tab_menu = None;
        self.ensure_prd_screen_loaded();

        if self.prd_ui.get(&floor).is_some_and(PrdUi::is_dirty) {
            self.prd_ui.entry(floor).or_default().save_error =
                Some("Save or discard the current draft before opening another PRD.".into());
            return Task::batch(tasks);
        }
        if open_create {
            let ext = &mut self.prd_ui.entry(floor).or_default().extended;
            ext.catalog_request = ext.next_request();
            self.backend.send(
                floor,
                EngineCommand::PrdTemplateList {
                    request_id: ext.catalog_request,
                },
            );
            if let Some(ui) = self.prd_ui.get_mut(&floor) {
                ui.reset_to_list();
            }
            self.modal = Some(Modal::PrdCreate(PrdCreateState::new(true)));
        } else if let Some(id) = prd_id {
            self.backend.send(floor, EngineCommand::PrdOpen { id });
        } else if let Some(ui) = self.prd_ui.get_mut(&floor) {
            ui.reset_to_list();
        }
        if let Some(main) = self.main_win {
            tasks.push(iced::window::gain_focus(main));
        }
        Task::batch(tasks)
    }

    pub(crate) fn update_prd(&mut self, msg: PrdMsg) -> Task<Message> {
        let fid = match &msg {
            PrdMsg::PickedImages(floor, ..) | PrdMsg::PastedImage(floor, ..) => Some(*floor),
            _ => self.active_floor_id(),
        };
        let Some(fid) = fid else {
            return Task::none();
        };
        match msg {
            PrdMsg::StatusFilter(f) => {
                self.prd_ui.entry(fid).or_default().status_filter = f;
            }
            PrdMsg::Search(q) => {
                self.prd_ui.entry(fid).or_default().search = q;
            }
            PrdMsg::Open(id) => {
                if self.prd_ui.get(&fid).is_some_and(PrdUi::is_dirty) {
                    self.prd_ui.entry(fid).or_default().save_error = Some(
                        "Save or discard your current changes before opening another PRD.".into(),
                    );
                    return Task::none();
                }
                self.screen = Screen::Prds;
                self.term_focused = false;
                self.backend.send(fid, EngineCommand::PrdOpen { id });
            }
            PrdMsg::SetStatus(id, status) => {
                self.backend.send(
                    fid,
                    EngineCommand::PrdUpdateMeta {
                        id,
                        title: None,
                        status: Some(status.to_core()),
                        owner: None,
                        target_milestone: None,
                    },
                );
            }
            PrdMsg::ViewCards(id) => {
                if self
                    .floor
                    .as_ref()
                    .and_then(|f| f.prds.find(&id))
                    .is_some_and(|p| p.status == PrdStatus::Archived)
                {
                    self.board_ui.show_archived_prds = true;
                }
                self.board_ui.prd_filter = id;
                self.screen = Screen::Board;
                self.term_focused = false;
            }
            PrdMsg::DevelopWithLead(id) => {
                let lead_id = self
                    .floor
                    .as_ref()
                    .and_then(|f| {
                        f.agents
                            .iter()
                            .find(|a| a.kind == AgentKind::Lead && !a.is_archived())
                    })
                    .map(|a| a.id.clone())
                    .unwrap_or_else(|| "lead".to_owned());
                if let Some(f) = self.floor.as_mut() {
                    f.prds.composer_prefs.insert(
                        lead_id.clone(),
                        crate::prd::ComposerPrdPref {
                            mode: PromptInjectMode::PrdDev,
                            prd_id: Some(id.clone()),
                        },
                    );
                }
                self.backend.send(
                    fid,
                    EngineCommand::PrdSetComposerPref {
                        target: lead_id.clone(),
                        mode: PromptInjectMode::PrdDev.to_core(),
                        prd_id: Some(id),
                    },
                );
                self.select(Some(lead_id));
                self.screen = Screen::Agents;
                self.term_focused = false;
            }
            PrdMsg::BackToList => {
                let dirty = self.prd_ui.get(&fid).is_some_and(PrdUi::is_dirty);
                if dirty {
                    if let Some(ui) = self.prd_ui.get_mut(&fid) {
                        ui.confirm_back = true;
                    }
                } else if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.reset_to_list();
                }
            }
            PrdMsg::ConfirmDiscardBack => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.reset_to_list();
                }
            }
            PrdMsg::CancelDiscardBack => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.confirm_back = false;
                }
            }
            PrdMsg::OpenCreateModal(from_template) => {
                self.modal = Some(Modal::PrdCreate(PrdCreateState::new(from_template)));
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.loading_custom = false;
                ext.template_request = ext.next_request();
                ext.catalog_request = ext.next_request();
                self.backend.send(
                    fid,
                    EngineCommand::PrdTemplateList {
                        request_id: ext.catalog_request,
                    },
                );
                self.term_focused = false;
            }
            PrdMsg::CreateTitle(s) => {
                if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                    c.title = s;
                }
            }
            PrdMsg::CreateOwner(s) => {
                if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                    c.owner = s;
                }
            }
            PrdMsg::CreateMilestone(s) => {
                if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                    c.target_milestone = s;
                }
            }
            PrdMsg::CreateMode(from_template) => {
                if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                    c.from_template = from_template;
                    c.custom = None;
                    c.error = None;
                    let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                    ext.loading_custom = false;
                    ext.template_request = ext.next_request();
                }
            }
            PrdMsg::CreateSubmit => {
                let cmd = if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                    c.show_errors = true;
                    if c.pending_custom
                        || c.title.trim().is_empty()
                        || self
                            .prd_ui
                            .get(&fid)
                            .is_some_and(|u| u.extended.loading_custom)
                    {
                        None
                    } else if let Some(template) = &c.custom {
                        let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                        ext.create_custom_request = ext.next_request();
                        c.pending_custom = true;
                        c.error = None;
                        Some(EngineCommand::PrdCreateCustom {
                            request_id: ext.create_custom_request,
                            template_id: template.entry.id.clone(),
                            expected_revision: template.entry.revision.clone(),
                            title: c.title.trim().to_owned(),
                            owner: c.owner.trim().to_owned(),
                            target_milestone: c.target_milestone.trim().to_owned(),
                        })
                    } else {
                        Some(EngineCommand::PrdCreate {
                            title: c.title.trim().to_owned(),
                            owner: c.owner.trim().to_owned(),
                            target_milestone: c.target_milestone.trim().to_owned(),
                            from_template: c.from_template,
                        })
                    }
                } else {
                    None
                };
                if let Some(cmd) = cmd {
                    if !matches!(cmd, EngineCommand::PrdCreateCustom { .. }) {
                        self.modal = None;
                    }
                    self.screen = Screen::Prds;
                    self.backend.send(fid, cmd);
                }
            }
            PrdMsg::OpenDeleteModal(id) => {
                let title = self
                    .floor
                    .as_ref()
                    .and_then(|f| f.prds.find(&id))
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| id.clone());
                let linked_cards = self.floor.as_ref().map_or(0, |f| {
                    f.board
                        .cards
                        .iter()
                        .filter(|c| c.prd.as_deref() == Some(id.as_str()))
                        .count()
                });
                self.modal = Some(Modal::PrdDelete(PrdDeleteState {
                    id,
                    title,
                    linked_cards,
                }));
                self.term_focused = false;
            }
            PrdMsg::DeleteArchiveInstead(id) => {
                self.modal = None;
                self.backend.send(
                    fid,
                    EngineCommand::PrdUpdateMeta {
                        id,
                        title: None,
                        status: Some(PrdStatus::Archived.to_core()),
                        owner: None,
                        target_milestone: None,
                    },
                );
            }
            PrdMsg::DeleteConfirm(id) => {
                self.modal = None;
                self.backend.send(fid, EngineCommand::PrdDelete { id });
            }
            PrdMsg::SetMode(mode) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.mode = mode;
                    if mode == EditorMode::Preview {
                        ui.compare_open = false;
                        ui.catalog_open = false;
                        ui.custom_open = false;
                    }
                }
            }
            PrdMsg::Reload => {
                if let Some(id) = self.prd_ui.get(&fid).and_then(|u| u.open_id.clone()) {
                    self.backend.send(fid, EngineCommand::PrdOpen { id });
                }
            }
            PrdMsg::OpenExternal => {
                if let Some(path) = self.prd_ui.get(&fid).and_then(|u| u.path.as_ref()) {
                    if let Err(e) = open_prd_external(path) {
                        if let Some(ui) = self.prd_ui.get_mut(&fid) {
                            ui.save_error = Some(e);
                        }
                    }
                }
            }
            PrdMsg::Save => {
                let req = if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    if !ui.can_save() {
                        return Task::none();
                    }
                    let (Some(id), Some(doc)) = (ui.open_id.clone(), ui.doc.as_ref()) else {
                        return Task::none();
                    };
                    ui.saving = true;
                    ui.save_error = None;
                    let metadata_changed = ui.metadata_changed();
                    Some(am_engine::PrdSaveRequest {
                        id,
                        title: ui.title_draft.trim().to_owned(),
                        status: ui.status_draft.to_core(),
                        owner: ui.owner_draft.trim().to_owned(),
                        target_milestone: ui.milestone_draft.trim().to_owned(),
                        doc: doc.to_core(),
                        expect_hash: ui.hash.clone(),
                        metadata_changed,
                    })
                } else {
                    None
                };
                if let Some(req) = req {
                    self.backend
                        .send(fid, EngineCommand::PrdSave(Box::new(req)));
                }
            }
            PrdMsg::MetaTitle(s) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.title_draft = s;
                }
            }
            PrdMsg::MetaStatus(st) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.status_draft = st;
                }
            }
            PrdMsg::MetaOwner(s) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.owner_draft = s;
                }
            }
            PrdMsg::MetaMilestone(s) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.milestone_draft = s;
                }
            }
            PrdMsg::SelectSection(id) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.catalog_open = false;
                    ui.custom_open = false;
                    ui.select_section(id);
                }
            }
            PrdMsg::ToggleCatalog => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.catalog_open = !ui.catalog_open;
                    if ui.catalog_open {
                        ui.custom_open = false;
                    }
                }
            }
            PrdMsg::AddCatalogSection(key) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.catalog_open = false;
                    let mut seq = ui.next_sec_seq;
                    let added_id = ui.doc.as_mut().and_then(|doc| {
                        let idx = add_catalog_section(doc, &key, &mut seq)?;
                        doc.sections.get(idx).map(|s| s.id.clone())
                    });
                    ui.next_sec_seq = seq;
                    if let Some(id) = added_id {
                        ui.structure_dirty = true;
                        ui.select_section(id);
                    }
                }
            }
            PrdMsg::ToggleCustomForm => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.custom_open = !ui.custom_open;
                    if ui.custom_open {
                        ui.catalog_open = false;
                    }
                }
            }
            PrdMsg::CustomTitle(s) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.custom_title = s;
                }
            }
            PrdMsg::CustomKind(as_list) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.custom_as_list = as_list;
                }
            }
            PrdMsg::AddCustomSection => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    let title = std::mem::take(&mut ui.custom_title);
                    let as_list = ui.custom_as_list;
                    ui.custom_open = false;
                    let mut seq = ui.next_sec_seq;
                    let added_id = ui.doc.as_mut().and_then(|doc| {
                        let idx = add_custom_section(doc, &title, as_list, &mut seq);
                        doc.sections.get(idx).map(|s| s.id.clone())
                    });
                    ui.next_sec_seq = seq;
                    if let Some(id) = added_id {
                        ui.structure_dirty = true;
                        ui.select_section(id);
                    }
                }
            }
            PrdMsg::AddSubSection => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    let after_idx = ui.selected_sec.as_deref().and_then(|sel| {
                        ui.doc.as_ref().and_then(|d| {
                            d.sections
                                .iter()
                                .position(|s| s.id == sel && (s.level == 2 || s.level == 3))
                        })
                    });
                    if let Some(after_idx) = after_idx {
                        ui.next_sec_seq += 1;
                        let id = format!("prd-sub-{}", ui.next_sec_seq);
                        if let Some(doc) = ui.doc.as_mut() {
                            add_subsection(&mut doc.sections, after_idx, id.clone());
                            ui.structure_dirty = true;
                            ui.select_section(id);
                        }
                    }
                }
            }
            PrdMsg::MoveSectionUp(idx) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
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
            PrdMsg::MoveSectionDown(idx) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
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
            PrdMsg::RemoveSection(idx) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    let prev_sel = ui.selected_sec.clone();
                    let next_sel = if let Some(doc) = ui.doc.as_mut() {
                        let min_idx = if doc.sections.first().is_some_and(|s| s.level <= 1) {
                            1
                        } else {
                            0
                        };
                        if remove_section_subtree(&mut doc.sections, idx, min_idx) {
                            ui.structure_dirty = true;
                            let still = prev_sel
                                .as_deref()
                                .is_some_and(|id| doc.sections.iter().any(|s| s.id == id));
                            if still {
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
            PrdMsg::SectionTitle(title) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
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
            PrdMsg::SetContentKind(kind) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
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
            PrdMsg::SetListStyle(style) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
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
            PrdMsg::ListAction(idx, action) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    if let Some(editor) = ui.list_editors.get_mut(idx) {
                        editor.perform(action);
                        let value = editor
                            .text()
                            .trim_end_matches('\n')
                            .replace(['\n', '\r'], " ");
                        ui.list_focus = Some(idx);
                        if let Some(sec) = ui.selected_section_mut() {
                            if let SectionBody::List { items, .. } = &mut sec.body {
                                if let Some(item) = items.get_mut(idx) {
                                    if *item != value {
                                        *item = value;
                                        sec.dirty = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            #[cfg(test)]
            PrdMsg::ListItemEdit(idx, value) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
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
                    ui.sync_list_editors();
                }
            }
            PrdMsg::ListItemAdd => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            items.push(String::new());
                            sec.dirty = true;
                        }
                    }
                    ui.sync_list_editors();
                }
            }
            PrdMsg::ListItemMoveUp(idx) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            if idx > 0 && idx < items.len() {
                                items.swap(idx, idx - 1);
                                sec.dirty = true;
                            }
                        }
                    }
                    ui.sync_list_editors();
                }
            }
            PrdMsg::ListItemMoveDown(idx) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            if idx + 1 < items.len() {
                                items.swap(idx, idx + 1);
                                sec.dirty = true;
                            }
                        }
                    }
                    ui.sync_list_editors();
                }
            }
            PrdMsg::ListItemRemove(idx) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::List { items, .. } = &mut sec.body {
                            if idx < items.len() {
                                items.remove(idx);
                                sec.dirty = true;
                            }
                        }
                    }
                    ui.sync_list_editors();
                }
            }
            PrdMsg::DescAction(action) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.desc_editor.perform(action);
                    let next_text = ui.desc_editor.text();
                    let next_norm = next_text.trim_end_matches('\n').to_owned();
                    if let Some(sec) = ui.selected_section_mut() {
                        if let SectionBody::Description { text, .. } = &mut sec.body {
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
            PrdMsg::ToggleCompare => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.compare_open = !ui.compare_open;
                }
            }
            PrdMsg::DismissToast => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.toast = None;
                }
            }
            PrdMsg::DismissSaveError => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.save_error = None;
                }
            }
            other => return self.update_extended_prd(fid, other),
        }
        Task::none()
    }

    pub(crate) fn apply_prd_note(&mut self, floor: FloorId, note: PrdNote) {
        let is_active = Some(floor) == self.active_floor_id();
        match note {
            PrdNote::Extended(event) => self.apply_extended_prd(floor, event),
            PrdNote::List(list) => {
                if is_active {
                    if let Some(f) = self.floor.as_mut() {
                        f.prds = list;
                    }
                } else if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == Some(floor)) {
                    if let Some(snap) = tab.snap.as_mut() {
                        snap.prds = list;
                    }
                }
            }
            PrdNote::Loaded {
                meta,
                path,
                hash,
                modified_iso,
                raw_text,
                doc,
            } => {
                // The file replaces the document: a rewrite step must not bring the old one back.
                let key = crate::undo::DocTarget::Prd(floor).key(&meta.id);
                self.undo.reset(&key.id());
                let ui = self.prd_ui.entry(floor).or_default();
                ui.review_undo = None;
                let prev_sel = ui.selected_sec.clone();
                let keep_sel = (ui.open_id.as_deref() == Some(meta.id.as_str()))
                    .then_some(prev_sel)
                    .flatten()
                    .filter(|id| doc.sections.iter().any(|s| &s.id == id))
                    .or_else(|| {
                        doc.sections
                            .get(1)
                            .or_else(|| doc.sections.first())
                            .map(|s| s.id.clone())
                    });
                let max_s_next = doc
                    .sections
                    .iter()
                    .filter_map(|s| s.id.strip_prefix('s')?.parse::<usize>().ok())
                    .max()
                    .map_or(0, |n| n + 1);
                let min_seq = max_s_next.max(doc.sections.len()).max(1);
                ui.next_sec_seq = ui.next_sec_seq.max(min_seq);
                ui.open_id = Some(meta.id.clone());
                ui.title_draft = meta.title.clone();
                ui.owner_draft = meta.owner.clone();
                ui.milestone_draft = meta.target_milestone.clone();
                ui.status_draft = meta.status;
                ui.orig_meta = Some(meta);
                ui.path = Some(path);
                ui.hash = Some(hash);
                ui.modified_iso = modified_iso;
                ui.raw_text = raw_text;
                ui.doc = Some(doc);
                ui.stage = PrdStage::Editing;
                ui.conflict = None;
                ui.compare_open = false;
                ui.save_error = None;
                ui.saving = false;
                ui.structure_dirty = false;
                ui.catalog_open = false;
                ui.custom_open = false;
                ui.confirm_back = false;
                ui.selected_sec = keep_sel;
                ui.sync_desc_editor();
                ui.extended.inventory = None;
                ui.extended.image = None;
                ui.extended.thumbnails.clear();
                ui.extended.thumbnail_requests.clear();
                let request_id = ui.extended.next_request();
                ui.extended.asset_request = request_id;
                let id = ui.open_id.clone().unwrap();
                if ui.extended.duplicate.as_ref() == Some(&id) {
                    ui.extended.duplicate_hash = ui.hash.clone();
                }
                self.backend
                    .send(floor, EngineCommand::PrdAssetList { request_id, id });
                self.prd_ai_after_loaded(floor);
            }
            PrdNote::Refused { id, path, reason } => {
                let ui = self.prd_ui.entry(floor).or_default();
                ui.open_id = Some(id.clone());
                ui.path = Some(path.clone());
                ui.doc = None;
                ui.conflict = None;
                ui.compare_open = false;
                ui.save_error = None;
                ui.saving = false;
                ui.stage = PrdStage::Refused { id, path, reason };
            }
            PrdNote::Saved { meta, path, hash } => {
                let ui = self.prd_ui.entry(floor).or_default();
                ui.open_id = Some(meta.id.clone());
                ui.title_draft = meta.title.clone();
                ui.owner_draft = meta.owner.clone();
                ui.milestone_draft = meta.target_milestone.clone();
                ui.status_draft = meta.status;
                ui.orig_meta = Some(meta.clone());
                ui.path = Some(path);
                ui.hash = Some(hash);
                ui.conflict = None;
                ui.compare_open = false;
                ui.save_error = None;
                ui.saving = false;
                ui.structure_dirty = false;
                if let Some(doc) = ui.doc.as_mut() {
                    ui.raw_text = doc_render(doc);
                    for s in &mut doc.sections {
                        s.dirty = false;
                        s.title_dirty = false;
                    }
                }
                ui.review_undo = None;
                ui.toast = Some(format!("Saved {} ({})", meta.id, meta.status.label()));
                if ui.extended.duplicate_after_save
                    && ui.extended.duplicate.as_ref() == Some(&meta.id)
                {
                    ui.extended.duplicate_after_save = false;
                    ui.extended.duplicate_hash = ui.hash.clone();
                }
                self.backend
                    .send(floor, EngineCommand::PrdOpen { id: meta.id });
            }
            PrdNote::SaveConflict(conflict) => {
                let ui = self.prd_ui.entry(floor).or_default();
                ui.saving = false;
                ui.extended.duplicate_after_save = false;
                ui.extended.duplicate = None;
                ui.extended.duplicate_hash = None;
                ui.conflict = Some(conflict);
            }
            PrdNote::SaveFailed { id, reason } => {
                let ui = self.prd_ui.entry(floor).or_default();
                ui.saving = false;
                ui.extended.duplicate_after_save = false;
                ui.extended.duplicate = None;
                ui.extended.duplicate_hash = None;
                let msg = if id.is_empty() {
                    format!("Could not save PRD: {reason}")
                } else {
                    format!("Could not save {id}: {reason}")
                };
                ui.save_error = Some(msg);
            }
            PrdNote::Deleted { id, unlinked_cards } => {
                if is_active {
                    if self.board_ui.prd_filter == id {
                        self.board_ui.prd_filter.clear();
                    }
                    self.board_ui.collapsed_prd_groups.remove(&id);
                }
                let ui = self.prd_ui.entry(floor).or_default();
                if ui.open_id.as_deref() == Some(id.as_str()) {
                    ui.reset_to_list();
                }
                ui.toast = Some(if unlinked_cards > 0 {
                    format!(
                        "Deleted {id} and cleared PRD link on {unlinked_cards} card{}.",
                        if unlinked_cards == 1 { "" } else { "s" }
                    )
                } else {
                    format!("Deleted {id}.")
                });
            }
        }
    }
}
