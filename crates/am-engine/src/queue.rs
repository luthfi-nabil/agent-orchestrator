//! The per-agent prompt queue in the engine (milestone 2, plan.md section 3.6). It replaces the
//! milestone 1 wake queue: every prompt typed into an agent's terminal (user prompt, agent
//! message batch, start brief, clear) is first an item in that agent's queue. An item is typed
//! only when the agent is idle and nothing blocks it; one item per turn; proof of submit decides
//! when it counts as delivered.

use crate::api::{ComposerEvent, DeliveryStatus, EngineEvent, QueueItemView, QueueView};
use crate::floor::{now_iso, Floor, InFlight, Runtime};
use crate::protocol;
use crate::router::{APP_SENDER, USER_SENDER};
use am_core::eventlog::EventKind;
use am_core::queue::{ItemState, MoveTo, QueueItem, QueueKind, QueueSource};
use am_core::{message, Message};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Instant;

const PREVIEW_CHARS: usize = 90;
/// A forced item that cannot be typed within this long is given up.
pub(crate) const FORCED_LIMIT_SECS: i64 = 60;
/// After Esc, how long to wait for the agent to go idle before typing anyway.
const INTERRUPT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Which items a constrained queue may still type (empty = no restriction applies).
#[derive(Default)]
pub(crate) struct ConstrainFilter {
    from_lead: HashSet<String>,
}

impl ConstrainFilter {
    /// The user's, the app's and the orchestrator's items.
    pub(crate) fn allows(&self, i: &QueueItem) -> bool {
        match i.source {
            QueueSource::User | QueueSource::App | QueueSource::Automation => true,
            QueueSource::Agent => i.message_ids.iter().any(|m| self.from_lead.contains(m)),
        }
    }
}

fn age_secs(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds())
        .unwrap_or(0)
}

fn source_of_sender(sender: &str) -> QueueSource {
    match sender {
        USER_SENDER => QueueSource::User,
        APP_SENDER => QueueSource::App,
        _ => QueueSource::Agent,
    }
}

// ---- runtime-side transitions (no logging, no files: the caller logs and saves) -------------

impl Runtime {
    /// Called when the CLI is (re)started or stopped: an unproven item goes back to the line;
    /// a brief, clear, or meeting update belongs to the old process and is dropped (a new brief is
    /// queued).
    pub(crate) fn reset_queue_for_start(&mut self) {
        self.in_flight = None;
        self.carried_turns.clear();
        self.turn_saw_busy = false;
        self.quiet_turn_open = false;
        self.open_questions.clear();
        self.bg_work = am_core::sleep::BgWorkState::None;
        self.last_idle_screen.clear();
        self.last_idle_tail.clear();
        self.queue.items.retain(|i| {
            !(i.state.is_open() && matches!(i.kind, QueueKind::Brief | QueueKind::Clear))
        });
        for i in &mut self.queue.items {
            if i.state == ItemState::Delivering {
                i.state = ItemState::Queued;
            }
        }
        self.restored_open = self
            .queue
            .items
            .iter()
            .filter(|i| i.state.is_open())
            .map(|i| i.id.clone())
            .collect();
    }

    /// Proof of submit seen: the item is delivered; the turn it starts is still running.
    /// Returns the `submit` log record.
    pub(crate) fn prove(&mut self, proof: &str) -> Option<Value> {
        let f = self.in_flight.as_mut()?;
        if f.proven {
            return None;
        }
        f.proven = true;
        let ms = f.started.elapsed().as_millis() as u64;
        let data = json!({
            "source": source_name(f.source), "kind": kind_name(f.kind), "proof": proof,
            "outcome": "ok", "ms": ms, "item": f.item_id, "steer": f.steer_method,
        });
        let id = f.item_id.clone();
        let f_kind = f.kind;
        if let Some(i) = self.queue.items.iter_mut().find(|i| i.id == id) {
            i.proof = Some(proof.to_owned());
        }
        // harmless: the item is already gone or in the state wanted
        let _ = self.queue.mark_delivered(&id);
        if id.starts_with("q-bot-") {
            self.bot_outcomes.push((id, crate::BotOutcome::Delivered));
        }
        if f_kind == QueueKind::Brief {
            // The brief is proven: the agent is ready.
            self.brief = None;
            self.brief_unconfirmed = false;
            self.brief_reported = false;
        }
        Some(data)
    }

    /// No proof: the item fails and (when `pause_on_failure` is true) the queue pauses with the reason.
    pub(crate) fn fail(&mut self, reason: &str, pause_on_failure: bool) -> Option<Value> {
        let f = self.in_flight.take()?;
        // harmless: the item is already gone or in the state wanted
        let _ = self.queue.mark_failed(&f.item_id, reason);
        if f.item_id.starts_with("q-bot-") {
            self.bot_outcomes
                .push((f.item_id.clone(), crate::BotOutcome::Failed));
        }
        if pause_on_failure {
            self.queue.pause(Some(reason.to_owned()));
        }
        // The prompt never started a turn: the agent is idle again, so a retry can be typed.
        self.turn_saw_busy = false;
        self.quiet_turn_open = false;
        self.state = am_core::AgentState::Idle;
        if f.kind == QueueKind::Brief {
            self.brief_unconfirmed = true;
        }
        Some(json!({
            "source": source_name(f.source), "kind": kind_name(f.kind), "proof": null,
            "outcome": "failed", "reason": reason, "paused": pause_on_failure,
            "ms": f.started.elapsed().as_millis() as u64,
            "item": f.item_id, "steer": f.steer_method,
        }))
    }

