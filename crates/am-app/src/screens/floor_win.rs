//! S16 Reduced floor window for a folder moved out of the main tab bar
//! (M24b-F03, plan-m24b.md §5.3; mockup `window-move-m24.html` / `window-move-m24.js`;
//! criteria M24b.4a, M24b.5a–M24b.5c).
//!
//! Boundary: imports ZERO `am_core` or `am_engine` types — only `crate::app`, `crate::moved_win`,
//! `crate::composer`, `crate::model`, `crate::screens::*`, `crate::term`, `crate::theme`, `crate::ui`.

use iced::widget::{
    button, column, container, mouse_area, pane_grid, row, scrollable, stack, tooltip, Space,
};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, DetailTab, Message, PaneKind, Screen};
use crate::composer::ComposerOrigin;
use crate::model::*;
use crate::moved_win::{FloorWinMsg, MovedFloorWin, MovedModal, OpenInMainTarget, MOVED_NARROW_W};
use crate::theme::*;
use crate::ui::*;

fn msg(win: iced::window::Id, m: FloorWinMsg) -> Message {
    Message::FloorWin(win, m)
}

pub fn window<'a>(app: &'a App, mw: &'a MovedFloorWin) -> Element<'a, Message> {
    let t = app.t;
    let win = mw.win;
    let narrow = mw.window_w < MOVED_NARROW_W;
    let tab = app.tabs.iter().find(|tb| tb.key == mw.tab_key);
    let snap = tab
        .and_then(|tb| tb.snap.as_ref())
        .or_else(|| app.floor_snapshot_by_id(mw.floor));
    let folder_name = snap
        .map(|f| f.folder_name.clone())
        .or_else(|| tab.map(|tb| tb.name.clone()))
        .unwrap_or_else(|| "Folder".to_string());
    let folder_path = snap
        .map(|f| f.folder_path.display().to_string())
        .or_else(|| tab.map(|tb| tb.path.display().to_string()))
        .unwrap_or_default();
    let ready = tab.is_some_and(|tb| tb.ready);
    let working = tab.is_some_and(|tb| tb.is_working());

    let rec_bar = super::recbar::bar_for_floor(app, mw.floor);
    let has_rec = rec_bar.is_some();

    let mut top = column![];
    if let Some(rec) = rec_bar {
        top = top.push(rec).push(hline(&t));
    }
    top = top
        .push(floor_header(
            app,
            mw,
            snap,
            &folder_name,
            &folder_path,
            ready,
            working,
            narrow,
        ))
        .push(hline(&t));

    let body: Element<'a, Message> = match snap.filter(|_| ready) {
        None => container(label(
            format!("Starting {folder_name}…"),
            TS_MD,
            t.text_faint,
        ))
        .center(Length::Fill)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| fill(t.bg_app))
        .into(),
        Some(floor) => pane_grid::PaneGrid::new(&mw.panes, move |_, kind, _| {
            let content: Element<'a, Message> = match kind {
                PaneKind::List => list_pane(app, mw, floor, narrow),
                PaneKind::Terminal => terminal_pane(app, mw, floor, narrow),
            };
            pane_grid::Content::new(content)
        })
        .spacing(6)
        .on_resize(8, move |ev| msg(win, FloorWinMsg::PaneResized(ev)))
        .style(move |_| pane_grid::Style {
            hovered_region: pane_grid::Highlight {
                background: iced::Background::Color(tint(t.accent, 0.1)),
                border: iced::Border {
                    color: t.accent,
                    width: 1.0,
                    radius: 0.into(),
                },
            },
            picked_split: pane_grid::Line {
                color: t.accent,
                width: 2.0,
            },
            hovered_split: pane_grid::Line {
                color: t.accent,
                width: 2.0,
            },
        })
        .height(Length::Fill)
        .into(),
    };

    let base = container(top.push(body))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| fill(t.bg_app));

    let mut layers = stack![base];
    if mw.open_in_main_open {
        layers = layers.push(open_in_main_layer(t, mw, snap, has_rec));
    }
    if let Some(overlay) = super::composer::drag_overlay_for(mw.composer_drag.is_some(), move |y| {
        msg(win, FloorWinMsg::ComposerResizeMove(y))
    }) {
        layers = layers.push(overlay);
    }
    if let Some(modal) = &mw.modal {
        let dialog = match modal {
            MovedModal::CloseTab => close_tab_dialog(app, mw, snap, &folder_name),
            MovedModal::CloseRecording => close_recording_dialog(app, mw, &folder_name),
            MovedModal::SleepConfirm { agent, provider } => {
                let agent_name = snap
                    .and_then(|f| f.agents.iter().find(|a| a.id == *agent))
                    .map_or_else(|| agent.clone(), |a| a.name.clone());
                let prov_name = Provider::from_id(provider).name().to_string();
                super::detail::sleep_confirm_dialog_with(
                    t,
                    &agent_name,
                    &prov_name,
                    msg(win, FloorWinMsg::CloseModal),
                    msg(win, FloorWinMsg::SleepConfirmGo),
                )
            }
            MovedModal::HandoffLead(m) => super::handoff::lead_modal_with(app, m, move |hm| {
                msg(win, FloorWinMsg::Handoff(hm))
            }),
            MovedModal::HandoffWorker(m) => super::handoff::worker_modal_with(app, m, move |hm| {
                msg(win, FloorWinMsg::Handoff(hm))
            }),
            MovedModal::StartHandedOffConfirm(c) => super::handoff::start_handed_off_modal_with(
                t,
                c,
                msg(win, FloorWinMsg::CloseModal),
                msg(win, FloorWinMsg::StartHandedOffConfirmGo),
            ),
        };
        let scrim = t.scrim;
        layers = layers.push(iced::widget::opaque(
            container(dialog)
                .center(Length::Fill)
                .padding(SP_6)
                .style(move |_| fill(scrim)),
        ));
    }
    layers.into()
}

