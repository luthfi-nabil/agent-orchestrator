//! Provider registry (M2-B09, F15.1, F15.2): one adapter per provider behind the [`Provider`]
//! trait, with a capability record. Launch command, permission flag and default model are
//! settings and can be edited per provider.
//!
//! Adapters: `claude` (hooks), `antigravity` (`agy`), `gemini`, `opencode`, `opencode-go`,
//! `codex`, `cursor` (`cursor-agent`) and `custom` (generic). Facts per provider:
//! `docs/spike-providers.md`. `codex` and `cursor` are written from documentation only (`verified: false`).

use crate::provider::{
    base_env, effective_model_value, env_to_remove, expand_model_template, merge_provider_env,
    resolve_program, split_command, BriefAtLaunch, Capabilities, ClaudeProvider, GenericProvider,
    LaunchCtx, LaunchSpec, MidTurnInput, Provider, ProviderError, TokenSource,
};
use crate::provider_login::{check_spec, LoginSpec, LoginState, Runner};
use crate::provider_screen::canonical;
use am_core::registry::PermissionMode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// User-editable values for one provider (`app.json` / settings). Empty means "use the built-in".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderSetting {
    /// Launch command (may carry flags), for example `agy` or `"C:\tools\agy.exe" --effort high`.
    pub command: String,
    /// Replaces the built-in permission-skip flag(s), for example `--yolo`.
    pub skip_flag: String,
    /// Model used when an agent names none.
    pub default_model: String,
    /// The models the pickers offer. Empty = the built-in list of `am_core::models`; a list the
    /// user edits replaces it (a model the CLI gets later can be added here).
    pub models: Vec<String>,
    /// Opt out of removing API keys from this provider's environment (F15.5).
    pub allow_api_keys: bool,
    /// Extra launch arguments, added after the command.
    pub extra_args: String,
    /// Command that signs the CLI in (shown in a terminal by the Providers screen).
    pub login_command: String,
    /// `join` or `interrupt`: how a Steer is typed into a busy agent. Empty = built-in.
    pub mid_turn_input: String,
    /// Keys sent a second after Enter on a `join`: `alt+m`, `esc`, or the literal text. Empty = built-in.
    pub mid_turn_send_key: String,
    /// Folder for skills inside the agent folder (for example `.agents/skills`). Empty = the
    /// built-in answer of `am_core::skills::plan_for`. Editable on the Providers screen.
    pub skills_dir: String,
    /// Programmable model argument template using `$models` (or `$model`), e.g. `mini --model $models`.
    /// Empty = use the provider's built-in default (`Spec.model_args` or `Spec.model_flag`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model_args: String,
    /// Environment variables always applied to `LaunchSpec.env` for this provider (`KEY -> VALUE`).
    /// Filtered by Feature 13 (`allow_api_keys` guardrail) and harness reserved vars.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cli_env: BTreeMap<String, String>,
    /// Environment variables applied ONLY when `PermissionMode::Bypass` (skip permissions) is active.
    /// Empty = use the provider's built-in `Spec.skip_env`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skip_env: BTreeMap<String, String>,
    /// Key sent once to cancel a running turn (`esc`, `ctrl+c`, `alt+k`, `none`). Empty = built-in
    /// default (M23a).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cancel_key: String,
}

/// True when a key setting explicitly disables a key (`none` or `off`).
pub fn is_disabled_key_spec(s: &str) -> bool {
    let l = s.trim().to_ascii_lowercase();
    l == "none" || l == "off"
}

/// Bytes of a key setting: `esc` is `0x1b`, `ctrl+<a..z>` is `0x01..0x1a`, `alt+<k>` is ESC then
/// `<k>`, `none`/`off`/empty is empty, anything else is literal UTF-8 bytes.
pub fn parse_key_spec(s: &str) -> Vec<u8> {
    let t = s.trim();
    let l = t.to_ascii_lowercase();
    if l.is_empty() || l == "none" || l == "off" {
        return Vec::new();
    }
    if l == "esc" || l == "escape" {
        return vec![0x1b];
    }
    if l == "esc+esc" {
        return vec![0x1b, 0x1b];
    }
    if let Some(c) = l.strip_prefix("ctrl+") {
        let bytes = c.as_bytes();
        if bytes.len() == 1 && bytes[0].is_ascii_lowercase() {
            return vec![bytes[0] - b'a' + 1];
        }
        return Vec::new();
    }
    if let Some(c) = l.strip_prefix("alt+") {
        let mut v = vec![0x1b];
        v.extend_from_slice(c.as_bytes());
        return v;
    }
    t.as_bytes().to_vec()
}

/// Human-readable representation of key bytes (`esc`, `ctrl+<a..z>`, `alt+<k>`, or literal).
pub fn key_spec_text(b: &[u8]) -> String {
    match b {
        [] => String::new(),
        [0x1b] => "esc".into(),
        [0x1b, 0x1b] => "esc+esc".into(),
        [byte] if (0x01..=0x1a).contains(byte) => {
            format!("ctrl+{}", (b'a' + byte - 1) as char)
        }
        [0x1b, rest @ ..] => format!("alt+{}", String::from_utf8_lossy(rest)),
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

pub(crate) fn resolve_cancel_key(override_key: &str, builtin: &[u8]) -> Vec<u8> {
    if override_key.trim().is_empty() {
        builtin.to_vec()
    } else if is_disabled_key_spec(override_key) {
        Vec::new()
    } else {
        parse_key_spec(override_key)
    }
}

pub(crate) fn resolve_cancel_supported(
    override_key: &str,
    builtin: &[u8],
    builtin_verified: bool,
) -> bool {
    if override_key.trim().is_empty() {
        builtin_verified && !builtin.is_empty()
    } else if is_disabled_key_spec(override_key) {
        false
    } else {
        !parse_key_spec(override_key).is_empty()
    }
}

/// Bytes of a send-key setting: `alt+m` is ESC then `m`, `esc` is ESC, anything else is literal.
pub fn parse_send_key(s: &str) -> Vec<u8> {
    parse_key_spec(s)
}

fn send_key_text(b: &[u8]) -> String {
    key_spec_text(b)
}

/// What the Providers screen shows for one provider.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub name: &'static str,
    pub command: String,
    pub skip_flag: String,
    pub default_model: String,
    /// The models the pickers offer: the user's own list, else the built-in one.
    pub models: Vec<String>,
    pub allow_api_keys: bool,
    pub capabilities: Capabilities,
    /// `join` or `interrupt` (built-in or the user's setting).
    pub mid_turn_input: String,
    pub mid_turn_send_key: String,
    /// Skills folder, support and the note of the check (milestone 9).
    pub skills: am_core::skills::SkillsPlan,
    /// Effective model argument template (`st.model_args` if non-empty, else `Spec.model_args`).
    pub model_args: String,
    /// Configured `KEY -> VALUE` environment overrides always applied to `LaunchSpec.env`.
    pub cli_env: BTreeMap<String, String>,
    /// Effective `KEY -> VALUE` environment variables applied only when `PermissionMode::Bypass` is active.
    pub skip_env: BTreeMap<String, String>,
    /// Effective cancel key (`esc`, `ctrl+c`, `alt+k`, `none`, or empty when unconfigured, M23a).
    #[serde(default)]
    pub cancel_key: String,
    /// True when the effective cancel key is verified by `M23a-S01` or built-in spike.
    #[serde(default)]
    pub cancel_verified: bool,
    /// True when Cancel is enabled for this provider (verified built-in or user-set key).
    #[serde(default)]
    pub cancel_enabled: bool,
    /// True when the provider supports explicit resume by per-agent session/conversation ID
    /// (verified in `docs/spike-resume.md`, M23b-S01 / M23b-B03).
    #[serde(default)]
    pub resume_by_id: bool,
}

/// Static facts of a built-in provider.
struct Spec {
    name: &'static str,
    command: &'static str,
    model_flag: Option<&'static str>,
    /// Programmable model argument template (`$models` / `$model`). Empty = use `model_flag`.
    model_args: &'static str,
    /// Arguments for `PermissionMode::Bypass`.
    skip: &'static [&'static str],
    /// Environment variables applied ONLY when `PermissionMode::Bypass` is active.
    skip_env: &'static [(&'static str, &'static str)],
    /// Arguments for `PermissionMode::AcceptEdits`.
    accept_edits: &'static [&'static str],
    /// Always passed (for example `--skip-trust`).
    extra: &'static [&'static str],
    add_dir_flag: Option<&'static str>,
    brief: BriefAtLaunch,
    /// Arguments that continue the last session.
    resume: &'static [&'static str],
    /// `resume` is a subcommand and goes right after the command (codex).
    resume_first: bool,
    tokens: TokenSource,
    login: LoginSpec,
    bracketed_paste: bool,
    verified: bool,
    /// How a Steer is typed into a busy agent (probed per provider, `docs/spike-steer.md`).
    mid_turn: MidTurnInput,
    /// Bytes sent about a second after Enter on a `join` (Antigravity: Alt+M).
    send_key: &'static [u8],
    /// Built-in cancel key bytes (M23a).
    cancel_key: &'static [u8],
    /// True when the built-in cancel key is verified on a real CLI.
    cancel_verified: bool,
    /// True when `Ctrl+U` (`clear_input_keys`) was verified on the real CLI (M23a-S01, OQ3).
    clear_input_verified: bool,
}

