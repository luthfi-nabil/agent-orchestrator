//! Token budget rules, call-triple token counter and `<floor>/usage.json` persistence
//! (plan.md section 3.9, M5-B03, F8.2a–f).

use crate::error::Result;
use crate::fsutil::{atomic_write_json, read_json};
use crate::layout::FloorLayout;
use chrono::{DateTime, Local, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const DEFAULT_FLOOR_LIMIT: u64 = 4_000_000;
pub const DEFAULT_AGENT_LIMIT: u64 = 600_000;
pub const BUCKET_SECS: i64 = 300;
pub const KEEP_BUCKETS_SECS: i64 = 48 * 3600;
pub const ROLLING_5H_SECS: i64 = 5 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BudgetPeriod {
    #[default]
    #[serde(rename = "rolling5h")]
    Rolling5h,
    #[serde(rename = "daily")]
    Daily,
}

impl BudgetPeriod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rolling5h => "rolling5h",
            Self::Daily => "daily",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "daily" => Self::Daily,
            _ => Self::Rolling5h,
        }
    }
}

/// One 5-minute token bucket in `usage.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageBucket {
    pub start: i64,
    pub tokens: u64,
}

/// Token fields from Claude Code's `statusline` `context_window.current_usage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CallUsage {
    pub input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub output_tokens: u64,
}

impl CallUsage {
    /// Extract `CallUsage` from a status-line JSON payload (`context_window.current_usage`).
    pub fn from_statusline(v: &Value) -> Option<Self> {
        let cu = v.get("context_window")?.get("current_usage")?;
        if cu.is_null() {
            return None;
        }
        let u = |k: &str| cu.get(k).and_then(Value::as_u64).unwrap_or(0);
        Some(Self {
            input_tokens: u("input_tokens"),
            cache_creation_input_tokens: u("cache_creation_input_tokens"),
            cache_read_input_tokens: u("cache_read_input_tokens"),
            output_tokens: u("output_tokens"),
        })
    }
}

/// Per-agent call-triple token counter (F8.2b).
///
/// A model call is identified by `(input_tokens, cache_creation_input_tokens, cache_read_input_tokens)`.
/// When the triple changes, `input_tokens + cache_creation_input_tokens` is added once (never
/// `cache_read_input_tokens`). Within the same call, positive growth of `output_tokens` is added.
/// `/clear` (all zeros) resets the counter without double-counting earlier calls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallCounter {
    last_triple: Option<(u64, u64, u64)>,
    last_output: u64,
}

impl CallCounter {
    pub fn reset(&mut self) {
        self.last_triple = None;
        self.last_output = 0;
    }

    pub fn observe(&mut self, u: CallUsage) -> u64 {
        if u.input_tokens == 0
            && u.cache_creation_input_tokens == 0
            && u.cache_read_input_tokens == 0
            && u.output_tokens == 0
        {
            self.reset();
            return 0;
        }
        let triple = (
            u.input_tokens,
            u.cache_creation_input_tokens,
            u.cache_read_input_tokens,
        );
        if self.last_triple != Some(triple) {
            self.last_triple = Some(triple);
            self.last_output = u.output_tokens;
            u.input_tokens
                .saturating_add(u.cache_creation_input_tokens)
                .saturating_add(u.output_tokens)
        } else {
            let delta = u.output_tokens.saturating_sub(self.last_output);
            self.last_output = self.last_output.max(u.output_tokens);
            delta
        }
    }
}

/// `<floor>/usage.json` persisted state (F8.2e).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UsageFile {
    pub schema: u32,
    pub period: BudgetPeriod,
    pub floor_limit: u64,
    pub agent_default: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agent_limits: BTreeMap<String, u64>,
    #[serde(default)]
    pub agents: BTreeMap<String, Vec<UsageBucket>>,
    /// Per-agent "resume until window clears" override: stores the usage level or epoch until which
    /// a budget pause is suppressed for the current window.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resume_overrides: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_resume_override: Option<i64>,
}

impl Default for UsageFile {
    fn default() -> Self {
        Self {
            schema: 1,
            period: BudgetPeriod::Rolling5h,
            floor_limit: DEFAULT_FLOOR_LIMIT,
            agent_default: DEFAULT_AGENT_LIMIT,
            agent_limits: BTreeMap::new(),
            agents: BTreeMap::new(),
            resume_overrides: BTreeMap::new(),
            floor_resume_override: None,
        }
    }
}