#[allow(clippy::too_many_arguments)]
fn floor_header<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    snap: Option<&'a FloorSnapshot>,
    folder_name: &str,
    folder_path: &str,
    ready: bool,
    working: bool,
    narrow: bool,
) -> Element<'a, Message> {
    let t = app.t;
    let win = mw.win;

    let mut left = row![bold(folder_name.to_string(), TS_MD, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if !narrow && !folder_path.is_empty() {
        left = left.push(mono(ellipsize(folder_path, 42), TS_XS, t.text_faint));
    }
    let status_pill: Element<'a, Message> = if !ready {
        label("starting…", TS_XS, t.text_faint).into()
    } else if working {
        super::tabs::pill("● working".into(), t.state_active, t.state_active_weak)
    } else {
        super::tabs::faint_pill("idle".into(), t.state_idle, t.state_idle_weak)
    };
    left = left.push(status_pill);

    // M24a/HF2 workflow flag pill in reduced floor window header.
    if let Some(wf) = snap.map(|f| &f.workflow) {
        if !wf.has_any_file || wf.half_covered || wf.drift_count > 0 {
            let (pill_label, tip_text) = if wf.drift_count > 0 {
                ("Workflow drift", "Newer workflow files differ from the saved master. Click to compare in the main window.")
            } else if !wf.has_any_file {
                (
                    "⚑ No workflow",
                    "No CLAUDE.md or AGENTS.md in this folder. Click to configure in main window.",
                )
            } else {
                (
                    "⚑ Partial workflow",
                    "Workflow file does not reach every agent in this folder. Click to fix in main window.",
                )
            };
            let wf_btn = button(
                label(pill_label, TS_XS, t.warn)
                    .font(UI_BOLD)
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .padding(Padding::from([2.0, 8.0]))
            .style(move |_, _| iced::widget::button::Style {
                background: Some(iced::Background::Color(t.state_paused_weak)),
                text_color: t.warn,
                border: iced::Border {
                    color: t.warn,
                    width: 1.0,
                    radius: iced::border::radius(R_PILL),
                },
                ..Default::default()
            })
            .on_press(msg(
                win,
                FloorWinMsg::OpenInMain(OpenInMainTarget::Screen(Screen::Workflow)),
            ));
            left = left.push(
                tooltip(
                    wf_btn,
                    label(tip_text, TS_XS, t.text),
                    tooltip::Position::Bottom,
                )
                .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
                .padding(SP_1),
            );
        }
    }

    let move_back = tooltip(
        btn_sm(
            &t,
            "↙ Move back to main window",
            Btn::Default,
            Some(msg(win, FloorWinMsg::MoveBack)),
        ),
        label(
            "Move back to main window: the folder returns to the tab bar; agents keep running.",
            TS_XS,
            t.text,
        ),
        tooltip::Position::Bottom,
    )
    .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
    .padding(SP_1);

    let open_main = btn_sm(
        &t,
        "Open in main window ▸",
        if mw.open_in_main_open {
            Btn::Selected
        } else {
            Btn::Default
        },
        Some(msg(win, FloorWinMsg::ToggleOpenInMain)),
    );

    let mut right = row![].spacing(SP_2).align_y(Alignment::Center);
    if let Some(n) = snap
        .map(|f| f.start_all_eligible_count())
        .filter(|&n| n > 0)
    {
        right = right.push(btn_sm(
            &t,
            format!("▶ Start all ({n})"),
            Btn::Primary,
            Some(msg(win, FloorWinMsg::StartAllAgents)),
        ));
    }
    right = right.push(move_back).push(open_main);

    let header_row = row![left, grow(), right]
        .spacing(SP_2)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(SP_1);

    container(header_row)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| fill(t.bg_surface))
        .into()
}

/// Narrowest width (px) the list cells need; below it the table scrolls sideways (M27 F6).
const MOVED_LIST_MIN_NARROW: f32 = 480.0;
/// Widths of the scrolling columns of the pinned layout (the names column is `NAME_W`).
const C_PROV: f32 = 210.0;
const C_STATE: f32 = 184.0;
const C_Q: f32 = 72.0;
const C_ACT: f32 = 158.0;
const MOVED_LIST_MIN_WIDE: f32 = 760.0;

fn list_pane<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    floor: &'a FloorSnapshot,
    narrow: bool,
) -> Element<'a, Message> {
    let t = app.t;
    let min_w = if narrow {
        MOVED_LIST_MIN_NARROW
    } else {
        MOVED_LIST_MIN_WIDE
    };
    let body: Element<'a, Message> = iced::widget::responsive(move |size| {
        if size.width >= min_w {
            moved_table(app, mw, floor, narrow)
        } else {
            // Too narrow for the columns: the names stay pinned, the rest scrolls sideways.
            pinned_table(app, mw, floor, narrow)
        }
    })
    .into();
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| fill(t.bg_surface))
        .into()
}

/// The rows of the moved list: group captions and agents, in the order of the wide table.
enum Ent<'a> {
    Group(String),
    Agent(&'a AgentInfo),
}

