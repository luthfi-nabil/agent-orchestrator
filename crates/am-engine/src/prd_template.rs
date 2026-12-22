//! M26a.1 global template commands.
use crate::{api::*, floor::Floor};
use am_core::{eventlog::EventKind, prd_template::TemplateStore};
use serde_json::json;

impl Floor {
    pub(crate) fn prd_refused(&self, request_id: u64, id: &str, reason: String) {
        let conflict = reason.contains("conflict");
        self.emit(EngineEvent::Prd(PrdEvent::Refused {
            request_id,
            id: id.into(),
            reason,
            conflict,
        }));
    }
    pub(crate) fn refresh_templates(&mut self) {
        if let Ok(store) = TemplateStore::global() {
            let entries = store.entries().to_vec();
            if self.prds.last_templates.as_ref() != Some(&entries) {
                self.prds.last_templates = Some(entries.clone());
                self.emit(EngineEvent::Prd(PrdEvent::Templates {
                    request_id: 0,
                    entries,
                }));
            }
        }
    }
    pub(crate) fn prd_template_list(&self, request_id: u64) {
        match TemplateStore::global() {
            Ok(store) => self.emit(EngineEvent::Prd(PrdEvent::Templates {
                request_id,
                entries: store.entries().to_vec(),
            })),
            Err(e) => self.prd_refused(request_id, "", e.to_string()),
        }
    }
    pub(crate) fn prd_template_open(&self, request_id: u64, id: &str) {
        match TemplateStore::global().and_then(|s| s.load(id)) {
            Ok(template) => self.emit(EngineEvent::Prd(PrdEvent::TemplateLoaded {
                request_id,
                template,
            })),
            Err(e) => self.prd_refused(request_id, id, e.to_string()),
        }
    }
    pub(crate) fn prd_template_save(
        &self,
        request_id: u64,
        id: Option<&str>,
        revision: Option<&str>,
        name: &str,
        text: &str,
    ) {
        let result = TemplateStore::global().and_then(|mut s| s.save(id, revision, name, text));
        match result {
            Ok(entry) => {
                self.log(
                    EventKind::Prd,
                    None,
                    json!({"action":"template_save","id":entry.id}),
                );
                self.emit(EngineEvent::Prd(PrdEvent::TemplateChanged {
                    request_id,
                    id: entry.id,
                    revision: Some(entry.revision),
                }));
                self.prd_template_list(request_id);
            }
            Err(e) => self.prd_refused(request_id, id.unwrap_or(""), e.to_string()),
        }
    }
    pub(crate) fn prd_template_rename(
        &self,
        request_id: u64,
        id: &str,
        revision: &str,
        name: &str,
    ) {
        let result = TemplateStore::global().and_then(|mut s| {
            let old = s.load(id)?;
            s.save(Some(id), Some(revision), name, &old.text)
        });
        match result {
            Ok(entry) => {
                self.log(
                    EventKind::Prd,
                    None,
                    json!({"action":"template_rename","id":entry.id}),
                );
                self.emit(EngineEvent::Prd(PrdEvent::TemplateChanged {
                    request_id,
                    id: entry.id,
                    revision: Some(entry.revision),
                }));
                self.prd_template_list(request_id);
            }
            Err(e) => self.prd_refused(request_id, id, e.to_string()),
        }
    }
    pub(crate) fn prd_template_delete(&self, request_id: u64, id: &str, revision: &str) {
        match TemplateStore::global().and_then(|mut s| s.delete(id, revision)) {
            Ok(()) => {
                self.log(
                    EventKind::Prd,
                    None,
                    json!({"action":"template_delete","id":id}),
                );
                self.emit(EngineEvent::Prd(PrdEvent::TemplateChanged {
                    request_id,
                    id: id.into(),
                    revision: None,
                }));
                self.prd_template_list(request_id);
            }
            Err(e) => self.prd_refused(request_id, id, e.to_string()),
        }
    }
    pub(crate) fn prd_create_custom(
        &mut self,
        request_id: u64,
        id: &str,
        revision: &str,
        title: String,
        owner: String,
        target_milestone: String,
    ) {
        let store = match TemplateStore::global() {
            Ok(store) => store,
            Err(e) => {
                self.prd_refused(request_id, id, e.to_string());
                return;
            }
        };
        match store.load(id) {
            Ok(template) if template.entry.revision == revision => {
                self.prd_create_from_text(request_id, title, owner, target_milestone, template.text)
            }
            Ok(_) => self.prd_refused(request_id, id, "template revision conflict".into()),
            Err(e) => self.prd_refused(request_id, id, e.to_string()),
        }
    }
}
