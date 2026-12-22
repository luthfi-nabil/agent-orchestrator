//! Agent sleep & wake coordinator (`M23c-B03`, `docs/plan-m23b-d.md` section 3, M23c.1–3).
//!
//! `SleepState` is owned by `Floor` and tracks:
//! - per-agent `last_activity` (spawn, turn end, prompt delivery, user keypress, manual wake),
//! - `wake_failed` (prevents automatic wake retry loops until the user explicitly intervenes),
//! - `waking_since` & `pending_clear` (wake-first clear and startup failure capture),
//! - `deferred_awake` (agents on a background tab woken individually before `sessions_booted`).

use crate::api::{ClearStage, DeliveryStatus, EngineEvent, SleepEvent};
use crate::floor::{now_iso, Floor};
use crate::provider::Telemetry;
use crate::runtime::TurnOutcome;
use am_core::appstate::{lock_app_json, AppState};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::queue::ItemState;
use am_core::registry::AgentState;
use am_core::sleep::{evaluate_sleep_safety, is_idle_due, BgWorkState, SleepSafetyInput};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct SleepState {
    pub(crate) last_activity: HashMap<String, Instant>,
    pub(crate) wake_failed: HashMap<String, String>,
    pub(crate) waking_since: HashMap<String, Instant>,
    pub(crate) pending_clear: HashSet<String>,
    /// Agents woken on a background tab (`sessions_booted == false`) before tab activation.
    pub(crate) deferred_awake: HashSet<String>,
}

impl SleepState {
    pub(crate) fn note_activity(&mut self, id: &str) {
        self.last_activity.insert(id.to_owned(), Instant::now());
    }

    pub(crate) fn remove_agent(&mut self, id: &str) {
        self.last_activity.remove(id);
        self.wake_failed.remove(id);
        self.waking_since.remove(id);
        self.pending_clear.remove(id);
        self.deferred_awake.remove(id);
    }
}

impl Floor {
    pub(crate) fn sleep_note_activity(&mut self, id: &str) {
        self.sleep.note_activity(id);
    }

    pub(crate) fn sleep_observe_outcome(&mut self, id: &str, out: &TurnOutcome) {
        let active_signal = out.turn_finished
            || !out.submit_logs.is_empty()
            || !out.edges.is_empty()
            || out.tele.iter().any(|t| {
                matches!(
                    t.timed.item,
                    Some(Telemetry::Prompt { .. } | Telemetry::Stop { .. })
                )
            });
        if active_signal {
            self.sleep.note_activity(id);
        }
    }

    /// True when `id` is an unarchived, non-handed-off agent currently asleep (`sleeping: true`
    /// or `BackgroundDeferred`) with no live CLI process.
    pub(crate) fn is_agent_sleeping(&self, id: &str) -> bool {
        let Some(rec) = self.registry.get(id) else {
            return false;
        };
        if rec.archived || rec.handed_off_to.is_some() {
            return false;
        }
        if self.rts.get(id).is_some_and(|r| r.alive()) {
            return false;
        }
        rec.sleeping
            || (self.cfg.sleep_background_tabs_on_start
                && !self.sessions_booted
                && !self.sleep.deferred_awake.contains(id))
    }

