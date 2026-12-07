//! Milestone 13 (Feature 21) front end: Providers switches, form cards and preview, badge.

use super::*;
use crate::screens::{form::FormState, skip};

fn app_with_floor() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app
}

fn agent<'a>(app: &'a App, id: &str) -> &'a AgentInfo {
    app.floor
        .as_ref()
        .unwrap()
        .agents
        .iter()
        .find(|a| a.id == id)
        .unwrap()
}

#[test]
fn a_pair_with_no_saved_value_is_skip() {
    let s = SkipSettings::default();
    assert!(s.get(Provider::ClaudeCode, "sonnet-5.5"));
    assert!(s.get(Provider::Custom, "my-model"));
}

#[test]
fn skip_rows_list_known_default_saved_and_used_models_once() {
    let known = vec!["b".to_string(), "a".to_string()];
    let rows = skip_rows(
        Provider::ClaudeCode,
        &known,
        "c",
        &["a".to_string()],
        &["d".to_string(), " ".to_string()],
    );
    assert_eq!(rows, ["a", "b", "c", "d"]);
    assert_eq!(skip_rows(Provider::Custom, &known, "x", &[], &[]), [""]);
}

#[test]
fn an_empty_model_uses_the_providers_default_model() {
    let mut s = SkipSettings::default();
    s.set(Provider::ClaudeCode, "opus-5.5", false);
    assert!(!s.effective(Provider::ClaudeCode, "", "opus-5.5", None));
    assert!(s.effective(Provider::ClaudeCode, "", "opus-5.5", Some(true)));
}

#[test]
fn the_switch_reaches_the_backend_and_is_kept() {
    let mut app = app_with_floor();
    assert!(app.skip.get(Provider::ClaudeCode, "sonnet-5.5"));
    let _ = app.update(Message::SkipToggle(
        Provider::ClaudeCode,
        "sonnet-5.5".into(),
        false,
    ));
    assert!(!app.skip.get(Provider::ClaudeCode, "sonnet-5.5"));
    assert!(!app
        .backend
        .skip_settings()
        .get(Provider::ClaudeCode, "sonnet-5.5"));
    assert!(app.prov_ui.skip_note);
    // "Reset to defaults" is a provider-setting reset; the skip value stays (F21.2c).
    let _ = app.update(Message::ProvReset);
    assert!(!app.skip.get(Provider::ClaudeCode, "sonnet-5.5"));
    // leaving and entering the screen shows the note once more
    let _ = app.update(Message::Nav(Screen::Agents));
    let _ = app.update(Message::Nav(Screen::Providers));
    assert!(!app.prov_ui.skip_note);
}

#[test]
fn all_off_sets_every_listed_model_and_all_on_restores_them() {
    let mut app = app_with_floor();
    let p = Provider::ClaudeCode;
    let rows = skip::rows_for(&app, app.provider(p).unwrap());
    assert!(!rows.is_empty());
    let _ = app.update(Message::SkipAll(p, false));
    assert!(rows.iter().all(|m| !app.skip.get(p, m)));
    let _ = app.update(Message::SkipAll(p, true));
    assert!(rows.iter().all(|m| app.skip.get(p, m)));
}

#[test]
fn the_form_shows_the_provider_value_and_the_resolved_preview() {
    let mut app = app_with_floor();
    let mut f = FormState::new_agent("/work".into(), &app.providers);
    f.id = "t".into();
    assert_eq!(f.skip_override, None);
    assert!(f.resolved_skip(&app.skip, &app.providers));
    let flag = skip::flag_text(&app, f.provider);
    assert_eq!(flag, "--dangerously-skip-permissions");
    let on = f.launch_preview(&app.providers, Some(&flag));
    assert!(on.contains("--dangerously-skip-permissions"));
    assert!(!on.contains("--permission-mode"));
    // model off in the settings: the card says ask and the preview drops the flag (F21.3e)
    let m = f.model.clone();
    let _ = app.update(Message::SkipToggle(f.provider, m, false));
    assert!(!f.resolved_skip(&app.skip, &app.providers));
    let off = f.launch_preview(&app.providers, None);
    assert!(off.contains("--permission-mode default"));
    // an override wins over the setting, and goes into the spec
    f.skip_override = Some(true);
    assert!(f.resolved_skip(&app.skip, &app.providers));
    assert_eq!(f.spec().skip_override, Some(true));
}

