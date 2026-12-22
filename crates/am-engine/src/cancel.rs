//! Turn cancellation state machine (`M23a-B04`, `plan-m23a.md` section 4.3, 10 L2, 11.1).
//!
//! `Cancels` is held by `Floor` so cancel state stays out of `floor.rs` and `runtime.rs`.

use crate::api::{ComposerEvent, DeliveryStatus, EngineEvent};
use crate::floor::{now_iso, Floor};
use crate::provider_registry::key_spec_text;
use crate::provider_screen::{self, InputBoxCheck, ScreenState};
use crate::runtime::{CarriedTurn, FlightInfo, TurnEdge, TurnOutcome};
use am_core::attachment::Attachment;
use am_core::eventlog::EventKind;
use am_core::message;
use am_core::queue::{ItemState, PauseKind, QueueItem, QueueKind, QueueSource};
use am_core::registry::AgentState;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

const ESC_ESC_GAP: Duration = Duration::from_millis(200);
const DIRTY_INPUT_WARNING: &str =
    "Leftover text is still in the terminal input box — clear it in the terminal before sending.";

#[derive(Debug, Default)]
pub(crate) struct Cancels {
    pub(crate) pending: HashMap<String, PendingCancel>,
    /// Agents whose terminal input box still holds leftover text after a cancel.
    pub(crate) dirty_input: HashMap<String, Option<String>>,
    /// Cancelled user-prompt items whose floor attachment copies must stay alive for "Send again".
    pub(crate) retained_attachments: std::collections::HashSet<(String, String)>,
    /// Carried `Messages` turns that were filed when a joined turn was cancelled, keyed by `(agent, item_id)`.
    pub(crate) carried_on_cancel: HashMap<(String, String), Vec<CarriedTurn>>,
}

#[derive(Debug, Clone)]
pub(crate) struct PendingCancel {
    pub(crate) sent_at: Instant,
    pub(crate) item_id: Option<String>,
    pub(crate) kind: Option<QueueKind>,
    pub(crate) source: Option<QueueSource>,
    pub(crate) message_ids: Vec<String>,
    pub(crate) snippet: Option<String>,
    pub(crate) telemetry_stop_seen: bool,
    pub(crate) saw_interrupt_hook: bool,
    pub(crate) phase: CancelPhase,
}

#[derive(Debug, Clone)]
pub(crate) enum CancelPhase {
    WaitingEnd {
        second_key_due: Option<(Instant, Vec<u8>)>,
    },
    ClearingInput {
        sent_at: Instant,
    },
}

impl Cancels {
    pub(crate) fn is_pending(&self, agent: &str) -> bool {
        self.pending.contains_key(agent)
    }

    pub(crate) fn has_dirty_input(&self, agent: &str) -> bool {
        self.dirty_input.contains_key(agent)
    }

    pub(crate) fn retain_attachments(&mut self, agent: &str, item: &str) {
        self.retained_attachments
            .insert((agent.to_owned(), item.to_owned()));
    }

    pub(crate) fn is_retained(&self, agent: &str, item: &str) -> bool {
        self.retained_attachments
            .contains(&(agent.to_owned(), item.to_owned()))
    }

    pub(crate) fn remove_agent(&mut self, agent: &str) {
        self.pending.remove(agent);
        self.dirty_input.remove(agent);
        self.retained_attachments.retain(|(a, _)| a != agent);
        self.carried_on_cancel.retain(|(a, _), _| a != agent);
    }

    pub(crate) fn prune_retained(&mut self, agent: &str, keep: impl Fn(&str) -> bool) {
        self.retained_attachments
            .retain(|(a, item)| a != agent || keep(item));
    }
}

fn existing_attachments(atts: &[Attachment]) -> Vec<Attachment> {
    atts.iter()
        .filter(|a| Path::new(&a.path).exists())
        .cloned()
        .collect()
}

fn push_unique(dst: &mut Vec<String>, src: impl IntoIterator<Item = String>) {
    for id in src {
        if !dst.contains(&id) {
            dst.push(id);
        }
    }
}

impl Floor {
    fn refuse_cancel(&mut self, agent: &str, reason: impl Into<String>) {
        self.emit(EngineEvent::Composer(ComposerEvent::CancelRefused {
            agent: agent.to_owned(),
            reason: reason.into(),
        }));
    }

