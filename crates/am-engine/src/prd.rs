//! Engine PRD store, lifecycle, SHA-256 conflict protection, and composer preferences
//! (M25, plan-m25.md §3).
//!
//! Owns `PrdState` on `Floor`: periodic scan of `.agentmonitor/prds/index.json`, template/blank
//! creation, safe open (1 MiB cap, UTF-8, SHA-256), conflict-checked atomic save, metadata
//! updates, deletion (clearing `composer_prefs` and unlinking `tasks.json` cards via
//! `with_board`), and targetable-PRD validation for `composer_send` / `chat_post`.

use crate::api::{
    ComposerPrdMode, ComposerPrdPref, EngineEvent, PrdConflict, PrdEvent, PrdLoaded, PrdOpenResult,
    PrdSaveRequest, PrdSaveResult, PrdSummary, PrdSummaryList,
};
use crate::floor::{now_iso, Floor};
use am_core::board::with_board;
use am_core::eventlog::EventKind;
use am_core::fsutil;
use am_core::prd::{
    blank_prd, normalize_prd_id, parse, render, sync_metadata_header, template_prd, LineEnding,
    PrdIndex, PrdMeta, PrdStatus, MAX_PRD_BYTES,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct PrdState {
    pub index: PrdIndex,
    pub last_scan: Option<Instant>,
    pub last_summary: Option<PrdSummaryList>,
    pub last_index_error: Option<String>,
    pub pending_asset_reads:
        std::collections::VecDeque<(u64, String, String, crate::api::PrdAssetSize)>,
    pub asset_cache: std::collections::VecDeque<crate::api::PrdEvent>,
    pub asset_job: Option<std::sync::mpsc::Receiver<crate::prd_asset::AssetJob>>,
    pub last_templates: Option<Vec<crate::api::PrdTemplateEntry>>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn modified_iso(meta: &std::fs::Metadata) -> Option<String> {
    meta.modified().ok().map(|t| {
        chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    })
}

impl Floor {
    pub(crate) fn prd_summary_list(&self) -> PrdSummaryList {
        self.prds
            .last_summary
            .clone()
            .unwrap_or_else(|| self.build_prd_summary_list())
    }

    fn build_prd_summary_list(&self) -> PrdSummaryList {
        let items = self
            .prds
            .index
            .prds
            .iter()
            .map(|m| {
                let path = self.layout.prd_file(&m.id);
                let file_missing = !path.is_file();
                PrdSummary {
                    id: m.id.clone(),
                    title: m.title.clone(),
                    file: m.file.clone(),
                    path,
                    status: m.status,
                    owner: m.owner.clone(),
                    target_milestone: m.target_milestone.clone(),
                    created_at: m.created_at.clone(),
                    updated_at: m.updated_at.clone(),
                    file_missing,
                }
            })
            .collect();
        PrdSummaryList {
            items,
            composer_prefs: self.prds.index.composer_prefs.clone(),
        }
    }

    /// Scan `.agentmonitor/prds/index.json` and file existence, emitting `PrdEvent::List` when
    /// changed or `force_emit` is true. Never overwrites a corrupt `index.json`.
    pub(crate) fn scan_prds(&mut self, force_emit: bool) {
        if let Err(reason) = self.recover_prd_duplicate() {
            self.fault(
                "prd.index_read",
                None,
                format!("duplicate recovery failed: {reason}"),
            );
        }
        let ok = match PrdIndex::load(&self.layout) {
            Ok(idx) => {
                self.prds.last_index_error = None;
                self.prds.index = idx;
                true
            }
            Err(e) => {
                let msg = e.to_string();
                if self.prds.last_index_error.as_deref() != Some(msg.as_str()) {
                    self.prds.last_index_error = Some(msg.clone());
                    self.fault(
                        "prd.index_read",
                        None,
                        format!("cannot read PRD index: {msg}"),
                    );
                }
                false
            }
        };
        self.prds.last_scan = Some(Instant::now());
        if !ok && !force_emit {
            return;
        }
        let summary = self.build_prd_summary_list();
        if force_emit || self.prds.last_summary.as_ref() != Some(&summary) {
            self.prds.last_summary = Some(summary.clone());
            self.emit(EngineEvent::Prd(PrdEvent::List(summary)));
        }
    }

    pub(crate) fn tick_prds(&mut self) {
        self.poll_asset_job();
        if self
            .prds
            .last_scan
            .is_none_or(|t| t.elapsed() >= self.cfg.prd_scan_every)
        {
            self.scan_prds(false);
            self.refresh_templates();
            if let Err(reason) = self.retry_prd_asset_cleanup() {
                self.fault(
                    "prd.delete",
                    None,
                    format!("asset cleanup retry failed: {reason}"),
                );
            }
        }
    }

    /// Validate a PRD ID for Composer PRD Development Mode (`Draft` or `Active` and file exists).
    pub(crate) fn resolve_targetable_prd(
        &self,
        raw_id: &str,
    ) -> Result<(&PrdMeta, PathBuf), String> {
        let Some(id) = normalize_prd_id(raw_id) else {
            return Err(format!("invalid PRD id `{raw_id}`"));
        };
        let Some(meta) = self.prds.index.find(&id) else {
            return Err(format!("PRD `{id}` was not found"));
        };
        if !meta.status.is_targetable() {
            return Err(format!(
                "PRD `{id}` is {} — switch to an Active/Draft PRD or Normal mode",
                meta.status.as_str()
            ));
        }
        let path = self.layout.prd_file(&id);
        if !path.is_file() {
            return Err(format!("PRD file {} is missing on disk", path.display()));
        }
        Ok((meta, path))
    }

    pub(crate) fn prd_create_from_text(
        &mut self,
        request_id: u64,
        title: String,
        owner: String,
        target_milestone: String,
        text: String,
    ) {
        let result = self.create_custom_document(title, owner, target_milestone, text);
        match result {
            Ok(loaded) => {
                self.log(
                    EventKind::Prd,
                    None,
                    json!({"action":"create","id":loaded.meta.id,"mode":"custom"}),
                );
                self.scan_prds(true);
                self.emit(EngineEvent::Prd(PrdEvent::Created {
                    request_id,
                    loaded: Box::new(loaded),
                }));
            }
            Err(reason) => self.prd_refused(request_id, "", reason),
        }
    }

    pub(crate) fn create_custom_document(
        &mut self,
        title: String,
        owner: String,
        target_milestone: String,
        text: String,
    ) -> Result<PrdLoaded, String> {
        let mut index = PrdIndex::load(&self.layout).map_err(|e| e.to_string())?;
        let title = title.trim();
        if title.is_empty() {
            return Err("PRD title cannot be empty".into());
        }
        let (id, num) = self.next_prd_id(&index)?;
        let now = now_iso();
        let meta = PrdMeta {
            file: format!("{id}.md"),
            id: id.clone(),
            title: title.into(),
            status: PrdStatus::Draft,
            owner: owner.trim().into(),
            target_milestone: target_milestone.trim().into(),
            created_at: now.clone(),
            updated_at: now,
        };
        let doc = parse(&text);
        let mut header = blank_prd(&meta, doc.eol);
        header.has_bom = doc.has_bom;
        let mut raw_text = render(&header);
        if !text.is_empty() {
            raw_text.push_str(doc.eol.as_str());
            raw_text.push_str(text.trim_start_matches('\u{feff}'));
        }
        if raw_text.len() as u64 > MAX_PRD_BYTES {
            return Err("PRD exceeds 1 MiB".into());
        }
        let path = self.layout.prd_file(&id);
        fsutil::atomic_write(&path, raw_text.as_bytes()).map_err(|e| e.to_string())?;
        index.next_id = num.checked_add(1).ok_or("PRD IDs exhausted")?;
        index.prds.push(meta.clone());
        if let Err(e) = index.save(&self.layout) {
            std::fs::remove_file(&path)
                .map_err(|cleanup| format!("{e}; cleanup failed: {cleanup}"))?;
            return Err(e.to_string());
        }
        let hash = sha256_hex(raw_text.as_bytes());
        let modified_iso = std::fs::metadata(&path)
            .ok()
            .as_ref()
            .and_then(modified_iso);
        let doc = parse(&raw_text);
        Ok(PrdLoaded {
            meta,
            path,
            hash,
            modified_iso,
            raw_text,
            doc,
        })
    }

    pub(crate) fn next_prd_id(&self, index: &PrdIndex) -> Result<(String, u64), String> {
        let mut num = index.next_id.max(1);
        loop {
            let id = format!("PRD-{num}");
            if index.find(&id).is_none()
                && !self.layout.prd_file(&id).exists()
                && !self.layout.prd_asset_dir(&id).exists()
            {
                if num == u64::MAX {
                    return Err("PRD IDs exhausted".into());
                }
                return Ok((id, num));
            }
            num = num.checked_add(1).ok_or("PRD IDs exhausted")?;
        }
    }

    pub(crate) fn prd_create(
        &mut self,
        title: String,
        owner: String,
        target_milestone: String,
        from_template: bool,
    ) {
        self.scan_prds(false);
        if let Some(err) = &self.prds.last_index_error {
            let reason = format!("cannot create PRD while index is unreadable: {err}");
            self.fault("prd.index_save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed {
                id: String::new(),
                reason,
            }));
            return;
        }
        let clean_title = title.trim();
        if clean_title.is_empty() {
            let reason = "PRD title cannot be empty".to_owned();
            self.fault("prd.save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed {
                id: String::new(),
                reason,
            }));
            return;
        }
        let (id, num) = match self.next_prd_id(&self.prds.index) {
            Ok(value) => value,
            Err(reason) => {
                self.emit(EngineEvent::Prd(PrdEvent::SaveFailed {
                    id: String::new(),
                    reason,
                }));
                return;
            }
        };
        let now = now_iso();
        let meta = PrdMeta {
            id: id.clone(),
            title: clean_title.to_owned(),
            file: format!("{id}.md"),
            status: PrdStatus::Draft,
            owner: owner.trim().to_owned(),
            target_milestone: target_milestone.trim().to_owned(),
            created_at: now.clone(),
            updated_at: now,
        };
        let doc = if from_template {
            template_prd(&meta, LineEnding::default_for_os())
        } else {
            blank_prd(&meta, LineEnding::default_for_os())
        };
        let rendered = render(&doc);
        let path = self.layout.prd_file(&id);
        if let Err(e) = fsutil::atomic_write(&path, rendered.as_bytes()) {
            let reason = format!("cannot write {}: {e}", path.display());
            self.fault("prd.save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed { id, reason }));
            return;
        }
        let prev_next = self.prds.index.next_id;
        self.prds.index.next_id = num + 1;
        self.prds.index.prds.push(meta.clone());
        if let Err(e) = self.prds.index.save(&self.layout) {
            self.prds.index.prds.pop();
            self.prds.index.next_id = prev_next;
            // harmless: rolling back newly created file when index save failed
            let _ = std::fs::remove_file(&path);
            let reason = format!("cannot save PRD index: {e}");
            self.fault("prd.index_save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed { id, reason }));
            return;
        }
        self.log(
            EventKind::Prd,
            None,
            json!({
                "action": "create",
                "id": id,
                "mode": if from_template { "template" } else { "blank" },
            }),
        );
        self.scan_prds(true);
        let hash = sha256_hex(rendered.as_bytes());
        let mod_iso = std::fs::metadata(&path)
            .ok()
            .as_ref()
            .and_then(modified_iso);
        let parsed_doc = parse(&rendered);
        self.emit(EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Loaded(
            Box::new(PrdLoaded {
                meta,
                path,
                hash,
                modified_iso: mod_iso,
                raw_text: rendered,
                doc: parsed_doc,
            }),
        ))));
    }

    pub(crate) fn prd_open(&mut self, id: &str) {
        self.scan_prds(false);
        let Some(norm) = normalize_prd_id(id) else {
            let reason = format!("invalid PRD id `{id}`");
            self.fault("prd.open", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Refused {
                id: id.to_owned(),
                path: self.layout.prds_dir(),
                reason,
            })));
            return;
        };
        let Some(meta) = self.prds.index.find(&norm).cloned() else {
            let reason = format!("PRD `{norm}` was not found");
            self.fault("prd.open", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Refused {
                id: norm.clone(),
                path: self.layout.prd_file(&norm),
                reason,
            })));
            return;
        };
        let path = self.layout.prd_file(&norm);
        let fs_meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                let reason = format!("cannot inspect {}: {e}", path.display());
                self.fault("prd.open", None, reason.clone());
                self.emit(EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Refused {
                    id: norm,
                    path,
                    reason,
                })));
                return;
            }
        };
        if fs_meta.len() > MAX_PRD_BYTES {
            let reason = format!(
                "PRD file is too large to edit here ({} bytes; max {} bytes).",
                fs_meta.len(),
                MAX_PRD_BYTES
            );
            self.fault("prd.open", None, format!("{}: {reason}", path.display()));
            self.emit(EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Refused {
                id: norm,
                path,
                reason,
            })));
            return;
        }
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                let reason = format!("cannot read {}: {e}", path.display());
                self.fault("prd.open", None, reason.clone());
                self.emit(EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Refused {
                    id: norm,
                    path,
                    reason,
                })));
                return;
            }
        };
        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(_) => {
                let reason = "PRD file is not valid UTF-8 and cannot be edited here.".to_owned();
                self.fault("prd.open", None, format!("{}: {reason}", path.display()));
                self.emit(EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Refused {
                    id: norm,
                    path,
                    reason,
                })));
                return;
            }
        };
        let hash = sha256_hex(text.as_bytes());
        let mod_iso = modified_iso(&fs_meta);
        let doc = parse(&text);
        self.emit(EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Loaded(
            Box::new(PrdLoaded {
                meta,
                path,
                hash,
                modified_iso: mod_iso,
                raw_text: text,
                doc,
            }),
        ))));
    }

    pub(crate) fn prd_save(&mut self, mut req: PrdSaveRequest) {
        self.scan_prds(false);
        let Some(norm) = normalize_prd_id(&req.id) else {
            let reason = format!("invalid PRD id `{}`", req.id);
            self.fault("prd.save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed {
                id: req.id,
                reason,
            }));
            return;
        };
        let Some(existing) = self.prds.index.find(&norm).cloned() else {
            let reason = format!("PRD `{norm}` was not found");
            self.fault("prd.save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed { id: norm, reason }));
            return;
        };
        let clean_title = req.title.trim();
        if clean_title.is_empty() {
            let reason = "PRD title cannot be empty".to_owned();
            self.fault("prd.save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed { id: norm, reason }));
            return;
        }
        let path = self.layout.prd_file(&norm);

        // SHA-256 disk-conflict guard BEFORE writing a single byte.
        match req.expect_hash.as_deref() {
            None => {
                if path.exists() {
                    let meta_fs = std::fs::metadata(&path).ok();
                    let disk_modified = meta_fs.as_ref().and_then(modified_iso);
                    let (disk_hash, disk_text) = match std::fs::read(&path) {
                        Ok(bytes) => {
                            let h = sha256_hex(&bytes);
                            let t = if (bytes.len() as u64) <= MAX_PRD_BYTES {
                                String::from_utf8(bytes).ok()
                            } else {
                                None
                            };
                            (Some(h), t)
                        }
                        Err(_) => (None, None),
                    };
                    self.emit(EngineEvent::Prd(PrdEvent::SaveConflict(PrdConflict {
                        id: norm,
                        path,
                        disk_hash,
                        disk_modified,
                        disk_text,
                    })));
                    return;
                }
            }
            Some(expected) => {
                if !path.exists() {
                    self.emit(EngineEvent::Prd(PrdEvent::SaveConflict(PrdConflict {
                        id: norm,
                        path,
                        disk_hash: None,
                        disk_modified: None,
                        disk_text: None,
                    })));
                    return;
                }
                let meta_fs = std::fs::metadata(&path).ok();
                let disk_modified = meta_fs.as_ref().and_then(modified_iso);
                let bytes = match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(e) => {
                        let reason = format!("cannot read {} before saving: {e}", path.display());
                        self.fault("prd.save", None, reason.clone());
                        self.emit(EngineEvent::Prd(PrdEvent::SaveFailed { id: norm, reason }));
                        return;
                    }
                };
                let disk_hash = sha256_hex(&bytes);
                if disk_hash != expected {
                    let disk_text = if (bytes.len() as u64) <= MAX_PRD_BYTES {
                        String::from_utf8(bytes).ok()
                    } else {
                        None
                    };
                    self.emit(EngineEvent::Prd(PrdEvent::SaveConflict(PrdConflict {
                        id: norm,
                        path,
                        disk_hash: Some(disk_hash),
                        disk_modified,
                        disk_text,
                    })));
                    return;
                }
            }
        }

        let mut updated_meta = existing;
        updated_meta.title = clean_title.to_owned();
        updated_meta.status = req.status;
        updated_meta.owner = req.owner.trim().to_owned();
        updated_meta.target_milestone = req.target_milestone.trim().to_owned();
        updated_meta.updated_at = now_iso();

        sync_metadata_header(&mut req.doc, &updated_meta, req.metadata_changed);
        let rendered = render(&req.doc);
        if (rendered.len() as u64) > MAX_PRD_BYTES {
            let reason = format!(
                "Rendered PRD exceeds {} bytes ({} bytes).",
                MAX_PRD_BYTES,
                rendered.len()
            );
            self.fault("prd.save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed { id: norm, reason }));
            return;
        }
        if let Err(e) = fsutil::atomic_write(&path, rendered.as_bytes()) {
            let reason = format!("cannot save {}: {e}", path.display());
            self.fault("prd.save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed { id: norm, reason }));
            return;
        }
        if let Some(slot) = self.prds.index.find_mut(&norm) {
            *slot = updated_meta.clone();
        }
        if let Err(e) = self.prds.index.save(&self.layout) {
            let reason = format!("saved {} but failed to save PRD index: {e}", path.display());
            self.fault("prd.index_save", None, reason.clone());
            self.emit(EngineEvent::Prd(PrdEvent::SaveFailed { id: norm, reason }));
            return;
        }
        self.log(
            EventKind::Prd,
            None,
            json!({
                "action": "save",
                "id": norm,
                "status": updated_meta.status.as_str(),
            }),
        );
        self.scan_prds(true);
        let hash = sha256_hex(rendered.as_bytes());
        self.emit(EngineEvent::Prd(PrdEvent::Saved(PrdSaveResult {
            meta: updated_meta,
            path,
            hash,
        })));
    }

    pub(crate) fn prd_update_meta(
        &mut self,
        id: &str,
        title: Option<String>,
        status: Option<PrdStatus>,
        owner: Option<String>,
        target_milestone: Option<String>,
    ) {
        self.scan_prds(false);
        let Some(norm) = normalize_prd_id(id) else {
            self.fault("prd.save", None, format!("invalid PRD id `{id}`"));
            return;
        };
        let Some(prev) = self.prds.index.find(&norm).cloned() else {
            self.fault("prd.save", None, format!("PRD `{norm}` was not found"));
            return;
        };
        let mut updated = prev.clone();
        if let Some(t) = title {
            let trimmed = t.trim();
            if trimmed.is_empty() {
                self.fault("prd.save", None, "PRD title cannot be empty");
                return;
            }
            updated.title = trimmed.to_owned();
        }
        if let Some(st) = status {
            updated.status = st;
        }
        if let Some(ow) = owner {
            updated.owner = ow.trim().to_owned();
        }
        if let Some(tm) = target_milestone {
            updated.target_milestone = tm.trim().to_owned();
        }
        updated.updated_at = now_iso();

        if let Some(slot) = self.prds.index.find_mut(&norm) {
            *slot = updated.clone();
        }
        if let Err(e) = self.prds.index.save(&self.layout) {
            if let Some(slot) = self.prds.index.find_mut(&norm) {
                *slot = prev;
            }
            self.fault(
                "prd.index_save",
                None,
                format!("cannot save PRD index: {e}"),
            );
            return;
        }

        let path = self.layout.prd_file(&norm);
        if path.is_file() {
            if let Ok(fs_meta) = std::fs::metadata(&path) {
                if fs_meta.len() <= MAX_PRD_BYTES {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        let mut doc = parse(&text);
                        sync_metadata_header(&mut doc, &updated, true);
                        let rendered = render(&doc);
                        if (rendered.len() as u64) <= MAX_PRD_BYTES {
                            if let Err(e) = fsutil::atomic_write(&path, rendered.as_bytes()) {
                                self.fault(
                                    "prd.save",
                                    None,
                                    format!(
                                        "cannot update metadata header in {}: {e}",
                                        path.display()
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        }

        self.log(
            EventKind::Prd,
            None,
            json!({
                "action": "update_meta",
                "id": norm,
                "status": updated.status.as_str(),
            }),
        );
        self.scan_prds(true);
    }

    pub(crate) fn prd_delete(&mut self, id: &str) {
        self.scan_prds(false);
        let Some(norm) = normalize_prd_id(id) else {
            self.fault("prd.delete", None, format!("invalid PRD id `{id}`"));
            return;
        };
        if self.prds.index.find(&norm).is_none() {
            self.fault("prd.delete", None, format!("PRD `{norm}` was not found"));
            return;
        }
        let path = self.layout.prd_file(&norm);
        if let Err(reason) = self.mark_prd_asset_cleanup(&norm) {
            self.fault(
                "prd.delete",
                None,
                format!("cannot stage asset cleanup: {reason}"),
            );
            return;
        }
        let previous_index = self.prds.index.clone();
        let previous_body = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                self.fault("prd.delete", None, e.to_string());
                return;
            }
        };
        if let Err(e) = std::fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                self.fault(
                    "prd.delete",
                    None,
                    format!("cannot delete {}: {e}", path.display()),
                );
                return;
            }
        }
        self.prds.index.prds.retain(|p| p.id != norm);
        for pref in self.prds.index.composer_prefs.values_mut() {
            if pref.prd_id.as_deref() == Some(norm.as_str()) {
                pref.mode = ComposerPrdMode::Normal;
                pref.prd_id = None;
            }
        }
        if let Err(e) = self.prds.index.save(&self.layout) {
            self.prds.index = previous_index;
            if let Some(bytes) = previous_body {
                if let Err(restore) = fsutil::atomic_write(&path, &bytes) {
                    self.fault("prd.delete", None, format!("cannot restore PRD: {restore}"));
                }
            }
            self.fault(
                "prd.index_save",
                None,
                format!("cannot save PRD index: {e}"),
            );
            return;
        }

        if let Err(reason) = self.retry_prd_asset_cleanup() {
            self.fault(
                "prd.delete",
                None,
                format!("asset cleanup failed: {reason}"),
            );
        }
        let unlinked_cards = match with_board(&self.layout, |b| {
            let mut count = 0usize;
            for c in &mut b.cards {
                if c.prd
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&norm))
                {
                    c.prd = None;
                    count += 1;
                }
            }
            Ok((count, count > 0))
        }) {
            Ok(count) => count,
            Err(e) => {
                self.fault(
                    "prd.delete",
                    None,
                    format!("deleted {norm} but could not unlink cards in tasks.json: {e}"),
                );
                0
            }
        };
        if unlinked_cards > 0 {
            self.board.last_raw = None;
            self.scan_tasks();
        }

        self.log(
            EventKind::Prd,
            None,
            json!({
                "action": "delete",
                "id": norm,
                "unlinkedCards": unlinked_cards,
            }),
        );
        self.emit(EngineEvent::Prd(PrdEvent::Deleted {
            id: norm,
            unlinked_cards,
        }));
        self.scan_prds(true);
    }

    pub(crate) fn prd_set_composer_pref(
        &mut self,
        target: &str,
        mode: ComposerPrdMode,
        prd_id: Option<String>,
    ) {
        self.scan_prds(false);
        let target = target.trim();
        if target.is_empty() || (target != "chat" && self.registry.get(target).is_none()) {
            self.fault(
                "composer.unknown_agent",
                None,
                format!("unknown composer target `{target}`"),
            );
            return;
        }
        let norm_prd = prd_id
            .and_then(|s| normalize_prd_id(&s))
            .filter(|id| self.prds.index.find(id).is_some());
        let prev = self.prds.index.composer_prefs.get(target).cloned();
        self.prds.index.composer_prefs.insert(
            target.to_owned(),
            ComposerPrdPref {
                mode,
                prd_id: norm_prd.clone(),
            },
        );
        if let Err(e) = self.prds.index.save(&self.layout) {
            match prev {
                Some(p) => {
                    self.prds.index.composer_prefs.insert(target.to_owned(), p);
                }
                None => {
                    self.prds.index.composer_prefs.remove(target);
                }
            }
            self.fault(
                "prd.index_save",
                None,
                format!("cannot save PRD index: {e}"),
            );
            return;
        }
        self.log(
            EventKind::Prd,
            None,
            json!({
                "action": "composer_pref",
                "target": target,
                "mode": if mode == ComposerPrdMode::PrdDev { "prdDev" } else { "normal" },
                "prd": norm_prd,
            }),
        );
        self.scan_prds(true);
    }

    pub(crate) fn prd_remove_agent(&mut self, agent_id: &str) {
        if self.prds.index.composer_prefs.remove(agent_id).is_some() {
            let res = self.prds.index.save(&self.layout);
            self.note_err(
                "prd.index_save",
                Some(agent_id),
                "clean composer PRD preference",
                res,
            );
            self.scan_prds(false);
        }
    }
}
