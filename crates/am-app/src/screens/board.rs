//! S5 Board (mockup: design/board.html). Four columns, cards with app-given keys, a detail
//! pane on the right, a "New card" dialog and the ticket prefix dialog. Moves go through the
//! ◀ ▶ buttons or the Status list (no drag and drop in Iced).

use iced::widget::{button, column, container, pick_list, row, scrollable, text_input};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message, NewCardMsg, NewCardState};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;

pub const UNASSIGNED: &str = "Unassigned";
pub const ALL_ASSIGNEES: &str = "All assignees";
const DONE_SHOWN: usize = 6;
const PRIOS: [&str; 3] = ["P1 · high", "P2 · normal", "P3 · low"];

#[derive(Default)]
pub struct BoardUi {
    pub selected: Option<String>,
    /// Empty: all assignees.
    pub who: String,
    pub text: String,
    pub show_all_done: bool,
    /// Title being typed for the selected card: (card, text).
    pub title_draft: Option<(String, String)>,
    /// Depends-on keys being typed for the selected card: (card, text).
    pub deps_draft: Option<(String, String)>,
}

pub fn prio_label(p: Option<u8>) -> &'static str {
    match p {
        Some(1) => PRIOS[0],
        Some(3) => PRIOS[2],
        _ => PRIOS[1],
    }
}

pub fn prio_from_label(s: &str) -> u8 {
    PRIOS
        .iter()
        .position(|p| *p == s)
        .map_or(2, |i| i as u8 + 1)
}

fn status_color(t: &Tokens, s: CardStatus) -> Color {
    match s {
        CardStatus::Todo => t.state_idle,
        CardStatus::Doing => t.state_active,
        CardStatus::Blocked => t.state_paused,
        CardStatus::Done => t.text_faint,
    }
}

fn prio_color(t: &Tokens, p: Option<u8>) -> Color {
    match p {
        Some(1) => t.danger,
        Some(3) => t.text_faint,
        _ => t.text_muted,
    }
}

/// Agents a card can be given to: not archived, plus the card's own assignee.
fn assignees(app: &App, current: Option<&str>) -> Vec<String> {
    let mut v = vec![UNASSIGNED.to_string()];
    if let Some(f) = &app.floor {
        v.extend(
            f.agents
                .iter()
                .filter(|a| !a.is_archived())
                .map(|a| a.id.clone()),
        );
    }
    if let Some(c) = current {
        if !v.iter().any(|x| x == c) {
            v.push(c.to_string());
        }
    }
    v
}

fn who_chip<'a>(t: &Tokens, app: &App, who: Option<&str>) -> Element<'a, Message> {
    let Some(id) = who else {
        return label("unassigned", TS_XS, t.text_faint).into();
    };
    let agent = app.agent(id);
    let gone = agent.is_none_or(|a| a.is_archived());
    let init: String = id
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let accent = agent.and_then(|a| match a.kind {
        AgentKind::Lead => Some(t.kind_lead),
        AgentKind::Temp => Some(t.kind_temp),
        AgentKind::Agent => None,
    });
    row![
        avatar_text(t, &init, if gone { None } else { accent }, 20.0),
        label(
            ellipsize(id, 16),
            TS_XS,
            if gone { t.text_faint } else { t.text_muted }
        ),
    ]
    .spacing(SP_1)
    .align_y(Alignment::Center)
    .into()
}

fn ask_flag<'a>(t: &Tokens, open: usize, answered: usize) -> Option<Element<'a, Message>> {
    if open > 0 {
        Some(tag(format!("? {open}"), t.warn))
    } else if answered > 0 {
        Some(tag(format!("✓ {answered}"), t.ok))
    } else {
        None
    }
}

