//! Task board and questions for the user (milestone 3, Features 4 and 5).
//!
//! `tasks.json` has several writers (agents, the user through the UI, the app). The app
//! normalises it whenever it changes: ticket keys for new cards, assignees kept on `done`.
//! `board.md` is the orchestrator's plan: everyone reads it, only `lead` writes it. The app cannot
//! stop an agent's write, so it watches the file and puts the last accepted text back when it
//! can tell that someone else wrote (the rejected text is kept).

use crate::api::*;
use crate::floor::{now_iso, read_new_lines, Floor};
use crate::router::USER_SENDER;
use am_core::board::{with_board, Board, CardPatch, NewCard, Status};
use am_core::eventlog::{self, EventKind};
use am_core::layout::LEAD_ID;
use am_core::registry::{slugify, AgentState};
use am_core::{fsutil, message, Act, MessageDraft};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub(crate) const PLAN_TEMPLATE: &str = "# Plan board\n\n(only the orchestrator writes here)\n";
const MAX_REVERTS: usize = 10;
/// How long a seen write to `board.md` counts as the cause of a change to it.
const TOUCH_TTL: std::time::Duration = std::time::Duration::from_secs(10);
/// At most one "your edit was undone" message per agent in this time (M3-R9).
const REVERT_TELL_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// What a floor remembers between scans of `tasks.json` and `board.md`.
#[derive(Default)]
pub(crate) struct BoardState {
    /// Text of `tasks.json` at the last scan: an unchanged file costs one read.
    pub(crate) last_raw: Option<String>,
    pub(crate) last_view: Option<BoardView>,
    /// Assignee per card at the last read (restores a dropped assignee on `done`).
    assignees: HashMap<String, String>,
    /// Title and first question per key, to give a key back to a card a stale write unkeyed.
    sigs: HashMap<String, am_core::board::CardSig>,
    /// Saved answers; a write from an old copy of the file cannot erase them.
    answers: HashMap<(String, String, String), am_core::board::SavedAnswer>,
    /// Open questions already announced, `card#index#askedAt`.
    known_asks: HashSet<String>,
    seeded: bool,
    /// Last bad-file message, so one broken write is reported once.
    last_error: Option<String>,
    /// Text of `board.md` the orchestrator (or the user) last approved.
    approved: Option<String>,
    last_plan: Option<PlanView>,
    reverts: Vec<PlanRevert>,
    /// Non-lead telemetry offsets and what they were seen doing to `board.md`.
    tele_offsets: HashMap<String, u64>,
    touches: Vec<(String, Instant)>,
    /// When each agent was last sent a revert message (one a minute; the revert itself always runs).
    revert_told: HashMap<String, Instant>,
}

impl BoardState {
    /// The agent's telemetry file was renamed (milestone 12): the next look starts from its end.
    pub(crate) fn forget_telemetry_offset(&mut self, agent: &str) {
        self.tele_offsets.remove(agent);
    }
}

impl Floor {
    // ---- scanning -----------------------------------------------------------------------------

    /// Called every scan and once at open. Cheap when nothing changed.
    pub(crate) fn scan_board(&mut self) {
        self.scan_tasks();
        self.tail_board_touches();
        self.scan_plan();
    }