    /// The turn ended (`Stop`, or quiet): returns the inbox messages that the prompt printed so
    /// the caller files them as handled. Only a proven prompt has a turn to finish.
    pub(crate) fn finish_turn(&mut self) -> Vec<String> {
        if self.in_flight.as_ref().is_some_and(|f| f.proven) {
            let mut ids: Vec<String> = std::mem::take(&mut self.carried_turns)
                .into_iter()
                .flat_map(|c| c.message_ids)
                .collect();
            ids.extend(
                self.in_flight
                    .take()
                    .map(|f| f.message_ids)
                    .unwrap_or_default(),
            );
            ids
        } else {
            vec![]
        }
    }

    /// The turn never reported an end (interrupted): its messages are printed again.
    #[allow(dead_code)]
    pub(crate) fn finish_turn_interrupted(&mut self) -> Vec<String> {
        self.finish_turn()
    }
}

pub(crate) fn source_name(s: QueueSource) -> &'static str {
    match s {
        QueueSource::User => "user",
        QueueSource::Agent => "agent",
        QueueSource::App => "app",
        QueueSource::Automation => "automation",
    }
}

pub(crate) fn kind_name(k: QueueKind) -> &'static str {
    match k {
        QueueKind::Prompt => "prompt",
        QueueKind::Messages => "messages",
        QueueKind::Clear => "clear",
        QueueKind::Brief => "brief",
        QueueKind::Meeting => "meeting",
    }
}

// ---- floor side ---------------------------------------------------------------------------

impl Floor {
    pub(crate) fn queue_view(&self, agent: &str) -> Option<QueueView> {
        let rt = self.rts.get(agent)?;
        let mut pos = 0;
        // The held item says why (in the view only: nothing is saved in `queue.json`).
        let held = rt.blank_held.and_then(|_| {
            rt.queue
                .next_deliverable_with(self.cfg.queue_continue_on_failure, |_| true)
                .map(|i| i.id.clone())
        });
        let items = rt
            .queue
            .items
            .iter()
            .map(|i| {
                let position = if i.state.is_open() {
                    pos += 1;
                    pos
                } else {
                    0
                };
                QueueItemView {
                    preview: i.preview(PREVIEW_CHARS),
                    position,
                    item: {
                        let mut item = i.clone();
                        if held.as_deref() == Some(item.id.as_str()) {
                            item.error = Some(self.blank_hold_reason(agent));
                        }
                        item
                    },
                }
            })
            .collect();
        Some(QueueView {
            agent: agent.to_owned(),
            paused: rt.queue.is_paused(),
            pause_reason: rt.queue.failure_reason(),
            pause_reasons: rt.queue.pause_reasons.clone(),
            items,
            steer_hold: self.composer.steer_hold_cached(agent),
        })
    }

    /// Save every changed queue and send it to the UI.
    pub(crate) fn flush_queues(&mut self) {
        let dirty = std::mem::take(&mut self.qdirty);
        for id in dirty {
            if self.teardowns.is_tearing_down(&id) {
                continue;
            }
            let Some(rt) = self.rts.get(&id) else {
                continue;
            };
            if let Err(e) = rt.queue.save(&self.layout, &id) {
                self.fault(
                    "queue.save",
                    Some(&id),
                    format!("cannot save the queue of {id}: {e}"),
                );
            }
            self.composer_sweep(&id);
            if let Some(v) = self.queue_view(&id) {
                self.emit(EngineEvent::Queue(v));
            }
        }
    }

    /// The agent must exist; archived agents keep a queue too.
    fn queue_target(&mut self, agent: &str) -> bool {
        if self.registry.get(agent).is_none() || self.teardowns.is_tearing_down(agent) {
            self.fault(
                "queue.unknown_agent",
                None,
                format!("unknown agent `{agent}`"),
            );
            return false;
        }
        self.ensure_runtime(agent);
        true
    }

