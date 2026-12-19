//! Token budget tracking, threshold enforcement and `<floor>/usage.json` persistence
//! (plan.md section 3.9, M5-B03, F8.2a–f).

use crate::floor::Floor;
use am_core::budget::{CallCounter, CallUsage, UsageFile};
use am_core::eventlog::EventKind;
use am_core::layout::{FloorLayout, LEAD_ID};
use am_core::queue::PauseKind;
use am_core::registry::AgentState;
use chrono::Utc;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const SAVE_INTERVAL: Duration = Duration::from_secs(10);

pub(crate) struct BudgetState {
    pub file: UsageFile,
    pub counters: HashMap<String, CallCounter>,
    warned_agents: HashSet<(String, i64)>,
    warned_floor: Option<i64>,
    pub dirty: bool,
    pub last_saved: Instant,
}

impl BudgetState {
    pub fn load(layout: &FloorLayout) -> Self {
        let file = UsageFile::load(layout).unwrap_or_default();
        Self {
            file,
            counters: HashMap::new(),
            warned_agents: HashSet::new(),
            warned_floor: None,
            dirty: false,
            last_saved: Instant::now(),
        }
    }
}

impl Floor {
    pub(crate) fn reset_budget_counter(&mut self, agent: &str) {
        self.budgets
            .counters
            .entry(agent.to_owned())
            .or_default()
            .reset();
    }

    pub(crate) fn on_agent_call_usage(&mut self, agent: &str, u: CallUsage) {
        // The meeting assistant (milestone 11) has no turn cap: its tokens are not counted, so no
        // budget pauses it and no other agent is paused because a meeting ran (F19.6a, F19.6c).
        if self.registry.get(agent).is_some_and(|a| a.is_assist()) {
            return;
        }
        let delta = self
            .budgets
            .counters
            .entry(agent.to_owned())
            .or_default()
            .observe(u);
        if delta == 0 {
            return;
        }
        let now = Utc::now();
        self.budgets.file.record_tokens(agent, delta, now);
        self.budgets.dirty = true;

        // F8.1d (`spend` breaker rule): > spend_tokens counted tokens within 10 minutes
        let tokens_10m =
            self.budgets
                .file
                .agent_used_last_secs(agent, am_core::breaker::WINDOW_10M_SECS, now);
        if let Some(trip) = self.breaker.on_spend_check(agent, tokens_10m, now) {
            self.apply_trip(trip);
        }
        self.enforce_budgets();
    }

