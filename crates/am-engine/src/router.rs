//! Message router: outbox files to inboxes, `broadcast`, hop limit, `done` from temps.

use crate::floor::Floor;
use crate::protocol::MAX_HOPS;
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::message::{self, MessageDraft};
use am_core::registry::slugify;
use am_core::{Act, Message};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Address of messages the app itself sends (not an agent).
pub const APP_SENDER: &str = "agent-monitor";
pub const USER_SENDER: &str = "user";

/// An agent's message whose attachments are being copied (milestone 6). The outbox file stays
/// where it is until the copies are done; `Composer::route_pending` keeps a scan from starting it
/// twice.
pub(crate) struct PendingRoute {
    pub sender: String,
    pub path: PathBuf,
    pub draft: MessageDraft,
    pub recipients: Vec<String>,
    /// One pre-drawn message id per recipient: the copies live in `attachments\<id>\`.
    pub msg_ids: Vec<String>,
    pub hops: u32,
    pub is_temp_done: bool,
}

impl Floor {
    /// Deliver everything waiting in the outboxes.
    pub(crate) fn route_outboxes(&mut self) {
        let senders: Vec<String> = self.registry.agents.iter().map(|a| a.id.clone()).collect();
        for sender in senders {
            if self.teardowns.is_tearing_down(&sender) {
                continue;
            }
            for path in message::pending_outbox(&self.layout, &sender) {
                if self.registry.get(&sender).is_none() || self.teardowns.is_tearing_down(&sender) {
                    break; // a temp tearing down / torn down by its own `done`
                }
                self.route_file(&sender, &path);
            }
        }
    }