    /// "Deliver now" from the user: the prompt goes ahead of the queue and is typed at once.
    /// For a sleeping agent, converts to a normal queued wake (`Delivery::Idle`, lifting
    /// `PauseKind::Cancelled` if present).
    pub(crate) fn queue_steer(&mut self, agent: &str, text: &str) {
        if !self.queue_target(agent) {
            return;
        }
        if text.trim().is_empty() {
            self.fault("queue.empty_prompt", Some(agent), "the prompt is empty");
            return;
        }
        if self.is_agent_sleeping(agent) {
            if let Some(why) = self.sleeping_steer_pause_refusal(agent) {
                self.fault("queue.op_failed", Some(agent), why);
                return;
            }
            let item = QueueItem::prompt(QueueSource::User, text);
            let item_id = item.id.clone();
            if let Some(rt) = self.rts.get_mut(agent) {
                if let Err(e) = rt.queue.add(item) {
                    self.fault("queue.op_failed", Some(agent), e.to_string());
                    return;
                }
                self.qdirty.insert(agent.to_owned());
                self.log(
                    EventKind::QueueAdd,
                    Some(agent),
                    json!({ "item": item_id, "source": "user", "kind": "prompt", "delivery": "idle", "wokeSleeping": true }),
                );
            }
            self.pause_remove(agent, am_core::queue::PauseKind::Cancelled);
            self.try_wake_for_work(agent, "user-steer", true);
            self.emit(EngineEvent::Composer(ComposerEvent::Queued {
                agent: agent.to_owned(),
                item: item_id,
                steer: false,
                attachments: 0,
                wake_note: Some("Waking sleeping agent — Steer queued as normal prompt.".into()),
            }));
            return;
        }
        // The same refusals as a composer Steer: archived, paused, brief unconfirmed (M6-R1).
        if let Some(why) = self.steer_refusal(agent) {
            self.fault("queue.op_failed", Some(agent), why);
            return;
        }
        self.add_forced_item(agent, QueueItem::now_prompt(QueueSource::User, text));
        self.pause_remove(agent, am_core::queue::PauseKind::Cancelled);
    }

    /// Put a forced (`delivery: now`) item at the front of an agent's queue.
    pub(crate) fn add_forced_item(&mut self, agent: &str, item: QueueItem) {
        self.ensure_runtime(agent);
        let source = source_name(item.source);
        let prd_log = item.prd_id.clone();
        let Some(rt) = self.rts.get_mut(agent) else {
            return;
        };
        let id = item.id.clone();
        rt.queue.add_forced(item, true);
        self.qdirty.insert(agent.to_owned());
        self.log(
            EventKind::QueueAdd,
            Some(agent),
            json!({ "item": id, "source": source, "kind": "prompt", "delivery": "now", "prd": prd_log }),
        );
    }

    pub(crate) fn queue_cancel(&mut self, agent: &str, item: &str) {
        if !self.queue_target(agent) {
            return;
        }
        let rt = self.rts.get_mut(agent).unwrap();
        match rt.queue.cancel(item) {
            Ok(done) => {
                if item.starts_with("q-bot-") {
                    rt.bot_outcomes
                        .push((item.to_owned(), crate::BotOutcome::Cancelled));
                }
                if done.kind == QueueKind::Meeting
                    && !rt.queue.items.iter().any(|i| i.state == ItemState::Failed)
                {
                    rt.queue
                        .remove_pause(am_core::queue::PauseKind::DeliveryFailed);
                }
                // A cancelled agent message is kept in `inbox\.cancelled\`; the sender is not told.
                self.file_cancelled(agent, &done.message_ids);
                self.qdirty.insert(agent.to_owned());
                self.delete_copies(agent, item);
                // An agent message keeps its copies under its own message id (M6-2).
                for mid in &done.message_ids {
                    self.delete_copies(agent, mid);
                }
                self.log(
                    EventKind::QueueCancel,
                    Some(agent),
                    json!({ "item": item, "kind": kind_name(done.kind), "messages": done.message_ids }),
                );
            }
            Err(e) => self.fault("queue.op_failed", Some(agent), format!("{e}")),
        }
    }

    pub(crate) fn queue_move(&mut self, agent: &str, item: &str, to: MoveTo) {
        if !self.queue_target(agent) {
            return;
        }
        let rt = self.rts.get_mut(agent).unwrap();
        match rt.queue.move_item(item, to) {
            Ok(()) => {
                self.qdirty.insert(agent.to_owned());
                self.log(
                    EventKind::QueueMove,
                    Some(agent),
                    json!({ "item": item, "to": format!("{to:?}").to_lowercase() }),
                );
            }
            Err(e) => self.fault("queue.op_failed", Some(agent), format!("{e}")),
        }
    }

    pub(crate) fn queue_pause(&mut self, agent: &str) {
        if !self.queue_target(agent) {
            return;
        }
        self.log(
            EventKind::QueuePause,
            Some(agent),
            json!({ "paused": true }),
        );
        self.pause_add(agent, am_core::queue::PauseKind::User, None, None);
    }

    /// Resume. A failed item at the head is tried again when `DeliveryFailed` was set or when
    /// blocking mode is active; in non-blocking mode, resuming a manual `User` pause does NOT
    /// silently auto-retry failed items.
    pub(crate) fn queue_resume(&mut self, agent: &str) {
        if !self.queue_target(agent) {
            return;
        }
        let skip_failed = self.cfg.queue_continue_on_failure;
        let rt = self.rts.get_mut(agent).unwrap();
        let had_failed = rt
            .queue
            .has_pause(am_core::queue::PauseKind::DeliveryFailed);
        if had_failed || !skip_failed {
            let failed: Vec<String> = rt
                .queue
                .items
                .iter()
                .filter(|i| i.state == ItemState::Failed)
                .map(|i| i.id.clone())
                .collect();
            for id in failed {
                // harmless: the item is already gone or in the state wanted
                let _ = rt.queue.retry(&id);
            }
        }
        rt.queue.resume();
        self.qdirty.insert(agent.to_owned());
        self.log(
            EventKind::QueuePause,
            Some(agent),
            json!({ "paused": false }),
        );
        self.log(
            EventKind::Resume,
            Some(agent),
            json!({ "reason": if had_failed { "delivery-failed" } else { "user" } }),
        );
    }

