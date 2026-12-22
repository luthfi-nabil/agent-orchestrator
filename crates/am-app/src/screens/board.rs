//! S5 Board (mockup: design/board.html). Four columns, cards with app-given keys, a detail
//! pane on the right, a "New card" dialog and the ticket prefix dialog. Moves go through the
//! ◀ ▶ buttons or the Status list (no drag and drop in Iced).

use std::collections::HashSet;

use iced::widget::{button, column, container, pick_list, row, scrollable, text_input};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message, NewCardMsg, NewCardState};
use crate::model::*;
use crate::prd::{PrdMsg, PrdStatus};
use crate::theme::*;
use crate::ui::*;

pub const UNASSIGNED: &str = "Unassigned";
pub const ALL_ASSIGNEES: &str = "All assignees";
pub const UNLINKED_PRD: &str = "unlinked";
const NONE_PRD_OPT: &str = "None (unlinked)";
const DONE_SHOWN: usize = 6;
const PRIOS: [&str; 3] = ["P1 · high", "P2 · normal", "P3 · low"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoardViewMode {
    #[default]
    Columns,
    ByPrd,
}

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
    /// M25: `""` = All PRDs, `"unlinked"` = Unlinked cards, `"PRD-N"` = specific PRD.
    pub prd_filter: String,
    pub view_mode: BoardViewMode,
    pub strip_open: bool,
    pub show_archived_prds: bool,
    pub collapsed_prd_groups: HashSet<String>,
}