    pub(crate) fn scan_tasks(&mut self) {
        let path = self.layout.tasks();
        if !path.exists() {
            {
                let res = fsutil::atomic_write(&path, b"{\n  \"tasks\": []\n}\n");
                self.note_err("floor.file_write", None, "create tasks.json", res)
            };
        }
        let raw = std::fs::read_to_string(&path).unwrap_or_default();
        if self.board.last_raw.as_deref() == Some(raw.as_str()) && self.board.last_view.is_some() {
            return;
        }
        let prefix = self.settings.key_prefix.clone();
        let mut next = self.settings.next_ticket;
        let last = self.board.assignees.clone();
        let saved = self.board.answers.clone();
        let sigs = self.board.sigs.clone();
        let now = now_iso();
        let res = with_board(&self.layout, |b| {
            // Order matters: keys back first, answers next (they need the key and the old
            // askedAt), then `normalize` numbers and stamps only what is still missing.
            let keys_back = b.reuse_keys(&sigs);
            let answers_back = b.restore_answers(&saved);
            let n = b.normalize(&prefix, &mut next, &now);
            let mut fixed = b.keep_assignees(&last);
            let changed = n.changed()
                || !fixed.is_empty()
                || !answers_back.is_empty()
                || !keys_back.is_empty();
            fixed.extend(keys_back.iter().map(|k| format!("{k} (key)")));
            fixed.extend(answers_back.iter().map(|k| format!("{k} (answer)")));
            Ok(((b.clone(), n, fixed), changed))
        });
        let (board, norm, fixed) = match res {
            Ok(t) => t,
            Err(e) => {
                let msg = e.to_string();
                if self.board.last_error.as_deref() != Some(msg.as_str()) {
                    self.board.last_error = Some(msg.clone());
                    self.fault("board.tasks_file", None, format!("tasks.json: {msg}"));
                    if let Some(v) = self.board.last_view.as_mut() {
                        v.error = Some(msg);
                        let v = v.clone();
                        self.emit(EngineEvent::Board(Box::new(v)));
                    } else {
                        let v = self.board_view(&Board::default(), Some(msg));
                        self.board.last_view = Some(v.clone());
                        self.emit(EngineEvent::Board(Box::new(v)));
                    }
                }
                // Keep `last_raw` unset so the file is read again at the next scan.
                self.board.last_raw = None;
                return;
            }
        };
        self.board.last_error = None;
        if next != self.settings.next_ticket {
            self.settings.next_ticket = next;
            if let Err(e) = self.settings.save(&self.layout) {
                self.fault(
                    "board.settings_save",
                    None,
                    format!("cannot save settings: {e}"),
                );
            }
        }
        for key in &norm.assigned {
            self.log(EventKind::Board, None, json!({ "assigned_key": key }));
        }
        for (old, new) in &norm.rekeyed {
            self.log(
                EventKind::Board,
                None,
                json!({ "rekeyed": old, "to": new, "reason": "duplicate key" }),
            );
        }
        for key in &fixed {
            self.log(
                EventKind::Board,
                None,
                json!({ "card": key, "restored": true }),
            );
        }
        // `last_raw` is only trusted when the app changed nothing and the file is what was read:
        // else the next scan reads it again, so a write made in between is not skipped (M3-R3).
        let app_changed = norm.changed() || !fixed.is_empty();
        self.board.last_raw = match std::fs::read_to_string(&path) {
            Ok(after) if !app_changed && after == raw => Some(after),
            _ => None,
        };
        self.board.assignees = board.assignee_map();
        // Keys only grow: keep a card's signature after it leaves the file, so a later stale
        // write can still match it; the live cards refresh theirs.
        self.board.sigs.extend(board.card_sigs());
        self.board.answers.extend(board.answers_map());
        self.announce_asks(&board);
        self.chat_sync_asks(&board);
        let view = self.board_view(&board, None);
        if self.board.last_view.as_ref() != Some(&view) {
            self.board.last_view = Some(view.clone());
            self.emit(EngineEvent::Board(Box::new(view)));
        }
        self.chat_refresh_question_states();
    }

    /// Log and announce open questions that were not there at the last scan.
    fn announce_asks(&mut self, board: &Board) {
        let mut fresh: Vec<(String, usize)> = vec![];
        let mut now_open: HashSet<String> = HashSet::new();
        for c in &board.cards {
            if c.status == Status::Done {
                continue;
            }
            for (i, q) in c.human_qa.iter().enumerate() {
                if !q.is_open() {
                    continue;
                }
                let key = format!("{}#{}#{}", c.id, i, q.asked_at.as_deref().unwrap_or(""));
                if !self.board.known_asks.contains(&key) && self.board.seeded {
                    fresh.push((c.id.clone(), i));
                }
                now_open.insert(key);
            }
        }
        self.board.known_asks = now_open;
        self.board.seeded = true;
        for (card, i) in fresh {
            let view = self.board_view(board, None);
            if let Some(a) = view.asks.iter().find(|a| a.card == card && a.index == i) {
                self.log(
                    EventKind::Ask,
                    Some(&a.agent),
                    json!({ "card": card, "index": i, "from": a.from, "headline": a.q.lines().find(|l| !l.trim().is_empty()).unwrap_or("") }),
                );
                self.emit(EngineEvent::AskNew(a.clone()));
            }
        }
    }

    // ---- views --------------------------------------------------------------------------------

    /// Who an ask belongs to: its `from`, else the card's assignee, else the orchestrator. An
    /// agent that is gone or archived is replaced by the orchestrator.
    pub(crate) fn ask_agent(&self, from: Option<&str>, assignee: Option<&str>) -> String {
        for cand in [from, assignee].into_iter().flatten() {
            if let Some(id) = self.live_agent(cand) {
                return id;
            }
        }
        LEAD_ID.to_owned()
    }

    fn live_agent(&self, who: &str) -> Option<String> {
        let who = who.trim();
        if who.is_empty() {
            return None;
        }
        let by_id = self.registry.get(&who.to_ascii_lowercase());
        let rec = by_id.or_else(|| {
            self.registry
                .agents
                .iter()
                .find(|a| slugify(&a.name) == slugify(who))
        })?;
        (!rec.archived).then(|| rec.id.clone())
    }