impl UsageFile {
    pub fn load(layout: &FloorLayout) -> Result<Self> {
        let p = layout.usage();
        if !p.exists() {
            return Ok(Self::default());
        }
        let mut u: Self = read_json(&p)?;
        if u.floor_limit == 0 {
            u.floor_limit = DEFAULT_FLOOR_LIMIT;
        }
        if u.agent_default == 0 {
            u.agent_default = DEFAULT_AGENT_LIMIT;
        }
        Ok(u)
    }

    pub fn save(&self, layout: &FloorLayout) -> Result<()> {
        atomic_write_json(&layout.usage(), self)
    }

    /// Add `tokens` to `agent`'s current 5-minute bucket and drop buckets older than 48 hours.
    pub fn record_tokens(&mut self, agent: &str, tokens: u64, now: DateTime<Utc>) {
        if tokens == 0 {
            return;
        }
        let now_secs = now.timestamp();
        let bucket_start = (now_secs / BUCKET_SECS) * BUCKET_SECS;
        let cutoff = now_secs - KEEP_BUCKETS_SECS;
        let list = self.agents.entry(agent.to_owned()).or_default();
        list.retain(|b| b.start >= cutoff);
        if let Some(last) = list.iter_mut().find(|b| b.start == bucket_start) {
            last.tokens = last.tokens.saturating_add(tokens);
        } else {
            list.push(UsageBucket {
                start: bucket_start,
                tokens,
            });
            list.sort_by_key(|b| b.start);
        }
    }

    /// Start of the active budget window as UTC epoch seconds.
    pub fn window_start_epoch(&self, now: DateTime<Utc>) -> i64 {
        match self.period {
            BudgetPeriod::Rolling5h => now.timestamp() - ROLLING_5H_SECS,
            BudgetPeriod::Daily => {
                let local_now = now.with_timezone(&Local);
                let today = local_now.date_naive();
                let midnight = today.and_time(NaiveTime::MIN);
                Local
                    .from_local_datetime(&midnight)
                    .earliest()
                    .map(|dt| dt.with_timezone(&Utc).timestamp())
                    .unwrap_or_else(|| now.timestamp() - 86_400)
            }
        }
    }

    /// When a budget pause for `agent` will next fall below `limit` (or at 00:00 local for daily).
    pub fn clears_at_iso(
        &self,
        agent: Option<&str>,
        limit: u64,
        now: DateTime<Utc>,
    ) -> Option<String> {
        match self.period {
            BudgetPeriod::Daily => {
                let local_now = now.with_timezone(&Local);
                let tomorrow = local_now.date_naive().succ_opt()?;
                let midnight = tomorrow.and_time(NaiveTime::MIN);
                let dt = Local.from_local_datetime(&midnight).earliest()?;
                Some(
                    dt.with_timezone(&Utc)
                        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                )
            }
            BudgetPeriod::Rolling5h => {
                let win_start = self.window_start_epoch(now);
                let mut buckets: Vec<UsageBucket> = match agent {
                    Some(id) => self
                        .agents
                        .get(id)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|b| b.start >= win_start)
                        .collect(),
                    None => self
                        .agents
                        .values()
                        .flatten()
                        .copied()
                        .filter(|b| b.start >= win_start)
                        .collect(),
                };
                buckets.sort_by_key(|b| b.start);
                let mut total: u64 = buckets.iter().map(|b| b.tokens).sum();
                if total < limit {
                    return None;
                }
                for b in buckets {
                    total = total.saturating_sub(b.tokens);
                    if total < limit {
                        let exp = b.start + ROLLING_5H_SECS + BUCKET_SECS;
                        return DateTime::from_timestamp(exp, 0)
                            .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
                    }
                }
                None
            }
        }
    }

    /// Counted tokens for `agent` within the current window, or `0` if none in window.
    pub fn agent_used_raw(&self, agent: &str, now: DateTime<Utc>) -> u64 {
        let start = self.window_start_epoch(now);
        self.agents
            .get(agent)
            .map(|bs| {
                bs.iter()
                    .filter(|b| b.start >= start)
                    .map(|b| b.tokens)
                    .sum()
            })
            .unwrap_or(0)
    }

    /// Counted tokens for `agent` within the last `secs` seconds (used by the `spend` breaker rule).
    pub fn agent_used_last_secs(&self, agent: &str, secs: i64, now: DateTime<Utc>) -> u64 {
        let start = now.timestamp() - secs;
        self.agents
            .get(agent)
            .map(|bs| {
                bs.iter()
                    .filter(|b| b.start >= start)
                    .map(|b| b.tokens)
                    .sum()
            })
            .unwrap_or(0)
    }

    /// Counted tokens for `agent`, returning `None` ("n/a") when the provider does not report token
    /// counts and the agent has no recorded buckets (F8.2a).
    pub fn agent_used(
        &self,
        agent: &str,
        provider_reports_tokens: bool,
        now: DateTime<Utc>,
    ) -> Option<u64> {
        if !provider_reports_tokens && !self.agents.contains_key(agent) {
            return None;
        }
        Some(self.agent_used_raw(agent, now))
    }

    /// Total counted tokens across the floor in the current window.
    pub fn floor_used(&self, now: DateTime<Utc>) -> u64 {
        let start = self.window_start_epoch(now);
        self.agents
            .values()
            .flatten()
            .filter(|b| b.start >= start)
            .map(|b| b.tokens)
            .sum()
    }

    /// Effective token limit for `agent` and whether it is an agent-specific override (`limit_own`).
    pub fn effective_agent_limit(&self, agent: &str, token_cap: Option<u64>) -> (u64, bool) {
        if let Some(&l) = self.agent_limits.get(agent) {
            (l, true)
        } else if let Some(cap) = token_cap.filter(|&c| c > 0) {
            (cap, true)
        } else {
            (self.agent_default, false)
        }
    }
}

