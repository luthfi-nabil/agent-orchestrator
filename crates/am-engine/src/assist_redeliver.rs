//! The meeting assistant's updates when their delivery fails, and the safety net of its state
//! (milestone 11 fix D1, card AMN-62; plan-m11.md 2.4, 2.6 and 2.9).
//!
//! What happened in a real run: an update was typed, the CLI gave no proof of it (hook, screen) within
//! two `submit_timeout`s, so the queue item FAILED and the queue paused (Feature 12). The CLI took the
//! prompt a little later and answered. A failed item still counts as open, so the panel stayed at
//! "Starting" and no further update went out until the recording ended, and the "no answer" clock was
//! cleared by the late answer. This module is for the assistant only (`is_assist`); an ordinary
//! agent keeps its rule (a failed delivery shows its reason and pauses the queue).
//!
//! 1. **Late proof.** A turn that starts after the failure (a prompt hook, a busy screen), or an answer
//!    to `meeting`, proves the update was taken: the item is marked delivered, the `DeliveryFailed`
//!    pause is removed and the updates go on. The update is never typed a second time.
//! 2. **Real failure.** No turn and no answer within [`EngineConfig::assist_redeliver_wait`] after the
//!    failure: the same item (its text holds the speech of that update, so nothing is lost) is put back
//!    in the queue once. The wait is long on purpose: the first try already took 2 x `submit_timeout`
//!    (16 s) and the late proof of the real run came 5 s after that, so a proof that is only late must
//!    have had time to show before the text is typed again (the second typing clears the input line
//!    first, but a CLI that did take the first one would answer twice). A second failure of the same
//!    item is a stall with its reason and "Start again".
//! 3. **Safety net.** While a Realtime recording runs and the assistant is not stalled, a state
//!    that is Starting, Reading or Catching up (never Paused) and has not moved for
//!    `assist_no_answer` becomes a stall: no path leaves the panel at "Starting" without a message.
//!
//! [`EngineConfig::assist_redeliver_wait`]: crate::EngineConfig::assist_redeliver_wait

use crate::floor::Floor;
use am_core::assist::{AssistState, StallReason};
use am_core::eventlog::EventKind;
use am_core::queue::{ItemState, PauseKind, QueueKind};
use am_core::registry::AgentState;
use serde_json::json;
use std::time::{Duration, Instant};