    pub(crate) fn board_view(&self, board: &Board, error: Option<String>) -> BoardView {
        let mut asks: Vec<AskView> = vec![];
        for c in &board.cards {
            for (i, q) in c.human_qa.iter().enumerate() {
                asks.push(AskView {
                    card: c.id.clone(),
                    card_title: c.title.clone(),
                    card_status: c.status,
                    index: i,
                    agent: self.ask_agent(q.from.as_deref(), c.assignee.as_deref()),
                    from: q.from.clone(),
                    q: q.q.clone(),
                    options: q.options.clone(),
                    recommended: q.recommended,
                    multi: q.multi,
                    asked_at: q.asked_at.clone(),
                    answer: q.a.clone().filter(|a| !a.trim().is_empty()),
                    answered_at: q.answered_at.clone(),
                    chosen: q.chosen.clone(),
                    source: AskSource::Card,
                    post: self
                        .chat
                        .store
                        .posts()
                        .iter()
                        .find(|p| {
                            p.ask.as_ref().is_some_and(|a| {
                                a.card == c.id
                                    && a.asked_at == q.asked_at.clone().unwrap_or_default()
                            })
                        })
                        .map(|p| p.id.clone()),
                    delivery: if q.is_open() {
                        None
                    } else {
                        match q.answer_message.as_deref() {
                            Some(id) => Some(self.answer_delivery(id)),
                            // Saved but never sent: shown as "not sent" with a Resend (M3-R6).
                            None if q.from.as_deref() == Some("app")
                                || c.status == Status::Done =>
                            {
                                None
                            }
                            None => Some(AnswerDelivery::Failed(
                                "not sent: the answer is saved on the card; use Resend".into(),
                            )),
                        }
                    },
                    proof: q
                        .answer_message
                        .as_deref()
                        .and_then(|id| self.answer_proof(id)),
                });
            }
        }
        asks.extend(self.chat_ask_views());
        // Open first, oldest first; then answered, newest answer first. An ask on a done card
        // that was never answered is history, not a request.
        let open = |a: &AskView| a.is_open() && a.card_status != Status::Done;
        asks.sort_by(|a, b| {
            (!open(a), open(a).then(|| a.asked_at.clone()), {
                std::cmp::Reverse(a.answered_at.clone())
            })
                .cmp(&(!open(b), open(b).then(|| b.asked_at.clone()), {
                    std::cmp::Reverse(b.answered_at.clone())
                }))
        });
        BoardView {
            cards: board.cards.clone(),
            key_prefix: self.settings.key_prefix.clone(),
            next_ticket: self.settings.next_ticket,
            open_asks: asks.iter().filter(|a| open(a)).count(),
            asks,
            error,
        }
    }

    /// Where an answer message stands: in the agent's queue, printed, cancelled or failed.
    fn answer_delivery(&self, msg_id: &str) -> AnswerDelivery {
        let status = {
            let idx = self.index.lock().unwrap();
            idx.values()
                .flat_map(|l| l.iter())
                .find(|r| r.message.id == msg_id && r.status != DeliveryStatus::Sent)
                .map(|r| r.status)
        };
        match status {
            Some(DeliveryStatus::Handled) => AnswerDelivery::Delivered,
            Some(DeliveryStatus::Cancelled) => AnswerDelivery::Cancelled,
            _ => {
                let failed = self
                    .rts
                    .values()
                    .flat_map(|rt| rt.queue.items.iter())
                    .find(|i| {
                        i.message_ids.iter().any(|m| m == msg_id)
                            && i.state == am_core::queue::ItemState::Failed
                    });
                match failed {
                    Some(i) => AnswerDelivery::Failed(i.error.clone().unwrap_or_default()),
                    None => AnswerDelivery::Queued,
                }
            }
        }
    }

    /// Proof label of the queue item that carried the answer, when it was delivered.
    fn answer_proof(&self, msg_id: &str) -> Option<String> {
        self.rts
            .values()
            .flat_map(|rt| rt.queue.items.iter())
            .find(|i| i.message_ids.iter().any(|m| m == msg_id))
            .and_then(|i| i.proof.clone())
    }

    pub(crate) fn plan_view(&self) -> PlanView {
        PlanView {
            text: std::fs::read_to_string(self.layout.board_md()).unwrap_or_default(),
            reverts: self.board.reverts.clone(),
        }
    }