fn card_view<'a>(app: &'a App, b: &'a BoardData, c: &'a CardView) -> Element<'a, Message> {
    let t = app.t;
    let selected = app.board_ui.selected.as_deref() == Some(c.id.as_str());
    let open = b.open_on(&c.id);
    let done = c.status == CardStatus::Done;
    let mut meta = row![who_chip(&t, app, c.assignee.as_deref()), grow()]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    for d in &c.deps {
        let open_dep = b.card(d).is_some_and(|x| x.status != CardStatus::Done);
        meta = meta.push(label(
            format!("⛓ {d}"),
            TS_XS,
            if open_dep { t.warn } else { t.text_faint },
        ));
    }
    if let Some(f) = ask_flag(&t, open, b.answered_on(&c.id)) {
        meta = meta.push(f);
    }
    let body = column![
        row![
            mono(c.id.clone(), TS_XS, t.text_muted),
            grow(),
            label(
                format!("P{}", c.priority.unwrap_or(2)),
                TS_XS,
                prio_color(&t, c.priority)
            )
            .font(UI_BOLD),
        ],
        label(
            ellipsize(&c.title, 70),
            TS_SM,
            if done { t.text_muted } else { t.text }
        ),
        meta,
    ]
    .spacing(SP_1);
    let (bg, line, hover) = (
        if selected {
            t.bg_selected
        } else {
            t.bg_surface
        },
        if open > 0 {
            t.warn
        } else if selected {
            t.accent
        } else {
            t.border
        },
        t.bg_raised,
    );
    let main = button(body)
        .width(Length::Fill)
        .padding(SP_2)
        .on_press(Message::BoardSelect(Some(c.id.clone())))
        .style(move |_, s| {
            let hovered = matches!(s, button::Status::Hovered);
            button::Style {
                background: Some(iced::Background::Color(if hovered { hover } else { bg })),
                border: iced::Border {
                    color: line,
                    width: 1.0,
                    radius: iced::border::radius(R_MD),
                },
                ..Default::default()
            }
        });
    let mut moves = row![grow()].spacing(SP_1);
    if let Some(p) = c.status.prev() {
        moves = moves.push(btn_sm(
            &t,
            "←",
            Btn::Ghost,
            Some(Message::BoardMove {
                card: c.id.clone(),
                to: p,
            }),
        ));
    }
    if let Some(n) = c.status.next() {
        moves = moves.push(btn_sm(
            &t,
            "→",
            Btn::Ghost,
            Some(Message::BoardMove {
                card: c.id.clone(),
                to: n,
            }),
        ));
    }
    column![main, moves].spacing(2).into()
}

fn matches(ui: &BoardUi, c: &CardView) -> bool {
    let who_ok = ui.who.is_empty() || c.assignee.as_deref() == Some(ui.who.as_str());
    let q = ui.text.trim().to_lowercase();
    who_ok && (q.is_empty() || format!("{} {}", c.id, c.title).to_lowercase().contains(&q))
}

