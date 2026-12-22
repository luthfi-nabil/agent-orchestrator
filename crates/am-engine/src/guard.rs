//! Floor-level guardrail coordinator: pause reasons, `GuardView` / `GuardCommand`, and the
//! orchestrator guardrail banner + blocked Ask card (plan.md section 3.9, M5-B02 / M5-B07, F8.5).

use crate::api::{
    AgentGuardView, EngineEvent, GuardCommand, GuardView, LimitWindowView, OrchBannerView,
    ProviderLimitView,
};
use crate::floor::{now_iso, Floor};
use crate::router::APP_SENDER;
use crate::runtime::TurnOutcome;
use am_core::board::{with_board, Status};
use am_core::budget::reports_counted_tokens;
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::limits::agy_group_for_model;
use am_core::queue::PauseKind;
use am_core::registry::AgentRecord;
use am_core::{message, Act, MessageDraft};
use chrono::Utc;
use serde_json::json;
use std::collections::HashMap;

impl Floor {
    /// Add (or update) a pause reason. Logs `pause` when the reason is new.
    pub(crate) fn pause_add(
        &mut self,
        agent: &str,
        kind: PauseKind,
        detail: Option<String>,
        until: Option<String>,
    ) {
        self.ensure_runtime(agent);
        let Some(rt) = self.rts.get_mut(agent) else {
            return;
        };
        let new = !rt.queue.has_pause(kind);
        rt.queue.add_pause(kind, detail.clone(), until.clone());
        self.qdirty.insert(agent.to_owned());
        if new {
            self.log(
                EventKind::Pause,
                Some(agent),
                json!({ "reason": kind.name(), "detail": detail, "until": until }),
            );
        }
        if agent == LEAD_ID {
            self.sync_orch_banner();
        }
    }

    /// Remove one pause reason; the others stay. Logs `resume` when it was there.
    pub(crate) fn pause_remove(&mut self, agent: &str, kind: PauseKind) -> bool {
        let Some(rt) = self.rts.get_mut(agent) else {
            return false;
        };
        let had = rt.queue.remove_pause(kind);
        if had {
            self.qdirty.insert(agent.to_owned());
            self.log(
                EventKind::Resume,
                Some(agent),
                json!({ "reason": kind.name() }),
            );
            if agent == LEAD_ID {
                self.sync_orch_banner();
            }
        }
        had
    }

    /// Send an informational `note` from `agent-monitor` (rides the next wake or 30m timer, F8.2c).
    pub(crate) fn send_app_note(&mut self, to: &str, subject: &str, body: &str) {
        self.send_app_typed(to, Act::Note, subject, body);
    }

    /// Like `send_app_note`, but an `inform`: it wakes the receiver.
    pub(crate) fn send_app_inform(&mut self, to: &str, subject: &str, body: &str) {
        self.send_app_typed(to, Act::Inform, subject, body);
    }

    fn send_app_typed(&mut self, to: &str, act: Act, subject: &str, body: &str) {
        if self.registry.get(to).is_none() {
            return;
        }
        let draft = MessageDraft {
            to: to.to_owned(),
            act,
            subject: subject.to_owned(),
            body: body.to_owned(),
            work: None,
            in_reply_to: None,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
        };
        let mut msg = message::stamp(&draft, APP_SENDER, to, 1);
        {
            let res = self.deliver(&mut msg);
            self.note_err("router.deliver", None, "deliver a guard notice", res)
        };
    }

    /// Feed telemetry outcomes from `Runtime::update_runtime` into budget, limits and breaker.
    pub(crate) fn apply_guard_turn_outcome(
        &mut self,
        id: &str,
        rec: &AgentRecord,
        out: &TurnOutcome,
    ) {
        if out.context_cleared {
            self.reset_budget_counter(id);
        }
        let now = Utc::now();
        // F19.6a: the `loop` rule does not apply to the meeting assistant.
        for (tool, input) in &out.tool_calls {
            if rec.is_assist() {
                break;
            }
            if let Some(trip) = self.breaker.on_tool_call(id, tool, input, now) {
                self.apply_trip(trip);
            }
        }
        for _ in 0..out.tool_errors {
            if let Some(trip) = self.breaker.on_tool_done(id, true, now) {
                self.apply_trip(trip);
            }
        }
        for &cu in &out.call_usages {
            self.on_agent_call_usage(id, cu);
        }
        if !out.status_limits.is_empty() {
            self.on_statusline_limits(out.status_limits.clone());
        }
        if out.turn_finished {
            if out.turn_substantive {
                self.on_turn_finished_screen(id, &rec.provider);
            }
            self.enforce_budgets();
            self.enforce_limits();
            let pkey = Self::limit_provider_key(&rec.provider);
            if pkey == "antigravity" {
                self.on_agy_turn_end();
            } else if pkey == "opencode-go" {
                self.on_opencode_go_turn_end();
            } else if pkey == "codex" {
                self.on_codex_turn_end();
            }
        }
    }

