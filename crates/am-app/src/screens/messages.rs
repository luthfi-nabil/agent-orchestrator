//! Messages: the per-agent tab (M1-F05, inbox and sent) and the floor-wide
//! message view (added by the user decision of 2026-11-12). Also the
//! Sending moved to the composer under each terminal and to the Chat screen (milestone 7); the
//! old compose dialog is gone.

use iced::widget::{button, column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message, MsgDir};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

#[derive(Debug)]
pub struct MsgUi {
    pub dir: MsgDir,
    pub search: String,
    pub act: Option<Act>,
    pub selected: Option<String>,
}

impl Default for MsgUi {
    fn default() -> Self {
        Self {
            dir: MsgDir::All,
            search: String::new(),
            act: None,
            selected: None,
        }
    }
}

pub fn matches_text(m: &MessageView, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    [&m.id, &m.from, &m.to, &m.subject, &m.body]
        .iter()
        .any(|s| s.to_lowercase().contains(&q))
        || m.work
            .as_deref()
            .is_some_and(|w| w.to_lowercase().contains(&q))
}

/// Messages an agent sent or received, newest first. `broadcast` reaches everyone.
pub fn for_agent<'a>(all: &'a [MessageView], id: &str) -> Vec<&'a MessageView> {
    let mut v: Vec<&MessageView> = all
        .iter()
        .filter(|m| m.from == id || m.to == id || m.to == "broadcast")
        .collect();
    v.reverse();
    v
}

// ---------------------------------------------------------------- agent tab

pub fn agent_tab<'a>(app: &'a App, agent_id: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let Some(floor) = app.floor.as_ref() else {
        return label("No folder open.", TS_SM, t.text_faint).into();
    };
    let mine = for_agent(&floor.messages, agent_id);
    let inbox = mine
        .iter()
        .filter(|m| m.to == agent_id || m.to == "broadcast")
        .count();
    let sent = mine.iter().filter(|m| m.from == agent_id).count();
    let dir = app.msg_ui.dir;
    let shown: Vec<&MessageView> = mine
        .into_iter()
        .filter(|m| match dir {
            MsgDir::All => true,
            MsgDir::Inbox => m.to == agent_id || m.to == "broadcast",
            MsgDir::Sent => m.from == agent_id,
        })
        .filter(|m| matches_text(m, &app.msg_ui.search))
        .collect();

    let tools = row![
        segmented(
            &t,
            vec![
                (format!("All {}", inbox + sent), MsgDir::All),
                (format!("Inbox {inbox}"), MsgDir::Inbox),
                (format!("Sent {sent}"), MsgDir::Sent),
            ],
            dir,
            Message::MsgDir,
        ),
        grow(),
        search_box(app, "Work id or text", 150.0),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let name = floor
        .agents
        .iter()
        .find(|a| a.id == agent_id)
        .map_or(agent_id.to_string(), |a| a.name.clone());
    // The "New message" button is gone (plan-m7 section 4): two other ways to write are named.
    let hint = row![
        label(
            format!("To write to {name}, use the composer under its terminal or post in the"),
            TS_SM,
            t.text_muted
        ),
        btn_sm(
            &t,
            "Chat",
            Btn::Ghost,
            Some(Message::Nav(crate::app::Screen::Chat))
        ),
    ]
    .spacing(SP_1)
    .align_y(Alignment::Center);
    column![
        container(hint).padding(Padding::from([SP_2, SP_4])),
        list_and_detail(app, shown, Some(agent_id), tools.into(), 380.0),
    ]
    .into()
}

fn search_box<'a>(app: &App, ph: &'static str, w: f32) -> Element<'a, Message> {
    let t = app.t;
    undo_input(
        UndoKey::new("messages.search", app.undo_scope("")),
        ph,
        &app.msg_ui.search,
        Message::MsgSearch,
    )
    .size(TS_SM)
    .padding(Padding::from([4.0, SP_2]))
    .width(Length::Fixed(w))
    .style(move |_, s| input_style(&t, s, false))
    .into()
}