static SPECS: [Spec; 6] = [
    Spec {
        name: "antigravity",
        command: "agy",
        model_flag: Some("--model"),
        model_args: "",
        skip: &["--dangerously-skip-permissions"],
        skip_env: &[],
        accept_edits: &["--mode", "accept-edits"],
        extra: &[],
        add_dir_flag: Some("--add-dir"),
        // `-i`, never `-p`/`--print`/`--prompt` (those are print mode and end the process).
        brief: BriefAtLaunch::Flag("-i"),
        resume: &["-c"],
        resume_first: false,
        tokens: TokenSource::None,
        login: LoginSpec::ExitZero(&["models"]),
        bracketed_paste: false,
        verified: true,
        mid_turn: MidTurnInput::Join,
        send_key: b"\x1bm",
        cancel_key: b"\x1b",
        cancel_verified: true,
        clear_input_verified: true,
    },
    Spec {
        name: "gemini",
        command: "gemini",
        model_flag: Some("-m"),
        model_args: "",
        skip: &["--approval-mode", "yolo"],
        skip_env: &[],
        accept_edits: &["--approval-mode", "auto_edit"],
        extra: &["--skip-trust"],
        add_dir_flag: Some("--include-directories"),
        brief: BriefAtLaunch::Flag("-i"),
        resume: &["-r", "latest"],
        resume_first: false,
        tokens: TokenSource::None,
        login: LoginSpec::HomeFile(".gemini/oauth_creds.json"),
        bracketed_paste: false,
        verified: false,
        mid_turn: MidTurnInput::Interrupt,
        send_key: b"",
        cancel_key: b"\x1b",
        cancel_verified: false,
        clear_input_verified: false,
    },
    Spec {
        name: "opencode",
        command: "opencode",
        // Top-level `opencode` has no `--model`; `opencode mini --model <provider/model>` takes it.
        model_flag: None,
        model_args: "mini --model $models",
        skip: &[],
        skip_env: &[("OPENCODE_CONFIG_CONTENT", r#"{"permission":"allow"}"#)],
        accept_edits: &[],
        extra: &[],
        add_dir_flag: None,
        brief: BriefAtLaunch::Flag("--prompt"),
        resume: &["-c"],
        resume_first: false,
        tokens: TokenSource::Screen,
        login: LoginSpec::ExitZero(&["models"]),
        bracketed_paste: false,
        verified: true,
        // Probed 2026-11-15 (v2.1.3, docs/spike-steer.md): typed text is held and joins the turn.
        mid_turn: MidTurnInput::Join,
        send_key: b"",
        cancel_key: b"\x1b\x1b",
        cancel_verified: true,
        clear_input_verified: true,
    },
    Spec {
        name: "opencode-go",
        command: "opencode",
        model_flag: None,
        model_args: "mini --model $models",
        skip: &[],
        skip_env: &[("OPENCODE_CONFIG_CONTENT", r#"{"permission":"allow"}"#)],
        accept_edits: &[],
        extra: &[],
        add_dir_flag: None,
        brief: BriefAtLaunch::Flag("--prompt"),
        resume: &["-c"],
        resume_first: false,
        tokens: TokenSource::Screen,
        login: LoginSpec::ExitZero(&["models"]),
        bracketed_paste: false,
        verified: true,
        mid_turn: MidTurnInput::Join,
        send_key: b"",
        cancel_key: b"\x1b\x1b",
        cancel_verified: true,
        clear_input_verified: true,
    },
    // codex and cursor: from documentation only, not installed here (unverified).
    Spec {
        name: "codex",
        command: "codex",
        model_flag: Some("--model"),
        model_args: "",
        skip: &["--dangerously-bypass-approvals-and-sandbox"],
        skip_env: &[],
        accept_edits: &["--full-auto"],
        extra: &[],
        add_dir_flag: Some("--add-dir"),
        brief: BriefAtLaunch::Positional,
        resume: &["resume", "--last"],
        resume_first: true,
        tokens: TokenSource::None,
        login: LoginSpec::ExitZero(&["login", "status"]),
        bracketed_paste: true,
        verified: false,
        mid_turn: MidTurnInput::Interrupt,
        send_key: b"",
        cancel_key: b"\x1b",
        cancel_verified: true,
        clear_input_verified: false,
    },
    Spec {
        name: "cursor",
        command: "cursor-agent",
        model_flag: Some("--model"),
        model_args: "",
        skip: &["--force"],
        skip_env: &[],
        accept_edits: &[],
        extra: &[],
        add_dir_flag: None,
        brief: BriefAtLaunch::Positional,
        resume: &["--resume"],
        resume_first: false,
        tokens: TokenSource::None,
        login: LoginSpec::OutputContains(&["status"], "logged in"),
        bracketed_paste: true,
        verified: false,
        mid_turn: MidTurnInput::Interrupt,
        send_key: b"",
        cancel_key: b"\x03",
        cancel_verified: false,
        clear_input_verified: false,
    },
];

fn spec_for(name: &str) -> Option<&'static Spec> {
    let key = canonical(name);
    SPECS.iter().find(|s| s.name == key)
}

/// Names of every provider the registry knows, in the order of the provider picker.
pub const PROVIDER_NAMES: [&str; 8] = [
    "claude",
    "antigravity",
    "gemini",
    "opencode",
    "opencode-go",
    "codex",
    "cursor",
    "custom",
];

/// Data-driven adapter for providers that share one launch shape.
pub struct AdapterProvider {
    spec: &'static Spec,
    setting: ProviderSetting,
}

impl AdapterProvider {
    fn command_word(&self, ctx: &LaunchCtx) -> String {
        ctx.command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .or_else(|| Some(self.setting.command.clone()).filter(|c| !c.trim().is_empty()))
            .unwrap_or_else(|| self.spec.command.to_owned())
    }

    fn build(&self, ctx: &LaunchCtx, brief: Option<&str>) -> Result<LaunchSpec, ProviderError> {
        let s = self.spec;
        let mut parts = split_command(&self.command_word(ctx));
        if parts.is_empty() {
            return Err(ProviderError::Other("empty launch command".into()));
        }
        let (program, mut args) = resolve_program(&parts.remove(0))?;
        args.extend(parts);
        let raw_model = if ctx.agent.model.trim().is_empty() {
            self.setting.default_model.trim().to_owned()
        } else {
            ctx.agent.model.trim().to_owned()
        };
        // Antigravity takes ids only; a label from its screen, or an unknown model, would be
        // dropped by the CLI with a default model in its place (spike-models.md).
        let model = if s.name == "antigravity" {
            am_core::models::validate_model(s.name, &raw_model, &self.setting.models)
                .unwrap_or(raw_model)
        } else {
            raw_model
        };
        let model_opt = effective_model_value(&model);
        let (extra_toks, extra_sub) = expand_model_template(&self.setting.extra_args, model_opt);
        let model_args_tpl = if !self.setting.model_args.trim().is_empty() {
            self.setting.model_args.as_str()
        } else if extra_sub {
            ""
        } else {
            s.model_args
        };
        let (model_toks, model_sub) = expand_model_template(model_args_tpl, model_opt);

        if model_args_tpl.trim().is_empty() {
            args.extend(extra_toks);
            if ctx.resume && s.resume_first {
                args.extend(s.resume.iter().map(|a| (*a).to_owned()));
            }
            args.extend(s.extra.iter().map(|a| (*a).to_owned()));
            if !extra_sub {
                if let (Some(flag), Some(m)) = (s.model_flag, model_opt) {
                    args.push(flag.to_owned());
                    args.push(m.to_owned());
                }
            }
        } else {
            if ctx.resume && s.resume_first {
                args.extend(s.resume.iter().map(|a| (*a).to_owned()));
            }
            args.extend(model_toks);
            args.extend(extra_toks);
            args.extend(s.extra.iter().map(|a| (*a).to_owned()));
            if !model_sub && !extra_sub {
                if let (Some(flag), Some(m)) = (s.model_flag, model_opt) {
                    args.push(flag.to_owned());
                    args.push(m.to_owned());
                }
            }
        }
        if s.name == "antigravity" {
            // The CLI log names the model it really runs (model_detect.rs).
            args.push("--log-file".to_owned());
            args.push(crate::provider::plain_arg(
                &crate::model_detect::agy_log_path(ctx.layout.agent(&ctx.agent.id).dir()),
            ));
        }
        match ctx.agent.permission_mode {
            PermissionMode::Ask => {}
            PermissionMode::AcceptEdits => {
                args.extend(s.accept_edits.iter().map(|a| (*a).to_owned()))
            }
            PermissionMode::Bypass => {
                if self.setting.skip_flag.trim().is_empty() {
                    args.extend(s.skip.iter().map(|a| (*a).to_owned()));
                } else {
                    args.extend(split_command(&self.setting.skip_flag));
                }
            }
        }
        if let Some(flag) = s.add_dir_flag {
            let dir = crate::provider::plain_arg(ctx.layout.agent(&ctx.agent.id).dir());
            let floor = crate::provider::plain_arg(&ctx.layout.floor());
            if flag == "--include-directories" {
                // Gemini: one comma-separated value.
                args.push(flag.to_owned());
                args.push(format!("{dir},{floor}"));
            } else {
                for d in [dir, floor] {
                    args.push(flag.to_owned());
                    args.push(d);
                }
            }
        }
        if ctx.resume && !s.resume_first {
            args.extend(s.resume.iter().map(|a| (*a).to_owned()));
        }
        // The start brief goes in last, and never when resuming an old conversation.
        if let (false, Some(text)) = (ctx.resume, brief) {
            match s.brief {
                BriefAtLaunch::No => {}
                BriefAtLaunch::Flag(f) => {
                    args.push(f.to_owned());
                    args.push(text.to_owned());
                }
                BriefAtLaunch::Positional => args.push(text.to_owned()),
            }
        }
        let mut env = base_env(ctx);
        let allow_keys = self.setting.allow_api_keys || ctx.agent.allow_api_keys;
        let skip_pairs: Vec<(&str, &str)> = if ctx.agent.permission_mode == PermissionMode::Bypass {
            if self.setting.skip_env.is_empty() {
                s.skip_env.to_vec()
            } else {
                self.setting
                    .skip_env
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect()
            }
        } else {
            Vec::new()
        };
        merge_provider_env(&mut env, &skip_pairs, &self.setting.cli_env, allow_keys);
        Ok(LaunchSpec {
            program,
            args,
            env,
            env_remove: env_to_remove(self.setting.allow_api_keys),
        })
    }
}

/// The `custom` provider with the Steer and launch settings the user saved on the Providers screen
/// (`midTurnInput`, `midTurnSendKey`, `modelArgs`, `extraArgs`, `skipFlag`, `cliEnv`, `skipEnv`,
/// `allowApiKeys`). When all new fields are empty/default, launch delegates identically to
/// [`GenericProvider`].
struct CustomProvider {
    base: GenericProvider,
    setting: ProviderSetting,
}

impl Provider for CustomProvider {
    fn name(&self) -> &str {
        self.base.name()
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        let s = &self.setting;
        if s.model_args.trim().is_empty()
            && s.extra_args.trim().is_empty()
            && s.skip_flag.trim().is_empty()
            && s.cli_env.is_empty()
            && s.skip_env.is_empty()
            && !s.allow_api_keys
            && s.command.trim().is_empty()
            && s.default_model.trim().is_empty()
        {
            return self.base.launch(ctx);
        }
        let cmd = ctx
            .command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .or_else(|| Some(s.command.clone()).filter(|c| !c.trim().is_empty()))
            .unwrap_or_else(|| self.base.name.clone());
        let mut parts = split_command(&cmd);
        if parts.is_empty() {
            return Err(ProviderError::Other("empty launch command".into()));
        }
        let (program, mut args) = resolve_program(&parts.remove(0))?;
        args.extend(parts);
        let raw_model = if ctx.agent.model.trim().is_empty() {
            s.default_model.trim()
        } else {
            ctx.agent.model.trim()
        };
        let model_opt = effective_model_value(raw_model);
        let (extra_toks, _) = expand_model_template(&s.extra_args, model_opt);
        if !s.model_args.trim().is_empty() {
            let (model_toks, _) = expand_model_template(&s.model_args, model_opt);
            args.extend(model_toks);
        }
        args.extend(extra_toks);
        if ctx.agent.permission_mode == PermissionMode::Bypass && !s.skip_flag.trim().is_empty() {
            args.extend(split_command(&s.skip_flag));
        }
        let mut env = base_env(ctx);
        let allow_keys = s.allow_api_keys || ctx.agent.allow_api_keys;
        let skip_pairs: Vec<(&str, &str)> = if ctx.agent.permission_mode == PermissionMode::Bypass {
            s.skip_env
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect()
        } else {
            Vec::new()
        };
        merge_provider_env(&mut env, &skip_pairs, &s.cli_env, allow_keys);
        Ok(LaunchSpec {
            program,
            args,
            env,
            env_remove: env_to_remove(s.allow_api_keys),
        })
    }
    fn uses_telemetry(&self) -> bool {
        self.base.uses_telemetry()
    }
    fn parse_telemetry(&self, line: &str) -> Option<crate::provider::Telemetry> {
        self.base.parse_telemetry(line)
    }
    fn clear_text(&self) -> Option<&'static str> {
        self.base.clear_text()
    }
    fn mid_turn_input(&self) -> MidTurnInput {
        match self
            .setting
            .mid_turn_input
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "join" => MidTurnInput::Join,
            _ => MidTurnInput::Interrupt,
        }
    }
    fn mid_turn_send_key(&self) -> Vec<u8> {
        if self.setting.mid_turn_send_key.trim().is_empty() {
            vec![]
        } else {
            parse_send_key(&self.setting.mid_turn_send_key)
        }
    }
    fn cancel_key(&self) -> Vec<u8> {
        resolve_cancel_key(&self.setting.cancel_key, b"")
    }
    fn cancel_supported(&self) -> bool {
        resolve_cancel_supported(&self.setting.cancel_key, b"", false)
    }
}

impl Provider for AdapterProvider {
    fn name(&self) -> &str {
        self.spec.name
    }

    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        self.build(ctx, None)
    }

    fn launch_with_brief(
        &self,
        ctx: &LaunchCtx,
        brief: Option<&str>,
    ) -> Result<LaunchSpec, ProviderError> {
        self.build(ctx, brief)
    }

    fn uses_telemetry(&self) -> bool {
        false
    }

    fn parse_telemetry(&self, _line: &str) -> Option<crate::provider::Telemetry> {
        None
    }

    fn clear_text(&self) -> Option<&'static str> {
        // No verified in-session clear for these CLIs: the process is restarted instead.
        None
    }

    fn mid_turn_input(&self) -> MidTurnInput {
        match self
            .setting
            .mid_turn_input
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "join" => MidTurnInput::Join,
            "interrupt" => MidTurnInput::Interrupt,
            _ => self.spec.mid_turn,
        }
    }

    fn mid_turn_send_key(&self) -> Vec<u8> {
        if self.setting.mid_turn_send_key.trim().is_empty() {
            self.spec.send_key.to_vec()
        } else {
            parse_send_key(&self.setting.mid_turn_send_key)
        }
    }

    fn cancel_key(&self) -> Vec<u8> {
        resolve_cancel_key(&self.setting.cancel_key, self.spec.cancel_key)
    }

    fn cancel_supported(&self) -> bool {
        resolve_cancel_supported(
            &self.setting.cancel_key,
            self.spec.cancel_key,
            self.spec.cancel_verified,
        )
    }

    fn clear_input_verified(&self) -> bool {
        self.spec.clear_input_verified
    }

    /// Explicit per-agent session-ID resume status (M23b-S01 / M23b-B03):
    /// `antigravity` (`--conversation <uuid>`) and `opencode`/`opencode-go` (`-s <ses_id>`)
    /// currently still launch with `-c` in `SPECS`; they stay `false` here until explicit ID
    /// capture and launch are wired in M23c or a follow-up. `codex` has no safe interactive
    /// session-ID capture in shared folders, `gemini` is login-blocked, and `cursor` is not
    /// installed, so all adapter providers return `false` for now.
    fn supports_session_resume(&self) -> bool {
        false
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            brief_at_launch: self.spec.brief,
            bracketed_paste: self.spec.bracketed_paste,
            hooks: false,
            tokens: self.spec.tokens,
            resume: !self.spec.resume.is_empty(),
            resume_by_id: self.supports_session_resume(),
            login_check: !matches!(self.spec.login, LoginSpec::None),
            screen_detection: true,
            verified: self.spec.verified,
        }
    }

    fn check_login(&self, command: &str, runner: &dyn Runner) -> LoginState {
        let cmd = if command.trim().is_empty() {
            if self.setting.command.trim().is_empty() {
                self.spec.command
            } else {
                self.setting.command.as_str()
            }
        } else {
            command
        };
        check_spec(self.spec.login, cmd, runner)
    }
}

