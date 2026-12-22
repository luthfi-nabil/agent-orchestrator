//! View-model types the UI renders. The engine adapter (see `bridge.rs`) maps
//! `am-engine` data into these; the UI never reads floor files itself.

use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    Active,
    Idle,
    Paused,
    Archived,
}

impl AgentState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Idle => "idle",
            Self::Paused => "paused",
            Self::Archived => "archived",
        }
    }
}

/// Unified reason why an unarchived agent is currently stopped (M23b-F01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    Sleeping,
    HandedOff,
    BreakerStop,
    LimitRefused,
    NotLoggedIn,
    StartFailed,
    BackgroundDeferred,
    Exited,
}

impl StopReason {
    /// True when the agent was intentionally kept stopped (not a crash or startup failure).
    pub fn is_intentional(self) -> bool {
        matches!(
            self,
            Self::Sleeping
                | Self::HandedOff
                | Self::BreakerStop
                | Self::LimitRefused
                | Self::BackgroundDeferred
        )
    }

    /// True when the agent failed to start (used so tab failure badges ignore intentional stops).
    pub fn is_failure(self) -> bool {
        matches!(self, Self::NotLoggedIn | Self::StartFailed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    Lead,
    Agent,
    Temp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Provider {
    #[default]
    ClaudeCode,
    Antigravity,
    Gemini,
    OpenCode,
    OpenCodeGo,
    Codex,
    Cursor,
    Custom,
}

impl Provider {
    pub const ALL: [Provider; 8] = [
        Provider::ClaudeCode,
        Provider::Antigravity,
        Provider::Gemini,
        Provider::OpenCode,
        Provider::OpenCodeGo,
        Provider::Codex,
        Provider::Cursor,
        Provider::Custom,
    ];

    /// Engine id (`registry.json` provider field).
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Antigravity => "antigravity",
            Self::Gemini => "gemini",
            Self::OpenCode => "opencode",
            Self::OpenCodeGo => "opencode-go",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Custom => "custom",
        }
    }

    pub fn from_id(s: &str) -> Self {
        let n = s.trim().to_ascii_lowercase();
        if matches!(n.as_str(), "opencode-go" | "opencode_go" | "opencode go") {
            return Self::OpenCodeGo;
        }
        Self::ALL
            .into_iter()
            .find(|p| n == p.id())
            .or_else(|| {
                // Older registries: "claude-code", "agy", "cursor-agent".
                Self::ALL.into_iter().find(|p| {
                    n.contains(p.id())
                        || (*p == Self::Antigravity && n == "agy")
                        || (*p == Self::Cursor && n.contains("cursor"))
                })
            })
            .unwrap_or(Self::Custom)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Antigravity => "Antigravity",
            Self::Gemini => "Gemini CLI",
            Self::OpenCode => "OpenCode",
            Self::OpenCodeGo => "OpenCode Go",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor Agent",
            Self::Custom => "Custom command",
        }
    }