// ---------------------------------------------------------------- floor-wide

pub fn floor_view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let Some(floor) = app.floor.as_ref() else {
        return label("No folder open.", TS_SM, t.text_faint).into();
    };
    let mut all: Vec<&MessageView> = floor.messages.iter().collect();
    all.reverse();
    let total = all.len();
    let failed = all
        .iter()
        .filter(|m| matches!(m.delivery, Delivery::Failed(_)))
        .count();
    let shown: Vec<&MessageView> = all
        .into_iter()
        .filter(|m| app.msg_ui.act.is_none_or(|a| m.act == a))
        .filter(|m| matches_text(m, &app.msg_ui.search))
        .collect();

    let mut acts = vec![("All".to_string(), None)];
    for a in [
        Act::Request,
        Act::Inform,
        Act::Note,
        Act::Query,
        Act::Done,
        Act::Refuse,
    ] {
        acts.push((a.label().to_string(), Some(a)));
    }
    let head = container(
        row![
            page_title(&t, "Messages"),
            label(format!("{total} on this floor"), TS_SM, t.text_muted),
            if failed > 0 {
                Element::from(badge(format!("{failed} failed"), t.danger, t.danger_weak))
            } else {
                Element::from(grow())
            },
            grow(),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_4, SP_6]));
    let tools = row![
        segmented(&t, acts, app.msg_ui.act, Message::MsgAct),
        grow(),
        search_box(app, "Agent, work id or text", 220.0),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let bg = t.bg_surface;
    container(column![
        head,
        hline(&t),
        list_and_detail(app, shown, None, tools.into(), 520.0)
    ])
    .style(move |_| fill(bg))
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

// ---------------------------------------------------------------- shared

/// `perspective`: the agent whose tab this is (↙ received, ↗ sent); `None` on the floor-wide view.
fn list_and_detail<'a>(
    app: &'a App,
    shown: Vec<&'a MessageView>,
    perspective: Option<&'a str>,
    tools: Element<'a, Message>,
    list_w: f32,
) -> Element<'a, Message> {
    let t = app.t;
    let selected = app
        .msg_ui
        .selected
        .as_ref()
        .and_then(|id| shown.iter().find(|m| &m.id == id).copied())
        .or_else(|| shown.first().copied());

    let mut list = column![];
    if shown.is_empty() {
        list = list.push(
            container(label("No messages match.", TS_SM, t.text_faint))
                .padding(SP_6)
                .width(Length::Fill),
        );
    }
    for m in &shown {
        let on = selected.is_some_and(|s| s.id == m.id);
        list = list
            .push(message_row(app, m, perspective, on))
            .push(hline(&t));
    }
    let left = column![
        container(tools)
            .padding(Padding::from([SP_2, SP_3]))
            .width(Length::Fill),
        hline(&t),
        scrollable(list).height(Length::Fill).width(Length::Fill),
    ]
    .width(Length::Fixed(list_w));

    let right: Element<'a, Message> = match selected {
        Some(m) => detail(app, m, perspective),
        None => container(label("Select a message.", TS_SM, t.text_faint))
            .center(Length::Fill)
            .into(),
    };
    let divider = container(iced::widget::Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| fill(t.border));
    row![
        left,
        divider,
        container(right).width(Length::Fill).height(Length::Fill)
    ]
    .height(Length::Fill)
    .into()
}

