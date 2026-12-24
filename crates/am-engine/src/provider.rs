//! Provider adapters: how to launch a CLI, how to read its state, how to clear it.
//!
//! * `claude`: full adapter. Hooks and the status line write telemetry; the engine tails it.
//! * `generic`: any other CLI. Launch, type prompts, quiet-time idle detection, no numbers.

use crate::provider_login::{LoginState, Runner};
use crate::provider_screen::{self, ScreenState};
use am_core::registry::{AgentRecord, PermissionMode};
use am_core::FloorLayout;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("command not found: {0}")]
    NotFound(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("{0}")]
    Other(String),
}

/// What the engine needs to build a launch line.
pub struct LaunchCtx<'a> {
    pub layout: &'a FloorLayout,
    pub agent: &'a AgentRecord,
    /// Restoring after an app restart: continue the previous conversation.
    pub resume: bool,
    /// Resolved launch command from settings or the agent record (may be empty).
    pub command: Option<String>,
    /// The `agent-monitor` binary the hooks call.
    pub hook_exe: &'a Path,
    /// Previous session id, when known (for `--resume`).
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Variables removed from the child's inherited environment (API keys, parent Claude state).
    pub env_remove: Vec<String>,
}

/// How a CLI takes its first prompt at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BriefAtLaunch {
    /// Not at launch: the brief is the first queue item, typed when the input box is ready.
    No,
    /// `<flag> <text>`, for example `-i` (agy, gemini) or `--prompt` (opencode).
    Flag(&'static str),
    /// A positional argument (codex, cursor-agent; unverified).
    Positional,
}

/// Where tokens and cost come from. Never a guess: `None` shows "n/a".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TokenSource {
    /// Hooks and the status line (Claude Code).
    Hooks,
    /// Read from the terminal screen (best effort).
    Screen,
    None,
}

/// What a provider can do (plan 3.7). Shown on the Providers screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub brief_at_launch: BriefAtLaunch,
    pub bracketed_paste: bool,
    pub hooks: bool,
    pub tokens: TokenSource,
    pub resume: bool,
    /// True when the provider supports explicit resume by per-agent session/conversation ID
    /// (verified in `docs/spike-resume.md`, M23b-S01).
    pub resume_by_id: bool,
    pub login_check: bool,
    /// Idle and permission prompts are read from the screen.
    pub screen_detection: bool,
    /// True when the facts were checked on a real CLI on this PC (`docs/spike-providers.md`).
    pub verified: bool,
}

impl Capabilities {
    pub const GENERIC: Capabilities = Capabilities {
        brief_at_launch: BriefAtLaunch::No,
        bracketed_paste: false,
        hooks: false,
        tokens: TokenSource::None,
        resume: false,
        resume_by_id: false,
        login_check: false,
        screen_detection: false,
        verified: false,
    };
}

/// What to do to type text into a CLI that is inside a turn (plan 3.9, "forced delivery").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MidTurnInput {
    /// Type and Enter: the CLI takes the text into the running turn (Claude Code, spike M5-B00).
    Join,
    /// Send Esc, wait up to 10 seconds for idle, then type.
    Interrupt,
}

/// State information read from a provider's telemetry.
#[derive(Debug, Clone, PartialEq)]
pub enum Telemetry {
    Session {
        source: String,
        model: Option<String>,
        session_id: Option<String>,
    },
    /// A prompt was submitted; `text` is the submitted prompt when the hook reports it.
    Prompt {
        text: Option<String>,
    },
    Tool {
        name: String,
        input: String,
    },
    ToolDone {
        name: String,
        error: bool,
    },
    Stop {
        bg_work: am_core::sleep::BgWorkState,
    },
    Status {
        tokens: Option<u64>,
        cost_usd: Option<f64>,
        context_pct: Option<f64>,
        model: Option<String>,
        /// The status line's `model.display_name` (for example `Sonnet 5.5`).
        model_name: Option<String>,
        current_usage: Option<am_core::budget::CallUsage>,
        rate_limits: Vec<am_core::limits::LimitWindowRecord>,
    },
}

/// What a hook line carries beyond the state items (milestone 12): the call id, the full tool
/// input, the error text, the CLI's own duration. All optional: a CLI update may drop any.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HookExtra {
    pub tool: Option<String>,
    pub call_id: Option<String>,
    pub input: Option<Value>,
    pub error_text: Option<String>,
    pub duration_ms: Option<u64>,
    pub interrupt: bool,
}

/// A parsed telemetry line with the hook's own time. `item` is `None` for a line the state
/// machine ignores but the activity log keeps (an interrupted tool, M5-R4).
#[derive(Debug, Clone, PartialEq)]
pub struct TimedTelemetry {
    pub t: Option<String>,
    pub item: Option<Telemetry>,
    pub extra: HookExtra,
}