/// Whether a provider natively reports counted token usage in M5 (`claude`).
pub fn reports_counted_tokens(provider: &str) -> bool {
    matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "claude" | "claude-code"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_counter_sums_across_turns_and_ignores_cache_reads() {
        let mut c = CallCounter::default();
        // Call 1: input 100, cache_creation 200, cache_read 50_000, output 50 -> 350 counted
        assert_eq!(
            c.observe(CallUsage {
                input_tokens: 100,
                cache_creation_input_tokens: 200,
                cache_read_input_tokens: 50_000,
                output_tokens: 50,
            }),
            350
        );
        // Same call, output grows from 50 to 90 -> delta 40
        assert_eq!(
            c.observe(CallUsage {
                input_tokens: 100,
                cache_creation_input_tokens: 200,
                cache_read_input_tokens: 50_000,
                output_tokens: 90,
            }),
            40
        );
        // Duplicate statusline for same call -> 0
        assert_eq!(
            c.observe(CallUsage {
                input_tokens: 100,
                cache_creation_input_tokens: 200,
                cache_read_input_tokens: 50_000,
                output_tokens: 90,
            }),
            0
        );
        // Call 2: only cache_read changed (e.g. 50_000 -> 50_100), input 100, cache_creation 0, output 30 -> 130
        assert_eq!(
            c.observe(CallUsage {
                input_tokens: 100,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 50_100,
                output_tokens: 30,
            }),
            130
        );
        // /clear (all zeros) -> 0, and next call starts fresh
        assert_eq!(c.observe(CallUsage::default()), 0);
        assert_eq!(
            c.observe(CallUsage {
                input_tokens: 80,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 10_000,
                output_tokens: 20,
            }),
            100
        );
    }

    #[test]
    fn buckets_sum_in_rolling5h_and_drop_older_than_48h() {
        let mut u = UsageFile::default();
        let t0 = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        // 50h ago (dropped on next record)
        u.record_tokens("a", 999, t0 - chrono::Duration::hours(50));
        // 6h ago (kept in 48h history, outside 5h window)
        u.record_tokens("a", 500, t0 - chrono::Duration::hours(6));
        // 2h ago (inside 5h window)
        u.record_tokens("a", 1_200, t0 - chrono::Duration::hours(2));
        // Now
        u.record_tokens("a", 800, t0);

        assert_eq!(u.agent_used("a", true, t0), Some(2_000));
        assert_eq!(u.floor_used(t0), 2_000);
        // Non-reporting provider without buckets is None (never 0)
        assert_eq!(u.agent_used("agy-worker", false, t0), None);
    }
}