    /// The "Retry" button of a screen that could not load (H6d). Each target reads its data again
    /// from disk; a failure that remains is reported as a fault again.
    pub(crate) fn retry(&mut self, target: RetryTarget) {
        match target {
            RetryTarget::Board => {
                self.board.last_error = None;
                self.emit_board();
            }
            RetryTarget::Automations => {
                self.automations.reload();
                if let Some(e) = self.automations.load_error.take() {
                    self.fault("automations.load", None, format!("automations of this folder were not loaded and are left as they are on disk: {e}"));
                }
                self.emit_automations(true);
            }
            RetryTarget::Memory(id) => {
                if self.registry.get(&id).is_some() {
                    self.emit_memory(&id);
                } else {
                    self.fault("floor.unknown_agent", None, format!("no agent {id}"));
                }
            }
        }
    }

    /// Send the full board and plan to the UI (open, `Refresh`).
    pub(crate) fn emit_board(&mut self) {
        self.board.last_raw = None;
        self.board.last_view = None;
        self.scan_tasks();
        self.board.last_plan = None;
        self.scan_plan();
    }

    /// Re-send the board after the answer delivery state may have changed (queue progress).
    pub(crate) fn refresh_board_delivery(&mut self) {
        let Some(old) = self.board.last_view.clone() else {
            return;
        };
        let any_pending = old
            .asks
            .iter()
            .any(|a| matches!(a.delivery, Some(AnswerDelivery::Queued)));
        if !any_pending {
            return;
        }
        if let Ok(b) = Board::load(&self.layout) {
            let view = self.board_view(&b, old.error.clone());
            if view != old {
                self.board.last_view = Some(view.clone());
                self.emit(EngineEvent::Board(Box::new(view)));
            }
        }
    }

    // ---- commands from the UI -----------------------------------------------------------------

    pub(crate) fn board_create(&mut self, new: NewCard) {
        let prefix = self.settings.key_prefix.clone();
        let mut next = self.settings.next_ticket;
        let prd_log = new.prd.as_deref().and_then(am_core::prd::normalize_prd_id);
        let r = with_board(&self.layout, |b| {
            let key = b.create(&prefix, &mut next, new)?;
            Ok((key, true))
        });
        match r {
            Ok(key) => {
                self.settings.next_ticket = next;
                {
                    let res = self.settings.save(&self.layout);
                    self.note_err("board.settings_save", None, "save the ticket counter", res)
                };
                self.log(
                    EventKind::Board,
                    None,
                    json!({ "created": key, "by": USER_SENDER, "prd": prd_log }),
                );
            }
            Err(e) => self.fault(
                "board.card_create",
                None,
                format!("cannot create card: {e}"),
            ),
        }
        self.board.last_raw = None;
        self.scan_tasks();
    }

    pub(crate) fn board_move(&mut self, card: &str, to: Status) {
        match with_board(&self.layout, |b| {
            let from = b.move_to(card, to)?;
            Ok((from, true))
        }) {
            Ok(from) => self.log(
                EventKind::Board,
                None,
                json!({ "card": card, "from": from.as_str(), "to": to.as_str(), "by": USER_SENDER }),
            ),
            Err(e) => self.fault("board.card_move", None, format!("cannot move {card}: {e}")),
        }
        self.board.last_raw = None;
        self.scan_tasks();
    }

    /// A drag and drop of a card between columns (M27.5). Moves only when the card is still in
    /// `from` under the tasks lock; a card that is gone or was moved elsewhere is refused with a
    /// plain notice and `tasks.json` keeps the outside value.
    pub(crate) fn board_drop(&mut self, card: &str, from: Status, to: Status) {
        match with_board(&self.layout, |b| {
            b.move_from(card, from, to)?;
            Ok(((), true))
        }) {
            Ok(()) => self.log(
                EventKind::Board,
                None,
                json!({
                    "card": card, "from": from.as_str(), "to": to.as_str(),
                    "by": USER_SENDER, "via": "drag"
                }),
            ),
            Err(am_core::Error::Invalid(m) | am_core::Error::NotFound(m)) => {
                self.fault("board.card_move", None, m)
            }
            Err(e) => self.fault("board.card_move", None, format!("cannot move {card}: {e}")),
        }
        self.board.last_raw = None;
        self.scan_tasks();
    }

    pub(crate) fn board_edit(&mut self, card: &str, patch: CardPatch) {
        let prd_patched = patch.prd.is_some();
        let prd_log = patch
            .prd
            .as_ref()
            .map(|p| p.as_deref().and_then(am_core::prd::normalize_prd_id));
        if let Err(e) = with_board(&self.layout, |b| {
            b.edit(card, patch)?;
            Ok(((), true))
        }) {
            self.fault("board.card_edit", None, format!("cannot edit {card}: {e}"));
        } else {
            let data = if prd_patched {
                json!({ "card": card, "edited": true, "by": USER_SENDER, "prd": prd_log.flatten() })
            } else {
                json!({ "card": card, "edited": true, "by": USER_SENDER })
            };
            self.log(EventKind::Board, None, data);
        }
        self.board.last_raw = None;
        self.scan_tasks();
    }