fn hook_extra(ev: &str, payload: &Value) -> HookExtra {
    let text = |v: &Value| match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    };
    let error_text = if ev == "PostToolUseFailure" {
        payload.get("error").and_then(text)
    } else {
        payload
            .get("tool_response")
            .and_then(|r| r.get("error"))
            .and_then(text)
    };
    HookExtra {
        tool: payload
            .get("tool_name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        call_id: payload
            .get("tool_use_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        input: payload.get("tool_input").cloned(),
        error_text,
        duration_ms: payload.get("duration_ms").and_then(Value::as_u64),
        interrupt: payload.get("is_interrupt").and_then(Value::as_bool) == Some(true),
    }
}

pub trait Provider: Send + Sync {
    fn name(&self) -> &str;
    /// Write per-agent files the CLI needs (settings, system prompt) and return the launch line.
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError>;
    /// True when state comes from telemetry; false means quiet-time detection.
    fn uses_telemetry(&self) -> bool;
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry>;
    /// [`parse_telemetry`](Self::parse_telemetry) plus the hook time and the extra fields the
    /// activity log keeps. Same line format for every provider that has hooks.
    fn parse_telemetry_timed(&self, line: &str) -> Option<TimedTelemetry> {
        let item = self.parse_telemetry(line);
        let parsed = serde_json::from_str::<Value>(line).ok();
        let ev = parsed
            .as_ref()
            .and_then(|v| v.get("ev"))
            .and_then(Value::as_str);
        let (Some(v), Some(ev)) = (parsed.as_ref(), ev) else {
            // Not a hook line (a provider with its own format): keep what it parsed, no extras.
            return item.map(|i| TimedTelemetry {
                t: None,
                item: Some(i),
                extra: HookExtra::default(),
            });
        };
        let payload = v.get("payload").cloned().unwrap_or(Value::Null);
        let extra = hook_extra(ev, &payload);
        if item.is_none() && !(ev == "PostToolUseFailure" && extra.interrupt) {
            return None;
        }
        Some(TimedTelemetry {
            t: v.get("t").and_then(Value::as_str).map(str::to_owned),
            item,
            extra,
        })
    }
    /// Text injected to clear the context, or `None` when the process must be restarted.
    fn clear_text(&self) -> Option<&'static str>;

    // ---- milestone 2 (registry) ----------------------------------------------------------------

    /// Keys that empty the CLI's input line, typed before an item is pasted again after an
    /// earlier try was not proven (the first paste may still sit in the box). Ctrl+U (delete the
    /// line) is what readline-style inputs and the Claude Code input take; `None` for a CLI where
    /// it is known to do something else. Not verified on every CLI (see `docs/run.md`).
    fn clear_input_keys(&self) -> Option<&'static [u8]> {
        Some(b"\x15")
    }
    /// True when `clear_input_keys()` was verified on the real CLI for post-cancel cleanup (M23a-S01, OQ3).
    fn clear_input_verified(&self) -> bool {
        false
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::GENERIC
    }
    /// How a forced item is typed while the agent is busy. `Interrupt` unless probed.
    fn mid_turn_input(&self) -> MidTurnInput {
        MidTurnInput::Interrupt
    }
    /// Bytes typed about a second after Enter on a `join` (empty for most CLIs).
    fn mid_turn_send_key(&self) -> Vec<u8> {
        vec![]
    }
    /// Launch line with the start brief as the first prompt, when the CLI takes one
    /// (`capabilities().brief_at_launch`). `brief` is the single-line launch prompt from
    /// [`crate::brief::prepare`]. Same as `launch` when the CLI cannot take it or when resuming.
    fn launch_with_brief(
        &self,
        ctx: &LaunchCtx,
        _brief: Option<&str>,
    ) -> Result<LaunchSpec, ProviderError> {
        self.launch(ctx)
    }
    /// Check the subscription login (does not start an agent). `command` is the launch word.
    fn check_login(&self, _command: &str, _runner: &dyn Runner) -> LoginState {
        LoginState::NotRequired
    }
    /// The state of the terminal screen for this provider.
    fn screen_state(&self, screen: &str) -> ScreenState {
        provider_screen::classify(self.name(), screen)
    }
    /// True while the screen shows a permission prompt (or a trust / sign-in dialog) that must
    /// not receive injected text (review L7, F15.3).
    fn at_permission_prompt(&self, screen_text: &str) -> bool {
        matches!(
            self.screen_state(screen_text),
            ScreenState::PermissionPrompt | ScreenState::TrustPrompt | ScreenState::LoginRequired
        )
    }
    /// True while the screen shows an interactive question or plan-approval dialog that must not
    /// receive injected text or cancel keys (AMN-82).
    fn at_question_dialog(&self, screen_text: &str) -> bool {
        self.screen_state(screen_text) == ScreenState::QuestionPrompt
    }
    /// Bytes sent once to cancel a running turn (empty when disabled or unconfigured, M23a).
    fn cancel_key(&self) -> Vec<u8> {
        vec![]
    }
    /// True when Cancel is enabled for this provider (verified built-in or user-configured, M23a).
    fn cancel_supported(&self) -> bool {
        false
    }
    /// True when this provider supports explicit session resume by per-agent ID (never `-c`,
    /// `--continue`, or `--last`, which risk cross-agent bleed in a shared folder; M23b-S01).
    fn supports_session_resume(&self) -> bool {
        false
    }
}

// ---- program resolution ---------------------------------------------------------------------