fn entries(floor: &FloorSnapshot) -> Vec<Ent<'_>> {
    let by = |kind: AgentKind| -> Vec<&AgentInfo> {
        floor
            .agents
            .iter()
            .filter(|a| a.kind == kind && !a.is_archived())
            .collect()
    };
    let (lead, agents, temps) = (
        by(AgentKind::Lead),
        by(AgentKind::Agent),
        by(AgentKind::Temp),
    );
    let archived: Vec<&AgentInfo> = floor.agents.iter().filter(|a| a.is_archived()).collect();
    let mut out = Vec::new();
    if !lead.is_empty() {
        out.push(Ent::Group("Orchestrator".to_string()));
        out.extend(lead.into_iter().map(Ent::Agent));
    }
    if !agents.is_empty() {
        out.push(Ent::Group(format!("Agents · {}", agents.len())));
        out.extend(agents.into_iter().map(Ent::Agent));
    }
    if !temps.is_empty() {
        out.push(Ent::Group(format!(
            "Temps · {} running · cap {}",
            temps.len(),
            floor.temps.cap
        )));
        out.extend(temps.into_iter().map(Ent::Agent));
    }
    if !archived.is_empty() {
        out.push(Ent::Group(format!("Archived · {}", archived.len())));
        out.extend(archived.into_iter().map(Ent::Agent));
    }
    out
}

/// Width of the scrolling part of the pinned layout.
fn pinned_table_w(narrow: bool) -> f32 {
    let cols = if narrow { 3.0 } else { 4.0 };
    let prov = if narrow { 0.0 } else { C_PROV };
    prov + C_STATE + C_Q + C_ACT + SP_2 * (cols - 1.0) + SP_3 * 2.0
}

/// Half a row of the pinned layout: select on press, hover shared by both halves.
fn pinned_half<'a>(
    win: iced::window::Id,
    a: &AgentInfo,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    use crate::agents_scroll::AgentsScrollMsg;
    mouse_area(content)
        .on_press(msg(win, FloorWinMsg::SelectAgent(a.id.clone())))
        .on_enter(msg(
            win,
            FloorWinMsg::AgentsScroll(AgentsScrollMsg::Hover(Some(a.id.clone()))),
        ))
        .on_exit(msg(
            win,
            FloorWinMsg::AgentsScroll(AgentsScrollMsg::Hover(None)),
        ))
        .interaction(iced::mouse::Interaction::Pointer)
        .into()
}

/// The list below its minimum width: names pinned on the left (scroll down only), a header and a
/// body that scroll sideways on the right; the body also scrolls down and drives the others. The
/// offsets and widget ids belong to this window (`mw.scroll`), as in `screens/floor.rs`.
pub(crate) fn pinned_table<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    floor: &'a FloorSnapshot,
    narrow: bool,
) -> Element<'a, Message> {
    use crate::agents_scroll::AgentsScrollMsg;
    use iced::widget::scrollable::{Direction, Scrollbar};
    let t = app.t;
    let win = mw.win;
    let table_w = pinned_table_w(narrow);
    let name_w = super::floor::NAME_W;
    let th = |s: &'static str, w: f32| -> Element<'a, Message> {
        container(label(s, TS_XS, t.text_faint).font(UI_BOLD))
            .width(Length::Fixed(w))
            .into()
    };

    let head_left = container(label("AGENT", TS_XS, t.text_faint).font(UI_BOLD))
        .width(Length::Fixed(name_w))
        .height(Length::Fixed(28.0))
        .padding(Padding {
            left: SP_3 + 3.0,
            ..Padding::ZERO
        })
        .align_y(Alignment::Center);
    let mut head_cells = row![].spacing(SP_2).align_y(Alignment::Center);
    if !narrow {
        head_cells = head_cells.push(th("PROVIDER · MODEL", C_PROV));
    }
    head_cells = head_cells
        .push(th("STATE", C_STATE))
        .push(th("QUEUE", C_Q))
        .push(th("", C_ACT));
    let head_right = scrollable(
        container(head_cells)
            .padding(Padding::from([0.0, SP_3]))
            .width(Length::Fixed(table_w))
            .height(Length::Fixed(28.0))
            .align_y(Alignment::Center),
    )
    .id(mw.scroll.header())
    .direction(Direction::Horizontal(Scrollbar::hidden()))
    .on_scroll(move |vp| {
        msg(
            win,
            FloorWinMsg::AgentsScroll(AgentsScrollMsg::Header {
                x: vp.absolute_offset().x,
            }),
        )
    })
    .width(Length::Fill);
    let header = row![head_left, head_right];

    let line = t.border;
    let sep = move |w: f32| -> Element<'a, Message> {
        container(Space::new())
            .width(Length::Fixed(w))
            .height(Length::Fixed(1.0))
            .style(move |_| fill(line))
            .into()
    };
    let mut left = column![];
    let mut right = column![];
    let ents = entries(floor);
    for e in &ents {
        match e {
            Ent::Group(title) => {
                left = left.push(
                    container(group_label(t, title.clone()))
                        .width(Length::Fixed(name_w))
                        .height(Length::Fixed(26.0))
                        .clip(true),
                );
                right = right.push(
                    container(Space::new())
                        .width(Length::Fixed(table_w))
                        .height(Length::Fixed(26.0)),
                );
            }
            Ent::Agent(a) => {
                let a: &'a AgentInfo = a;
                let selected = mw.selected.as_deref() == Some(a.id.as_str());
                let bg = if selected {
                    t.bg_selected
                } else if mw.scroll.hover.as_deref() == Some(a.id.as_str()) {
                    t.bg_raised
                } else {
                    t.bg_surface
                };
                let bar = if selected {
                    t.accent
                } else {
                    iced::Color::TRANSPARENT
                };
                let c = agent_cells(app, mw, floor, a, narrow);
                let name_cell = row![
                    container(Space::new())
                        .width(Length::Fixed(3.0))
                        .height(Length::Fill)
                        .style(move |_| fill(bar)),
                    container(c.who)
                        .width(Length::Fill)
                        .padding(Padding {
                            left: SP_3,
                            right: SP_2,
                            ..Padding::ZERO
                        })
                        .clip(true),
                ]
                .align_y(Alignment::Center);
                left = left.push(column![
                    pinned_half(
                        win,
                        a,
                        container(name_cell)
                            .width(Length::Fixed(name_w))
                            .height(Length::Fixed(H_ROW))
                            .style(move |_| fill(bg))
                    ),
                    sep(name_w),
                ]);
                let mut cells = row![].spacing(SP_2).align_y(Alignment::Center);
                if let Some(p) = c.prov {
                    cells = cells.push(container(p).width(Length::Fixed(C_PROV)).clip(true));
                }
                cells = cells
                    .push(container(c.state).width(Length::Fixed(C_STATE)).clip(true))
                    .push(container(c.queue).width(Length::Fixed(C_Q)).clip(true))
                    .push(
                        container(c.action)
                            .width(Length::Fixed(C_ACT))
                            .align_right(Length::Fixed(C_ACT)),
                    );
                right = right.push(column![
                    pinned_half(
                        win,
                        a,
                        container(cells)
                            .width(Length::Fixed(table_w))
                            .height(Length::Fixed(H_ROW))
                            .padding(Padding::from([0.0, SP_3]))
                            .align_y(Alignment::Center)
                            .style(move |_| fill(bg))
                    ),
                    sep(table_w),
                ]);
            }
        }
    }
    if ents.is_empty() {
        return column![
            header,
            hline(&t),
            container(label("No agents in this folder yet.", TS_SM, t.text_faint))
                .padding(SP_4)
                .center_x(Length::Fill),
        ]
        .into();
    }
    let names = scrollable(left)
        .id(mw.scroll.names())
        .direction(Direction::Vertical(Scrollbar::hidden()))
        .on_scroll(move |vp| {
            msg(
                win,
                FloorWinMsg::AgentsScroll(AgentsScrollMsg::Names {
                    y: vp.absolute_offset().y,
                }),
            )
        })
        .width(Length::Fixed(name_w))
        .height(Length::Fill);
    let body = scrollable(right)
        .id(mw.scroll.body())
        .direction(Direction::Both {
            vertical: Scrollbar::default(),
            horizontal: Scrollbar::default(),
        })
        .on_scroll(move |vp| {
            let o = vp.absolute_offset();
            msg(
                win,
                FloorWinMsg::AgentsScroll(AgentsScrollMsg::Scrolled {
                    win,
                    x: o.x,
                    y: o.y,
                }),
            )
        })
        .width(Length::Fill)
        .height(Length::Fill);
    column![header, hline(&t), row![names, body].height(Length::Fill)].into()
}

