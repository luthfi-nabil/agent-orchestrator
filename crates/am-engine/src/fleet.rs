//! `<floor>/fleet.json` writer: atomic snapshot of the floor every `fleet_every` (3 s) and on
//! state changes (plan.md section 3.9, M5-B08, F8.3a–c).

use crate::floor::{now_iso, Floor};
use am_core::budget::reports_counted_tokens;
use am_core::fleet::{FleetAgent, FleetAgentLimit, FleetBudget, FleetLimitEntry, FleetSnapshot};
use am_core::lifecycle::{derive_stop_reason, StopReason};
use am_core::limits::{agy_group_for_model, LimitStatus};
use am_core::queue::PauseKind;
use am_core::registry::AgentState;
use chrono::Utc;
use std::time::Instant;

impl Floor {
    pub(crate) fn build_fleet_snapshot(&self) -> FleetSnapshot {
        let now = Utc::now();
        let floor_used = self.budgets.file.floor_used(now);
        let floor_budget = FleetBudget::new(self.budgets.file.floor_limit, Some(floor_used));

        let mut limits = Vec::new();
        for p_rec in self.limits.file.providers.values() {
            let stale = self.is_provider_limit_stale(&p_rec.provider, now);
            if p_rec.status == LimitStatus::Ok && !p_rec.windows.is_empty() {
                for w in &p_rec.windows {
                    limits.push(FleetLimitEntry {
                        provider: p_rec.provider.clone(),
                        status: p_rec.status,
                        group: w.group.clone(),
                        window: Some(w.window.clone()),
                        used_pct: Some(w.used_pct),
                        resets_at: w.resets_at.clone(),
                        checked_at: p_rec.checked_at.clone(),
                        stale: Some(stale),
                    });
                }
            } else {
                limits.push(FleetLimitEntry {
                    provider: p_rec.provider.clone(),
                    status: p_rec.status,
                    group: None,
                    window: None,
                    used_pct: None,
                    resets_at: None,
                    checked_at: p_rec.checked_at.clone(),
                    stale: None,
                });
            }
        }

        let custom_groups = &self.limits.file.agy_model_groups;
        let agents = self
            .registry
            .agents
            .iter()
            .map(|rec| {
                let rt = self.rts.get(&rec.id);
                let running = rt.is_some_and(|r| r.alive());
                let pause_reasons: Vec<String> = rt
                    .map(|r| {
                        r.queue
                            .pause_reasons
                            .iter()
                            .map(|p| p.reason.name().to_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                let has_breaker_stop =
                    rt.is_some_and(|r| r.queue.has_pause(PauseKind::BreakerStop));
                let limit_refused = self.limits.refused.contains_key(&rec.id);
                let not_logged_in = rt.is_some_and(|r| r.not_logged_in.is_some());
                let has_start_error = rt.is_some_and(|r| r.start_error.is_some());
                let stop_reason = derive_stop_reason(
                    rec,
                    running,
                    self.sessions_booted || self.sleep.deferred_awake.contains(&rec.id),
                    has_breaker_stop,
                    limit_refused,
                    not_logged_in,
                    has_start_error,
                );
                let state = if rec.archived {
                    "archived"
                } else if matches!(stop_reason, Some(StopReason::HandedOff)) {
                    "handed-off"
                } else if matches!(
                    stop_reason,
                    Some(StopReason::Sleeping | StopReason::BackgroundDeferred)
                ) {
                    "sleeping"
                } else if has_breaker_stop {
                    "stopped"
                } else if rt.is_some_and(|r| r.queue.is_paused()) {
                    "paused"
                } else if !running {
                    "stopped"
                } else if rt.is_some_and(|r| r.state == AgentState::Active) {
                    "active"
                } else {
                    "idle"
                }
                .to_owned();

                // The model the CLI really runs when it was found, else the configured one.
                let model_detected = rt.and_then(|r| r.model_detected.clone());
                let model_source = rt.map(|r| r.model_source).unwrap_or_default();
                let model = rt
                    .and_then(|r| r.model_seen.clone())
                    .or_else(|| model_detected.clone())
                    .unwrap_or_else(|| rec.model.clone());
                let (agent_limit, _own) = self
                    .budgets
                    .file
                    .effective_agent_limit(&rec.id, rec.token_cap);
                let reports_tokens = reports_counted_tokens(&rec.provider);
                let used = self.budgets.file.agent_used(&rec.id, reports_tokens, now);
                let budget = FleetBudget::new(agent_limit, used);

                let prov_key = Self::limit_provider_key(&rec.provider);
                let group = if prov_key == "antigravity" {
                    agy_group_for_model(&model, custom_groups)
                } else {
                    None
                };
                let win = self
                    .limits
                    .file
                    .providers
                    .get(&prov_key)
                    .and_then(|p| p.fullest(group.as_deref()));
                let limit = FleetAgentLimit {
                    group,
                    window: win.map(|w| w.window.clone()),
                    used_pct: win.map(|w| w.used_pct),
                    resets_at: win.and_then(|w| w.resets_at.clone()),
                };

                FleetAgent {
                    id: rec.id.clone(),
                    name: rec.name.clone(),
                    role: rec.role.clone(),
                    provider: rec.provider.clone(),
                    model,
                    model_configured: rec.model.clone(),
                    model_detected,
                    model_source: model_source.name().to_owned(),
                    is_temp: rec.is_temp,
                    state,
                    stop_reason,
                    sleep_at: rec.sleep_at.clone(),
                    handed_off_to: rec.handed_off_to.clone(),
                    pause_reasons,
                    breaker_level: self.breaker.level(&rec.id),
                    context_pct: rt
                        .and_then(|r| r.context_pct)
                        .map(|c| c.round().clamp(0.0, 100.0) as u8),
                    cost_usd: rt.and_then(|r| r.cost_usd),
                    budget,
                    limit,
                    inbox_waiting: self.index_backlog(&rec.id),
                    queue_depth: rt.map(|r| r.queue.open_count()).unwrap_or(0),
                    last_active: rt.and_then(|r| r.last_active.clone()),
                    last_tool: rt.and_then(|r| r.last_tool.clone()),
                    skip_permissions: self.skip_for(rec).0,
                }
            })
            .collect();

        FleetSnapshot {
            schema: 1,
            written_at: now_iso(),
            floor: self.layout.project().display().to_string(),
            budget_period: self.budgets.file.period,
            floor_budget,
            limits,
            agents,
        }
    }

    pub(crate) fn flush_fleet(&mut self, force: bool) {
        let due = force
            || self
                .last_fleet_write
                .is_none_or(|t| t.elapsed() >= self.cfg.fleet_every);
        if !due {
            return;
        }
        let snap = self.build_fleet_snapshot();
        if snap.save(&self.layout).is_ok() {
            self.last_fleet_write = Some(Instant::now());
        }
    }
}