/// Split a command line on whitespace, keeping `"quoted parts"` together.
pub fn split_command(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut has = false;
    for c in cmd.chars() {
        match c {
            '"' => {
                in_q = !in_q;
                has = true;
            }
            c if c.is_whitespace() && !in_q => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

/// Find the executable for a command word. A Windows `.cmd` shim (npm) is replaced by the
/// `.exe` it wraps when it can be found, otherwise run through `cmd.exe /c`.
pub fn resolve_program(word: &str) -> Result<(String, Vec<String>), ProviderError> {
    let path: PathBuf = match which::which(word) {
        Ok(p) => p,
        Err(_) => return Err(ProviderError::NotFound(word.to_owned())),
    };
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "cmd" || ext == "bat" {
        if let Some(exe) = exe_behind_shim(&path) {
            return Ok((exe.to_string_lossy().into_owned(), vec![]));
        }
        return Ok((
            "cmd.exe".into(),
            vec!["/c".into(), path.to_string_lossy().into_owned()],
        ));
    }
    Ok((path.to_string_lossy().into_owned(), vec![]))
}

fn exe_behind_shim(shim: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(shim).ok()?;
    let dir = shim.parent()?;
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix('"') {
            if let Some(end) = rest.find('"') {
                let candidate = &rest[..end];
                if candidate.to_ascii_lowercase().ends_with(".exe") {
                    let rel = candidate
                        .replace("%dp0%\\", "")
                        .replace("%dp0%/", "")
                        .replace("%~dp0\\", "");
                    let p = dir.join(rel);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

pub(crate) fn base_env(ctx: &LaunchCtx) -> Vec<(String, String)> {
    vec![
        ("AGENT_ID".into(), ctx.agent.id.clone()),
        ("AGENT_NAME".into(), ctx.agent.name.clone()),
        (
            "AGENT_DIR".into(),
            ctx.layout
                .agent(&ctx.agent.id)
                .dir()
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "FLOOR_ROOT".into(),
            ctx.layout.floor().to_string_lossy().into_owned(),
        ),
    ]
}

/// Returns `None` for empty or sentinel non-model values (`provider default`, `(set in the command)`).
/// Keeps concrete values including `"auto"` (Cursor) intact.
pub fn effective_model_value(raw: &str) -> Option<&str> {
    let t = raw.trim();
    if t.is_empty()
        || t.eq_ignore_ascii_case("provider default")
        || t.eq_ignore_ascii_case("(set in the command)")
    {
        None
    } else {
        Some(t)
    }
}

/// Splits `template` via [`split_command`] and substitutes `$models` (first) and `$model` (second).
/// Returns `(tokens, placeholder_handled)`.
pub fn expand_model_template(template: &str, model: Option<&str>) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut handled = false;
    for tok in split_command(template) {
        let has_placeholder = tok.contains("$models") || tok.contains("$model");
        if !has_placeholder {
            out.push(tok);
            continue;
        }
        handled = true;
        match model {
            Some(m) => {
                // Replace `$models` BEFORE `$model` so `$models` never becomes `<model>s`.
                out.push(tok.replace("$models", m).replace("$model", m));
            }
            None => {
                if (tok == "$models" || tok == "$model")
                    && out.last().is_some_and(|prev| prev.starts_with('-'))
                {
                    out.pop();
                }
            }
        }
    }
    (out, handled)
}

/// Credentials that would make a CLI bill per token instead of using the subscription login
/// (F1.2 and F13.2 "not an API key"). Removed from child environments unless the agent opts out.
///
/// These names are removed even when unset here, so a `command`/env override cannot bring them
/// back. Any other variable that ends in `_API_KEY` or `_APIKEY` is removed too (see
/// [`is_api_credential_var`]): the list cannot name every provider (review v0.2.1 M4).
pub const API_CREDENTIAL_VARS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_GENAI_API_KEY",
    "CURSOR_API_KEY",
    "OPENROUTER_API_KEY",
    "OPENCODE_API_KEY",
    "CODEX_API_KEY",
    "AZURE_OPENAI_API_KEY",
    "MISTRAL_API_KEY",
    "GROQ_API_KEY",
    "XAI_API_KEY",
    "DEEPSEEK_API_KEY",
    "TOGETHER_API_KEY",
    "PERPLEXITY_API_KEY",
    "COHERE_API_KEY",
];

/// Harness variables injected by [`base_env`] that provider env overrides may never clobber.
pub const RESERVED_HARNESS_VARS: [&str; 4] = ["AGENT_ID", "AGENT_NAME", "AGENT_DIR", "FLOOR_ROOT"];

/// True if `k` is an API credential environment variable gated by Feature 13: a known provider
/// key name, any name that ends in `_API_KEY` / `_APIKEY` (or is `API_KEY` itself), or a `*_TOKEN`
/// other than the git allowlist (see [`is_token_var`], M27.8).
pub fn is_api_credential_var(k: &str) -> bool {
    let t = k.trim();
    if API_CREDENTIAL_VARS
        .iter()
        .any(|v| t.eq_ignore_ascii_case(v))
    {
        return true;
    }
    let up = t.to_ascii_uppercase();
    up == "API_KEY"
        || up == "APIKEY"
        || up.ends_with("_API_KEY")
        || up.ends_with("_APIKEY")
        || is_token_var(t)
}

/// `*_TOKEN` variables that stay in an agent's environment: git tooling and the GitHub/Copilot
/// login use them, and they do not switch a provider to API billing (M27.8, plan Q5).
const TOKEN_VAR_ALLOWLIST: &[&str] = &[
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "COPILOT_GITHUB_TOKEN",
];

/// True if `k` is a `*_TOKEN` credential variable that is stripped like an API key (M27.8): any
/// name ending in `_TOKEN` (or `TOKEN` itself), except [`TOKEN_VAR_ALLOWLIST`].
pub fn is_token_var(k: &str) -> bool {
    let up = k.trim().to_ascii_uppercase();
    if TOKEN_VAR_ALLOWLIST.iter().any(|v| up == *v) {
        return false;
    }
    up == "TOKEN" || up.ends_with("_TOKEN")
}

/// True if `k` is a reserved harness environment variable (`AGENT_ID`, `AGENT_NAME`, `AGENT_DIR`, `FLOOR_ROOT`).
pub fn is_reserved_harness_var(k: &str) -> bool {
    let t = k.trim();
    RESERVED_HARNESS_VARS
        .iter()
        .any(|v| t.eq_ignore_ascii_case(v))
}

/// True if `k` is a parent Claude session variable that must not leak into or be injected into a child CLI.
pub fn is_parent_claude_var(k: &str) -> bool {
    let up = k.trim().to_ascii_uppercase();
    up.starts_with("CLAUDE_CODE_")
        || up.starts_with("CLAUDE_REMOTE_CONTROL")
        || matches!(
            up.as_str(),
            "CLAUDECODE" | "CLAUDE_PID" | "CLAUDE_EFFORT" | "AI_AGENT"
        )
}

fn should_strip_env(k: &str) -> bool {
    is_parent_claude_var(k) || is_api_credential_var(k)
}

fn upsert_env(base: &mut Vec<(String, String)>, k: &str, v: &str) {
    let same = |existing: &str| {
        if cfg!(windows) {
            existing.eq_ignore_ascii_case(k)
        } else {
            existing == k
        }
    };
    if let Some(entry) = base.iter_mut().find(|(ek, _)| same(ek)) {
        entry.0 = k.to_owned();
        entry.1 = v.to_owned();
    } else {
        base.push((k.to_owned(), v.to_owned()));
    }
}

/// Merge `skip_env` and `cli_env` into `base` with Feature 13 and harness guardrails.
///
/// Precedence: `base` < `skip_env` < `cli_env`.
/// Never overwrites [`RESERVED_HARNESS_VARS`] or parent Claude session vars, and blocks
/// [`API_CREDENTIAL_VARS`] unless `allow_api_keys` is true.
pub fn merge_provider_env(
    base: &mut Vec<(String, String)>,
    skip_env: &[(&str, &str)],
    cli_env: &BTreeMap<String, String>,
    allow_api_keys: bool,
) {
    if skip_env.is_empty() && cli_env.is_empty() {
        return;
    }
    let allowed = |k: &str| -> bool {
        !k.is_empty()
            && !is_reserved_harness_var(k)
            && !is_parent_claude_var(k)
            && (allow_api_keys || !is_api_credential_var(k))
    };
    for (k, v) in skip_env {
        let key = k.trim();
        if allowed(key) {
            upsert_env(base, key, v);
        }
    }
    for (k, v) in cli_env {
        let key = k.trim();
        if allowed(key) {
            upsert_env(base, key, v);
        }
    }
}

/// Environment variables of a parent Claude session that must not leak into a child CLI
/// (spike finding 1), plus API credentials (review M6).
pub fn inherited_env_to_remove() -> Vec<String> {
    env_to_remove(false)
}

/// Like [`inherited_env_to_remove`]. With `allow_api_keys` (the per-agent opt-out, F15.5) the API
/// credentials are kept; the parent Claude session variables are still removed.
pub fn env_to_remove(allow_api_keys: bool) -> Vec<String> {
    let mut v: Vec<String> = std::env::vars()
        .map(|(k, _)| k)
        .filter(|k| !(allow_api_keys && is_api_credential_var(k)) && should_strip_env(k))
        .collect();
    if !allow_api_keys {
        // Remove them even when unset here: a `command`/env override must not reintroduce them.
        for name in API_CREDENTIAL_VARS {
            if !v.iter().any(|k| k.eq_ignore_ascii_case(name)) {
                v.push((*name).to_owned());
            }
        }
    }
    v
}

/// Remove every inherited API-key variable (and the parent Claude session variables) from a
/// provider probe or login check. Every probe goes through this so none can keep a credential
/// the user's shell happens to export (review v0.2.1 M4).
pub(crate) fn strip_provider_env(cmd: &mut std::process::Command) {
    for k in env_to_remove(false) {
        cmd.env_remove(k);
    }
}

// ---- claude -----------------------------------------------------------------------------------

/// The skip flag Claude Code starts with when permissions are skipped (F21, plan-m13 OQ4).
pub const CLAUDE_SKIP_FLAG: &str = "--dangerously-skip-permissions";

#[derive(Debug, Clone, Default)]
pub struct ClaudeProvider {
    /// The user's `skipFlag` setting; empty = [`CLAUDE_SKIP_FLAG`].
    pub skip_flag: String,
    /// Programmable model argument template (`$models` / `$model`). Empty = built-in `--model`.
    pub model_args: String,
    /// Extra launch arguments (may contain `$models` / `$model`).
    pub extra_args: String,
    /// Environment variables always applied to `LaunchSpec.env`.
    pub cli_env: BTreeMap<String, String>,
    /// Environment variables applied only when `PermissionMode::Bypass` is active.
    pub skip_env: BTreeMap<String, String>,
    /// Opt out of removing API keys from this provider's environment (Feature 13).
    pub allow_api_keys: bool,
    /// User-configured cancel key (`""` = built-in `esc`, `"none"` = off, M23a).
    pub cancel_key: String,
}

/// `opus-5.5` -> `claude-opus-5-5`; anything else is passed through unchanged
/// (`opus`, `sonnet`, `claude-sonnet-5-5`, ...).
pub fn claude_model_arg(model: &str) -> String {
    let m = model.trim();
    if let Some((family, ver)) = m.split_once('-') {
        let fam_ok = matches!(family, "opus" | "sonnet" | "haiku" | "fable");
        if fam_ok && !ver.is_empty() && ver.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return format!("claude-{family}-{}", ver.replace('.', "-"));
        }
    }
    m.to_owned()
}

/// A path as a CLI argument: without the Windows verbatim prefix (`\\?\`). Claude Code matches an
/// `--add-dir` folder against its trusted folders as text, so a prefixed `\\?\D:\x\y` is never
/// "inside" the trusted `D:\x` and the CLI stops at "Adding a new directory" (default answer:
/// No, exit).
pub(crate) fn plain_arg(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        s.into_owned()
    }
}

fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The `provider-settings.json` for Claude: hooks and a status line that call the helper.
pub fn claude_settings_json(hook_exe: &Path) -> Value {
    let exe = format!("\"{}\"", fwd(hook_exe));
    let hook = |event: &str, matcher: bool| {
        let mut entry =
            json!({ "hooks": [ { "type": "command", "command": format!("{exe} hook {event}") } ] });
        if matcher {
            entry["matcher"] = json!("*");
        }
        json!([entry])
    };
    json!({
        "hooks": {
            "SessionStart": hook("SessionStart", false),
            "UserPromptSubmit": hook("UserPromptSubmit", false),
            "PreToolUse": hook("PreToolUse", true),
            "PostToolUse": hook("PostToolUse", true),
            // A failed tool call fires this event instead of PostToolUse (spike M5-B00).
            "PostToolUseFailure": hook("PostToolUseFailure", true),
            "Stop": hook("Stop", false),
        },
        "statusLine": { "type": "command", "command": format!("{exe} hook statusline") },
    })
}

impl Provider for ClaudeProvider {
    fn name(&self) -> &str {
        "claude"
    }

    fn mid_turn_input(&self) -> MidTurnInput {
        MidTurnInput::Join
    }

    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        let a = ctx.layout.agent(&ctx.agent.id);
        let settings_path = a.provider_settings();
        am_core::fsutil::atomic_write_json(&settings_path, &claude_settings_json(ctx.hook_exe))
            .map_err(|e| ProviderError::Io(e.to_string()))?;
        std::fs::create_dir_all(a.telemetry()).map_err(|e| ProviderError::Io(e.to_string()))?;
        let brief_path = a.dir().join("protocol-brief.md");
        let brief = crate::protocol::system_brief(ctx.layout, ctx.agent);
        am_core::fsutil::atomic_write(&brief_path, brief.as_bytes())
            .map_err(|e| ProviderError::Io(e.to_string()))?;

        let word_cmd = ctx
            .command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| "claude".into());
        let mut parts = split_command(&word_cmd);
        if parts.is_empty() {
            parts.push("claude".into());
        }
        let (program, mut args) = resolve_program(&parts.remove(0))?;
        args.extend(parts);
        if self.model_args.trim().is_empty() && self.extra_args.trim().is_empty() {
            if !ctx.agent.model.trim().is_empty() {
                args.push("--model".into());
                args.push(claude_model_arg(&ctx.agent.model));
            }
        } else {
            let normalized = effective_model_value(&ctx.agent.model).map(claude_model_arg);
            let model_opt = normalized.as_deref();
            let (extra_toks, extra_sub) = expand_model_template(&self.extra_args, model_opt);
            let (model_toks, model_sub) = expand_model_template(&self.model_args, model_opt);
            args.extend(model_toks);
            args.extend(extra_toks);
            if !model_sub && !extra_sub {
                if let Some(m) = model_opt {
                    args.push("--model".into());
                    args.push(m.to_owned());
                }
            }
        }
        args.push("--add-dir".into());
        args.push(plain_arg(a.dir()));
        args.push("--add-dir".into());
        args.push(plain_arg(&ctx.layout.floor()));
        args.push("--append-system-prompt-file".into());
        args.push(plain_arg(&brief_path));
        args.push("--settings".into());
        args.push(plain_arg(&settings_path));
        match ctx.agent.permission_mode {
            PermissionMode::Ask => {}
            PermissionMode::AcceptEdits => {
                args.push("--permission-mode".into());
                args.push("acceptEdits".into());
            }
            PermissionMode::Bypass => {
                if self.skip_flag.trim().is_empty() {
                    args.push(CLAUDE_SKIP_FLAG.into());
                } else {
                    args.extend(split_command(&self.skip_flag));
                }
            }
        }
        if ctx.resume {
            match &ctx.session_id {
                Some(id) => {
                    args.push("--resume".into());
                    args.push(id.clone());
                }
                None => args.push("-c".into()),
            }
        }
        let mut env = base_env(ctx);
        let allow_keys = self.allow_api_keys || ctx.agent.allow_api_keys;
        let skip_pairs: Vec<(&str, &str)> = if ctx.agent.permission_mode == PermissionMode::Bypass {
            self.skip_env
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect()
        } else {
            Vec::new()
        };
        merge_provider_env(&mut env, &skip_pairs, &self.cli_env, allow_keys);
        Ok(LaunchSpec {
            program,
            args,
            env,
            env_remove: inherited_env_to_remove(),
        })
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            brief_at_launch: BriefAtLaunch::No,
            bracketed_paste: true,
            hooks: true,
            tokens: TokenSource::Hooks,
            resume: true,
            resume_by_id: true,
            login_check: true,
            screen_detection: true,
            verified: true,
        }
    }

    fn check_login(&self, command: &str, runner: &dyn Runner) -> LoginState {
        let cmd = if command.trim().is_empty() {
            "claude"
        } else {
            command
        };
        crate::provider_login::check_spec(
            crate::provider_login::LoginSpec::JsonLoggedIn(&["auth", "status"]),
            cmd,
            runner,
        )
    }

    fn uses_telemetry(&self) -> bool {
        true
    }

    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        let v: Value = serde_json::from_str(line).ok()?;
        let ev = v.get("ev")?.as_str()?;
        let p = v.get("payload").cloned().unwrap_or(Value::Null);
        match ev {
            "SessionStart" => Some(Telemetry::Session {
                source: p
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("startup")
                    .to_owned(),
                model: p.get("model").and_then(Value::as_str).map(str::to_owned),
                session_id: p
                    .get("session_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            }),
            "UserPromptSubmit" => Some(Telemetry::Prompt {
                text: p.get("prompt").and_then(Value::as_str).map(str::to_owned),
            }),
            "PreToolUse" => Some(Telemetry::Tool {
                name: p
                    .get("tool_name")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned(),
                input: p
                    .get("tool_input")
                    .map(Value::to_string)
                    .unwrap_or_default(),
            }),
            // An Esc interrupt is not a failing tool (M5-R4): it must not feed the storm rule.
            "PostToolUseFailure"
                if p.get("is_interrupt").and_then(Value::as_bool) == Some(true) =>
            {
                None
            }
            "PostToolUseFailure" => Some(Telemetry::ToolDone {
                name: p
                    .get("tool_name")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned(),
                error: true,
            }),
            "PostToolUse" => {
                let resp = p.get("tool_response");
                let error = resp
                    .map(|r| {
                        r.get("is_error").and_then(Value::as_bool).unwrap_or(false)
                            || r.get("error").is_some_and(|e| !e.is_null())
                    })
                    .unwrap_or(false);
                Some(Telemetry::ToolDone {
                    name: p
                        .get("tool_name")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_owned(),
                    error,
                })
            }
            "Stop" => Some(Telemetry::Stop {
                bg_work: parse_stop_bg_work(&p),
            }),
            "statusline" => {
                let cw = p.get("context_window");
                let tin = cw
                    .and_then(|c| c.get("total_input_tokens"))
                    .and_then(Value::as_u64);
                let tout = cw
                    .and_then(|c| c.get("total_output_tokens"))
                    .and_then(Value::as_u64);
                let tokens = match (tin, tout) {
                    (None, None) => None,
                    (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
                };
                Some(Telemetry::Status {
                    tokens,
                    cost_usd: p
                        .get("cost")
                        .and_then(|c| c.get("total_cost_usd"))
                        .and_then(Value::as_f64),
                    context_pct: cw
                        .and_then(|c| c.get("used_percentage"))
                        .and_then(Value::as_f64),
                    model: p
                        .get("model")
                        .and_then(|m| m.get("id"))
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    model_name: p
                        .get("model")
                        .and_then(|m| m.get("display_name"))
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    current_usage: am_core::budget::CallUsage::from_statusline(&p),
                    rate_limits: p
                        .get("rate_limits")
                        .map(am_core::limits::parse_claude_statusline_limits)
                        .unwrap_or_default(),
                })
            }
            _ => None,
        }
    }

    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }

    fn clear_input_verified(&self) -> bool {
        true
    }

    fn cancel_key(&self) -> Vec<u8> {
        crate::provider_registry::resolve_cancel_key(&self.cancel_key, b"\x1b")
    }

    fn cancel_supported(&self) -> bool {
        crate::provider_registry::resolve_cancel_supported(&self.cancel_key, b"\x1b", true)
    }

    fn supports_session_resume(&self) -> bool {
        true
    }
}

/// Parse Claude `Stop` hook `background_tasks` & `session_crons` arrays (`docs/spike-resume.md` §2.4).
/// Either non-empty -> `Active`; both present empty `[]` -> `None`; either missing or non-array -> `Unknown`.
pub(crate) fn parse_stop_bg_work(payload: &Value) -> am_core::sleep::BgWorkState {
    let bt = payload.get("background_tasks").and_then(Value::as_array);
    let sc = payload.get("session_crons").and_then(Value::as_array);
    if bt.is_some_and(|a| !a.is_empty()) || sc.is_some_and(|a| !a.is_empty()) {
        return am_core::sleep::BgWorkState::Active;
    }
    match (bt, sc) {
        (Some(a), Some(b)) if a.is_empty() && b.is_empty() => am_core::sleep::BgWorkState::None,
        _ => am_core::sleep::BgWorkState::Unknown,
    }
}

// ---- generic ----------------------------------------------------------------------------------

pub struct GenericProvider {
    /// Provider name as the user sees it ("antigravity", "custom", ...).
    pub name: String,
}

impl Provider for GenericProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        let cmd = ctx
            .command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| self.name.clone());
        let mut parts = split_command(&cmd);
        if parts.is_empty() {
            return Err(ProviderError::Other("empty launch command".into()));
        }
        let (program, mut args) = resolve_program(&parts.remove(0))?;
        args.extend(parts);
        Ok(LaunchSpec {
            program,
            args,
            env: base_env(ctx),
            env_remove: env_to_remove(false),
        })
    }

    fn uses_telemetry(&self) -> bool {
        false
    }

    fn parse_telemetry(&self, _line: &str) -> Option<Telemetry> {
        None
    }

    fn clear_text(&self) -> Option<&'static str> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupted_tool_is_not_a_failure() {
        let p = ClaudeProvider::default();
        let hit = p.parse_telemetry(
            r#"{"ev":"PostToolUseFailure","payload":{"tool_name":"Bash","is_interrupt":true}}"#,
        );
        assert!(hit.is_none());
        let real =
            p.parse_telemetry(r#"{"ev":"PostToolUseFailure","payload":{"tool_name":"Bash"}}"#);
        assert!(matches!(
            real,
            Some(Telemetry::ToolDone { error: true, .. })
        ));
    }

    #[test]
    fn timed_parse_keeps_time_call_id_error_and_duration() {
        let p = ClaudeProvider::default();
        let pre = p
            .parse_telemetry_timed(
                r#"{"ev":"PreToolUse","t":"2026-11-17T10:00:00.250Z","payload":{"tool_name":"Edit","tool_use_id":"tu1","tool_input":{"file_path":"a.rs"}}}"#,
            )
            .unwrap();
        assert_eq!(pre.t.as_deref(), Some("2026-11-17T10:00:00.250Z"));
        assert_eq!(pre.extra.call_id.as_deref(), Some("tu1"));
        assert_eq!(pre.extra.input.as_ref().unwrap()["file_path"], "a.rs");
        assert!(matches!(pre.item, Some(Telemetry::Tool { .. })));
        let fail = p
            .parse_telemetry_timed(
                r#"{"ev":"PostToolUseFailure","t":"2026-11-17T10:00:01.000Z","payload":{"tool_name":"Bash","tool_use_id":"tu2","error":"exit 1","duration_ms":740}}"#,
            )
            .unwrap();
        assert_eq!(fail.extra.error_text.as_deref(), Some("exit 1"));
        assert_eq!(fail.extra.duration_ms, Some(740));
        assert!(matches!(
            fail.item,
            Some(Telemetry::ToolDone { error: true, .. })
        ));
        // an interrupt is kept for the log but is no state item
        let int = p
            .parse_telemetry_timed(
                r#"{"ev":"PostToolUseFailure","t":"2026-11-17T10:00:02.000Z","payload":{"tool_name":"Bash","is_interrupt":true}}"#,
            )
            .unwrap();
        assert!(int.item.is_none() && int.extra.interrupt);
        assert!(p.parse_telemetry_timed("garbage").is_none());
        assert!(p
            .parse_telemetry_timed(r#"{"ev":"Other","payload":{}}"#)
            .is_none());
        // a line without a time still parses
        assert!(p
            .parse_telemetry_timed(r#"{"ev":"Stop","payload":{}}"#)
            .unwrap()
            .t
            .is_none());
    }

    #[test]
    fn api_credentials_are_always_stripped_from_child_env() {
        let v = inherited_env_to_remove();
        assert!(v.iter().any(|k| k == "ANTHROPIC_API_KEY"));
        assert!(v.iter().any(|k| k == "ANTHROPIC_AUTH_TOKEN"));
        assert!(should_strip_env("ANTHROPIC_API_KEY"));
        assert!(should_strip_env("anthropic_auth_token"));
        assert!(should_strip_env("CLAUDE_CODE_SSE_PORT"));
        assert!(!should_strip_env("PATH"));
        assert!(!should_strip_env("ANTHROPIC_BASE_URL"));
    }

    /// M4: any inherited `*_API_KEY` goes, not only five names; a probe never sees the sentinel.
    #[test]
    fn every_inherited_api_key_variable_is_stripped_from_a_probe() {
        for name in [
            "OPENROUTER_API_KEY",
            "ACME_NEW_VENDOR_API_KEY",
            "lower_vendor_apikey",
            "API_KEY",
        ] {
            assert!(is_api_credential_var(name), "{name}");
            assert!(should_strip_env(name), "{name}");
        }
        assert!(!is_api_credential_var("GITHUB_TOKEN"));
        assert!(!is_api_credential_var("API_KEYBOARD"));
        let sentinel = "sentinel-fixlimits-4f1e9c2a77";
        std::env::set_var("AM_FIXLIMITS_PROBE_API_KEY", sentinel);
        std::env::set_var("OPENROUTER_API_KEY", sentinel);
        assert!(env_to_remove(false)
            .iter()
            .any(|k| k == "AM_FIXLIMITS_PROBE_API_KEY"));
        // the per-agent opt-out keeps keys, but never the parent Claude session variables
        assert!(!env_to_remove(true)
            .iter()
            .any(|k| k == "AM_FIXLIMITS_PROBE_API_KEY" || k == "OPENROUTER_API_KEY"));
        let mut c = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args([
                "/C",
                "echo [%AM_FIXLIMITS_PROBE_API_KEY%][%OPENROUTER_API_KEY%]",
            ]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args([
                "-c",
                "echo [$AM_FIXLIMITS_PROBE_API_KEY][$OPENROUTER_API_KEY]",
            ]);
            c
        };
        strip_provider_env(&mut c);
        let out = c.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(!text.contains(sentinel), "{text}");
        std::env::remove_var("AM_FIXLIMITS_PROBE_API_KEY");
        std::env::remove_var("OPENROUTER_API_KEY");
    }

    fn rec(model: &str, mode: PermissionMode) -> AgentRecord {
        AgentRecord {
            id: "bob".into(),
            name: "Bob".into(),
            cwd: PathBuf::from("."),
            provider: "claude".into(),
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

    #[test]
    fn model_names() {
        assert_eq!(claude_model_arg("opus-5.5"), "claude-opus-5-5");
        assert_eq!(claude_model_arg("opus-5.6"), "claude-opus-5-6");
        assert_eq!(claude_model_arg("opus-5"), "claude-opus-5");
        assert_eq!(claude_model_arg("sonnet-5.6"), "claude-sonnet-5-6");
        assert_eq!(claude_model_arg("fable-5.2"), "claude-fable-5-2");
        assert_eq!(claude_model_arg("sonnet"), "sonnet");
        assert_eq!(claude_model_arg("claude-haiku-5-5"), "claude-haiku-5-5");
    }

    #[test]
    fn split() {
        assert_eq!(split_command(r#"a "b c" d"#), vec!["a", "b c", "d"]);
        assert_eq!(split_command("  "), Vec::<String>::new());
        assert_eq!(
            split_command(r#""C:\Program Files\x.exe" -y"#),
            vec![r"C:\Program Files\x.exe", "-y"]
        );
    }

    #[test]
    fn settings_have_all_hooks_and_forward_slashes() {
        let j = claude_settings_json(Path::new(r"C:\Program Files\am\agent-monitor.exe"));
        for k in [
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "Stop",
        ] {
            assert!(j["hooks"][k].is_array(), "{k}");
        }
        let cmd = j["statusLine"]["command"].as_str().unwrap();
        assert!(cmd.contains("C:/Program Files/am/agent-monitor.exe"));
        assert!(cmd.ends_with("hook statusline"));
    }

    #[test]
    fn telemetry_parsing_matches_spike_fields() {
        let p = ClaudeProvider::default();
        let line = |ev: &str, payload: Value| json!({"ev": ev, "payload": payload}).to_string();
        assert_eq!(
            p.parse_telemetry(&line(
                "SessionStart",
                json!({"source":"clear","model":"claude-haiku-5-5","session_id":"s1"})
            )),
            Some(Telemetry::Session {
                source: "clear".into(),
                model: Some("claude-haiku-5-5".into()),
                session_id: Some("s1".into())
            })
        );
        assert_eq!(
            p.parse_telemetry(&line("UserPromptSubmit", json!({}))),
            Some(Telemetry::Prompt { text: None })
        );
        assert_eq!(
            p.parse_telemetry(&line("UserPromptSubmit", json!({"prompt":"hello BR-1"}))),
            Some(Telemetry::Prompt {
                text: Some("hello BR-1".into())
            })
        );
        assert_eq!(
            p.parse_telemetry(&line("Stop", json!({}))),
            Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::Unknown,
            })
        );
        assert_eq!(
            p.parse_telemetry(&line(
                "Stop",
                json!({"background_tasks": [], "session_crons": []})
            )),
            Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::None,
            })
        );
        assert_eq!(
            p.parse_telemetry(&line(
                "Stop",
                json!({"background_tasks": [{"id": "b1", "status": "running"}], "session_crons": []})
            )),
            Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::Active,
            })
        );
        assert_eq!(
            p.parse_telemetry(&line(
                "Stop",
                json!({"background_tasks": [], "session_crons": [{"id": "c1"}]})
            )),
            Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::Active,
            })
        );
        assert_eq!(
            p.parse_telemetry(&line(
                "Stop",
                json!({"background_tasks": [], "session_crons": null})
            )),
            Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::Unknown,
            })
        );
        assert_eq!(
            p.parse_telemetry(&line("Stop", json!({"background_tasks": [{"id": "b1"}]}))),
            Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::Active,
            })
        );
        assert_eq!(
            p.parse_telemetry(&line("PreToolUse", json!({"tool_name":"Bash"}))),
            Some(Telemetry::Tool {
                name: "Bash".into(),
                input: String::new(),
            })
        );
        assert_eq!(
            p.parse_telemetry(&line(
                "PostToolUse",
                json!({"tool_name":"Bash","tool_response":{"stdout":"hi"}})
            )),
            Some(Telemetry::ToolDone {
                name: "Bash".into(),
                error: false
            })
        );
        let st = p
            .parse_telemetry(&line(
                "statusline",
                json!({"model":{"id":"claude-haiku-5-5"},"cost":{"total_cost_usd":0.007},
                       "context_window":{"total_input_tokens":64592,"total_output_tokens":7,"used_percentage":6}}),
            ))
            .unwrap();
        assert_eq!(
            st,
            Telemetry::Status {
                tokens: Some(64599),
                cost_usd: Some(0.007),
                context_pct: Some(6.0),
                model: Some("claude-haiku-5-5".into()),
                model_name: None,
                current_usage: None,
                rate_limits: vec![],
            }
        );
        // null context % before the first reply
        let st0 = p
            .parse_telemetry(&line(
                "statusline",
                json!({"context_window":{"used_percentage":null}}),
            ))
            .unwrap();
        assert!(matches!(
            st0,
            Telemetry::Status {
                context_pct: None,
                tokens: None,
                ..
            }
        ));
        assert_eq!(p.parse_telemetry("garbage"), None);
        assert_eq!(p.parse_telemetry(&line("Other", json!({}))), None);
    }

    #[test]
    fn claude_launch_line() {
        let dir = std::env::temp_dir().join(format!("am-eng-prov-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let layout = FloorLayout::new(&dir);
        let a = rec("opus-5.5", PermissionMode::AcceptEdits);
        std::fs::create_dir_all(layout.agent("bob").dir()).unwrap();
        // use a fake `claude` command that exists everywhere
        let cmd = if cfg!(windows) { "cmd.exe" } else { "sh" };
        let ctx = LaunchCtx {
            layout: &layout,
            agent: &a,
            resume: true,
            command: Some(cmd.into()),
            hook_exe: Path::new("agent-monitor"),
            session_id: Some("sess-1".into()),
        };
        let spec = ClaudeProvider::default().launch(&ctx).unwrap();
        let args = spec.args.join(" ");
        assert!(args.contains("--model claude-opus-5-5"), "{args}");
        for model in ["opus-5.6", "sonnet-5.6"] {
            let agent = rec(model, PermissionMode::AcceptEdits);
            let launch = LaunchCtx {
                agent: &agent,
                command: ctx.command.clone(),
                session_id: ctx.session_id.clone(),
                ..ctx
            };
            let spec = ClaudeProvider::default().launch(&launch).unwrap();
            let expected = format!("claude-{}", model.replace('.', "-"));
            assert!(spec
                .args
                .windows(2)
                .any(|a| a[0] == "--model" && a[1] == expected));
        }

        assert!(args.contains("--permission-mode acceptEdits"));
        assert!(args.contains("--resume sess-1"));
        assert!(args.contains("--settings"));
        assert!(args.contains("--append-system-prompt-file"));
        assert!(layout.agent("bob").provider_settings().exists());
        assert!(spec.env.iter().any(|(k, v)| k == "AGENT_ID" && v == "bob"));
        let resume_cont = LaunchCtx {
            session_id: None,
            ..ctx
        };
        assert!(ClaudeProvider::default()
            .launch(&resume_cont)
            .unwrap()
            .args
            .contains(&"-c".to_string()));
    }

    #[test]
    fn plain_arg_strips_the_verbatim_prefix() {
        assert_eq!(plain_arg(Path::new(r"\\?\D:\a\b")), r"D:\a\b");
        assert_eq!(
            plain_arg(Path::new(r"\\?\UNC\srv\share\x")),
            r"\\srv\share\x"
        );
        assert_eq!(plain_arg(Path::new(r"D:\a\b")), r"D:\a\b");
        assert_eq!(plain_arg(Path::new("/home/a")), "/home/a");
    }

    #[test]
    fn claude_launch_paths_have_no_verbatim_prefix() {
        // The `\\?\` form made Claude Code stop at "Adding a new directory" (spike 2026-11-19).
        let base = std::env::temp_dir().join(format!("am-eng-plain-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let root = if cfg!(windows) {
            PathBuf::from(format!(r"\\?\{}", base.display()))
        } else {
            base.clone()
        };
        let layout = FloorLayout::new(&root);
        std::fs::create_dir_all(layout.agent("bob").dir()).unwrap();
        let a = rec("opus-5.5", PermissionMode::Bypass);
        let cmd = if cfg!(windows) { "cmd.exe" } else { "sh" };
        let ctx = LaunchCtx {
            layout: &layout,
            agent: &a,
            resume: false,
            command: Some(cmd.into()),
            hook_exe: Path::new("agent-monitor"),
            session_id: None,
        };
        let spec = ClaudeProvider::default().launch(&ctx).unwrap();
        let n = spec.args.iter().filter(|a| *a == "--add-dir").count();
        assert_eq!(n, 2);
        for a in &spec.args {
            assert!(!a.starts_with(r"\\?\"), "verbatim prefix left in {a}");
        }
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn generic_launch_uses_command_or_name() {
        let base = std::env::temp_dir().join(format!("am-eng-generic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let layout = FloorLayout::new(&base);
        let a = rec("m", PermissionMode::Ask);
        let cmd = if cfg!(windows) { "cmd.exe /k" } else { "sh -i" };
        let ctx = LaunchCtx {
            layout: &layout,
            agent: &a,
            resume: false,
            command: Some(cmd.into()),
            hook_exe: Path::new("x"),
            session_id: None,
        };
        let spec = GenericProvider {
            name: "custom".into(),
        }
        .launch(&ctx)
        .unwrap();
        assert_eq!(spec.args.len(), 1);
        let none = LaunchCtx {
            command: Some("definitely-not-a-real-cli-xyz".into()),
            ..ctx
        };
        assert!(matches!(
            GenericProvider {
                name: "custom".into()
            }
            .launch(&none),
            Err(ProviderError::NotFound(_))
        ));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn effective_model_value_treats_sentinels_as_none_and_keeps_auto() {
        assert_eq!(effective_model_value(""), None);
        assert_eq!(effective_model_value("   "), None);
        assert_eq!(effective_model_value("provider default"), None);
        assert_eq!(effective_model_value(" Provider Default "), None);
        assert_eq!(effective_model_value("(set in the command)"), None);
        assert_eq!(effective_model_value("auto"), Some("auto"));
        assert_eq!(
            effective_model_value(" opencode-go/claude-sonnet-5-5 "),
            Some("opencode-go/claude-sonnet-5-5")
        );
    }

    #[test]
    fn expand_model_template_replaces_models_before_model_and_drops_dangling_flags() {
        // `$models` replaced before `$model` (no trailing `s`).
        assert_eq!(
            expand_model_template(
                "mini --model $models",
                Some("opencode-go/claude-sonnet-5-5")
            ),
            (
                vec![
                    "mini".to_owned(),
                    "--model".to_owned(),
                    "opencode-go/claude-sonnet-5-5".to_owned(),
                ],
                true
            )
        );
        // Inline `=$models` and `$model`.
        assert_eq!(
            expand_model_template("--model=$models --alt=$model", Some("m1")),
            (vec!["--model=m1".to_owned(), "--alt=m1".to_owned()], true)
        );
        // Model name with spaces stays one argv element.
        assert_eq!(
            expand_model_template("--model $models", Some("My Model 1")),
            (vec!["--model".to_owned(), "My Model 1".to_owned()], true)
        );
        // `None` drops dangling preceding flag and keeps non-placeholder tokens like `mini`.
        assert_eq!(
            expand_model_template("mini --model $models", None),
            (vec!["mini".to_owned()], true)
        );
        // `None` drops inline placeholder token without dropping previous unrelated flag.
        assert_eq!(
            expand_model_template("mini --model=$models --agent build", None),
            (
                vec!["mini".to_owned(), "--agent".to_owned(), "build".to_owned()],
                true
            )
        );
        // No placeholder returns tokens as-is with handled = false.
        assert_eq!(
            expand_model_template("--agent build", Some("m1")),
            (vec!["--agent".to_owned(), "build".to_owned()], false)
        );
    }

    /// M27.8: any `*_TOKEN` is stripped like an API key, except the git/GitHub allowlist.
    #[test]
    fn token_variables_are_stripped_except_the_allowlist() {
        for name in [
            "FOO_TOKEN",
            "foo_token",
            "NPM_TOKEN",
            "HF_TOKEN",
            "ZZ_TEST_TOKEN",
            "TOKEN",
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ] {
            assert!(should_strip_env(name), "{name} must be stripped");
        }
        for name in [
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "gh_enterprise_token",
            "GITHUB_ENTERPRISE_TOKEN",
            "COPILOT_GITHUB_TOKEN",
            "TOKENIZERS_PARALLELISM",
            "TOKEN_COUNT",
            "PATH",
        ] {
            assert!(!should_strip_env(name), "{name} must stay");
        }
        std::env::set_var("AM_M27_PROBE_TOKEN", "x");
        std::env::set_var("GITHUB_TOKEN", "x");
        assert!(env_to_remove(false)
            .iter()
            .any(|k| k == "AM_M27_PROBE_TOKEN"));
        assert!(!env_to_remove(false).iter().any(|k| k == "GITHUB_TOKEN"));
        // the per-agent opt-out keeps tokens too
        assert!(!env_to_remove(true)
            .iter()
            .any(|k| k == "AM_M27_PROBE_TOKEN"));
        std::env::remove_var("AM_M27_PROBE_TOKEN");
        std::env::remove_var("GITHUB_TOKEN");
    }

    #[test]
    fn merge_provider_env_blocks_tokens_unless_opted_out() {
        let mut cli = BTreeMap::new();
        cli.insert("FOO_TOKEN".to_owned(), "t".to_owned());
        cli.insert("GH_TOKEN".to_owned(), "g".to_owned());
        let mut base = Vec::new();
        merge_provider_env(&mut base, &[], &cli, false);
        assert_eq!(base, vec![("GH_TOKEN".to_owned(), "g".to_owned())]);
        let mut base = Vec::new();
        merge_provider_env(&mut base, &[], &cli, true);
        assert_eq!(base.len(), 2);
    }

    /// Evidence for M27.8 (plan 6.2): every provider's own login check gives the same answer
    /// with a `*_TOKEN` sentinel set. Run with `--ignored --nocapture`; prints pass or fail only,
    /// never a value or an account detail.
    #[test]
    #[ignore = "needs the provider CLIs installed; run by hand for docs/test-report-m27.md"]
    fn login_checks_are_unchanged_by_a_token_sentinel() {
        use crate::provider_login::check_install_login;
        let rows = [
            ("claude", "claude", "claude auth status"),
            ("antigravity", "agy", "agy models"),
            ("opencode", "opencode", "opencode auth list"),
            ("codex", "codex", "codex login status"),
            ("cursor", "cursor-agent", "cursor-agent status"),
        ];
        let mut all = true;
        for (name, cmd, login) in rows {
            let base = check_install_login(false, cmd, login, false, name == "opencode", true);
            std::env::set_var("ZZ_TEST_TOKEN", "sentinel-m27");
            let with = check_install_login(false, cmd, login, false, name == "opencode", true);
            std::env::remove_var("ZZ_TEST_TOKEN");
            let same = base.state == with.state;
            all &= same;
            println!(
                "LOGIN-EVIDENCE {name}: {} (state {:?})",
                if same { "pass" } else { "fail" },
                with.state
            );
        }
        assert!(all);
    }

    #[test]
    fn merge_provider_env_enforces_precedence_and_guardrails() {
        let mut base = vec![
            ("AGENT_ID".to_owned(), "bob".to_owned()),
            ("FLOOR_ROOT".to_owned(), "/floor".to_owned()),
        ];
        // No-op when both are empty.
        let before = base.clone();
        merge_provider_env(&mut base, &[], &BTreeMap::new(), false);
        assert_eq!(base, before);

        let skip = [("OPENCODE_CONFIG_CONTENT", r#"{"permission":"allow"}"#)];
        let mut cli = BTreeMap::new();
        cli.insert(
            "OPENCODE_CONFIG_CONTENT".into(),
            r#"{"permission":"allow","theme":"dark"}"#.into(),
        );
        cli.insert("CUSTOM_VAR".into(), "hello".into());
        // Attempted clobbers / forbidden vars:
        cli.insert("AGENT_ID".into(), "evil".into());
        cli.insert("floor_root".into(), "/evil".into());
        cli.insert("CLAUDECODE".into(), "1".into());
        cli.insert("CLAUDE_CODE_SSE_PORT".into(), "9999".into());
        cli.insert("AI_AGENT".into(), "parent".into());
        cli.insert("OPENAI_API_KEY".into(), "sk-blocked".into());
        cli.insert("ANTHROPIC_API_KEY".into(), "ak-blocked".into());

        merge_provider_env(&mut base, &skip, &cli, false);
        assert_eq!(
            base,
            vec![
                ("AGENT_ID".to_owned(), "bob".to_owned()),
                ("FLOOR_ROOT".to_owned(), "/floor".to_owned()),
                (
                    "OPENCODE_CONFIG_CONTENT".to_owned(),
                    r#"{"permission":"allow","theme":"dark"}"#.to_owned()
                ),
                ("CUSTOM_VAR".to_owned(), "hello".to_owned()),
            ]
        );

        // When allow_api_keys is true, API keys are permitted, while harness/parent Claude vars stay blocked.
        let mut opted_in = vec![("AGENT_ID".to_owned(), "bob".to_owned())];
        merge_provider_env(&mut opted_in, &[], &cli, true);
        assert!(opted_in
            .iter()
            .any(|(k, v)| k == "OPENAI_API_KEY" && v == "sk-blocked"));
        assert!(opted_in
            .iter()
            .any(|(k, v)| k == "ANTHROPIC_API_KEY" && v == "ak-blocked"));
        assert!(!opted_in.iter().any(|(k, _)| k == "CLAUDECODE"));
        assert_eq!(
            opted_in.iter().find(|(k, _)| k == "AGENT_ID").unwrap().1,
            "bob"
        );
    }

    #[test]
    fn claude_provider_supports_model_args_and_cli_env_without_duplicate_model_flag() {
        let dir = std::env::temp_dir().join(format!("am-eng-claude-m15-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let layout = FloorLayout::new(&dir);
        let a = rec("opus-5.5", PermissionMode::Bypass);
        std::fs::create_dir_all(layout.agent("bob").dir()).unwrap();
        let cmd = if cfg!(windows) { "cmd.exe" } else { "sh" };
        let ctx = LaunchCtx {
            layout: &layout,
            agent: &a,
            resume: false,
            command: Some(cmd.into()),
            hook_exe: Path::new("agent-monitor"),
            session_id: None,
        };

        let mut cli_env = BTreeMap::new();
        cli_env.insert("FOO".into(), "bar".into());
        cli_env.insert("OPENAI_API_KEY".into(), "blocked".into());
        let mut skip_env = BTreeMap::new();
        skip_env.insert("SKIP_FLAG_ENV".into(), "1".into());

        let prov = ClaudeProvider {
            skip_flag: String::new(),
            model_args: "--model=$models --effort high".into(),
            extra_args: "--verbose".into(),
            cli_env,
            skip_env,
            allow_api_keys: false,
            cancel_key: String::new(),
        };
        let spec = prov.launch(&ctx).unwrap();
        assert_eq!(
            spec.args
                .iter()
                .filter(|a| a.starts_with("--model"))
                .count(),
            1,
            "args: {:?}",
            spec.args
        );
        assert!(spec.args.contains(&"--model=claude-opus-5-5".to_owned()));
        assert!(spec.args.contains(&"--effort".to_owned()));
        assert!(spec.args.contains(&"--verbose".to_owned()));
        assert!(spec.env.iter().any(|(k, v)| k == "FOO" && v == "bar"));
        assert!(spec
            .env
            .iter()
            .any(|(k, v)| k == "SKIP_FLAG_ENV" && v == "1"));
        assert!(!spec.env.iter().any(|(k, _)| k == "OPENAI_API_KEY"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