    fn build_sleep_safety(&self, id: &str, by_auto: bool) -> Option<SleepSafetyInput> {
        let rec = self.registry.get(id)?;
        let rt = self.rts.get(id);
        let provider = self.provider_for(&rec.provider);
        let alive = rt.is_some_and(|r| r.alive());
        let active_turn = rt.is_some_and(|r| {
            r.state == AgentState::Active
                || r.in_flight.is_some()
                || r.clear_flow.is_some()
                || r.session.as_ref().is_some_and(|s| s.inject_pending())
        }) || self.cancels.is_pending(id);

        let has_pending_work = rt.is_some_and(|r| {
            r.queue
                .items
                .iter()
                .any(|i| matches!(i.state, ItemState::Queued | ItemState::Delivering))
        }) || self
            .inbox_records(id)
            .iter()
            .any(|r| r.status == DeliveryStatus::WakePending);

        let waiting_on_temp = self.registry.agents.iter().any(|t| {
            t.is_temp
                && !t.is_assist()
                && !t.archived
                && t.handed_off_to.is_none()
                && !self.teardowns.is_tearing_down(&t.id)
                && (t.parent.as_deref() == Some(id) || (id == LEAD_ID && t.parent.is_none()))
        });

        let serving_meeting =
            self.assist.agent() == Some(id) || (id == LEAD_ID && self.meetings.view().is_some());

        let bg_work = rt.map(|r| r.bg_work).unwrap_or(BgWorkState::Unknown);
        let screen_text = rt
            .and_then(|r| r.session.as_ref())
            .filter(|s| !s.is_exited())
            .map(|s| s.text());
        let screen_readable = screen_text.as_ref().is_some_and(|t| !t.trim().is_empty());
        let dialog_waiting = rt
            .is_some_and(|r| !r.open_questions.is_empty() || r.startup.is_waiting())
            || screen_text.as_deref().is_some_and(|s| {
                provider.at_permission_prompt(s)
                    || provider.at_question_dialog(s)
                    || crate::provider_screen::is_modal_dialog(&rec.provider, s)
                    || crate::provider_screen::startup_prompt(&rec.provider, s).is_some()
            });
        let screen_ready = screen_text.as_deref().is_some_and(|s| {
            if provider.capabilities().screen_detection {
                provider.screen_state(s) == crate::provider_screen::ScreenState::Ready
            } else {
                rt.is_some_and(|r| r.ready && r.state == AgentState::Idle)
                    && !provider.at_permission_prompt(s)
            }
        });
        let sleeping = rec.sleeping
            || (self.cfg.sleep_background_tabs_on_start
                && !self.sessions_booted
                && !self.sleep.deferred_awake.contains(id));

        Some(SleepSafetyInput {
            by_auto,
            is_temp: rec.is_temp,
            is_assist: rec.is_assist(),
            archived: rec.archived,
            handed_off: rec.handed_off_to.is_some(),
            sleeping,
            stopping: self.stops.is_stopping(id),
            tearing_down: self.teardowns.is_tearing_down(id),
            not_running: !alive,
            active_turn,
            has_pending_work,
            waiting_on_temp,
            serving_meeting,
            bg_work,
            uses_hooks: provider.uses_telemetry(),
            dialog_waiting,
            paused: rt.is_some_and(|r| r.queue.is_paused()),
            ready: rt.is_some_and(|r| r.ready),
            screen_readable,
            screen_ready,
        })
    }

    /// Put an awake permanent agent to sleep (`by` is `"user"` or `"auto"`).
    pub(crate) fn sleep_agent(&mut self, id: &str, by: &str, force_non_resumable: bool) -> bool {
        let by_auto = by == "auto";
        let Some(safety) = self.build_sleep_safety(id, by_auto) else {
            if !by_auto {
                let reason = format!("unknown agent `{id}`");
                self.emit(EngineEvent::Sleep(SleepEvent::Refused {
                    agent: id.to_owned(),
                    reason: reason.clone(),
                }));
                self.fault(
                    "sleep.blocked",
                    Some(id),
                    format!("cannot sleep {id}: {reason}"),
                );
            }
            return false;
        };
        if let Err(blocker) = evaluate_sleep_safety(&safety) {
            if !by_auto {
                let reason = blocker.reason().to_owned();
                self.emit(EngineEvent::Sleep(SleepEvent::Refused {
                    agent: id.to_owned(),
                    reason: reason.clone(),
                }));
                self.fault(
                    "sleep.blocked",
                    Some(id),
                    format!("cannot sleep {id}: {reason}"),
                );
            }
            return false;
        }
        let Some(rec) = self.registry.get(id).cloned() else {
            return false;
        };
        let provider = self.provider_for(&rec.provider);
        let resumable = provider.supports_session_resume();
        if !by_auto && !resumable && !force_non_resumable {
            self.emit(EngineEvent::Sleep(SleepEvent::NeedsConfirm {
                agent: id.to_owned(),
                provider: rec.provider,
            }));
            return false;
        }
        if let Err(e) = self
            .registry
            .set_sleeping(&self.layout, id, true, Some(now_iso()))
        {
            self.fault(
                "sleep.save",
                Some(id),
                format!("cannot save sleep state for {id}: {e}"),
            );
            return false;
        }
        self.sleep.wake_failed.remove(id);
        self.sleep.waking_since.remove(id);
        self.sleep.pending_clear.remove(id);
        self.stop_session_async(id, crate::stop::AfterStop::None);
        self.log(
            EventKind::Sleep,
            Some(id),
            json!({ "by": by, "provider": rec.provider, "resumable": resumable }),
        );
        self.emit(EngineEvent::Sleep(SleepEvent::Slept {
            agent: id.to_owned(),
            by: by.to_owned(),
        }));
        self.emit_view(true);
        self.flush_fleet(true);
        true
    }