fn column_view<'a>(app: &'a App, b: &'a BoardData, st: CardStatus) -> Element<'a, Message> {
    let t = app.t;
    let all: Vec<&CardView> = b.cards.iter().filter(|c| c.status == st).collect();
    let mut shown: Vec<&CardView> = all
        .iter()
        .copied()
        .filter(|c| matches(&app.board_ui, c))
        .collect();
    let mut hidden = 0;
    if st == CardStatus::Done {
        // Newest last in the file: show the latest few first.
        shown.reverse();
        if !app.board_ui.show_all_done && shown.len() > DONE_SHOWN {
            hidden = shown.len() - DONE_SHOWN;
            shown.truncate(DONE_SHOWN);
        }
    }
    let for_you = if st == CardStatus::Blocked {
        all.iter().filter(|c| b.open_on(&c.id) > 0).count()
    } else {
        0
    };
    let dot = status_color(&t, st);
    let mut head = row![
        label("●", TS_SM, dot),
        bold(st.column(), TS_SM, t.text),
        label(all.len().to_string(), TS_SM, t.text_faint),
        grow(),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if for_you > 0 {
        head = head.push(tag(format!("? {for_you} for you"), t.warn));
    }
    let mut cards = column![].spacing(SP_2);
    if shown.is_empty() {
        cards = cards.push(label("No cards", TS_SM, t.text_faint));
        if all.is_empty() {
            cards = cards.push(btn_sm(
                &t,
                "New card",
                Btn::Default,
                Some(Message::NewCardOpen),
            ));
        }
    }
    for c in shown {
        cards = cards.push(card_view(app, b, c));
    }
    if hidden > 0 {
        cards = cards.push(btn_sm(
            &t,
            format!("Show {hidden} older done cards"),
            Btn::Ghost,
            Some(Message::BoardShowDone),
        ));
    }
    if st == CardStatus::Todo {
        cards = cards.push(btn_sm(
            &t,
            "+ Add card",
            Btn::Ghost,
            Some(Message::NewCardOpen),
        ));
    }
    let (bg, line) = (t.bg_sunken, t.border);
    container(
        column![
            container(head).padding(Padding::from([SP_2, SP_3])),
            scrollable(container(cards).padding(Padding::from([0.0, SP_2]))).height(Length::Fill),
        ]
        .spacing(SP_1),
    )
    .width(Length::FillPortion(1))
    .height(Length::Fill)
    .style(move |_| boxed(bg, line, R_LG))
    .into()
}

pub fn view<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let Some(floor) = app.floor.as_ref() else {
        return label("No folder open.", TS_SM, t.text_faint).into();
    };
    let b = &floor.board;
    let mut who_opts = vec![ALL_ASSIGNEES.to_string()];
    who_opts.extend(assignees(app, None).into_iter().skip(1));
    let who_sel = if app.board_ui.who.is_empty() {
        ALL_ASSIGNEES.to_string()
    } else {
        app.board_ui.who.clone()
    };
    let head = row![
        page_title(&t, "Board"),
        mono("tasks.json", TS_XS, t.text_faint),
        grow(),
        pick_list(who_opts, Some(who_sel), Message::BoardWho)
            .text_size(TS_SM)
            .width(Length::Fixed(170.0))
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| pick_style(&t, s))
            .menu_style(move |_| menu_style(&t)),
        text_input("Filter by key or title", &app.board_ui.text)
            .on_input(Message::BoardFilter)
            .size(TS_SM)
            .width(Length::Fixed(200.0))
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| input_style(&t, s, false)),
        btn(
            &t,
            "¶ Plan",
            Btn::Default,
            Some(Message::Nav(crate::app::Screen::Plan))
        ),
        btn(&t, "+ New card", Btn::Primary, Some(Message::NewCardOpen)),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let mut page = column![container(head).padding(Padding::from([SP_3, SP_4]))].spacing(SP_2);
    if let Some(e) = &b.error {
        page = page.push(
            container(callout(
                &t,
                CalloutKind::Warn,
                "!",
                row![
                    label(
                        format!(
                            "tasks.json cannot be read right now ({e}). Showing the last good state."
                        ),
                        TS_SM,
                        t.text,
                    ),
                    btn(
                        &t,
                        "Retry",
                        Btn::Default,
                        Some(Message::Retry(crate::bridge::RetryTarget::Board))
                    ),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            ))
            .padding(Padding::from([0.0, SP_4])),
        );
    }
    let mut cols = row![].spacing(SP_3).height(Length::Fill);
    for st in CardStatus::ALL {
        cols = cols.push(column_view(app, b, st));
    }
    let mut body = row![container(cols).width(Length::Fill).height(Length::Fill)]
        .spacing(SP_3)
        .height(Length::Fill);
    if let Some(c) = app.board_ui.selected.as_deref().and_then(|id| b.card(id)) {
        body = body.push(detail(app, b, c));
    }
    page.push(container(body).padding(Padding {
        top: 0.0,
        right: SP_4,
        bottom: SP_4,
        left: SP_4,
    }))
    .into()
}