    pub(crate) fn cancel_turn(&mut self, agent: &str) {
        let Some(rec) = self.registry.get(agent).cloned() else {
            self.refuse_cancel(agent, format!("unknown agent `{agent}`"));
            return;
        };
        if rec.archived {
            self.refuse_cancel(agent, "the agent is archived");
            return;
        }
        if rec.is_assist() {
            self.refuse_cancel(agent, "meeting assistant turns are managed automatically");
            return;
        }
        if self.cancels.is_pending(agent) {
            self.refuse_cancel(agent, "cancel is already in progress");
            return;
        }
        if self.stops.is_stopping(agent) {
            self.refuse_cancel(agent, "the agent is stopping");
            return;
        }
        let Some(rt) = self.rts.get(agent) else {
            self.refuse_cancel(agent, "the agent is not running");
            return;
        };
        let Some(session) = rt.session.clone().filter(|_| rt.alive()) else {
            self.refuse_cancel(agent, "the agent is not running");
            return;
        };
        let provider = self.provider_for(&rec.provider);
        let key_bytes = provider.cancel_key();
        if !provider.cancel_supported() || key_bytes.is_empty() {
            self.refuse_cancel(
                agent,
                format!(
                    "cancel is not enabled for {}; configure a cancel key in Providers settings",
                    rec.provider
                ),
            );
            return;
        }
        // Section 10 L2: refuse Cancel while a Brief, Clear, or Meeting item is running.
        if rt.brief.is_some()
            || rt.in_flight.as_ref().is_some_and(|f| {
                matches!(
                    f.kind,
                    QueueKind::Brief | QueueKind::Clear | QueueKind::Meeting
                )
            })
        {
            self.refuse_cancel(
                agent,
                "cannot cancel a brief, clear, or meeting update turn",
            );
            return;
        }
        let screen = session.text();
        if !rt.open_questions.is_empty() || provider.at_question_dialog(&screen) {
            self.refuse_cancel(
                agent,
                "a question is waiting in the terminal; answer or dismiss it there",
            );
            return;
        }
        if provider.at_permission_prompt(&screen) {
            self.refuse_cancel(
                agent,
                "a permission or dialog prompt is waiting in the terminal; answer or reject it there",
            );
            return;
        }
        if provider_screen::is_modal_dialog(&rec.provider, &screen) {
            self.refuse_cancel(agent, "a dialog is open in the terminal; close it there");
            return;
        }
        let inject_pending = session.inject_pending();
        if rt.state != AgentState::Active && !inject_pending {
            self.refuse_cancel(agent, "agent is already idle");
            return;
        }

        let mut message_ids: Vec<String> = rt
            .carried_turns
            .iter()
            .flat_map(|c| c.message_ids.iter().cloned())
            .collect();
        if let Some(f) = &rt.in_flight {
            push_unique(&mut message_ids, f.message_ids.iter().cloned());
        }
        let item_id = rt.in_flight.as_ref().map(|f| f.item_id.clone());
        let kind = rt.in_flight.as_ref().map(|f| f.kind);
        let source = rt.in_flight.as_ref().map(|f| f.source);
        let snippet = rt
            .in_flight
            .as_ref()
            .map(|f| f.snippet.clone())
            .filter(|s| !s.is_empty());

        // Step 2: Pre-Enter paste still in flight — abort without sending Esc.
        if inject_pending {
            session.inject_abort();
            if let Some(rt_mut) = self.rts.get_mut(agent) {
                rt_mut.interrupt_sent = None;
            }
            let pending = PendingCancel {
                sent_at: Instant::now(),
                item_id: item_id.clone(),
                kind,
                source,
                message_ids,
                snippet: snippet.clone(),
                telemetry_stop_seen: false,
                saw_interrupt_hook: false,
                phase: CancelPhase::ClearingInput {
                    sent_at: Instant::now(),
                },
            };
            self.log(
                EventKind::Cancel,
                Some(agent),
                json!({ "phase": "aborted-paste", "provider": rec.provider, "item": item_id }),
            );
            if provider.clear_input_verified() {
                if let Some(keys) = provider.clear_input_keys() {
                    // harmless: a dead terminal is handled by cancel_tick
                    let _ = session.write_raw(keys);
                    self.cancels.pending.insert(agent.to_owned(), pending);
                    self.emit_view(false);
                    return;
                }
            }
            let warning = if provider_screen::input_box_has_text(
                &rec.provider,
                &session.text(),
                snippet.as_deref(),
            ) == InputBoxCheck::HasText
            {
                self.cancels.dirty_input.insert(agent.to_owned(), snippet);
                Some(DIRTY_INPUT_WARNING.to_owned())
            } else {
                None
            };
            self.finalize_cancel(agent, pending, warning);
            return;
        }

        // Step 3: Send the cancel key ONCE (for `esc+esc`, send first Esc now and second 200 ms later).
        let (first_bytes, second_key_due) = if key_bytes == b"\x1b\x1b" {
            (
                &key_bytes[..1],
                Some((Instant::now() + ESC_ESC_GAP, key_bytes[1..].to_vec())),
            )
        } else {
            (key_bytes.as_slice(), None)
        };
        if let Err(e) = session.write_raw(first_bytes) {
            self.emit(EngineEvent::Composer(ComposerEvent::CancelFailed {
                agent: agent.to_owned(),
                reason: format!("cannot write cancel key to terminal: {e}"),
            }));
            return;
        }
        if let Some(rt_mut) = self.rts.get_mut(agent) {
            rt_mut.interrupt_sent = None;
        }
        self.cancels.pending.insert(
            agent.to_owned(),
            PendingCancel {
                sent_at: Instant::now(),
                item_id: item_id.clone(),
                kind,
                source,
                message_ids,
                snippet,
                telemetry_stop_seen: false,
                saw_interrupt_hook: false,
                phase: CancelPhase::WaitingEnd { second_key_due },
            },
        );
        self.log(
            EventKind::Cancel,
            Some(agent),
            json!({
                "phase": "sent",
                "provider": rec.provider,
                "key": key_spec_text(&key_bytes),
                "item": item_id,
            }),
        );
        self.emit_view(false);
    }

