//! The shared chat in the engine (milestone 7, plan-m7.md sections 2.2 to 2.9; F17.1 to F17.9).
//!
//! `Chat` is owned by `Floor` and holds the posts of `chat\posts.jsonl`. The app is the only
//! writer of that folder. What lives here:
//! - user posts (`ChatPost`): addressing, one inbox message per recipient (so one queue item each),
//!   attachments copied once into `chat\attachments\<post id>\` and hard-linked per agent;
//! - agent posts (`to: "user"` in an outbox file): a post, no inbox file, nobody woken;
//! - the `done` mirror: every `done` message is shown once in Done reports;
//! - questions: a card question is one post (`chat_sync_asks`), an answer goes through the one
//!   card path; a question with no card is closed by the first reply or by "Dismiss";
//! - read markers, unread counts, paging, the 30 day sweep of attachment copies.

use crate::api::*;
use crate::floor::Floor;
use crate::router::USER_SENDER;
use am_core::attachment::{Attachment, AttachmentKind, AttachmentRef};
use am_core::chat::{AskRef, ChatBox, ChatStore, DeliveryRef, Post, Tag, RESERVED_NAMES, USER};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::message::{self, MessageDraft};
use am_core::{Act, Message};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often the 30 day sweep of attachment copies runs.
const SWEEP_EVERY: Duration = Duration::from_secs(600);
/// Rows of a page when the UI asks for none.
const DEFAULT_PAGE: usize = 100;
const MAX_PAGE: usize = 500;

#[derive(Default)]
pub(crate) struct Chat {
    pub(crate) store: ChatStore,
    last_sweep: Option<Instant>,
    /// The last state sent for each card question post (a change sends the post again).
    pub(crate) q_states: HashMap<String, QuestionState>,
    /// Card question posts written by the last sync, sent once the board view is current.
    pub(crate) fresh: Vec<String>,
}

impl Chat {
    pub(crate) fn load(layout: &am_core::FloorLayout) -> Chat {
        Chat {
            store: ChatStore::load(layout),
            ..Default::default()
        }
    }

    pub(crate) fn unread(&self) -> ChatUnread {
        let u = self.store.unread();
        ChatUnread {
            you: u.you,
            reports: u.reports,
        }
    }
}

/// A post whose attachment copies are being made on a helper thread.
pub(crate) enum ChatJob {
    /// A post by the user, to be delivered to `recipients`.
    User {
        post: Post,
        recipients: Vec<String>,
        /// Message id an agent's question carried (`in_reply_to` of the message it gets).
        reply_msg: Option<String>,
        reply_to_agent: Option<String>,
        /// The open question this reply closes.
        close: Option<String>,
    },
    /// A post an agent wrote to the user; the outbox file waits where it is.
    Agent {
        post: Post,
        sender: String,
        path: PathBuf,
        sent: Box<Message>,
        is_temp_done: bool,
    },
}

impl ChatJob {
    pub(crate) fn outbox_path(&self) -> Option<&std::path::Path> {
        match self {
            ChatJob::Agent { path, .. } => Some(path.as_path()),
            _ => None,
        }
    }
    fn post_id(&self) -> &str {
        match self {
            ChatJob::User { post, .. } | ChatJob::Agent { post, .. } => &post.id,
        }
    }
}

type CopyOut = Result<Vec<Vec<Attachment>>, String>;

pub(crate) fn first_line(text: &str, max: usize) -> String {
    let l = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    l.chars().take(max).collect()
}

impl Floor {
    // ---- helpers ------------------------------------------------------------------------------

    pub(crate) fn chat_name(&self, id: &str) -> String {
        if id == USER {
            return "You".into();
        }
        self.registry
            .get(id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| id.to_owned())
    }

    pub(crate) fn chat_refuse(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.log(EventKind::ChatRefused, None, json!({ "reason": reason }));
        self.emit(EngineEvent::Chat(ChatEvent::Refused { reason }));
    }

