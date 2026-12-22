//! The engine's chat views to the UI's rows and the UI's chat commands to the engine's (plan-m7
//! 2.11). The one place that knows the shape of `am_engine::PostView`; called from
//! `engine_backend.rs`.

use am_core::attachment::{Attachment, AttachmentKind};
use am_engine::{ChatEvent, PostDeliveryState, PostView, QuestionState};

use crate::chat::*;
use crate::model::AttKind;

fn att(a: &Attachment, expired: bool) -> AttRow {
    AttRow {
        name: a.name.clone(),
        size: a.size,
        kind: match a.kind {
            AttachmentKind::Image => AttKind::Image,
            // The voice chip (`audio`).
            AttachmentKind::File => AttKind::File,
            AttachmentKind::Audio => AttKind::Audio,
            AttachmentKind::Folder => AttKind::Folder,
        },
        path: a.path.clone(),
        expired,
    }
}

/// `gone`: ids of agents still on the floor; a sender that is not in it is shown as removed.
pub fn row(v: &PostView, today: &str, live: &dyn Fn(&str) -> bool) -> PostRow {
    let p = &v.post;
    let (q, closed_note) = match &v.question {
        None => (QState::None, None),
        Some(QuestionState::Open) => (QState::Open, None),
        Some(QuestionState::Answered) => (QState::Answered, None),
        Some(QuestionState::Dismissed) => (QState::Dismissed, Some("dismissed".to_string())),
        Some(QuestionState::CardRemoved) => (QState::Dismissed, Some("card removed".to_string())),
    };
    PostRow {
        id: p.id.clone(),
        thread: p.thread.clone(),
        day: day_label(&p.time, today),
        time: hhmm(&p.time),
        from: p.from.clone(),
        from_name: if p.from_name.is_empty() {
            p.from.clone()
        } else {
            p.from_name.clone()
        },
        gone: p.from != "user" && p.from != "app" && !live(&p.from),
        to: p.to.clone(),
        tag: p.tag,
        subject: p.subject.clone(),
        body: p.body.clone(),
        work: p.work.clone(),
        prd_id: p.prd_id.clone(),
        attachments: p.attachments.iter().map(|a| att(a, v.expired)).collect(),
        deliveries: v
            .deliveries
            .iter()
            .map(|d| DeliveryRow {
                agent: d.agent.clone(),
                name: d.name.clone(),
                state: match d.state {
                    PostDeliveryState::Queued => DeliveryState::Queued,
                    PostDeliveryState::Delivered => DeliveryState::Delivered,
                    PostDeliveryState::Failed => DeliveryState::Failed,
                    PostDeliveryState::Cancelled => DeliveryState::Cancelled,
                },
                reason: d.reason.clone(),
            })
            .collect(),
        replies: v.replies,
        unread: v.unread || v.unread_replies > 0,
        in_you: v.in_you,
        in_reports: v.in_reports,
        q,
        ask: v.ask.as_ref().map(|a| AskRow {
            card: a.card.clone(),
            index: a.index,
            options: a
                .options
                .iter()
                .map(|o| (o.label.clone(), o.detail.clone()))
                .collect(),
            recommended: a.recommended,
            multi: a.multi,
        }),
        answer: None,
        closed_note,
    }
}

pub fn note(e: &ChatEvent, today: &str, live: &dyn Fn(&str) -> bool, older: bool) -> ChatNote {
    let rows = |v: &Vec<PostView>| v.iter().map(|p| row(p, today, live)).collect::<Vec<_>>();
    match e {
        ChatEvent::Page {
            box_,
            posts,
            has_older,
        } => {
            let _ = older;
            ChatNote::Page {
                box_: *box_,
                posts: rows(posts),
                has_older: *has_older,
            }
        }
        ChatEvent::Thread { thread, posts } => ChatNote::Thread {
            thread: thread.clone(),
            posts: rows(posts),
        },
        ChatEvent::Post(p) => ChatNote::Post(row(p, today, live)),
        ChatEvent::Unread(u) => ChatNote::Unread {
            you: u.you,
            reports: u.reports,
        },
        ChatEvent::Refused { reason } => ChatNote::Refused(reason.clone()),
        ChatEvent::CopyFailed { reason } => ChatNote::CopyFailed(reason.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use am_core::board::AskOption;
    use am_core::chat::{Post, Tag};
    use am_engine::{AskRefView, PostDelivery};

    fn view(p: Post) -> PostView {
        PostView {
            post: p,
            in_you: true,
            in_reports: false,
            replies: 2,
            unread: false,
            unread_replies: 1,
            question: None,
            ask: None,
            deliveries: vec![],
            expired: false,
        }
    }

    #[test]
    fn a_question_with_options_keeps_its_buttons_and_its_state() {
        let mut p = Post::new("qa", "QA", vec!["user".into()], Tag::Question, "Which?");
        p.time = "2026-11-16T09:58:00Z".into();
        let mut v = view(p);
        v.question = Some(QuestionState::Open);
        v.ask = Some(AskRefView {
            card: "INV-18".into(),
            index: 0,
            options: vec![AskOption {
                label: "Per line".into(),
                detail: Some("each line".into()),
            }],
            recommended: Some(0),
            multi: false,
        });
        let r = row(&v, "2026-11-16", &|id| id == "qa");
        assert_eq!(r.q, QState::Open);
        assert_eq!(r.ask.as_ref().unwrap().options[0].0, "Per line");
        assert_eq!(r.time, "09:58");
        assert_eq!(r.day, "Today");
        assert!(!r.gone);
        assert!(r.unread, "an unread reply makes the first post read as new");
        assert_eq!(r.replies, 2);
    }

    #[test]
    fn a_removed_sender_and_a_card_removed_question_read_as_such() {
        let p = Post::new("old-agent", "Old", vec!["user".into()], Tag::Report, "x");
        let mut v = view(p);
        v.question = Some(QuestionState::CardRemoved);
        let r = row(&v, "2026-11-16", &|_| false);
        assert!(r.gone);
        assert_eq!(r.closed_note.as_deref(), Some("card removed"));
    }

    #[test]
    fn delivery_states_and_expired_attachments_map() {
        let mut p = Post::new("user", "", vec!["a".into()], Tag::Post, "hi");
        p.attachments = vec![am_core::attachment::Attachment {
            kind: am_core::attachment::AttachmentKind::File,
            name: "n.txt".into(),
            path: "p".into(),
            size: Some(3),
            source: None,
        }];
        let mut v = view(p);
        v.expired = true;
        v.deliveries = vec![PostDelivery {
            agent: "a".into(),
            name: "A".into(),
            state: PostDeliveryState::Failed,
            reason: Some("queue full".into()),
        }];
        let r = row(&v, "2026-11-16", &|_| true);
        assert_eq!(r.deliveries[0].state, DeliveryState::Failed);
        assert!(r.attachments[0].expired);
        assert_eq!(r.from_name, "user");
    }
}