    /// Wake a sleeping or background-deferred agent when work arrives.
    ///
    /// Automatic triggers (`user_initiated == false`) never wake paused agents and never retry if a
    /// previous wake failed (`wake_failed`).
    pub(crate) fn try_wake_for_work(
        &mut self,
        id: &str,
        trigger: &str,
        user_initiated: bool,
    ) -> bool {
        if !self.is_agent_sleeping(id) {
            return false;
        }
        if self.teardowns.is_tearing_down(id) || self.stops.has_finalize_remove(id) {
            return false;
        }
        if self
            .rts
            .get(id)
            .is_some_and(|r| r.alive() || r.login_checking)
        {
            return false;
        }
        if !user_initiated {
            if self.rts.get(id).is_some_and(|r| r.queue.is_paused()) {
                return false;
            }
            if self.sleep.wake_failed.contains_key(id) {
                return false;
            }
        }
        self.wake_agent_inner(id, trigger, user_initiated)
    }

    /// Manual Start / Wake from the UI (`EngineCommand::WakeAgent`).
    pub(crate) fn wake_agent_manual(&mut self, id: &str) -> bool {
        let Some(rec) = self.registry.get(id).cloned() else {
            self.fault("floor.unknown_agent", Some(id), format!("no agent {id}"));
            return false;
        };
        if rec.archived {
            let reason = "agent is archived; restore it first".to_owned();
            self.emit(EngineEvent::Sleep(SleepEvent::Refused {
                agent: id.to_owned(),
                reason: reason.clone(),
            }));
            self.fault(
                "sleep.blocked",
                Some(id),
                format!("cannot wake {id}: {reason}"),
            );
            return false;
        }
        if rec.handed_off_to.is_some() {
            let reason = "agent was handed off".to_owned();
            self.emit(EngineEvent::Sleep(SleepEvent::Refused {
                agent: id.to_owned(),
                reason: reason.clone(),
            }));
            self.fault(
                "sleep.blocked",
                Some(id),
                format!("cannot wake {id}: {reason}"),
            );
            return false;
        }
        if self.teardowns.is_tearing_down(id) || self.stops.has_finalize_remove(id) {
            let reason = "agent is stopping".to_owned();
            self.emit(EngineEvent::Sleep(SleepEvent::Refused {
                agent: id.to_owned(),
                reason: reason.clone(),
            }));
            self.fault(
                "sleep.blocked",
                Some(id),
                format!("cannot wake {id}: {reason}"),
            );
            return false;
        }
        if self
            .rts
            .get(id)
            .is_some_and(|r| r.alive() || r.login_checking)
        {
            return false;
        }
        self.wake_agent_inner(id, "user", true)
    }

    /// Wake triggered by `lead` `agent-requests` (`"action": "start"`).
    pub(crate) fn wake_agent_for_request(&mut self, id: &str) -> bool {
        self.wake_agent_inner(id, "lead-request", true)
    }

