//! Milestone 15 front-end tests: OpenCode / OpenCode Go picker, `$models` arg config,
//! `cliEnv` / `skipEnv` editors, inline error blocking Save, Discard, and Reset.

use super::*;
use crate::screens::form::FormState;
use iced::widget::text_editor;
use std::sync::Arc;

fn app_with_floor() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app
}

fn paste_text(s: &str) -> text_editor::Action {
    text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(s.to_string())))
}

#[test]
fn opencode_go_appears_in_providers_and_agent_form_with_filtered_models() {
    let mut app = app_with_floor();
    assert_eq!(app.providers.len(), 8);
    let _ = app.update(Message::Nav(Screen::Providers));
    let _ = app.update(Message::ProvSelect(Provider::OpenCodeGo));
    assert_eq!(
        app.prov_ui.skip_env_editor.text().trim(),
        r#"OPENCODE_CONFIG_CONTENT={"permission":"allow"}"#
    );
    let _ = app.view(iced::window::Id::unique());

    let mut form = FormState::new_agent("/work".into(), &app.providers);
    form.set_provider(Provider::OpenCodeGo, &app.providers);
    assert_eq!(form.provider, Provider::OpenCodeGo);
    let og_info = app.provider(Provider::OpenCodeGo).unwrap();
    assert!(og_info.models.iter().all(|m| m.starts_with("opencode-go/")));
    assert!(!og_info.models.is_empty());
    let _ = crate::screens::form::view(&app, &form);
}

#[test]
fn env_editor_validation_blocks_save_and_discard_or_reset_restores() {
    let mut app = app_with_floor();
    let _ = app.update(Message::Nav(Screen::Providers));
    let _ = app.update(Message::ProvSelect(Provider::OpenCodeGo));

    // Malformed KEY=VALUE sets inline error and disables Save even if ProvSave is sent.
    let _ = app.update(Message::ProvEnvEdit(
        ProvEnvKind::Cli,
        paste_text("NOT_VALID_LINE"),
    ));
    assert!(app.prov_ui.cli_env_err.is_some());
    let _ = app.update(Message::ProvSave);
    assert!(app
        .provider(Provider::OpenCodeGo)
        .unwrap()
        .cfg
        .cli_env
        .is_empty());

    // View renders cleanly with the inline error.
    let _ = app.view(iced::window::Id::unique());

    // Discard clears invalid editor text and error.
    let _ = app.update(Message::ProvDiscard);
    assert!(app.prov_ui.cli_env_err.is_none());
    assert_eq!(app.prov_ui.cli_env_editor.text(), "");
    assert!(app.prov_ui.draft.is_none());

    // Edit ModelArgs + valid Cli env + custom Skip env, then Save.
    let _ = app.update(Message::ProvEdit(
        ProvField::ModelArgs,
        "mini -m $models".into(),
    ));
    let _ = app.update(Message::ProvEnvEdit(
        ProvEnvKind::Cli,
        paste_text("FOO=bar\n# comment\nNUM=42"),
    ));
    assert!(app.prov_ui.cli_env_err.is_none());
    let _ = app.update(Message::ProvSave);
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    let saved = &app.provider(Provider::OpenCodeGo).unwrap().cfg;
    assert_eq!(saved.model_args, "mini -m $models");
    assert_eq!(saved.cli_env.get("FOO").map(String::as_str), Some("bar"));
    assert_eq!(saved.cli_env.get("NUM").map(String::as_str), Some("42"));
    assert_eq!(app.prov_ui.cli_env_editor.text(), "FOO=bar\nNUM=42");

    // Reset restores defaults and syncs editors.
    let _ = app.update(Message::ProvReset);
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    let reset = &app.provider(Provider::OpenCodeGo).unwrap().cfg;
    assert_eq!(reset.model_args, "mini --model $models");
    assert!(reset.cli_env.is_empty());
    assert_eq!(app.prov_ui.cli_env_editor.text(), "");
    assert_eq!(
        app.prov_ui.skip_env_editor.text().trim(),
        r#"OPENCODE_CONFIG_CONTENT={"permission":"allow"}"#
    );
}

#[test]
fn m23a_cancel_key_defaults_save_discard_reset_and_untested_enable() {
    let mut app = app_with_floor();

    // Verified providers start enabled + verified; untested and custom start off + unverified.
    for (p, expected_key) in [
        (Provider::ClaudeCode, "esc"),
        (Provider::Antigravity, "esc"),
        (Provider::OpenCode, "esc+esc"),
        (Provider::OpenCodeGo, "esc+esc"),
        (Provider::Codex, "esc"),
    ] {
        let info = app.provider(p).unwrap();
        assert_eq!(info.cfg.cancel_key, expected_key, "{}", p.id());
        assert!(info.cancel_verified, "{}", p.id());
        assert!(info.cancel_enabled, "{}", p.id());
    }
    for p in [Provider::Gemini, Provider::Cursor, Provider::Custom] {
        let info = app.provider(p).unwrap();
        assert_eq!(info.cfg.cancel_key, "", "{}", p.id());
        assert!(!info.cancel_verified, "{}", p.id());
        assert!(!info.cancel_enabled, "{}", p.id());
    }

    // Discard restores untested provider's empty cancel key.
    let _ = app.update(Message::Nav(Screen::Providers));
    let _ = app.update(Message::ProvSelect(Provider::Gemini));
    let _ = app.update(Message::ProvEdit(ProvField::CancelKey, "esc".into()));
    assert_eq!(app.prov_ui.draft.as_ref().unwrap().cancel_key, "esc");
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::ProvDiscard);
    assert!(app.prov_ui.draft.is_none());
    assert!(!app.provider(Provider::Gemini).unwrap().cancel_enabled);

    // User-set key on an untested provider enables Cancel at once, marked unverified (section 11).
    let _ = app.update(Message::ProvEdit(ProvField::CancelKey, "ctrl+c".into()));
    let _ = app.update(Message::ProvSave);
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    let gem = app.provider(Provider::Gemini).unwrap();
    assert_eq!(gem.cfg.cancel_key, "ctrl+c");
    assert!(gem.cancel_enabled);
    assert!(!gem.cancel_verified);
    let _ = app.view(iced::window::Id::unique());

    // Reset restores off state for untested provider.
    let _ = app.update(Message::ProvReset);
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    let gem_reset = app.provider(Provider::Gemini).unwrap();
    assert_eq!(gem_reset.cfg.cancel_key, "");
    assert!(!gem_reset.cancel_enabled);
    assert!(!gem_reset.cancel_verified);
}