    /// Handle a `GuardCommand` from the UI.
    pub(crate) fn handle_guard(&mut self, cmd: GuardCommand) {
        match cmd {
            GuardCommand::Period(p) => {
                self.budgets.file.period = p;
                self.budgets.dirty = true;
                self.flush_budgets(true);
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "budgetPeriod", "value": p.as_str() }),
                );
                self.enforce_budgets();
            }
            GuardCommand::FloorLimit(limit) => {
                self.budgets.file.floor_limit = limit.max(1_000);
                self.budgets.dirty = true;
                self.flush_budgets(true);
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "floorLimit", "value": self.budgets.file.floor_limit }),
                );
                self.enforce_budgets();
            }
            GuardCommand::AgentDefault(limit) => {
                self.budgets.file.agent_default = limit.max(1_000);
                self.budgets.dirty = true;
                self.flush_budgets(true);
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "agentDefaultLimit", "value": self.budgets.file.agent_default }),
                );
                self.enforce_budgets();
            }
            GuardCommand::AgentLimit { agent, limit } => {
                match limit {
                    Some(l) => {
                        self.budgets
                            .file
                            .agent_limits
                            .insert(agent.clone(), l.max(1_000));
                    }
                    None => {
                        self.budgets.file.agent_limits.remove(&agent);
                    }
                }
                self.budgets.dirty = true;
                self.flush_budgets(true);
                self.log(
                    EventKind::Settings,
                    Some(&agent),
                    json!({ "key": "agentLimit", "agent": agent, "value": limit }),
                );
                self.enforce_budgets();
            }
            GuardCommand::Rule(key, val) => {
                self.breaker.rules.set(key, val);
                self.settings.breaker_rules = self.breaker.rules;
                {
                    let res = self.settings.save(&self.layout);
                    self.note_err("floor.settings_save", None, "save floor settings", res)
                };
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "breakerRule", "rule": format!("{key:?}"), "value": val }),
                );
            }
            GuardCommand::ResetBreaker(agent) => {
                self.reset_breaker(&agent);
            }
            GuardCommand::Resume(agent) => {
                self.resume_guard(&agent);
            }
            GuardCommand::ResumeFloor => {
                self.resume_floor_budget();
            }
            GuardCommand::RaiseFloorAndResume(new_limit) => {
                self.budgets.file.floor_limit = new_limit.max(1_000);
                self.budgets.file.floor_resume_override = None;
                self.budgets.dirty = true;
                self.flush_budgets(true);
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "floorLimit", "value": self.budgets.file.floor_limit }),
                );
                self.enforce_budgets();
            }
            GuardCommand::LimitWarn { provider, pct } => {
                let key = Self::limit_provider_key(&provider);
                let rec = self.limits.file.get_or_default(&key);
                rec.warn_pct = pct.clamp(1, 100);
                self.save_limits();
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "limitWarnPct", "provider": key, "value": pct }),
                );
                self.enforce_limits();
            }
            GuardCommand::LimitPause { provider, pct } => {
                let key = Self::limit_provider_key(&provider);
                let rec = self.limits.file.get_or_default(&key);
                rec.pause_pct = pct.clamp(1, 100);
                self.save_limits();
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "limitPausePct", "provider": key, "value": pct }),
                );
                self.enforce_limits();
            }
            GuardCommand::RefreshLimits(provider) => {
                self.refresh_limits(&provider);
            }
            GuardCommand::BannerAnswer(idx) => {
                self.handle_orch_banner_answer(idx, true);
            }
            GuardCommand::LeadLimitFallback(mode) => {
                self.set_lead_limit_fallback(mode);
            }
        }
        self.sync_orch_banner();
        self.emit_guard(false);
        self.flush_fleet(true);
    }

    /// "Resume until the window clears" for `agent`'s budget or usage-limit pause.
    pub(crate) fn resume_guard(&mut self, agent: &str) {
        let now = Utc::now();
        let win_start = self.budgets.file.window_start_epoch(now);
        if self
            .rts
            .get(agent)
            .is_some_and(|r| r.queue.has_pause(PauseKind::Budget))
        {
            self.budgets
                .file
                .resume_overrides
                .insert(agent.to_owned(), win_start);
            if self.budgets.file.floor_used(now) >= self.budgets.file.floor_limit {
                self.budgets.file.floor_resume_override = Some(win_start);
            }
            self.budgets.dirty = true;
            self.flush_budgets(true);
            self.pause_remove(agent, PauseKind::Budget);
        }
        if self
            .rts
            .get(agent)
            .is_some_and(|r| r.queue.has_pause(PauseKind::Limit))
        {
            if let Some(rec) = self.registry.get(agent) {
                let pkey = Self::limit_provider_key(&rec.provider);
                let prec = self.limits.file.get_or_default(&pkey);
                let until = prec
                    .fullest(None)
                    .and_then(|w| w.resets_at.clone())
                    .unwrap_or_else(|| "manual".into());
                prec.resume_override_until = Some(until);
                self.save_limits();
            }
            self.pause_remove(agent, PauseKind::Limit);
            self.enforce_limits();
        }
    }

    pub(crate) fn resume_floor_budget(&mut self) {
        let now = Utc::now();
        let win_start = self.budgets.file.window_start_epoch(now);
        self.budgets.file.floor_resume_override = Some(win_start);
        self.budgets.dirty = true;
        self.flush_budgets(true);
        self.enforce_budgets();
    }

    // ---- M5-B07: Orchestrator under guardrails (F8.5) ------------------------------------------

    pub(crate) fn strongest_lead_guard_pause(&self) -> Option<(PauseKind, Option<String>)> {
        let rt = self.rts.get(LEAD_ID)?;
        for kind in [
            PauseKind::BreakerStop,
            PauseKind::Limit,
            PauseKind::Budget,
            PauseKind::Constrain,
        ] {
            if let Some(entry) = rt.queue.pause_reasons.iter().find(|r| r.reason == kind) {
                return Some((kind, entry.detail.clone()));
            }
        }
        None
    }

    /// Ensure the top banner and a single `blocked` card assigned to `lead` reflect any guardrail
    /// pause on the orchestrator, and close both when the guardrail clears (F8.5).
    pub(crate) fn sync_orch_banner(&mut self) {
        let Some((kind, detail)) = self.strongest_lead_guard_pause() else {
            if let Some((card_id, _)) = self.orch_banner_card.take() {
                self.close_orch_banner_card(&card_id, "Cleared");
            }
            self.orch_banner = None;
            return;
        };

        let (reason_label, options): (String, Vec<String>) = match kind {
            PauseKind::Budget => (
                detail.unwrap_or_else(|| "token budget reached".into()),
                vec![
                    "Resume until the window clears".into(),
                    "Raise the limit".into(),
                    "Keep paused".into(),
                    "Continue on another model…".into(),
                ],
            ),
            PauseKind::Limit => (
                detail.unwrap_or_else(|| "provider usage limit reached".into()),
                vec![
                    "Resume until the window clears".into(),
                    "Keep paused".into(),
                    "Continue on another model…".into(),
                ],
            ),
            PauseKind::Constrain => (
                detail.unwrap_or_else(|| "constrained by circuit breaker".into()),
                vec!["Reset breaker and resume".into(), "Keep constrained".into()],
            ),
            PauseKind::BreakerStop => (
                detail.unwrap_or_else(|| "stopped by circuit breaker".into()),
                vec![
                    "Restart".into(),
                    "Keep stopped".into(),
                    "Continue on another model…".into(),
                ],
            ),
            _ => return,
        };

        // After an app restart the card is still on the board: reuse it (M5-R3).
        if self.orch_banner_card.is_none() {
            let title = format!("Orchestrator paused: {}", kind.name());
            if let Ok(b) = am_core::board::Board::load(&self.layout) {
                if let Some(c) = b.cards.iter().find(|c| {
                    c.title == title
                        && c.status != Status::Done
                        && c.assignee.as_deref() == Some(LEAD_ID)
                }) {
                    self.orch_banner_card = Some((c.id.clone(), kind));
                }
            }
        }
        let need_new_card = match &self.orch_banner_card {
            None => true,
            Some((cid, old_kind)) => {
                *old_kind != kind
                    || self
                        .board
                        .last_view
                        .as_ref()
                        .and_then(|v| v.cards.iter().find(|c| c.id == *cid))
                        .is_none_or(|c| c.status == Status::Done)
            }
        };

        if need_new_card {
            if let Some((old_id, _)) = self.orch_banner_card.take() {
                self.close_orch_banner_card(&old_id, "Superseded");
            }
            if let Some(card_id) = self.create_orch_banner_card(kind, &reason_label, &options) {
                self.orch_banner_card = Some((card_id, kind));
            }
        }

        self.orch_banner = Some(OrchBannerView {
            reason: reason_label,
            card: self.orch_banner_card.as_ref().map(|(c, _)| c.clone()),
            options,
        });
    }

    fn create_orch_banner_card(
        &mut self,
        kind: PauseKind,
        reason: &str,
        options: &[String],
    ) -> Option<String> {
        self.make_app_card(am_core::board::AppQuestion {
            title: format!("Orchestrator paused: {}", kind.name()),
            assignee: Some(LEAD_ID.into()),
            q: format!(
                "**Orchestrator paused ({}): {}. What now?**",
                kind.name(),
                reason
            ),
            options: options.to_vec(),
            recommended: Some(0),
            priority: Some(1),
            extra: Default::default(),
        })
        .ok()
    }

    fn close_orch_banner_card(&mut self, card_id: &str, answer_text: &str) {
        let now = now_iso();
        {
            let res = with_board(&self.layout, |b| {
                let Some(c) = b.card_mut(card_id) else {
                    return Ok(((), false));
                };
                for q in &mut c.human_qa {
                    if q.is_open() {
                        q.a = Some(answer_text.to_owned());
                        q.answered_at = Some(now.clone());
                    }
                }
                c.status = Status::Done;
                Ok(((), true))
            });
            self.note_err("board.card_move", None, "close the orchestrator card", res)
        };
        self.scan_board();
    }

    pub(crate) fn is_orch_banner_handoff_option(kind: PauseKind, option_idx: usize) -> bool {
        matches!(
            (kind, option_idx),
            (PauseKind::Limit, 2) | (PauseKind::BreakerStop, 2) | (PauseKind::Budget, 3)
        )
    }

    /// Execute the user's answer to the orchestrator guardrail banner / Ask card.
    pub(crate) fn handle_orch_banner_answer(&mut self, option_idx: usize, record_on_card: bool) {
        let Some((kind, _)) = self.strongest_lead_guard_pause() else {
            return;
        };
        if Self::is_orch_banner_handoff_option(kind, option_idx) {
            // Keep the guardrail pause and Ask card open until a model switch actually succeeds.
            self.emit(EngineEvent::Handoff(
                crate::api::HandoffEvent::OpenLeadModal,
            ));
            return;
        }
        let label = self
            .orch_banner
            .as_ref()
            .and_then(|b| b.options.get(option_idx).cloned())
            .unwrap_or_else(|| format!("Option {}", option_idx + 1));

        if record_on_card {
            if let Some((card_id, _)) = self.orch_banner_card.take() {
                self.close_orch_banner_card(&card_id, &label);
            }
        }

        match (kind, option_idx) {
            (PauseKind::Budget, 0) => {
                self.resume_guard(LEAD_ID);
            }
            (PauseKind::Budget, 1) => {
                let now = Utc::now();
                let (cur_agent_lim, _) = self.budgets.file.effective_agent_limit(LEAD_ID, None);
                let new_agent_lim = (cur_agent_lim + cur_agent_lim / 2).max(100_000);
                self.budgets
                    .file
                    .agent_limits
                    .insert(LEAD_ID.to_owned(), new_agent_lim);
                if self.budgets.file.floor_used(now) >= self.budgets.file.floor_limit {
                    let fl = self.budgets.file.floor_limit;
                    self.budgets.file.floor_limit = (fl + fl / 2).max(new_agent_lim);
                }
                self.budgets.dirty = true;
                self.flush_budgets(true);
                self.enforce_budgets();
            }
            (PauseKind::Limit, 0) => {
                self.resume_guard(LEAD_ID);
            }
            (PauseKind::Constrain, 0) => {
                self.reset_breaker(LEAD_ID);
            }
            (PauseKind::BreakerStop, 0) => {
                self.pause_remove(LEAD_ID, PauseKind::BreakerStop);
                self.reset_breaker(LEAD_ID);
                if self.stops.is_stopping(LEAD_ID) {
                    self.stop_session_async(
                        LEAD_ID,
                        crate::stop::AfterStop::StartSession {
                            boot: None,
                            forget_session: false,
                            apply_lead_defaults: false,
                            clear_breaker_and_budget: false,
                            clear_session_missing: false,
                            mark_clear_brief_wait: false,
                            spawn_log_event: None,
                        },
                    );
                } else {
                    self.start_session(LEAD_ID, None);
                }
            }
            _ => {
                // "Keep paused" / "Keep constrained" / "Keep stopped"
            }
        }
        self.sync_orch_banner();
    }

    // ---- GuardView construction & emission -----------------------------------------------------

    pub fn guard_view(&self) -> GuardView {
        let now = Utc::now();
        let floor_used = Some(self.budgets.file.floor_used(now));
        let custom_groups = &self.limits.file.agy_model_groups;

        let mut agents = HashMap::new();
        for rec in &self.registry.agents {
            let rt = self.rts.get(&rec.id);
            let pause: Vec<PauseKind> = rt
                .map(|r| r.queue.pause_reasons.iter().map(|p| p.reason).collect())
                .unwrap_or_default();
            let resumes_at =
                rt.and_then(|r| r.queue.pause_reasons.iter().find_map(|p| p.until.clone()));
            let (budget_limit, limit_own) = self
                .budgets
                .file
                .effective_agent_limit(&rec.id, rec.token_cap);
            let reports_tokens = reports_counted_tokens(&rec.provider);
            let counted = self.budgets.file.agent_used(&rec.id, reports_tokens, now);

            let model = rt
                .and_then(|r| r.model_seen.as_deref())
                .unwrap_or(&rec.model);
            let pkey = Self::limit_provider_key(&rec.provider);
            let limit_group = if pkey == "antigravity" {
                agy_group_for_model(model, custom_groups)
            } else {
                None
            };
            let limit_pct = self
                .limits
                .file
                .providers
                .get(&pkey)
                .and_then(|p| p.fullest(limit_group.as_deref()))
                .map(|w| w.used_pct);

            let bst = self.breaker.agent(&rec.id);
            agents.insert(
                rec.id.clone(),
                AgentGuardView {
                    pause,
                    level: self.breaker.level(&rec.id),
                    counted,
                    budget_limit: Some(budget_limit),
                    limit_own,
                    limit_group,
                    limit_pct,
                    resumes_at,
                    inbox: self.index_backlog(&rec.id),
                    last_active: rt.and_then(|r| r.last_active.clone()),
                    trip_rule: bst.and_then(|b| b.trip_rule.clone()),
                    trip_why: bst.and_then(|b| b.trip_why.clone()),
                    trip_since: bst.and_then(|b| b.trip_since.clone()),
                },
            );
        }

        let limits: Vec<ProviderLimitView> = self
            .limits
            .file
            .providers
            .values()
            .map(|p| {
                let windows = p
                    .windows
                    .iter()
                    .map(|w| LimitWindowView {
                        group: w.group.clone(),
                        window: w.window.clone(),
                        used_pct: w.used_pct,
                        resets_in: w.resets_in_text(now),
                        resets_at: w.resets_at_label(),
                    })
                    .collect();
                ProviderLimitView {
                    provider: p.provider.clone(),
                    status: p.status,
                    plan: p.plan.clone(),
                    read_ago: p.read_ago_secs(now),
                    source: p.source.clone(),
                    warn_pct: p.warn_pct,
                    pause_pct: p.pause_pct,
                    windows,
                }
            })
            .collect();

        let (limit_warn, limit_pause) = self
            .limits
            .file
            .providers
            .get("claude")
            .map(|p| (p.warn_pct, p.pause_pct))
            .unwrap_or((80, 90));

        GuardView {
            period: self.budgets.file.period,
            floor_limit: Some(self.budgets.file.floor_limit),
            floor_used,
            agent_default: Some(self.budgets.file.agent_default),
            agents,
            limits,
            limit_warn,
            limit_pause,
            rules: self.breaker.rules,
            trips: self.breaker.trips.clone(),
            banner: self.orch_banner.clone(),
            lead_limit_fallback: self.settings.lead_limit_fallback,
            lead_backup_models: self.read_lead_backup_models(),
            lead_fallback_status: self.handoffs.lead_fallback_status.clone(),
        }
    }

    pub(crate) fn emit_guard(&mut self, force: bool) {
        self.refresh_lead_backup_models_cache();
        let v = self.guard_view();
        if force || self.last_guard.as_ref() != Some(&v) {
            self.last_guard = Some(v.clone());
            self.emit(EngineEvent::Guard(Box::new(v)));
        }
    }
}