    pub(crate) fn cancels_note_signals(&mut self, id: &str, stop: bool, interrupt_hook: bool) {
        if let Some(p) = self.cancels.pending.get_mut(id) {
            if stop {
                p.telemetry_stop_seen = true;
            }
            if interrupt_hook {
                p.saw_interrupt_hook = true;
            }
        }
    }

    pub(crate) fn refresh_dirty_input(&mut self, id: &str) {
        let Some(snippet) = self.cancels.dirty_input.get(id).cloned() else {
            return;
        };
        let Some(rec) = self.registry.get(id) else {
            self.cancels.dirty_input.remove(id);
            return;
        };
        let Some(rt) = self.rts.get(id) else {
            self.cancels.dirty_input.remove(id);
            return;
        };
        let Some(session) = rt.session.as_ref().filter(|_| rt.alive()) else {
            self.cancels.dirty_input.remove(id);
            return;
        };
        if provider_screen::input_box_has_text(&rec.provider, &session.text(), snippet.as_deref())
            == InputBoxCheck::Empty
        {
            self.cancels.dirty_input.remove(id);
        }
    }

    pub(crate) fn cancel_tick(&mut self, id: &str) {
        let alive = self.rts.get(id).is_some_and(|r| r.alive());
        if !alive {
            self.cancels.dirty_input.remove(id);
            if let Some(pending) = self.cancels.pending.remove(id) {
                self.finalize_cancel(id, pending, None);
            }
            return;
        }
        if !self.cancels.is_pending(id) {
            return;
        }
        let Some(rec) = self.registry.get(id).cloned() else {
            self.cancels.pending.remove(id);
            return;
        };
        let Some(session) = self.rts.get(id).and_then(|r| r.session.clone()) else {
            return;
        };
        let provider = self.provider_for(&rec.provider);

        enum Action {
            None,
            Finish(Option<String>),
            AbortDialog(String),
            Timeout(String),
        }

        let has_open_questions = self
            .rts
            .get(id)
            .is_some_and(|rt| !rt.open_questions.is_empty());

        let action = {
            let Some(p) = self.cancels.pending.get_mut(id) else {
                return;
            };
            match &mut p.phase {
                CancelPhase::WaitingEnd { second_key_due } => {
                    if p.sent_at.elapsed() >= self.cfg.cancel_timeout {
                        Action::Timeout(p.item_id.clone().unwrap_or_default())
                    } else if let Some((due, bytes)) = second_key_due.as_ref() {
                        if p.telemetry_stop_seen {
                            *second_key_due = None;
                            Action::None
                        } else if Instant::now() >= *due {
                            let screen = session.text();
                            let caps = provider.capabilities();
                            let screen_state = provider.screen_state(&screen);
                            if caps.screen_detection
                                && (screen_state == ScreenState::Ready
                                    || provider_screen::shows_interrupted(&rec.provider, &screen))
                            {
                                *second_key_due = None;
                                Action::None
                            } else if has_open_questions
                                || provider.at_permission_prompt(&screen)
                                || provider.at_question_dialog(&screen)
                                || provider_screen::is_modal_dialog(&rec.provider, &screen)
                            {
                                Action::AbortDialog(p.item_id.clone().unwrap_or_default())
                            } else {
                                // harmless: a dead terminal is handled by the !alive check above
                                let _ = session.write_raw(bytes);
                                *second_key_due = None;
                                Action::None
                            }
                        } else {
                            Action::None
                        }
                    } else {
                        let elapsed = p.sent_at.elapsed();
                        let screen = session.text();
                        let screen_state = provider.screen_state(&screen);
                        let caps = provider.capabilities();
                        let quiet_for = session.since_output();

                        let confirmed = p.telemetry_stop_seen
                            || (caps.screen_detection
                                && elapsed >= self.cfg.cancel_settle
                                && screen_state != ScreenState::Busy
                                && quiet_for.is_none_or(|d| d >= self.cfg.cancel_quiet)
                                && (screen_state == ScreenState::Ready
                                    || provider_screen::shows_interrupted(&rec.provider, &screen)))
                            || (!caps.screen_detection
                                && elapsed >= self.cfg.cancel_settle
                                && quiet_for.is_none_or(|d| d >= self.cfg.quiet))
                            || (p.saw_interrupt_hook
                                && screen_state != ScreenState::Busy
                                && quiet_for.is_none_or(|d| d >= self.cfg.cancel_quiet));

                        if !confirmed {
                            Action::None
                        } else {
                            let check = provider_screen::input_box_has_text(
                                &rec.provider,
                                &screen,
                                p.snippet.as_deref(),
                            );
                            if check == InputBoxCheck::HasText {
                                if provider.clear_input_verified() {
                                    if let Some(keys) = provider.clear_input_keys() {
                                        // harmless: a dead terminal is handled by !alive above
                                        let _ = session.write_raw(keys);
                                        p.phase = CancelPhase::ClearingInput {
                                            sent_at: Instant::now(),
                                        };
                                        Action::None
                                    } else {
                                        self.cancels
                                            .dirty_input
                                            .insert(id.to_owned(), p.snippet.clone());
                                        Action::Finish(Some(DIRTY_INPUT_WARNING.to_owned()))
                                    }
                                } else {
                                    self.cancels
                                        .dirty_input
                                        .insert(id.to_owned(), p.snippet.clone());
                                    Action::Finish(Some(DIRTY_INPUT_WARNING.to_owned()))
                                }
                            } else {
                                Action::Finish(None)
                            }
                        }
                    }
                }
                CancelPhase::ClearingInput { sent_at } => {
                    if sent_at.elapsed() < self.cfg.cancel_settle {
                        Action::None
                    } else {
                        let screen = session.text();
                        let check = provider_screen::input_box_has_text(
                            &rec.provider,
                            &screen,
                            p.snippet.as_deref(),
                        );
                        if check != InputBoxCheck::Empty {
                            self.cancels
                                .dirty_input
                                .insert(id.to_owned(), p.snippet.clone());
                            Action::Finish(Some(DIRTY_INPUT_WARNING.to_owned()))
                        } else {
                            Action::Finish(None)
                        }
                    }
                }
            }
        };

        match action {
            Action::None => {}
            Action::Finish(warning) => {
                if let Some(pending) = self.cancels.pending.remove(id) {
                    self.finalize_cancel(id, pending, warning);
                }
            }
            Action::AbortDialog(item_id) => {
                self.cancels.pending.remove(id);
                self.log(
                    EventKind::Cancel,
                    Some(id),
                    json!({
                        "outcome": "refused",
                        "reason": "dialog-opened",
                        "item": (!item_id.is_empty()).then_some(item_id),
                    }),
                );
                self.refuse_cancel(
                    id,
                    "a dialog or question opened in the terminal; second cancel key was not sent",
                );
                self.emit_view(false);
            }
            Action::Timeout(item_id) => {
                self.cancels.pending.remove(id);
                let secs = self.cfg.cancel_timeout.as_secs();
                self.log(
                    EventKind::Cancel,
                    Some(id),
                    json!({
                        "outcome": "timeout",
                        "item": (!item_id.is_empty()).then_some(item_id),
                    }),
                );
                self.emit(EngineEvent::Composer(ComposerEvent::CancelFailed {
                    agent: id.to_owned(),
                    reason: format!("the agent did not stop within {secs} s; check its terminal"),
                }));
                self.emit_view(false);
            }
        }
    }

