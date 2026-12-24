//! S6 Ask me (mockup: design/ask-me.html). Questions that agents put on cards (`humanQA`):
//! open ones oldest first, then answered history. The question shows as markdown with its
//! options, quick replies and an answer box. Sending saves the answer on the card and delivers
//! it to the asking agent through its queue (Ctrl+Enter sends too).

use std::collections::HashMap;

use iced::keyboard::{self, key::Named};
use iced::widget::{button, column, container, row, scrollable, text_editor};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

pub type AskKey = (String, usize);

#[derive(Default)]
pub struct AskUi {
    pub selected: Option<AskKey>,
    pub editors: HashMap<AskKey, text_editor::Content>,
    pub picks: HashMap<AskKey, Vec<usize>>,
    pub search: String,
    /// Answers sent and not yet confirmed by the engine: the draft stays until the question shows
    /// as answered (M3-R7). The number is the tick the send happened on.
    pub sending: HashMap<AskKey, u64>,
    /// Shown while a question has no draft yet.
    pub empty: text_editor::Content,
}

/// Ticks (66 ms) to wait for the engine to confirm an answer: about 6 seconds.
pub const WAIT_TICKS: u64 = 90;

const QUICK: [&str; 4] = [
    "Yes, go ahead.",
    "No.",
    "Your choice.",
    "Not now, I will come back to it.",
];

impl AskUi {
    /// The shown question: the picked one, else the oldest open one.
    pub fn current<'a>(&self, b: &'a BoardData) -> Option<&'a AskItem> {
        if let Some((c, i)) = &self.selected {
            if let Some(a) = b.asks.iter().find(|a| a.key() == (c.clone(), *i)) {
                return Some(a);
            }
        }
        b.asks.iter().find(|a| a.is_open())
    }

    /// Forget the drafts of questions the engine has answered, and give up waiting on a send that
    /// the engine did not confirm within `WAIT_TICKS` (the draft stays so it can be sent again).
    pub fn settle(&mut self, b: &BoardData, now: u64) {
        let sent: Vec<AskKey> = self.sending.keys().cloned().collect();
        for k in sent {
            let answered = b.asks.iter().any(|a| a.key() == k && !a.is_open());
            let gone = !b.asks.iter().any(|a| a.key() == k);
            if answered || gone {
                self.sending.remove(&k);
                self.editors.remove(&k);
                self.picks.remove(&k);
            } else if now.saturating_sub(self.sending[&k]) > WAIT_TICKS {
                self.sending.remove(&k);
            }
        }
    }

    pub fn can_send(&self, a: &AskItem) -> bool {
        let k = a.key();
        a.is_open()
            && !self.sending.contains_key(&k)
            && (self
                .editors
                .get(&k)
                .is_some_and(|c| !c.text().trim().is_empty())
                || self.picks.get(&k).is_some_and(|p| !p.is_empty()))
    }
}

/// An answer saved on the card that could not be sent to the agent (M3-R6).
pub fn not_sent(a: &AskItem) -> bool {
    matches!(&a.delivery, Some(AskDelivery::Failed(w)) if w.starts_with("not sent"))
}

fn matches(a: &AskItem, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    q.is_empty()
        || [&a.card, &a.card_title, &a.q, &a.agent]
            .iter()
            .any(|s| s.to_lowercase().contains(&q))
        || a.answer
            .as_deref()
            .is_some_and(|x| x.to_lowercase().contains(&q))
}