    pub(crate) fn chat_emit_unread(&self) {
        self.emit(EngineEvent::Chat(ChatEvent::Unread(self.chat.unread())));
    }

    /// Reserved names kept by agents of an older floor: the reserved meaning wins; say so once.
    pub(crate) fn chat_warn_reserved(&self) {
        for a in &self.registry.agents {
            if a.id != LEAD_ID && RESERVED_NAMES.contains(&a.id.as_str()) {
                self.log(
                    EventKind::Settings,
                    Some(&a.id),
                    json!({ "warning": "agent name is reserved by the chat; messages to it go to the chat or the orchestrator; rename the agent" }),
                );
            }
        }
    }

    /// The id of a post that an id names: a post id, a routed message that a post mirrors, or a
    /// message that carries `chatPost`.
    pub(crate) fn chat_resolve(&self, id: &str) -> Option<String> {
        if self.chat.store.get(id).is_some() {
            return Some(id.to_owned());
        }
        if let Some(p) = self.chat.store.find_by_message(id) {
            return Some(p.id.clone());
        }
        let idx = self.index.lock().unwrap();
        idx.values()
            .flat_map(|l| l.iter())
            .find(|r| r.message.id == id)
            .and_then(|r| r.message.chat_post.clone())
            .filter(|pid| self.chat.store.get(pid).is_some())
    }

    pub(crate) fn card_ask_view(&self, a: &AskRef) -> Option<&AskView> {
        self.board.last_view.as_ref()?.asks.iter().find(|x| {
            x.source == AskSource::Card
                && x.card == a.card
                && x.asked_at.as_deref().unwrap_or("") == a.asked_at
        })
    }

    pub(crate) fn question_state(&self, p: &Post) -> Option<QuestionState> {
        if p.tag != Tag::Question || !p.in_you() {
            return None;
        }
        if let Some(a) = &p.ask {
            if self.board.last_view.is_none() {
                return Some(QuestionState::Open);
            }
            return Some(match self.card_ask_view(a) {
                None => QuestionState::CardRemoved,
                Some(x) if x.is_open() => QuestionState::Open,
                Some(_) => QuestionState::Answered,
            });
        }
        Some(match self.chat.store.closed(&p.id) {
            None => QuestionState::Open,
            Some(c) if c.by.is_some() => QuestionState::Answered,
            Some(_) => QuestionState::Dismissed,
        })
    }

    pub(crate) fn delivery_state(
        &self,
        agent: &str,
        msg: &str,
    ) -> (PostDeliveryState, Option<String>) {
        let status = {
            let idx = self.index.lock().unwrap();
            idx.get(agent)
                .and_then(|l| {
                    l.iter()
                        .find(|r| r.message.id == msg && r.status != DeliveryStatus::Sent)
                })
                .map(|r| r.status)
        };
        match status {
            Some(DeliveryStatus::Cancelled) => (PostDeliveryState::Cancelled, None),
            Some(DeliveryStatus::WakePending | DeliveryStatus::Batched) => {
                let failed = self
                    .rts
                    .get(agent)
                    .and_then(|rt| {
                        rt.queue.items.iter().find(|i| {
                            i.message_ids.iter().any(|m| m == msg)
                                && i.state == am_core::queue::ItemState::Failed
                        })
                    })
                    .map(|i| i.error.clone().unwrap_or_default());
                match failed {
                    Some(why) => (PostDeliveryState::Failed, Some(why)),
                    None => (PostDeliveryState::Queued, None),
                }
            }
            // Handled, Sent, or a record that is gone: it was delivered.
            _ => (PostDeliveryState::Delivered, None),
        }
    }