    /// Default launch command (editable on the Providers screen).
    pub fn default_command(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Antigravity => "agy",
            Self::Gemini => "gemini",
            Self::OpenCode | Self::OpenCodeGo => "opencode",
            Self::Codex => "codex",
            Self::Cursor => "cursor-agent",
            Self::Custom => "",
        }
    }

    pub fn default_flag(self) -> &'static str {
        match self {
            Self::ClaudeCode => "--dangerously-skip-permissions",
            Self::Antigravity => "--dangerously-skip-permissions",
            Self::Gemini => "--approval-mode yolo",
            Self::OpenCode | Self::OpenCodeGo => "",
            Self::Codex => "--dangerously-bypass-approvals-and-sandbox",
            Self::Cursor => "--force",
            Self::Custom => "",
        }
    }

    /// Default model argument template (`$models` / `$model`). Empty uses the built-in flag.
    pub fn default_model_args(self) -> &'static str {
        match self {
            Self::OpenCode | Self::OpenCodeGo => "mini --model $models",
            _ => "",
        }
    }

    /// Default environment variables applied when skipping permissions (empty for CLI-flag providers).
    pub fn default_skip_env(self) -> std::collections::BTreeMap<String, String> {
        let mut m = std::collections::BTreeMap::new();
        if matches!(self, Self::OpenCode | Self::OpenCodeGo) {
            m.insert(
                "OPENCODE_CONFIG_CONTENT".to_string(),
                r#"{"permission":"allow"}"#.to_string(),
            );
        }
        m
    }

    pub fn default_login_command(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude auth status",
            Self::Antigravity => "agy models",
            Self::Gemini => "gemini",
            Self::OpenCode | Self::OpenCodeGo => "opencode auth list",
            Self::Codex => "codex login status",
            Self::Cursor => "cursor-agent status",
            Self::Custom => "",
        }
    }

    /// Spike result (docs/spike-steer.md): Claude Code and Antigravity take typed input mid-turn.
    pub fn default_mid_turn(self) -> MidTurn {
        match self {
            Self::ClaudeCode | Self::Antigravity => MidTurn::Join,
            _ => MidTurn::Interrupt,
        }
    }

    /// Key sent after Enter when joining (Antigravity needs Alt+M).
    pub fn default_send_key(self) -> &'static str {
        match self {
            Self::Antigravity => "alt+m",
            _ => "",
        }
    }

    /// Built-in key sent once to cancel a running turn (M23a, synced with `ProviderRegistry`).
    pub fn default_cancel_key(self) -> &'static str {
        match self {
            Self::ClaudeCode | Self::Antigravity | Self::Gemini | Self::Codex => "esc",
            Self::OpenCode | Self::OpenCodeGo => "esc+esc",
            Self::Cursor => "ctrl+c",
            Self::Custom => "",
        }
    }

    /// True when the built-in cancel key was verified on a real CLI (`docs/spike-cancel-keys.md`).
    pub fn cancel_verified_builtin(self) -> bool {
        matches!(
            self,
            Self::ClaudeCode | Self::Antigravity | Self::OpenCode | Self::OpenCodeGo | Self::Codex
        )
    }

    /// The built-in model list (the engine's `am_core::models`; Antigravity: the models `agy
    /// models` prints, docs/spike-models.md).
    pub fn default_models(self) -> Vec<String> {
        am_core::models::builtin_models(self.id())
    }

    /// Only Claude Code gives tokens, cost and context % today (plan 3.7); the rest show "n/a".
    pub fn is_generic(self) -> bool {
        !matches!(self, Self::ClaudeCode)
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Full telemetry: tokens, cost (estimate), context %.",
            Self::Antigravity => "State only: tokens, cost and context % show n/a.",
            Self::Gemini | Self::OpenCode | Self::OpenCodeGo => {
                "State only: tokens, cost and context % show n/a."
            }
            Self::Codex | Self::Cursor => "Built from documentation; verified once installed.",
            Self::Custom => "Generic adapter: state from quiet time. Command set in Providers.",
        }
    }
}

impl std::fmt::Display for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The mode used when an agent is not skipping permissions (milestone 13: "Bypass" is no longer a
/// mode; skipping is the provider/model setting with a per-agent override, plan-m13.md 2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PermissionMode {
    #[default]
    Ask,
    AcceptEdits,
}