    fn finalize_cancel(&mut self, id: &str, pending: PendingCancel, input_warning: Option<String>) {
        let provider_name = self
            .registry
            .get(id)
            .map(|r| r.provider.clone())
            .unwrap_or_default();
        let mut message_ids = pending.message_ids;
        let mut item_id = pending.item_id;
        let mut kind = pending.kind;
        let mut source = pending.source;
        let mut prompt_text: Option<String> = None;
        let mut prompt_attachments: Vec<Attachment> = Vec::new();

        let uses_telemetry = self.provider_for(&provider_name).uses_telemetry();
        let mut submitted_unopened_flight: Option<FlightInfo> = None;

        let mut carried_turns = Vec::new();
        if let Some(rt) = self.rts.get_mut(id) {
            carried_turns = std::mem::take(&mut rt.carried_turns);
            for c in &carried_turns {
                push_unique(&mut message_ids, c.message_ids.iter().cloned());
                if rt.queue.items.iter().any(|i| {
                    i.id == c.item_id
                        && matches!(i.state, ItemState::Delivering | ItemState::Delivered)
                }) {
                    // harmless: state checked above
                    let _ = rt.queue.mark_cancelled(&c.item_id);
                }
            }
            if let Some(f) = rt.in_flight.take() {
                if !rt.quiet_turn_open && f.submitted && f.kind != QueueKind::Clear {
                    let quiet_mode = !uses_telemetry
                        || (!rt.telemetry_seen
                            && rt.started_at.elapsed() > self.cfg.telemetry_fallback);
                    if quiet_mode {
                        submitted_unopened_flight = Some(f.info());
                    }
                }
                if item_id.is_none() {
                    item_id = Some(f.item_id);
                    kind = Some(f.kind);
                    source = Some(f.source);
                }
                push_unique(&mut message_ids, f.message_ids);
            }
            if let Some(iid) = item_id.as_deref() {
                // Capture prompt payload before settling/trimming and mark item Cancelled.
                if let Some(existing) = rt.queue.items.iter().find(|i| i.id == iid).cloned() {
                    if existing.kind == QueueKind::Prompt && existing.source == QueueSource::User {
                        prompt_text = existing.text;
                        prompt_attachments = existing_attachments(&existing.attachments);
                        if !prompt_attachments.is_empty() {
                            self.cancels.retain_attachments(id, iid);
                        }
                    }
                    if matches!(existing.state, ItemState::Delivering | ItemState::Delivered) {
                        // harmless: state checked above
                        let _ = rt.queue.mark_cancelled(iid);
                    }
                }
            }
            rt.state = AgentState::Idle;
            rt.quiet_turn_open = false;
            rt.open_questions.clear();
            rt.last_active = Some(now_iso());
            rt.turn_saw_busy = false;
            rt.interrupt_sent = None;
            if let Some(session) = rt.session.as_ref().filter(|_| rt.alive()) {
                let screen = session.text();
                rt.last_idle_tail = provider_screen::transcript_tail(&provider_name, &screen, 10);
                rt.last_idle_screen = screen;
            }
        }

        let mut edges = Vec::new();
        if let Some(flight) = submitted_unopened_flight {
            edges.push(TurnEdge::Start {
                at: now_iso(),
                flight: Some(flight),
            });
        }
        edges.push(TurnEdge::End {
            at: now_iso(),
            end: "interrupted",
        });
        let outcome = TurnOutcome {
            edges,
            quiet_mode: true,
            ..Default::default()
        };
        self.activity_observe(id, &outcome);

        if !message_ids.is_empty() {
            self.file_cancelled(id, &message_ids);
        }
        if !carried_turns.is_empty() {
            if let Some(iid) = &item_id {
                self.cancels
                    .carried_on_cancel
                    .insert((id.to_owned(), iid.clone()), carried_turns);
            }
        }
        self.pause_add(
            id,
            PauseKind::Cancelled,
            Some("turn cancelled".into()),
            None,
        );
        self.log(
            EventKind::Cancel,
            Some(id),
            json!({
                "outcome": "cancelled",
                "item": item_id,
                "messages": message_ids,
                "input_warning": input_warning.is_some(),
            }),
        );
        let can_resend =
            item_id.is_some() && matches!(kind, Some(QueueKind::Prompt | QueueKind::Messages));
        if !(kind == Some(QueueKind::Prompt) && source == Some(QueueSource::User)) {
            prompt_text = None;
            prompt_attachments.clear();
        }
        self.emit(EngineEvent::Composer(ComposerEvent::TurnCancelled {
            agent: id.to_owned(),
            item: item_id,
            can_resend,
            text: prompt_text,
            attachments: prompt_attachments,
            input_warning,
        }));
        self.qdirty.insert(id.to_owned());
        self.emit_view(false);
    }