    fn route_file(&mut self, sender: &str, path: &Path) {
        if self.composer.route_pending(path) {
            return; // its attachments are being copied
        }
        // S2: the assistant's file is measured before it is read.
        if self.assist_outbox_too_large(sender, path) {
            return;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        // The meeting assistant's answers (and anything it should not send) are taken in or
        // refused by `assist_intake.rs`; they have no subject, so they must not reach `parse`.
        if self.assist_intake_route(sender, path, &text) {
            return;
        }
        let draft = match MessageDraft::parse(&text) {
            Ok(d) => d,
            Err(e) => {
                // A file still being written fails to parse; retry for a moment before giving up.
                if file_age(path) < Duration::from_millis(1500) {
                    return;
                }
                self.fail(sender, path, &e.to_string());
                return;
            }
        };
        let is_temp_done =
            draft.act == Act::Done && self.registry.get(sender).is_some_and(|r| r.is_temp);
        // An AI-job temp's `done` is consumed: no chat post, nobody woken (M27). The result is
        // the job's `out.md`, read when the teardown ends.
        if is_temp_done && self.ai_job_owns(sender) {
            self.ai_job_on_done(sender);
            return;
        }

        if am_core::chat::is_user_address(&draft.to) {
            // A post for the user: no inbox file, nobody is woken (milestone 7).
            let hops = match self.hops_for(sender, &draft) {
                Ok(h) => h,
                Err(reason) => {
                    self.fail(sender, path, &reason);
                    return;
                }
            };
            if is_temp_done {
                self.teardown_start(
                    sender,
                    "done",
                    crate::teardown::TeardownOnDone::DoneToChat {
                        path: path.to_path_buf(),
                        draft,
                        hops,
                    },
                );
                return;
            }
            self.chat_from_agent(sender, path, draft, hops, false);
            return;
        }

        let recipients = match self.resolve(sender, &draft.to) {
            Ok(r) => r,
            Err(reason) => {
                // A temp that reports `done` to an unknown address still reports to its parent.
                if is_temp_done {
                    let fallback = self
                        .registry
                        .get(sender)
                        .and_then(|r| r.parent.clone())
                        .filter(|p| self.registry.get(p).is_some_and(|a| !a.archived))
                        .unwrap_or_else(|| LEAD_ID.to_owned());
                    vec![fallback]
                } else {
                    self.fail(sender, path, &reason);
                    return;
                }
            }
        };
        let hops = match self.hops_for(sender, &draft) {
            Ok(h) => h,
            Err(reason) => {
                self.fail(sender, path, &reason);
                return;
            }
        };

        // The id comes from the outbox file, so a restart that finds the same file again derives
        // the same ids and does not deliver twice (H3a).
        let msg_ids: Vec<String> = recipients
            .iter()
            .map(|rcpt| derived_message_id(sender, path, rcpt))
            .collect();
        if is_temp_done {
            self.teardown_start(
                sender,
                "done",
                crate::teardown::TeardownOnDone::DoneToAgents {
                    path: path.to_path_buf(),
                    draft,
                    recipients,
                    msg_ids,
                    hops,
                },
            );
            return;
        }
        let route = PendingRoute {
            sender: sender.to_owned(),
            path: path.to_path_buf(),
            draft,
            recipients,
            msg_ids,
            hops,
            is_temp_done: false,
        };
        if route.draft.attachments.is_empty() {
            self.finish_route(route, None);
        } else {
            let refs = route.draft.attachments.clone();
            // The outbox file stays until the copies are done; a refusal moves it to `.failed`.
            self.start_route_copies(route, &refs);
        }
    }

    /// Deliver a temp's deferred `done` message after its process and worktree have been torn down.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn deliver_teardown_agents(
        &mut self,
        sender: &str,
        path: PathBuf,
        mut draft: MessageDraft,
        recipients: Vec<String>,
        msg_ids: Vec<String>,
        hops: u32,
        note: &str,
    ) {
        draft.body = format!("{}\n\n---\n[Agent Monitor] {}", draft.body.trim_end(), note);
        let mut live_recipients = Vec::new();
        let mut live_ids = Vec::new();
        for (rcpt, mid) in recipients.into_iter().zip(msg_ids) {
            if self.registry.get(&rcpt).is_some_and(|a| !a.archived)
                && !self.teardowns.is_tearing_down(&rcpt)
            {
                live_recipients.push(rcpt);
                live_ids.push(mid);
            }
        }
        if live_recipients.is_empty() && self.registry.get(LEAD_ID).is_some() {
            let mid = derived_message_id(sender, &path, LEAD_ID);
            live_recipients.push(LEAD_ID.to_owned());
            live_ids.push(mid);
        }
        if live_recipients.is_empty() {
            self.fail_quiet(sender, &path, "no recipient available");
            self.teardown_delivery_finished(sender);
            return;
        }
        let route = PendingRoute {
            sender: sender.to_owned(),
            path,
            draft,
            recipients: live_recipients,
            msg_ids: live_ids,
            hops,
            is_temp_done: true,
        };
        if route.draft.attachments.is_empty() {
            self.finish_route(route, None);
        } else {
            let refs = route.draft.attachments.clone();
            self.start_route_copies(route, &refs);
        }
    }

    /// The attachment copies of an agent's message are done: deliver it.
    pub(crate) fn finish_route_copies(
        &mut self,
        route: PendingRoute,
        res: Result<Vec<Vec<am_core::attachment::Attachment>>, String>,
    ) {
        match res {
            Ok(atts) => self.finish_route(route, Some(atts)),
            Err(why) => self.route_fail(&route, &why),
        }
    }

    /// The message cannot be sent (a refused or failed attachment): the outbox file goes to
    /// `outbox\.failed\` with the reason, nothing is delivered and no copy stays.
    pub(crate) fn route_fail(&mut self, route: &PendingRoute, reason: &str) {
        for (r, id) in route.recipients.iter().zip(&route.msg_ids) {
            self.delete_copies(r, id);
        }
        if route.is_temp_done {
            self.fail_quiet(&route.sender, &route.path, reason);
        } else {
            self.fail(&route.sender, &route.path, reason);
        }
        if route.is_temp_done {
            self.teardown_delivery_finished(&route.sender);
        }
    }