impl PermissionMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::AcceptEdits => "Accept edits",
        }
    }
    pub fn cli_flag(self) -> &'static str {
        match self {
            Self::Ask => "default",
            Self::AcceptEdits => "acceptEdits",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub role: String,
    pub goal: String,
    pub kind: AgentKind,
    pub provider: Provider,
    pub model: String,
    pub cwd: String,
    pub permission: PermissionMode,
    /// Per-agent skip-permissions override; `None` follows the provider and model (milestone 13).
    pub skip_override: Option<bool>,
    /// The value that applies now (override, else the provider/model setting).
    pub skip_effective: bool,
    /// The value the running process was started with; `None` when it is not running.
    pub skip_launched: Option<bool>,
    /// The agent is the meeting assistant of a Realtime recording (`duty: "assist"`, F19).
    pub assist: bool,
    pub state: AgentState,
    /// Minutes since the agent went idle (or archived).
    pub state_age_min: Option<u32>,
    pub last_tool: Option<(String, String)>,
    pub tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub context_pct: Option<u8>,
    /// Temps only.
    pub branch: Option<String>,
    pub objective: Option<String>,
    pub from: Option<String>,
    pub inbox_waiting: u32,
    /// Waiting items in this agent's prompt queue (milestone 2).
    pub queue: QueueSummary,
    /// Start problems shown as a badge instead of the state: brief unconfirmed, not logged in.
    pub health: Health,
    /// The CLI could not find the saved session; the user can start fresh (M22.2).
    pub session_missing: bool,
    /// True while a user CancelTurn request is waiting for the turn to stop (M23a).
    pub cancelling: bool,
    /// True while the agent's process is stopping asynchronously across ticks (M23b).
    pub stopping: bool,
    /// Unified reason why an unarchived non-running agent is stopped (M23b).
    pub stop_reason: Option<StopReason>,
    /// ISO timestamp when the agent entered sleep, if sleeping (M23c).
    pub sleep_at: Option<String>,
    /// Sticky failure reason when waking failed; cleared on manual retry/user prompt (M23c).
    pub wake_failed: Option<String>,
    /// Target agent id if this agent's job was handed off (M23d).
    pub handed_off_to: Option<String>,
    /// ISO timestamp when this agent's job was handed off (M23d).
    pub handed_off_at: Option<String>,
    /// Source agent id this agent received a handoff from (M23d).
    pub handed_off_from: Option<String>,
}

/// Sleep & wake notification forwarded from the engine (M23c).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SleepNote {
    Slept { agent: String, by: String },
    NeedsConfirm { agent: String, provider: String },
    Refused { agent: String, reason: String },
    Woken { agent: String, by: String },
    WakeFailed { agent: String, reason: String },
    StartedAll { woken: Vec<String> },
    BackgroundTabsSetting { enabled: bool },
}

/// Why a row shows a red badge in place of its state (plan 3.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Health {
    #[default]
    Ok,
    /// No proof the brief arrived after 60 s and one retry.
    BriefUnconfirmed,
    /// The provider's login check failed; the agent was not started.
    NotLoggedIn,
    /// The login check before the first start is still running (not a problem).
    LoginChecking,
    /// The start was refused: the model's usage limit is reached and "Ignore limit" is off (L1).
    LimitReached,
}

impl Health {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Ok => None,
            Self::BriefUnconfirmed => Some("brief unconfirmed"),
            Self::NotLoggedIn => Some("not logged in"),
            Self::LoginChecking => Some("checking login"),
            Self::LimitReached => Some("limit reached"),
        }
    }
}

impl AgentInfo {
    pub fn is_archived(&self) -> bool {
        self.state == AgentState::Archived
    }

    /// True when this unarchived agent's job was handed off to another agent (`M23d`).
    pub fn is_handed_off(&self) -> bool {
        !self.is_archived()
            && (self.stop_reason == Some(StopReason::HandedOff) || self.handed_off_to.is_some())
    }

    /// True when this unarchived agent is intentionally asleep (`Sleeping` or `BackgroundDeferred`).
    pub fn is_sleeping(&self) -> bool {
        !self.is_archived()
            && !self.is_handed_off()
            && matches!(
                self.stop_reason,
                Some(StopReason::Sleeping | StopReason::BackgroundDeferred)
            )
    }

    /// Minutes elapsed since `sleep_at` (RFC 3339), if available.
    pub fn sleep_age_min(&self) -> Option<u32> {
        let iso = self.sleep_at.as_deref()?;
        let t = chrono::DateTime::parse_from_rfc3339(iso).ok()?;
        let d = chrono::Utc::now() - t.with_timezone(&chrono::Utc);
        Some(d.num_minutes().max(0) as u32)
    }

