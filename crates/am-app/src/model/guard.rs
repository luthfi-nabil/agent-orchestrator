//! `model` part: guard (moved out of `model.rs`, M9-F01).

use super::*;

// ---- guardrails and fleet (milestone 5, Features 8 and 11; plan 3.9) -----------------------------

/// Breaker level of one agent; each trip moves one level up (plan 3.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum BreakerLevel {
    #[default]
    None,
    Steer,
    Constrain,
    Stop,
}

impl BreakerLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Steer => "steer",
            Self::Constrain => "constrain",
            Self::Stop => "stop",
        }
    }
}

/// Why an agent's queue holds. The row shows the strongest (first in this order); the tooltip
/// lists all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PauseReason {
    BreakerStop,
    Limit,
    Budget,
    DeliveryFailed,
    Constrain,
    User,
    Cancelled,
}

impl PauseReason {
    #[cfg(test)]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "breaker-stop" => Self::BreakerStop,
            "limit" => Self::Limit,
            "budget" => Self::Budget,
            "delivery-failed" => Self::DeliveryFailed,
            "constrain" => Self::Constrain,
            "user" => Self::User,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::BreakerStop => "breaker stop",
            Self::Limit => "limit",
            Self::Budget => "budget",
            Self::DeliveryFailed => "delivery failed",
            Self::Constrain => "constrain",
            Self::User => "by you",
            Self::Cancelled => "cancelled",
        }
    }

    /// Badge text shown in the State column (`design/mock-fleet.js` `amReasons.chip`).
    pub fn chip_text(self) -> &'static str {
        match self {
            Self::BreakerStop => "stopped",
            Self::Limit => "paused · limit",
            Self::Budget => "paused · budget",
            Self::DeliveryFailed => "paused · delivery failed",
            Self::Constrain => "constrained",
            Self::User => "paused · by you",
            Self::Cancelled => "paused · cancelled",
        }
    }
}

/// The strongest reason of a list, if any.
pub fn strongest(reasons: &[PauseReason]) -> Option<PauseReason> {
    reasons.iter().copied().min()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BudgetPeriod {
    /// Sum of the last 5 hours (default).
    #[default]
    Rolling5h,
    /// Since 00:00 local time.
    Daily,
}

impl BudgetPeriod {
    pub fn short(self) -> &'static str {
        match self {
            Self::Rolling5h => "last 5 h",
            Self::Daily => "today",
        }
    }

    pub fn used_col(self) -> &'static str {
        match self {
            Self::Rolling5h => "Used in the last 5 h / limit",
            Self::Daily => "Used today / limit",
        }
    }

    pub fn per(self) -> &'static str {
        match self {
            Self::Rolling5h => "per 5 hours",
            Self::Daily => "per day",
        }
    }

    pub fn clears(self) -> &'static str {
        match self {
            Self::Rolling5h => "when use in the last 5 hours falls under the limit",
            Self::Daily => "at the daily reset, 00:00",
        }
    }

    pub fn window_desc(self) -> &'static str {
        match self {
            Self::Rolling5h => "the last 5 hours, rolling",
            Self::Daily => "today, resets 00:00",
        }
    }
}

/// One agent's guardrail state (the `fleet.json` agent entry, plan 3.9). `None` is "n/a".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentGuard {
    pub pause: Vec<PauseReason>,
    pub level: BreakerLevel,
    /// New output plus uncached input tokens in the period (cache reads are not counted).
    pub counted: Option<u64>,
    pub budget_limit: Option<u64>,
    /// True when the agent has an explicit own limit override rather than the floor default.
    pub limit_own: bool,
    /// Antigravity model group, when the meter is per group.
    pub limit_group: Option<String>,
    pub limit_pct: Option<u8>,
    /// Reset time when paused by the usage-limits meter (for example `"14:19"`).
    pub resumes_at: Option<String>,
    pub inbox: usize,
    pub last_active: Option<String>,
    pub trip_rule: Option<String>,
    pub trip_why: Option<String>,
    pub trip_since: Option<String>,
}