impl Default for BoardUi {
    fn default() -> Self {
        Self {
            selected: None,
            who: String::new(),
            text: String::new(),
            show_all_done: false,
            title_draft: None,
            deps_draft: None,
            prd_filter: String::new(),
            view_mode: BoardViewMode::Columns,
            strip_open: true,
            show_archived_prds: false,
            collapsed_prd_groups: HashSet::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PrdFilterOpt {
    key: String,
    label: String,
}

impl std::fmt::Display for PrdFilterOpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrdPickOpt {
    pub(crate) id: Option<String>,
    pub(crate) label: String,
}

impl std::fmt::Display for PrdPickOpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub(crate) fn prd_pick_options(
    prds: &[crate::prd::PrdSummary],
    current: Option<&str>,
) -> Vec<PrdPickOpt> {
    let mut v = vec![PrdPickOpt {
        id: None,
        label: NONE_PRD_OPT.to_owned(),
    }];
    for p in prds {
        v.push(PrdPickOpt {
            id: Some(p.id.clone()),
            label: p.display_label(),
        });
    }
    if let Some(cur_id) = current {
        if !prds.iter().any(|p| p.id == cur_id) {
            v.push(PrdPickOpt {
                id: Some(cur_id.to_owned()),
                label: format!("{cur_id} (missing)"),
            });
        }
    }
    v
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
    let mut top_row = row![mono(c.id.clone(), TS_XS, t.text_muted)]
        .spacing(SP_1)
        .align_y(Alignment::Center);
    if let Some(pid) = &c.prd {
        let status = app
            .floor
            .as_ref()
            .and_then(|f| f.prds.find(pid))
            .map(|p| p.status);
        top_row = top_row.push(super::prd::prd_key_chip(&t, pid, status));
    }
    top_row = top_row.push(grow()).push(
        label(
            format!("P{}", c.priority.unwrap_or(2)),
            TS_XS,
            prio_color(&t, c.priority),
        )
        .font(UI_BOLD),
    );
    let body = column![
        top_row,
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

pub(crate) fn effective_prd_filter<'a>(
    ui: &'a BoardUi,
    prds: &[crate::prd::PrdSummary],
) -> &'a str {
    let f = ui.prd_filter.as_str();
    if prds.is_empty() || f.is_empty() {
        ""
    } else if f == UNLINKED_PRD {
        UNLINKED_PRD
    } else if prds
        .iter()
        .any(|p| p.id == f && (p.status != PrdStatus::Archived || ui.show_archived_prds))
    {
        f
    } else {
        ""
    }
}

pub(crate) fn matches(ui: &BoardUi, c: &CardView, active_prd_filter: &str) -> bool {
    let who_ok = ui.who.is_empty() || c.assignee.as_deref() == Some(ui.who.as_str());
    let prd_ok = if active_prd_filter.is_empty() {
        true
    } else if active_prd_filter == UNLINKED_PRD {
        c.prd.is_none()
    } else {
        c.prd.as_deref() == Some(active_prd_filter)
    };
    let q = ui.text.trim().to_lowercase();
    who_ok
        && prd_ok
        && (q.is_empty() || format!("{} {}", c.id, c.title).to_lowercase().contains(&q))
}

fn column_view<'a>(
    app: &'a App,
    b: &'a BoardData,
    st: CardStatus,
    active_prd_filter: &str,
) -> Element<'a, Message> {
    let t = app.t;
    let all: Vec<&CardView> = b.cards.iter().filter(|c| c.status == st).collect();
    let mut shown: Vec<&CardView> = all
        .iter()
        .copied()
        .filter(|c| matches(&app.board_ui, c, active_prd_filter))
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
    let has_prds = !floor.prds.items.is_empty();
    let active_prd_filter = effective_prd_filter(&app.board_ui, &floor.prds.items);
    let mut who_opts = vec![ALL_ASSIGNEES.to_string()];
    who_opts.extend(assignees(app, None).into_iter().skip(1));
    let who_sel = if app.board_ui.who.is_empty() {
        ALL_ASSIGNEES.to_string()
    } else {
        app.board_ui.who.clone()
    };

    let mut head = row![
        page_title(&t, "Board"),
        mono("tasks.json", TS_XS, t.text_faint),
        grow(),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    if has_prds {
        let mut prd_opts = vec![PrdFilterOpt {
            key: String::new(),
            label: format!("All PRDs ({})", b.cards.len()),
        }];
        for p in &floor.prds.items {
            if p.status != PrdStatus::Archived || app.board_ui.show_archived_prds {
                prd_opts.push(PrdFilterOpt {
                    key: p.id.clone(),
                    label: p.display_label(),
                });
            }
        }
        let unlinked_n = b.cards.iter().filter(|c| c.prd.is_none()).count();
        prd_opts.push(PrdFilterOpt {
            key: UNLINKED_PRD.to_owned(),
            label: format!("Unlinked ({unlinked_n})"),
        });
        let cur_prd = prd_opts
            .iter()
            .find(|o| o.key == active_prd_filter)
            .cloned()
            .or_else(|| prd_opts.first().cloned());
        head = head
            .push(
                pick_list(prd_opts, cur_prd, |o| Message::BoardPrdFilter(o.key))
                    .text_size(TS_SM)
                    .width(Length::Fixed(190.0))
                    .padding(Padding::from([4.0, SP_2]))
                    .style(move |_, s| pick_style(&t, s))
                    .menu_style(move |_| menu_style(&t)),
            )
            .push(segmented(
                &t,
                vec![
                    ("Columns".to_owned(), BoardViewMode::Columns),
                    ("By PRD".to_owned(), BoardViewMode::ByPrd),
                ],
                app.board_ui.view_mode,
                Message::BoardViewMode,
            ))
            .push(btn_sm(
                &t,
                if app.board_ui.strip_open {
                    "▴ Strip"
                } else {
                    "▾ Strip"
                },
                Btn::Ghost,
                Some(Message::BoardToggleStrip),
            ));
    }

    head = head
        .push(
            pick_list(who_opts, Some(who_sel), Message::BoardWho)
                .text_size(TS_SM)
                .width(Length::Fixed(156.0))
                .padding(Padding::from([4.0, SP_2]))
                .style(move |_, s| pick_style(&t, s))
                .menu_style(move |_| menu_style(&t)),
        )
        .push(
            text_input("Filter by key or title", &app.board_ui.text)
                .on_input(Message::BoardFilter)
                .size(TS_SM)
                .width(Length::Fixed(180.0))
                .padding(Padding::from([4.0, SP_2]))
                .style(move |_, s| input_style(&t, s, false)),
        )
        .push(btn(
            &t,
            "◫ PRDs",
            Btn::Default,
            Some(Message::Nav(crate::app::Screen::Prds)),
        ))
        .push(btn(
            &t,
            "¶ Plan",
            Btn::Default,
            Some(Message::Nav(crate::app::Screen::Plan)),
        ))
        .push(btn(
            &t,
            "+ New card",
            Btn::Primary,
            Some(Message::NewCardOpen),
        ));

    let mut page =
        column![container(head.wrap().vertical_spacing(SP_2)).padding(Padding::from([SP_3, SP_4]))]
            .spacing(SP_2);
    if has_prds && app.board_ui.strip_open {
        page = page.push(prd_parent_strip(app, floor, active_prd_filter));
    }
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
    let main_area: Element<'a, Message> =
        if has_prds && app.board_ui.view_mode == BoardViewMode::ByPrd {
            by_prd_view(app, floor, active_prd_filter)
        } else {
            let mut cols = row![].spacing(SP_3).height(Length::Fill);
            for st in CardStatus::ALL {
                cols = cols.push(column_view(app, b, st, active_prd_filter));
            }
            container(cols)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };
    let mut body = row![main_area].spacing(SP_3).height(Length::Fill);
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

fn prd_parent_strip<'a>(
    app: &'a App,
    floor: &'a FloorSnapshot,
    active_prd_filter: &str,
) -> Element<'a, Message> {
    let t = app.t;
    let b = &floor.board;
    let mut strip = row![].spacing(SP_2).align_y(Alignment::Start);

    let all_on = active_prd_filter.is_empty();
    strip = strip.push(
        button(
            column![
                bold("All PRDs", TS_SM, t.text),
                label(format!("{} cards", b.cards.len()), TS_XS, t.text_muted),
            ]
            .spacing(4),
        )
        .padding(Padding::from([SP_2, SP_3]))
        .style(move |_, s| {
            let mut st = button_style(&t, if all_on { Btn::Selected } else { Btn::Default }, s);
            if all_on {
                st.border.color = t.accent;
            }
            st
        })
        .on_press(Message::BoardPrdFilter(String::new())),
    );

    let archived_count = floor
        .prds
        .items
        .iter()
        .filter(|p| p.status == PrdStatus::Archived)
        .count();
    for p in floor
        .prds
        .items
        .iter()
        .filter(|p| app.board_ui.show_archived_prds || p.status != PrdStatus::Archived)
    {
        let (done, total, _, blocked) = super::prd::prd_progress_stats(&b.cards, &p.id);
        let on = active_prd_filter == p.id;
        let next_filter = if on { String::new() } else { p.id.clone() };
        let open_btn = btn_sm(
            &t,
            "↗",
            Btn::Ghost,
            Some(Message::Prd(PrdMsg::Open(p.id.clone()))),
        );
        let card_btn = button(
            column![
                row![
                    super::prd::prd_key_chip(&t, &p.id, Some(p.status)),
                    super::prd::prd_status_pill(&t, p.status),
                    grow(),
                    open_btn,
                ]
                .spacing(SP_1)
                .align_y(Alignment::Center),
                label(ellipsize(&p.title, 26), TS_SM, t.text).font(UI_BOLD),
                super::prd::progress_bar(&t, done, total, blocked, 88.0),
            ]
            .spacing(4)
            .width(Length::Fixed(210.0)),
        )
        .padding(Padding::from([SP_2, SP_2]))
        .style(move |_, s| {
            let mut st = button_style(&t, if on { Btn::Selected } else { Btn::Default }, s);
            if on {
                st.border.color = t.accent;
            }
            st
        })
        .on_press(Message::BoardPrdFilter(next_filter));
        strip = strip.push(card_btn);
    }

    let unlinked_total = b.cards.iter().filter(|c| c.prd.is_none()).count();
    let unlinked_done = b
        .cards
        .iter()
        .filter(|c| c.prd.is_none() && c.status == CardStatus::Done)
        .count();
    let unlinked_on = active_prd_filter == UNLINKED_PRD;
    strip = strip.push(
        button(
            column![
                bold(format!("Unlinked ({unlinked_total})"), TS_SM, t.text),
                label(
                    format!("{unlinked_done}/{unlinked_total} done"),
                    TS_XS,
                    t.text_muted
                ),
            ]
            .spacing(4),
        )
        .padding(Padding::from([SP_2, SP_3]))
        .style(move |_, s| {
            let mut st = button_style(
                &t,
                if unlinked_on {
                    Btn::Selected
                } else {
                    Btn::Default
                },
                s,
            );
            if unlinked_on {
                st.border.color = t.accent;
            }
            st
        })
        .on_press(Message::BoardPrdFilter(if unlinked_on {
            String::new()
        } else {
            UNLINKED_PRD.to_owned()
        })),
    );

    if archived_count > 0 {
        strip = strip.push(
            container(btn_sm(
                &t,
                if app.board_ui.show_archived_prds {
                    "Hide archived".to_owned()
                } else {
                    format!("Show archived ({archived_count})")
                },
                Btn::Ghost,
                Some(Message::BoardToggleArchivedPrds),
            ))
            .align_y(Alignment::Center),
        );
    }

    container(
        scrollable(strip)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(4).scroller_width(4),
            ))
            .width(Length::Fill),
    )
    .padding(Padding::from([0.0, SP_4]))
    .width(Length::Fill)
    .into()
}