    pub(crate) fn resend_cancelled(&mut self, agent: &str, item: &str) {
        if self.registry.get(agent).is_none() {
            self.fault(
                "queue.unknown_agent",
                None,
                format!("unknown agent `{agent}`"),
            );
            return;
        }
        self.ensure_runtime(agent);
        let Some(found) = self
            .rts
            .get(agent)
            .and_then(|rt| rt.queue.items.iter().find(|i| i.id == item).cloned())
        else {
            self.fault(
                "queue.op_failed",
                Some(agent),
                format!("queue item {item} not found"),
            );
            return;
        };
        if found.state != ItemState::Cancelled {
            self.fault(
                "queue.op_failed",
                Some(agent),
                "only a cancelled item can be sent again",
            );
            return;
        }

        match found.kind {
            QueueKind::Prompt if found.source == QueueSource::User => {
                let Some(carried) = self.take_carried_if_room(agent, item, 0) else {
                    return;
                };
                for c in carried {
                    let _ = self.restore_messages_item(agent, c.source, &c.message_ids, true);
                }
                let text = found.text.unwrap_or_default();
                let attachments = existing_attachments(&found.attachments);
                self.pause_remove(agent, PauseKind::Cancelled);
                self.log(
                    EventKind::Cancel,
                    Some(agent),
                    json!({ "action": "resend", "item": item, "kind": "prompt", "restored": true }),
                );
                self.emit(EngineEvent::Composer(ComposerEvent::PromptRestored {
                    agent: agent.to_owned(),
                    item: item.to_owned(),
                    text,
                    attachments,
                }));
            }
            QueueKind::Prompt => {
                let Some(carried) = self.take_carried_if_room(agent, item, 1) else {
                    return;
                };
                let mut new_item = QueueItem::prompt(found.source, found.text.unwrap_or_default());
                new_item.attachments = existing_attachments(&found.attachments);
                new_item.prd_id = found.prd_id;
                let n = new_item.attachments.len();
                let new_id = {
                    let Some(rt) = self.rts.get_mut(agent) else {
                        return;
                    };
                    match rt.queue.add(new_item) {
                        Ok(id) => id,
                        Err(e) => {
                            if !carried.is_empty() {
                                self.cancels
                                    .carried_on_cancel
                                    .insert((agent.to_owned(), item.to_owned()), carried);
                            }
                            self.fault("queue.op_failed", Some(agent), format!("{e}"));
                            return;
                        }
                    }
                };
                for c in carried {
                    let _ = self.restore_messages_item(agent, c.source, &c.message_ids, true);
                }
                self.pause_remove(agent, PauseKind::Cancelled);
                self.try_wake_for_work(agent, "resend", true);
                self.qdirty.insert(agent.to_owned());
                self.log(
                    EventKind::Cancel,
                    Some(agent),
                    json!({ "action": "resend", "item": new_id, "kind": "prompt", "restored": false }),
                );
                self.emit(EngineEvent::Composer(ComposerEvent::Queued {
                    agent: agent.to_owned(),
                    item: new_id,
                    steer: false,
                    attachments: n,
                    wake_note: None,
                }));
            }
            QueueKind::Messages => {
                let Some(carried) = self.take_carried_if_room(agent, item, 1) else {
                    return;
                };
                let (new_id, restored_ids) = match self.restore_messages_item(
                    agent,
                    found.source,
                    &found.message_ids,
                    false,
                ) {
                    Ok(r) => r,
                    Err(e) => {
                        if !carried.is_empty() {
                            self.cancels
                                .carried_on_cancel
                                .insert((agent.to_owned(), item.to_owned()), carried);
                        }
                        self.fault("queue.op_failed", Some(agent), e);
                        return;
                    }
                };
                for c in carried {
                    let _ = self.restore_messages_item(agent, c.source, &c.message_ids, true);
                }
                self.pause_remove(agent, PauseKind::Cancelled);
                self.try_wake_for_work(agent, "resend", true);
                self.qdirty.insert(agent.to_owned());
                self.log(
                    EventKind::Cancel,
                    Some(agent),
                    json!({ "action": "resend", "item": new_id, "kind": "messages", "messages": restored_ids }),
                );
                self.emit(EngineEvent::Composer(ComposerEvent::Queued {
                    agent: agent.to_owned(),
                    item: new_id,
                    steer: false,
                    attachments: 0,
                    wake_note: None,
                }));
            }
            QueueKind::Brief | QueueKind::Clear | QueueKind::Meeting => {
                self.fault(
                    "queue.op_failed",
                    Some(agent),
                    "this item type cannot be sent again",
                );
            }
        }
    }