/// Resolves a provider name to its adapter, applying the user's settings.
#[derive(Debug, Clone, Default)]
pub struct ProviderRegistry {
    settings: BTreeMap<String, ProviderSetting>,
}

impl ProviderRegistry {
    pub fn new(settings: BTreeMap<String, ProviderSetting>) -> Self {
        let mut folded = BTreeMap::new();
        for (k, v) in settings {
            folded.insert(canonical(&k), v);
        }
        Self { settings: folded }
    }

    fn setting(&self, name: &str) -> ProviderSetting {
        self.settings
            .get(&canonical(name))
            .cloned()
            .unwrap_or_default()
    }

    /// True if the provider-level `allow_api_keys` opt-out is enabled (Feature 13).
    pub fn allows_api_keys(&self, name: &str) -> bool {
        self.setting(name).allow_api_keys
    }

    /// The adapter for a provider name or alias (`agy`, `cursor-agent`). Unknown names get the
    /// generic adapter, which uses the name as the command.
    pub fn get(&self, name: &str) -> Arc<dyn Provider> {
        let key = canonical(name);
        if key == "claude" {
            let st = self.setting(&key);
            return Arc::new(ClaudeProvider {
                skip_flag: st.skip_flag,
                model_args: st.model_args,
                extra_args: st.extra_args,
                cli_env: st.cli_env,
                skip_env: st.skip_env,
                allow_api_keys: st.allow_api_keys,
                cancel_key: st.cancel_key,
            });
        }
        match spec_for(&key) {
            Some(spec) => Arc::new(AdapterProvider {
                spec,
                setting: self.setting(&key),
            }),
            None => {
                let base = GenericProvider {
                    name: if key.is_empty() {
                        "custom".into()
                    } else {
                        key.clone()
                    },
                };
                let st = self.setting(&key);
                if st.mid_turn_input.trim().is_empty()
                    && st.mid_turn_send_key.trim().is_empty()
                    && st.cancel_key.trim().is_empty()
                    && st.model_args.trim().is_empty()
                    && st.extra_args.trim().is_empty()
                    && st.skip_flag.trim().is_empty()
                    && st.cli_env.is_empty()
                    && st.skip_env.is_empty()
                    && !st.allow_api_keys
                    && st.command.trim().is_empty()
                    && st.default_model.trim().is_empty()
                {
                    Arc::new(base)
                } else {
                    Arc::new(CustomProvider { base, setting: st })
                }
            }
        }
    }

