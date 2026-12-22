//! Provider checks and settings mapping (moved out of `engine_backend.rs`, M9-F01).

use super::*;

// ---- provider checks (the work is done by `am_engine::provider_login`, M7-B02) ----------------

#[cfg(test)]
pub(super) fn check_provider(cfg: &ProviderConfig, with_login: bool) -> CheckResult {
    check_provider_refresh(cfg, with_login, false)
}

pub(super) fn check_provider_refresh(
    cfg: &ProviderConfig,
    with_login: bool,
    force_models: bool,
) -> CheckResult {
    use am_engine::provider_login::{check_install_login, InstallLogin};
    let p = cfg.provider;
    let is_opencode = matches!(p, Provider::OpenCode | Provider::OpenCodeGo);
    let default_gemini = p == Provider::Gemini && cfg.login_command == p.default_login_command();
    let c = check_install_login(
        p == Provider::Custom,
        &cfg.command,
        &cfg.login_command,
        default_gemini,
        is_opencode,
        with_login,
    );
    let live_models = if is_opencode {
        if c.state == InstallLogin::NotInstalled {
            am_engine::opencode_models::last_good(&cfg.command)
        } else {
            am_engine::opencode_models::get_or_fetch(&cfg.command, force_models)
        }
    } else if p == Provider::Codex {
        if c.state == InstallLogin::NotInstalled {
            am_engine::codex_models::last_good(&cfg.command)
        } else {
            am_engine::codex_models::get_or_fetch(&cfg.command, force_models)
        }
    } else {
        None
    };
    CheckResult {
        provider: p,
        version: c.version,
        path: c.path,
        login: match c.state {
            InstallLogin::NotInstalled => LoginState::NotInstalled,
            InstallLogin::NoCheck => LoginState::NoCheck,
            InstallLogin::Unverified => LoginState::Unverified,
            InstallLogin::LoggedIn => LoginState::LoggedIn,
            InstallLogin::NotLoggedIn => LoginState::NotLoggedIn,
        },
        detail: c.detail,
        login_ran: c.login_ran,
        live_models,
    }
}

/// Static facts per provider: capability record and brief method (spike M2-B08 settles the rest).
pub(super) fn provider_facts(
    p: Provider,
) -> (AdapterLevel, &'static str, Vec<(&'static str, Cap)>) {
    let u = |n: &str| Cap::Unverified(n.into());
    let y = |n: &str| Cap::Yes(n.into());
    let n = |s: &str| Cap::No(s.into());
    let rows = |v: Vec<Cap>| -> Vec<(&'static str, Cap)> {
        [
            "Brief at launch",
            "Bracketed paste",
            "Hooks (busy / idle)",
            "Tokens and cost",
            "Context %",
            "Resume session",
            "Permission prompt marker",
        ]
        .into_iter()
        .zip(v)
        .collect()
    };
    match p {
        Provider::ClaudeCode => (
            AdapterLevel::Verified,
            "typed after start",
            rows(vec![
                n(""),
                y(""),
                y(""),
                y("status line · cost is an estimate"),
                y(""),
                y("--resume <id>"),
                y(""),
            ]),
        ),
        Provider::Antigravity => (
            AdapterLevel::Partly,
            "--prompt-interactive",
            rows(vec![
                y(""),
                u(""),
                u("via --settings"),
                n("shows n/a"),
                n(""),
                y("--conversation"),
                u(""),
            ]),
        ),
        Provider::Gemini => (
            AdapterLevel::Partly,
            "-i",
            rows(vec![y(""), u(""), u(""), u(""), n(""), u(""), u("")]),
        ),
        Provider::OpenCode | Provider::OpenCodeGo => (
            AdapterLevel::Partly,
            "--prompt",
            rows(vec![
                u(""),
                u(""),
                n(""),
                u("opencode stats"),
                n(""),
                u(""),
                u(""),
            ]),
        ),
        Provider::Codex | Provider::Cursor => (
            AdapterLevel::DocsOnly,
            "positional prompt",
            rows(vec![u(""), u(""), u(""), u(""), u(""), u(""), u("")]),
        ),
        Provider::Custom => (
            AdapterLevel::Generic,
            "first queue item",
            rows(vec![
                n(""),
                n(""),
                n("idle after 5 s of quiet"),
                n("shows n/a"),
                n(""),
                n(""),
                n(""),
            ]),
        ),
    }
}

