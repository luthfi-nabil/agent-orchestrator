//! `model` part: providers (moved out of `model.rs`, M9-F01).

use super::*;

pub use am_core::{format_env_lines, parse_env_lines};

// ---- providers (milestone 2, plan 3.7) -----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginState {
    LoggedIn,
    NotLoggedIn,
    /// The check ran but its output was not recognised.
    Unverified,
    /// Custom commands have no login check.
    NoCheck,
    NotInstalled,
}

impl LoginState {
    pub fn label(&self) -> &'static str {
        match self {
            Self::LoggedIn => "logged in",
            Self::NotLoggedIn => "not logged in",
            Self::Unverified => "login unverified",
            Self::NoCheck => "no login check",
            Self::NotInstalled => "not installed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BriefResult {
    Confirmed(String),
    Unconfirmed(String),
    NotRun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterLevel {
    Verified,
    Partly,
    DocsOnly,
    Generic,
}

impl AdapterLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Partly => "partly verified",
            Self::DocsOnly => "from docs only",
            Self::Generic => "generic",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cap {
    Yes(String),
    No(String),
    Unverified(String),
}

/// What the Providers screen edits (saved to `app.json`, plan 2.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub provider: Provider,
    pub command: String,
    pub skip_flag: String,
    pub default_model: String,
    /// Whether the default was explicitly chosen by the user (Codex).
    pub default_model_explicit: bool,
    /// The user's own model list; empty = the built-in list of the provider (`am_core::models`).
    pub models: Vec<String>,
    /// Programmable model argument template (`$models` / `$model`), e.g. `mini --model $models`.
    pub model_args: String,
    pub extra_args: String,
    pub login_command: String,
    /// How a Steer reaches a busy agent (plan 3.10, M6-F03).
    pub mid_turn: MidTurn,
    /// Bytes sent after Enter when joining, as a key name ("alt+m"); empty for none.
    pub send_key: String,
    /// Key sent once to cancel a running turn (`esc`, `ctrl+c`, `alt+k`, `none`, or empty, M23a).
    pub cancel_key: String,
    /// Skills folder inside the agent folder; empty = what the app found for this CLI (M9-B08).
    pub skills_dir: String,
    /// Environment variables always applied to this provider (`KEY -> VALUE`).
    pub cli_env: std::collections::BTreeMap<String, String>,
    /// Environment variables applied only when skipping permissions (`KEY -> VALUE`).
    pub skip_env: std::collections::BTreeMap<String, String>,
}

impl ProviderConfig {
    pub fn defaults(p: Provider) -> Self {
        Self {
            provider: p,
            command: p.default_command().into(),
            skip_flag: p.default_flag().into(),
            default_model: p.default_models().first().cloned().unwrap_or_default(),
            default_model_explicit: false,
            models: Vec::new(),
            model_args: p.default_model_args().into(),
            extra_args: String::new(),
            login_command: p.default_login_command().into(),
            mid_turn: p.default_mid_turn(),
            send_key: p.default_send_key().into(),
            cancel_key: if p.cancel_verified_builtin() {
                p.default_cancel_key().into()
            } else {
                String::new()
            },
            skills_dir: String::new(),
            cli_env: std::collections::BTreeMap::new(),
            skip_env: p.default_skip_env(),
        }
    }

    /// True when `cancel_key` is a non-empty valid key spec (`esc`, `ctrl+<a..z>`, `alt+<k>`, etc.).
    pub fn cancel_key_valid(s: &str) -> bool {
        let t = s.trim();
        let l = t.to_ascii_lowercase();
        if l.is_empty() || l == "none" || l == "off" {
            return false;
        }
        if let Some(c) = l.strip_prefix("ctrl+") {
            let b = c.as_bytes();
            return b.len() == 1 && b[0].is_ascii_lowercase();
        }
        true
    }

    /// Where this provider reads skills, the support level and the note of the check.
    pub fn skills_plan(&self) -> am_core::skills::SkillsPlan {
        am_core::skills::plan_for(self.provider.id(), &self.skills_dir)
    }
}

/// "During a turn (Steer)": type into the running turn, or interrupt first (plan 3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidTurn {
    Join,
    Interrupt,
}

impl MidTurn {
    pub fn label(self) -> &'static str {
        match self {
            Self::Join => "Join the running turn",
            Self::Interrupt => "Interrupt, then send",
        }
    }
}

/// Kind of an attachment chip (plan 3.10 "Kinds").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttKind {
    Image,
    File,
    Folder,
    /// A voice recording kept with the message (milestone 10): not passed to the agent.
    Audio,
}