fn moved_table<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    floor: &'a FloorSnapshot,
    narrow: bool,
) -> Element<'a, Message> {
    let t = app.t;
    let mut header_row =
        row![container(label("AGENT", TS_XS, t.text_faint).font(UI_BOLD))
            .width(Length::FillPortion(35))]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if !narrow {
        header_row = header_row.push(
            container(label("PROVIDER · MODEL", TS_XS, t.text_faint).font(UI_BOLD))
                .width(Length::FillPortion(35)),
        );
    }
    header_row = header_row
        .push(
            container(label("STATE", TS_XS, t.text_faint).font(UI_BOLD))
                .width(Length::Fixed(184.0)),
        )
        .push(
            container(label("QUEUE", TS_XS, t.text_faint).font(UI_BOLD)).width(Length::Fixed(72.0)),
        )
        .push(container(label("", TS_XS, t.text_faint).font(UI_BOLD)).width(Length::Fixed(158.0)));
    let header = container(header_row)
        .padding(Padding::from([0.0, SP_3]))
        .height(Length::Fixed(28.0))
        .align_y(Alignment::Center);

    let mut rows = column![];
    let lead: Vec<&AgentInfo> = floor
        .agents
        .iter()
        .filter(|a| a.kind == AgentKind::Lead && !a.is_archived())
        .collect();
    let agents: Vec<&AgentInfo> = floor
        .agents
        .iter()
        .filter(|a| a.kind == AgentKind::Agent && !a.is_archived())
        .collect();
    let temps: Vec<&AgentInfo> = floor
        .agents
        .iter()
        .filter(|a| a.kind == AgentKind::Temp && !a.is_archived())
        .collect();
    let archived: Vec<&AgentInfo> = floor.agents.iter().filter(|a| a.is_archived()).collect();

    if !lead.is_empty() {
        rows = rows.push(group_label(t, "Orchestrator".to_string()));
        for a in lead {
            rows = rows.push(agent_row(app, mw, floor, a, narrow));
        }
    }
    if !agents.is_empty() {
        rows = rows.push(group_label(t, format!("Agents · {}", agents.len())));
        for a in agents {
            rows = rows.push(agent_row(app, mw, floor, a, narrow));
        }
    }
    if !temps.is_empty() {
        rows = rows.push(group_label(
            t,
            format!("Temps · {} running · cap {}", temps.len(), floor.temps.cap),
        ));
        for a in temps {
            rows = rows.push(agent_row(app, mw, floor, a, narrow));
        }
    }
    if !archived.is_empty() {
        rows = rows.push(group_label(t, format!("Archived · {}", archived.len())));
        for a in archived {
            rows = rows.push(agent_row(app, mw, floor, a, narrow));
        }
    }
    if floor.agents.is_empty() {
        rows = rows.push(
            container(label("No agents in this folder yet.", TS_SM, t.text_faint))
                .padding(SP_4)
                .center_x(Length::Fill),
        );
    }

    column![
        header,
        hline(&t),
        scrollable(rows).width(Length::Fill).height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn group_label<'a>(t: Tokens, text_: String) -> Element<'a, Message> {
    container(label(text_.to_uppercase(), TS_XS, t.text_faint).font(UI_BOLD))
        .padding(Padding {
            top: SP_2,
            right: SP_3,
            bottom: 2.0,
            left: SP_3,
        })
        .width(Length::Fill)
        .into()
}

/// The cells of one agent row, shared by the wide table and the pinned layout.
struct Cells<'a> {
    who: Element<'a, Message>,
    /// The provider and model (hidden in the narrow layout).
    prov: Option<Element<'a, Message>>,
    state: Element<'a, Message>,
    queue: Element<'a, Message>,
    action: Element<'a, Message>,
}