    pub(crate) fn post_view(&self, p: &Post) -> PostView {
        let you_mark = self.chat.store.marker(ChatBox::You);
        let rep_mark = self.chat.store.marker(ChatBox::Reports);
        let newer = |m: Option<&str>| m.is_none_or(|m| p.id.as_str() > m);
        let unread = (p.in_you() && !p.from_user() && newer(you_mark))
            || (p.in_reports() && !p.in_you() && newer(rep_mark));
        let mut deliveries: Vec<PostDelivery> = p
            .deliveries
            .iter()
            .map(|d| {
                let (state, reason) = self.delivery_state(&d.agent, &d.message);
                PostDelivery {
                    agent: d.agent.clone(),
                    name: self.chat_name(&d.agent),
                    state,
                    reason,
                }
            })
            .collect();
        if p.from_user() {
            for t in p.to.iter().filter(|t| *t != "all" && *t != USER) {
                if !p.deliveries.iter().any(|d| &d.agent == t) {
                    deliveries.push(PostDelivery {
                        agent: t.clone(),
                        name: self.chat_name(t),
                        state: PostDeliveryState::Failed,
                        reason: Some("could not be delivered".into()),
                    });
                }
            }
        }
        let ask = p
            .ask
            .as_ref()
            .and_then(|a| self.card_ask_view(a))
            .map(|x| AskRefView {
                card: x.card.clone(),
                index: x.index,
                options: x.options.clone(),
                recommended: x.recommended,
                multi: x.multi,
            });
        PostView {
            in_you: p.in_you(),
            in_reports: p.in_reports(),
            replies: self.chat.store.replies(&p.id),
            unread,
            unread_replies: self.chat.store.unread_in_thread(&p.id),
            question: self.question_state(p),
            ask,
            deliveries,
            expired: self.chat.store.is_expired(&p.id),
            post: p.clone(),
        }
    }

    pub(crate) fn emit_post(&self, id: &str) {
        if let Some(p) = self.chat.store.get(id) {
            self.emit(EngineEvent::Chat(ChatEvent::Post(self.post_view(p))));
        }
    }

    /// Append a post, log it and tell the UI.
    pub(crate) fn chat_append(&mut self, post: Post) -> bool {
        self.chat_append_with(post, true)
    }

    pub(crate) fn chat_append_with(&mut self, post: Post, announce: bool) -> bool {
        let id = post.id.clone();
        let data = json!({ "post": id, "from": post.from, "to": post.to, "tag": post.tag,
                           "attachments": post.attachments.len(), "thread": post.thread, "prd": post.prd_id });
        if let Err(e) = self.chat.store.append_post(&self.layout, post.clone()) {
            self.fault("chat.write", None, format!("cannot write the chat: {e}"));
            return false;
        }
        self.log(EventKind::ChatPost, Some(&post.from), data);
        if announce {
            self.emit_post(&id);
            self.chat_emit_unread();
        } else {
            self.chat.fresh.push(id);
        }
        true
    }

    // ---- user posts (M7-B04) ------------------------------------------------------------------