impl AttKind {
    /// `image` for a known picture extension, `folder` for a directory, else `file`.
    pub fn of_path(p: &std::path::Path) -> Self {
        if p.is_dir() {
            return Self::Folder;
        }
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Self::Image,
            _ => Self::File,
        }
    }
}

/// Why a Steer waits (shown under the composer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteerHold {
    PermissionPrompt,
    Typing,
}

/// What the engine said about a composer message.
#[derive(Debug, Clone, PartialEq)]
pub enum ComposerNote {
    /// Nothing was queued: a limit, a missing path or a Steer refusal.
    Refused { reason: String, steer: bool },
    Queued {
        steer: bool,
        attachments: usize,
        wake_note: Option<String>,
    },
    /// A Steer could not be typed; the text goes back into the box.
    SteerFailed { text: String, reason: String },
    /// A running turn was cancelled via `CancelTurn` (M23a).
    TurnCancelled {
        item: Option<String>,
        can_resend: bool,
        text: Option<String>,
        attachments: Vec<AttachDraft>,
        input_warning: Option<String>,
    },
    /// Answer to `ResendCancelled` for a cancelled user prompt: put text & attachments back in
    /// the composer box to edit before sending (M23a section 11 answer 1).
    PromptRestored {
        text: String,
        attachments: Vec<AttachDraft>,
    },
    /// `CancelTurn` was refused before sending any key (M23a).
    CancelRefused { reason: String },
    /// `CancelTurn` sent the key once, but the turn did not stop within timeout (M23a).
    CancelFailed { reason: String },
}

/// An attachment as the composer holds it (a path on the user's disk) or as a queue item shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct AttachDraft {
    pub kind: AttKind,
    pub name: String,
    pub path: String,
    /// Bytes; `None` for a folder (or a path that is gone).
    pub size: Option<u64>,
    pub pasted: bool,
}

#[derive(Debug, Clone)]
pub struct ProviderInfo {
    pub cfg: ProviderConfig,
    pub version: Option<String>,
    /// Where the command was found on PATH.
    pub path: Option<String>,
    pub login: LoginState,
    pub login_detail: String,
    pub brief: BriefResult,
    pub adapter: AdapterLevel,
    /// Agents (all floors) using this provider.
    pub agents: u32,
    pub models: Vec<String>,
    pub caps: Vec<(String, Cap)>,
    /// How the brief reaches the CLI, e.g. "--prompt-interactive".
    pub brief_how: String,
    pub login_running: bool,
    /// Set while a brief test runs: the one-time code.
    pub brief_running: Option<String>,
    pub checked_at: String,
    /// True when the effective cancel key matches the provider's verified built-in key (M23a).
    pub cancel_verified: bool,
    /// True when Cancel is enabled for this provider (verified built-in or user-set key, M23a).
    pub cancel_enabled: bool,
    /// True when the provider supports explicit resume by per-agent session/conversation ID (M23b).
    pub resume_by_id: bool,
    /// State of the "Refresh models" button and the line under it (HF-Model-Refresh).
    pub models_refresh: ModelsRefresh,
}

/// "Refresh models" state of one provider (HFM-1, HFM-4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelsRefresh {
    /// The list command is running ("Refreshing…", button disabled).
    pub running: bool,
    /// Result line: "N models · M new · refreshed HH:MM" or "Command failed: … (kept cached list)".
    pub note: String,
    /// The last refresh failed (the note is shown as a warning).
    pub failed: bool,
}

impl ModelsRefresh {
    /// The note of a provider whose CLI has no list command.
    pub const BUILT_IN_NOTE: &'static str = "Built-in list (this CLI has no model list command)";

    /// The note of a finished refresh.
    pub fn done(total: usize, new_count: usize, at: &str) -> Self {
        Self {
            running: false,
            note: format!("{total} models · {new_count} new · refreshed {at}"),
            failed: false,
        }
    }

    pub fn claude_done(total: usize, new_count: usize) -> Self {
        Self {
            running: false,
            note: format!("{total} models · {new_count} new · from Claude Code cache"),
            failed: false,
        }
    }

    /// The note of a failed refresh (the previous list stays).
    pub fn failure(reason: &str) -> Self {
        Self {
            running: false,
            note: format!("Command failed: {reason} (kept cached list)"),
            failed: true,
        }
    }
}

impl ProviderInfo {
    /// This provider has a model list source, so "Refresh models" works.
    pub fn can_refresh_models(&self) -> bool {
        am_engine::model_refresh::supports_refresh(self.cfg.provider.id())
    }

    /// The default model is chosen but is no longer in the list (shown "(not in latest list)").
    pub fn default_not_in_list(&self) -> bool {
        let d = self.cfg.default_model.trim();
        self.can_refresh_models()
            && !d.is_empty()
            && !self.models.iter().any(|m| m.eq_ignore_ascii_case(d))
    }