fn detail<'a>(app: &'a App, b: &'a BoardData, c: &'a CardView) -> Element<'a, Message> {
    let t = app.t;
    let (bg, line) = (t.bg_surface, t.border);
    let sc = status_color(&t, c.status);
    let head = row![
        mono(c.id.clone(), TS_SM, t.text_faint),
        badge(c.status.label(), sc, tint(sc, 0.15)),
        grow(),
        btn_sm(&t, "✕", Btn::Ghost, Some(Message::BoardSelect(None))),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let title_val = match &app.board_ui.title_draft {
        Some((id, s)) if *id == c.id => s.as_str(),
        _ => c.title.as_str(),
    };
    let title = text_input("Title", title_val)
        .on_input(Message::BoardTitle)
        .on_submit(Message::BoardTitleSave)
        .size(TS_LG)
        .padding(Padding::from([6.0, SP_2]))
        .style(move |_, s| input_style(&t, s, false));

    let status_pick = pick_list(CardStatus::ALL, Some(c.status), {
        let id = c.id.clone();
        move |to| Message::BoardMove {
            card: id.clone(),
            to,
        }
    })
    .text_size(TS_SM)
    .padding(Padding::from([4.0, SP_2]))
    .width(Length::Fill)
    .style(move |_, s| pick_style(&t, s))
    .menu_style(move |_| menu_style(&t));
    let who_pick = pick_list(
        assignees(app, c.assignee.as_deref()),
        Some(c.assignee.clone().unwrap_or_else(|| UNASSIGNED.into())),
        {
            let id = c.id.clone();
            move |who| Message::BoardAssignee {
                card: id.clone(),
                who,
            }
        },
    )
    .text_size(TS_SM)
    .padding(Padding::from([4.0, SP_2]))
    .width(Length::Fill)
    .style(move |_, s| pick_style(&t, s))
    .menu_style(move |_| menu_style(&t));
    let prio_pick = pick_list(
        PRIOS.map(String::from).to_vec(),
        Some(prio_label(c.priority).to_string()),
        {
            let id = c.id.clone();
            move |p| Message::BoardPriority {
                card: id.clone(),
                prio: prio_from_label(&p),
            }
        },
    )
    .text_size(TS_SM)
    .padding(Padding::from([4.0, SP_2]))
    .width(Length::Fill)
    .style(move |_, s| pick_style(&t, s))
    .menu_style(move |_| menu_style(&t));

    let k = |s: &'static str| container(label(s, TS_SM, t.text_faint)).width(Length::Fixed(84.0));
    let mut deps = row![].spacing(SP_1);
    if c.deps.is_empty() {
        deps = deps.push(label("none", TS_SM, t.text_faint));
    }
    for d in &c.deps {
        let txt = match b.card(d) {
            Some(o) => format!("{d} · {}", o.status),
            None => d.clone(),
        };
        deps = deps.push(btn_sm(
            &t,
            txt,
            Btn::Default,
            Some(Message::BoardSelect(Some(d.clone()))),
        ));
    }
    let deps_text = match &app.board_ui.deps_draft {
        Some((id, txt)) if *id == c.id => txt.clone(),
        _ => c.deps.join(", "),
    };
    let deps_edit = row![
        text_input("INV-17, INV-12", &deps_text)
            .on_input(Message::BoardDeps)
            .on_submit(Message::BoardDepsSave)
            .font(MONO)
            .size(TS_SM)
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, st| input_style(&t, st, false)),
        btn_sm(&t, "Save", Btn::Default, Some(Message::BoardDepsSave)),
    ]
    .spacing(SP_1)
    .align_y(Alignment::Center);
    let fields = column![
        row![k("Status"), status_pick].align_y(Alignment::Center),
        row![k("Assignee"), who_pick].align_y(Alignment::Center),
        row![k("Priority"), prio_pick].align_y(Alignment::Center),
        row![k("Depends on"), deps].align_y(Alignment::Center),
        row![k(""), deps_edit].align_y(Alignment::Center),
    ]
    .spacing(SP_2);

    let mut body = column![head, title, fields].spacing(SP_3);
    if c.status == CardStatus::Done {
        if let Some(a) = &c.assignee {
            let gone = app.agent(a).is_none_or(|x| x.is_archived());
            body = body.push(callout(
                &t,
                CalloutKind::Info,
                "ⓘ",
                label(
                    format!(
                        "Assigned to {a}{}. A done card keeps its assignee.",
                        if gone { " (archived or ended)" } else { "" }
                    ),
                    TS_SM,
                    t.text,
                ),
            ));
        }
    }

    // Questions
    let asks: Vec<&AskItem> = b.asks.iter().filter(|a| a.card == c.id).collect();
    body = body.push(bold(
        format!("QUESTIONS · {}", asks.len()),
        TS_XS,
        t.text_faint,
    ));
    if asks.is_empty() {
        body = body.push(label("No questions on this card.", TS_SM, t.text_faint));
    }
    for a in &asks {
        let state = if a.is_open() {
            tag("open", t.warn)
        } else {
            tag("answered", t.ok)
        };
        let mut q = column![
            row![
                label(a.agent.clone(), TS_XS, t.text_muted),
                label(a.asked_at.clone().unwrap_or_default(), TS_XS, t.text_faint),
                grow(),
                state
            ]
            .spacing(SP_2),
            label(ellipsize(&a.headline(), 80), TS_SM, t.text),
        ]
        .spacing(2);
        if let Some(ans) = &a.answer {
            q = q.push(label(
                format!("you: {}", ellipsize(ans, 80)),
                TS_SM,
                t.text_muted,
            ));
        }
        q = q.push(btn_sm(
            &t,
            if a.is_open() {
                "Answer on Ask me →"
            } else {
                "Open on Ask me"
            },
            if a.is_open() {
                Btn::Primary
            } else {
                Btn::Default
            },
            Some(Message::AskOpen {
                card: a.card.clone(),
                index: a.index,
            }),
        ));
        let (qb, ql) = (t.bg_sunken, t.border);
        body = body.push(
            container(q.spacing(SP_1))
                .padding(SP_2)
                .width(Length::Fill)
                .style(move |_| boxed(qb, ql, R_MD)),
        );
    }

    // History, from the questions (the engine's event log is not read by the UI).
    body = body.push(bold("HISTORY", TS_XS, t.text_faint));
    let mut hist: Vec<(String, String)> = Vec::new();
    for a in &asks {
        hist.push((
            a.asked_at.clone().unwrap_or_default(),
            format!("{} asked a question", a.agent),
        ));
        if let Some(at) = &a.answered_at {
            let how = a
                .delivery
                .as_ref()
                .map_or(String::new(), |d| format!(" ({})", d.label()));
            hist.push((
                at.clone(),
                format!("you answered · sent to {}{how}", a.agent),
            ));
        }
    }
    if c.status == CardStatus::Done {
        hist.push((
            String::new(),
            format!(
                "done · assignee {} kept",
                c.assignee.as_deref().unwrap_or("(none)")
            ),
        ));
    }
    if hist.is_empty() {
        body = body.push(label("Nothing recorded yet.", TS_SM, t.text_faint));
    }
    for (when, what) in hist.into_iter().rev() {
        body = body.push(
            row![
                label("•", TS_SM, t.text_faint),
                label(what, TS_SM, t.text).width(Length::Fill),
                label(when, TS_XS, t.text_faint)
            ]
            .spacing(SP_2),
        );
    }
    container(scrollable(container(body).padding(SP_3)))
        .width(Length::Fixed(340.0))
        .height(Length::Fill)
        .style(move |_| boxed(bg, line, R_LG))
        .into()
}