impl Floor {
    /// Inspect the assistant's active [`SentUpdate`](crate::assist::SentUpdate), if any. `true`:
    /// the assistant was stalled and the watch must go no further this tick.
    pub(crate) fn assist_check_delivery(&mut self, agent: &str) -> bool {
        let wait = self.cfg.assist_redeliver_wait;
        let no_answer = self.cfg.assist_no_answer;
        let Some(sent) = self.assist.run.as_ref().and_then(|r| r.sent.clone()) else {
            return false;
        };
        let Some(rt) = self.rts.get(agent) else {
            return false;
        };
        let item_info = rt.queue.get(&sent.item).map(|i| (i.state, i.kind));
        let rt_turns = rt.turn_starts;
        let rt_state = rt.state;
        let has_in_flight = rt.in_flight.is_some();
        // D1: a failed delivery goes from "in flight" to idle and is NOT a turn that came back:
        // only a turn that really runs counts (no prompt in flight and not idle, or a prompt
        // with proof). A prompt still waiting for its proof is not a turn.
        let turn_running = rt
            .in_flight
            .as_ref()
            .map_or(rt.state != AgentState::Idle, |f| f.proven);
        let idle = rt.state == AgentState::Idle && rt.in_flight.is_none();
        let has_any_failed = rt.queue.items.iter().any(|i| i.state == ItemState::Failed);
        let has_df_pause = rt.queue.has_pause(PauseKind::DeliveryFailed);

        match item_info {
            // S18: cancelled or gone from queue -> settle immediately, clear stale DeliveryFailed
            // pause if no failed items remain, and stop the no-answer clock.
            None | Some((ItemState::Cancelled, _)) => {
                if !has_any_failed && has_df_pause {
                    if let Some(rt) = self.rts.get_mut(agent) {
                        rt.queue.remove_pause(PauseKind::DeliveryFailed);
                    }
                    self.qdirty.insert(agent.to_owned());
                }
                if let Some(run) = self.assist.run.as_mut() {
                    run.sent = None;
                    run.net_stalled_in = None;
                    run.state_since = Instant::now();
                }
                false
            }
            Some((ItemState::Failed, QueueKind::Meeting)) => {
                let provider = self
                    .assist
                    .run
                    .as_ref()
                    .map(|r| r.provider.clone())
                    .unwrap_or_default();
                let custom_no_markers = !self.provider_for(&provider).uses_telemetry()
                    && crate::provider_screen::markers_for(&provider)
                        .busy
                        .is_empty();
                // S20: only providers without screen busy markers or hooks (e.g. `custom`) may
                // treat `Active && in_flight.is_none()` as late proof; others rely on `turn_starts`.
                let turned = rt_turns > sent.turns_at
                    || (custom_no_markers && rt_state == AgentState::Active && !has_in_flight);
                if turned {
                    self.assist_late_proof(agent, "turn");
                    // M11R-6: if that late turn already ended before this watch tick, settle now.
                    if idle {
                        if let Some(run) = self.assist.run.as_mut() {
                            run.sent = None;
                        }
                    }
                    return false;
                }
                let failed_at = match sent.failed_at {
                    Some(t) => t,
                    None => {
                        let now = Instant::now();
                        if let Some(run) = self.assist.run.as_mut() {
                            if let Some(s) = run.sent.as_mut() {
                                s.failed_at = Some(now);
                            }
                        }
                        now
                    }
                };
                if failed_at.elapsed() >= wait {
                    if sent.tries >= 2 {
                        // Typed twice, no proof twice. Not sticky: a late proof still clears it.
                        self.assist_stall(
                            StallReason::Other,
                            Some(
                                "the assistant did not take the update: no proof it was submitted after typing it twice"
                                    .into(),
                            ),
                            None,
                            false,
                        );
                        return true;
                    }
                    // Put the same item back for one more try (the speech stays in it).
                    let (ok, turns) = {
                        let Some(rt) = self.rts.get_mut(agent) else {
                            return false;
                        };
                        let ok = rt.queue.retry(&sent.item).is_ok();
                        rt.queue.remove_pause(PauseKind::DeliveryFailed);
                        (ok, rt.turn_starts)
                    };
                    self.qdirty.insert(agent.to_owned());
                    if ok {
                        self.log(
                            EventKind::Submit,
                            Some(agent),
                            json!({ "source": "app", "kind": "meeting", "outcome": "requeued",
                                "reason": "no turn and no answer after the failed delivery", "item": sent.item }),
                        );
                        let now = Instant::now();
                        if let Some(run) = self.assist.run.as_mut() {
                            if let Some(s) = run.sent.as_mut() {
                                s.failed_at = None;
                                s.since = now;
                                s.turns_at = turns;
                                s.saw_turn = false;
                                s.tries = s.tries.saturating_add(1);
                            }
                            run.state_since = now;
                        }
                    }
                    return false;
                }
                if sent.since.elapsed() >= no_answer {
                    self.assist_stall(StallReason::NoAnswer, None, None, false);
                    return true;
                }
                false
            }
            Some((ItemState::Queued | ItemState::Delivering, _)) => {
                if sent.failed_at.is_some() {
                    let now = Instant::now();
                    if let Some(run) = self.assist.run.as_mut() {
                        if let Some(s) = run.sent.as_mut() {
                            s.failed_at = None;
                            s.since = now;
                            s.turns_at = rt_turns;
                            s.saw_turn = false;
                        }
                    }
                    return false;
                }
                if sent.since.elapsed() >= no_answer {
                    self.assist_stall(StallReason::NoAnswer, None, None, false);
                    return true;
                }
                false
            }
            Some((ItemState::Delivered, _)) | Some((ItemState::Failed, _)) => {
                let turned = rt_turns > sent.turns_at;
                let mut settled = false;
                if let Some(run) = self.assist.run.as_mut() {
                    if let Some(s) = run.sent.as_mut() {
                        s.failed_at = None;
                        if turn_running {
                            s.saw_turn = true;
                        } else if (s.saw_turn || turned) && idle {
                            // the turn came back: the wait is over (S7: no elapsed check on this tick)
                            run.sent = None;
                            settled = true;
                        } else if turned {
                            s.saw_turn = true;
                        }
                    }
                }
                if !settled && sent.since.elapsed() >= no_answer {
                    self.assist_stall(StallReason::NoAnswer, None, None, false);
                    return true;
                }
                false
            }
        }
    }