    /// Recompute `cancel_verified` and `cancel_enabled` from `self.cfg` (M23a).
    pub fn sync_cancel(&mut self) {
        let p = self.cfg.provider;
        let k = self.cfg.cancel_key.trim();
        let enabled = ProviderConfig::cancel_key_valid(k);
        let verified = enabled
            && p.cancel_verified_builtin()
            && k.eq_ignore_ascii_case(p.default_cancel_key());
        self.cancel_enabled = enabled;
        self.cancel_verified = verified;
    }

    pub fn installed(&self) -> bool {
        self.login != LoginState::NotInstalled
    }

    /// A new agent on this provider may start (not-logged-in blocks it, plan 3.7).
    pub fn can_start(&self) -> bool {
        self.login != LoginState::NotLoggedIn && self.login != LoginState::NotInstalled
    }
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum ProviderCmd {
    CheckAll,
    TestLogin(Provider),
    /// Run the provider's model list command now (HF-Model-Refresh).
    RefreshModels(Provider),
    /// Refresh the models of every provider that has a list command.
    RefreshAllModels,
    TestBrief(Provider),
    Save(ProviderConfig),
    Reset(Provider),
    /// Open the CLI's own login in a terminal pane.
    LoginInTerminal(Provider),
}

// ---- skip permissions per provider and model (milestone 13, Feature 21) ---------------------------

/// Saved skip-permission values, `provider id -> model -> skip`. A pair with no saved value is
/// skip (F21.2, F21.4), so an empty map means "everything on".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkipSettings {
    map: std::collections::BTreeMap<String, std::collections::BTreeMap<String, bool>>,
}

impl SkipSettings {
    pub fn from_map(
        map: std::collections::BTreeMap<String, std::collections::BTreeMap<String, bool>>,
    ) -> Self {
        Self { map }
    }

    pub fn get(&self, provider: Provider, model: &str) -> bool {
        self.map
            .get(provider.id())
            .and_then(|m| m.get(model.trim()))
            .copied()
            .unwrap_or(true)
    }

    pub fn set(&mut self, provider: Provider, model: &str, skip: bool) {
        self.map
            .entry(provider.id().to_string())
            .or_default()
            .insert(model.trim().to_string(), skip);
    }

    /// Models with a saved value for this provider.
    pub fn saved_models(&self, provider: Provider) -> Vec<String> {
        self.map
            .get(provider.id())
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// The value an agent resolves to now: its own override, else the provider/model value. An
    /// empty model is looked up under the provider's default model (plan-m13.md 2.1).
    pub fn effective(
        &self,
        provider: Provider,
        model: &str,
        default_model: &str,
        skip_override: Option<bool>,
    ) -> bool {
        skip_override.unwrap_or_else(|| self.get(provider, model_key(model, default_model)))
    }
}

/// Saved "Ignore limit" values, `provider id -> model -> ignore` (board L1). A pair with no saved
/// value is off: an agent whose model has reached its usage limit is not started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IgnoreLimitSettings {
    map: std::collections::BTreeMap<String, std::collections::BTreeMap<String, bool>>,
}

impl IgnoreLimitSettings {
    pub fn from_map(
        map: std::collections::BTreeMap<String, std::collections::BTreeMap<String, bool>>,
    ) -> Self {
        Self { map }
    }

    pub fn get(&self, provider: Provider, model: &str) -> bool {
        self.map
            .get(provider.id())
            .and_then(|m| m.get(model.trim()))
            .copied()
            .unwrap_or(false)
    }

    pub fn set(&mut self, provider: Provider, model: &str, ignore: bool) {
        self.map
            .entry(provider.id().to_string())
            .or_default()
            .insert(model.trim().to_string(), ignore);
    }
}

/// The key an agent's model is stored under: the model, else the provider's default model.
pub fn model_key<'a>(model: &'a str, default_model: &'a str) -> &'a str {
    let m = model.trim();
    if m.is_empty() {
        default_model.trim()
    } else {
        m
    }
}

/// The rows of the Providers screen's skip section for one provider: known models, the default
/// model setting, models with a saved value and models agents use; sorted, no repeats. `custom`
/// has one row with the empty key.
pub fn skip_rows(
    provider: Provider,
    known: &[String],
    default_model: &str,
    saved: &[String],
    in_use: &[String],
) -> Vec<String> {
    if provider == Provider::Custom {
        return vec![String::new()];
    }
    let mut v: Vec<String> = known
        .iter()
        .map(String::as_str)
        .chain(std::iter::once(default_model))
        .chain(saved.iter().map(String::as_str))
        .chain(in_use.iter().map(String::as_str))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    v.sort();
    v.dedup();
    v
}