    /// Where this provider reads skills and whether that was checked (milestone 9).
    pub fn skills_plan(&self, provider: &str) -> am_core::skills::SkillsPlan {
        let key = canonical(provider);
        am_core::skills::plan_for(&key, &self.setting(&key).skills_dir)
    }

    /// Rows for the Providers screen, in picker order.
    pub fn infos(&self) -> Vec<ProviderInfo> {
        self.infos_with(None)
    }

    pub(crate) fn infos_with(
        &self,
        cache: Option<&crate::opencode_models::OpenCodeModelCache>,
    ) -> Vec<ProviderInfo> {
        let now = std::time::Instant::now();
        PROVIDER_NAMES
            .iter()
            .map(|n| {
                let st = self.setting(n);
                let spec = spec_for(n);
                let (command, skip) = match (n, spec) {
                    (&"claude", _) => (
                        "claude".to_owned(),
                        crate::provider::CLAUDE_SKIP_FLAG.to_owned(),
                    ),
                    (_, Some(s)) => (s.command.to_owned(), s.skip.join(" ")),
                    _ => (String::new(), String::new()),
                };
                let effective_cmd = if st.command.trim().is_empty() {
                    command.as_str()
                } else {
                    st.command.as_str()
                };
                let models = match cache {
                    Some(c) => c.effective_models(n, effective_cmd, &st.models, now),
                    None => crate::opencode_models::effective_models(n, effective_cmd, &st.models),
                };
                let model_args = if !st.model_args.trim().is_empty() {
                    st.model_args.clone()
                } else {
                    spec.map(|s| s.model_args).unwrap_or("").to_owned()
                };
                let skip_env = if !st.skip_env.is_empty() {
                    st.skip_env.clone()
                } else if let Some(s) = spec {
                    s.skip_env
                        .iter()
                        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                        .collect()
                } else {
                    BTreeMap::new()
                };
                let prov = self.get(n);
                let (builtin_cancel, builtin_verified): (&[u8], bool) = match (n, spec) {
                    (&"claude", _) => (b"\x1b", true),
                    (_, Some(s)) => (s.cancel_key, s.cancel_verified),
                    _ => (b"", false),
                };
                let cancel_key = if is_disabled_key_spec(&st.cancel_key) {
                    "none".to_owned()
                } else {
                    key_spec_text(&prov.cancel_key())
                };
                let cancel_verified = builtin_verified
                    && (st.cancel_key.trim().is_empty()
                        || (!is_disabled_key_spec(&st.cancel_key)
                            && parse_key_spec(&st.cancel_key) == builtin_cancel));
                let cancel_enabled = prov.cancel_supported();
                let resume_by_id = prov.supports_session_resume();
                ProviderInfo {
                    name: n,
                    command: effective_cmd.to_owned(),
                    skip_flag: if st.skip_flag.trim().is_empty() {
                        skip
                    } else {
                        st.skip_flag.clone()
                    },
                    default_model: st.default_model.clone(),
                    models,
                    allow_api_keys: st.allow_api_keys,
                    capabilities: prov.capabilities(),
                    mid_turn_input: match prov.mid_turn_input() {
                        MidTurnInput::Join => "join".into(),
                        MidTurnInput::Interrupt => "interrupt".into(),
                    },
                    mid_turn_send_key: send_key_text(&prov.mid_turn_send_key()),
                    skills: self.skills_plan(n),
                    model_args,
                    cli_env: st.cli_env.clone(),
                    skip_env,
                    cancel_key,
                    cancel_verified,
                    cancel_enabled,
                    resume_by_id,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider_login::RunOutput;
    use am_core::registry::AgentRecord;
    use am_core::FloorLayout;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    fn rec(provider: &str, model: &str, mode: PermissionMode) -> AgentRecord {
        AgentRecord {
            id: "bob".into(),
            name: "Bob".into(),
            cwd: PathBuf::from("."),
            provider: provider.into(),
            model: model.into(),
            role: "r".into(),
            goal: "g".into(),
            archived: false,
            is_temp: false,
            permission_mode: mode,
            parent: None,
            branch: None,
            token_cap: None,
            command: None,
            allow_api_keys: false,
            skip_permissions: None,
            duty: String::new(),
            created_at: String::new(),
            ..Default::default()
        }
    }

    // `cmd.exe`/`sh` stand in for the real CLI so `which` finds a program everywhere.
    fn shell() -> &'static str {
        if cfg!(windows) {
            "cmd.exe"
        } else {
            "sh"
        }
    }

    fn launch(
        reg: &ProviderRegistry,
        provider: &str,
        model: &str,
        mode: PermissionMode,
        resume: bool,
        brief: Option<&str>,
    ) -> LaunchSpec {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("am-reg-launch-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let layout = FloorLayout::new(&base);
        let a = rec(provider, model, mode);
        let ctx = LaunchCtx {
            layout: &layout,
            agent: &a,
            resume,
            command: Some(shell().into()),
            hook_exe: Path::new("x"),
            session_id: None,
        };
        let spec = reg.get(provider).launch_with_brief(&ctx, brief).unwrap();
        let _ = std::fs::remove_dir_all(&base);
        spec
    }

    fn reg() -> ProviderRegistry {
        ProviderRegistry::default()
    }

    #[test]
    fn aliases_and_unknown_names() {
        let r = reg();
        assert_eq!(r.get("agy").name(), "antigravity");
        assert_eq!(r.get("cursor-agent").name(), "cursor");
        assert_eq!(r.get("Claude").name(), "claude");
        assert_eq!(r.get("my-tool").name(), "my-tool");
        for n in PROVIDER_NAMES {
            assert_eq!(r.get(n).name(), if n == "custom" { "custom" } else { n });
        }
    }

    #[test]
    fn agy_takes_the_brief_with_dash_i_never_print_mode() {
        let s = launch(
            &reg(),
            "antigravity",
            "claude-opus-5-5-medium",
            PermissionMode::Bypass,
            false,
            Some("Receipt BR-1 do it"),
        );
        let a = s.args.join(" ");
        assert!(a.contains("--model claude-opus-5-5-medium"), "{a}");
        assert!(a.contains("--dangerously-skip-permissions"));
        assert!(a.ends_with("-i Receipt BR-1 do it"), "{a}");
        for bad in [" -p ", "--print", "--prompt"] {
            assert!(!a.contains(bad), "{bad} in {a}");
        }
    }

    #[test]
    fn agy_gets_an_id_a_log_file_and_a_model_list() {
        // A label from the screen is turned into the id the CLI takes; an unknown model is left
        // as it is (the CLI then runs its default, and the app says so through model detection).
        let s = launch(
            &reg(),
            "agy",
            "Gemini 4 Argon (Low)",
            PermissionMode::Ask,
            false,
            None,
        );
        let a = s.args.join(" ");
        assert!(a.contains("--model gemini-4-argon-low"), "{a}");
        let s = launch(
            &reg(),
            "agy",
            "Claude Sonnet 4.6 (Thinking)",
            PermissionMode::Ask,
            false,
            None,
        );
        let a = s.args.join(" ");
        assert!(a.contains("--model Claude Sonnet 4.6 (Thinking)"), "{a}");
        // The per-agent CLI log names the real model (model_detect.rs); no verbatim prefix.
        assert!(a.contains("--log-file "), "{a}");
        assert!(a.contains("agy-cli.log"), "{a}");
        assert!(!s.args.iter().any(|x| x.starts_with(r"\\?\")), "{a}");
        // Other providers get no such flag.
        let g = launch(&reg(), "opencode", "", PermissionMode::Ask, false, None);
        assert!(!g.args.join(" ").contains("--log-file"));
        // The model list of the view: built-in, or the user's own.
        let info = reg().infos();
        let agy = info.iter().find(|i| i.name == "antigravity").unwrap();
        assert_eq!(agy.models.len(), 23);
        assert!(agy.models.contains(&"gemini-4-argon-low".to_owned()));
        let mut m = BTreeMap::new();
        m.insert(
            "antigravity".to_owned(),
            ProviderSetting {
                models: vec!["gemini-5-new".into()],
                ..Default::default()
            },
        );
        let info = ProviderRegistry::new(m).infos();
        let agy = info.iter().find(|i| i.name == "antigravity").unwrap();
        assert_eq!(agy.models, vec!["gemini-5-new".to_owned()]);
        let claude = info.iter().find(|i| i.name == "claude").unwrap();
        assert_eq!(claude.models[0], "opus-5.5");

        // OpenCode & OpenCode Go: fall back to provider default, share cached live list split by prefix, keep custom models.
        let cache = crate::opencode_models::OpenCodeModelCache::new();
        let cold = reg().infos_with(Some(&cache));
        assert_eq!(
            cold.iter().find(|i| i.name == "opencode").unwrap().models,
            vec!["provider default".to_owned()]
        );
        assert_eq!(
            cold.iter()
                .find(|i| i.name == "opencode-go")
                .unwrap()
                .models,
            vec!["provider default".to_owned()]
        );
        cache.put(
            "opencode",
            std::time::Instant::now(),
            vec![
                "opencode-go/claude-haiku-5-5".into(),
                "opencode/claude-sonnet-5-5".into(),
                "ollama/llama3.2:1b".into(),
            ],
        );
        let warm = reg().infos_with(Some(&cache));
        assert_eq!(
            warm.iter().find(|i| i.name == "opencode").unwrap().models,
            vec![
                "opencode/claude-sonnet-5-5".to_owned(),
                "ollama/llama3.2:1b".to_owned()
            ]
        );
        assert_eq!(
            warm.iter()
                .find(|i| i.name == "opencode-go")
                .unwrap()
                .models,
            vec!["opencode-go/claude-haiku-5-5".to_owned()]
        );
        let mut oc_custom = BTreeMap::new();
        oc_custom.insert(
            "opencode".to_owned(),
            ProviderSetting {
                models: vec!["user/custom-model".into()],
                ..Default::default()
            },
        );
        let custom_infos = ProviderRegistry::new(oc_custom).infos_with(Some(&cache));
        assert_eq!(
            custom_infos
                .iter()
                .find(|i| i.name == "opencode")
                .unwrap()
                .models,
            vec!["user/custom-model".to_owned()]
        );
    }

    #[test]
    fn ask_mode_has_no_permission_flag_and_resume_drops_the_brief() {
        let s = launch(&reg(), "agy", "", PermissionMode::Ask, true, Some("BR-2 x"));
        let a = s.args.join(" ");
        assert!(!a.contains("dangerously"));
        assert!(a.contains("-c"));
        assert!(
            !a.contains("BR-2"),
            "a resumed conversation must not get a new brief: {a}"
        );
        assert!(!a.contains("--model"));
    }

    #[test]
    fn gemini_skips_trust_and_uses_approval_mode() {
        let s = launch(
            &reg(),
            "gemini",
            "",
            PermissionMode::Bypass,
            false,
            Some("BR-3"),
        );
        let a = s.args.join(" ");
        assert!(a.contains("--skip-trust"));
        assert!(a.contains("--approval-mode yolo"));
        assert!(a.contains("--include-directories"));
        assert!(a.ends_with("-i BR-3"));
        let e = launch(
            &reg(),
            "gemini",
            "",
            PermissionMode::AcceptEdits,
            false,
            None,
        );
        assert!(e.args.join(" ").contains("--approval-mode auto_edit"));
    }

    #[test]
    fn opencode_uses_mini_model_args_prompt_flag_and_skip_env() {
        let s = launch(
            &reg(),
            "opencode",
            "opencode/claude-sonnet-5-5",
            PermissionMode::Bypass,
            false,
            Some("BR-4"),
        );
        assert_eq!(
            s.args,
            vec![
                "mini",
                "--model",
                "opencode/claude-sonnet-5-5",
                "--prompt",
                "BR-4"
            ]
        );
        assert!(!s.args.iter().any(|a| a == "--auto"));
        assert!(s
            .env
            .iter()
            .any(|(k, v)| { k == "OPENCODE_CONFIG_CONTENT" && v == r#"{"permission":"allow"}"# }));
    }

    #[test]
    fn codex_and_cursor_take_a_positional_brief() {
        let c = launch(
            &reg(),
            "codex",
            "gpt-x",
            PermissionMode::Bypass,
            false,
            Some("BR-5"),
        );
        let a = c.args.join(" ");
        assert!(a.contains("--model gpt-x"));
        assert!(a.contains("--dangerously-bypass-approvals-and-sandbox"));
        assert!(a.ends_with("BR-5"));
        // codex resume is a subcommand placed first
        let r = launch(&reg(), "codex", "", PermissionMode::Ask, true, None);
        assert!(r.args.join(" ").contains("resume --last"));
        let cu = launch(
            &reg(),
            "cursor",
            "",
            PermissionMode::Bypass,
            false,
            Some("BR-6"),
        );
        let a = cu.args.join(" ");
        assert!(a.contains("--force") && a.ends_with("BR-6"));
    }

    #[test]
    fn provider_without_launch_brief_ignores_it() {
        let s = launch(
            &reg(),
            "custom",
            "",
            PermissionMode::Ask,
            false,
            Some("BR-7"),
        );
        assert!(!s.args.join(" ").contains("BR-7"));
        assert_eq!(
            reg().get("custom").capabilities().brief_at_launch,
            BriefAtLaunch::No
        );
    }

    #[test]
    fn settings_override_flag_and_default_model() {
        let mut m = BTreeMap::new();
        m.insert(
            "agy".to_owned(),
            ProviderSetting {
                skip_flag: "--mode auto".into(),
                default_model: "gemini-3.8-flash-low".into(),
                ..Default::default()
            },
        );
        let r = ProviderRegistry::new(m);
        let s = launch(&r, "antigravity", "", PermissionMode::Bypass, false, None);
        let a = s.args.join(" ");
        assert!(a.contains("--model gemini-3.8-flash-low"), "{a}");
        assert!(a.contains("--mode auto"));
        assert!(!a.contains("dangerously"));
        let info = r.infos();
        let agy = info.iter().find(|i| i.name == "antigravity").unwrap();
        assert_eq!(agy.skip_flag, "--mode auto");
        assert_eq!(agy.default_model, "gemini-3.8-flash-low");
        assert_eq!(info.len(), 8);
    }

    /// F21.1c: a skipped agent's launch carries the provider's skip flag, a not-skipped one none.
    #[test]
    fn claude_skip_flag_is_dangerously_skip_permissions_and_honours_the_setting() {
        let on = launch(
            &reg(),
            "claude",
            "opus-5.5",
            PermissionMode::Bypass,
            false,
            None,
        );
        let a = on.args.join(" ");
        assert!(a.contains("--dangerously-skip-permissions"), "{a}");
        assert!(!a.contains("bypassPermissions"), "{a}");
        let off = launch(
            &reg(),
            "claude",
            "opus-5.5",
            PermissionMode::Ask,
            false,
            None,
        );
        let a = off.args.join(" ");
        assert!(
            !a.contains("dangerously") && !a.contains("--permission-mode"),
            "{a}"
        );
        // the user's `skipFlag` replaces the built-in one, as on the generic adapters
        let mut m = BTreeMap::new();
        m.insert(
            "claude".to_owned(),
            ProviderSetting {
                skip_flag: "--permission-mode bypassPermissions".into(),
                ..Default::default()
            },
        );
        let r = ProviderRegistry::new(m);
        let s = launch(&r, "claude", "", PermissionMode::Bypass, false, None);
        let a = s.args.join(" ");
        assert!(a.contains("--permission-mode bypassPermissions"), "{a}");
        assert!(!a.contains("dangerously"), "{a}");
        let infos = r.infos();
        let c = infos.iter().find(|i| i.name == "claude").unwrap();
        assert_eq!(c.skip_flag, "--permission-mode bypassPermissions");
        let c = reg()
            .infos()
            .into_iter()
            .find(|i| i.name == "claude")
            .unwrap();
        assert_eq!(c.skip_flag, "--dangerously-skip-permissions");
    }

    #[test]
    fn skip_flags_per_provider_only_when_skipped() {
        for (p, flag) in [
            ("antigravity", "--dangerously-skip-permissions"),
            ("codex", "--dangerously-bypass-approvals-and-sandbox"),
            ("cursor", "--force"),
        ] {
            let on = launch(&reg(), p, "", PermissionMode::Bypass, false, None).args;
            assert!(on.iter().any(|x| x == flag), "{p}: {on:?}");
            let off = launch(&reg(), p, "", PermissionMode::Ask, false, None).args;
            assert!(!off.iter().any(|x| x == flag), "{p}: {off:?}");
        }
    }

    #[test]
    fn api_keys_removed_unless_the_agent_opts_out() {
        let s = launch(&reg(), "gemini", "", PermissionMode::Ask, false, None);
        for k in [
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
        ] {
            assert!(s.env_remove.iter().any(|v| v == k), "{k}");
        }
        let mut m = BTreeMap::new();
        m.insert(
            "gemini".to_owned(),
            ProviderSetting {
                allow_api_keys: true,
                ..Default::default()
            },
        );
        let o = launch(
            &ProviderRegistry::new(m),
            "gemini",
            "",
            PermissionMode::Ask,
            false,
            None,
        );
        assert!(!o.env_remove.iter().any(|v| v == "GEMINI_API_KEY"));
    }

    #[test]
    fn capability_records() {
        let r = reg();
        let agy = r.get("agy").capabilities();
        assert_eq!(agy.brief_at_launch, BriefAtLaunch::Flag("-i"));
        assert!(!agy.hooks && agy.screen_detection && agy.verified);
        assert_eq!(agy.tokens, TokenSource::None);
        assert!(r.get("claude").capabilities().hooks);
        assert!(!r.get("codex").capabilities().verified);
        assert_eq!(r.get("opencode").capabilities().tokens, TokenSource::Screen);
    }

    struct Fake(Option<RunOutput>);
    impl Runner for Fake {
        fn run(&self, c: &str, a: &[&str], _t: Duration) -> Option<RunOutput> {
            assert!(!c.is_empty() && !a.is_empty());
            self.0.clone()
        }
        fn home_file_exists(&self, _rel: &str) -> bool {
            false
        }
    }

    #[test]
    fn login_checks_per_provider() {
        let r = reg();
        let ok = Fake(Some(RunOutput {
            code: 0,
            text: "m1".into(),
        }));
        assert_eq!(r.get("agy").check_login("", &ok), LoginState::LoggedIn);
        assert_eq!(r.get("opencode").check_login("", &ok), LoginState::LoggedIn);
        let out = Fake(Some(RunOutput {
            code: 1,
            text: "please sign in".into(),
        }));
        assert!(r.get("agy").check_login("", &out).blocks_start());
        assert!(r.get("gemini").check_login("", &out).blocks_start()); // no creds file
        assert_eq!(
            r.get("custom").check_login("", &out),
            LoginState::NotRequired
        );
        let cursor_off = Fake(Some(RunOutput {
            code: 0,
            text: "Not logged in".into(),
        }));
        assert!(r.get("cursor").check_login("", &cursor_off).blocks_start());
    }

    #[test]
    fn steer_methods_and_send_key_per_provider() {
        let r = ProviderRegistry::new(BTreeMap::new());
        assert_eq!(r.get("agy").mid_turn_input(), MidTurnInput::Join);
        assert_eq!(r.get("agy").mid_turn_send_key(), b"\x1bm".to_vec());
        assert_eq!(r.get("opencode").mid_turn_input(), MidTurnInput::Join);
        assert!(r.get("opencode").mid_turn_send_key().is_empty());
        assert_eq!(r.get("gemini").mid_turn_input(), MidTurnInput::Interrupt);
        // The user's settings win.
        let mut m = BTreeMap::new();
        m.insert(
            "gemini".to_owned(),
            ProviderSetting {
                mid_turn_input: "join".into(),
                mid_turn_send_key: "alt+x".into(),
                ..Default::default()
            },
        );
        let r = ProviderRegistry::new(m);
        assert_eq!(r.get("gemini").mid_turn_input(), MidTurnInput::Join);
        assert_eq!(r.get("gemini").mid_turn_send_key(), b"\x1bx".to_vec());
        let info = r
            .infos()
            .into_iter()
            .find(|i| i.name == "antigravity")
            .unwrap();
        assert_eq!(
            (
                info.mid_turn_input.as_str(),
                info.mid_turn_send_key.as_str()
            ),
            ("join", "alt+m")
        );
    }

    #[test]
    fn send_key_text_round_trips() {
        assert_eq!(parse_send_key("Alt+M"), b"\x1bm".to_vec());
        assert_eq!(parse_send_key("esc"), vec![0x1b]);
        assert_eq!(parse_send_key(""), Vec::<u8>::new());
    }

    /// M9-B09: the `custom` provider takes its Steer settings from the saved setting.
    #[test]
    fn custom_provider_uses_saved_mid_turn_settings_with_no_restart() {
        let plain = ProviderRegistry::new(BTreeMap::new());
        assert_eq!(
            plain.get("custom").mid_turn_input(),
            MidTurnInput::Interrupt
        );
        assert!(plain.get("custom").mid_turn_send_key().is_empty());
        let mut m = BTreeMap::new();
        m.insert(
            "custom".to_owned(),
            ProviderSetting {
                mid_turn_input: "join".into(),
                mid_turn_send_key: "alt+m".into(),
                ..Default::default()
            },
        );
        let joined = ProviderRegistry::new(m.clone());
        assert_eq!(joined.get("custom").mid_turn_input(), MidTurnInput::Join);
        assert_eq!(joined.get("custom").mid_turn_send_key(), vec![0x1b, b'm']);
        let row = joined
            .infos()
            .into_iter()
            .find(|i| i.name == "custom")
            .unwrap();
        assert_eq!(
            (row.mid_turn_input.as_str(), row.mid_turn_send_key.as_str()),
            ("join", "alt+m")
        );
        // join without a key
        m.get_mut("custom").unwrap().mid_turn_send_key.clear();
        let j2 = ProviderRegistry::new(m.clone());
        assert_eq!(j2.get("custom").mid_turn_input(), MidTurnInput::Join);
        assert!(j2.get("custom").mid_turn_send_key().is_empty());
        // interrupt stays the default and can be written out
        m.get_mut("custom").unwrap().mid_turn_input = "interrupt".into();
        m.get_mut("custom").unwrap().mid_turn_send_key = "esc".into();
        let j3 = ProviderRegistry::new(m);
        assert_eq!(j3.get("custom").mid_turn_input(), MidTurnInput::Interrupt);
        assert_eq!(j3.get("custom").mid_turn_send_key(), vec![0x1b]);
    }

    #[test]
    fn the_skills_folder_can_be_set_and_is_shown_per_provider() {
        let r = ProviderRegistry::new(BTreeMap::new());
        let rows = r.infos();
        let get = |n: &str| rows.iter().find(|i| i.name == n).unwrap().skills.clone();
        assert_eq!(get("antigravity").dir, ".agents/skills");
        assert!(!get("opencode").install_allowed());
        let mut m = BTreeMap::new();
        m.insert(
            "custom".to_owned(),
            ProviderSetting {
                skills_dir: ".my/skills".into(),
                ..Default::default()
            },
        );
        let r2 = ProviderRegistry::new(m);
        assert!(r2.skills_plan("custom").install_allowed());
    }

    #[test]
    fn opencode_go_launch_omits_model_on_default_and_handles_skip_env_and_extra_args() {
        let go_bypass = launch(
            &reg(),
            "opencode-go",
            "opencode-go/claude-sonnet-5-5",
            PermissionMode::Bypass,
            false,
            Some("hi"),
        );
        assert_eq!(
            go_bypass.args,
            vec![
                "mini",
                "--model",
                "opencode-go/claude-sonnet-5-5",
                "--prompt",
                "hi"
            ]
        );
        assert!(go_bypass
            .env
            .iter()
            .any(|(k, v)| { k == "OPENCODE_CONFIG_CONTENT" && v == r#"{"permission":"allow"}"# }));
        assert!(!go_bypass.env.iter().any(|(_, v)| v.starts_with('\'')));

        // Ask mode: no OPENCODE_CONFIG_CONTENT.
        let go_ask = launch(
            &reg(),
            "opencode-go",
            "opencode-go/claude-sonnet-5-5",
            PermissionMode::Ask,
            false,
            Some("hi"),
        );
        assert!(!go_ask
            .env
            .iter()
            .any(|(k, _)| k == "OPENCODE_CONFIG_CONTENT"));

        // `provider default` or empty model omits `--model` cleanly.
        for sentinel in ["", "provider default"] {
            let s = launch(
                &reg(),
                "opencode-go",
                sentinel,
                PermissionMode::Bypass,
                false,
                Some("hi"),
            );
            assert_eq!(s.args, vec!["mini", "--prompt", "hi"]);
        }

        // Aliases fold to `opencode-go`.
        for alias in ["opencode_go", "opencode go"] {
            assert_eq!(reg().get(alias).name(), "opencode-go");
        }

        // `extra_args` comes after `mini --model <m>`, and `$models` in `extra_args` suppresses built-in `model_args`.
        let mut m = BTreeMap::new();
        m.insert(
            "opencode-go".to_owned(),
            ProviderSetting {
                extra_args: "--agent build".into(),
                ..Default::default()
            },
        );
        let s = launch(
            &ProviderRegistry::new(m),
            "opencode-go",
            "opencode-go/claude-sonnet-5-5",
            PermissionMode::Ask,
            false,
            Some("hi"),
        );
        assert_eq!(
            s.args,
            vec![
                "mini",
                "--model",
                "opencode-go/claude-sonnet-5-5",
                "--agent",
                "build",
                "--prompt",
                "hi"
            ]
        );

        let mut m2 = BTreeMap::new();
        m2.insert(
            "opencode-go".to_owned(),
            ProviderSetting {
                extra_args: "run --model $models".into(),
                ..Default::default()
            },
        );
        let s2 = launch(
            &ProviderRegistry::new(m2),
            "opencode-go",
            "opencode-go/claude-sonnet-5-5",
            PermissionMode::Ask,
            false,
            None,
        );
        assert_eq!(
            s2.args,
            vec!["run", "--model", "opencode-go/claude-sonnet-5-5"]
        );
    }

    #[test]
    fn provider_setting_serde_round_trip_and_legacy_defaults() {
        let legacy: ProviderSetting =
            serde_json::from_str(r#"{"command":"agy","skipFlag":"--yolo"}"#).unwrap();
        assert_eq!(legacy.command, "agy");
        assert_eq!(legacy.skip_flag, "--yolo");
        assert!(legacy.model_args.is_empty());
        assert!(legacy.cli_env.is_empty());
        assert!(legacy.skip_env.is_empty());

        let ser = serde_json::to_string(&legacy).unwrap();
        assert!(!ser.contains("modelArgs"), "{ser}");
        assert!(!ser.contains("cliEnv"), "{ser}");
        assert!(!ser.contains("skipEnv"), "{ser}");

        let mut full = legacy.clone();
        full.model_args = "mini --model $models".into();
        full.cli_env.insert("FOO".into(), "bar".into());
        full.skip_env.insert(
            "OPENCODE_CONFIG_CONTENT".into(),
            r#"{"permission":"allow"}"#.into(),
        );
        let json = serde_json::to_string(&full).unwrap();
        assert!(
            json.contains("\"modelArgs\":\"mini --model $models\""),
            "{json}"
        );
        assert!(json.contains("\"cliEnv\":{\"FOO\":\"bar\"}"), "{json}");
        assert!(json.contains("\"skipEnv\":"), "{json}");
        let back: ProviderSetting = serde_json::from_str(&json).unwrap();
        assert_eq!(back, full);
    }

    #[test]
    fn other_providers_unchanged_with_default_m15_fields() {
        // Explicit regression test: claude, antigravity/agy, gemini, codex, cursor, custom
        // keep exact program, args, env, and env_remove when M15 fields are empty/default.
        let base_dir = std::env::temp_dir().join(format!("am-m15-inv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base_dir);
        std::fs::create_dir_all(&base_dir).unwrap();
        let layout = FloorLayout::new(&base_dir);
        std::fs::create_dir_all(layout.agent("bob").dir()).unwrap();
        let plain_agent = crate::provider::plain_arg(layout.agent("bob").dir());
        let plain_floor = crate::provider::plain_arg(&layout.floor());
        let claude_settings = crate::provider::plain_arg(&layout.agent("bob").provider_settings());
        let claude_brief =
            crate::provider::plain_arg(&layout.agent("bob").dir().join("protocol-brief.md"));
        let agy_log = crate::provider::plain_arg(&crate::model_detect::agy_log_path(
            layout.agent("bob").dir(),
        ));

        let reg = ProviderRegistry::default();
        let run = |provider: &str,
                   model: &str,
                   mode: PermissionMode,
                   resume: bool,
                   brief: Option<&str>| {
            let a = rec(provider, model, mode);
            let ctx = LaunchCtx {
                layout: &layout,
                agent: &a,
                resume,
                command: Some(shell().into()),
                hook_exe: Path::new("agent-monitor"),
                session_id: None,
            };
            let spec = reg.get(provider).launch_with_brief(&ctx, brief).unwrap();
            let expected_env = crate::provider::base_env(&ctx);
            assert_eq!(spec.env, expected_env, "{provider} env changed");
            assert_eq!(
                spec.env_remove,
                env_to_remove(false),
                "{provider} env_remove changed"
            );
            spec
        };

        // claude
        let claude_ask = run("claude", "opus-5.5", PermissionMode::Ask, false, Some("BR"));
        assert_eq!(
            claude_ask.args,
            vec![
                "--model",
                "claude-opus-5-5",
                "--add-dir",
                &plain_agent,
                "--add-dir",
                &plain_floor,
                "--append-system-prompt-file",
                &claude_brief,
                "--settings",
                &claude_settings,
            ]
        );
        let claude_bypass = run("claude", "opus-5.5", PermissionMode::Bypass, true, None);
        assert_eq!(
            claude_bypass.args,
            vec![
                "--model",
                "claude-opus-5-5",
                "--add-dir",
                &plain_agent,
                "--add-dir",
                &plain_floor,
                "--append-system-prompt-file",
                &claude_brief,
                "--settings",
                &claude_settings,
                "--dangerously-skip-permissions",
                "-c",
            ]
        );

        // antigravity / agy
        let agy_ask = run(
            "antigravity",
            "claude-opus-5-5-medium",
            PermissionMode::Ask,
            false,
            Some("BR"),
        );
        assert_eq!(
            agy_ask.args,
            vec![
                "--model",
                "claude-opus-5-5-medium",
                "--log-file",
                &agy_log,
                "--add-dir",
                &plain_agent,
                "--add-dir",
                &plain_floor,
                "-i",
                "BR",
            ]
        );
        let agy_bypass = run("agy", "", PermissionMode::Bypass, true, Some("BR"));
        assert_eq!(
            agy_bypass.args,
            vec![
                "--log-file",
                &agy_log,
                "--dangerously-skip-permissions",
                "--add-dir",
                &plain_agent,
                "--add-dir",
                &plain_floor,
                "-c",
            ]
        );

        // gemini
        let gem_bypass = run(
            "gemini",
            "gemini-3-pro",
            PermissionMode::Bypass,
            false,
            Some("BR"),
        );
        assert_eq!(
            gem_bypass.args,
            vec![
                "--skip-trust",
                "-m",
                "gemini-3-pro",
                "--approval-mode",
                "yolo",
                "--include-directories",
                &format!("{plain_agent},{plain_floor}"),
                "-i",
                "BR",
            ]
        );
        let gem_ask = run("gemini", "", PermissionMode::Ask, true, None);
        assert_eq!(
            gem_ask.args,
            vec![
                "--skip-trust",
                "--include-directories",
                &format!("{plain_agent},{plain_floor}"),
                "-r",
                "latest",
            ]
        );

        // codex
        let codex_bypass = run(
            "codex",
            "gpt-5.1-codex",
            PermissionMode::Bypass,
            false,
            Some("BR"),
        );
        assert_eq!(
            codex_bypass.args,
            vec![
                "--model",
                "gpt-5.1-codex",
                "--dangerously-bypass-approvals-and-sandbox",
                "--add-dir",
                &plain_agent,
                "--add-dir",
                &plain_floor,
                "BR",
            ]
        );
        let codex_resume = run("codex", "", PermissionMode::Ask, true, Some("BR"));
        assert_eq!(
            codex_resume.args,
            vec![
                "resume",
                "--last",
                "--add-dir",
                &plain_agent,
                "--add-dir",
                &plain_floor
            ]
        );

        // cursor
        let cursor_bypass = run("cursor", "auto", PermissionMode::Bypass, false, Some("BR"));
        assert_eq!(cursor_bypass.args, vec!["--model", "auto", "--force", "BR"]);
        let cursor_resume = run("cursor", "", PermissionMode::Ask, true, None);
        assert_eq!(cursor_resume.args, vec!["--resume"]);

        // custom
        let custom_ask = run("custom", "x", PermissionMode::Ask, false, Some("BR"));
        assert!(custom_ask.args.is_empty());
        let custom_bypass = run("custom", "x", PermissionMode::Bypass, true, Some("BR"));
        assert!(custom_bypass.args.is_empty());

        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn custom_provider_supports_model_args_skip_flag_and_cli_env() {
        let mut m = BTreeMap::new();
        let mut cli_env = BTreeMap::new();
        cli_env.insert("CUSTOM_ENV".into(), "1".into());
        cli_env.insert("OPENAI_API_KEY".into(), "blocked".into());
        m.insert(
            "custom".to_owned(),
            ProviderSetting {
                model_args: "--m $models".into(),
                extra_args: "--extra".into(),
                skip_flag: "--yes".into(),
                cli_env,
                ..Default::default()
            },
        );
        let r = ProviderRegistry::new(m);
        let s = launch(
            &r,
            "custom",
            "my-model",
            PermissionMode::Bypass,
            false,
            None,
        );
        assert_eq!(s.args, vec!["--m", "my-model", "--extra", "--yes"]);
        assert!(s.env.iter().any(|(k, v)| k == "CUSTOM_ENV" && v == "1"));
        assert!(!s.env.iter().any(|(k, _)| k == "OPENAI_API_KEY"));
        assert!(!r.allows_api_keys("custom"));
    }

    #[test]
    fn allows_api_keys_reflects_provider_setting() {
        let mut m = BTreeMap::new();
        m.insert(
            "opencode-go".to_owned(),
            ProviderSetting {
                allow_api_keys: true,
                ..Default::default()
            },
        );
        let r = ProviderRegistry::new(m);
        assert!(r.allows_api_keys("opencode-go"));
        assert!(r.allows_api_keys("opencode_go"));
        assert!(!r.allows_api_keys("opencode"));
    }

    #[test]
    fn parse_key_spec_and_text_round_trip() {
        assert_eq!(parse_key_spec("esc"), vec![0x1b]);
        assert_eq!(parse_key_spec(" ESC "), vec![0x1b]);
        assert_eq!(parse_key_spec("esc+esc"), vec![0x1b, 0x1b]);
        assert_eq!(parse_key_spec("ctrl+c"), vec![0x03]);
        assert_eq!(parse_key_spec("CTRL+U"), vec![0x15]);
        assert_eq!(parse_key_spec("alt+m"), vec![0x1b, b'm']);
        assert!(parse_key_spec("none").is_empty());
        assert!(parse_key_spec("off").is_empty());
        assert!(parse_key_spec("").is_empty());

        assert_eq!(key_spec_text(&[0x1b]), "esc");
        assert_eq!(key_spec_text(&[0x1b, 0x1b]), "esc+esc");
        assert_eq!(key_spec_text(&[0x03]), "ctrl+c");
        assert_eq!(key_spec_text(&[0x15]), "ctrl+u");
        assert_eq!(key_spec_text(&[0x1b, b'm']), "alt+m");
        assert_eq!(key_spec_text(&[]), "");
    }

    #[test]
    fn cancel_key_defaults_overrides_and_legacy_json() {
        let legacy: ProviderSetting =
            serde_json::from_str(r#"{"command":"claude","skipFlag":"--yolo"}"#).unwrap();
        assert!(legacy.cancel_key.is_empty());
        assert!(!serde_json::to_string(&legacy)
            .unwrap()
            .contains("cancelKey"));

        let r = ProviderRegistry::default();
        assert!(r.get("claude").cancel_supported());
        assert_eq!(r.get("claude").cancel_key(), vec![0x1b]);
        assert!(r.get("claude").clear_input_verified());
        assert!(r.get("antigravity").cancel_supported());
        assert_eq!(r.get("antigravity").cancel_key(), vec![0x1b]);
        assert!(r.get("antigravity").clear_input_verified());
        assert!(r.get("opencode").cancel_supported());
        assert_eq!(r.get("opencode").cancel_key(), vec![0x1b, 0x1b]);
        assert!(r.get("opencode-go").cancel_supported());
        assert_eq!(r.get("opencode-go").cancel_key(), vec![0x1b, 0x1b]);
        assert!(r.get("codex").cancel_supported());
        assert_eq!(r.get("codex").cancel_key(), vec![0x1b]);
        assert!(!r.get("codex").clear_input_verified());
        assert!(!r.get("gemini").cancel_supported());
        assert_eq!(r.get("gemini").cancel_key(), vec![0x1b]);
        assert!(!r.get("cursor").cancel_supported());
        assert_eq!(r.get("cursor").cancel_key(), vec![0x03]);
        assert!(!r.get("custom").cancel_supported());
        assert!(r.get("custom").cancel_key().is_empty());

        // User override enables untested provider (marked unverified) and custom; "none" disables.
        let mut m = BTreeMap::new();
        m.insert(
            "claude".into(),
            ProviderSetting {
                cancel_key: "none".into(),
                ..Default::default()
            },
        );
        m.insert(
            "gemini".into(),
            ProviderSetting {
                cancel_key: "ctrl+c".into(),
                ..Default::default()
            },
        );
        m.insert(
            "custom".into(),
            ProviderSetting {
                cancel_key: "esc".into(),
                ..Default::default()
            },
        );
        let r2 = ProviderRegistry::new(m);
        assert!(!r2.get("claude").cancel_supported());
        assert!(r2.get("claude").cancel_key().is_empty());
        assert!(r2.get("gemini").cancel_supported());
        assert_eq!(r2.get("gemini").cancel_key(), vec![0x03]);
        assert!(r2.get("custom").cancel_supported());
        assert_eq!(r2.get("custom").cancel_key(), vec![0x1b]);

        let infos = r2.infos();
        let claude = infos.iter().find(|i| i.name == "claude").unwrap();
        assert_eq!(claude.cancel_key, "none");
        assert!(!claude.cancel_enabled);
        let gemini = infos.iter().find(|i| i.name == "gemini").unwrap();
        assert_eq!(gemini.cancel_key, "ctrl+c");
        assert!(!gemini.cancel_verified);
        assert!(gemini.cancel_enabled);
        let opencode = infos.iter().find(|i| i.name == "opencode").unwrap();
        assert_eq!(opencode.cancel_key, "esc+esc");
        assert!(opencode.cancel_verified);
        assert!(opencode.cancel_enabled);
    }

    #[test]
    fn supports_session_resume_is_true_only_for_claude_per_spike_m23b_s01() {
        let reg = ProviderRegistry::default();
        assert!(reg.get("claude").supports_session_resume());
        assert!(reg.get("claude").capabilities().resume_by_id);

        for name in [
            "antigravity",
            "gemini",
            "opencode",
            "opencode-go",
            "codex",
            "cursor",
            "custom",
        ] {
            let p = reg.get(name);
            assert!(
                !p.supports_session_resume(),
                "{name} must stay false until explicit ID capture/launch is wired"
            );
            assert!(!p.capabilities().resume_by_id, "{name}");
        }

        let infos = reg.infos();
        for info in &infos {
            assert_eq!(
                info.resume_by_id,
                info.name == "claude",
                "ProviderInfo.resume_by_id mismatch for {}",
                info.name
            );
            assert_eq!(info.capabilities.resume_by_id, info.resume_by_id);
        }
    }
}