fn agent_cells<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    floor: &'a FloorSnapshot,
    a: &'a AgentInfo,
    narrow: bool,
) -> Cells<'a> {
    let t = app.t;
    let win = mw.win;
    let fg = if a.is_archived() {
        t.text_faint
    } else {
        t.text
    };

    let mut name_line = row![label(ellipsize(&a.name, 22), TS_SM, fg).font(UI_BOLD)]
        .spacing(SP_1)
        .align_y(Alignment::Center);
    if let Some(b) = super::floor::assist_badge(&t, a) {
        name_line = name_line.push(b);
    }
    if let Some(from) = &a.handed_off_from {
        name_line = name_line.push(tag(format!("from {from}"), t.state_handoff));
    }
    let who = row![
        avatar(&t, a, 22.0),
        container(if narrow {
            column![name_line]
        } else {
            column![
                name_line,
                label(ellipsize(&a.role, 34), TS_XS, t.text_faint)
            ]
            .spacing(0)
        })
        .width(Length::Fill)
        .clip(true),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let prov: Option<Element<'a, Message>> = (!narrow).then(|| {
        let prov_text = format!("{} · {}", a.provider.name(), a.model);
        let mut prov_row = row![label(ellipsize(&prov_text, 28), TS_XS, t.text_muted)]
            .spacing(SP_1)
            .align_y(Alignment::Center);
        if let Some(b) = super::skip::skip_badge(app, a) {
            prov_row = prov_row.push(b);
        }
        prov_row.into()
    });

    let mut row_acts = row![].spacing(SP_1).align_y(Alignment::Center);
    if a.kind == AgentKind::Temp || a.assist || a.is_archived() {
        if a.can_handoff_worker() {
            row_acts = row_acts.push(btn_sm(
                &t,
                "↗ Hand off",
                Btn::Default,
                Some(msg(win, FloorWinMsg::OpenHandoffWorker(a.id.clone()))),
            ));
        }
    } else if a.stopping {
        row_acts = row_acts.push(btn_sm(&t, "Stopping…", Btn::Default, None));
    } else if a.is_handed_off() {
        row_acts = row_acts.push(btn_sm(
            &t,
            "▶ Start…",
            Btn::Default,
            Some(msg(win, FloorWinMsg::StartHandedOffAsk(a.id.clone()))),
        ));
    } else if a.is_sleeping() || a.is_stopped_permanent() {
        let lbl = if a.wake_failed.is_some() {
            "▶ Retry start"
        } else {
            "▶ Start"
        };
        row_acts = row_acts.push(btn_sm(
            &t,
            lbl,
            Btn::Primary,
            Some(msg(win, FloorWinMsg::WakeAgent(a.id.clone()))),
        ));
    } else if a.can_sleep_manual() {
        row_acts = row_acts.push(btn_sm(
            &t,
            "☽ Sleep",
            Btn::Default,
            Some(msg(win, FloorWinMsg::SleepAgent(a.id.clone()))),
        ));
    }
    if a.kind != AgentKind::Temp && a.can_handoff_worker() {
        row_acts = row_acts.push(btn_sm(
            &t,
            "↗ Hand off",
            Btn::Default,
            Some(msg(win, FloorWinMsg::OpenHandoffWorker(a.id.clone()))),
        ));
    }
    let row_action: Element<'a, Message> = row_acts.into();

    let state_el = super::floor::state_cell_with(t, Some(&floor.guard), a).map(move |m| match m {
        Message::OpenDetail(id) => msg(win, FloorWinMsg::SelectAgent(id)),
        other => other,
    });

    Cells {
        who: who.into(),
        prov,
        state: state_el,
        queue: queue_cell(t, win, a),
        action: row_action,
    }
}

fn agent_row<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    floor: &'a FloorSnapshot,
    a: &'a AgentInfo,
    narrow: bool,
) -> Element<'a, Message> {
    let t = app.t;
    let win = mw.win;
    let selected = mw.selected.as_deref() == Some(a.id.as_str());
    let c = agent_cells(app, mw, floor, a, narrow);
    let mut r = row![container(c.who).width(Length::FillPortion(35))]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if let Some(prov) = c.prov {
        r = r.push(container(prov).width(Length::FillPortion(35)).clip(true));
    }
    r = r
        .push(container(c.state).width(Length::Fixed(184.0)))
        .push(container(c.queue).width(Length::Fixed(72.0)))
        .push(
            container(c.action)
                .width(Length::Fixed(158.0))
                .align_right(Length::Fixed(158.0)),
        );

    let row_bg = if selected {
        t.bg_selected
    } else {
        t.bg_surface
    };
    let bar_accent = if selected {
        t.accent
    } else {
        iced::Color::TRANSPARENT
    };
    let full = row![
        container(Space::new())
            .width(Length::Fixed(3.0))
            .height(Length::Fixed(36.0))
            .style(move |_| fill(bar_accent)),
        container(r)
            .width(Length::Fill)
            .padding(Padding::from([SP_1, SP_3])),
    ]
    .align_y(Alignment::Center);

    button(full)
        .width(Length::Fill)
        .padding(0)
        .style(move |_, s| {
            let mut st = button_style(&t, Btn::Row, s);
            st.background = Some(iced::Background::Color(match s {
                button::Status::Hovered if !selected => t.bg_raised,
                _ => row_bg,
            }));
            st.border.width = 0.0;
            st.border.radius = 0.into();
            st
        })
        .on_press(msg(win, FloorWinMsg::SelectAgent(a.id.clone())))
        .into()
}