    fn wake_agent_inner(&mut self, id: &str, trigger: &str, clear_wake_failed: bool) -> bool {
        let Some(rec) = self.registry.get(id).cloned() else {
            return false;
        };
        let was_persisted_sleep = rec.sleeping;
        if rec.sleeping {
            if let Err(e) = self.registry.set_sleeping(&self.layout, id, false, None) {
                self.fault(
                    "sleep.save",
                    Some(id),
                    format!("cannot clear sleep state for {id}: {e}"),
                );
                return false;
            }
        }
        self.sleep.deferred_awake.insert(id.to_owned());
        if clear_wake_failed {
            self.sleep.wake_failed.remove(id);
        }
        self.sleep.note_activity(id);
        self.sleep
            .waking_since
            .insert(id.to_owned(), Instant::now());

        let provider = self.provider_for(&rec.provider);
        let resumable = provider.supports_session_resume();
        let boot = if id == LEAD_ID && was_persisted_sleep && !resumable {
            self.scan_workflow(false);
            let wf = self.workflow_path_for_agent(&rec);
            Some(crate::protocol::lead_wake_prompt(
                &self.layout,
                &rec,
                wf.as_deref(),
            ))
        } else {
            None
        };

        self.log(
            EventKind::Wake,
            Some(id),
            json!({ "by": trigger, "resumable": resumable }),
        );
        self.emit(EngineEvent::Sleep(SleepEvent::Woken {
            agent: id.to_owned(),
            by: trigger.to_owned(),
        }));
        self.ensure_runtime(id);
        if let Some(rt) = self.rts.get_mut(id) {
            rt.start_error = None;
            rt.not_logged_in = None;
        }
        if self.stops.is_stopping(id) {
            self.stop_session_async(
                id,
                crate::stop::AfterStop::StartSession {
                    boot,
                    forget_session: false,
                    apply_lead_defaults: false,
                    clear_breaker_and_budget: false,
                    clear_session_missing: false,
                    mark_clear_brief_wait: false,
                    spawn_log_event: None,
                },
            );
        } else {
            self.start_session(id, boot);
        }

        let sync_err = self
            .rts
            .get(id)
            .and_then(|r| r.not_logged_in.clone().or_else(|| r.start_error.clone()));
        if let Some(err) = sync_err {
            self.record_wake_failed(id, &err);
            return false;
        }
        self.emit_view(true);
        self.flush_fleet(true);
        true
    }

    /// Manual `Start all` (`EngineCommand::StartAllAgents`): wakes sleeping or background-deferred
    /// permanent agents, excluding temps, archived, handed-off, breaker-stopped, and paused agents.
    pub(crate) fn start_all_sleeping(&mut self) {
        let candidates: Vec<String> = self
            .registry
            .agents
            .iter()
            .filter(|r| {
                !r.is_temp
                    && !r.is_assist()
                    && !r.archived
                    && r.handed_off_to.is_none()
                    && !self.teardowns.is_tearing_down(&r.id)
                    && !self.stops.is_stopping(&r.id)
                    && !self
                        .rts
                        .get(&r.id)
                        .is_some_and(|rt| rt.alive() || rt.login_checking || rt.queue.is_paused())
                    && (r.sleeping
                        || (!self.sessions_booted && !self.sleep.deferred_awake.contains(&r.id))
                        || self.sleep.wake_failed.contains_key(&r.id))
            })
            .map(|r| r.id.clone())
            .collect();
        let mut woken = Vec::new();
        for id in candidates {
            if self.wake_agent_manual(&id) {
                woken.push(id);
            }
        }
        self.emit(EngineEvent::Sleep(SleepEvent::StartedAll { woken }));
    }

    pub(crate) fn set_auto_sleep(&mut self, minutes: u32) {
        self.settings.auto_sleep_minutes = minutes;
        if let Err(e) = self.settings.save(&self.layout) {
            self.fault(
                "sleep.settings_save",
                None,
                format!("cannot save auto-sleep setting: {e}"),
            );
            return;
        }
        self.log(
            EventKind::Settings,
            None,
            json!({ "key": "autoSleepMinutes", "value": minutes }),
        );
        self.emit_view(true);
    }