    /// Sub-label shown beside the sleeping badge (`"asleep Nm"` or `"background tab"`).
    pub fn sleep_sub_label(&self) -> Option<String> {
        if self.is_archived() || self.is_handed_off() {
            return None;
        }
        match self.stop_reason {
            Some(StopReason::BackgroundDeferred) => Some("background tab".to_string()),
            Some(StopReason::Sleeping) => Some(
                self.sleep_age_min()
                    .map_or_else(|| "asleep".to_string(), |m| format!("asleep {m}m")),
            ),
            _ => None,
        }
    }

    /// True when a permanent non-assist agent is stopped (not sleeping, handed-off, or archived)
    /// and can show a manual Start action.
    pub fn is_stopped_permanent(&self) -> bool {
        !self.is_archived()
            && self.kind != AgentKind::Temp
            && !self.assist
            && !self.stopping
            && !self.is_sleeping()
            && !self.is_handed_off()
            && self.stop_reason.is_some()
    }

    /// True when an awake permanent non-assist agent can be put to sleep manually.
    pub fn can_sleep_manual(&self) -> bool {
        !self.is_archived()
            && self.kind != AgentKind::Temp
            && !self.assist
            && !self.stopping
            && !self.is_sleeping()
            && !self.is_handed_off()
            && self.stop_reason.is_none()
    }

    /// True when the orchestrator (`lead`) can switch to another model (`M23d`).
    pub fn can_handoff_lead(&self) -> bool {
        self.kind == AgentKind::Lead && !self.is_archived() && !self.stopping
    }

    /// True when a worker or running temp (before `done`) can be handed off (`M23d`).
    pub fn can_handoff_worker(&self) -> bool {
        self.kind != AgentKind::Lead
            && !self.is_archived()
            && !self.assist
            && !self.stopping
            && !self.is_handed_off()
    }

    pub fn initials(&self) -> String {
        let src = if self.kind == AgentKind::Temp {
            "T".to_string()
        } else {
            let parts: Vec<&str> = self
                .id
                .split(|c: char| !c.is_alphanumeric())
                .filter(|p| !p.is_empty())
                .collect();
            if parts.len() >= 2 {
                format!(
                    "{}{}",
                    parts[0].chars().next().unwrap_or('?'),
                    parts[1].chars().next().unwrap_or('?')
                )
            } else {
                self.id.chars().take(2).collect()
            }
        };
        src.to_uppercase()
    }
}

/// Everything the form edits and the engine needs to create or change an agent.
#[derive(Debug, Clone)]
pub struct AgentSpec {
    pub id: String,
    pub name: String,
    pub cwd: String,
    pub provider: Provider,
    pub model: String,
    pub role: String,
    pub goal: String,
    pub permission: PermissionMode,
    /// `None` = "Use provider setting".
    pub skip_override: Option<bool>,
    pub start_now: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Request,
    Inform,
    Note,
    Propose,
    Query,
    Agree,
    Refuse,
    Done,
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Inform => "inform",
            Self::Note => "note",
            Self::Propose => "propose",
            Self::Query => "query",
            Self::Agree => "agree",
            Self::Refuse => "refuse",
            Self::Done => "done",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// In the recipient's inbox, recipient woken or about to be.
    Delivered,
    /// Waiting for the recipient's turn to end.
    WakePending,
    /// A `note`: rides the next wake or the 30 minute timer.
    Batched,
    /// Read by the recipient (moved to `.done`).
    Handled,
    /// The user cancelled it in the recipient's queue (`inbox\.cancelled`).
    Cancelled,
    Failed(String),
}