fn message_row<'a>(
    app: &'a App,
    m: &'a MessageView,
    perspective: Option<&'a str>,
    on: bool,
) -> Element<'a, Message> {
    let t = app.t;
    let glyph = match perspective {
        Some(p) if m.from == p => label("↗", TS_MD, t.text_faint),
        Some(_) => label("↙", TS_MD, t.accent),
        None => label("→", TS_MD, t.text_faint),
    };
    let who = match perspective {
        Some(p) if m.from == p => format!("to {}", m.to),
        Some(_) => format!("from {}", m.from),
        None => format!("{} → {}", m.from, m.to),
    };
    let status_color = match &m.delivery {
        Delivery::Failed(_) => t.danger,
        Delivery::WakePending | Delivery::Batched => t.warn,
        _ => t.text_faint,
    };
    let mut meta = row![act_badge(&t, m.act), label(who, TS_XS, t.text_muted)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if let Some(w) = &m.work {
        meta = meta.push(mono(w.clone(), TS_XS, t.text_faint));
    }
    meta = meta
        .push(grow())
        .push(label(m.time.clone(), TS_XS, t.text_faint));
    let body = column![
        meta,
        label(ellipsize(&m.subject, 70), TS_MD, t.text),
        label(m.delivery.label(), TS_XS, status_color),
    ]
    .spacing(3)
    .width(Length::Fill);
    button(row![glyph, body].spacing(SP_3))
        .width(Length::Fill)
        .padding(Padding::from([SP_3, SP_4]))
        .style(move |_, s| {
            let mut st = button_style(&t, if on { Btn::Selected } else { Btn::Row }, s);
            st.border.radius = 0.into();
            st.border.width = 0.0;
            st
        })
        .on_press(Message::SelectMsg(m.id.clone()))
        .into()
}

fn detail<'a>(
    app: &'a App,
    m: &'a MessageView,
    perspective: Option<&'a str>,
) -> Element<'a, Message> {
    let t = app.t;
    let kv = |k: &'static str, v: Element<'a, Message>| -> Element<'a, Message> {
        row![
            container(label(k, TS_SM, t.text_faint)).width(Length::Fixed(96.0)),
            v
        ]
        .spacing(SP_3)
        .into()
    };
    let mut grid = column![
        kv("From", label(m.from.clone(), TS_SM, t.text).into()),
        kv("To", label(m.to.clone(), TS_SM, t.text).into()),
        kv("Act", act_badge(&t, m.act)),
        kv("Time", label(m.time.clone(), TS_SM, t.text).into()),
    ]
    .spacing(6);
    if let Some(w) = &m.work {
        grid = grid.push(kv("Work", mono(w.clone(), TS_SM, t.text).into()));
    }
    if let Some(r) = &m.in_reply_to {
        grid = grid.push(kv("In reply to", mono(r.clone(), TS_SM, t.text).into()));
    }
    grid = grid
        .push(kv("Hops", label(m.hops.to_string(), TS_SM, t.text).into()))
        .push(kv(
            "Delivery",
            label(m.delivery.label(), TS_SM, t.text).into(),
        ))
        .push(kv(
            "Message id",
            mono(m.id.clone(), TS_XS, t.text_faint).into(),
        ));

    let mut actions = row![].spacing(SP_2);
    if let Some(p) = perspective {
        actions = actions.push(btn(
            &t,
            "✉ Write",
            Btn::Default,
            Some(Message::OpenCompose(p.to_string())),
        ));
    } else if m.from != "user" {
        actions = actions.push(btn(
            &t,
            "✉ Write to sender",
            Btn::Default,
            Some(Message::OpenCompose(m.from.clone())),
        ));
    }

    let body_box = container(label(
        if m.body.is_empty() {
            "(no body)".to_string()
        } else {
            m.body.clone()
        },
        TS_MD,
        t.text,
    ))
    .padding(SP_4)
    .width(Length::Fill)
    .style(move |_| boxed(t.bg_app, t.border, R_MD));
    scrollable(
        column![
            row![bold(m.subject.clone(), TS_LG, t.text), grow(), actions]
                .align_y(Alignment::Center),
            grid,
            body_box,
        ]
        .spacing(SP_4)
        .padding(SP_6),
    )
    .height(Length::Fill)
    .into()
}