#[test]
fn the_form_builds_with_the_skip_cards() {
    let app = app_with_floor();
    let f = FormState::new_agent("/work".into(), &app.providers);
    let _ = crate::screens::form::view(&app, &f);
}

#[test]
fn the_edit_form_loads_the_override() {
    let app = app_with_floor();
    let a = agent(&app, "ui-dev");
    assert_eq!(a.skip_override, Some(false));
    assert_eq!(FormState::edit_agent(a).skip_override, Some(false));
}

#[test]
fn the_demo_agents_show_skip_pinned_and_override_values() {
    let app = app_with_floor();
    assert!(agent(&app, "api-dev").skip_effective);
    assert!(!agent(&app, "ui-dev").skip_effective);
    assert!(skip::skip_badge(&app, agent(&app, "api-dev")).is_some());
    assert!(skip::skip_badge(&app, agent(&app, "ui-dev")).is_none());
}

#[test]
fn a_changed_setting_marks_a_running_agent_with_a_star() {
    let mut app = app_with_floor();
    let a = agent(&app, "api-dev");
    let (p, m) = (a.provider, a.model.clone());
    let _ = app.update(Message::SkipToggle(p, m, false));
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    let a = agent(&app, "api-dev");
    assert!(!a.skip_effective);
    assert_eq!(a.skip_launched, Some(true));
    let (text, tip) = skip::badge_parts(a, "--x").unwrap();
    assert_eq!(text, "skip permissions*");
    assert!(tip.contains("Changes at the next start"));
}

// ---- board L1: per-model "Ignore limit" ----

#[test]
fn ignore_limit_is_off_unless_saved() {
    let s = IgnoreLimitSettings::default();
    assert!(!s.get(Provider::ClaudeCode, "sonnet-5.5"));
    let mut s = s;
    s.set(Provider::ClaudeCode, "sonnet-5.5", true);
    assert!(s.get(Provider::ClaudeCode, "sonnet-5.5"));
    assert!(!s.get(Provider::ClaudeCode, "opus-5.5"));
}

#[test]
fn the_ignore_limit_switch_reaches_the_backend_and_is_kept() {
    let mut app = app_with_floor();
    assert!(!app.ignore_limit.get(Provider::ClaudeCode, "sonnet-5.5"));
    let _ = app.update(Message::IgnoreLimitToggle(
        Provider::ClaudeCode,
        "sonnet-5.5".into(),
        true,
    ));
    assert!(app.ignore_limit.get(Provider::ClaudeCode, "sonnet-5.5"));
    assert!(app
        .backend
        .ignore_limit_settings()
        .get(Provider::ClaudeCode, "sonnet-5.5"));
    // the skip setting is separate
    assert!(app.skip.get(Provider::ClaudeCode, "sonnet-5.5"));
    let _ = app.update(Message::IgnoreLimitToggle(
        Provider::ClaudeCode,
        "sonnet-5.5".into(),
        false,
    ));
    assert!(!app.ignore_limit.get(Provider::ClaudeCode, "sonnet-5.5"));
}

#[test]
fn limit_reached_is_a_start_problem_not_a_ready_agent() {
    assert_eq!(Health::LimitReached.label(), Some("limit reached"));
    let app = app_with_floor();
    let mut a = app.floor.as_ref().unwrap().agents[0].clone();
    a.health = Health::LimitReached;
    assert!(crate::composer::off_reason(&a).is_some());
}