#[cfg(test)]
pub(super) fn base_info(cfg: ProviderConfig) -> ProviderInfo {
    base_info_with_codex_live(cfg, None)
}

fn base_info_with_codex_live(cfg: ProviderConfig, codex_live: Option<&[String]>) -> ProviderInfo {
    let p = cfg.provider;
    let (adapter, brief_how, caps) = provider_facts(p);
    let models = match (p, codex_live) {
        (Provider::Codex, Some(live)) => {
            am_core::models::effective_models_with_live(p.id(), &cfg.models, live)
        }
        _ => am_engine::opencode_models::effective_models(p.id(), &cfg.command, &cfg.models),
    };
    let mut info = ProviderInfo {
        cfg,
        version: None,
        path: None,
        login: LoginState::Unverified,
        login_detail: "Checking…".into(),
        brief: BriefResult::NotRun,
        adapter,
        agents: 0,
        models,
        caps: caps.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        brief_how: brief_how.into(),
        login_running: false,
        brief_running: None,
        checked_at: String::new(),
        cancel_verified: false,
        cancel_enabled: false,
        resume_by_id: p == Provider::ClaudeCode,
        models_refresh: Default::default(),
    };
    info.sync_cancel();
    info
}

/// Resolve Codex's default model from user custom models (when set) or live/cached models
/// plus Codex's `config.toml` default.
pub(super) fn resolve_codex_default_for_cfg(
    cfg: &ProviderConfig,
    live: &[String],
    config_default: Option<&str>,
) -> String {
    let custom: Vec<String> = cfg
        .models
        .iter()
        .map(|m| m.trim().to_owned())
        .filter(|m| !m.is_empty())
        .collect();
    let pool = if !custom.is_empty() {
        custom.as_slice()
    } else {
        live
    };
    am_core::models::resolve_codex_default_model(pool, config_default)
}