    /// The assistant's failed update was taken after all (`how`: `turn` or `answer`): delivered, the
    /// pause goes, the next update can go out. Does nothing when no failed update is tracked.
    pub(crate) fn assist_late_proof(&mut self, agent: &str, how: &str) {
        let Some(item_id) = self
            .assist
            .run
            .as_ref()
            .and_then(|r| r.sent.as_ref())
            .map(|s| s.item.clone())
        else {
            return;
        };
        let Some(rt) = self.rts.get_mut(agent) else {
            return;
        };
        let failed = rt
            .queue
            .get(&item_id)
            .is_some_and(|i| i.state == ItemState::Failed && i.kind == QueueKind::Meeting);
        if !failed {
            return;
        }
        let proof = format!("late-{how}");
        if let Some(i) = rt.queue.items.iter_mut().find(|i| i.id == item_id) {
            i.proof = Some(proof.clone());
        }
        // harmless: the item is already gone or in the state wanted
        let _ = rt.queue.mark_delivered(&item_id);
        rt.queue.remove_pause(PauseKind::DeliveryFailed);
        self.qdirty.insert(agent.to_owned());
        self.log(
            EventKind::Submit,
            Some(agent),
            json!({ "source": "app", "kind": "meeting", "proof": proof, "outcome": "ok",
                "late": true, "item": item_id }),
        );
        if let Some(run) = self.assist.run.as_mut() {
            if let Some(s) = run.sent.as_mut() {
                s.failed_at = None;
                // M11R-6: if a late turn already completed before `assist_watch` saw it running,
                // `saw_turn` lets `assist_check_delivery` settle `run.sent` on idle.
                s.saw_turn = true;
            }
            if how == "answer" {
                run.sent = None;
            }
            run.state_since = Instant::now();
        }
    }

    /// Move to `st`, the state the agent shows, unless the safety net says the assistant is stuck:
    /// a waiting state (`Starting`, `Reading`, `CatchingUp` — never `Paused`) that has not moved
    /// for `assist_no_answer` while a Realtime recording runs is a stall.
    pub(crate) fn assist_follow(&mut self, st: AssistState) {
        let limit = self.cfg.assist_no_answer;
        let recording = self.meetings.realtime_recording().is_some();
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        if let Some(held) = run.net_stalled_in {
            if held == st && run.view.state == AssistState::Stalled {
                // still stuck in the same state: the stall stays
                return;
            }
            run.net_stalled_in = None;
        }
        if run.watch_state != st {
            run.watch_state = st;
            run.state_since = Instant::now();
        }
        let waiting = matches!(
            st,
            AssistState::Starting | AssistState::Reading | AssistState::CatchingUp
        );
        // M11R-5: when `delivered && run.paused`, `assist_watch` passes `AssistState::Paused` so
        // `waiting` is false and normal pause never stalls; when `!delivered`, pausing must not
        // disable the safety net for `Starting` / `CatchingUp`.
        if recording && waiting && run.stopping.is_none() && run.state_since.elapsed() >= limit {
            run.net_stalled_in = Some(st);
            let text = format!(
                "the assistant has been at \"{}\" for {} with no progress",
                state_label(st),
                duration_words(limit)
            );
            self.assist_stall(StallReason::NoAnswer, Some(text), None, false);
            return;
        }
        self.assist_set_state(st);
    }
}

fn state_label(s: AssistState) -> &'static str {
    match s {
        AssistState::Starting => "Starting",
        AssistState::Reading => "Reading",
        AssistState::CatchingUp => "Catching up",
        _ => "Listening",
    }
}

/// "3 minutes", "1 minute", "90 seconds".
fn duration_words(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 60 && s % 60 == 0 {
        let m = s / 60;
        format!("{m} minute{}", if m == 1 { "" } else { "s" })
    } else {
        format!("{s} second{}", if s == 1 { "" } else { "s" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_words() {
        assert_eq!(duration_words(Duration::from_secs(180)), "3 minutes");
        assert_eq!(duration_words(Duration::from_secs(60)), "1 minute");
        assert_eq!(duration_words(Duration::from_secs(90)), "90 seconds");
        assert_eq!(duration_words(Duration::from_secs(1)), "1 second");
    }
}
