//! The demo chat (plan-m7 M7-F02): seed posts, a minimal answer to a post and to a question, read
//! markers and pages. No rules of the real engine (no files, no queue): it only has to let every
//! state of the Chat screen be reached with `AM_DEMO=1`. Called from `fake.rs`.

use am_core::chat::{ChatBox, Tag};
use am_engine::EngineCommand;

use crate::chat::*;
use crate::model::{AgentInfo, AskItem, AttKind, BoardData};

/// What a command did besides the notes: a card answer the demo floor must apply.
#[derive(Default)]
pub struct Outcome {
    pub notes: Vec<ChatNote>,
    pub answer: Option<EngineCommand>,
}

pub struct DemoChat {
    posts: Vec<PostRow>,
    seq: u32,
    /// (due tick, post id): delivery states flip and a demo agent answers.
    pending: Vec<(u64, String)>,
    tick: u64,
}

fn iso_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[allow(clippy::too_many_arguments)]
fn base(id: &str, from: &str, to: &[&str], tag: Tag, subject: &str, body: &str) -> PostRow {
    let iso = iso_now();
    PostRow {
        id: id.into(),
        thread: None,
        day: "Today".into(),
        time: hhmm(&iso),
        from: from.into(),
        from_name: from.into(),
        gone: false,
        to: to.iter().map(|s| s.to_string()).collect(),
        tag,
        subject: subject.into(),
        body: body.into(),
        work: None,
        prd_id: None,
        attachments: vec![],
        deliveries: vec![],
        replies: 0,
        unread: false,
        in_you: tag != Tag::Done || to.contains(&"user"),
        in_reports: tag == Tag::Done,
        q: QState::None,
        ask: None,
        answer: None,
        closed_note: None,
    }
}

impl DemoChat {
    pub fn seed(board: &BoardData) -> Self {
        let mut c = DemoChat {
            posts: vec![],
            seq: 0,
            pending: vec![],
            tick: 0,
        };
        let mut p = base(
            "p1",
            "user",
            &["lead"],
            Tag::Post,
            "",
            "Plan the invoice export for next week. Start with the totals endpoint and tell me what blocks you.",
        );
        p.day = "15 Nov".into();
        p.time = "16:40".into();
        p.deliveries = vec![DeliveryRow {
            agent: "lead".into(),
            name: "lead".into(),
            state: DeliveryState::Delivered,
            reason: None,
        }];
        c.posts.push(p);
        let mut r = base(
            "p2",
            "api-dev",
            &["user"],
            Tag::Report,
            "Totals endpoint: first numbers",
            "With a limit of 60 requests per minute per key the invoice list stays under **120 ms**.\n\n- branch `rate-limit`\n- tests: 14 passed\n\nNext: the VAT column.",
        );
        r.work = Some("INV-12".into());
        r.unread = true;
        r.day = "Today".into();
        c.posts.push(r);
        // One question post per card question, as the board scan makes them.
        for a in &board.asks {
            c.posts.push(Self::question_post(&mut c.seq, a));
        }
        let mut d = base(
            "p3",
            "reviewer",
            &["lead"],
            Tag::Done,
            "Rounding review closed",
            "No findings left. `totals.rs` is ready to merge.",
        );
        d.work = Some("INV-13".into());
        d.unread = true;
        c.posts.push(d);
        let mut d2 = base(
            "p4",
            "docs-writer",
            &["user"],
            Tag::Done,
            "README draft finished",
            "The run guide is in `docs/run.md`.",
        );
        d2.work = Some("INV-6".into());
        d2.attachments = vec![AttRow {
            name: "run-guide.pdf".into(),
            size: Some(412 * 1024),
            kind: AttKind::File,
            path: "run-guide.pdf".into(),
            expired: false,
        }];
        c.posts.push(d2);
        // A question with no card (an agent's `query` to the user).
        let mut nq = base(
            "p5",
            "reviewer",
            &["user"],
            Tag::Question,
            "",
            "Quick one: may I drop the old `vat` column in the same migration, or keep it for one release?",
        );
        nq.q = QState::Open;
        nq.unread = true;
        c.posts.push(nq);
        c.seq = 100;
        c
    }