    pub(crate) fn set_sleep_background_tabs_on_floor(&mut self, enabled: bool) {
        self.cfg.sleep_background_tabs_on_start = enabled;
        if let Some(app_json) = &self.cfg.app_json {
            let res = {
                let _g = lock_app_json();
                let mut st = AppState::load(app_json).unwrap_or_default();
                st.sleep_background_tabs_on_start = enabled;
                st.save(app_json)
            };
            if let Err(e) = res {
                self.fault(
                    "sleep.settings_save",
                    None,
                    format!("cannot save sleepBackgroundTabsOnStart: {e}"),
                );
                return;
            }
        }
        self.log(
            EventKind::Settings,
            None,
            json!({ "key": "sleepBackgroundTabsOnStart", "value": enabled }),
        );
        self.emit(EngineEvent::Sleep(SleepEvent::BackgroundTabsSetting {
            enabled,
        }));
        self.emit_view(true);
    }

    fn record_wake_failed(&mut self, id: &str, reason: &str) {
        self.sleep.waking_since.remove(id);
        self.sleep
            .wake_failed
            .insert(id.to_owned(), reason.to_owned());
        self.log(
            EventKind::Wake,
            Some(id),
            json!({ "outcome": "failed", "reason": reason }),
        );
        self.fault(
            "sleep.wake_failed",
            Some(id),
            format!("wake failed for {id}: {reason}"),
        );
        if self.sleep.pending_clear.remove(id) {
            self.emit_clear(id, ClearStage::Done, Some(reason));
        }
        self.emit_view(true);
        self.emit(EngineEvent::Sleep(SleepEvent::WakeFailed {
            agent: id.to_owned(),
            reason: reason.to_owned(),
        }));
    }

    /// Drive wake completion, wake-first Clear, failed-wake detection, and lead-only auto-sleep.
    pub(crate) fn sleep_tick(&mut self) {
        let waking_ids: Vec<String> = self.sleep.waking_since.keys().cloned().collect();
        for id in waking_ids {
            if self.stops.is_stopping(&id) || self.teardowns.is_tearing_down(&id) {
                continue;
            }
            let Some(rt) = self.rts.get(&id) else {
                self.sleep.waking_since.remove(&id);
                continue;
            };
            if rt.alive() && rt.ready {
                self.sleep.waking_since.remove(&id);
                self.sleep.wake_failed.remove(&id);
                if self.sleep.pending_clear.remove(&id) {
                    self.clear_agent(&id);
                }
                continue;
            }
            if rt.login_checking {
                continue;
            }
            if let Some(err) = rt.not_logged_in.clone().or_else(|| rt.start_error.clone()) {
                self.record_wake_failed(&id, &err);
                continue;
            }
            if rt.session.as_ref().is_some_and(|s| s.is_exited()) {
                self.record_wake_failed(&id, "agent process exited before becoming ready");
            }
        }

        let pending_clears: Vec<String> = self.sleep.pending_clear.iter().cloned().collect();
        for id in pending_clears {
            if self.sleep.waking_since.contains_key(&id) {
                continue;
            }
            if self.rts.get(&id).is_some_and(|r| r.alive() && r.ready) {
                self.sleep.pending_clear.remove(&id);
                self.clear_agent(&id);
            }
        }

        // Decision 3: ONLY `lead` auto-sleeps (workers sleep by hand only).
        if self.settings.auto_sleep_minutes > 0 && self.rts.get(LEAD_ID).is_some_and(|r| r.alive())
        {
            let recorded = self
                .sleep
                .last_activity
                .get(LEAD_ID)
                .map(|t| t.elapsed())
                .or_else(|| self.rts.get(LEAD_ID).map(|r| r.started_at.elapsed()))
                .unwrap_or(Duration::ZERO);
            let key_elapsed = self
                .rts
                .get(LEAD_ID)
                .and_then(|r| r.session.as_ref())
                .and_then(|s| s.since_user_input())
                .unwrap_or(Duration::MAX);
            let effective_idle = recorded.min(key_elapsed);
            if is_idle_due(
                effective_idle,
                self.settings.auto_sleep_minutes,
                self.cfg.auto_sleep_minute_len,
            ) {
                let _ = self.sleep_agent(LEAD_ID, "auto", true);
            }
        }
    }
}