    /// The user's post: `to` empty is the orchestrator, `["all"]` the whole floor.
    pub(crate) fn chat_post(
        &mut self,
        to: Vec<String>,
        text: String,
        refs: Vec<AttachmentRef>,
        in_reply_to: Option<String>,
        chosen: Vec<usize>,
        prd_id: Option<String>,
    ) {
        if text.trim().is_empty() && refs.is_empty() && chosen.is_empty() {
            self.chat_refuse("nothing to send");
            return;
        }
        let target: Option<Post> = match in_reply_to.as_deref() {
            None => None,
            Some(id) => match self
                .chat_resolve(id)
                .and_then(|p| self.chat.store.get(&p).cloned())
            {
                Some(p) => Some(p),
                None => {
                    self.chat_refuse("the post you answer is gone");
                    return;
                }
            },
        };
        // A reply to a card question answers the card; the reply post follows from there.
        if let Some(tp) = target.as_ref().filter(|p| p.ask.is_some()) {
            if prd_id.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                self.chat_refuse("a card answer cannot target a PRD");
                return;
            }
            if !refs.is_empty() {
                self.chat_refuse("a card answer cannot carry attachments");
                return;
            }
            self.record_prompt_history("chat", &text);
            self.chat_answer_card(tp, &text, &chosen);
            return;
        }
        let validated_prd_id = if let Some(raw) = prd_id.as_deref().filter(|s| !s.trim().is_empty())
        {
            match self.resolve_targetable_prd(raw) {
                Ok((meta, _)) => Some(meta.id.clone()),
                Err(why) => {
                    self.chat_refuse(why);
                    return;
                }
            }
        } else {
            None
        };
        // Recipients.
        let whole_floor = to
            .iter()
            .any(|t| t.eq_ignore_ascii_case("all") || t.eq_ignore_ascii_case("broadcast"));
        let mut recipients: Vec<String> = vec![];
        if whole_floor {
            recipients = self
                .registry
                .agents
                .iter()
                .filter(|a| !a.archived)
                .map(|a| a.id.clone())
                .collect();
        } else if to.is_empty() {
            let default = target
                .as_ref()
                .and_then(|tp| {
                    if !tp.from_user() && tp.from != "app" {
                        Some(vec![tp.from.clone()])
                    } else if tp.from_user() {
                        Some(
                            tp.to
                                .iter()
                                .filter(|t| *t != "all" && *t != USER)
                                .cloned()
                                .collect::<Vec<_>>(),
                        )
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            recipients = default
                .into_iter()
                .filter(|id| self.registry.get(id).is_some_and(|a| !a.archived))
                .collect();
            if recipients.is_empty() {
                recipients.push(LEAD_ID.to_owned());
            }
        } else {
            for t in &to {
                match self.resolve(USER_SENDER, t) {
                    Ok(r) => recipients.extend(r),
                    Err(e) => {
                        self.chat_refuse(e);
                        return;
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        recipients.retain(|r| seen.insert(r.clone()));
        if recipients.is_empty() {
            self.chat_refuse("nobody to send to");
            return;
        }
        let mut post = Post::new(
            USER,
            "You",
            if whole_floor {
                vec!["all".into()]
            } else {
                recipients.clone()
            },
            Tag::Post,
            text.trim_end(),
        );
        post.subject = first_line(&text, 80);
        post.prd_id = validated_prd_id;
        let mut reply_msg = None;
        let mut reply_to_agent = None;
        let mut close = None;
        if let Some(tp) = &target {
            post.in_reply_to = Some(tp.id.clone());
            post.thread = Some(tp.thread_id().to_owned());
            post.work = tp.work.clone();
            if !tp.from_user() {
                reply_msg = tp.message.clone();
                reply_to_agent = Some(tp.from.clone());
            }
            if self.chat.store.is_open_question(tp) {
                close = Some(tp.id.clone());
            }
        }
        let job = ChatJob::User {
            post,
            recipients,
            reply_msg,
            reply_to_agent,
            close,
        };
        if refs.is_empty() {
            self.finish_chat_job(job, vec![]);
        } else {
            let id = job.post_id().to_owned();
            if let Err(why) = self.start_chat_copy(&refs, &id, job) {
                self.chat_refuse(why);
            }
        }
    }

    /// The copies of a post's attachments are done.
    pub(crate) fn finish_chat_copy(&mut self, job: ChatJob, res: CopyOut) {
        match res {
            Ok(mut recs) => {
                let atts = recs.pop().unwrap_or_default();
                self.finish_chat_job(job, atts);
            }
            Err(why) => {
                self.emit(EngineEvent::Chat(ChatEvent::CopyFailed {
                    reason: why.clone(),
                }));
                self.log(EventKind::ChatRefused, None, json!({ "reason": why }));
                if let ChatJob::Agent {
                    sender,
                    path,
                    is_temp_done,
                    ..
                } = job
                {
                    self.fail_outbox(&sender, &path, &why);
                    if is_temp_done {
                        self.teardown_delivery_finished(&sender);
                    }
                }
            }
        }
    }

    fn finish_chat_job(&mut self, job: ChatJob, atts: Vec<Attachment>) {
        match job {
            ChatJob::User {
                mut post,
                recipients,
                reply_msg,
                reply_to_agent,
                close,
            } => {
                post.attachments = atts.clone();
                let routed_body = if let Some(ref pid) = post.prd_id {
                    if let Some(meta) = self.prds.index.find(pid) {
                        let abs_path = self.layout.prd_file(&meta.id);
                        am_core::prd::format_prd_prompt_with_assets(
                            meta,
                            &abs_path,
                            &post.body,
                            self.prd_prompt_assets(&meta.id).as_deref(),
                        )
                    } else {
                        post.body.clone()
                    }
                } else {
                    post.body.clone()
                };
                for r in &recipients {
                    if self.registry.get(r).is_none() {
                        continue;
                    }
                    let draft = MessageDraft {
                        to: r.clone(),
                        act: Act::Request,
                        subject: post.subject.clone(),
                        body: routed_body.clone(),
                        work: post.work.clone(),
                        in_reply_to: if reply_to_agent.as_deref() == Some(r.as_str()) {
                            reply_msg.clone()
                        } else {
                            None
                        },
                        attachments: vec![],
                        delivery: am_core::queue::Delivery::Idle,
                    };
                    let mut msg = message::stamp(&draft, USER_SENDER, r, 1);
                    msg.chat_post = Some(post.id.clone());
                    msg.attachments = self.link_attachments(r, &msg.id, &atts);
                    match self.deliver(&mut msg) {
                        Ok(()) => {
                            post.deliveries.push(DeliveryRef {
                                agent: r.clone(),
                                message: msg.id.clone(),
                            });
                            self.reconcile_inbox(r);
                            self.try_wake_for_work(r, "user-chat", true);
                        }
                        Err(e) => {
                            self.delete_copies(r, &msg.id);
                            self.fault("chat.deliver", None, format!("cannot deliver to {r}: {e}"));
                        }
                    }
                }
                let id = post.id.clone();
                let body = post.body.clone();
                if !self.chat_append(post) {
                    return;
                }
                self.record_prompt_history("chat", &body);
                if let Some(q) = close {
                    self.chat_close_inner(&q, Some(&id));
                }
            }
            ChatJob::Agent {
                mut post,
                sender,
                path,
                sent,
                is_temp_done,
            } => {
                post.attachments = atts;
                self.finish_agent_post(post, &sender, &path, *sent, is_temp_done);
            }
        }
    }

    /// One agent's view of a post's attachments: a hard link to the chat's copy (a copy when the
    /// disk has no hard links). Folders are paths and stay as they are.
    fn link_attachments(&self, agent: &str, msg: &str, atts: &[Attachment]) -> Vec<Attachment> {
        let dir = self.layout.agent(agent).attachments_of(msg);
        let mut out = vec![];
        for a in atts {
            if a.kind == AttachmentKind::Folder {
                out.push(a.clone());
                continue;
            }
            {
                let res = std::fs::create_dir_all(&dir);
                self.note_err("chat.write", None, "create the chat attachment folder", res)
            };
            let dest = dir.join(&a.name);
            let ok =
                std::fs::hard_link(&a.path, &dest).is_ok() || std::fs::copy(&a.path, &dest).is_ok();
            if ok {
                let mut b = a.clone();
                b.path = dest.to_string_lossy().into_owned();
                out.push(b);
            }
        }
        out
    }

    // ---- agent posts and the done mirror (M7-B05) ---------------------------------------------

    /// An agent wrote `to: "user"` (or `inbox`): a post, no inbox file, nobody woken.
    pub(crate) fn chat_from_agent(
        &mut self,
        sender: &str,
        path: &std::path::Path,
        draft: MessageDraft,
        hops: u32,
        is_temp_done: bool,
    ) {
        let tag = Tag::for_act(false, draft.act);
        let mut post = Post::new(
            sender,
            &self.chat_name(sender),
            vec![USER.to_owned()],
            tag,
            draft.body.trim_end(),
        );
        post.subject = draft.subject.clone();
        post.work = draft.work.clone();
        if let Some(r) = draft.in_reply_to.as_deref() {
            if let Some(pid) = self.chat_resolve(r) {
                if let Some(t) = self.chat.store.thread_for_reply(&pid) {
                    post.in_reply_to = Some(pid);
                    post.thread = Some(t);
                }
            }
        }
        let mut sent = message::stamp(&draft, sender, USER, hops);
        sent.delivery = am_core::queue::Delivery::Idle;
        post.message = Some(sent.id.clone());
        if draft.attachments.is_empty() {
            self.finish_agent_post(post, sender, path, sent, is_temp_done);
            return;
        }
        let id = post.id.clone();
        let refs = draft.attachments.clone();
        let job = ChatJob::Agent {
            post,
            sender: sender.to_owned(),
            path: path.to_path_buf(),
            sent: Box::new(sent),
            is_temp_done,
        };
        if let Err(why) = self.start_chat_copy(&refs, &id, job) {
            self.log(
                EventKind::ChatRefused,
                Some(sender),
                json!({ "reason": why }),
            );
            self.fail_outbox(sender, path, &why);
            if is_temp_done {
                self.teardown_delivery_finished(sender);
            }
        }
    }

    fn finish_agent_post(
        &mut self,
        post: Post,
        sender: &str,
        path: &std::path::Path,
        sent: Message,
        is_temp_done: bool,
    ) {
        let (act, subject, body) = (sent.act, sent.subject.clone(), sent.body.clone());
        let reply = sent.in_reply_to.clone();
        let copied_names: Vec<_> = post.attachments.iter().map(|a| a.name.clone()).collect();
        // The post is written before the outbox file moves, so a crash routes it again at most.
        let is_question = post.tag == Tag::Question;
        if !self.chat_append(post) {
            self.fail_outbox(sender, path, "the chat could not be written");
            if is_temp_done {
                self.teardown_delivery_finished(sender);
            }
            return;
        }
        self.bot_reply(sender, reply.as_deref(), &body, &copied_names);
        if is_question {
            self.emit_board(); // a question with no card is listed in Ask me
        }
        if message::mark_sent(&self.layout, sender, path, &sent).is_err() {
            // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
            let _ = std::fs::remove_file(path);
        } else {
            self.index_upsert(sender, &sent, DeliveryStatus::Sent);
        }
        self.on_outbox_routed(sender, USER, act, &subject, &body, reply.as_deref());
        if is_temp_done {
            self.teardown_delivery_finished(sender);
        }
    }

    /// Show a delivered `done` once in Done reports (its first message id marks it as mirrored).
    pub(crate) fn chat_mirror_done(
        &mut self,
        sender: &str,
        recipients: &[String],
        first: &Message,
        atts: &[Attachment],
    ) {
        if self.chat.store.is_mirrored(&first.id) {
            return;
        }
        let mut post = Post::new(
            sender,
            &self.chat_name(sender),
            recipients.to_vec(),
            Tag::Done,
            first.body.trim_end(),
        );
        post.subject = first.subject.clone();
        post.work = first.work.clone();
        post.message = Some(first.id.clone());
        post.attachments = atts.to_vec();
        if let Some(r) = first.in_reply_to.as_deref() {
            if let Some(pid) = self.chat_resolve(r) {
                if let Some(t) = self.chat.store.thread_for_reply(&pid) {
                    post.in_reply_to = Some(pid);
                    post.thread = Some(t);
                }
            }
        }
        self.chat_append(post);
    }

    // ---- at open, load, read markers, sweep ---------------------------------------------------

    /// A message from the user whose post line was never written (a crash between the inbox
    /// write and the post append): rebuild the post from the messages (F17.6d).
    pub(crate) fn chat_rebuild(&mut self) {
        let mut by_post: HashMap<String, Vec<Message>> = HashMap::new();
        {
            let idx = self.index.lock().unwrap();
            for l in idx.values() {
                for r in l {
                    if r.status == DeliveryStatus::Sent || r.message.from != USER_SENDER {
                        continue;
                    }
                    if let Some(pid) = &r.message.chat_post {
                        if self.chat.store.get(pid).is_none() {
                            by_post
                                .entry(pid.clone())
                                .or_default()
                                .push(r.message.clone());
                        }
                    }
                }
            }
        }
        let mut ids: Vec<String> = by_post.keys().cloned().collect();
        ids.sort();
        for pid in ids {
            let msgs = &by_post[&pid];
            let m0 = &msgs[0];
            let mut p = Post::new(
                USER,
                "You",
                msgs.iter().map(|m| m.to.clone()).collect(),
                Tag::Post,
                &m0.body,
            );
            p.id = pid.clone();
            p.time = m0.time.clone();
            p.subject = m0.subject.clone();
            p.work = m0.work.clone();
            p.attachments = m0.attachments.clone();
            p.deliveries = msgs
                .iter()
                .map(|m| DeliveryRef {
                    agent: m.to.clone(),
                    message: m.id.clone(),
                })
                .collect();
            if let Err(e) = self.chat.store.append_post(&self.layout, p) {
                self.fault(
                    "chat.rebuild",
                    None,
                    format!("cannot rebuild a chat post: {e}"),
                );
            }
        }
    }

    pub(crate) fn chat_load(&mut self, b: ChatBox, before: Option<String>, limit: usize) {
        let limit = if limit == 0 {
            DEFAULT_PAGE
        } else {
            limit.min(MAX_PAGE)
        };
        let page = self.chat.store.page(b, before.as_deref(), limit);
        let posts: Vec<PostView> = page.rows.iter().map(|p| self.post_view(p)).collect();
        self.emit(EngineEvent::Chat(ChatEvent::Page {
            box_: b,
            posts,
            has_older: page.has_older,
        }));
    }

    pub(crate) fn chat_load_thread(&mut self, thread: &str) {
        let posts: Vec<PostView> = self
            .chat
            .store
            .thread(thread)
            .iter()
            .map(|p| self.post_view(p))
            .collect();
        self.emit(EngineEvent::Chat(ChatEvent::Thread {
            thread: thread.to_owned(),
            posts,
        }));
    }

    pub(crate) fn chat_mark_read(&mut self, b: ChatBox, upto: &str) {
        match self.chat.store.mark_read(&self.layout, b, upto) {
            Ok(true) => self.chat_emit_unread(),
            Ok(false) => {}
            Err(e) => self.fault(
                "chat.marker_save",
                None,
                format!("cannot save the chat read marker: {e}"),
            ),
        }
    }

    /// Remove the chat's attachment copies of posts older than `chatAttachmentDays`; an `expire`
    /// line records it. The user's originals and agents' links are not touched.
    pub(crate) fn chat_sweep(&mut self) {
        if self
            .chat
            .last_sweep
            .is_some_and(|t| t.elapsed() < SWEEP_EVERY)
        {
            return;
        }
        self.chat.last_sweep = Some(Instant::now());
        let days = i64::from(self.settings.chat_attachment_days);
        if days == 0 {
            return;
        }
        let cutoff = chrono::Utc::now() - chrono::Duration::days(days);
        let old: Vec<String> = self
            .chat
            .store
            .posts()
            .iter()
            .filter(|p| {
                !self.chat.store.is_expired(&p.id)
                    && p.attachments
                        .iter()
                        .any(|a| a.kind != AttachmentKind::Folder)
                    && chrono::DateTime::parse_from_rfc3339(&p.time)
                        .is_ok_and(|t| t.with_timezone(&chrono::Utc) < cutoff)
            })
            .map(|p| p.id.clone())
            .collect();
        for id in old {
            // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
            let _ = std::fs::remove_dir_all(self.layout.chat_attachments(&id));
            if self.chat.store.append_expire(&self.layout, &id).is_ok() {
                self.emit_post(&id);
            }
        }
    }
}