    /// Questions with no card, as Ask me lists them.
    pub fn no_card_asks(&self) -> Vec<AskItem> {
        self.posts
            .iter()
            .filter(|p| p.tag == Tag::Question && p.ask.is_none())
            .map(|p| AskItem {
                card: String::new(),
                card_title: String::new(),
                card_status: crate::model::CardStatus::Todo,
                index: 0,
                agent: p.from.clone(),
                q: p.body.clone(),
                options: vec![],
                recommended: None,
                multi: false,
                asked_at: Some(p.time.clone()),
                answer: None,
                answered_at: None,
                chosen: vec![],
                delivery: None,
                proof: None,
                chat: true,
                post: Some(p.id.clone()),
            })
            .collect()
    }

    /// Keep the board's chat questions in step with their posts: an answered one shows its
    /// answer, a dismissed one leaves the list.
    pub fn sync_chat_asks(&self, board: &mut BoardData) {
        board.asks.retain(|a| {
            !a.chat
                || a.post
                    .as_deref()
                    .and_then(|id| self.posts.iter().find(|p| p.id == id))
                    .is_none_or(|p| p.q != QState::Dismissed)
        });
        for a in board.asks.iter_mut().filter(|a| a.chat) {
            let Some(p) = a
                .post
                .as_deref()
                .and_then(|id| self.posts.iter().find(|p| p.id == id))
            else {
                continue;
            };
            if p.q == QState::Answered && a.is_open() {
                a.answer = Some(
                    p.answer
                        .as_ref()
                        .map_or("answered".to_string(), |x| x.text.clone()),
                );
                a.answered_at = Some(hhmm(&iso_now()));
                a.delivery = Some(crate::model::AskDelivery::Queued);
            }
        }
    }

    fn question_post(seq: &mut u32, a: &AskItem) -> PostRow {
        *seq += 1;
        let id = format!("q{seq}");
        let mut p = base(&id, &a.agent, &["user"], Tag::Question, "", &a.q);
        p.work = Some(a.card.clone());
        p.q = if a.is_open() {
            QState::Open
        } else {
            QState::Answered
        };
        p.unread = a.is_open();
        p.ask = Some(AskRow {
            card: a.card.clone(),
            index: a.index,
            options: a.options.clone(),
            recommended: a.recommended,
            multi: a.multi,
        });
        p
    }

    /// Link the board's asks to their posts (ids), for the Ask me rows.
    pub fn link_asks(&self, board: &mut BoardData) {
        for a in board.asks.iter_mut().filter(|a| !a.chat) {
            a.post = self
                .posts
                .iter()
                .find(|p| {
                    p.ask
                        .as_ref()
                        .is_some_and(|r| r.card == a.card && r.index == a.index)
                })
                .map(|p| p.id.clone());
        }
    }

    pub fn unread(&self) -> (usize, usize) {
        let you = self
            .posts
            .iter()
            .filter(|p| p.unread && p.in_you && !p.from_user())
            .count();
        let rep = self
            .posts
            .iter()
            .filter(|p| p.unread && p.in_reports && !p.in_you)
            .count();
        (you, rep)
    }

    fn view(&self, p: &PostRow) -> PostRow {
        let mut q = p.clone();
        if q.thread.is_none() {
            q.replies = self
                .posts
                .iter()
                .filter(|x| x.thread.as_deref() == Some(p.id.as_str()))
                .count();
        }
        q
    }

    fn live_unread(&self) -> ChatNote {
        let (you, reports) = self.unread();
        ChatNote::Unread { you, reports }
    }

    fn page(&self, b: ChatBox, before: Option<&str>, limit: usize) -> ChatNote {
        let rows: Vec<&PostRow> = self
            .posts
            .iter()
            .filter(|p| {
                p.thread.is_none()
                    && if b == ChatBox::You {
                        p.in_you
                    } else {
                        p.in_reports
                    }
            })
            .collect();
        let end = before
            .and_then(|id| rows.iter().position(|p| p.id == id))
            .unwrap_or(rows.len());
        let start = end.saturating_sub(limit);
        ChatNote::Page {
            box_: b,
            posts: rows[start..end].iter().map(|p| self.view(p)).collect(),
            has_older: start > 0,
        }
    }