    pub(crate) fn set_key_prefix(&mut self, prefix: &str) {
        let p = prefix.trim().to_ascii_uppercase();
        let ok = (2..=6).contains(&p.len())
            && p.chars().all(|c| c.is_ascii_alphanumeric())
            && p.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
        if !ok {
            self.fault("board.key_prefix", None, format!(
                "key prefix `{prefix}` is not valid: use 2 to 6 letters or digits, starting with a letter"
            ));
            return;
        }
        self.settings.key_prefix = p.clone();
        self.log(
            EventKind::Settings,
            None,
            json!({ "key": "keyPrefix", "value": p }),
        );
        if let Err(e) = self.settings.save(&self.layout) {
            self.fault(
                "board.settings_save",
                None,
                format!("cannot save settings: {e}"),
            );
        }
        self.log(EventKind::Board, None, json!({ "key_prefix": p }));
        self.board.last_raw = None;
        self.board.last_view = None;
        self.scan_tasks();
    }

    /// Save the user's answer on the card and send it to the asking agent; refuses when the question at `index` is not the one the user
    /// saw: an agent may have inserted or removed an entry meanwhile (M3-R5).
    pub(crate) fn answer_ask_checked(
        &mut self,
        card: &str,
        index: usize,
        text: &str,
        chosen: &[usize],
        expect_asked_at: Option<&str>,
    ) {
        self.answer_ask_impl(card, index, text, chosen, expect_asked_at, true);
    }

    /// Save an answer; `send` tells whether the asking agent gets the usual answer message. An
    /// approval card is answered with `send` false: the approval book decides what is told (M8-6).
    pub(crate) fn answer_ask_impl(
        &mut self,
        card: &str,
        index: usize,
        text: &str,
        chosen: &[usize],
        expect_asked_at: Option<&str>,
        send: bool,
    ) {
        let now = now_iso();
        let expect = expect_asked_at.map(str::to_owned);
        let saved = with_board(&self.layout, |b| {
            if let Some(want) = &expect {
                let at = b
                    .card(card)
                    .and_then(|c| c.human_qa.get(index))
                    .and_then(|q| q.asked_at.clone())
                    .unwrap_or_default();
                if &at != want {
                    return Err(am_core::Error::Invalid(
                        "the question changed while you were answering; reload and answer again"
                            .into(),
                    ));
                }
            }
            let answer = b.answer(card, index, text, chosen, &now)?;
            let c = b.card(card).cloned().expect("card exists after answer");
            Ok(((answer, c), true))
        });
        let (answer, c) = match saved {
            Ok(t) => t,
            Err(e) => {
                self.fault("board.answer_save", None, format!("answer not saved: {e}"));
                return;
            }
        };
        let qa = c.human_qa[index].clone();
        // Remember it at once: an agent may write an old copy of the file before the next scan.
        if let Some(at) = &qa.asked_at {
            self.board.answers.insert(
                (c.id.clone(), at.clone(), qa.q.clone()),
                am_core::board::SavedAnswer {
                    a: qa.a.clone(),
                    answered_at: qa.answered_at.clone(),
                    chosen: qa.chosen.clone(),
                    answer_message: None,
                },
            );
        }
        let sent = if send {
            self.send_answer(&c, index, &answer, chosen)
        } else {
            None
        };
        self.chat_card_answered(card, qa.asked_at.as_deref(), &answer, sent);
        self.board.last_raw = None;
        self.scan_tasks();
    }