fn list_row<'a>(app: &'a App, a: &'a AskItem, selected: bool) -> Element<'a, Message> {
    let t = app.t;
    let open = a.is_open();
    let mut l = column![
        row![
            {
                let e: Element<'a, Message> = if a.chat {
                    tag("from the chat", t.text_muted)
                } else {
                    mono(a.card.clone(), TS_XS, t.text_muted).into()
                };
                e
            },
            label(a.agent.clone(), TS_XS, t.text_faint),
            grow(),
            label(a.asked_at.clone().unwrap_or_default(), TS_XS, t.text_faint),
        ]
        .spacing(SP_2),
        label(
            ellipsize(&a.headline(), 60),
            TS_SM,
            if open { t.text } else { t.text_muted }
        ),
    ]
    .spacing(2);
    // M8-F04: an approval or a held call from the Automations screens says so (F10.5d).
    if let Some(w) = app
        .auto_data()
        .and_then(|d| d.waiting.iter().find(|w| w.card == a.card))
    {
        l = l.push(tag(format!("automation · {}", w.kind.label()), t.warn));
    }
    if !open {
        l = l.push(label(
            format!(
                "✓ answered{}",
                a.delivery
                    .as_ref()
                    .map_or(String::new(), |d| format!(" · {}", d.label()))
            ),
            TS_XS,
            t.ok,
        ));
    }
    let (bg, hover, edge) = (
        if selected {
            t.bg_selected
        } else {
            t.bg_surface
        },
        t.bg_raised,
        if open { t.warn } else { t.border },
    );
    button(l)
        .width(Length::Fill)
        .padding(SP_2)
        .on_press({
            let (card, index) = a.key();
            Message::AskOpen { card, index }
        })
        .style(move |_, s| button::Style {
            background: Some(iced::Background::Color(
                if matches!(s, button::Status::Hovered) {
                    hover
                } else {
                    bg
                },
            )),
            border: iced::Border {
                color: if selected { t.accent } else { edge },
                width: 1.0,
                radius: iced::border::radius(R_MD),
            },
            ..Default::default()
        })
        .into()
}

pub fn view<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let Some(floor) = app.floor.as_ref() else {
        return label("No folder open.", TS_SM, t.text_faint).into();
    };
    let b = &floor.board;
    let cur = app.ask_ui.current(b);
    let cur_key = cur.map(|a| a.key());
    let open_n = b.asks.iter().filter(|a| a.is_open()).count();

    let head = row![
        page_title(&t, "Ask me"),
        label(
            format!("{open_n} open"),
            TS_SM,
            if open_n > 0 { t.warn } else { t.text_faint }
        ),
        grow(),
        undo_input(
            UndoKey::new("ask.search", app.undo_scope("")),
            "Search questions and answers",
            &app.ask_ui.search,
            Message::AskSearch
        )
        .size(TS_SM)
        .width(Length::Fixed(240.0))
        .padding(Padding::from([4.0, SP_2]))
        .style(move |_, s| input_style(&t, s, false)),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);

    let mut list = column![].spacing(SP_2);
    let q = app.ask_ui.search.as_str();
    let open: Vec<&AskItem> = b
        .asks
        .iter()
        .filter(|a| a.is_open() && matches(a, q))
        .collect();
    let done: Vec<&AskItem> = b
        .asks
        .iter()
        .filter(|a| !a.is_open() && matches(a, q))
        .collect();
    list = list.push(bold(format!("OPEN · {}", open.len()), TS_XS, t.text_faint));
    if open.is_empty() {
        list = list.push(label("Nothing waiting for you.", TS_SM, t.text_faint));
    }
    for a in open {
        list = list.push(list_row(app, a, cur_key == Some(a.key())));
    }
    list = list.push(bold(
        format!("ANSWERED · {}", done.len()),
        TS_XS,
        t.text_faint,
    ));
    for a in done {
        list = list.push(list_row(app, a, cur_key == Some(a.key())));
    }
    let (bg, line) = (t.bg_surface, t.border);
    let left = container(scrollable(container(list).padding(SP_3)))
        .width(Length::Fixed(360.0))
        .height(Length::Fill)
        .style(move |_| boxed(bg, line, R_LG));

    let right: Element<'a, Message> = match cur {
        Some(a) => detail(app, a),
        None => container(
            column![
                label("✓", TS_2XL, t.text_faint),
                bold("No open questions", TS_MD, t.text),
                label(
                    "Agents put questions on their cards. They show up here and in the badge.",
                    TS_SM,
                    t.text_muted
                ),
                btn(
                    &t,
                    "Open the board",
                    Btn::Default,
                    Some(Message::Nav(crate::app::Screen::Board))
                ),
            ]
            .spacing(SP_2)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .into(),
    };
    let right = container(right)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| boxed(bg, line, R_LG));

    column![
        container(head).padding(Padding::from([SP_3, SP_4])),
        container(row![left, right].spacing(SP_3).height(Length::Fill))
            .padding(Padding {
                top: 0.0,
                right: SP_4,
                bottom: SP_4,
                left: SP_4
            })
            .height(Length::Fill),
    ]
    .into()
}

