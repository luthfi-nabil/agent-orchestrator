//! Board, plan and guardrail view types of the engine API (split from `api.rs`).

use super::*;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardView {
    /// Every card, in file order. `id` is the ticket key.
    pub cards: Vec<Card>,
    pub key_prefix: String,
    /// Key number the next new card gets.
    pub next_ticket: u64,
    /// Every question of every card, open ones first (oldest first), then answered ones
    /// (newest answer first). The "Ask me" tab filters this by `agent`.
    pub asks: Vec<AskView>,
    /// Open questions on cards that are not done: the badge count.
    pub open_asks: usize,
    /// `tasks.json` could not be read (half written or invalid); the last good state is kept.
    pub error: Option<String>,
}

/// An edit of `board.md` by someone other than the orchestrator that the app undid.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRevert {
    pub time: String,
    /// The agent that wrote, when known (telemetry shows it); else the agents that were busy.
    pub agent: Option<String>,
    /// Where the rejected text was kept (in the floor folder under board-rejected).
    pub kept_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    /// Content of `board.md`. Only `lead` may change it; everyone may read it.
    pub text: String,
    /// Latest reverts, newest last (at most 10).
    pub reverts: Vec<PlanRevert>,
}

// ---- guardrails (milestone 5) ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum GuardCommand {
    Period(am_core::budget::BudgetPeriod),
    FloorLimit(u64),
    AgentDefault(u64),
    AgentLimit {
        agent: String,
        limit: Option<u64>,
    },
    Rule(am_core::breaker::RuleKey, u64),
    /// Reset the breaker level of one agent (also removes `constrain`).
    ResetBreaker(String),
    /// "Resume until the window clears" for a budget or limit pause.
    Resume(String),
    /// "Resume until the window clears" for a floor-budget pause.
    ResumeFloor,
    /// Raise the floor budget to this and resume every agent paused by it.
    RaiseFloorAndResume(u64),
    /// Per-provider warn / pause marks (apply to every folder).
    LimitWarn {
        provider: String,
        pct: u8,
    },
    LimitPause {
        provider: String,
        pct: u8,
    },
    /// Read a provider's limits now (no model turn).
    RefreshLimits(String),
    /// Answer the orchestrator banner's question with option `index`.
    BannerAnswer(usize),
    /// M23d: set orchestrator limit fallback mode (`one-click` or `automatic`).
    LeadLimitFallback(am_core::handoff::LeadLimitFallback),
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentGuardView {
    pub pause: Vec<am_core::queue::PauseKind>,
    pub level: am_core::breaker::BreakerLevel,
    pub counted: Option<u64>,
    pub budget_limit: Option<u64>,
    pub limit_own: bool,
    pub limit_group: Option<String>,
    pub limit_pct: Option<u8>,
    pub resumes_at: Option<String>,
    pub inbox: usize,
    pub last_active: Option<String>,
    pub trip_rule: Option<String>,
    pub trip_why: Option<String>,
    pub trip_since: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindowView {
    pub group: Option<String>,
    pub window: String,
    pub used_pct: u8,
    pub resets_in: String,
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderLimitView {
    pub provider: String,
    pub status: am_core::limits::LimitStatus,
    pub plan: Option<String>,
    pub read_ago: Option<u64>,
    pub source: Option<String>,
    pub warn_pct: u8,
    pub pause_pct: u8,
    pub windows: Vec<LimitWindowView>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrchBannerView {
    pub reason: String,
    pub card: Option<String>,
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardView {
    pub period: am_core::budget::BudgetPeriod,
    pub floor_limit: Option<u64>,
    pub floor_used: Option<u64>,
    pub agent_default: Option<u64>,
    pub agents: std::collections::HashMap<String, AgentGuardView>,
    pub limits: Vec<ProviderLimitView>,
    pub limit_warn: u8,
    pub limit_pause: u8,
    pub rules: am_core::breaker::BreakerRules,
    pub trips: Vec<am_core::breaker::TripRecord>,
    pub banner: Option<OrchBannerView>,
    #[serde(default)]
    pub lead_limit_fallback: am_core::handoff::LeadLimitFallback,
    #[serde(default)]
    pub lead_backup_models: Vec<am_core::handoff::BackupModelSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_fallback_status: Option<String>,
}
