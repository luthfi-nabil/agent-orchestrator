//! Questions of the shared chat (milestone 7, plan-m7.md 2.7): a card question is one post, an
//! answer goes through the one card path, a question with no card is closed by the first reply
//! or by "Dismiss". Split out of `chat.rs` in milestone 9 to keep each file under 1,000 lines.

use crate::api::*;
use crate::chat::first_line;
use crate::floor::Floor;
use am_core::board::Board;
use am_core::chat::{AskRef, Post, Tag, USER};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use serde_json::json;
use std::collections::HashSet;

impl Floor {
    // ---- questions (M7-B06) -------------------------------------------------------------------

    /// A reply to a card question: the answer goes through the one card path.
    pub(crate) fn chat_answer_card(&mut self, tp: &Post, text: &str, chosen: &[usize]) {
        let Some(a) = &tp.ask else { return };
        let Some(x) = self.card_ask_view(a).cloned() else {
            self.chat_refuse("the card of this question is gone");
            return;
        };
        if !x.is_open() {
            self.chat_refuse("this question is already answered");
            return;
        }
        self.answer_ask_full(&x.card, x.index, text, chosen);
    }

    /// An answer on a card was saved (from either screen): put the reply into the thread of its
    /// question post, once.
    /// `sent` is the (agent, message id) the answer went out as; it is recorded on the reply post
    /// as its delivery, so the chip shows the real state and not a false "failed".
    pub(crate) fn chat_card_answered(
        &mut self,
        card: &str,
        asked_at: Option<&str>,
        answer: &str,
        sent: Option<(String, String)>,
    ) {
        let key = asked_at.unwrap_or("");
        let Some(q) = self
            .chat
            .store
            .posts()
            .iter()
            .find(|p| {
                p.ask
                    .as_ref()
                    .is_some_and(|a| a.card == card && a.asked_at == key)
            })
            .cloned()
        else {
            return;
        };
        let already = self
            .chat
            .store
            .posts()
            .iter()
            .any(|p| p.from_user() && p.in_reply_to.as_deref() == Some(q.id.as_str()));
        if already {
            return;
        }
        let mut post = Post::new(USER, "You", vec![q.from.clone()], Tag::Post, answer);
        post.subject = first_line(answer, 80);
        post.in_reply_to = Some(q.id.clone());
        post.thread = Some(q.thread_id().to_owned());
        post.work = q.work.clone();
        if let Some((agent, message)) = sent {
            post.deliveries
                .push(am_core::chat::DeliveryRef { agent, message });
        }
        let pid = post.id.clone();
        if self.chat_append(post) {
            self.log(
                EventKind::ChatAnswer,
                Some(&q.from),
                json!({ "post": q.id, "source": "card", "reply": pid }),
            );
            self.emit_post(&q.id);
        }
    }

    /// Dismiss a question that has no card.
    pub(crate) fn chat_close(&mut self, post: &str) {
        let open = self
            .chat
            .store
            .get(post)
            .is_some_and(|p| self.chat.store.is_open_question(p));
        if !open {
            self.chat_refuse("this is not an open question without a card");
            return;
        }
        self.chat_close_inner(post, None);
    }

    pub(crate) fn chat_close_inner(&mut self, post: &str, by: Option<&str>) {
        if self
            .chat
            .store
            .append_close(&self.layout, post, by)
            .is_err()
        {
            self.fault("chat.write", None, "cannot write the chat");
            return;
        }
        match by {
            Some(reply) => self.log(
                EventKind::ChatAnswer,
                None,
                json!({ "post": post, "source": "chat", "reply": reply }),
            ),
            None => self.log(EventKind::ChatClose, None, json!({ "post": post })),
        }
        self.emit_post(post);
        self.emit_board();
    }

    /// After a board scan: one question post per open card question (never twice), and a changed
    /// state of an existing one is sent again.
    pub(crate) fn chat_sync_asks(&mut self, board: &Board) {
        let have: HashSet<(String, String)> = self
            .chat
            .store
            .posts()
            .iter()
            .filter_map(|p| p.ask.as_ref().map(|a| (a.card.clone(), a.asked_at.clone())))
            .collect();
        let mut fresh: Vec<Post> = vec![];
        for c in &board.cards {
            if c.status == am_core::board::Status::Done {
                continue;
            }
            for q in &c.human_qa {
                if !q.is_open() {
                    continue;
                }
                let at = q.asked_at.clone().unwrap_or_default();
                if have.contains(&(c.id.clone(), at.clone())) {
                    continue;
                }
                let agent = self.ask_agent(q.from.as_deref(), c.assignee.as_deref());
                let mut p = Post::new(
                    &agent,
                    &self.chat_name(&agent),
                    vec![USER.to_owned()],
                    Tag::Question,
                    &q.q,
                );
                p.subject = q.headline();
                p.work = Some(c.id.clone());
                p.ask = Some(AskRef {
                    card: c.id.clone(),
                    asked_at: at,
                });
                fresh.push(p);
            }
        }
        for p in fresh {
            self.chat_append_with(p, false);
        }
    }

    /// Send again every card question post whose state changed since it was last sent.
    pub(crate) fn chat_refresh_question_states(&mut self) {
        let mut changed: Vec<String> = vec![];
        for p in self.chat.store.posts() {
            if p.ask.is_none() {
                continue;
            }
            let Some(st) = self.question_state(p) else {
                continue;
            };
            let before = self.chat.q_states.get(&p.id);
            if before != Some(&st) {
                if before.is_some() || st != QuestionState::Open {
                    changed.push(p.id.clone());
                }
                self.chat.q_states.insert(p.id.clone(), st);
            }
        }
        for id in changed {
            self.emit_post(&id);
        }
        let fresh = std::mem::take(&mut self.chat.fresh);
        if !fresh.is_empty() {
            for id in fresh {
                self.emit_post(&id);
            }
            self.chat_emit_unread();
        }
    }

    /// Asks of chat questions (no card) for the Ask me list: open ones, then answered ones.
    pub(crate) fn chat_ask_views(&self) -> Vec<AskView> {
        let mut out = vec![];
        for p in self.chat.store.posts() {
            if p.tag != Tag::Question || p.ask.is_some() || !p.in_you() {
                continue;
            }
            let closed = self.chat.store.closed(&p.id);
            let (answer, answered_at) = match closed {
                None => (None, None),
                Some(c) => match &c.by {
                    Some(by) => (
                        self.chat.store.get(by).map(|r| r.body.clone()),
                        Some(c.time.clone()),
                    ),
                    None => continue, // dismissed: history only in the chat
                },
            };
            out.push(AskView {
                card: String::new(),
                card_title: String::new(),
                card_status: am_core::board::Status::Todo,
                index: 0,
                agent: self
                    .registry
                    .get(&p.from)
                    .filter(|a| !a.archived)
                    .map(|a| a.id.clone())
                    .unwrap_or_else(|| LEAD_ID.to_owned()),
                from: Some(p.from.clone()),
                q: p.body.clone(),
                options: vec![],
                recommended: None,
                multi: false,
                asked_at: Some(p.time.clone()),
                answer,
                answered_at,
                chosen: vec![],
                source: AskSource::Chat,
                post: Some(p.id.clone()),
                delivery: None,
                proof: None,
            });
        }
        out
    }
}