// ---- dialogs -------------------------------------------------------------------------------------

pub fn new_card_dialog<'a>(app: &'a App, s: &'a NewCardState) -> Element<'a, Message> {
    let t = app.t;
    let key = format!(
        "{}-{}",
        app.floor.as_ref().map_or("", |f| f.ticket_prefix.as_str()),
        app.floor.as_ref().map_or(0, |f| f.board.next_ticket)
    );
    let err = s.show_errors.then(|| s.error(app)).flatten();
    let field = |name: &'static str, w: Element<'a, Message>| -> Element<'a, Message> {
        column![label(name, TS_SM, t.text_muted), w]
            .spacing(SP_1)
            .into()
    };
    let title = text_input("What needs doing", &s.title)
        .on_input(|v| Message::NewCard(NewCardMsg::Title(v)))
        .on_submit(Message::NewCard(NewCardMsg::Submit))
        .size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .style(move |_, st| input_style(&t, st, s.show_errors && s.title.trim().is_empty()));
    let who = pick_list(assignees(app, None), Some(s.assignee.clone()), |v| {
        Message::NewCard(NewCardMsg::Assignee(v))
    })
    .text_size(TS_MD)
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_, st| pick_style(&t, st))
    .menu_style(move |_| menu_style(&t));
    let prio = pick_list(
        PRIOS.map(String::from).to_vec(),
        Some(prio_label(Some(s.priority)).to_string()),
        |v| Message::NewCard(NewCardMsg::Priority(prio_from_label(&v))),
    )
    .text_size(TS_MD)
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_, st| pick_style(&t, st))
    .menu_style(move |_| menu_style(&t));
    let deps = text_input("INV-17, INV-12", &s.deps)
        .on_input(|v| Message::NewCard(NewCardMsg::Deps(v)))
        .font(MONO)
        .size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .style(move |_, st| input_style(&t, st, err.is_some() && !s.title.trim().is_empty()));
    let col = pick_list(CardStatus::ALL, Some(s.status), |v| {
        Message::NewCard(NewCardMsg::Status(v))
    })
    .text_size(TS_MD)
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_, st| pick_style(&t, st))
    .menu_style(move |_| menu_style(&t));
    let mut body = column![
        field("Title", title.into()),
        row![
            field("Column", col.into()),
            field("Assignee", who.into()),
            field("Priority", prio.into())
        ]
        .spacing(SP_3),
        field("Depends on", deps.into()),
        label(
            "Keys of cards that must be done first. Unknown keys are refused.",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_3);
    if let Some(e) = s.show_errors.then(|| s.error(app)).flatten() {
        body = body.push(label(e, TS_SM, t.danger));
    }
    body = body.push(callout(
        &t,
        CalloutKind::Info,
        "ⓘ",
        label(
            "The orchestrator sees the card on the board and plans around it.",
            TS_SM,
            t.text,
        ),
    ));
    let (bg, line) = (t.bg_surface, t.border_strong);
    container(
        column![
            row![
                bold("New card", TS_LG, t.text),
                grow(),
                label(
                    format!("Key {key} · assigned by the app on save"),
                    TS_SM,
                    t.text_faint
                )
            ]
            .align_y(Alignment::Center),
            body,
            row![
                grow(),
                btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
                btn(
                    &t,
                    "Create card",
                    Btn::Primary,
                    Some(Message::NewCard(NewCardMsg::Submit))
                ),
            ]
            .spacing(SP_2),
        ]
        .spacing(SP_4),
    )
    .padding(SP_5)
    .width(Length::Fixed(W_DIALOG))
    .style(move |_| boxed(bg, line, R_LG))
    .into()
}

