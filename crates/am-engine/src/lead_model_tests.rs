//! The default orchestrator provider and model: validation, saving, and when it is applied.

use crate::floor::{EventSink, Floor};
use crate::{EngineCommand, EngineConfig, EngineEvent, FloorEvent};
use am_core::eventlog::{self, EventKind};
use am_core::FloorLayout;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static N: AtomicU64 = AtomicU64::new(0);

fn project(settings: serde_json::Value) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-lead-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(p.join(".agentmonitor")).unwrap();
    std::fs::write(
        p.join(".agentmonitor").join("settings.json"),
        settings.to_string(),
    )
    .unwrap();
    p
}

fn fake_lead() -> serde_json::Value {
    serde_json::json!({ "leadProvider": "fake", "leadModel": "m",
        "defaultProvider": "fake", "defaultTempModel": "m" })
}

fn open(p: &Path) -> (Floor, Arc<Mutex<Vec<String>>>) {
    let faults: Arc<Mutex<Vec<String>>> = Arc::default();
    let f2 = faults.clone();
    let sink: EventSink = Arc::new(move |e: FloorEvent| {
        if let EngineEvent::Fault(f) = e.event {
            f2.lock().unwrap().push(f.code);
        }
    });
    let cfg = EngineConfig {
        start_sessions: false,
        ..EngineConfig::default()
    };
    let f = Floor::open(
        "f1".into(),
        p.to_path_buf(),
        cfg,
        sink,
        Arc::new(Mutex::new(HashMap::new())),
        Arc::default(),
        true,
    )
    .expect("open floor");
    (f, faults)
}

fn set(f: &mut Floor, provider: &str, model: &str) {
    f.handle(EngineCommand::SetLeadModel {
        provider: provider.into(),
        model: model.into(),
    });
}

#[test]
fn a_valid_default_is_saved_and_a_running_lead_is_not_changed() {
    let p = project(fake_lead());
    let (mut f, faults) = open(&p);
    set(&mut f, "agy", "Gemini 4 Argon (Low)");
    assert!(faults.lock().unwrap().is_empty());
    // Saved in the view and in settings.json; the provider name and the model id are canonical.
    assert_eq!(f.settings.lead_provider, "antigravity");
    assert_eq!(f.settings.lead_model, "gemini-4-argon-low");
    let saved = am_core::settings::FloorSettings::load(&FloorLayout::new(&p)).unwrap();
    assert_eq!(saved.lead_provider, "antigravity");
    assert_eq!(saved.lead_model, "gemini-4-argon-low");
    // The orchestrator that exists keeps what it was created with.
    let lead = f.registry.get("lead").unwrap();
    assert_eq!((lead.provider.as_str(), lead.model.as_str()), ("fake", "m"));
    let log = eventlog::read_all(&FloorLayout::new(&p)).unwrap();
    assert!(log.iter().any(|e| e.kind == EventKind::Settings
        && e.data["key"] == "lead-model"
        && e.data["model"] == "gemini-4-argon-low"));
}

#[test]
fn a_provider_or_model_that_is_not_in_the_list_is_refused() {
    let p = project(fake_lead());
    let (mut f, faults) = open(&p);
    set(&mut f, "claude", "gemini-4-argon-low");
    set(&mut f, "antigravity", "Claude Sonnet 4.6 (Thinking)");
    set(&mut f, "claude", "  ");
    set(&mut f, "nope", "x");
    assert_eq!(faults.lock().unwrap().len(), 4);
    assert!(faults
        .lock()
        .unwrap()
        .iter()
        .all(|c| c == "settings.lead_model"));
    assert_eq!(f.settings.lead_provider, "fake");
    assert_eq!(f.settings.lead_model, "m");
    // The user's own list of a provider is what counts.
    let mut cfg_settings = std::collections::BTreeMap::new();
    cfg_settings.insert(
        "antigravity".to_owned(),
        crate::ProviderSetting {
            models: vec!["gemini-5-new".into()],
            ..Default::default()
        },
    );
    f.set_provider_settings(cfg_settings);
    set(&mut f, "antigravity", "gemini-5-new");
    assert_eq!(f.settings.lead_model, "gemini-5-new");
    set(&mut f, "antigravity", "gemini-4-argon-low");
    assert_eq!(
        f.settings.lead_model, "gemini-5-new",
        "the built-in list is replaced"
    );
}

#[test]
fn a_restart_applies_the_default_and_a_new_floor_starts_with_it() {
    let p = project(fake_lead());
    let (mut f, _faults) = open(&p);
    set(&mut f, "claude", "opus");
    assert!(f.apply_lead_defaults());
    let lead = f.registry.get("lead").unwrap();
    assert_eq!(
        (lead.provider.as_str(), lead.model.as_str()),
        ("claude", "opus")
    );
    assert!(
        !f.apply_lead_defaults(),
        "nothing to change the second time"
    );
    drop(f);
    // A floor with no orchestrator yet takes the setting when it creates one.
    let q = project(serde_json::json!({ "leadProvider": "antigravity",
        "leadModel": "claude-sonnet-5-5-high", "defaultProvider": "fake", "defaultTempModel": "m" }));
    let (f2, _) = open(&q);
    let lead = f2.registry.get("lead").unwrap();
    assert_eq!(lead.provider, "antigravity");
    assert_eq!(lead.model, "claude-sonnet-5-5-high");
}

