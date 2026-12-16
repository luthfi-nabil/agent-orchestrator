//! The default provider and model of the orchestrator (`leadProvider`, `leadModel` in
//! `settings.json`): editable, checked against the provider's model list, and applied only when
//! the orchestrator is created or restarted (the pending flag `leadDefaultsPending` is saved too). A running orchestrator is never changed.

use crate::floor::Floor;
use crate::provider_registry::PROVIDER_NAMES;
use am_core::eventlog::EventKind;
use am_core::registry::AgentPatch;
use serde_json::json;

impl Floor {
    /// `EngineCommand::SetLeadModel`: check and save. A bad provider or model is refused with the
    /// code `settings.lead_model` and nothing changes.
    pub(crate) fn set_lead_model(&mut self, provider: &str, model: &str) {
        let key = crate::provider_screen::canonical(provider);
        if !PROVIDER_NAMES.contains(&key.as_str()) {
            self.fault(
                "settings.lead_model",
                None,
                format!(
                    "{provider} is not a provider; use one of {}",
                    PROVIDER_NAMES.join(", ")
                ),
            );
            return;
        }
        let custom = self
            .cfg
            .provider_settings
            .get(&key)
            .map(|s| s.models.clone())
            .unwrap_or_default();
        let model = match am_core::models::validate_model(&key, model, &custom) {
            Ok(m) => m,
            Err(e) => {
                self.fault("settings.lead_model", None, e);
                return;
            }
        };
        self.settings.lead_provider = key.clone();
        self.settings.lead_model = model.clone();
        self.settings.lead_defaults_pending = true;
        if let Err(e) = self.settings.save(&self.layout) {
            self.fault(
                "floor.settings_save",
                None,
                format!("cannot save settings: {e}"),
            );
        }
        self.log(
            EventKind::Settings,
            None,
            json!({ "key": "lead-model", "provider": key, "model": model }),
        );
    }

    /// Save `settings.json` after the pending flag changed.
    pub(crate) fn save_lead_flag(&mut self) {
        if let Err(e) = self.settings.save(&self.layout) {
            self.fault(
                "floor.settings_save",
                None,
                format!("cannot save settings: {e}"),
            );
        }
    }

    /// Make the orchestrator's record follow the settings. Called when it is restarted, never
    /// while it runs. Only when `SetLeadModel` changed the defaults since the record was last
    /// set: a model the user set in the edit dialog is kept. Returns true when the record changed.
    pub(crate) fn apply_lead_defaults(&mut self) -> bool {
        if !self.settings.lead_defaults_pending {
            return false;
        }
        self.settings.lead_defaults_pending = false;
        self.save_lead_flag();
        let id = am_core::layout::LEAD_ID;
        let Some(rec) = self.registry.get(id).cloned() else {
            return false;
        };
        let (p, m) = (
            self.settings.lead_provider.clone(),
            self.settings.lead_model.clone(),
        );
        if rec.provider == p && rec.model == m {
            return false;
        }
        let patch = AgentPatch {
            provider: Some(p),
            model: Some(m),
            ..Default::default()
        };
        match self.registry.update(&self.layout, id, patch) {
            Ok(new) => {
                if new.provider != rec.provider {
                    self.forget_session(id);
                }
                true
            }
            Err(e) => {
                self.settings.lead_defaults_pending = true;
                self.save_lead_flag();
                self.fault(
                    "floor.agent_edit",
                    Some(id),
                    format!("cannot apply the default orchestrator model: {e}"),
                );
                false
            }
        }
    }
}