    /// Send a saved answer to the asking agent and record the message id on the card. A failed
    /// send leaves the answer saved and the question shown as "not sent" until [`Floor::resend_answer`].
    fn send_answer(
        &mut self,
        c: &am_core::board::Card,
        index: usize,
        answer: &str,
        chosen: &[usize],
    ) -> Option<(String, String)> {
        let card = c.id.as_str();
        let qa = c.human_qa[index].clone();
        let answer = answer.to_owned();
        let to = self.ask_agent(qa.from.as_deref(), c.assignee.as_deref());
        let draft = MessageDraft {
            to: to.clone(),
            act: Act::Inform,
            subject: format!("Answer to {}: {}", c.id, qa.headline()),
            body: answer_body(&c.id, &c.title, &qa.headline(), &answer, &qa, chosen),
            work: Some(c.id.clone()),
            in_reply_to: None,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
        };
        let mut msg = message::stamp(&draft, USER_SENDER, &to, 1);
        match self.deliver(&mut msg) {
            Ok(()) => {
                let id = msg.id.clone();
                let sent = Some((to.clone(), id.clone()));
                {
                    let res = with_board(&self.layout, |b| {
                        if let Some(q) = b
                            .card_mut(card)
                            .and_then(|c| c.human_qa.get_mut(index))
                            .filter(|q| q.answer_message.is_none())
                        {
                            q.answer_message = Some(id);
                            return Ok(((), true));
                        }
                        Ok(((), false))
                    });
                    self.note_err(
                        "board.answer_save",
                        None,
                        "record the answer message on the card",
                        res,
                    )
                };
                self.log(
                    EventKind::Answer,
                    Some(&to),
                    json!({ "card": card, "index": index, "message": msg.id }),
                );
                self.reconcile_inbox(&to);
                self.try_wake_for_work(&to, "ask-answer", true);
                sent
            }
            Err(e) => {
                self.fault(
                    "board.answer_send",
                    Some(&to),
                    format!(
                        "answer to {card} is saved on the card but could not be sent to {to}: {e}"
                    ),
                );
                None
            }
        }
    }

    /// Send an answer again that was saved but could not be sent (M3-R6).
    pub(crate) fn resend_answer(&mut self, card: &str, index: usize) {
        let found = Board::load(&self.layout).ok().and_then(|b| {
            let c = b.card(card)?.clone();
            let q = c.human_qa.get(index)?.clone();
            (!q.is_open() && q.answer_message.is_none()).then_some((c, q))
        });
        let Some((c, q)) = found else {
            self.fault(
                "board.answer_resend",
                None,
                format!("{card}: no unsent answer to resend"),
            );
            return;
        };
        let answer = q.a.clone().unwrap_or_default();
        self.send_answer(&c, index, &answer, &q.chosen);
        self.board.last_raw = None;
        self.scan_tasks();
    }

    // ---- board.md: only the orchestrator writes it -------------------------------------------