/// Provider rows from the engine's settings (`app.json` key `providers`). An empty field means
/// "use the built-in", so the default stays. Built-in cancel defaults/verification come from
/// `am_engine::ProviderRegistry::infos()` so the UI stays synced with the engine.
pub(super) fn load_providers(
    saved: &std::collections::BTreeMap<String, am_engine::ProviderSetting>,
) -> Vec<ProviderInfo> {
    let codex_cmd = saved
        .get("codex")
        .map(|s| s.command.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("codex");
    let codex_live = am_engine::codex_models::live_models(codex_cmd);
    let codex_cfg_default = am_engine::codex_models::read_default_model();
    load_providers_with(saved, &codex_live, codex_cfg_default.as_deref())
}

pub(super) fn load_providers_with(
    saved: &std::collections::BTreeMap<String, am_engine::ProviderSetting>,
    codex_live: &[String],
    codex_config_default: Option<&str>,
) -> Vec<ProviderInfo> {
    let default_engine: std::collections::HashMap<&'static str, am_engine::ProviderInfo> =
        am_engine::ProviderRegistry::new(std::collections::BTreeMap::new())
            .infos()
            .into_iter()
            .map(|i| (i.name, i))
            .collect();
    let saved_engine: std::collections::HashMap<&'static str, am_engine::ProviderInfo> =
        am_engine::ProviderRegistry::new(saved.clone())
            .infos()
            .into_iter()
            .map(|i| (i.name, i))
            .collect();
    Provider::ALL
        .into_iter()
        .map(|p| {
            let mut cfg = ProviderConfig::defaults(p);
            let builtin_verified = default_engine
                .get(p.id())
                .map_or(p.cancel_verified_builtin(), |e| e.cancel_verified);
            if let Some(eng_def) = default_engine.get(p.id()) {
                cfg.cancel_key = if eng_def.cancel_verified {
                    eng_def.cancel_key.clone()
                } else {
                    String::new()
                };
            }
            let mut has_saved_default = false;
            if let Some(o) = saved.get(p.id()) {
                let set = |v: &str, d: &mut String| {
                    if !v.trim().is_empty() {
                        *d = v.to_string();
                    }
                };
                set(&o.command, &mut cfg.command);
                set(&o.skip_flag, &mut cfg.skip_flag);
                if !o.default_model.trim().is_empty() {
                    cfg.default_model = o.default_model.clone();
                    has_saved_default = true;
                    cfg.default_model_explicit = true;
                }
                cfg.models = o.models.clone();
                set(&o.model_args, &mut cfg.model_args);
                set(&o.extra_args, &mut cfg.extra_args);
                set(&o.login_command, &mut cfg.login_command);
                match o.mid_turn_input.trim() {
                    "join" => cfg.mid_turn = MidTurn::Join,
                    "interrupt" => cfg.mid_turn = MidTurn::Interrupt,
                    _ => {}
                }
                set(&o.mid_turn_send_key, &mut cfg.send_key);
                if !o.cancel_key.trim().is_empty() {
                    if am_engine::provider_registry::is_disabled_key_spec(&o.cancel_key) {
                        cfg.cancel_key = if builtin_verified {
                            "none".into()
                        } else {
                            String::new()
                        };
                    } else {
                        cfg.cancel_key = o.cancel_key.trim().to_string();
                    }
                }
                set(&o.skills_dir, &mut cfg.skills_dir);
                cfg.cli_env = o.cli_env.clone();
                if !o.skip_env.is_empty() {
                    cfg.skip_env = o.skip_env.clone();
                }
            }
            if p == Provider::Codex && !has_saved_default {
                cfg.default_model =
                    resolve_codex_default_for_cfg(&cfg, codex_live, codex_config_default);
            }
            let mut info =
                base_info_with_codex_live(cfg, (p == Provider::Codex).then_some(codex_live));
            if let Some(eng) = saved_engine
                .get(p.id())
                .or_else(|| default_engine.get(p.id()))
            {
                info.cancel_verified = eng.cancel_verified;
                info.cancel_enabled = eng.cancel_enabled;
                info.resume_by_id = eng.resume_by_id;
            }
            info
        })
        .collect()
}

/// What the engine stores for one provider: only values that differ from the built-in (or, for
/// Codex, the dynamic `~/.codex/config.toml` / live-catalog default when not explicitly overridden).
pub(super) fn setting_of(
    cfg: &ProviderConfig,
    keep_api_keys: bool,
) -> Option<am_engine::ProviderSetting> {
    let codex_dyn = (cfg.provider == Provider::Codex).then(|| {
        let live = am_engine::codex_models::live_models(&cfg.command);
        let config_default = am_engine::codex_models::read_default_model();
        resolve_codex_default_for_cfg(cfg, &live, config_default.as_deref())
    });
    setting_of_with_codex_default(cfg, keep_api_keys, codex_dyn.as_deref())
}

pub(super) fn setting_of_with_codex_default(
    cfg: &ProviderConfig,
    keep_api_keys: bool,
    codex_dynamic_default: Option<&str>,
) -> Option<am_engine::ProviderSetting> {
    let d = ProviderConfig::defaults(cfg.provider);
    let diff = |a: &str, b: &str| if a == b { String::new() } else { a.to_string() };
    let default_model = if cfg.provider == Provider::Codex
        && !cfg.default_model_explicit
        && codex_dynamic_default.is_some_and(|dyn_m| cfg.default_model == dyn_m)
    {
        String::new()
    } else if cfg.provider == Provider::Codex {
        cfg.default_model.clone()
    } else {
        diff(&cfg.default_model, &d.default_model)
    };
    let s = am_engine::ProviderSetting {
        command: diff(&cfg.command, &d.command),
        skip_flag: diff(&cfg.skip_flag, &d.skip_flag),
        default_model,
        models: cfg.models.clone(),
        model_args: diff(&cfg.model_args, &d.model_args),
        extra_args: cfg.extra_args.clone(),
        login_command: diff(&cfg.login_command, &d.login_command),
        mid_turn_input: if cfg.mid_turn == d.mid_turn {
            String::new()
        } else {
            match cfg.mid_turn {
                MidTurn::Join => "join".into(),
                MidTurn::Interrupt => "interrupt".into(),
            }
        },
        mid_turn_send_key: diff(&cfg.send_key, &d.send_key),
        cancel_key: {
            let trimmed = cfg.cancel_key.trim();
            if trimmed == d.cancel_key {
                String::new()
            } else if trimmed.is_empty() && !d.cancel_key.is_empty() {
                "none".into()
            } else {
                trimmed.to_string()
            }
        },
        allow_api_keys: keep_api_keys,
        skills_dir: cfg.skills_dir.trim().to_string(),
        cli_env: cfg.cli_env.clone(),
        skip_env: if cfg.skip_env == d.skip_env {
            Default::default()
        } else {
            cfg.skip_env.clone()
        },
    };
    (s != am_engine::ProviderSetting::default()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_cancel_defaults_match_engine_provider_registry() {
        let engine_infos = am_engine::ProviderRegistry::new(Default::default()).infos();
        let app_infos = load_providers(&Default::default());
        for p in Provider::ALL {
            let eng = engine_infos
                .iter()
                .find(|i| i.name == p.id())
                .expect("provider in ProviderRegistry");
            assert_eq!(
                p.default_cancel_key(),
                eng.cancel_key,
                "default_cancel_key drifted for {}",
                p.id()
            );
            assert_eq!(
                p.cancel_verified_builtin(),
                eng.cancel_verified,
                "cancel_verified_builtin drifted for {}",
                p.id()
            );
            let app = app_infos
                .iter()
                .find(|i| i.cfg.provider == p)
                .expect("provider in load_providers");
            assert_eq!(app.cancel_verified, eng.cancel_verified, "{}", p.id());
            assert_eq!(app.cancel_enabled, eng.cancel_enabled, "{}", p.id());
            assert_eq!(app.resume_by_id, eng.resume_by_id, "{}", p.id());
            let mut fake_info = base_info(ProviderConfig::defaults(p));
            fake_info.sync_cancel();
            assert_eq!(fake_info.cancel_verified, eng.cancel_verified, "{}", p.id());
            assert_eq!(fake_info.cancel_enabled, eng.cancel_enabled, "{}", p.id());
            assert_eq!(fake_info.resume_by_id, eng.resume_by_id, "{}", p.id());
        }
    }

    #[test]
    fn cancel_key_settings_round_trip_and_legacy_defaults() {
        let empty = std::collections::BTreeMap::new();
        let infos = load_providers(&empty);
        for (prov, expected_key) in [
            (Provider::ClaudeCode, "esc"),
            (Provider::Antigravity, "esc"),
            (Provider::OpenCode, "esc+esc"),
            (Provider::OpenCodeGo, "esc+esc"),
            (Provider::Codex, "esc"),
        ] {
            let info = infos.iter().find(|i| i.cfg.provider == prov).unwrap();
            assert_eq!(info.cfg.cancel_key, expected_key, "{}", prov.id());
            assert!(info.cancel_verified, "{}", prov.id());
            assert!(info.cancel_enabled, "{}", prov.id());
            assert!(setting_of(&info.cfg, false).is_none(), "{}", prov.id());
        }

        for prov in [Provider::Gemini, Provider::Cursor, Provider::Custom] {
            let info = infos.iter().find(|i| i.cfg.provider == prov).unwrap();
            assert_eq!(info.cfg.cancel_key, "", "{}", prov.id());
            assert!(!info.cancel_verified, "{}", prov.id());
            assert!(!info.cancel_enabled, "{}", prov.id());
            assert!(setting_of(&info.cfg, false).is_none(), "{}", prov.id());
        }

        let claude = infos
            .iter()
            .find(|i| i.cfg.provider == Provider::ClaudeCode)
            .unwrap();
        assert!(claude
            .caps
            .iter()
            .any(|(k, v)| k == "Resume session" && v == &Cap::Yes("--resume <id>".into())));
        let opencode = infos
            .iter()
            .find(|i| i.cfg.provider == Provider::OpenCode)
            .unwrap();
        let gemini = infos
            .iter()
            .find(|i| i.cfg.provider == Provider::Gemini)
            .unwrap();

        // Saving a user key on an untested provider (Gemini) enables Cancel and marks it unverified.
        let mut custom_gem = gemini.cfg.clone();
        custom_gem.cancel_key = "ctrl+c".into();
        let saved_gem = setting_of(&custom_gem, false).unwrap();
        assert_eq!(saved_gem.cancel_key, "ctrl+c");
        let mut map = std::collections::BTreeMap::new();
        map.insert("gemini".into(), saved_gem);

        // Overriding verified OpenCode's esc+esc with esc enables Cancel as unverified.
        let mut custom_op = opencode.cfg.clone();
        custom_op.cancel_key = "esc".into();
        let saved_op = setting_of(&custom_op, false).unwrap();
        assert_eq!(saved_op.cancel_key, "esc");
        map.insert("opencode".into(), saved_op);

        // Clearing Claude's cancel key persists "none" so built-in esc does not re-enable it.
        let mut no_claude = claude.cfg.clone();
        no_claude.cancel_key = String::new();
        let saved_claude = setting_of(&no_claude, false).unwrap();
        assert_eq!(saved_claude.cancel_key, "none");
        map.insert("claude".into(), saved_claude);

        let reloaded = load_providers(&map);
        let gem2 = reloaded
            .iter()
            .find(|i| i.cfg.provider == Provider::Gemini)
            .unwrap();
        assert_eq!(gem2.cfg.cancel_key, "ctrl+c");
        assert!(gem2.cancel_enabled);
        assert!(!gem2.cancel_verified);

        let op2 = reloaded
            .iter()
            .find(|i| i.cfg.provider == Provider::OpenCode)
            .unwrap();
        assert_eq!(op2.cfg.cancel_key, "esc");
        assert!(op2.cancel_enabled);
        assert!(!op2.cancel_verified);

        let cl2 = reloaded
            .iter()
            .find(|i| i.cfg.provider == Provider::ClaudeCode)
            .unwrap();
        assert_eq!(cl2.cfg.cancel_key, "none");
        assert!(!cl2.cancel_enabled);
        assert!(!cl2.cancel_verified);
    }

    #[test]
    fn codex_dynamic_default_and_setting_of_keep_app_json_clean() {
        let live = vec!["gpt-6.3-astra".to_owned(), "gpt-6-luna".to_owned()];

        // Empty codex_live stays isolated from disk models_cache.json and falls back to built-in.
        let isolated_empty = load_providers_with(&Default::default(), &[], None);
        let codex_empty = isolated_empty
            .iter()
            .find(|i| i.cfg.provider == Provider::Codex)
            .unwrap();
        assert_eq!(codex_empty.models, vec!["gpt-5.1-codex".to_owned()]);
        assert_eq!(codex_empty.cfg.default_model, "gpt-5.1-codex");

        // Unsaved Codex resolves dynamically from config.toml + live models and serializes to None.
        let infos = load_providers_with(&Default::default(), &live, Some("gpt-6-luna"));
        let codex = infos
            .iter()
            .find(|i| i.cfg.provider == Provider::Codex)
            .unwrap();
        assert_eq!(codex.models, live);
        assert_eq!(codex.cfg.default_model, "gpt-6-luna");
        assert!(setting_of_with_codex_default(&codex.cfg, false, Some("gpt-6-luna")).is_none());

        // Missing/retired config.toml falls back to top live model.
        let infos2 = load_providers_with(&Default::default(), &live, Some("gpt-4-retired"));
        let codex2 = infos2
            .iter()
            .find(|i| i.cfg.provider == Provider::Codex)
            .unwrap();
        assert_eq!(codex2.cfg.default_model, "gpt-6.3-astra");

        // Editing an unrelated field (extra_args) does NOT write dynamic default_model.
        let mut with_extra = codex.cfg.clone();
        with_extra.extra_args = "--search".into();
        let saved_extra =
            setting_of_with_codex_default(&with_extra, false, Some("gpt-6-luna")).unwrap();
        assert_eq!(saved_extra.extra_args, "--search");
        assert!(saved_extra.default_model.is_empty());

        // Explicitly choosing a different model writes default_model, and load_providers_with keeps it.
        let mut custom_def = codex.cfg.clone();
        custom_def.default_model = "gpt-6.3-astra".into();
        let saved_def =
            setting_of_with_codex_default(&custom_def, false, Some("gpt-6-luna")).unwrap();
        assert_eq!(saved_def.default_model, "gpt-6.3-astra");
        let mut map = std::collections::BTreeMap::new();
        map.insert("codex".into(), saved_def);
        let reloaded = load_providers_with(&map, &live, Some("gpt-6-luna"));
        let codex3 = reloaded
            .iter()
            .find(|i| i.cfg.provider == Provider::Codex)
            .unwrap();
        assert_eq!(codex3.cfg.default_model, "gpt-6.3-astra");

        // Missing codex CLI invalidates cache and returns NotInstalled / None.
        let missing = check_provider(
            &ProviderConfig {
                command: "definitely-not-a-real-codex-xyz".into(),
                ..ProviderConfig::defaults(Provider::Codex)
            },
            true,
        );
        assert_eq!(missing.login, LoginState::NotInstalled);
        assert!(missing.live_models.is_none());
    }
}