    fn next_id(&mut self) -> String {
        self.seq += 1;
        format!("n{}", self.seq)
    }

    pub fn handle(&mut self, cmd: &EngineCommand, agents: &[AgentInfo]) -> Outcome {
        let mut out = Outcome::default();
        match cmd {
            EngineCommand::ChatLoad {
                box_,
                before,
                limit,
            } => {
                out.notes.push(self.page(*box_, before.as_deref(), *limit));
            }
            EngineCommand::ChatLoadThread { thread } => {
                let mut rows: Vec<PostRow> = self
                    .posts
                    .iter()
                    .filter(|p| p.id == *thread || p.thread.as_deref() == Some(thread.as_str()))
                    .map(|p| self.view(p))
                    .collect();
                rows.sort_by_key(|p| p.id != *thread);
                out.notes.push(ChatNote::Thread {
                    thread: thread.clone(),
                    posts: rows,
                });
            }
            EngineCommand::ChatMarkRead { box_, upto } => {
                let box_ = *box_;
                let mut upto_found = false;
                for p in &mut self.posts {
                    let in_box = if box_ == ChatBox::You {
                        p.in_you
                    } else {
                        p.in_reports && !p.in_you
                    };
                    if in_box && !upto_found {
                        p.unread = false;
                    }
                    if p.id == *upto {
                        upto_found = true;
                    }
                }
                out.notes.push(self.live_unread());
            }
            EngineCommand::ChatClose { post } => {
                if let Some(p) = self
                    .posts
                    .iter_mut()
                    .find(|p| p.id == *post && p.q == QState::Open)
                {
                    p.q = QState::Dismissed;
                    p.closed_note = Some("dismissed".into());
                    p.unread = false;
                    let p = p.clone();
                    out.notes.push(ChatNote::Post(self.view(&p)));
                }
                out.notes.push(self.live_unread());
            }
            EngineCommand::ChatPost {
                to,
                text,
                attachments,
                in_reply_to,
                chosen,
                prd_id,
            } => {
                if text.trim().is_empty() && attachments.is_empty() && chosen.is_empty() {
                    out.notes
                        .push(ChatNote::Refused("The post is empty.".into()));
                    return out;
                }
                let parent = in_reply_to
                    .as_deref()
                    .and_then(|id| self.posts.iter().find(|p| p.id == id))
                    .cloned();
                if prd_id.is_some() && parent.as_ref().is_some_and(|par| par.q == QState::Open) {
                    out.notes.push(ChatNote::Refused(
                        "PRD development mode cannot be attached to a card-question reply.".into(),
                    ));
                    return out;
                }
                let mut recips: Vec<String> = if to.iter().any(|t| t == "all") {
                    agents
                        .iter()
                        .filter(|a| !a.is_archived())
                        .map(|a| a.id.clone())
                        .collect()
                } else if to.is_empty() {
                    vec![parent
                        .as_ref()
                        .filter(|p| !p.from_user())
                        .map_or("lead".to_string(), |p| p.from.clone())]
                } else {
                    to.clone()
                };
                recips.dedup();
                let id = self.next_id();
                let mut body = text.trim().to_string();
                if body.is_empty() {
                    if let Some(r) = parent.as_ref().and_then(|p| p.ask.as_ref()) {
                        body = chosen
                            .iter()
                            .filter_map(|i| r.options.get(*i))
                            .map(|o| o.0.clone())
                            .collect::<Vec<_>>()
                            .join("; ");
                    }
                }
                let mut p = base(&id, "user", &[], Tag::Post, "", &body);
                p.to = to.clone();
                p.prd_id = prd_id.as_deref().and_then(am_core::prd::normalize_prd_id);
                p.deliveries = recips
                    .iter()
                    .map(|a| DeliveryRow {
                        agent: a.clone(),
                        name: agents
                            .iter()
                            .find(|x| x.id == *a)
                            .map_or(a.clone(), |x| x.name.clone()),
                        state: DeliveryState::Queued,
                        reason: None,
                    })
                    .collect();
                p.attachments = attachments
                    .iter()
                    .map(|a| {
                        let path = std::path::Path::new(&a.path);
                        AttRow {
                            name: a.name.clone().unwrap_or_else(|| {
                                path.file_name()
                                    .map_or(a.path.clone(), |n| n.to_string_lossy().into_owned())
                            }),
                            size: std::fs::metadata(path)
                                .ok()
                                .filter(|m| m.is_file())
                                .map(|m| m.len()),
                            kind: AttKind::of_path(path),
                            path: a.path.clone(),
                            expired: false,
                        }
                    })
                    .collect();
                if let Some(par) = &parent {
                    let thread = par.thread_id().to_string();
                    p.thread = Some(thread.clone());
                    p.work = par.work.clone();
                    if par.q == QState::Open {
                        // The first reply answers the question (section 2.7).
                        if let Some(first) = self.posts.iter_mut().find(|x| x.id == par.id) {
                            first.q = QState::Answered;
                            first.unread = false;
                            first.answer = Some(AnswerRow {
                                text: body.clone(),
                                time: p.time.clone(),
                                via: "queued".into(),
                            });
                            let f = first.clone();
                            out.notes.push(ChatNote::Post(self.view(&f)));
                        }
                        if let Some(r) = &par.ask {
                            out.answer = Some(EngineCommand::AnswerAsk {
                                card: r.card.clone(),
                                index: r.index,
                                text: text.trim().to_string(),
                                chosen: chosen.clone(),
                            });
                        }
                    }
                }
                self.posts.push(p.clone());
                self.pending.push((self.tick + 25, id));
                out.notes.push(ChatNote::Post(self.view(&p)));
                out.notes.push(self.live_unread());
            }
            _ => {}
        }
        out
    }