pub fn prefix_dialog<'a>(app: &'a App, value: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let valid = valid_prefix(value);
    let next = app.floor.as_ref().map_or(0, |f| f.board.next_ticket);
    let input = text_input("INV", value)
        .on_input(Message::PrefixEdit)
        .on_submit(Message::PrefixSave)
        .font(MONO)
        .size(TS_MD)
        .width(Length::Fixed(120.0))
        .padding(Padding::from([6.0, SP_3]))
        .style(move |_, s| input_style(&t, s, !valid));
    let (bg, line) = (t.bg_surface, t.border_strong);
    container(
        column![
            bold("Ticket key prefix", TS_LG, t.text),
            label("Prefix for this folder", TS_SM, t.text_muted),
            input,
            label(
                "2 to 6 letters or digits, starting with a letter.",
                TS_XS,
                if valid { t.text_faint } else { t.danger }
            ),
            callout(
                &t,
                CalloutKind::Warn,
                "!",
                label(
                    format!("Only new cards get the new prefix. Existing keys never change, so messages that mention them stay valid. The counter continues (next: {next})."),
                    TS_SM,
                    t.text
                )
            ),
            row![
                grow(),
                btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
                btn(
                    &t,
                    "Save",
                    Btn::Primary,
                    valid.then_some(Message::PrefixSave)
                ),
            ]
            .spacing(SP_2),
        ]
        .spacing(SP_3),
    )
    .padding(SP_5)
    .width(Length::Fixed(460.0))
    .style(move |_| boxed(bg, line, R_LG))
    .into()
}

pub fn valid_prefix(s: &str) -> bool {
    let n = s.chars().count();
    (2..=6).contains(&n)
        && s.chars().all(|c| c.is_ascii_alphanumeric())
        && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_rules() {
        assert!(valid_prefix("INV"));
        assert!(valid_prefix("A1"));
        assert!(!valid_prefix("I"));
        assert!(!valid_prefix("1AB"));
        assert!(!valid_prefix("TOOLONG1"));
        assert!(!valid_prefix("IN-V"));
    }

    #[test]
    fn priority_labels_round_trip() {
        for p in 1..=3u8 {
            assert_eq!(prio_from_label(prio_label(Some(p))), p);
        }
        assert_eq!(prio_from_label("?"), 2);
    }
}