fn edit_model(f: &mut Floor, model: &str) {
    f.handle(EngineCommand::EditAgent {
        id: "lead".into(),
        patch: am_core::registry::AgentPatch {
            model: Some(model.into()),
            ..Default::default()
        },
    });
}

fn lead_model(f: &Floor) -> String {
    f.registry.get("lead").unwrap().model.clone()
}

#[test]
fn a_restart_keeps_a_model_set_in_the_edit_dialog() {
    let p = project(fake_lead());
    let (mut f, faults) = open(&p);
    edit_model(&mut f, "edited");
    assert_eq!(lead_model(&f), "edited");
    f.handle(EngineCommand::RestartAgent("lead".into()));
    assert!(faults.lock().unwrap().is_empty());
    assert_eq!(
        lead_model(&f),
        "edited",
        "the default must not overwrite the edit"
    );
    // The same after a second plain restart.
    f.handle(EngineCommand::RestartAgent("lead".into()));
    assert_eq!(lead_model(&f), "edited");
}

#[test]
fn set_lead_model_then_restart_applies_it_once() {
    let p = project(fake_lead());
    let (mut f, _faults) = open(&p);
    set(&mut f, "claude", "opus");
    f.handle(EngineCommand::RestartAgent("lead".into()));
    let lead = f.registry.get("lead").unwrap();
    assert_eq!(
        (lead.provider.as_str(), lead.model.as_str()),
        ("claude", "opus")
    );
    // An edit after that is kept by the next restart.
    edit_model(&mut f, "sonnet");
    f.handle(EngineCommand::RestartAgent("lead".into()));
    assert_eq!(lead_model(&f), "sonnet");
}

#[test]
fn an_edit_after_set_lead_model_wins_over_the_pending_default() {
    let p = project(fake_lead());
    let (mut f, _faults) = open(&p);
    set(&mut f, "claude", "opus");
    edit_model(&mut f, "edited");
    f.handle(EngineCommand::RestartAgent("lead".into()));
    assert_eq!(lead_model(&f), "edited");
}

#[test]
fn set_lead_model_survives_an_app_restart() {
    let p = project(fake_lead());
    let (mut f, _faults) = open(&p);
    set(&mut f, "claude", "opus");
    assert!(f.settings.lead_defaults_pending);
    drop(f);
    let saved = am_core::settings::FloorSettings::load(&FloorLayout::new(&p)).unwrap();
    assert!(saved.lead_defaults_pending);
    // The app is opened again: the pending default is applied at the next restart.
    let (mut f2, faults) = open(&p);
    assert_eq!(lead_model(&f2), "m");
    f2.handle(EngineCommand::RestartAgent("lead".into()));
    assert!(faults.lock().unwrap().is_empty());
    let lead = f2.registry.get("lead").unwrap();
    assert_eq!(
        (lead.provider.as_str(), lead.model.as_str()),
        ("claude", "opus")
    );
    // Applied once: the flag is saved as cleared.
    drop(f2);
    let saved = am_core::settings::FloorSettings::load(&FloorLayout::new(&p)).unwrap();
    assert!(!saved.lead_defaults_pending);
}

#[test]
fn an_edit_then_restart_after_a_reload_keeps_the_edit() {
    let p = project(fake_lead());
    let (mut f, _faults) = open(&p);
    set(&mut f, "claude", "opus");
    edit_model(&mut f, "edited");
    drop(f);
    let (mut f2, _) = open(&p);
    f2.handle(EngineCommand::RestartAgent("lead".into()));
    assert_eq!(lead_model(&f2), "edited");
}

#[test]
fn a_refused_edit_keeps_the_pending_default() {
    let p = project(fake_lead());
    let (mut f, _faults) = open(&p);
    set(&mut f, "claude", "opus");
    f.handle(EngineCommand::EditAgent {
        id: "lead".into(),
        patch: am_core::registry::AgentPatch {
            provider: Some(String::new()),
            model: Some("edited".into()),
            ..Default::default()
        },
    });
    f.handle(EngineCommand::RestartAgent("lead".into()));
    assert_eq!(lead_model(&f), "opus");
}

#[test]
fn an_old_settings_file_without_the_flag_loads() {
    let p = project(fake_lead());
    let s = am_core::settings::FloorSettings::load(&FloorLayout::new(&p)).unwrap();
    assert!(!s.lead_defaults_pending);
    assert_eq!(s.lead_model, "m");
}
