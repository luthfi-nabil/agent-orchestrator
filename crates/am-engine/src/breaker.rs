//! Circuit breaker engine actions: forced steer/constrain prompts, process stop on `Stop`,
//! 30-minute step-down and user reset (plan.md section 3.9, M5-B06, F8.1a–i).

use crate::floor::Floor;
use am_core::breaker::{BreakerLevel, TripRecord};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::queue::{PauseKind, QueueItem, QueueSource};
use am_core::Act;
use chrono::Utc;
use serde_json::json;

impl Floor {
    pub(crate) fn apply_trip(&mut self, trip: TripRecord) {
        self.log(
            EventKind::Breaker,
            Some(&trip.agent),
            json!({
                "rule": trip.rule,
                "level": trip.level.as_str(),
                "detail": trip.detail,
            }),
        );
        let reason_text = format!("{}: {}", trip.rule, trip.detail);
        // The meeting assistant (milestone 11) answers many similar turns: only `storm` applies to
        // it, and it stalls the assistant instead of steering it (F19.6a, plan 2.9).
        if self
            .registry
            .get(&trip.agent)
            .is_some_and(|a| a.is_assist())
        {
            if trip.rule == "storm" {
                self.assist_storm(&trip.agent);
            }
            return;
        }
        match trip.level {
            BreakerLevel::None => {}
            BreakerLevel::Steer => {
                if let Some(prompt) = trip.forced_prompt() {
                    self.add_forced_item(
                        &trip.agent,
                        QueueItem::now_prompt(QueueSource::App, prompt),
                    );
                }
                if trip.agent != LEAD_ID {
                    self.send_app_note(
                        LEAD_ID,
                        &format!("Circuit breaker steered {}", trip.agent),
                        &format!(
                            "Agent `{}` tripped `{}` ({}) -> level `steer`.",
                            trip.agent, trip.rule, trip.detail
                        ),
                    );
                }
            }
            BreakerLevel::Constrain => {
                self.pause_add(&trip.agent, PauseKind::Constrain, Some(reason_text), None);
                if let Some(prompt) = trip.forced_prompt() {
                    self.add_forced_item(
                        &trip.agent,
                        QueueItem::now_prompt(QueueSource::App, prompt),
                    );
                }
                if trip.agent != LEAD_ID {
                    self.send_app_message(
                        LEAD_ID,
                        &format!("Circuit breaker constrained {}", trip.agent),
                        &format!(
                            "Agent `{}` tripped `{}` ({}) -> level `constrain` (only user, app and orchestrator items are delivered).",
                            trip.agent, trip.rule, trip.detail
                        ),
                    );
                }
            }
            BreakerLevel::Stop => {
                self.stop_session_async(&trip.agent, crate::stop::AfterStop::None);
                self.pause_remove(&trip.agent, PauseKind::Constrain);
                self.pause_add(&trip.agent, PauseKind::BreakerStop, Some(reason_text), None);
                if trip.agent != LEAD_ID {
                    self.send_app_message(
                        LEAD_ID,
                        &format!("Circuit breaker stopped {}", trip.agent),
                        &format!(
                            "Agent `{}` tripped `{}` ({}) -> level `stop`. Its process was ended and its queue holds (`breaker-stop`).",
                            trip.agent, trip.rule, trip.detail
                        ),
                    );
                }
            }
        }
    }

    pub(crate) fn tick_breaker(&mut self) {
        let stepped = self.breaker.step_down_due(Utc::now());
        for (agent, old, new) in stepped {
            if old == BreakerLevel::Constrain && new != BreakerLevel::Constrain {
                self.pause_remove(&agent, PauseKind::Constrain);
            }
            self.log(
                EventKind::Breaker,
                Some(&agent),
                json!({
                    "action": "step-down",
                    "from": old.as_str(),
                    "to": new.as_str(),
                }),
            );
        }
    }

    pub(crate) fn reset_breaker(&mut self, agent: &str) {
        self.breaker.reset_agent(agent);
        self.pause_remove(agent, PauseKind::Constrain);
        self.log(
            EventKind::Breaker,
            Some(agent),
            json!({ "action": "reset", "level": "none" }),
        );
    }

    pub(crate) fn on_outbox_routed(
        &mut self,
        from: &str,
        to: &str,
        act: Act,
        subject: &str,
        body: &str,
        in_reply_to: Option<&str>,
    ) {
        // F19.6a: the `repeat` and `ping-pong` rules do not apply to the meeting assistant.
        if self.teardowns.is_tearing_down(from)
            || self.registry.get(from).is_some_and(|a| a.is_assist())
        {
            return;
        }
        let trips =
            self.breaker
                .on_outbox_message(from, to, act, subject, body, in_reply_to, Utc::now());
        for t in trips {
            self.apply_trip(t);
        }
    }

    pub(crate) fn on_turn_finished_screen(&mut self, agent: &str, provider: &str) {
        if self.registry.get(agent).is_some_and(|a| a.is_assist()) {
            return; // F19.6a: no `repeat` rule for the meeting assistant
        }
        let Some(screen) = self
            .rts
            .get(agent)
            .and_then(|r| r.session.as_ref())
            .map(|s| s.text())
        else {
            return;
        };
        let tail = crate::provider_screen::transcript_tail(provider, &screen, 10);
        if tail.is_empty() {
            return;
        }
        if let Some(trip) = self.breaker.on_turn_end_screen(agent, &tail, Utc::now()) {
            self.apply_trip(trip);
        }
    }
}