fn by_prd_view<'a>(
    app: &'a App,
    floor: &'a FloorSnapshot,
    active_prd_filter: &str,
) -> Element<'a, Message> {
    let t = app.t;
    let b = &floor.board;
    let mut groups = column![].spacing(SP_3).width(Length::Fill);

    let mut sections: Vec<(Option<&crate::prd::PrdSummary>, String)> = Vec::new();
    for p in &floor.prds.items {
        let include_archived = app.board_ui.show_archived_prds || active_prd_filter == p.id;
        if p.status == PrdStatus::Archived && !include_archived {
            continue;
        }
        if !active_prd_filter.is_empty() && active_prd_filter != p.id {
            continue;
        }
        sections.push((Some(p), p.id.clone()));
    }
    if active_prd_filter.is_empty() || active_prd_filter == UNLINKED_PRD {
        sections.push((None, UNLINKED_PRD.to_owned()));
    }

    for (prd_opt, group_key) in sections {
        let collapsed = app.board_ui.collapsed_prd_groups.contains(&group_key);
        let group_cards: Vec<&CardView> = b
            .cards
            .iter()
            .filter(|c| match prd_opt {
                Some(p) => c.prd.as_deref() == Some(p.id.as_str()),
                None => c.prd.is_none(),
            })
            .filter(|c| matches(&app.board_ui, c, active_prd_filter))
            .collect();
        let all_group_cards: Vec<&CardView> = b
            .cards
            .iter()
            .filter(|c| match prd_opt {
                Some(p) => c.prd.as_deref() == Some(p.id.as_str()),
                None => c.prd.is_none(),
            })
            .collect();
        let done_n = all_group_cards
            .iter()
            .filter(|c| c.status == CardStatus::Done)
            .count();
        let blk_n = all_group_cards
            .iter()
            .filter(|c| c.status == CardStatus::Blocked)
            .count();

        let mut head = row![btn_sm(
            &t,
            if collapsed { "▸" } else { "▾" },
            Btn::Ghost,
            Some(Message::BoardTogglePrdGroup(group_key.clone())),
        )]
        .spacing(SP_2)
        .align_y(Alignment::Center);
        if let Some(p) = prd_opt {
            head = head
                .push(super::prd::prd_key_chip(&t, &p.id, Some(p.status)))
                .push(bold(p.title.clone(), TS_MD, t.text))
                .push(super::prd::prd_status_pill(&t, p.status));
        } else {
            head = head.push(bold("Unlinked cards", TS_MD, t.text_muted));
        }
        head = head
            .push(super::prd::progress_bar(
                &t,
                done_n,
                all_group_cards.len(),
                blk_n,
                96.0,
            ))
            .push(grow());
        if let Some(p) = prd_opt {
            head = head.push(btn_sm(
                &t,
                "Open PRD",
                Btn::Default,
                Some(Message::Prd(PrdMsg::Open(p.id.clone()))),
            ));
        }
        head = head.push(btn_sm(
            &t,
            "+ Add card",
            Btn::Default,
            Some(Message::NewCardOpenForPrd(prd_opt.map(|p| p.id.clone()))),
        ));

        let mut group_col = column![container(head).padding(Padding::from([SP_2, SP_3]))];
        if !collapsed {
            let mut cols = row![].spacing(SP_2).padding(Padding {
                top: 0.0,
                right: SP_3,
                bottom: SP_3,
                left: SP_3,
            });
            for st in CardStatus::ALL {
                let col_cards: Vec<&CardView> = group_cards
                    .iter()
                    .copied()
                    .filter(|c| c.status == st)
                    .collect();
                let mut list = column![row![
                    label("●", TS_XS, status_color(&t, st)),
                    bold(st.column(), TS_XS, t.text_muted),
                    label(col_cards.len().to_string(), TS_XS, t.text_faint),
                ]
                .spacing(SP_1)
                .align_y(Alignment::Center)]
                .spacing(SP_2);
                if col_cards.is_empty() {
                    list = list.push(label("—", TS_XS, t.text_faint));
                } else {
                    for c in col_cards {
                        list = list.push(card_view(app, b, c));
                    }
                }
                cols = cols.push(
                    container(list)
                        .width(Length::FillPortion(1))
                        .padding(SP_2)
                        .style(move |_| boxed(t.bg_sunken, t.border, R_MD)),
                );
            }
            group_col = group_col.push(hline(&t)).push(cols);
        }
        groups = groups.push(
            container(group_col)
                .width(Length::Fill)
                .style(move |_| boxed(t.bg_surface, t.border, R_LG)),
        );
    }

    scrollable(groups)
        .width(Length::Fill)
        .height(Length::Fill)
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
    let mut fields = column![
        row![k("Status"), status_pick].align_y(Alignment::Center),
        row![k("Assignee"), who_pick].align_y(Alignment::Center),
        row![k("Priority"), prio_pick].align_y(Alignment::Center),
    ]
    .spacing(SP_2);

    if let Some(floor) = &app.floor {
        if !floor.prds.items.is_empty() || c.prd.is_some() {
            let opts = prd_pick_options(&floor.prds.items, c.prd.as_deref());
            let cur = opts
                .iter()
                .find(|o| o.id == c.prd)
                .cloned()
                .or_else(|| opts.first().cloned());
            let card_id = c.id.clone();
            let prd_pick = pick_list(opts, cur, move |o| Message::BoardPrd {
                card: card_id.clone(),
                prd: o.id,
            })
            .text_size(TS_SM)
            .padding(Padding::from([4.0, SP_2]))
            .width(Length::Fill)
            .style(move |_, s| pick_style(&t, s))
            .menu_style(move |_| menu_style(&t));
            let mut prd_row = row![k("PRD"), prd_pick]
                .spacing(SP_1)
                .align_y(Alignment::Center);
            if let Some(pid) = c.prd.as_ref().filter(|id| floor.prds.find(id).is_some()) {
                prd_row = prd_row.push(btn_sm(
                    &t,
                    "↗",
                    Btn::Ghost,
                    Some(Message::Prd(PrdMsg::Open(pid.clone()))),
                ));
            }
            fields = fields.push(prd_row);
        }
    }

    fields = fields
        .push(row![k("Depends on"), deps].align_y(Alignment::Center))
        .push(row![k(""), deps_edit].align_y(Alignment::Center));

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
    ]
    .spacing(SP_3);
    if let Some(floor) = &app.floor {
        if !floor.prds.items.is_empty() {
            let opts = prd_pick_options(&floor.prds.items, s.prd.as_deref());
            let cur = opts
                .iter()
                .find(|o| o.id == s.prd)
                .cloned()
                .or_else(|| opts.first().cloned());
            let prd_pick = pick_list(opts, cur, |o| Message::NewCard(NewCardMsg::Prd(o.id)))
                .text_size(TS_MD)
                .padding(Padding::from([6.0, SP_3]))
                .width(Length::Fill)
                .style(move |_, st| pick_style(&t, st))
                .menu_style(move |_| menu_style(&t));
            body = body.push(field("PRD (optional)", prd_pick.into()));
        }
    }
    body = body.push(field("Depends on", deps.into())).push(label(
        "Keys of cards that must be done first. Unknown keys are refused.",
        TS_XS,
        t.text_faint,
    ));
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