    pub(crate) fn queue_retry(&mut self, agent: &str, item: &str) {
        if !self.queue_target(agent) {
            return;
        }
        let skip_failed = self.cfg.queue_continue_on_failure;
        let rt = self.rts.get_mut(agent).unwrap();
        match rt.queue.retry(item) {
            Ok(()) => {
                if skip_failed {
                    rt.queue
                        .remove_pause(am_core::queue::PauseKind::DeliveryFailed);
                } else {
                    rt.queue.resume();
                }
                self.qdirty.insert(agent.to_owned());
            }
            Err(e) => self.fault("queue.op_failed", Some(agent), format!("{e}")),
        }
    }

    /// Put every unhandled inbox message into the queue (the inbox stays the truth; the queue
    /// holds the order). Waking messages next to each other share one item; a `note` rides along
    /// at delivery or goes alone after `note_wake_after`.
    pub(crate) fn reconcile_all(&mut self) {
        let ids: Vec<String> = self
            .rts
            .keys()
            .filter(|id| {
                self.registry.get(id).is_some_and(|r| !r.archived)
                    && !self.teardowns.is_tearing_down(id)
            })
            .cloned()
            .collect();
        for id in ids {
            self.index_sync_inbox(&id);
            self.reconcile_inbox(&id);
        }
    }

    pub(crate) fn reconcile_inbox(&mut self, id: &str) {
        let recs = self.inbox_records(id);
        if recs.is_empty() {
            return;
        }
        let is_sleeping = self.is_agent_sleeping(id);
        let note_after = self.cfg.note_wake_after;
        let has_wake_pending = recs.iter().any(|r| r.status == DeliveryStatus::WakePending);
        let Some(rt) = self.rts.get_mut(id) else {
            return;
        };
        let known: HashSet<String> = rt
            .queue
            .items
            .iter()
            .flat_map(|i| i.message_ids.iter().cloned())
            .collect();
        let lead_ids: HashSet<String> = recs
            .iter()
            .filter(|r| r.message.from == am_core::layout::LEAD_ID)
            .map(|r| r.message.id.clone())
            .collect();
        let mut changed = false;
        let mut refused: Vec<Message> = vec![];
        for r in recs
            .iter()
            .filter(|r| r.status == DeliveryStatus::WakePending && !known.contains(&r.message.id))
        {
            if r.message.delivery == am_core::queue::Delivery::Now {
                // The orchestrator's forced message: its own item, never merged (plan 3.10).
                let mut item = QueueItem::messages(
                    source_of_sender(&r.message.from),
                    vec![r.message.id.clone()],
                );
                item.delivery = am_core::queue::Delivery::Now;
                rt.queue.add_forced(item, true);
                changed = true;
            } else if let Some(it) = rt.queue.trailing_messages_item().filter(|it| {
                let from_lead = r.message.from == am_core::layout::LEAD_ID;
                it.message_ids.iter().all(|m| lead_ids.contains(m)) == from_lead
            }) {
                // Same sender class only: a lead message never carries a held peer message past
                // constrain (M5-R6).
                it.message_ids.push(r.message.id.clone());
                changed = true;
            } else {
                let item = QueueItem::messages(
                    source_of_sender(&r.message.from),
                    vec![r.message.id.clone()],
                );
                match rt.queue.add(item) {
                    Ok(_) => changed = true,
                    Err(_) => refused.push(r.message.clone()),
                }
            }
        }
        // Notes older than the timer wake the agent on their own (skipped while sleeping: M23c).
        if !is_sleeping {
            let old_notes: Vec<String> = recs
                .iter()
                .filter(|r| r.status == DeliveryStatus::Batched && !known.contains(&r.message.id))
                .filter(|r| {
                    chrono::DateTime::parse_from_rfc3339(&r.message.time)
                        .map(|t| {
                            (chrono::Utc::now() - t.with_timezone(&chrono::Utc))
                                .to_std()
                                .unwrap_or_default()
                                >= note_after
                        })
                        .unwrap_or(false)
                })
                .map(|r| r.message.id.clone())
                .collect();
            if !old_notes.is_empty() {
                let any_messages_item = rt
                    .queue
                    .items
                    .iter()
                    .any(|i| i.kind == QueueKind::Messages && i.state == ItemState::Queued);
                if !any_messages_item
                    && rt
                        .queue
                        .add(QueueItem::messages(QueueSource::Agent, old_notes))
                        .is_ok()
                {
                    changed = true;
                }
            }
        }
        if changed {
            self.qdirty.insert(id.to_owned());
        }
        for m in refused {
            self.refuse_message(id, &m);
        }
        if is_sleeping && has_wake_pending {
            self.try_wake_for_work(id, "message", false);
        }
    }