    fn finish_route(
        &mut self,
        route: PendingRoute,
        atts: Option<Vec<Vec<am_core::attachment::Attachment>>>,
    ) {
        let PendingRoute {
            sender,
            path,
            mut draft,
            recipients,
            msg_ids,
            hops,
            is_temp_done,
        } = route;
        let sender = sender.as_str();
        let path = path.as_path();
        if draft.delivery == am_core::queue::Delivery::Now && !Self::may_steer(sender) {
            self.log_steer_denied(sender, &draft.to, &draft);
            draft.delivery = am_core::queue::Delivery::Idle;
        }
        let mut first: Option<Message> = None;
        for (i, rcpt) in recipients.iter().enumerate() {
            let mut msg = message::stamp(&draft, sender, rcpt, hops);
            msg.id = msg_ids[i].clone();
            if let Some(a) = atts.as_ref().and_then(|a| a.get(i)) {
                msg.attachments = a.clone();
            }
            // A message with this id was already delivered (the app was killed before it filed
            // the outbox file): file it, do not deliver or wake again (H3a).
            if let Some(done) = self.delivered_copy(rcpt, &msg.id) {
                if first.is_none() {
                    first = Some(done);
                }
                continue;
            }
            match self.deliver(&mut msg) {
                Ok(()) => {
                    if first.is_none() {
                        first = Some(msg);
                    }
                }
                Err(e) => self.fault(
                    "router.deliver",
                    None,
                    format!("cannot deliver to {rcpt}: {e}"),
                ),
            }
        }
        let Some(mut sent) = first else {
            if is_temp_done {
                self.fail_quiet(sender, path, "delivery failed");
            } else {
                self.fail(sender, path, "delivery failed");
            }
            // L1: the temp is ended either way, so a failed delivery cannot keep a dead temp
            // counted against the cap.
            if is_temp_done {
                self.teardown_delivery_finished(sender);
            }
            return;
        };
        if recipients.len() > 1 {
            sent.to = draft.to.clone();
        }
        if draft.act == Act::Done {
            // Shown once in Done reports; written before the outbox file moves (F17.6).
            let first_atts = atts
                .as_ref()
                .and_then(|a| a.first())
                .cloned()
                .unwrap_or_default();
            self.chat_mirror_done(sender, &recipients, &sent, &first_atts);
        }
        if message::mark_sent(&self.layout, sender, path, &sent).is_err() {
            // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
            let _ = std::fs::remove_file(path);
        } else {
            self.index_upsert(sender, &sent, crate::api::DeliveryStatus::Sent);
        }
        self.on_outbox_routed(
            sender,
            &draft.to,
            draft.act,
            &draft.subject,
            &draft.body,
            draft.in_reply_to.as_deref(),
        );
        if is_temp_done {
            for rcpt in &recipients {
                self.reconcile_inbox(rcpt);
            }
            self.teardown_delivery_finished(sender);
        }
    }

    /// The message `id` for `recipient` when it is already in the inbox, `.done` or `.cancelled`.
    fn delivered_copy(&self, recipient: &str, id: &str) -> Option<Message> {
        let a = self.layout.agent(recipient);
        [a.inbox(), a.inbox_done(), a.inbox_cancelled()]
            .iter()
            .map(|d| d.join(format!("{id}.json")))
            .find(|p| p.is_file())
            .and_then(|p| message::read_message(&p).ok())
    }

    /// Write one message into the receiver's inbox and tell the index, the log and the UI.
    pub(crate) fn deliver(&mut self, msg: &mut Message) -> am_core::Result<()> {
        message::write_inbox(&self.layout, msg)?;
        self.log(
            EventKind::Message,
            Some(&msg.from.clone()),
            json!({ "id": msg.id, "from": msg.from, "to": msg.to, "act": msg.act.as_str(),
                    "subject": msg.subject, "work": msg.work }),
        );
        self.index_upsert(&msg.to, msg, crate::index::inbox_status(msg));
        self.emit(crate::api::EngineEvent::Message(msg.clone()));
        Ok(())
    }