fn queue_cell<'a>(t: Tokens, win: iced::window::Id, a: &'a AgentInfo) -> Element<'a, Message> {
    let q = a.queue;
    let failed = q.failed > 0 || q.pause == QueuePause::AfterFailure;
    if a.is_archived() || (q.waiting == 0 && !q.pause.is_paused() && q.failed == 0) {
        return label("—", TS_SM, t.text_faint).into();
    }
    let (txt, fg, bg) = if failed {
        let n = q.failed.max(1);
        (format!("! {n} · {}", q.waiting), t.danger, t.danger_weak)
    } else if q.pause.is_paused() {
        (format!("⏸ {}", q.waiting), t.warn, t.state_paused_weak)
    } else {
        (format!("☰ {}", q.waiting), t.accent, t.accent_weak)
    };
    button(label(txt, TS_XS, fg).font(UI_BOLD))
        .padding(Padding::from([1.0, 6.0]))
        .style(move |_, _| iced::widget::button::Style {
            background: Some(iced::Background::Color(bg)),
            text_color: fg,
            border: iced::Border {
                radius: iced::border::radius(R_PILL),
                ..Default::default()
            },
            ..Default::default()
        })
        .on_press(msg(
            win,
            FloorWinMsg::OpenInMain(OpenInMainTarget::DetailTab {
                agent: a.id.clone(),
                tab: DetailTab::Queue,
            }),
        ))
        .into()
}