    /// The queue is full: the message goes back to the sender's `outbox\.failed\` with the reason.
    fn refuse_message(&mut self, agent: &str, m: &Message) {
        let reason = format!(
            "the queue of `{agent}` is full ({} items); the message was not delivered",
            am_core::queue::QUEUE_CAP
        );
        {
            let res = message::mark_inbox_cancelled(&self.layout, agent, &m.id);
            self.note_err("router.file", None, "file a cancelled inbox message", res)
        };
        self.index_status(agent, &m.id, DeliveryStatus::Cancelled);
        if self.registry.get(&m.from).is_some() {
            let failed = self.layout.agent(&m.from).outbox_failed();
            {
                let res = std::fs::create_dir_all(&failed);
                self.note_err(
                    "floor.file_write",
                    None,
                    "create the failed-delivery folder",
                    res,
                )
            };
            {
                let res =
                    am_core::fsutil::atomic_write_json(&failed.join(format!("{}.json", m.id)), m);
                self.note_err("floor.file_write", None, "keep a failed message", res)
            };
            {
                let res = am_core::fsutil::atomic_write(
                    &failed.join(format!("{}.json.reason.txt", m.id)),
                    reason.as_bytes(),
                );
                self.note_err(
                    "floor.file_write",
                    None,
                    "write the failed message note",
                    res,
                )
            };
        }
        self.log(
            EventKind::QueueCancel,
            Some(agent),
            json!({ "message": m.id, "reason": reason, "full": true }),
        );
        let from = m.from.clone();
        if from != agent {
            self.bounce_to_sender(&from, &format!("{}.json", m.id), &reason);
        }
    }

    /// Conditions of plan 3.6 for typing the next item.
    pub(crate) fn can_deliver(&self, id: &str) -> bool {
        if self.cancels.is_pending(id) || self.stops.is_stopping(id) {
            return false;
        }
        let Some(rt) = self.rts.get(id) else {
            return false;
        };
        let Some(s) = &rt.session else { return false };
        let held = self.constrained_filter(id);
        let Some(next) = rt
            .queue
            .next_deliverable_with(self.cfg.queue_continue_on_failure, |i| held.allows(i))
        else {
            return false;
        };
        let forced = next.delivery == am_core::queue::Delivery::Now;
        if s.is_exited() || !rt.ready || s.inject_pending() {
            return false;
        }
        // An item that waited through a restart is not typed into a terminal that shows nothing
        // yet: a question or permission dialog may be about to be painted (ConPTY reports output
        // for its first escape codes while the screen is still blank), and the typed line would
        // answer it. Wait for the first visible text.
        if rt.restored_open.contains(&next.id)
            && s.text().trim().is_empty()
            && !self.blank_wait_over(id)
        {
            return false;
        }
        if forced {
            // A forced item may join a running turn: only a prompt still being typed blocks it.
            if rt.in_flight.as_ref().is_some_and(|f| !f.proven) {
                return false;
            }
            if rt.state == am_core::AgentState::Active && !self.forced_can_type_busy(id) {
                return false;
            }
        } else if rt.state != am_core::AgentState::Idle || rt.in_flight.is_some() {
            return false;
        }
        // Nothing but the brief itself goes in before the brief is proven (F15.4).
        if next.kind != QueueKind::Brief && rt.brief.is_some() {
            return false;
        }
        if let Some(d) = s.since_user_input() {
            if d < self.cfg.typing_guard {
                return false;
            }
        }
        if self.cancels.has_dirty_input(id) {
            return false;
        }
        if !rt.open_questions.is_empty() {
            return false;
        }
        // F15.3 & AMN-82: never type at a permission, trust, sign-in, or question dialog.
        match self.registry.get(id) {
            Some(rec) => {
                let provider = self.provider_for(&rec.provider);
                let screen = s.text();
                !provider.at_permission_prompt(&screen) && !provider.at_question_dialog(&screen)
            }
            None => false,
        }
    }

    pub(crate) fn is_question_waiting(&self, id: &str, screen: Option<&str>) -> bool {
        let (Some(rt), Some(rec)) = (self.rts.get(id), self.registry.get(id)) else {
            return false;
        };
        let provider = self.provider_for(&rec.provider);
        rt.question_waiting(&*provider, screen)
    }

    /// A `custom` command may print nothing until it is typed to, and it has no dialog the app
    /// knows of: after `blank_release` of a still blank screen its item goes in (review S3).
    /// Every other CLI can paint a dialog, so its item stays held (F-4).
    fn blank_wait_over(&self, id: &str) -> bool {
        self.registry
            .get(id)
            .is_some_and(|r| crate::provider_screen::canonical(&r.provider) == "custom")
            && self
                .rts
                .get(id)
                .and_then(|r| r.blank_held)
                .is_some_and(|t| t.elapsed() >= self.cfg.blank_release)
    }

    fn blank_hold_reason(&self, agent: &str) -> String {
        let custom = self
            .registry
            .get(agent)
            .is_some_and(|r| crate::provider_screen::canonical(&r.provider) == "custom");
        let after = if custom {
            format!(
                "It is typed after {} s of a blank terminal.",
                self.cfg.blank_release.as_secs()
            )
        } else {
            "It is typed when text appears.".to_owned()
        };
        format!("Held: the terminal is still blank, and a question may be about to appear. {after}")
    }