    /// A bad outbox file moves to `.failed` with its reason (also used by the chat).
    pub(crate) fn fail_outbox(&mut self, sender: &str, path: &Path, reason: &str) {
        self.fail(sender, path, reason);
    }

    fn fail(&mut self, sender: &str, path: &Path, reason: &str) {
        let moved = self.fail_quiet(sender, path, reason);
        if !moved {
            return; // the file is still in outbox/ (locked?): a bounce now would repeat every tick
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.bounce_to_sender(sender, &name, reason);
    }

    /// Like `fail`, without telling the sender (a temp that is being torn down).
    fn fail_quiet(&mut self, sender: &str, path: &Path, reason: &str) -> bool {
        let res = message::mark_failed(&self.layout, sender, path, reason);
        let moved = res.is_ok();
        self.note_err("router.file", None, "mark an outbox message failed", res);
        self.log(
            EventKind::Message,
            Some(sender),
            json!({ "failed": true, "file": path.file_name().map(|n| n.to_string_lossy().into_owned()), "reason": reason }),
        );
        moved
    }

    /// Tell `sender` that its outbox message `file` was not delivered, so it wakes up and can fix
    /// and re-send. Never bounces to the app itself, an unknown or archived agent, or an agent
    /// whose queue is full (no bounce loops).
    pub(crate) fn bounce_to_sender(&mut self, sender: &str, file: &str, reason: &str) {
        if sender == APP_SENDER || sender == "app" || sender == USER_SENDER {
            return;
        }
        match self.registry.get(sender) {
            Some(a) if !a.archived => {}
            _ => return,
        }
        let full = self
            .rts
            .get(sender)
            .is_some_and(|rt| rt.queue.open_count() >= am_core::queue::QUEUE_CAP);
        if full {
            return;
        }
        self.send_app_message(
            sender,
            &format!("Outbox message failed: {file}"),
            &format!(
                "Your outbox message `{file}` was NOT delivered.
Reason: {reason}

{} The failed file is kept in outbox/.failed/.",
                bounce_advice(reason)
            ),
        );
    }

    /// Resolve the `to` field to agent ids.
    pub(crate) fn resolve(&self, sender: &str, to: &str) -> Result<Vec<String>, String> {
        let t = to.trim();
        if t.eq_ignore_ascii_case("broadcast") {
            let all: Vec<String> = self
                .registry
                .agents
                .iter()
                .filter(|a| !a.archived && a.id != sender && !self.teardowns.is_tearing_down(&a.id))
                .map(|a| a.id.clone())
                .collect();
            return if all.is_empty() {
                Err("broadcast has no recipients".into())
            } else {
                Ok(all)
            };
        }
        let lower = t.to_ascii_lowercase();
        let id = if matches!(lower.as_str(), "lead" | "orchestrator") {
            LEAD_ID.to_owned()
        } else if self.registry.get(&lower).is_some() {
            lower
        } else if let Some(a) = self
            .registry
            .agents
            .iter()
            .find(|a| slugify(&a.name) == slugify(t))
        {
            a.id.clone()
        } else {
            let known: Vec<&str> = self.registry.agents.iter().map(|a| a.id.as_str()).collect();
            return Err(format!(
                "unknown recipient `{t}`; known agents: {}",
                known.join(", ")
            ));
        };
        match self.registry.get(&id) {
            None => Err(format!("unknown recipient `{t}`")),
            Some(a) if a.archived => Err(format!("recipient `{id}` is archived")),
            Some(a) if self.teardowns.is_tearing_down(&a.id) => {
                Err(format!("recipient `{id}` is tearing down"))
            }
            Some(_) if id == sender => Err("cannot send a message to yourself".into()),
            Some(_) => Ok(vec![id]),
        }
    }

    /// `hops` of a reply is the hops of the message it answers plus one.
    fn hops_for(&self, sender: &str, draft: &MessageDraft) -> Result<u32, String> {
        let mut hops = 1;
        if let Some(rid) = &draft.in_reply_to {
            let found = message::list_inbox(&self.layout, sender)
                .unwrap_or_default()
                .into_iter()
                .chain(message::list_inbox_done(&self.layout, sender).unwrap_or_default())
                .find(|m| &m.id == rid);
            if let Some(m) = found {
                hops = m.hops + 1;
            }
        }
        if hops > MAX_HOPS {
            return Err(format!(
                "hop limit {MAX_HOPS} reached: this reply chain is too long"
            ));
        }
        Ok(hops)
    }

    /// A message from the app itself (for example "your temp was stopped").
    pub(crate) fn send_app_message(&mut self, to: &str, subject: &str, body: &str) {
        let draft = MessageDraft {
            to: to.to_owned(),
            act: Act::Inform,
            subject: subject.to_owned(),
            body: body.to_owned(),
            work: None,
            in_reply_to: None,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
        };
        if self.registry.get(to).is_none() {
            return;
        }
        let mut msg = message::stamp(&draft, APP_SENDER, to, 1);
        {
            let res = self.deliver(&mut msg);
            self.note_err("router.deliver", None, "deliver an app message", res)
        };
    }
}

fn file_age(p: &Path) -> Duration {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .unwrap_or(Duration::from_secs(3600))
}

/// A message id for the message made from `outbox_file` for `recipient`: the file's time and a
/// hash of sender, name, bytes and recipient. The same file always gives the same id; a file
/// written again later under the same name has another time, so it gets another id. When the
/// file cannot be read a fresh id is used.
pub(crate) fn derived_message_id(sender: &str, outbox_file: &Path, recipient: &str) -> String {
    use sha2::{Digest, Sha256};
    let (Ok(bytes), Ok(meta)) = (std::fs::read(outbox_file), std::fs::metadata(outbox_file)) else {
        return message::new_id();
    };
    let Ok(mtime) = meta.modified() else {
        return message::new_id();
    };
    let at: chrono::DateTime<chrono::Utc> = mtime.into();
    let mut h = Sha256::new();
    h.update(sender.as_bytes());
    h.update([0]);
    h.update(
        outbox_file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
            .as_bytes(),
    );
    h.update([0]);
    h.update(&bytes);
    h.update([0]);
    h.update(recipient.as_bytes());
    h.update(at.timestamp_nanos_opt().unwrap_or(0).to_le_bytes());
    let hex: String = h
        .finalize()
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{}-{hex}", at.format("%Y-%m-%dT%H-%M-%S-%3fZ"))
}

/// What the sender should do next, by the kind of failure (so a bounce never invites a resend
/// loop for a queue-full or hop-limit failure).
pub(crate) fn bounce_advice(reason: &str) -> &'static str {
    if reason.contains("bad message JSON") || reason.contains("JSON") {
        "Fix the JSON (escape backslashes in paths, or use forward slashes) and write a new file to your outbox/."
    } else if reason.contains("is full") {
        "The recipient is busy and its queue is full. Do NOT resend right away: wait a while, or send it to someone else."
    } else if reason.contains("hop limit") {
        "This reply chain is too long. Start a new message without `in_reply_to` instead of replying again."
    } else {
        "Fix the reported problem and write a new, valid file to your outbox/ (only if the problem can be fixed)."
    }
}

#[cfg(test)]
mod advice_tests {
    use super::bounce_advice;

    #[test]
    fn advice_is_tailored_by_failure_kind() {
        assert!(bounce_advice("bad message JSON: x").contains("escape backslashes"));
        let full =
            bounce_advice("the queue of `a` is full (100 items); the message was not delivered");
        assert!(full.contains("Do NOT resend") && !full.contains("escape backslashes"));
        assert!(
            bounce_advice("hop limit 8 reached: this reply chain is too long")
                .contains("without `in_reply_to`")
        );
        assert!(bounce_advice("unknown recipient `x`").contains("Fix the reported problem"));
    }
}