impl Delivery {
    pub fn label(&self) -> String {
        match self {
            Self::Delivered => "delivered".into(),
            Self::WakePending => "wake pending".into(),
            Self::Batched => "batched (note, no wake)".into(),
            Self::Handled => "handled".into(),
            Self::Cancelled => "cancelled in the queue".into(),
            Self::Failed(why) => format!("failed: {why}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MessageView {
    pub id: String,
    pub from: String,
    pub to: String,
    pub act: Act,
    pub subject: String,
    pub body: String,
    pub work: Option<String>,
    pub in_reply_to: Option<String>,
    /// Display time, e.g. "10:42".
    pub time: String,
    pub hops: u8,
    pub delivery: Delivery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TempSettings {
    pub allowed: bool,
    pub cap: u32,
}

#[derive(Debug, Clone)]
pub struct HeldTemp {
    pub id: String,
    pub objective: String,
    pub from: String,
    pub isolate: bool,
    pub requested: String,
}

#[derive(Debug, Clone)]
pub struct FinishedTemp {
    pub id: String,
    pub objective: String,
    pub ok: bool,
    pub result: String,
    pub branch: String,
    pub ended: String,
}

#[derive(Debug, Clone)]
pub struct FloorSnapshot {
    pub folder_name: String,
    pub folder_path: PathBuf,
    pub ticket_prefix: String,
    pub agents: Vec<AgentInfo>,
    pub messages: Vec<MessageView>,
    pub temps: TempSettings,
    pub held: Vec<HeldTemp>,
    pub finished: Vec<FinishedTemp>,
    pub tokens_today: u64,
    /// Prompt queue per agent id (milestone 2).
    pub queues: HashMap<String, QueueView>,
    /// Task board and questions (milestone 3).
    pub board: BoardData,
    /// `board.md`, read only.
    pub plan: PlanData,
    /// Budgets, usage limits, breaker and pause reasons (milestone 5).
    pub guard: GuardData,
    /// Unread chat posts: (You box, Done reports box). Floors in background tabs keep counting.
    pub chat_unread: (usize, usize),
    /// Floor setting `chatConfirmFloorPost`: ask before a post to the whole floor.
    pub chat_confirm: bool,
    /// M24a: compact workflow flag and reach summary (tab marks + floor banner/header).
    pub workflow: crate::workflow::WorkflowSummary,
    /// M25: compact PRD summaries + persisted composer PRD preferences (no Markdown bodies).
    pub prds: crate::prd::PrdSummaryList,
    /// M23c: orchestrator auto-sleep idle window in minutes (`0` = Off, default `30`).
    pub auto_sleep_minutes: u32,
    /// M23c (Decision 4): keep background tabs asleep at app start (default `true`).
    pub sleep_background_tabs_on_start: bool,
}

impl FloorSnapshot {
    /// Count permanent non-archived, non-handed-off, non-breaker-stopped, non-paused agents
    /// currently sleeping or `BackgroundDeferred` (excludes temps and meeting assistants).
    pub fn start_all_eligible_count(&self) -> usize {
        self.agents
            .iter()
            .filter(|a| {
                a.kind != AgentKind::Temp
                    && !a.assist
                    && !a.is_archived()
                    && !a.stopping
                    && !a.is_handed_off()
                    && a.is_sleeping()
                    && !a.queue.pause.is_paused()
                    && !matches!(a.health, Health::LoginChecking)
                    && !self
                        .guard
                        .agent(&a.id)
                        .is_some_and(|g| !g.pause.is_empty() || g.level == BreakerLevel::Stop)
            })
            .count()
    }
}

#[derive(Debug, Clone)]
pub struct RecentFolder {
    pub name: String,
    pub path: PathBuf,
    pub summary: String,
    pub exists: bool,
}

#[derive(Debug, Clone)]
pub struct ProviderCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

pub fn fmt_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

// ---- tabs (milestone 2, plan 3.8) ----------------------------------------------------------------

pub type FloorId = u32;

/// Open tabs allowed at once (assumption B6).
pub const MAX_TABS: usize = 20;

/// Maximum running temp agents cap configurable in Guardrails.
pub const MAX_TEMPS_CAP: u32 = 15;

mod queue;
pub use queue::*;
mod providers;
pub use providers::*;
mod board;
pub use board::*;
mod memory;
pub use memory::*;
mod eventlog;
pub use eventlog::*;
mod guard;
pub use guard::*;