    /// Check agent and floor token budgets: warn at 80%, pause at 100% once a running turn ends,
    /// and auto-clear when usage falls back under the limit (F8.2c, F8.2d, F8.2f).
    pub(crate) fn enforce_budgets(&mut self) {
        let now = Utc::now();
        let win_start = self.budgets.file.window_start_epoch(now);
        let period_str = self.budgets.file.period.as_str();

        // 1. Floor budget check
        let floor_limit = self.budgets.file.floor_limit;
        let floor_used = self.budgets.file.floor_used(now);
        if floor_limit > 0
            && floor_used.saturating_mul(100) >= floor_limit.saturating_mul(80)
            && self.budgets.warned_floor != Some(win_start)
        {
            self.budgets.warned_floor = Some(win_start);
            self.log(
                EventKind::Budget,
                None,
                json!({
                    "scope": "floor",
                    "level": "warn",
                    "used": floor_used,
                    "limit": floor_limit,
                    "period": period_str,
                }),
            );
        }
        if (floor_used < floor_limit
            || self
                .budgets
                .file
                .floor_resume_override
                .is_some_and(|w| w < win_start))
            && self.budgets.file.floor_resume_override.is_some()
        {
            self.budgets.file.floor_resume_override = None;
            self.budgets.dirty = true;
        }
        let floor_over = floor_limit > 0
            && floor_used >= floor_limit
            && self.budgets.file.floor_resume_override != Some(win_start);

        // 2. Per-agent budget checks
        let agents: Vec<_> = self
            .registry
            .agents
            .iter()
            .filter(|a| !a.archived)
            .cloned()
            .collect();

        for a in agents {
            // F19.6a: no token budget (floor or agent) pauses the meeting assistant.
            if a.is_assist() {
                self.pause_remove(&a.id, PauseKind::Budget);
                continue;
            }
            let (limit, _own) = self.budgets.file.effective_agent_limit(&a.id, a.token_cap);
            let used = self.budgets.file.agent_used_raw(&a.id, now);
            if limit > 0
                && used.saturating_mul(100) >= limit.saturating_mul(80)
                && self.budgets.warned_agents.insert((a.id.clone(), win_start))
            {
                self.log(
                    EventKind::Budget,
                    Some(&a.id),
                    json!({
                        "scope": "agent",
                        "level": "warn",
                        "used": used,
                        "limit": limit,
                        "period": period_str,
                    }),
                );
            }
            if (used < limit
                || self
                    .budgets
                    .file
                    .resume_overrides
                    .get(&a.id)
                    .is_some_and(|&w| w < win_start))
                && self.budgets.file.resume_overrides.remove(&a.id).is_some()
            {
                self.budgets.dirty = true;
            }
            let agent_over = limit > 0
                && used >= limit
                && self.budgets.file.resume_overrides.get(&a.id).copied() != Some(win_start);

            if agent_over || floor_over {
                let is_idle = self
                    .rts
                    .get(&a.id)
                    .map(|r| r.state)
                    .unwrap_or(AgentState::Idle)
                    == AgentState::Idle;
                let already_paused = self
                    .rts
                    .get(&a.id)
                    .is_some_and(|r| r.queue.has_pause(PauseKind::Budget));
                if is_idle && !already_paused {
                    let (scope, cur_used, cur_limit, detail, until) = if floor_over {
                        (
                            "floor",
                            floor_used,
                            floor_limit,
                            format!("floor token budget reached ({floor_used} / {floor_limit})"),
                            self.budgets.file.clears_at_iso(None, floor_limit, now),
                        )
                    } else {
                        (
                            "agent",
                            used,
                            limit,
                            format!("token budget reached ({used} / {limit})"),
                            self.budgets.file.clears_at_iso(Some(&a.id), limit, now),
                        )
                    };
                    self.pause_add(
                        &a.id,
                        PauseKind::Budget,
                        Some(detail.clone()),
                        until.clone(),
                    );
                    self.log(
                        EventKind::Budget,
                        Some(&a.id),
                        json!({
                            "scope": scope,
                            "level": "pause",
                            "used": cur_used,
                            "limit": cur_limit,
                            "period": period_str,
                            "until": until,
                        }),
                    );
                    if a.id != LEAD_ID {
                        self.send_app_note(
                            LEAD_ID,
                            &format!("Agent {} paused by token budget", a.name),
                            &format!(
                                "Agent `{}` paused (`budget`): {}. Clears: {}.",
                                a.id,
                                detail,
                                until.as_deref().unwrap_or("when the budget window clears")
                            ),
                        );
                    }
                }
            } else {
                self.pause_remove(&a.id, PauseKind::Budget);
            }
        }
    }

    /// Save `<floor>/usage.json` at most every 10 seconds while dirty, and always on `force`
    /// (at floor open/close or explicit budget setting changes, F8.2e).
    pub(crate) fn flush_budgets(&mut self, force: bool) {
        if !self.budgets.dirty {
            return;
        }
        if !force && self.budgets.last_saved.elapsed() < SAVE_INTERVAL {
            return;
        }
        if let Err(e) = self.budgets.file.save(&self.layout) {
            self.fault(
                "budget.usage_save",
                None,
                format!("cannot save usage.json: {e}"),
            );
            return;
        }
        self.budgets.dirty = false;
        self.budgets.last_saved = Instant::now();
    }
}