fn terminal_pane<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    floor: &'a FloorSnapshot,
    narrow: bool,
) -> Element<'a, Message> {
    let t = app.t;
    let win = mw.win;
    let Some(id) = mw.selected.as_deref() else {
        return container(label(
            "Select an agent to watch its terminal.",
            TS_SM,
            t.text_faint,
        ))
        .center(Length::Fill)
        .style(move |_| fill(t.bg_sunken))
        .into();
    };
    let Some(a) = floor.agents.iter().find(|ag| ag.id == id) else {
        return container(label("Agent not found.", TS_SM, t.text_faint))
            .center(Length::Fill)
            .into();
    };
    if super::popout::is_popped(app, mw.floor, &a.id) {
        return super::popout::popped_panel(app, a);
    }

    let (cols, rows) = mw.term_grid;
    let mut who = row![
        avatar(&t, a, 20.0),
        bold(ellipsize(&a.name, 26), TS_SM, t.text),
        state_badge(&t, a),
        super::skip::skip_badge(app, a).unwrap_or_else(|| Space::new().into()),
        super::floor::assist_badge(&t, a).unwrap_or_else(|| Space::new().into()),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if !narrow {
        who = who.push(
            container(mono(a.cwd.clone(), TS_XS, t.text_faint))
                .width(Length::Fill)
                .clip(true),
        );
    }

    let mut act_row = row![
        label(format!("{cols}×{rows}"), TS_XS, t.text_faint),
        btn_sm(
            &t,
            "⧉ Pop out",
            Btn::Default,
            Some(msg(win, FloorWinMsg::PopOut(a.id.clone())))
        ),
        btn_sm(
            &t,
            "Find",
            Btn::Ghost,
            Some(msg(win, FloorWinMsg::TermFindOpen))
        ),
    ];
    if a.is_handed_off() {
        act_row = act_row.push(btn_sm(
            &t,
            "▶ Start…",
            Btn::Default,
            Some(msg(win, FloorWinMsg::StartHandedOffAsk(a.id.clone()))),
        ));
    } else if a.is_sleeping() || a.is_stopped_permanent() {
        let lbl = if a.wake_failed.is_some() {
            "▶ Retry start"
        } else {
            "▶ Start"
        };
        act_row = act_row.push(btn_sm(
            &t,
            lbl,
            Btn::Primary,
            Some(msg(win, FloorWinMsg::WakeAgent(a.id.clone()))),
        ));
    } else if a.can_sleep_manual() {
        act_row = act_row.push(btn_sm(
            &t,
            "☽ Sleep",
            Btn::Default,
            Some(msg(win, FloorWinMsg::SleepAgent(a.id.clone()))),
        ));
    }
    if a.can_handoff_lead() {
        act_row = act_row.push(btn_sm(
            &t,
            "↗ Continue on another model",
            Btn::Default,
            Some(msg(win, FloorWinMsg::OpenHandoffLead)),
        ));
    } else if a.can_handoff_worker() {
        act_row = act_row.push(btn_sm(
            &t,
            "↗ Hand off job",
            Btn::Default,
            Some(msg(win, FloorWinMsg::OpenHandoffWorker(a.id.clone()))),
        ));
    }
    let actions = super::popout::bar_actions(act_row);
    let bar = container(
        row![container(who).width(Length::Fill).clip(true), actions]
            .spacing(SP_2)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([0.0, SP_3]))
    .height(Length::Fixed(36.0))
    .align_y(Alignment::Center)
    .style(move |_| fill(t.bg_surface));

    let find_id = format!("term-find-{}", mw.tab_key);
    let canvas_el = super::floor::terminal_canvas_ctx(
        t,
        app.term_snapshot(mw.floor, &a.id),
        mw.term_focused,
        mw.term_find.open.then_some(&mw.term_find),
        find_id,
        a,
    )
    .map(move |m| match m {
        Message::TermKey(b) => msg(win, FloorWinMsg::TermKey(b)),
        Message::TermFocus(f) => msg(win, FloorWinMsg::TermFocus(f)),
        Message::TermResized { cols, rows } => msg(win, FloorWinMsg::TermResized { cols, rows }),
        Message::TermPaste => msg(win, FloorWinMsg::TermPaste),
        Message::TermCopy(s) => msg(win, FloorWinMsg::TermCopy(s)),
        Message::TermFindOpen => msg(win, FloorWinMsg::TermFindOpen),
        Message::TermFindClose => msg(win, FloorWinMsg::TermFindClose),
        Message::TermFindQuery(q) => msg(win, FloorWinMsg::TermFindQuery(q)),
        Message::TermFindStep(fwd) => msg(win, FloorWinMsg::TermFindStep(fwd)),
        Message::WakeAgent(id) => msg(win, FloorWinMsg::WakeAgent(id)),
        Message::StartFresh(id) => msg(win, FloorWinMsg::StartFresh(id)),
        Message::StartHandedOffAsk(id) => msg(win, FloorWinMsg::StartHandedOffAsk(id)),
        Message::OpenDetail(id) => msg(win, FloorWinMsg::SelectAgent(id)),
        Message::Nav(Screen::Providers) => msg(
            win,
            FloorWinMsg::OpenInMain(OpenInMainTarget::Screen(Screen::Providers)),
        ),
        other => other,
    });

    let (foot_msg, foot_color) = if mw.term_focused {
        (format!("● Focused — keys go to {}", a.name), t.accent)
    } else {
        (
            "○ Click the terminal to type into it".to_string(),
            t.text_faint,
        )
    };
    let foot = container(
        row![
            label(foot_msg, TS_XS, foot_color),
            label(
                "Drag to select · Ctrl+C or right-click copies · Ctrl+Shift+F find",
                TS_XS,
                t.text_faint
            ),
        ]
        .spacing(SP_3)
        .wrap()
        .vertical_spacing(2.0),
    )
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface));

    let composer_el = super::composer::view_ctx(
        app,
        super::composer::ComposerCtx {
            origin: ComposerOrigin::Moved {
                win,
                tab_key: mw.tab_key,
                floor: mw.floor,
            },
            win: Some(win),
            tab_key: mw.tab_key,
            floor: mw.floor,
            agent: a,
            queue: floor.queues.get(&a.id),
            prds: &floor.prds,
            win_h: mw.win_size.height,
            composer_drag: mw.composer_drag.is_some(),
            editor_id: iced::widget::Id::from(format!("composer-box-{}", mw.tab_key)),
        },
    )
    .map(move |m| match m {
        Message::ComposerIn(_, _, crate::composer::ComposerMsg::OpenPrd(opt)) => {
            msg(win, FloorWinMsg::OpenInMain(OpenInMainTarget::Prd(opt)))
        }
        Message::ComposerIn(_, _, crate::composer::ComposerMsg::CreatePrd) => {
            msg(win, FloorWinMsg::OpenInMain(OpenInMainTarget::PrdCreate))
        }
        Message::ComposerIn(_, agent, cm) => msg(win, FloorWinMsg::Composer(agent, cm)),
        Message::ComposerResizeStart => msg(win, FloorWinMsg::ComposerResizeStart),
        Message::ComposerResizeReset => msg(win, FloorWinMsg::ComposerResizeReset),
        Message::Restore(id) => msg(win, FloorWinMsg::Restore(id)),
        Message::Restart(id) => msg(win, FloorWinMsg::Restart(id)),
        Message::StartFresh(id) => msg(win, FloorWinMsg::StartFresh(id)),
        Message::WakeAgent(id) => msg(win, FloorWinMsg::WakeAgent(id)),
        Message::QueuePauseToggle(id) => msg(win, FloorWinMsg::QueuePauseToggle(id)),
        Message::OpenHandoffLead => msg(win, FloorWinMsg::OpenHandoffLead),
        Message::OpenHandoffWorker(id) => msg(win, FloorWinMsg::OpenHandoffWorker(id)),
        Message::StartHandedOffAsk(id) => msg(win, FloorWinMsg::StartHandedOffAsk(id)),
        Message::OpenDetail(id) => msg(win, FloorWinMsg::SelectAgent(id)),
        other => other,
    });

    column![
        bar,
        hline(&t),
        super::floor::recovery_banner_with(t, a, msg(win, FloorWinMsg::StartFresh(a.id.clone()))),
        canvas_el,
        hline(&t),
        foot,
        hline(&t),
        composer_el,
    ]
    .into()
}