    /// Start or end the "held: blank terminal" state of the next item, which the queue view shows.
    fn track_blank_hold(&mut self, id: &str) {
        let Some(rt) = self.rts.get_mut(id) else {
            return;
        };
        let blank = rt.ready
            && rt.session.as_ref().is_some_and(|s| {
                !s.is_exited()
                    && rt
                        .queue
                        .next_deliverable_with(self.cfg.queue_continue_on_failure, |_| true)
                        .is_some_and(|i| rt.restored_open.contains(&i.id))
                    && s.text().trim().is_empty()
            });
        if blank != rt.blank_held.is_some() {
            rt.blank_held = blank.then(std::time::Instant::now);
            self.qdirty.insert(id.to_owned());
        }
    }

    /// Type the next item, if the agent is ready for it.
    pub(crate) fn try_deliver(&mut self, id: &str) {
        if self.teardowns.is_tearing_down(id) || self.stops.is_stopping(id) {
            return;
        }
        self.refresh_dirty_input(id);
        self.expire_forced(id);
        self.interrupt_for_forced(id);
        self.track_blank_hold(id);
        if !self.can_deliver(id) {
            return;
        }
        let held = self.constrained_filter(id);
        let Some(item) = self.rts.get(id).and_then(|r| {
            r.queue
                .next_deliverable_with(self.cfg.queue_continue_on_failure, |i| held.allows(i))
                .cloned()
        }) else {
            return;
        };
        let Some(session) = self.rts.get(id).and_then(|r| r.session.clone()) else {
            return;
        };
        let provider = self
            .registry
            .get(id)
            .map(|r| self.provider_for(&r.provider));

        let (text, printed): (String, Vec<String>) = match item.kind {
            QueueKind::Prompt | QueueKind::Brief | QueueKind::Meeting => {
                let mut t = item.text.clone().unwrap_or_default();
                if item.kind == QueueKind::Prompt {
                    if let Some(prd_id) = &item.prd_id {
                        let resolved = self
                            .prds
                            .index
                            .find(prd_id)
                            .map(|meta| (meta, self.layout.prd_file(&meta.id)))
                            .filter(|(_, p)| p.is_file());
                        let Some((meta, abs_path)) = resolved else {
                            let reason = format!("target PRD {prd_id} was deleted");
                            if let Some(rt) = self.rts.get_mut(id) {
                                // harmless: the item is already gone or in the state wanted
                                let _ = rt.queue.mark_failed(&item.id, &reason);
                                if !self.cfg.queue_continue_on_failure {
                                    rt.queue.pause(Some(reason.clone()));
                                }
                            }
                            self.qdirty.insert(id.to_owned());
                            self.log(
                                EventKind::QueueFail,
                                Some(id),
                                json!({
                                    "item": item.id,
                                    "delivery": if item.delivery == am_core::queue::Delivery::Now { "now" } else { "idle" },
                                    "reason": &reason
                                }),
                            );
                            self.fault(
                                "queue.delivery_failed",
                                Some(id),
                                format!("{id}: {reason}"),
                            );
                            return;
                        };
                        t = am_core::prd::format_prd_prompt_with_assets(
                            meta,
                            &abs_path,
                            &t,
                            self.prd_prompt_assets(&meta.id).as_deref(),
                        );
                    }
                }
                let block = am_core::attachment::prompt_block(&item.attachments);
                if !block.is_empty() {
                    if !t.trim().is_empty() {
                        t.push_str(
                            "

",
                        );
                    }
                    t.push_str(&block);
                }
                (t, vec![])
            }
            QueueKind::Clear => match provider.as_ref().and_then(|p| p.clear_text()) {
                Some(t) => (t.to_owned(), vec![]),
                None => {
                    self.drop_item(id, &item.id);
                    return;
                }
            },
            QueueKind::Messages => {
                let msgs = self.messages_for_wake(id, &item);
                if msgs.is_empty() {
                    self.drop_item(id, &item.id);
                    return;
                }
                let ids = msgs.iter().map(|m| m.id.clone()).collect();
                (protocol::wake_prompt(&self.layout, id, &msgs), ids)
            }
        };
        if text.trim().is_empty() {
            self.drop_item(id, &item.id);
            return;
        }
        let snippet: String = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .chars()
            .take(24)
            .collect();
        // A second try of an item whose first paste was never proven: empty the input line first,
        // so the text is not entered twice.
        if item.attempts > 0 && item.kind != QueueKind::Clear {
            if let Some(keys) = provider.as_ref().and_then(|p| p.clear_input_keys()) {
                // harmless: a dead terminal is found by the session exit check
                let _ = session.write_raw(keys);
            }
        }
        let paste_baseline_bytes = session.output_bytes();
        let pre_screen = session.text();
        let pre_full = session.full_text();
        let provider_name = provider.as_ref().map(|p| p.name()).unwrap_or("");
        let snippet_before = crate::submit_proof::snippet_count(&pre_full, &snippet);
        let history_before = crate::submit_proof::snippet_count(
            &crate::provider_screen::transcript_above_input(provider_name, &pre_full),
            &snippet,
        );
        let had_steer_hold_before = crate::provider_screen::has_steer_hold_marker(&pre_screen);
        let pre_screen_busy = provider.as_ref().is_some_and(|p| {
            p.screen_state(&pre_screen) == crate::provider_screen::ScreenState::Busy
        });
        // Step 1 only: the paste. Enter follows from `update_runtime` on a later tick (M4), so
        // the engine thread never sleeps and user keys are held until then.
        if let Err(e) = session.inject_begin(&text) {
            let reason = format!("cannot write to the terminal: {e}");
            if let Some(rt) = self.rts.get_mut(id) {
                // harmless: the item is already gone or in the state wanted
                let _ = rt.queue.mark_failed(&item.id, &reason);
                if !self.cfg.queue_continue_on_failure {
                    rt.queue.pause(Some(reason.clone()));
                }
            }
            self.qdirty.insert(id.to_owned());
            self.fault("queue.delivery_failed", Some(id), format!("{id}: {reason}"));
            return;
        }
        let n = printed.len();
        let is_clear = item.kind == QueueKind::Clear;
        // A Steer into a running turn follows the provider's method (plan 3.10).
        let busy = self
            .rts
            .get(id)
            .is_some_and(|r| r.state == am_core::AgentState::Active);
        let (steer_method, send_key): (Option<&'static str>, Vec<u8>) =
            if item.delivery == am_core::queue::Delivery::Now {
                match provider
                    .as_ref()
                    .map(|p| (p.mid_turn_input(), p.mid_turn_send_key()))
                {
                    Some((crate::provider::MidTurnInput::Join, key)) if busy => (Some("join"), key),
                    Some((crate::provider::MidTurnInput::Interrupt, _)) if busy => {
                        (Some("interrupt"), vec![])
                    }
                    _ => (Some("idle"), vec![]),
                }
            } else {
                (None, vec![])
            };
        let was_busy_before = pre_screen_busy || steer_method == Some("join");
        {
            let rt = self.rts.get_mut(id).unwrap();
            // A forced prompt typed into a running turn: its messages are filed when that turn
            // ends, together with the new prompt's.
            if let Some(old) = rt.in_flight.take() {
                if !old.message_ids.is_empty() {
                    rt.carried_turns.push(crate::runtime::CarriedTurn {
                        item_id: old.item_id,
                        source: old.source,
                        message_ids: old.message_ids,
                    });
                }
            }
            rt.interrupt_sent = None;
            // harmless: the item is already gone or in the state wanted
            let _ = rt.queue.mark_delivering(&item.id);
            if item.kind == QueueKind::Messages {
                if let Some(qi) = rt.queue.items.iter_mut().find(|i| i.id == item.id) {
                    qi.message_ids = printed.clone();
                }
            }
            rt.last_inject_at = Some(Instant::now());
            rt.in_flight = Some(InFlight {
                item_id: item.id.clone(),
                kind: item.kind,
                source: item.source,
                message_ids: printed,
                snippet,
                snippet_seen: false,
                snippet_before,
                paste_baseline_bytes,
                was_busy_before,
                history_before,
                screen_before: pre_screen,
                had_steer_hold_before,
                code: item.code.clone(),
                at: Instant::now(),
                started: Instant::now(),
                submitted: false,
                baseline_bytes: 0,
                proven: false,
                retried: false,
                steer_method,
                send_key,
                key_due: None,
            });
            if !is_clear {
                rt.state = am_core::AgentState::Active;
                rt.last_active = Some(now_iso());
            }
        }
        self.qdirty.insert(id.to_owned());
        self.sleep_note_activity(id);
        if item.kind == QueueKind::Messages {
            self.log(EventKind::Wake, Some(id), json!({ "messages": n }));
        }
    }

    /// Items the queue may type while it is constrained (plan 3.9): the user's, the app's and the
    /// orchestrator's. Empty when the queue is not constrained.
    fn constrained_filter(&self, id: &str) -> ConstrainFilter {
        let Some(rt) = self.rts.get(id) else {
            return ConstrainFilter::default();
        };
        if !rt.queue.has_pause(am_core::queue::PauseKind::Constrain) {
            return ConstrainFilter::default();
        }
        let from_lead: HashSet<String> = self
            .inbox_records(id)
            .into_iter()
            .filter(|r| r.message.from == am_core::layout::LEAD_ID)
            .map(|r| r.message.id)
            .collect();
        ConstrainFilter { from_lead }
    }

    /// A forced item waited more than 60 seconds: it is given up and logged (never typed late).
    fn expire_forced(&mut self, id: &str) {
        let Some(rt) = self.rts.get_mut(id) else {
            return;
        };
        let old: Vec<am_core::queue::QueueItem> = rt
            .queue
            .items
            .iter()
            .filter(|i| {
                i.delivery == am_core::queue::Delivery::Now
                    && i.state == ItemState::Queued
                    && age_secs(&i.added_at) >= FORCED_LIMIT_SECS
            })
            .cloned()
            .collect();
        for it in &old {
            // harmless: the item is already gone or in the state wanted
            let _ = rt.queue.cancel(&it.id);
        }
        let reason = "could not be typed within 60 seconds (permission prompt, typing, or the agent did not stop)";
        for it in old {
            let item = it.id.clone();
            let text = it.text.clone().unwrap_or_default();
            self.qdirty.insert(id.to_owned());
            self.delete_copies(id, &item);
            for mid in &it.message_ids {
                self.delete_copies(id, mid);
            }
            let source = match it.source {
                am_core::queue::QueueSource::User => "user",
                am_core::queue::QueueSource::Agent => "agent",
                am_core::queue::QueueSource::App => "app",
                am_core::queue::QueueSource::Automation => "automation",
            };
            self.log(
                EventKind::QueueFail,
                Some(id),
                json!({ "item": item, "delivery": "now", "reason": reason }),
            );
            self.log(
                EventKind::Steer,
                Some(id),
                json!({ "source": source, "outcome": "failed", "reason": reason, "item": item }),
            );
            // Only the user's own Steer text goes back to the composer; the queue is not
            // paused (plan 3.10). Lead and app items must not touch the user's box (M6-3).
            if it.source == am_core::queue::QueueSource::User
                && it.kind == am_core::queue::QueueKind::Prompt
            {
                self.emit(EngineEvent::Composer(ComposerEvent::SteerFailed {
                    agent: id.to_owned(),
                    item,
                    text,
                    reason: reason.to_owned(),
                }));
            }
        }
    }

    /// For a CLI that cannot take input mid-turn: Esc once, then wait for idle.
    fn interrupt_for_forced(&mut self, id: &str) {
        if self.cancels.is_pending(id) {
            return;
        }
        let Some(rt) = self.rts.get(id) else {
            return;
        };
        let held = self.constrained_filter(id);
        let forced = rt
            .queue
            .next_deliverable_with(self.cfg.queue_continue_on_failure, |i| held.allows(i))
            .is_some_and(|i| i.delivery == am_core::queue::Delivery::Now);
        if !forced
            || rt.state != am_core::AgentState::Active
            || rt.interrupt_sent.is_some()
            || !rt.open_questions.is_empty()
            || rt.in_flight.as_ref().is_some_and(|f| !f.proven)
        {
            return;
        }
        let Some(rec) = self.registry.get(id) else {
            return;
        };
        let provider = self.provider_for(&rec.provider);
        if provider.mid_turn_input() != crate::provider::MidTurnInput::Interrupt {
            return;
        }
        let Some(s) = rt.session.clone() else {
            return;
        };
        let screen = s.text();
        if s.is_exited()
            || provider.at_permission_prompt(&screen)
            || provider.at_question_dialog(&screen)
            || s.since_user_input()
                .is_some_and(|d| d < self.cfg.typing_guard)
        {
            return;
        }
        // harmless: a dead terminal is found by the session exit check
        let _ = s.write_raw(b"\x1b");
        if let Some(rt) = self.rts.get_mut(id) {
            rt.interrupt_sent = Some(Instant::now());
        }
    }

    /// Can a forced item be typed now into a busy agent: always for `join`; after Esc and idle
    /// (or 10 seconds) for `interrupt`.
    fn forced_can_type_busy(&self, id: &str) -> bool {
        let Some(rec) = self.registry.get(id) else {
            return false;
        };
        match self.provider_for(&rec.provider).mid_turn_input() {
            crate::provider::MidTurnInput::Join => true,
            crate::provider::MidTurnInput::Interrupt => self
                .rts
                .get(id)
                .and_then(|r| r.interrupt_sent)
                .is_some_and(|t| t.elapsed() >= INTERRUPT_WAIT),
        }
    }

    /// An item with nothing to type (its messages are already handled): remove it quietly.
    fn drop_item(&mut self, id: &str, item: &str) {
        if let Some(rt) = self.rts.get_mut(id) {
            // harmless: the item is already gone or in the state wanted
            let _ = rt.queue.cancel(item);
        }
        self.qdirty.insert(id.to_owned());
    }

    /// The messages a `Messages` item prints: its own, still in the inbox, plus any `note`
    /// waiting that no other item holds. Oldest first.
    fn messages_for_wake(&self, id: &str, item: &QueueItem) -> Vec<Message> {
        let recs = self.inbox_records(id);
        let other: HashSet<&str> = self
            .rts
            .get(id)
            .map(|rt| {
                rt.queue
                    .items
                    .iter()
                    .filter(|i| i.id != item.id && i.state.is_open())
                    .flat_map(|i| i.message_ids.iter().map(String::as_str))
                    .collect()
            })
            .unwrap_or_default();
        let mut msgs: Vec<Message> = recs
            .into_iter()
            .filter(|r| {
                item.message_ids.contains(&r.message.id)
                    || (r.status == DeliveryStatus::Batched
                        && !other.contains(r.message.id.as_str()))
            })
            .map(|r| r.message)
            .collect();
        msgs.sort_by(|a, b| a.id.cmp(&b.id));
        msgs
    }
}