impl AgentGuard {
    pub fn budget_pct(&self) -> Option<u8> {
        match (self.counted, self.budget_limit) {
            (Some(c), Some(l)) if l > 0 => Some(((c * 100) / l).min(999) as u8),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitStatus {
    Ok,
    NoReading,
    NotApplicable,
    NotLoggedIn,
    NotInstalled,
    Error,
}

impl LimitStatus {
    #[cfg(test)]
    pub fn parse(s: &str) -> Self {
        match s {
            "ok" => Self::Ok,
            "no-reading" => Self::NoReading,
            "not-logged-in" => Self::NotLoggedIn,
            "not-installed" => Self::NotInstalled,
            "error" => Self::Error,
            _ => Self::NotApplicable,
        }
    }

    /// Text shown in place of the bars; never "0 %".
    #[cfg(test)]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Ok => "",
            Self::NoReading => "n/a · no reading yet",
            Self::NotApplicable => "n/a · this CLI reports no usage limits",
            Self::NotLoggedIn => "n/a · not logged in",
            Self::NotInstalled => "n/a · not installed",
            Self::Error => "n/a · the last reading failed",
        }
    }

    pub fn chip_text(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::NoReading => "no reading yet",
            Self::NotApplicable => "n/a (reports no limits)",
            Self::NotLoggedIn => "not logged in",
            Self::NotInstalled => "not installed",
            Self::Error => "n/a (read failed)",
        }
    }

