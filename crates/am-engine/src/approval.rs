//! Approval of automations (milestone 8, plan-m8.md section 1.5): what the orchestrator asks for
//! under "Ask me first" waits here for the user's yes in Ask me. Also holds webhook requests of a
//! webhook with `hold` set.
//!
//! Each waiting item is one entry in the approval book (a file next to the store, outside the
//! floor) and one blocked card with a question from `app` and the options Allow and Refuse
//! (Deliver and Drop for a held request). The answer comes through `AnswerAsk`; the floor calls
//! [`Floor::approval_answered`] after the answer is saved on the card.

use crate::floor::{now_iso, Floor};
use am_core::appstate::ApprovalSetting;
use am_core::automation::{
    fmt_time, next_due, Approval, CallOutcome, Mission, MissionPatch, Schedule, Webhook,
    WebhookPatch,
};
use am_core::board::{with_board, AppQuestion, Board, Status};
use am_core::connreq::{ConnOp, ConnResult, ResultStatus};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

/// At most this many approval questions wait at once per floor.
pub const MAX_OPEN_QUESTIONS: usize = 5;
/// The question lists at most this many characters of a held body.
pub const HOLD_PREVIEW_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EntryKind {
    MissionAdd,
    MissionEdit,
    WebhookAdd,
    WebhookEdit,
    /// A webhook call that waits for Deliver or Drop.
    Hold,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalEntry {
    /// Ticket key of the question card.
    pub card: String,
    pub kind: EntryKind,
    /// Id of the connection request; empty for a held call.
    #[serde(default)]
    pub request_id: String,
    /// Mission or webhook id.
    pub target: String,
    /// The request file text (edits are re-read from it when the user says yes).
    #[serde(default)]
    pub raw: String,
    pub asked_at: String,
    /// The question as the app wrote it on the card; what the user is shown must match it (M8-3).
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub options: Vec<String>,
    /// Held call: the body as received (at most 64 KB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

impl ApprovalEntry {
    pub fn is_hold(&self) -> bool {
        self.kind == EntryKind::Hold
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ApprovalBook {
    #[serde(default)]
    pub entries: Vec<ApprovalEntry>,
    #[serde(skip)]
    path: PathBuf,
}

impl ApprovalBook {
    pub fn load(path: &Path) -> Self {
        let mut b: ApprovalBook = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        b.path = path.to_path_buf();
        b
    }

    pub fn save(&self) -> Result<(), String> {
        if self.entries.is_empty() && !self.path.exists() {
            return Ok(());
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(p) = self.path.parent() {
            // harmless: a later write into it reports its own failure
            let _ = std::fs::create_dir_all(p);
        }
        am_core::fsutil::atomic_write(&self.path, text.as_bytes()).map_err(|e| e.to_string())
    }

    pub fn by_card(&self, card: &str) -> Option<&ApprovalEntry> {
        self.entries.iter().find(|e| e.card == card)
    }

    /// Entries that count against the limit of open questions (held calls do not).
    pub fn open_questions(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_hold()).count()
    }

    pub fn for_target(&self, target: &str) -> Vec<&ApprovalEntry> {
        self.entries.iter().filter(|e| e.target == target).collect()
    }

    fn take(&mut self, card: &str) -> Option<ApprovalEntry> {
        let i = self.entries.iter().position(|e| e.card == card)?;
        Some(self.entries.remove(i))
    }
}

pub fn approval_path(store_path: &Path) -> PathBuf {
    store_path.with_extension("approvals.json")
}

// ---------------------------------------------------------------------------- question text

fn schedule_text(s: &Schedule) -> String {
    s.describe()
}

pub fn describe_mission(m: &Mission) -> String {
    format!(
        "- Label: {}\n- To: {}\n- Schedule: {}\n- Enabled: {}\n- Text:\n\n> {}",
        m.label,
        if m.to.is_empty() { LEAD_ID } else { &m.to },
        schedule_text(&m.schedule),
        if m.enabled { "yes" } else { "no" },
        m.body.replace('\n', "\n> ")
    )
}

pub fn describe_webhook(w: &Webhook, url: &str) -> String {
    format!(
        "- Name: {}\n- To: {}\n- Address: {}\n- Auth: {:?}\n- Hold each request for my yes: {}\n- Enabled: {}\n- Prompt:\n\n> {}",
        w.name,
        if w.to.is_empty() { LEAD_ID } else { &w.to },
        url,
        w.auth,
        if w.hold { "yes" } else { "no" },
        if w.enabled { "yes" } else { "no" },
        w.prompt.replace('\n', "\n> ")
    )
}

fn changed<T: std::fmt::Display + PartialEq>(
    label: &str,
    old: &T,
    new: Option<T>,
) -> Option<String> {
    new.filter(|n| n != old)
        .map(|n| format!("- {label}: {old} -> {n}"))
}

pub fn describe_mission_edit(cur: &Mission, p: &MissionPatch) -> String {
    let mut v: Vec<String> = vec![];
    v.extend(changed("Label", &cur.label, p.label.clone()));
    v.extend(changed("To", &cur.to, p.to.clone()));
    v.extend(changed("Text", &cur.body, p.body.clone()));
    v.extend(changed(
        "Schedule",
        &schedule_text(&cur.schedule),
        p.schedule.as_ref().map(schedule_text),
    ));
    if let Some(e) = p.enabled.filter(|e| *e != cur.enabled) {
        v.push(format!("- Enabled: {} -> {}", cur.enabled, e));
    }
    v.join("\n")
}

pub fn describe_webhook_edit(cur: &Webhook, p: &WebhookPatch) -> String {
    let mut v: Vec<String> = vec![];
    v.extend(changed("Name", &cur.name, p.name.clone()));
    v.extend(changed("To", &cur.to, p.to.clone()));
    v.extend(changed("Prompt", &cur.prompt, p.prompt.clone()));
    if let Some(a) = p.auth.filter(|a| *a != cur.auth) {
        v.push(format!("- Auth: {:?} -> {:?}", cur.auth, a));
    }
    if let Some(h) = p.hold.filter(|h| *h != cur.hold) {
        v.push(format!("- Hold each request: {} -> {}", cur.hold, h));
    }
    if let Some(e) = p.enabled.filter(|e| *e != cur.enabled) {
        v.push(format!("- Enabled: {} -> {}", cur.enabled, e));
    }
    v.join("\n")
}

// ---------------------------------------------------------------------------- the floor

impl Floor {
    /// Run `f` on the board under the board lock with the next ticket numbers; the counter is
    /// saved when the board was written.
    pub(crate) fn board_numbered<T>(
        &mut self,
        f: impl FnOnce(&mut Board, &str, &mut u64, &str) -> T,
    ) -> Result<T, String> {
        let prefix = self.settings.key_prefix.clone();
        let mut next = self.settings.next_ticket;
        let now = now_iso();
        let out = with_board(&self.layout, |b| Ok((f(b, &prefix, &mut next, &now), true)))
            .map_err(|e| e.to_string())?;
        if next != self.settings.next_ticket {
            self.settings.next_ticket = next;
            {
                let res = self.settings.save(&self.layout);
                self.note_err(
                    "floor.settings_save",
                    None,
                    "save the approval setting",
                    res,
                )
            };
        }
        self.scan_board();
        Ok(out)
    }

    /// A blocked card with one question from `app`; returns its key.
    pub(crate) fn make_app_card(&mut self, q: AppQuestion) -> Result<String, String> {
        self.board_numbered(|b, prefix, next, now| b.add_app_question(prefix, next, now, q))
    }

    /// Close a question card that no longer needs an answer.
    pub(crate) fn close_app_card(&mut self, card: &str, text: &str) {
        let now = now_iso();
        {
            let res = with_board(&self.layout, |b| {
                let Some(c) = b.card_mut(card) else {
                    return Ok(((), false));
                };
                for q in &mut c.human_qa {
                    if q.is_open() {
                        q.a = Some(text.to_owned());
                        q.answered_at = Some(now.clone());
                    }
                }
                c.status = Status::Done;
                Ok(((), true))
            });
            self.note_err("floor.file_write", None, "update the approval card", res)
        };
        self.scan_board();
    }

    pub(crate) fn save_approvals(&mut self) {
        if let Err(e) = self.automations.approvals.save() {
            self.fault(
                "approval.save_list",
                None,
                format!("cannot save the approval list: {e}"),
            );
        }
    }

    /// Put a new entry in the book and make its card. `Err` carries the reason a question could
    /// not be made (the limit of open questions, a board that cannot be written).
    // One argument per field of the approval card; a struct would only move the list.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ask_approval(
        &mut self,
        kind: EntryKind,
        request_id: &str,
        target: &str,
        raw: &str,
        title: String,
        question: String,
        options: [&str; 2],
        body: Option<String>,
    ) -> Result<String, String> {
        if kind != EntryKind::Hold
            && self.automations.approvals.open_questions() >= MAX_OPEN_QUESTIONS
        {
            return Err(format!(
                "{MAX_OPEN_QUESTIONS} requests already wait for the user's answer; wait until some are decided"
            ));
        }
        let mut extra = serde_json::Map::new();
        extra.insert("source".into(), json!(format!("automation:{target}")));
        let question_text = question.clone();
        let card_title = title.clone();
        let card = self.make_app_card(AppQuestion {
            title,
            assignee: Some(LEAD_ID.into()),
            q: question,
            options: options.iter().map(|s| (*s).to_owned()).collect(),
            recommended: None,
            priority: Some(2),
            extra,
        })?;
        self.automations.approvals.entries.push(ApprovalEntry {
            card: card.clone(),
            kind,
            request_id: request_id.to_owned(),
            target: target.to_owned(),
            raw: raw.to_owned(),
            asked_at: now_iso(),
            question: question_text,
            title: card_title,
            options: options.iter().map(|s| (*s).to_owned()).collect(),
            body,
        });
        self.save_approvals();
        Ok(card)
    }

    /// The answer to an approval card (Ask me or the chat thread). The text the user saw must
    /// still be the one the app wrote; if an agent changed or removed it the card is put back
    /// and nothing is carried out (M8-3). The asking agent gets no card answer message: the app's
    /// own note or queue item is the only message (M8-6).
    pub(crate) fn answer_approval_card(
        &mut self,
        card: &str,
        index: usize,
        text: &str,
        chosen: &[usize],
        asked_at: Option<&str>,
    ) {
        let Some(entry) = self.automations.approvals.by_card(card).cloned() else {
            return;
        };
        if !self.approval_card_intact(&entry) {
            self.restore_approval_card(&entry);
            return;
        }
        if !matches!(chosen.first(), Some(0 | 1)) {
            self.fault(
                "approval.choose",
                None,
                format!("{card} waits for Allow or Refuse (or Deliver or Drop); a text answer does not decide it"),
            );
            return;
        }
        self.answer_ask_impl(card, index, text, chosen, asked_at, false);
        self.approval_answered(card, chosen);
    }

    /// Does the card still hold the one open question the app wrote? Entries from before this
    /// check (no stored text) pass.
    fn approval_card_intact(&mut self, e: &ApprovalEntry) -> bool {
        if e.question.is_empty() {
            return true;
        }
        let want = e.question.clone();
        let id = e.card.clone();
        with_board(&self.layout, |b| {
            let ok = b.card(&id).is_some_and(|c| {
                c.status == Status::Blocked
                    && c.human_qa.len() == 1
                    && c.human_qa[0].is_open()
                    && c.human_qa[0].q == want
            });
            Ok((ok, false))
        })
        .unwrap_or(true)
    }

    /// Put the app's question back on the card of a waiting request.
    fn restore_approval_card(&mut self, e: &ApprovalEntry) {
        let qa = am_core::board::HumanQa {
            q: e.question.clone(),
            asked_at: Some(now_iso()),
            from: Some("app".into()),
            options: e
                .options
                .iter()
                .map(|l| am_core::board::AskOption {
                    label: l.clone(),
                    detail: None,
                })
                .collect(),
            ..Default::default()
        };
        let e2 = e.clone();
        let res = with_board(&self.layout, |b| {
            if let Some(c) = b.card_mut(&e2.card) {
                c.status = Status::Blocked;
                c.human_qa = vec![qa.clone()];
            } else {
                let mut extra = serde_json::Map::new();
                extra.insert("source".into(), json!(format!("automation:{}", e2.target)));
                b.cards.push(am_core::board::Card {
                    id: e2.card.clone(),
                    title: e2.title.clone(),
                    status: Status::Blocked,
                    assignee: Some(LEAD_ID.into()),
                    priority: Some(json!(2)),
                    deps: vec![],
                    human_qa: vec![qa.clone()],
                    prd: None,
                    extra,
                });
            }
            Ok(((), true))
        });
        self.note_err("floor.file_write", None, "restore an approval card", res);
        self.fault(
            "approval.card_restored",
            None,
            format!(
                "the question on {} was changed or removed; the app put its own text back, read it and answer again",
                e.card
            ),
        );
        self.board.last_raw = None;
        self.scan_board();
    }

    /// Each scan: a waiting request whose card was changed, answered or removed by someone else
    /// gets its question back, so what the user reads is what is carried out (M8-3).
    pub(crate) fn reconcile_approval_cards(&mut self) {
        let entries = self.automations.approvals.entries.clone();
        for e in entries {
            if !self.approval_card_intact(&e) {
                self.restore_approval_card(&e);
            }
        }
    }

    /// Called by `AnswerAsk` after the answer is saved on the card. Carries out Allow, Refuse,
    /// Deliver or Drop. Returns whether the card belonged to an approval.
    pub(crate) fn approval_answered(&mut self, card: &str, chosen: &[usize]) -> bool {
        if self.automations.approvals.by_card(card).is_none() {
            return false;
        }
        let Some(&opt) = chosen.first() else {
            return true; // free text only: it stays waiting
        };
        if opt > 1 {
            return true;
        }
        let Some(entry) = self.automations.approvals.take(card) else {
            return true;
        };
        self.save_approvals();
        let allow = opt == 0;
        self.decide(entry, allow);
        {
            let res = self.automations.persist();
            self.note_err(
                "approval.save_list",
                None,
                "save missions after an approval",
                res,
            )
        };
        true
    }

    fn decide(&mut self, entry: ApprovalEntry, allow: bool) {
        let now = chrono::Utc::now();
        let local = now.with_timezone(&Local);
        let mut result = ConnResult::new(
            &entry.request_id,
            op_name(entry.kind),
            if allow {
                ResultStatus::Applied
            } else {
                ResultStatus::Refused
            },
        );
        if !allow {
            result.reason = Some("the user refused it".into());
        }
        let mut what = String::new();
        match entry.kind {
            EntryKind::Hold => {
                self.decide_hold(&entry, allow);
                return;
            }
            EntryKind::MissionAdd => {
                result.mission_id = Some(entry.target.clone());
                if let Some(m) = self.automations.store.mission_mut(&entry.target) {
                    what = format!("mission \"{}\"", m.label);
                    if allow {
                        m.approval = Approval::Approved;
                        m.next_due_at = fmt_time(next_due(&m.schedule, local).with_timezone(&Utc));
                    } else {
                        m.approval = Approval::Refused;
                        m.refused_at = Some(fmt_time(now));
                    }
                }
            }
            EntryKind::WebhookAdd => {
                result.webhook_id = Some(entry.target.clone());
                let port = self.automations.port();
                if let Some(w) = self.automations.store.webhook_mut(&entry.target) {
                    what = format!("webhook \"{}\"", w.name);
                    result.url = Some(w.url(port));
                    if allow {
                        w.approval = Approval::Approved;
                    } else {
                        w.approval = Approval::Refused;
                        w.refused_at = Some(fmt_time(now));
                    }
                }
            }
            EntryKind::MissionEdit => {
                result.mission_id = Some(entry.target.clone());
                if let Some(m) = self.automations.store.mission_mut(&entry.target) {
                    what = format!("the edit of mission \"{}\"", m.label);
                    if allow {
                        if let Ok(req) = am_core::connreq::parse_request(&entry.raw) {
                            if let ConnOp::MissionEdit { patch, .. } = req.op {
                                if let Err(e) = m.apply(&patch, local) {
                                    result.status = ResultStatus::Refused;
                                    result.reason = Some(e.to_string());
                                }
                            }
                        }
                    }
                }
            }
            EntryKind::WebhookEdit => {
                result.webhook_id = Some(entry.target.clone());
                let port = self.automations.port();
                if let Some(w) = self.automations.store.webhook_mut(&entry.target) {
                    what = format!("the edit of webhook \"{}\"", w.name);
                    result.url = Some(w.url(port));
                    if allow {
                        if let Ok(req) = am_core::connreq::parse_request(&entry.raw) {
                            if let ConnOp::WebhookEdit { patch, .. } = req.op {
                                if let Err(e) = w.apply(&patch) {
                                    result.status = ResultStatus::Refused;
                                    result.reason = Some(e.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        self.automations.mark_dirty();
        let is_webhook = matches!(entry.kind, EntryKind::WebhookAdd | EntryKind::WebhookEdit);
        self.log(
            if is_webhook {
                EventKind::Webhook
            } else {
                EventKind::Mission
            },
            None,
            json!({ "action": if result.status == ResultStatus::Applied { "approve" } else { "refuse" },
                    "target": entry.target, "request": entry.request_id, "card": entry.card }),
        );
        self.write_conn_result(LEAD_ID, &result);
        let verdict = if result.status == ResultStatus::Applied {
            "allowed"
        } else {
            "refused"
        };
        self.send_app_note(
            LEAD_ID,
            &format!("Request {} {verdict}", entry.request_id),
            &format!(
                "The user {verdict} {what} (request {}). The result file connections/results/{}.json is updated.",
                entry.request_id, entry.request_id
            ),
        );
    }

    /// Deliver or Drop a held webhook call.
    fn decide_hold(&mut self, entry: &ApprovalEntry, deliver: bool) {
        let Some(w) = self.automations.store.webhook(&entry.target).cloned() else {
            self.close_app_card(&entry.card, "The webhook no longer exists");
            return;
        };
        if deliver {
            let body = entry.body.clone().unwrap_or_default();
            match self.deliver_webhook_call(&w, &entry.card, &body) {
                Ok(()) => {
                    self.log(
                        EventKind::Webhook,
                        None,
                        json!({ "action": "deliver", "webhook": w.id, "card": entry.card }),
                    );
                    {
                        let res = self.board_set_status(&entry.card, Status::Todo, None);
                        self.note_err("board.card_move", None, "move the approval card", res)
                    };
                }
                Err(e) => {
                    self.log(
                        EventKind::Webhook,
                        None,
                        json!({ "action": "drop", "webhook": w.id, "card": entry.card, "reason": e }),
                    );
                    {
                        let res = self.board_set_status(
                            &entry.card,
                            Status::Done,
                            Some(format!("not delivered: {e}")),
                        );
                        self.note_err("board.card_move", None, "move the approval card", res)
                    };
                }
            }
        } else {
            self.log(
                EventKind::Webhook,
                None,
                json!({ "action": "drop", "webhook": w.id, "card": entry.card, "by": "user" }),
            );
            {
                let res = self.board_set_status(
                    &entry.card,
                    Status::Done,
                    Some("dropped by the user".into()),
                );
                self.note_err("board.card_move", None, "move the approval card", res)
            };
            if let Some(wm) = self.automations.store.webhook_mut(&w.id) {
                // The call was recorded as held; show how it ended.
                if let Some(c) = wm
                    .calls
                    .iter_mut()
                    .find(|c| c.card.as_deref() == Some(&entry.card))
                {
                    c.outcome = CallOutcome::DroppedByUser;
                }
                if let Some(c) = wm
                    .last_call
                    .as_mut()
                    .filter(|c| c.card.as_deref() == Some(&entry.card))
                {
                    c.outcome = CallOutcome::DroppedByUser;
                }
            }
            self.automations.mark_dirty();
        }
        {
            let res = self.automations.persist();
            self.note_err(
                "approval.save_list",
                None,
                "save missions after an approval",
                res,
            )
        };
    }

    /// Set a card's status and, when given, its free-text `result` field.
    pub(crate) fn board_set_status(
        &mut self,
        card: &str,
        status: Status,
        result: Option<String>,
    ) -> Result<(), String> {
        self.board_set(card, status, result, None)
    }

    pub(crate) fn board_set(
        &mut self,
        card: &str,
        status: Status,
        result: Option<String>,
        assignee: Option<String>,
    ) -> Result<(), String> {
        with_board(&self.layout, |b| {
            let Some(c) = b.card_mut(card) else {
                return Ok(((), false));
            };
            c.status = status;
            if let Some(a) = assignee {
                c.assignee = Some(a);
            }
            if let Some(r) = result {
                c.extra.insert("result".into(), json!(r));
            }
            Ok(((), true))
        })
        .map_err(|e| e.to_string())?;
        self.scan_board();
        Ok(())
    }

    /// Drop the waiting entries of an automation that was removed or decided another way.
    pub(crate) fn cancel_approvals_for(&mut self, target: &str, why: &str) {
        let cards: Vec<String> = self
            .automations
            .approvals
            .for_target(target)
            .iter()
            .map(|e| e.card.clone())
            .collect();
        if cards.is_empty() {
            return;
        }
        self.automations
            .approvals
            .entries
            .retain(|e| e.target != target);
        self.save_approvals();
        for c in cards {
            self.close_app_card(&c, why);
        }
    }

    /// The user's "Ask me first" / "No approval" switch (a command is not in `api.rs` yet).
    pub fn set_automation_approval(&mut self, setting: ApprovalSetting) {
        let app_json = self.automations.app_json.clone();
        let folder = self.automations.folder.clone();
        // S11: the UI thread also writes this file (the suggestions window's place); the guard
        // covers the load, the change and the save, and nothing else (it is not re-entrant).
        let saved = {
            let _app_json = am_core::appstate::lock_app_json();
            let mut st = am_core::appstate::AppState::load(&app_json).unwrap_or_default();
            st.set_approval(&folder, setting);
            st.save(&app_json)
        };
        match saved {
            Ok(()) => {
                self.automations.approval = setting;
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "automationApproval", "value": match setting {
                        ApprovalSetting::Ask => "ask", ApprovalSetting::None => "none" } }),
                );
            }
            Err(e) => self.fault(
                "approval.save_setting",
                None,
                format!("cannot save the approval setting: {e}"),
            ),
        }
    }

    /// Entries still waiting (for the Ask me screen and tests).
    pub fn approvals_waiting(&self) -> Vec<ApprovalEntry> {
        self.automations.approvals.entries.clone()
    }
}

fn op_name(k: EntryKind) -> &'static str {
    match k {
        EntryKind::MissionAdd => "mission.add",
        EntryKind::MissionEdit => "mission.edit",
        EntryKind::WebhookAdd => "webhook.add",
        EntryKind::WebhookEdit => "webhook.edit",
        EntryKind::Hold => "hold",
    }
}