    /// Read what the other agents did with their tools since the last look: a write or edit that
    /// names `board.md` is a touch. Only agents that report through hooks can be seen.
    fn tail_board_touches(&mut self) {
        let ids: Vec<String> = self
            .registry
            .agents
            .iter()
            .filter(|a| !a.archived)
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            let path = self.layout.agent(&id).telemetry_events();
            let off = match self.board.tele_offsets.get(&id) {
                Some(o) => *o,
                // First look: events from before now say nothing about the next change.
                None => {
                    let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    self.board.tele_offsets.insert(id.clone(), len);
                    continue;
                }
            };
            let mut off = off;
            let lines = read_new_lines(&path, &mut off);
            self.board.tele_offsets.insert(id.clone(), off);
            for l in lines {
                if touches_plan(&l) {
                    self.board.touches.push((id.clone(), Instant::now()));
                }
            }
        }
    }

    fn scan_plan(&mut self) {
        let path = self.layout.board_md();
        let approved_path = self.layout.board_md_approved();
        let current = std::fs::read_to_string(&path).ok();
        if self.board.approved.is_none() {
            self.board.approved = std::fs::read_to_string(&approved_path).ok();
        }
        let Some(approved) = self.board.approved.clone() else {
            // First run: whatever is there is the plan.
            let text = current.unwrap_or_else(|| PLAN_TEMPLATE.to_owned());
            {
                let res = fsutil::atomic_write(&path, text.as_bytes());
                self.note_err("board.plan_write", None, "write board.md", res)
            };
            {
                let res = fsutil::atomic_write(&approved_path, text.as_bytes());
                self.note_err("board.plan_write", None, "write the approved board.md", res)
            };
            self.board.approved = Some(text);
            self.load_past_reverts();
            self.emit_plan();
            return;
        };
        match current {
            Some(c) if c == approved => {}
            Some(c) => self.plan_changed(&approved, c),
            None => {
                // Deleted: put it back.
                {
                    let res = fsutil::atomic_write(&path, approved.as_bytes());
                    self.note_err("board.plan_write", None, "restore board.md", res)
                };
            }
        }
        self.emit_plan();
    }

    fn plan_changed(&mut self, approved: &str, current: String) {
        // A touch older than a few scans says nothing about this change (M3-R4).
        self.board
            .touches
            .retain(|(_, at)| at.elapsed() < TOUCH_TTL);
        let touched: Vec<String> = self.board.touches.drain(..).map(|(a, _)| a).collect();
        let lead_touched = touched.iter().any(|a| a == LEAD_ID);
        let culprit = touched
            .iter()
            .find(|a| *a != LEAD_ID)
            .cloned()
            .filter(|_| !lead_touched)
            .or_else(|| {
                if lead_touched || !touched.is_empty() {
                    None
                } else {
                    self.unseen_writer()
                }
            });
        match culprit {
            None => {
                // The orchestrator (or the user) wrote it: accept.
                {
                    let res =
                        fsutil::atomic_write(&self.layout.board_md_approved(), current.as_bytes());
                    self.note_err("board.plan_write", None, "save the approved board.md", res)
                };
                self.board.approved = Some(current);
            }
            Some(agent) => self.revert_plan(approved, &current, &agent),
        }
    }

    /// No hook saw the write. When exactly one agent that has no hooks is busy and the
    /// orchestrator is not, that agent did it; anything less certain is accepted.
    fn unseen_writer(&self) -> Option<String> {
        let busy = |id: &str| {
            self.rts
                .get(id)
                .is_some_and(|r| r.alive() && r.state == AgentState::Active)
        };
        if busy(LEAD_ID) {
            return None;
        }
        let others: Vec<&str> = self
            .registry
            .agents
            .iter()
            .filter(|a| a.id != LEAD_ID && !a.archived && busy(&a.id))
            .map(|a| a.id.as_str())
            .collect();
        match others.as_slice() {
            [one] => {
                let rec = self.registry.get(one)?;
                (!self.provider_for(&rec.provider).uses_telemetry()).then(|| (*one).to_owned())
            }
            _ => None,
        }
    }

    fn revert_plan(&mut self, approved: &str, rejected: &str, agent: &str) {
        let time = now_iso();
        let dir = self.layout.board_md_rejected();
        let name = format!("{}-{}.md", time.replace(':', "-"), slugify(agent));
        let kept = dir.join(name);
        let kept_at = fsutil::atomic_write(&kept, rejected.as_bytes())
            .ok()
            .map(|_| kept.display().to_string());
        {
            let res = fsutil::atomic_write(&self.layout.board_md(), approved.as_bytes());
            self.note_err("board.plan_write", None, "restore board.md", res)
        };
        self.log(
            EventKind::PlanRevert,
            Some(agent),
            json!({ "agent": agent, "kept_at": kept_at }),
        );
        self.board.reverts.push(PlanRevert {
            time,
            agent: Some(agent.to_owned()),
            kept_at: kept_at.clone(),
        });
        let n = self.board.reverts.len();
        if n > MAX_REVERTS {
            self.board.reverts.drain(..n - MAX_REVERTS);
        }
        let kept_txt = kept_at.unwrap_or_else(|| "(could not be saved)".into());
        if self
            .board
            .revert_told
            .get(agent)
            .is_some_and(|t| t.elapsed() < REVERT_TELL_EVERY)
        {
            return;
        }
        self.board
            .revert_told
            .insert(agent.to_owned(), Instant::now());
        self.send_app_message(
            agent,
            "board.md is written by the orchestrator only: your edit was undone",
            &format!(
                "Your change to `board.md` was reverted. Only `lead` writes the plan board. \
                 To change it, send `lead` a message with `act: \"propose\"` and the text you want.\n\n\
                 Your rejected text was kept at `{kept_txt}`."
            ),
        );
        if agent != LEAD_ID {
            self.send_app_message(
                LEAD_ID,
                &format!("{agent} edited board.md; the edit was undone"),
                &format!(
                    "`{agent}` wrote to `board.md`, which only you may write. The app restored your last \
                     text and told them to `propose` instead. Their text is at `{kept_txt}` if you want to adopt any of it."
                ),
            );
        }
    }

    fn load_past_reverts(&mut self) {
        let Ok(all) = eventlog::read_all(&self.layout) else {
            return;
        };
        let mut v: Vec<PlanRevert> = all
            .into_iter()
            .filter(|e| e.kind == EventKind::PlanRevert)
            .map(|e| PlanRevert {
                time: e.time,
                agent: e.agent,
                kept_at: e
                    .data
                    .get("kept_at")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
            .collect();
        let n = v.len();
        if n > MAX_REVERTS {
            v.drain(..n - MAX_REVERTS);
        }
        self.board.reverts = v;
    }

    fn emit_plan(&mut self) {
        let view = self.plan_view();
        if self.board.last_plan.as_ref() != Some(&view) {
            self.board.last_plan = Some(view.clone());
            self.emit(EngineEvent::Plan(view));
        }
    }
}

/// Markdown body of the message that carries an answer to the asking agent.
fn answer_body(
    key: &str,
    title: &str,
    headline: &str,
    answer: &str,
    qa: &am_core::board::HumanQa,
    chosen: &[usize],
) -> String {
    let mut s = format!("**The user answered your question on {key}** (\"{title}\").\n\n");
    s.push_str(&format!("Question: {headline}\n\n**Answer:** {answer}\n"));
    if !chosen.is_empty() {
        s.push_str("\nPicked:\n");
        for i in chosen {
            if let Some(o) = qa.options.get(*i) {
                s.push_str(&format!("- {}. {}\n", i + 1, o.label));
            }
        }
    }
    s.push_str(&format!(
        "\nThe answer is saved on the card (`humanQA` entry). Act on it, then move {key} out of `blocked` in `tasks.json`. No reply is needed."
    ));
    s
}

/// A telemetry line for a tool call that writes `board.md`.
/// `board.md` as a file name: at the start of a token or after a `/`, and not followed by more
/// name (so `dashboard.md`, `onboard.md` and `board.md.bak` do not count).
fn names_board_md(input: &str) -> bool {
    let mut from = 0;
    while let Some(i) = input[from..].find("board.md") {
        let at = from + i;
        let before = input[..at].chars().next_back();
        let after = input[at + 8..].chars().next();
        let head_ok = before.is_none_or(|c| matches!(c, '/' | '"' | '\'' | ' ' | '=' | ':' | '('));
        let tail_ok = after.is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-')));
        if head_ok && tail_ok {
            return true;
        }
        from = at + 8;
    }
    false
}

fn touches_plan(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    if v.get("ev").and_then(Value::as_str) != Some("PreToolUse") {
        return false;
    }
    let p = v.get("payload").unwrap_or(&Value::Null);
    let tool = p.get("tool_name").and_then(Value::as_str).unwrap_or("");
    let input = p
        .get("tool_input")
        .map(Value::to_string)
        .unwrap_or_default()
        .to_ascii_lowercase()
        .replace("\\\\", "/")
        .replace('\\', "/");
    if !names_board_md(&input) {
        return false;
    }
    match tool {
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => true,
        "Bash" | "PowerShell" => {
            // `2>/dev/null` and `2>&1` are not writes to the file.
            let input = input
                .replace("2>&1", "")
                .replace("2>/dev/null", "")
                .replace("> /dev/null", "")
                .replace(">/dev/null", "")
                .replace("2>nul", "")
                .replace(">nul", "");
            [
                ">",
                "tee ",
                "sed -i",
                "set-content",
                "add-content",
                "out-file",
                "mv ",
                "cp ",
                "move-item",
                "copy-item",
                "python",
                "node ",
                "perl ",
            ]
            .iter()
            .any(|w| input.contains(w))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_to_the_plan_are_recognised_reads_are_not() {
        let w = r#"{"ev":"PreToolUse","payload":{"tool_name":"Write","tool_input":{"file_path":"D:\\p\\.agentmonitor\\board.md","content":"x"}}}"#;
        let r = r#"{"ev":"PreToolUse","payload":{"tool_name":"Read","tool_input":{"file_path":"D:\\p\\.agentmonitor\\board.md"}}}"#;
        let cat = r#"{"ev":"PreToolUse","payload":{"tool_name":"Bash","tool_input":{"command":"cat .agentmonitor/board.md"}}}"#;
        let echo = r#"{"ev":"PreToolUse","payload":{"tool_name":"Bash","tool_input":{"command":"echo hi >> .agentmonitor/board.md"}}}"#;
        let other = r#"{"ev":"PreToolUse","payload":{"tool_name":"Write","tool_input":{"file_path":"notes.md"}}}"#;
        assert!(touches_plan(w));
        assert!(!touches_plan(r));
        assert!(!touches_plan(cat));
        assert!(touches_plan(echo));
        assert!(!touches_plan(other));
        assert!(!touches_plan("not json"));
    }
}

#[cfg(test)]
mod m9_tests {
    use super::*;

    fn pre(tool: &str, input: &str) -> String {
        json!({"ev":"PreToolUse","payload":{"tool_name":tool,"tool_input":{"command":input,"file_path":input}}}).to_string()
    }

    #[test]
    fn only_the_file_board_md_is_a_touch() {
        assert!(touches_plan(&pre("Write", r"D:\p\.agentmonitor\board.md")));
        assert!(!touches_plan(&pre("Write", "D:/p/dashboard.md")));
        assert!(!touches_plan(&pre("Write", "onboard.md")));
        assert!(!touches_plan(&pre("Bash", "grep x board.md 2>/dev/null")));
        assert!(touches_plan(&pre("Bash", "echo hi > board.md")));
    }
}