    /// Take any carried turns associated with `(agent, item)` after verifying the queue has
    /// capacity for `extra_slots` plus one slot per non-empty carried turn.
    fn take_carried_if_room(
        &mut self,
        agent: &str,
        item: &str,
        extra_slots: usize,
    ) -> Option<Vec<CarriedTurn>> {
        let carried = self
            .cancels
            .carried_on_cancel
            .remove(&(agent.to_owned(), item.to_owned()))
            .unwrap_or_default();
        let need = extra_slots + carried.iter().filter(|c| !c.message_ids.is_empty()).count();
        if need > 0
            && self
                .rts
                .get(agent)
                .is_some_and(|rt| rt.queue.open_count() + need > am_core::queue::QUEUE_CAP)
        {
            if !carried.is_empty() {
                self.cancels
                    .carried_on_cancel
                    .insert((agent.to_owned(), item.to_owned()), carried);
            }
            self.fault(
                "queue.op_failed",
                Some(agent),
                format!(
                    "queue is full ({} items); cancel something first",
                    am_core::queue::QUEUE_CAP
                ),
            );
            return None;
        }
        Some(carried)
    }

    fn restore_messages_item(
        &mut self,
        agent: &str,
        source: QueueSource,
        ids: &[String],
        skip_missing: bool,
    ) -> Result<(String, Vec<String>), String> {
        if self
            .rts
            .get(agent)
            .is_some_and(|rt| rt.queue.open_count() >= am_core::queue::QUEUE_CAP)
        {
            return Err(format!(
                "queue is full ({} items); cancel something first",
                am_core::queue::QUEUE_CAP
            ));
        }
        let cancelled_dir = self.layout.agent(agent).inbox_cancelled();
        let mut restored_ids = Vec::new();
        for mid in ids {
            if skip_missing && !cancelled_dir.join(format!("{mid}.json")).exists() {
                continue;
            }
            match message::restore_cancelled_to_inbox(&self.layout, agent, mid) {
                Ok(()) => {
                    restored_ids.push(mid.clone());
                    self.index_status(agent, mid, DeliveryStatus::WakePending);
                    if let Some(pid) = self.chat.store.find_by_message(mid).map(|p| p.id.clone()) {
                        self.emit_post(&pid);
                    }
                }
                Err(e) => {
                    self.note_err::<(), _>(
                        "router.file",
                        None,
                        "restore a cancelled inbox message",
                        Err(e),
                    );
                }
            }
        }
        if restored_ids.is_empty() {
            return Err("cancelled messages could not be restored".into());
        }
        let new_item = QueueItem::messages(source, restored_ids.clone());
        let Some(rt) = self.rts.get_mut(agent) else {
            return Err(format!("unknown agent `{agent}`"));
        };
        match rt.queue.add(new_item) {
            Ok(id) => {
                self.qdirty.insert(agent.to_owned());
                Ok((id, restored_ids))
            }
            Err(e) => {
                for mid in &restored_ids {
                    let _ = message::mark_inbox_cancelled(&self.layout, agent, mid);
                    self.index_status(agent, mid, DeliveryStatus::Cancelled);
                    if let Some(pid) = self.chat.store.find_by_message(mid).map(|p| p.id.clone()) {
                        self.emit_post(&pid);
                    }
                }
                Err(e.to_string())
            }
        }
    }
}