    pub fn why_text(self, p: Provider) -> &'static str {
        match self {
            Self::NotApplicable => {
                "This CLI reports no limits. Its agents keep their token budget."
            }
            Self::NotLoggedIn => "Login check failed, so there is nothing to read.",
            Self::NotInstalled => match p {
                Provider::Codex => "codex is not on PATH.",
                Provider::Cursor => "cursor-agent is not on PATH.",
                _ => "CLI is not on PATH.",
            },
            Self::Error => "The last reading failed.",
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LimitWindow {
    /// Antigravity model group; `None` for a plain provider.
    pub group: Option<String>,
    /// "5h", "weekly" or another name.
    pub window: String,
    pub used_pct: u8,
    /// "2 h 10 min", already formatted.
    pub resets_in: String,
    /// Reset wall-clock label, e.g. `"12:19"` or `"Thu 19 Nov 13:00"`.
    pub resets_at: Option<String>,
}

impl LimitWindow {
    pub fn short_name(&self) -> &str {
        match self.window.as_str() {
            "5h" | "5 hour" => "5 h",
            "weekly" | "Weekly" | "Weekly · all models" => "weekly",
            "weekly-opus" | "Weekly · Opus" => "weekly Opus",
            other => other,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderLimit {
    pub provider: Provider,
    pub status: LimitStatus,
    pub plan: Option<String>,
    /// Seconds since the reading; over 900 it is shown as stale.
    pub read_ago: Option<u64>,
    pub source: Option<String>,
    pub warn_pct: u8,
    pub pause_pct: u8,
    pub windows: Vec<LimitWindow>,
}

impl ProviderLimit {
    pub fn stale(&self) -> bool {
        self.read_ago.is_some_and(|s| s > 900)
    }

    /// Fullest window of this provider (for `group` when given).
    pub fn fullest(&self, group: Option<&str>) -> Option<&LimitWindow> {
        if self.status != LimitStatus::Ok {
            return None;
        }
        self.windows
            .iter()
            .filter(|w| group.is_none_or(|g| w.group.as_deref() == Some(g)))
            .max_by_key(|w| w.used_pct)
    }
}

/// Which breaker threshold a stepper changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleKey {
    Loop,
    Storm,
    PingPong,
    Repeat,
    RepeatTurns,
    /// Counted tokens within 10 minutes.
    Spend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BreakerRules {
    pub loop_n: u32,
    pub storm_n: u32,
    pub pingpong_n: u32,
    pub repeat_n: u32,
    pub repeat_turns_n: u32,
    pub spend_tokens: u64,
}

impl Default for BreakerRules {
    fn default() -> Self {
        Self {
            loop_n: 5,
            storm_n: 8,
            pingpong_n: 6,
            repeat_n: 3,
            repeat_turns_n: 5,
            spend_tokens: 400_000,
        }
    }
}

/// One breaker trip, newest first in `GuardData::trips`.
#[derive(Debug, Clone, PartialEq)]
pub struct Trip {
    pub time: String,
    pub agent: String,
    pub level: BreakerLevel,
    pub rule: String,
    pub detail: String,
}

/// Orchestrator paused, constrained or stopped by a guardrail (F8.5).
#[derive(Debug, Clone, PartialEq)]
pub struct OrchBanner {
    pub reason: String,
    /// The card with the question, for example `APP-31`.
    pub card: Option<String>,
    /// Answer buttons that fit the reason.
    pub options: Vec<String>,
}

/// Guardrails mode when the orchestrator (`lead`) hits its usage limit (M23d).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeadLimitFallback {
    #[default]
    OneClick,
    Automatic,
}

/// Ordered backup `(provider, model)` candidate parsed from workflow docs (M23d).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupModelSpec {
    pub provider: Provider,
    pub model: String,
}

/// Guardrail state of one floor. The engine fills it from `usage.json`, `limits.json` and the
/// breaker; until it does every figure is `None` and the screens say "n/a".
#[derive(Debug, Clone, PartialEq)]
pub struct GuardData {
    /// The engine reports guardrails (false: the screens show a "not connected" note).
    pub live: bool,
    pub period: BudgetPeriod,
    pub floor_limit: Option<u64>,
    pub floor_used: Option<u64>,
    pub agent_default: Option<u64>,
    pub agents: HashMap<String, AgentGuard>,
    pub limits: Vec<ProviderLimit>,
    pub limit_warn: u8,
    pub limit_pause: u8,
    pub rules: BreakerRules,
    pub trips: Vec<Trip>,
    pub banner: Option<OrchBanner>,
    pub lead_limit_fallback: LeadLimitFallback,
    pub lead_backup_models: Vec<BackupModelSpec>,
    pub lead_fallback_status: Option<String>,
}

impl Default for GuardData {
    fn default() -> Self {
        Self {
            live: false,
            period: BudgetPeriod::Rolling5h,
            floor_limit: Some(4_000_000),
            floor_used: None,
            agent_default: Some(600_000),
            agents: HashMap::new(),
            limits: vec![],
            limit_warn: 80,
            limit_pause: 90,
            rules: BreakerRules::default(),
            trips: vec![],
            banner: None,
            lead_limit_fallback: LeadLimitFallback::OneClick,
            lead_backup_models: vec![],
            lead_fallback_status: None,
        }
    }
}

impl GuardData {
    pub fn agent(&self, id: &str) -> Option<&AgentGuard> {
        self.agents.get(id)
    }

    pub fn provider_limit(&self, p: Provider) -> Option<&ProviderLimit> {
        self.limits.iter().find(|l| l.provider == p)
    }

    /// Agents with a breaker level above none.
    pub fn tripped(&self) -> Vec<(&String, &AgentGuard)> {
        let mut v: Vec<_> = self
            .agents
            .iter()
            .filter(|(_, g)| g.level != BreakerLevel::None)
            .collect();
        v.sort_by(|a, b| b.1.level.cmp(&a.1.level).then(a.0.cmp(b.0)));
        v
    }
}

/// Changes from the Guardrails screen. The engine owns the numbers.
#[derive(Debug, Clone, PartialEq)]
pub enum GuardCmd {
    Period(BudgetPeriod),
    FloorLimit(u64),
    AgentDefault(u64),
    AgentLimit {
        agent: String,
        limit: Option<u64>,
    },
    Rule(RuleKey, u64),
    /// Reset the breaker level of one agent (also removes `constrain`).
    ResetBreaker(String),
    /// "Resume until the window clears" for a budget or limit pause.
    Resume(String),
    /// "Resume until the window clears" for a floor-budget pause.
    ResumeFloor,
    /// Raise the floor budget to this and resume every agent paused by it.
    RaiseFloorAndResume(u64),
    /// Per-provider warn / pause marks (apply to every folder).
    LimitWarn(Provider, u8),
    LimitPause(Provider, u8),
    /// Read a provider's limits now (no model turn).
    RefreshLimits(Provider),
    /// Answer the orchestrator banner's question with option `index`.
    BannerAnswer(usize),
    /// M23d: set orchestrator limit fallback mode (`OneClick` or `Automatic`).
    LeadLimitFallback(LeadLimitFallback),
}

/// The `fleet.json` file as last read: raw text and its age.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FleetFile {
    pub text: Option<String>,
    pub age_secs: Option<u64>,
}

impl FleetFile {
    /// Older than this many seconds the screen warns (the writer refreshes every 3 s).
    pub const STALE_AFTER: u64 = 10;

    pub fn stale(&self) -> bool {
        self.age_secs.is_some_and(|a| a > Self::STALE_AFTER)
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    #[test]
    fn strongest_reason_follows_the_plan_order() {
        use PauseReason::*;
        assert_eq!(strongest(&[User, Budget, Constrain]), Some(Budget));
        assert_eq!(strongest(&[User, BreakerStop, Limit]), Some(BreakerStop));
        assert_eq!(strongest(&[]), None);
        assert_eq!(PauseReason::parse("delivery-failed"), Some(DeliveryFailed));
    }

    #[test]
    fn budget_pct_is_none_without_a_limit_or_count() {
        let mut g = AgentGuard::default();
        assert_eq!(g.budget_pct(), None);
        g.counted = Some(200_000);
        assert_eq!(g.budget_pct(), None);
        g.budget_limit = Some(400_000);
        assert_eq!(g.budget_pct(), Some(50));
    }

    #[test]
    fn missing_limit_readings_say_n_a_never_zero() {
        for s in [
            LimitStatus::NoReading,
            LimitStatus::NotApplicable,
            LimitStatus::NotLoggedIn,
            LimitStatus::NotInstalled,
            LimitStatus::Error,
        ] {
            assert!(s.reason().starts_with("n/a"));
        }
        assert_eq!(LimitStatus::parse("whatever"), LimitStatus::NotApplicable);
    }

    #[test]
    fn stale_marks_follow_the_plan() {
        let l = ProviderLimit {
            provider: Provider::ClaudeCode,
            status: LimitStatus::Ok,
            plan: None,
            read_ago: Some(901),
            source: None,
            warn_pct: 80,
            pause_pct: 90,
            windows: vec![],
        };
        assert!(l.stale());
        assert!(!FleetFile {
            text: None,
            age_secs: Some(10)
        }
        .stale());
        assert!(FleetFile {
            text: None,
            age_secs: Some(11)
        }
        .stale());
    }

    #[test]
    fn tripped_lists_highest_level_first() {
        let mut d = GuardData::default();
        let g = |l| AgentGuard {
            level: l,
            ..Default::default()
        };
        d.agents.insert("a".into(), g(BreakerLevel::Steer));
        d.agents.insert("b".into(), g(BreakerLevel::Stop));
        d.agents.insert("c".into(), g(BreakerLevel::None));
        let t = d.tripped();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].0, "b");
    }

    #[test]
    fn period_labels_and_pause_chips_match_m5_d02() {
        assert_eq!(BudgetPeriod::Rolling5h.short(), "last 5 h");
        assert_eq!(BudgetPeriod::Daily.short(), "today");
        assert_eq!(
            BudgetPeriod::Rolling5h.used_col(),
            "Used in the last 5 h / limit"
        );
        assert_eq!(BudgetPeriod::Daily.used_col(), "Used today / limit");
        assert_eq!(PauseReason::BreakerStop.chip_text(), "stopped");
        assert_eq!(PauseReason::Constrain.chip_text(), "constrained");
        assert_eq!(PauseReason::User.chip_text(), "paused · by you");
        assert_eq!(
            LimitStatus::NotApplicable.chip_text(),
            "n/a (reports no limits)"
        );
    }
}