fn open_in_main_layer<'a>(
    t: Tokens,
    mw: &'a MovedFloorWin,
    snap: Option<&'a FloorSnapshot>,
    has_rec: bool,
) -> Element<'a, Message> {
    let win = mw.win;
    let open_asks = snap.map_or(0, |f| f.board.open_asks());
    let unread = snap.map_or(0, |f| f.chat_unread.0);
    let mem_agent = mw
        .selected
        .clone()
        .or_else(|| snap.and_then(|f| f.agents.first().map(|a| a.id.clone())))
        .unwrap_or_else(|| "lead".to_string());

    let ask_label = if open_asks > 0 {
        format!("Ask me ({open_asks} open)")
    } else {
        "Ask me".to_string()
    };
    let chat_label = if unread > 0 {
        format!("Shared chat ({unread} unread)")
    } else {
        "Shared chat".to_string()
    };

    let item = |txt: String, target: OpenInMainTarget| -> Element<'a, Message> {
        button(vcenter(label(txt, TS_SM, t.text)))
            .width(Length::Fill)
            .height(Length::Fixed(30.0))
            .padding(Padding::from([0.0, SP_3]))
            .style(move |_, s| {
                let mut st = button_style(&t, Btn::Row, s);
                st.border.width = 0.0;
                st.border.radius = 0.into();
                st
            })
            .on_press(msg(win, FloorWinMsg::OpenInMain(target)))
            .into()
    };

    let c = column![
        container(label("OPEN IN MAIN WINDOW", TS_XS, t.text_faint))
            .padding(Padding::from([SP_2, SP_3])),
        item(
            "Task board".to_string(),
            OpenInMainTarget::Screen(Screen::Board)
        ),
        item("Plan".to_string(), OpenInMainTarget::Screen(Screen::Plan)),
        item("PRDs".to_string(), OpenInMainTarget::Prd(None)),
        item(
            "Workflow".to_string(),
            OpenInMainTarget::Screen(Screen::Workflow)
        ),
        item(ask_label, OpenInMainTarget::Screen(Screen::Ask)),
        item(chat_label, OpenInMainTarget::Screen(Screen::Chat)),
        item(
            "Memory & Skills".to_string(),
            OpenInMainTarget::DetailTab {
                agent: mem_agent,
                tab: DetailTab::Memory,
            },
        ),
        item(
            "Guardrails & Limits".to_string(),
            OpenInMainTarget::Screen(Screen::Guardrails),
        ),
        item(
            "Meetings".to_string(),
            OpenInMainTarget::Screen(Screen::Meetings)
        ),
        hline(&t),
        item(
            "Settings & Providers".to_string(),
            OpenInMainTarget::Screen(Screen::Providers),
        ),
    ];

    let panel = container(c)
        .width(Length::Fixed(230.0))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_MD));

    let catcher = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(msg(win, FloorWinMsg::CloseOpenInMain));

    let top = if has_rec { 84.0 } else { 42.0 };
    let menu_pos = container(row![grow(), panel])
        .padding(Padding {
            top,
            right: SP_3,
            bottom: 0.0,
            left: SP_3,
        })
        .width(Length::Fill);

    stack![catcher, menu_pos].into()
}

fn close_tab_dialog<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    snap: Option<&'a FloorSnapshot>,
    folder_name: &str,
) -> Element<'a, Message> {
    let t = app.t;
    let win = mw.win;
    let n = snap.map_or(0, |f| {
        f.agents
            .iter()
            .filter(|a| a.state == AgentState::Active)
            .count()
    });
    let body = column![
        label(
            format!(
                "{n} agent{} active on this floor. Closing the folder stops their processes.",
                if n == 1 { " is" } else { "s are" }
            ),
            TS_MD,
            t.text
        ),
        label(
            "• Sessions stay resumable. Reopening the folder starts them again.",
            TS_SM,
            t.text_muted
        ),
        label(
            "• Queued items stay in each agent's queue.",
            TS_SM,
            t.text_muted
        ),
        label("• Other open folders keep running.", TS_SM, t.text_muted),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(
            &t,
            "Cancel",
            Btn::Default,
            Some(msg(win, FloorWinMsg::CloseModal))
        ),
        btn(
            &t,
            "Stop agents and close",
            Btn::Danger,
            Some(msg(win, FloorWinMsg::CloseTabConfirmed))
        ),
    ]
    .spacing(SP_2);
    super::tabs::dialog_frame(
        &t,
        &format!("Close {folder_name}?"),
        body.into(),
        foot.into(),
    )
    .map(move |m| match m {
        Message::CloseModal => msg(win, FloorWinMsg::CloseModal),
        other => other,
    })
}

fn close_recording_dialog<'a>(
    app: &'a App,
    mw: &'a MovedFloorWin,
    folder_name: &str,
) -> Element<'a, Message> {
    let t = app.t;
    let win = mw.win;
    let (title, secs) = app
        .media
        .data
        .recording
        .as_ref()
        .map_or((String::new(), 0), |r| (r.title.clone(), r.seconds));
    let body = column![
        label(
            format!(
                "The folder {folder_name} is recording \"{title}\" ({}).",
                crate::media::clock(secs)
            ),
            TS_MD,
            t.text
        ),
        label(
            "• Stop and close: the recording is saved. The transcript is made when you open this folder again.",
            TS_SM,
            t.text_muted
        ),
        label("• Keep recording: the window stays open.", TS_SM, t.text_muted),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(
            &t,
            "Keep recording",
            Btn::Default,
            Some(msg(win, FloorWinMsg::CloseModal))
        ),
        btn(
            &t,
            "Stop recording and close",
            Btn::Danger,
            Some(msg(win, FloorWinMsg::CloseRecordingStop))
        ),
    ]
    .spacing(SP_2);
    super::tabs::dialog_frame(
        &t,
        &format!("Close {folder_name}?"),
        body.into(),
        foot.into(),
    )
    .map(move |m| match m {
        Message::CloseModal => msg(win, FloorWinMsg::CloseModal),
        other => other,
    })
}
