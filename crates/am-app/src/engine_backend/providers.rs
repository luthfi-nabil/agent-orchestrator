//! Provider checks and settings mapping (moved out of `engine_backend.rs`, M9-F01).

use super::*;

// ---- provider checks (the work is done by `am_engine::provider_login`, M7-B02) ----------------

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
            am_engine::opencode_models::invalidate(&cfg.command);
            None
        } else {
            am_engine::opencode_models::get_or_fetch(&cfg.command, force_models)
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
                y("-c"),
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

pub(super) fn base_info(cfg: ProviderConfig) -> ProviderInfo {
    let p = cfg.provider;
    let (adapter, brief_how, caps) = provider_facts(p);
    let models = am_engine::opencode_models::effective_models(p.id(), &cfg.command, &cfg.models);
    ProviderInfo {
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
    }
}

/// Provider rows from the engine's settings (`app.json` key `providers`). An empty field means
/// "use the built-in", so the default stays.
pub(super) fn load_providers(
    saved: &std::collections::BTreeMap<String, am_engine::ProviderSetting>,
) -> Vec<ProviderInfo> {
    Provider::ALL
        .into_iter()
        .map(|p| {
            let mut cfg = ProviderConfig::defaults(p);
            if let Some(o) = saved.get(p.id()) {
                let set = |v: &str, d: &mut String| {
                    if !v.trim().is_empty() {
                        *d = v.to_string();
                    }
                };
                set(&o.command, &mut cfg.command);
                set(&o.skip_flag, &mut cfg.skip_flag);
                set(&o.default_model, &mut cfg.default_model);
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
                set(&o.skills_dir, &mut cfg.skills_dir);
                cfg.cli_env = o.cli_env.clone();
                if !o.skip_env.is_empty() {
                    cfg.skip_env = o.skip_env.clone();
                }
            }
            base_info(cfg)
        })
        .collect()
}

/// What the engine stores for one provider: only values that differ from the built-in.
pub(super) fn setting_of(
    cfg: &ProviderConfig,
    keep_api_keys: bool,
) -> Option<am_engine::ProviderSetting> {
    let d = ProviderConfig::defaults(cfg.provider);
    let diff = |a: &str, b: &str| if a == b { String::new() } else { a.to_string() };
    let s = am_engine::ProviderSetting {
        command: diff(&cfg.command, &d.command),
        skip_flag: diff(&cfg.skip_flag, &d.skip_flag),
        default_model: diff(&cfg.default_model, &d.default_model),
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