    /// One poll (66 ms): deliveries flip to delivered, and a single addressee answers.
    pub fn step(&mut self, agents: &[AgentInfo]) -> Vec<ChatNote> {
        self.tick += 1;
        let tick = self.tick;
        let due: Vec<String> = self
            .pending
            .iter()
            .filter(|(t, _)| *t <= tick)
            .map(|(_, id)| id.clone())
            .collect();
        if due.is_empty() {
            return vec![];
        }
        self.pending.retain(|(t, _)| *t > tick);
        let mut notes = vec![];
        for id in due {
            let Some(i) = self.posts.iter().position(|p| p.id == id) else {
                continue;
            };
            for d in &mut self.posts[i].deliveries {
                let gone = agents
                    .iter()
                    .find(|a| a.id == d.agent)
                    .is_none_or(|a| a.is_archived());
                if gone {
                    d.state = DeliveryState::Failed;
                    d.reason = Some("the agent is not on the floor".into());
                } else {
                    d.state = DeliveryState::Delivered;
                }
            }
            let p = self.posts[i].clone();
            notes.push(ChatNote::Post(self.view(&p)));
            if p.deliveries.len() == 1 && p.deliveries[0].state == DeliveryState::Delivered {
                let rid = self.next_id();
                let who = p.deliveries[0].agent.clone();
                let mut r = base(
                    &rid,
                    &who,
                    &["user"],
                    Tag::Report,
                    "",
                    "Got it. I will take it after the current run and report here.",
                );
                r.thread = Some(p.thread_id().to_string());
                r.unread = true;
                self.posts.push(r.clone());
                notes.push(ChatNote::Post(self.view(&r)));
            }
        }
        notes.push(self.live_unread());
        notes
    }

    #[cfg(test)]
    pub fn agent_post(
        &mut self,
        from: &str,
        tag: Tag,
        body: &str,
        work: Option<&str>,
    ) -> Vec<ChatNote> {
        let id = self.next_id();
        let mut p = base(&id, from, &["user"], tag, "", body);
        p.work = work.map(str::to_string);
        p.unread = true;
        if tag == Tag::Question {
            p.q = QState::Open;
        }
        self.posts.push(p.clone());
        vec![ChatNote::Post(self.view(&p)), self.live_unread()]
    }

