//! The clear flow (plan 3.5): summary first, then the reset.

use crate::api::*;
use crate::floor::Floor;
use crate::protocol;
use crate::runtime::*;
use am_core::eventlog::EventKind;
use am_core::queue::{ItemState, QueueItem, QueueKind};
use am_core::registry::AgentState;
use serde_json::json;
use std::time::Instant;

impl Floor {
    /// Clear with a summary first: the agent is asked to update `handoff.md` and `memory.md`; when
    /// that turn ends (or `clear_summary_timeout` after the prompt was delivered) the app checks
    /// the files, trims them and resets the context. An agent that is not running gets a fresh
    /// session at its next start instead (no reset can be typed).
    pub(crate) fn clear_agent(&mut self, id: &str) {
        if self.teardowns.is_tearing_down(id) || self.stops.has_finalize_remove(id) {
            return;
        }
        let Some(rec) = self.registry.get(id).cloned() else {
            return;
        };
        if rec.archived {
            return;
        }
        if self.rts.get(id).is_some_and(|r| r.clear_flow.is_some()) {
            return; // already clearing
        }
        if self.is_agent_sleeping(id) {
            self.sleep.pending_clear.insert(id.to_owned());
            if !self.try_wake_for_work(id, "clear", true) {
                self.sleep.pending_clear.remove(id);
                let why = self
                    .sleep
                    .wake_failed
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| "cannot wake sleeping agent".into());
                self.emit_clear(id, ClearStage::Done, Some(&why));
            }
            return;
        }
        if self.stops.is_stopping(id) {
            self.emit_clear(id, ClearStage::Done, Some("agent is stopping"));
            return;
        }
        if self.is_question_waiting(id, None) {
            self.fault(
                "clear.question_waiting",
                Some(id),
                format!(
                    "cannot clear {}: a question is waiting in the terminal",
                    rec.name
                ),
            );
            return;
        }
        let (alive, paused) = self
            .rts
            .get(id)
            .map_or((false, false), |r| (r.alive(), r.queue.is_paused()));
        if !alive {
            return self.clear_stopped(id);
        }
        if paused {
            return self.clear_unsummarised(id, "queue paused");
        }
        let item = QueueItem::prompt(
            am_core::queue::QueueSource::App,
            protocol::summary_prompt(&self.layout, &rec),
        );
        let Some(rt) = self.rts.get_mut(id) else {
            return;
        };
        // The app's own item is not refused by the queue cap (M4-R2).
        let item_id = rt.queue.add_forced(item, false);
        rt.clear_flow = Some(ClearFlow {
            item_id,
            since: std::time::SystemTime::now(),
            started: None,
        });
        self.qdirty.insert(id.to_owned());
        self.log(EventKind::Clear, Some(id), json!({ "stage": "summary" }));
        self.emit_clear(id, ClearStage::Summary, None);
    }

    /// The agent is not running: no reset can be typed. Forget the saved session so the next
    /// start is fresh (M4-R2), stamp `handoff.md`, and queue nothing.
    pub(crate) fn clear_stopped(&mut self, id: &str) {
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_file(self.session_id_file(id));
        self.log(
            EventKind::Clear,
            Some(id),
            json!({ "method": "fresh-start", "why": "agent not running" }),
        );
        self.write_clear_summary(id, std::time::SystemTime::now(), "agent not running", false);
        self.emit_clear(
            id,
            ClearStage::Done,
            Some("agent not running: its next start is fresh"),
        );
    }

    /// The agent cannot be asked for a summary (queue paused): the app writes the handoff stamp
    /// itself ("clear requested": the reset waits behind the pause) and queues the reset.
    pub(crate) fn clear_unsummarised(&mut self, id: &str, why: &str) {
        self.write_clear_summary(id, std::time::SystemTime::now(), why, true);
        self.finish_clear(id, why);
    }

    /// Move a pending clear along: reset once the summary turn is over, given up, or timed out.
    pub(crate) fn advance_clear(&mut self, id: &str) {
        if self.teardowns.is_tearing_down(id) || self.stops.is_stopping(id) {
            return;
        }
        if self.rts.get(id).is_some_and(|r| r.clear_flow.is_some())
            && self.is_question_waiting(id, None)
        {
            return;
        }
        let timeout = self.cfg.clear_summary_timeout;
        let Some(rt) = self.rts.get_mut(id) else {
            return;
        };
        // After the reset: tell the UI when the new brief is in.
        if rt.clear_flow.is_none() && rt.clear_brief_wait > 0 {
            let brief_open = rt
                .queue
                .items
                .iter()
                .any(|i| i.kind == QueueKind::Brief && i.state.is_open())
                || rt.brief.is_some();
            let step = rt.clear_brief_wait;
            if brief_open && step == 1 {
                rt.clear_brief_wait = 2;
                self.emit_clear(id, ClearStage::Brief, None);
            } else if !brief_open {
                rt.clear_brief_wait = 0;
                if step == 1 {
                    self.emit_clear(id, ClearStage::Brief, None);
                }
                self.emit_clear(id, ClearStage::Done, None);
            }
            return;
        }
        let Some(flow) = rt.clear_flow.as_mut() else {
            return;
        };
        let item_state = rt.queue.get(&flow.item_id).map(|i| i.state);
        if flow.started.is_none() && item_state == Some(ItemState::Delivered) {
            flow.started = Some(Instant::now());
        }
        let timed_out = flow.started.is_some_and(|s| s.elapsed() >= timeout);
        let turn_over = rt.state == AgentState::Idle && rt.in_flight.is_none();
        let go = timed_out
            || !rt.alive()
            || match item_state {
                Some(ItemState::Delivered) => turn_over,
                Some(ItemState::Queued) | Some(ItemState::Delivering) => false,
                // failed, cancelled by the user, or gone: give the summary up and reset
                _ => true,
            };
        if !go {
            return;
        }
        let flow = rt.clear_flow.take().unwrap();
        let reason = match item_state {
            Some(ItemState::Delivered) if turn_over => "summary saved",
            Some(ItemState::Failed) => "summary prompt failed",
            Some(ItemState::Cancelled) | None => "summary prompt cancelled",
            _ if !rt.alive() => "agent stopped before the summary",
            _ => "summary timed out",
        };
        // Never leave the summary prompt behind to be typed after the reset; a failed one must
        // not keep the queue paused.
        if let Some(i) = rt.queue.get(&flow.item_id) {
            if i.state.is_open() {
                let was_failed = i.state == ItemState::Failed;
                // harmless: the item is already gone or in the state wanted
                let _ = rt.queue.cancel(&flow.item_id);
                if was_failed
                    && rt
                        .queue
                        .has_pause(am_core::queue::PauseKind::DeliveryFailed)
                {
                    rt.queue.resume();
                }
            }
        }
        if rt
            .in_flight
            .as_ref()
            .is_some_and(|f| f.item_id == flow.item_id)
        {
            rt.in_flight = None;
        }
        self.qdirty.insert(id.to_owned());
        self.write_clear_summary(id, flow.since, reason, false);
        self.finish_clear(id, reason);
    }

    /// Check what the agent saved, stamp `handoff.md` if it did not, and trim both files.
    pub(crate) fn write_clear_summary(
        &mut self,
        id: &str,
        since: std::time::SystemTime,
        reason: &str,
        requested_only: bool,
    ) {
        let Some(rec) = self.registry.get(id).cloned() else {
            return;
        };
        let a = self.layout.agent(id);
        let stamp = if requested_only {
            am_core::memory::stamp_clear_requested(&a, &rec.name, since)
        } else {
            am_core::memory::stamp_clear_summary(&a, &rec.name, since)
        };
        let stamped = match stamp {
            Ok(s) => s,
            Err(e) => {
                self.fault(
                    "clear.stamp",
                    Some(id),
                    format!("cannot stamp handoff.md of {id}: {e}"),
                );
                false
            }
        };
        self.log(
            EventKind::Clear,
            Some(id),
            json!({ "stage": "summary-done", "result": reason, "stamped": stamped }),
        );
        self.compact_memory(id);
    }

    pub(crate) fn emit_clear(&self, id: &str, stage: ClearStage, result: Option<&str>) {
        self.emit(EngineEvent::Clear(ClearEvent {
            agent: id.to_owned(),
            stage,
            result: result.map(str::to_owned),
        }));
    }

    /// The reset itself: inject the provider's clear (the new start brief follows when it is
    /// confirmed) or restart the process. `result` is the outcome of the summary step.
    pub(crate) fn finish_clear(&mut self, id: &str, result: &str) {
        let Some(rec) = self.registry.get(id).cloned() else {
            return;
        };
        if !self.rts.get(id).is_some_and(|r| r.alive()) {
            // Nothing to type into: the next start must not resume the old session (M4-R2).
            // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
            let _ = std::fs::remove_file(self.session_id_file(id));
            self.emit_clear(id, ClearStage::Done, Some(result));
            return;
        }
        let provider = self.provider_for(&rec.provider);
        self.log(
            EventKind::Clear,
            Some(id),
            json!({ "method": if provider.clear_text().is_some() { "inject" } else { "restart" } }),
        );
        match provider.clear_text() {
            Some(_) => {
                // The clear is itself a queue item, ahead of anything that arrived during the
                // summary (M4-R4): later items wait for the new start brief, which is queued in
                // front when the clear is confirmed. The cap does not apply (M4-R2).
                if let Some(rt) = self.rts.get_mut(id) {
                    rt.queue.add_forced(QueueItem::clear(), true);
                    self.qdirty.insert(id.to_owned());
                }
                self.emit_clear(id, ClearStage::Reset, Some(result));
            }
            None => {
                self.scan_workflow(false);
                let wf = self.workflow_path_for_agent(&rec);
                let boot = Some(protocol::start_prompt(&self.layout, &rec, wf.as_deref()));
                self.emit_clear(id, ClearStage::Reset, Some(result));
                self.stop_session_async(
                    id,
                    crate::stop::AfterStop::StartSession {
                        boot,
                        forget_session: true,
                        apply_lead_defaults: false,
                        clear_breaker_and_budget: false,
                        clear_session_missing: false,
                        mark_clear_brief_wait: true,
                        spawn_log_event: None,
                    },
                );
            }
        }
    }
}
