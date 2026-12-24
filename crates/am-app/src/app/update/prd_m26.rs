//! M26a typed request tracking, templates, duplicate and reference image updates.
use super::*;

impl App {
    pub(super) fn update_extended_prd(&mut self, fid: FloorId, msg: PrdMsg) -> Task<Message> {
        match msg {
            PrdMsg::ManageTemplates => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.manage_templates = true;
                ext.catalog_request = ext.next_request();
                self.backend.send(
                    fid,
                    EngineCommand::PrdTemplateList {
                        request_id: ext.catalog_request,
                    },
                );
            }
            ref action @ (PrdMsg::TemplateOpen(ref id) | PrdMsg::CreateCustom(ref id)) => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.loading_custom = matches!(action, PrdMsg::CreateCustom(_));
                if ext.loading_custom {
                    if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                        c.custom = None;
                        c.error = None;
                    }
                }
                let request_id = ext.next_request();
                ext.template_request = request_id;
                if !ext.loading_custom {
                    ext.template_serial += 1;
                }
                self.backend.send(
                    fid,
                    EngineCommand::PrdTemplateOpen {
                        request_id,
                        id: id.clone(),
                    },
                );
            }
            PrdMsg::TemplateOpenBuiltin => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.manage_templates = true;
                ext.template = None;
                ext.template_doc = None;
                ext.template_section = None;
                ext.template_builtin = true;
                ext.template_delete_error = None;
                ext.template_serial += 1;
            }
            PrdMsg::TemplateNew | PrdMsg::TemplateFromPrd => {
                let ui = self.prd_ui.entry(fid).or_default();
                let text = if matches!(msg, PrdMsg::TemplateFromPrd) {
                    ui.rendered_preview()
                } else {
                    "## Overview
"
                    .to_owned()
                };
                let ext = &mut ui.extended;
                ext.manage_templates = true;
                ext.template_builtin = false;
                ext.template_remove_confirm = false;
                ext.template_delete_error = None;
                ext.template_request = ext.next_request();
                ext.template_serial += 1;
                ext.template = None;
                ext.template_name.clear();
                ext.load_template_text(&text);
                ext.template_preview = None;
                ext.template_delete = false;
            }
            PrdMsg::TemplateName(name) => {
                self.prd_ui.entry(fid).or_default().extended.template_name = name
            }
            PrdMsg::TemplateEdit(action) => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.template_text.perform(action);
                let raw = ext.template_text.text();
                ext.template_doc = Some(crate::workflow::WorkflowDoc::from_core(
                    &am_core::prd::parse(&raw),
                ));
                ext.select_template_section(0);
                ext.template_preview = None;
                ext.template_request = ext.next_request();
            }
            PrdMsg::TemplateSelectSection(index) => self
                .prd_ui
                .entry(fid)
                .or_default()
                .extended
                .select_template_section(index),
            PrdMsg::TemplateSectionTitle(title) => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let Some(section) = ext.template_section_mut() {
                    section.title = title;
                    section.title_dirty = true;
                }
                ext.template_changed();
            }
            PrdMsg::TemplateSectionBody(action) => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                let editing = matches!(action, iced::widget::text_editor::Action::Edit(_));
                ext.template_body.perform(action);
                if !editing {
                    return Task::none();
                }
                let text = ext.template_body.text().trim_end_matches('\n').to_owned();
                if let Some(section) = ext.template_section_mut() {
                    section.body = SectionBody::Description {
                        text,
                        kept_verbatim: false,
                    };
                    section.dirty = true;
                }
                ext.template_changed();
            }
            PrdMsg::TemplateAddSection => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                let mut sequence = ext.next_request() as usize;
                if let Some(doc) = &mut ext.template_doc {
                    let index = add_custom_section(doc, "New section", false, &mut sequence);
                    ext.select_template_section(index);
                    ext.template_changed();
                }
            }
            PrdMsg::TemplateAddSubsection => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                let id = format!("tpl-{}", ext.next_request());
                if let (Some(doc), Some(index)) = (&mut ext.template_doc, ext.template_section) {
                    if doc.sections.get(index).is_some_and(|s| s.level >= 2) {
                        let at = crate::workflow::add_subsection(&mut doc.sections, index, id);
                        ext.select_template_section(at);
                        ext.template_changed();
                    }
                }
            }
            PrdMsg::TemplateMoveUp | PrdMsg::TemplateMoveDown => {
                let up = matches!(msg, PrdMsg::TemplateMoveUp);
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let (Some(doc), Some(index)) = (&mut ext.template_doc, ext.template_section) {
                    let moved = if up {
                        crate::workflow::move_section_up(&mut doc.sections, index, 0)
                    } else {
                        crate::workflow::move_section_down(&mut doc.sections, index, 0)
                    };
                    if let Some(at) = moved {
                        ext.select_template_section(at);
                        ext.template_changed();
                    }
                }
            }
            PrdMsg::TemplateRemoveSection => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let (Some(doc), Some(index)) = (&ext.template_doc, ext.template_section) {
                    let children = crate::workflow::section_subtree_range(&doc.sections, index)
                        .len()
                        .saturating_sub(1);
                    if children > 0 {
                        // A section with subsections asks first (plan 2.2).
                        ext.template_remove_confirm = true;
                        return Task::none();
                    }
                }
                return self.update_extended_prd(fid, PrdMsg::TemplateRemoveConfirm);
            }
            PrdMsg::TemplateRemoveCancel => {
                self.prd_ui
                    .entry(fid)
                    .or_default()
                    .extended
                    .template_remove_confirm = false;
            }
            PrdMsg::TemplateRemoveConfirm => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.template_remove_confirm = false;
                if let (Some(doc), Some(index)) = (&mut ext.template_doc, ext.template_section) {
                    if remove_section_subtree(&mut doc.sections, index, 0) {
                        let next = index.min(doc.sections.len().saturating_sub(1));
                        ext.select_template_section(next);
                        ext.template_changed();
                    }
                }
            }
            PrdMsg::TemplatePreview => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.template_request = ext.next_request();
                self.backend.send(
                    fid,
                    EngineCommand::PrdTemplatePreview {
                        request_id: ext.template_request,
                        text: ext.template_text.text(),
                    },
                );
            }
            PrdMsg::TemplateSave => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let Some(preview) = ext.template_preview.as_ref() {
                    let text = preview.text.clone();
                    ext.template_request = ext.next_request();
                    self.backend.send(
                        fid,
                        EngineCommand::PrdTemplateSave {
                            request_id: ext.template_request,
                            id: ext.template.as_ref().map(|t| t.entry.id.clone()),
                            expected_revision: ext
                                .template
                                .as_ref()
                                .map(|t| t.entry.revision.clone()),
                            name: ext.template_name.clone(),
                            text,
                        },
                    );
                }
            }
            PrdMsg::TemplateRename => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let Some(template) = ext.template.clone() {
                    ext.template_request = ext.next_request();
                    self.backend.send(
                        fid,
                        EngineCommand::PrdTemplateRename {
                            request_id: ext.template_request,
                            id: template.entry.id,
                            expected_revision: template.entry.revision,
                            name: ext.template_name.clone(),
                        },
                    );
                }
            }
            PrdMsg::TemplateDelete => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let Some(t) = ext.template.as_ref().filter(|_| !ext.template_builtin) {
                    let name = t.entry.name.clone();
                    ext.template_delete = true;
                    self.modal = Some(Modal::PrdTemplateDelete(name));
                }
            }
            PrdMsg::TemplateCancelDelete => {
                self.prd_ui.entry(fid).or_default().extended.template_delete = false;
                if matches!(self.modal, Some(Modal::PrdTemplateDelete(_))) {
                    self.modal = None;
                }
            }
            PrdMsg::TemplateConfirmDelete => {
                if matches!(self.modal, Some(Modal::PrdTemplateDelete(_))) {
                    self.modal = None;
                }
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let Some(t) = ext.template.clone().filter(|_| ext.template_delete) {
                    ext.template_request = ext.next_request();
                    self.backend.send(
                        fid,
                        EngineCommand::PrdTemplateDelete {
                            request_id: ext.template_request,
                            id: t.entry.id,
                            expected_revision: t.entry.revision,
                        },
                    );
                }
            }
            PrdMsg::TemplateClose => {
                self.prd_ui
                    .entry(fid)
                    .or_default()
                    .extended
                    .manage_templates = false
            }
            PrdMsg::Duplicate(id) => {
                let ui = self.prd_ui.entry(fid).or_default();
                if ui.saving || ui.is_dirty() && ui.open_id.as_ref() != Some(&id) {
                    return Task::none();
                }
                ui.extended.duplicate = Some(id.clone());
                if ui.open_id.as_deref() == Some(&id) {
                    if !ui.is_dirty() {
                        return self.update_prd(PrdMsg::DuplicateSaved);
                    }
                } else {
                    self.backend.send(fid, EngineCommand::PrdOpen { id });
                }
            }
            PrdMsg::CancelDuplicate => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.duplicate = None;
                ext.duplicate_hash = None;
                ext.duplicate_after_save = false;
            }
            PrdMsg::DuplicateAfterSave => {
                let ui = self.prd_ui.entry(fid).or_default();
                if ui.can_save() {
                    ui.extended.duplicate_after_save = true;
                    return self.update_prd(PrdMsg::Save);
                }
            }
            PrdMsg::DuplicateSaved => {
                let ui = self.prd_ui.entry(fid).or_default();
                if let (Some(id), Some(hash)) = (ui.extended.duplicate.clone(), ui.hash.clone()) {
                    ui.extended.duplicate_hash = Some(hash);
                    let request_id = ui.extended.next_request();
                    ui.extended.asset_request = request_id;
                    self.backend
                        .send(fid, EngineCommand::PrdAssetList { request_id, id });
                }
            }
            PrdMsg::RefreshAssets => {
                let ui = self.prd_ui.entry(fid).or_default();
                if let Some(id) = ui.open_id.clone() {
                    let request_id = ui.extended.next_request();
                    ui.extended.asset_request = request_id;
                    self.backend
                        .send(fid, EngineCommand::PrdAssetList { request_id, id });
                }
            }
            PrdMsg::PasteImage => {
                if let Some(id) = self.prd_ui.get(&fid).and_then(|ui| ui.open_id.clone()) {
                    return Task::perform(crate::attach::paste_image(), move |path| {
                        Message::Prd(PrdMsg::PastedImage(fid, id.clone(), path))
                    });
                }
            }
            PrdMsg::PastedImage(floor, id, path) => {
                if let Some(path) = path {
                    if let Some(ui) = self
                        .prd_ui
                        .get_mut(&floor)
                        .filter(|ui| ui.open_id.as_ref() == Some(&id))
                    {
                        let request_id = ui.extended.next_request();
                        ui.extended.asset_request = request_id;
                        ui.extended.scratch.insert(request_id, path.clone());
                        self.backend.send(
                            floor,
                            EngineCommand::PrdAssetImport {
                                request_id,
                                id,
                                sources: vec![path],
                            },
                        );
                    } else if let Err(error) = std::fs::remove_file(&path) {
                        self.prd_ui.entry(fid).or_default().save_error =
                            Some(format!("Could not remove temporary image: {error}"));
                    }
                }
            }
            PrdMsg::PickImages => {
                if let Some(id) = self.prd_ui.get(&fid).and_then(|ui| ui.open_id.clone()) {
                    return Task::perform(crate::attach::pick_images(), move |paths| {
                        Message::Prd(PrdMsg::PickedImages(fid, id.clone(), paths))
                    });
                }
            }
            PrdMsg::PickedImages(floor, id, sources) => {
                if let Some(ui) = self
                    .prd_ui
                    .get_mut(&floor)
                    .filter(|ui| ui.open_id.as_ref() == Some(&id) && !sources.is_empty())
                {
                    let request_id = ui.extended.next_request();
                    ui.extended.asset_request = request_id;
                    self.backend.send(
                        floor,
                        EngineCommand::PrdAssetImport {
                            request_id,
                            id,
                            sources,
                        },
                    );
                }
            }
            PrdMsg::RenameImage(key, alt) => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.rename_image = Some((key, alt));
            }
            PrdMsg::DeleteImage(key) => {
                self.prd_ui.entry(fid).or_default().extended.delete_image = Some(key);
            }
            PrdMsg::CancelDeleteImage => {
                self.prd_ui.entry(fid).or_default().extended.delete_image = None
            }
            PrdMsg::ConfirmDeleteImage => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let (Some(key), Some(inventory)) =
                    (ext.delete_image.take(), ext.inventory.clone())
                {
                    ext.asset_request = ext.next_request();
                    self.backend.send(
                        fid,
                        EngineCommand::PrdAssetDelete {
                            request_id: ext.asset_request,
                            id: inventory.id,
                            key,
                            revision: inventory.revision,
                        },
                    );
                }
            }
            PrdMsg::ImportImages(sources) => {
                let ui = self.prd_ui.entry(fid).or_default();
                if let Some(id) = ui
                    .open_id
                    .clone()
                    .filter(|_| !sources.is_empty() && matches!(ui.stage, PrdStage::Editing))
                {
                    let request_id = ui.extended.next_request();
                    ui.extended.asset_request = request_id;
                    self.backend.send(
                        fid,
                        EngineCommand::PrdAssetImport {
                            request_id,
                            id,
                            sources,
                        },
                    );
                }
            }
            PrdMsg::CommitImageAlt => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                if let (Some((key, alt)), Some(inventory)) =
                    (ext.rename_image.take(), ext.inventory.clone())
                {
                    ext.asset_request = ext.next_request();
                    self.backend.send(
                        fid,
                        EngineCommand::PrdAssetRenameAlt {
                            request_id: ext.asset_request,
                            id: inventory.id,
                            key,
                            revision: inventory.revision,
                            alt,
                        },
                    );
                }
            }
            PrdMsg::OpenImage(key) => {
                let ui = self.prd_ui.entry(fid).or_default();
                if let Some(id) = ui.open_id.clone() {
                    let request_id = ui.extended.next_request();
                    ui.extended.pixel_request = request_id;
                    self.backend.send(
                        fid,
                        EngineCommand::PrdAssetRead {
                            request_id,
                            id,
                            key,
                            size: am_engine::PrdAssetSize::Full,
                        },
                    );
                }
            }
            PrdMsg::CloseImage => {
                let ext = &mut self.prd_ui.entry(fid).or_default().extended;
                ext.image = None;
                ext.pixel_request = ext.next_request();
            }
            ref action @ (PrdMsg::CopyImage(ref key) | PrdMsg::InsertImage(ref key)) => {
                let ui = self.prd_ui.entry(fid).or_default();
                if let Some(inventory) = ui
                    .extended
                    .inventory
                    .as_ref()
                    .filter(|i| Some(&i.id) == ui.open_id.as_ref())
                {
                    if let Some(asset) = inventory.assets.iter().find(|a| a.key == *key) {
                        let alt = asset
                            .alt
                            .replace('\\', "\\\\")
                            .replace('[', "\\[")
                            .replace(']', "\\]")
                            .replace(['\r', '\n'], " ");
                        let markdown = format!("![{alt}](assets/{}/{})", inventory.id, key);
                        if matches!(action, PrdMsg::CopyImage(_)) {
                            return iced::clipboard::write(markdown);
                        }
                        let action = iced::widget::text_editor::Action::Edit(
                            iced::widget::text_editor::Edit::Paste(std::sync::Arc::new(markdown)),
                        );
                        let sec = ui
                            .selected_section()
                            .map(|s| (s.id.clone(), s.body.clone()));
                        let pid = ui.open_id.clone().unwrap_or_default();
                        let list_idx = ui.list_focus;
                        match sec {
                            Some((sec_id, SectionBody::List { .. })) => {
                                if let Some(idx) = list_idx {
                                    let before = ui.list_editors.get(idx).map(|c| c.text());
                                    let task = self.update_prd(PrdMsg::ListAction(idx, action));
                                    let after = self
                                        .prd_ui
                                        .get(&fid)
                                        .and_then(|u| u.list_editors.get(idx))
                                        .map(|c| c.text());
                                    if let (Some(before), Some(after)) = (before, after) {
                                        self.prd_editor_external(
                                            fid,
                                            "prd.list_item",
                                            &format!("{pid}/{sec_id}/{idx}"),
                                            &before,
                                            &after,
                                            move |a| Message::Prd(PrdMsg::ListAction(idx, a)),
                                        );
                                    }
                                    return task;
                                }
                            }
                            Some((sec_id, SectionBody::Description { .. })) => {
                                let before = ui.desc_editor.text();
                                let task = self.update_prd(PrdMsg::DescAction(action));
                                let after = self
                                    .prd_ui
                                    .get(&fid)
                                    .map(|u| u.desc_editor.text())
                                    .unwrap_or_default();
                                self.prd_editor_external(
                                    fid,
                                    "prd.desc",
                                    &format!("{pid}/{sec_id}"),
                                    &before,
                                    &after,
                                    |a| Message::Prd(PrdMsg::DescAction(a)),
                                );
                                return task;
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => unreachable!("M25 PRD message routed to M26 handler"),
        }
        Task::none()
    }
}

impl App {
    pub(super) fn apply_extended_prd(&mut self, floor: FloorId, event: am_engine::PrdEvent) {
        use am_engine::PrdEvent;
        let active = Some(floor) == self.active_floor_id();
        let ui = self.prd_ui.entry(floor).or_default();
        let finished = match &event {
            PrdEvent::Assets { request_id, .. } | PrdEvent::Refused { request_id, .. } => {
                Some(*request_id)
            }
            _ => None,
        };
        if let Some(path) = finished.and_then(|id| ui.extended.scratch.remove(&id)) {
            if let Err(error) = std::fs::remove_file(&path) {
                ui.save_error = Some(format!("Could not remove temporary image: {error}"));
            }
        }
        match event {
            PrdEvent::Templates {
                request_id,
                entries,
            } if request_id == 0 || request_id == ui.extended.catalog_request => {
                ui.extended.templates = entries
            }
            PrdEvent::TemplateLoaded {
                request_id,
                template,
            } if request_id == ui.extended.template_request => {
                if ui.extended.loading_custom
                    && active
                    && matches!(self.modal, Some(Modal::PrdCreate(_)))
                {
                    ui.extended.loading_custom = false;
                    if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                        c.custom = Some(template);
                    }
                } else {
                    ui.extended.template_builtin = false;
                    ui.extended.template_remove_confirm = false;
                    ui.extended.template_delete_error = None;
                    ui.extended.template_name = template.entry.name.clone();
                    ui.extended.load_template_text(&template.text);
                    ui.extended.template = Some(template);
                    ui.extended.template_preview = None;
                    ui.extended.template_delete = false;
                }
            }
            PrdEvent::TemplatePreview {
                request_id,
                preview,
            } if request_id == ui.extended.template_request => {
                ui.extended.template_preview = Some(preview)
            }
            PrdEvent::TemplateChanged { request_id, .. }
                if request_id == ui.extended.template_request =>
            {
                ui.toast = Some("Template updated".into());
                ui.extended.template = None;
                ui.extended.template_preview = None;
                ui.extended.template_delete = false;
                ui.extended.catalog_request = ui.extended.next_request();
                self.backend.send(
                    floor,
                    EngineCommand::PrdTemplateList {
                        request_id: ui.extended.catalog_request,
                    },
                );
            }
            PrdEvent::Created { request_id, loaded }
                if request_id == ui.extended.create_custom_request =>
            {
                if active && matches!(self.modal, Some(Modal::PrdCreate(_))) {
                    self.modal = None;
                }
                ui.extended.create_custom_request = 0;
                self.apply_prd_note(
                    floor,
                    crate::prd_map::event(PrdEvent::Opened(am_engine::PrdOpenResult::Loaded(
                        loaded,
                    ))),
                );
            }
            PrdEvent::Assets {
                request_id,
                inventory,
                errors,
            } if request_id == ui.extended.asset_request
                && ui.open_id.as_ref() == Some(&inventory.id) =>
            {
                if !errors.is_empty() {
                    ui.save_error = Some(
                        errors
                            .iter()
                            .map(|e| format!("{}: {}", e.source.display(), e.reason))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                }
                if ui.extended.duplicate.as_ref() == Some(&inventory.id) {
                    if let Some(expect_hash) = ui.extended.duplicate_hash.take() {
                        let request_id = ui.extended.next_request();
                        ui.extended.duplicate_request = request_id;
                        self.backend.send(
                            floor,
                            EngineCommand::PrdDuplicate {
                                request_id,
                                id: inventory.id.clone(),
                                expect_hash,
                                expected_revision: inventory.prd_revision.clone(),
                            },
                        );
                    }
                }
                if ui
                    .extended
                    .inventory
                    .as_ref()
                    .is_some_and(|previous| previous.revision != inventory.revision)
                {
                    ui.extended.image = None;
                    ui.extended.pixel_request = ui.extended.next_request();
                }
                ui.extended.thumbnails.clear();
                ui.extended.thumbnail_requests.clear();
                for asset in inventory.assets.iter().take(32) {
                    let request_id = ui.extended.next_request();
                    ui.extended
                        .thumbnail_requests
                        .insert(request_id, asset.key.clone());
                    self.backend.send(
                        floor,
                        EngineCommand::PrdAssetRead {
                            request_id,
                            id: inventory.id.clone(),
                            key: asset.key.clone(),
                            size: am_engine::PrdAssetSize::Thumbnail,
                        },
                    );
                }
                ui.extended.inventory = Some(inventory);
            }
            PrdEvent::AssetPixels {
                request_id,
                id,
                key,
                revision,
                width,
                height,
                rgba,
            } if ui.extended.thumbnail_requests.get(&request_id) == Some(&key)
                && ui
                    .extended
                    .inventory
                    .as_ref()
                    .is_some_and(|i| i.id == id && i.revision == revision) =>
            {
                ui.extended.thumbnail_requests.remove(&request_id);
                ui.extended.thumbnails.insert(
                    key,
                    iced::widget::image::Handle::from_rgba(width, height, rgba),
                );
            }
            PrdEvent::AssetPixels {
                request_id,
                id,
                revision,
                width,
                height,
                rgba,
                ..
            } if request_id == ui.extended.pixel_request
                && ui.open_id.as_ref() == Some(&id)
                && ui.extended.inventory.as_ref().is_some_and(|inventory| {
                    inventory.id == id && inventory.revision == revision
                }) =>
            {
                ui.extended.image =
                    Some(iced::widget::image::Handle::from_rgba(width, height, rgba));
            }
            PrdEvent::Duplicated {
                request_id,
                source,
                new_id,
                ..
            } if request_id == ui.extended.duplicate_request && request_id != 0 => {
                ui.extended.duplicate = None;
                ui.toast = Some(format!("Created {new_id}"));
                ui.extended.copied_id = Some(new_id.clone());
                if !ui.is_dirty() && ui.open_id.as_deref() == Some(source.as_str()) {
                    self.backend
                        .send(floor, EngineCommand::PrdOpen { id: new_id });
                }
            }
            PrdEvent::Refused {
                request_id, reason, ..
            } if request_id != 0
                && [
                    ui.extended.asset_request,
                    ui.extended.pixel_request,
                    ui.extended.duplicate_request,
                    ui.extended.template_request,
                    ui.extended.create_custom_request,
                    ui.extended.catalog_request,
                ]
                .contains(&request_id) =>
            {
                if active
                    && (request_id == ui.extended.create_custom_request
                        || ui.extended.loading_custom && request_id == ui.extended.template_request)
                {
                    if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                        c.pending_custom = false;
                        c.error = Some(format!("{reason}. Refresh and select the template again."));
                        c.custom = None;
                    }
                    ui.extended.loading_custom = false;
                    ui.extended.catalog_request = ui.extended.next_request();
                    self.backend.send(
                        floor,
                        EngineCommand::PrdTemplateList {
                            request_id: ui.extended.catalog_request,
                        },
                    );
                }
                if active && request_id == ui.extended.catalog_request {
                    if let Some(Modal::PrdCreate(c)) = &mut self.modal {
                        c.error = Some(reason.clone());
                    }
                }
                if request_id == ui.extended.template_request && ui.extended.template_delete {
                    // A delete refused because the template changed elsewhere: say so and
                    // refresh the list (plan 2.3).
                    ui.extended.template_delete = false;
                    ui.extended.template_delete_error = Some(format!(
                        "{reason}. The template changed elsewhere and was not deleted. The list was refreshed."
                    ));
                    if matches!(self.modal, Some(Modal::PrdTemplateDelete(_))) {
                        self.modal = None;
                    }
                    ui.extended.catalog_request = ui.extended.next_request();
                    self.backend.send(
                        floor,
                        EngineCommand::PrdTemplateList {
                            request_id: ui.extended.catalog_request,
                        },
                    );
                } else {
                    ui.save_error = Some(reason);
                }
                if request_id == ui.extended.duplicate_request
                    || request_id == ui.extended.asset_request
                {
                    ui.extended.duplicate = None;
                    ui.extended.duplicate_hash = None;
                }
            }
            _ => {}
        }
    }
}