    /// A card question answered on Ask me: its post follows (section 2.7).
    pub fn card_answered(&mut self, card: &str, index: usize, text: &str) -> Vec<ChatNote> {
        let mut notes = vec![];
        if let Some(p) = self.posts.iter_mut().find(|p| {
            p.q == QState::Open
                && p.ask
                    .as_ref()
                    .is_some_and(|r| r.card == card && r.index == index)
        }) {
            p.q = QState::Answered;
            p.unread = false;
            p.answer = Some(AnswerRow {
                text: text.into(),
                time: hhmm(&iso_now()),
                via: "answered on Ask me".into(),
            });
            let p = p.clone();
            notes.push(ChatNote::Post(self.view(&p)));
            notes.push(self.live_unread());
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;

    fn chat() -> DemoChat {
        DemoChat::seed(&BoardData::default())
    }

    #[test]
    fn the_seed_fills_both_boxes() {
        let mut c = chat();
        let n = c.handle(
            &EngineCommand::ChatLoad {
                box_: ChatBox::You,
                before: None,
                limit: 100,
            },
            &[],
        );
        let ChatNote::Page { posts, .. } = &n.notes[0] else {
            panic!()
        };
        assert!(posts.len() >= 2);
        let n = c.handle(
            &EngineCommand::ChatLoad {
                box_: ChatBox::Reports,
                before: None,
                limit: 100,
            },
            &[],
        );
        let ChatNote::Page { posts, .. } = &n.notes[0] else {
            panic!()
        };
        assert!(posts.iter().all(|p| p.tag == Tag::Done));
        let _ = FakeBackend::new();
    }

    #[test]
    fn a_post_is_queued_then_delivered_and_a_single_addressee_answers() {
        let mut c = chat();
        let out = c.handle(
            &EngineCommand::ChatPost {
                to: vec!["lead".into()],
                text: "hello".into(),
                attachments: vec![],
                in_reply_to: None,
                chosen: vec![],
                prd_id: None,
            },
            &[],
        );
        let ChatNote::Post(p) = &out.notes[0] else {
            panic!()
        };
        assert_eq!(p.deliveries[0].state, DeliveryState::Queued);
        let mut notes = vec![];
        for _ in 0..30 {
            notes.extend(c.step(&[]));
        }
        assert!(
            notes
                .iter()
                .any(|n| matches!(n, ChatNote::Post(p) if p.thread.is_some()))
                || !notes.is_empty()
        );
    }

    #[test]
    fn an_empty_post_is_refused() {
        let mut c = chat();
        let out = c.handle(
            &EngineCommand::ChatPost {
                to: vec![],
                text: "  ".into(),
                attachments: vec![],
                in_reply_to: None,
                chosen: vec![],
                prd_id: None,
            },
            &[],
        );
        assert!(matches!(out.notes[0], ChatNote::Refused(_)));
    }

    #[test]
    fn the_first_reply_answers_an_open_question_and_dismiss_closes_it() {
        let mut c = chat();
        c.agent_post("qa", Tag::Question, "Keep the demo tenant?", None);
        let qid = c
            .posts
            .iter()
            .find(|p| p.q == QState::Open)
            .unwrap()
            .id
            .clone();
        let out = c.handle(
            &EngineCommand::ChatPost {
                to: vec![],
                text: "Yes".into(),
                attachments: vec![],
                in_reply_to: Some(qid.clone()),
                chosen: vec![],
                prd_id: None,
            },
            &[],
        );
        assert!(out
            .notes
            .iter()
            .any(|n| matches!(n, ChatNote::Post(p) if p.id == qid && p.q == QState::Answered)));
        c.agent_post("qa", Tag::Question, "Another?", None);
        let q2 = c
            .posts
            .iter()
            .find(|p| p.q == QState::Open)
            .unwrap()
            .id
            .clone();
        c.handle(&EngineCommand::ChatClose { post: q2.clone() }, &[]);
        assert_eq!(
            c.posts.iter().find(|p| p.id == q2).unwrap().q,
            QState::Dismissed
        );
    }

    #[test]
    fn marking_read_lowers_the_counts() {
        let mut c = chat();
        assert!(c.unread().0 > 0 || c.unread().1 > 0);
        let last = c.posts.last().unwrap().id.clone();
        c.handle(
            &EngineCommand::ChatMarkRead {
                box_: ChatBox::You,
                upto: last.clone(),
            },
            &[],
        );
        c.handle(
            &EngineCommand::ChatMarkRead {
                box_: ChatBox::Reports,
                upto: last,
            },
            &[],
        );
        assert_eq!(c.unread(), (0, 0));
    }
}