fn detail<'a>(app: &'a App, a: &'a AskItem) -> Element<'a, Message> {
    let t = app.t;
    let key = a.key();
    let open = a.is_open();
    let head_l: Element<'a, Message> = if a.chat {
        row![
            tag("from the chat", t.text_muted),
            bold("Question with no card", TS_MD, t.text)
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center)
        .into()
    } else {
        row![
            button(mono(a.card.clone(), TS_SM, t.accent))
                .padding(0)
                .style(|_, _| button::Style::default())
                .on_press(Message::BoardSelectOpen(a.card.clone())),
            bold(ellipsize(&a.card_title, 60), TS_MD, t.text),
            tag(a.card_status.label(), t.text_muted),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center)
        .into()
    };
    let head = row![
        head_l,
        grow(),
        btn_sm(
            &t,
            "Open in chat",
            Btn::Ghost,
            a.post
                .clone()
                .map(|p| Message::Chat(crate::chat::ChatMsg::Show(p)))
        ),
        label(format!("from {}", a.agent), TS_SM, t.text_muted),
        label(a.asked_at.clone().unwrap_or_default(), TS_SM, t.text_faint),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let mut body = column![head, super::md::view(&t, &a.q)].spacing(SP_3);

    // Options
    if !a.options.is_empty() {
        let picked = app.ask_ui.picks.get(&key).cloned().unwrap_or_default();
        let chosen: &[usize] = if open { &picked } else { &a.chosen };
        let mut opts = column![label(
            if a.multi {
                "Pick one or more"
            } else {
                "Pick one"
            },
            TS_XS,
            t.text_faint
        )]
        .spacing(SP_1);
        for (i, (name, detail)) in a.options.iter().enumerate() {
            let on = chosen.contains(&i);
            let mut txt = row![
                label(
                    if on { "◉" } else { "○" },
                    TS_MD,
                    if on { t.accent } else { t.text_faint }
                ),
                column![
                    label(name.clone(), TS_SM, t.text),
                    label(detail.clone().unwrap_or_default(), TS_XS, t.text_muted),
                ],
            ]
            .spacing(SP_2);
            if a.recommended == Some(i) {
                txt = txt.push(tag("suggested", t.ok));
            }
            let (bg, edge) = (
                if on { t.accent_weak } else { t.bg_sunken },
                if on { t.accent } else { t.border },
            );
            opts = opts.push(
                button(txt)
                    .width(Length::Fill)
                    .padding(SP_2)
                    .on_press_maybe(open.then_some(Message::AskOption(i)))
                    .style(move |_, _| button::Style {
                        background: Some(iced::Background::Color(bg)),
                        border: iced::Border {
                            color: edge,
                            width: 1.0,
                            radius: iced::border::radius(R_MD),
                        },
                        ..Default::default()
                    }),
            );
        }
        body = body.push(opts);
    }

    if open {
        let mut quick = row![label("Quick replies", TS_XS, t.text_faint)]
            .spacing(SP_1)
            .align_y(Alignment::Center);
        for q in QUICK {
            quick = quick.push(btn_sm(
                &t,
                q,
                Btn::Default,
                Some(Message::AskQuick(q.into())),
            ));
        }
        // Options need a card: a question from the chat has no quick replies (plan-m7 2.7).
        if !a.chat {
            body = body.push(quick);
        }
        let content = app.ask_ui.editors.get(&key).unwrap_or(&app.ask_ui.empty);
        let undo_key = UndoKey::new("ask.answer", app.undo_scope(&format!("{key:?}")));
        let undo_key_kb = undo_key.clone();
        let editor = text_editor(content) // undo-wired
            .placeholder(format!("Your answer to {}…", a.agent))
            .on_action(crate::ui::undo_on_action(
                &undo_key,
                content,
                Message::AskEditor,
            ))
            .key_binding(move |kp| {
                if let Some(b) = crate::ui::undo_key_binding(&undo_key_kb, content, &kp) {
                    return Some(b);
                }
                if kp.modifiers.command() && matches!(kp.key, keyboard::Key::Named(Named::Enter)) {
                    Some(text_editor::Binding::Custom(Message::AskSend))
                } else {
                    text_editor::Binding::from_key_press(kp)
                }
            })
            .height(Length::Fixed(110.0))
            .size(TS_MD)
            .padding(SP_3)
            .style(move |_, s| editor_style(&t, s, false));
        body = body.push(editor);
        body = body.push(
            row![
                label(
                    "Markdown · Ctrl+Enter to send · the answer is final, send a new message to follow up",
                    TS_XS,
                    t.text_faint
                ),
                grow(),
                {
                    let e: Element<'a, Message> = if a.chat {
                        btn(
                            &t,
                            "Dismiss",
                            Btn::Ghost,
                            a.post.clone().map(|p| Message::Chat(crate::chat::ChatMsg::Dismiss(p))),
                        )
                    } else {
                        iced::widget::Space::new().into()
                    };
                    e
                },
                btn(
                    &t,
                    if a.chat { "Send answer".to_string() } else { format!("Send to {}", a.agent) },
                    Btn::Primary,
                    app.ask_ui.can_send(a).then_some(Message::AskSend)
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        );
    } else {
        let (bg, line) = (t.bg_sunken, t.border);
        let mut ans = column![row![
            bold("Your answer", TS_SM, t.text),
            label(
                a.answered_at.clone().unwrap_or_default(),
                TS_XS,
                t.text_faint
            )
        ]
        .spacing(SP_2)]
        .spacing(SP_1);
        ans = ans.push(super::md::view(&t, a.answer.as_deref().unwrap_or("")));
        if let Some(d) = &a.delivery {
            let c = match d {
                AskDelivery::Failed(_) => t.danger,
                AskDelivery::Delivered => t.ok,
                _ => t.warn,
            };
            let how = a
                .proof
                .as_deref()
                .map(|p| format!(" (proof: {p})"))
                .unwrap_or_default();
            ans = ans.push(label(
                format!("To {}: {}{how}", a.agent, d.label()),
                TS_SM,
                c,
            ));
            if not_sent(a) {
                let (card, index) = a.key();
                ans = ans.push(btn_sm(
                    &t,
                    "Resend",
                    Btn::Primary,
                    Some(Message::AskResend { card, index }),
                ));
            }
        }
        body = body.push(
            container(ans)
                .padding(SP_3)
                .width(Length::Fill)
                .style(move |_| boxed(bg, line, R_MD)),
        );
    }
    scrollable(container(body).padding(SP_4)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(answer: Option<&str>, delivery: Option<AskDelivery>) -> AskItem {
        AskItem {
            card: "APP-1".into(),
            card_title: "t".into(),
            card_status: CardStatus::Blocked,
            index: 0,
            agent: "builder".into(),
            q: "Which?".into(),
            options: vec![],
            recommended: None,
            multi: false,
            asked_at: Some("2026-11-17T10:00:00Z".into()),
            answer: answer.map(str::to_owned),
            answered_at: None,
            chosen: vec![],
            delivery,
            proof: None,
            chat: false,
            post: None,
        }
    }

    #[test]
    fn the_draft_stays_until_the_engine_shows_the_answer() {
        let mut ui = AskUi::default();
        let open = ask(None, None);
        let key = open.key();
        ui.editors
            .insert(key.clone(), text_editor::Content::with_text("yes"));
        ui.sending.insert(key.clone(), 10);
        assert!(!ui.can_send(&open), "no second send while one is in flight");
        let b = BoardData {
            asks: vec![open.clone()],
            ..Default::default()
        };
        ui.settle(&b, 20);
        assert!(ui.editors.contains_key(&key), "still waiting");
        let done = BoardData {
            asks: vec![ask(Some("yes"), Some(AskDelivery::Queued))],
            ..Default::default()
        };
        ui.settle(&done, 21);
        assert!(!ui.editors.contains_key(&key) && ui.sending.is_empty());
    }

    #[test]
    fn an_unconfirmed_send_gives_up_and_keeps_the_draft() {
        let mut ui = AskUi::default();
        let open = ask(None, None);
        let key = open.key();
        ui.editors
            .insert(key.clone(), text_editor::Content::with_text("yes"));
        ui.sending.insert(key.clone(), 0);
        let b = BoardData {
            asks: vec![open.clone()],
            ..Default::default()
        };
        ui.settle(&b, WAIT_TICKS + 1);
        assert!(ui.editors.contains_key(&key) && ui.sending.is_empty());
        assert!(ui.can_send(&open));
    }

    #[test]
    fn only_a_not_sent_failure_offers_resend() {
        let a = ask(
            Some("x"),
            Some(AskDelivery::Failed("not sent: queue is full".into())),
        );
        assert!(not_sent(&a));
        let b = ask(
            Some("x"),
            Some(AskDelivery::Failed("agent archived".into())),
        );
        assert!(!not_sent(&b));
        assert!(!not_sent(&ask(Some("x"), Some(AskDelivery::Delivered))));
    }
}
