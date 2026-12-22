//! S2 Floor: agent list on top, selected agent's terminal below
//! (mockup: design/floor.html). The split is an Iced `pane_grid`.

use iced::widget::{
    button, canvas, column, container, mouse_area, pane_grid, row, scrollable, stack, text_input,
    Space,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Filter, Message, PaneKind, TermFindState};
use crate::model::*;
use crate::term::TermCanvas;
use crate::theme::*;
use crate::ui::*;
use crate::workflow::{WorkflowMsg, WorkflowSummary, WorkflowTarget};

// column widths shared by header and rows
const W_AGENT: Length = Length::FillPortion(28);
const W_PROV: Length = Length::FillPortion(30);
const W_STATE: Length = Length::Fixed(196.0);
const W_TOOL: Length = Length::FillPortion(20);
const W_TOK: Length = Length::Fixed(66.0);
const W_COST: Length = Length::Fixed(80.0);
const W_Q: Length = Length::Fixed(72.0);
const W_CTX: Length = Length::Fixed(112.0);
const W_ACT: Length = Length::Fixed(ACT_W);
/// Width of the action column at the right end of a row.
const ACT_W: f32 = 276.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let panes = pane_grid::PaneGrid::new(&app.panes, move |_, kind, _| {
        let body: Element<'_, Message> = match kind {
            PaneKind::List => list_pane(app),
            PaneKind::Terminal => terminal_pane(app),
        };
        pane_grid::Content::new(body)
    })
    .spacing(6)
    .on_resize(10, Message::PaneResized)
    .style({
        let t = app.t;
        move |_| pane_grid::Style {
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
        }
    });
    let t = app.t;
    let base = container(panes)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| fill(t.bg_app));
    if app.workflow_ui_active().is_some_and(|w| w.floor_menu_open) {
        stack![base, floor_menu_layer(app)].into()
    } else {
        base.into()
    }
}

fn floor_menu_item<'a>(
    t: &Tokens,
    text_: &'a str,
    badge_txt: Option<&'a str>,
    msg: Option<Message>,
) -> Element<'a, Message> {
    let tt = *t;
    let fg = if msg.is_some() {
        tt.text
    } else {
        tt.text_faint
    };
    let mut r = row![label(text_, TS_SM, fg), grow()]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if let Some(b) = badge_txt {
        r = r.push(tag(b, tt.warn));
    }
    button(vcenter(r))
        .width(Length::Fill)
        .height(Length::Fixed(32.0))
        .padding(Padding::from([0.0, SP_3]))
        .style(move |_, s| {
            let mut st = button_style(&tt, Btn::Row, s);
            st.border.width = 0.0;
            st.border.radius = 0.into();
            st
        })
        .on_press_maybe(msg)
        .into()
}

fn floor_menu_layer(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let wf = app.floor.as_ref().map(|f| &f.workflow);
    let dismissed_banner = wf.is_some_and(|w| w.dismissed && (!w.has_any_file || w.half_covered));
    let has_any = wf.is_some_and(|w| w.has_any_file);

    let mut items = column![
        container(label("WORKFLOW FILE", TS_XS, t.text_faint)).padding(Padding::from([SP_2, SP_3])),
        floor_menu_item(
            &t,
            "Create workflow (savedconfig.md)",
            None,
            Some(Message::Workflow(WorkflowMsg::OpenCreator)),
        ),
    ];
    if has_any {
        items = items.push(floor_menu_item(
            &t,
            "Edit workflow file",
            None,
            Some(Message::Workflow(WorkflowMsg::OpenScreen)),
        ));
    }
    items = items.push(if dismissed_banner {
        floor_menu_item(
            &t,
            "Show workflow flag again",
            Some("hidden"),
            Some(Message::Workflow(WorkflowMsg::DismissFlag(false))),
        )
    } else {
        floor_menu_item(&t, "Show workflow flag again", None, None)
    });

    let panel = container(items)
        .width(Length::Fixed(240.0))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_MD));
    let catcher = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(Message::Workflow(WorkflowMsg::CloseFloorMenu));
    let overlay = container(panel)
        .width(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .padding(Padding {
            top: 48.0,
            right: SP_4,
            bottom: 0.0,
            left: 0.0,
        });
    stack![catcher, overlay].into()
}

fn matches_filter(app: &App, a: &AgentInfo) -> bool {
    let state_ok = match app.filter {
        Filter::All => true,
        Filter::Active => a.state == AgentState::Active,
        Filter::Idle => a.state == AgentState::Idle,
        Filter::Archived => a.is_archived(),
    };
    let q = app.filter_text.trim().to_lowercase();
    let text_ok = q.is_empty()
        || a.name.to_lowercase().contains(&q)
        || a.id.to_lowercase().contains(&q)
        || a.role.to_lowercase().contains(&q);
    state_ok && text_ok
}

fn list_pane(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let floor = app.floor.as_ref().expect("floor open");
    let n = |f: &dyn Fn(&AgentInfo) -> bool| floor.agents.iter().filter(|a| f(a)).count();
    let all = floor.agents.len();
    let act = n(&|a| a.state == AgentState::Active);
    let idle = n(&|a| a.state == AgentState::Idle);
    let arch = n(&|a| a.is_archived());

    let quiet_wf: Option<Element<'_, Message>> =
        if floor.workflow.has_any_file && !floor.workflow.half_covered {
            let name = floor
                .workflow
                .primary_name
                .as_deref()
                .unwrap_or(".agentmonitor/savedconfig.md");
            Some(btn_sm(
                &t,
                format!("✓ Workflow: {name}"),
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::OpenScreen)),
            ))
        } else {
            None
        };

    let mut head_row = row![
        page_title(&t, "Agents"),
        segmented(
            &t,
            vec![
                (format!("All {all}"), Filter::All),
                (format!("Active {act}"), Filter::Active),
                (format!("Idle {idle}"), Filter::Idle),
                (format!("Archived {arch}"), Filter::Archived),
            ],
            app.filter,
            Message::SetFilter,
        ),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);
    if let Some(chip) = quiet_wf {
        head_row = head_row.push(chip);
    }
    let start_all_n = floor.start_all_eligible_count();
    head_row = head_row.push(grow());
    if start_all_n > 0 {
        head_row = head_row.push(btn(
            &t,
            format!("▶ Start all ({start_all_n})"),
            Btn::Default,
            Some(Message::StartAllAgents),
        ));
    }
    head_row = head_row
        .push(
            text_input("Filter by name or role", &app.filter_text)
                .on_input(Message::FilterText)
                .size(TS_SM)
                .padding(Padding::from([4.0, SP_3]))
                .width(Length::Fixed(200.0))
                .style(move |_, s| input_style(&t, s, false)),
        )
        .push(btn_sm(
            &t,
            "⋯",
            Btn::Ghost,
            Some(Message::Workflow(WorkflowMsg::ToggleFloorMenu)),
        ))
        .push(btn(
            &t,
            "+ New agent",
            Btn::Primary,
            Some(Message::NewAgent),
        ));

    let head = container(head_row).padding(Padding::from([SP_3, SP_4]));
    let wf_banner = workflow_banner(&t, &floor.workflow);

    let header = container(
        row![
            container(th("AGENT")).width(W_AGENT),
            container(th("PROVIDER · MODEL")).width(W_PROV),
            container(th("STATE")).width(W_STATE),
            container(th("LAST TOOL")).width(W_TOOL),
            container(th("TOKENS").align_x(iced::alignment::Horizontal::Right))
                .width(W_TOK)
                .align_right(W_TOK),
            container(th("COST (EST.)"))
                .width(W_COST)
                .align_right(W_COST),
            container(th("CONTEXT")).width(W_CTX).padding(Padding {
                left: SP_3,
                ..Padding::ZERO
            }),
            container(th("QUEUE")).width(W_Q),
            container(th("")).width(W_ACT),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([0.0, SP_3]))
    .height(Length::Fixed(32.0))
    .align_y(Alignment::Center);
    let _ = t;

    let mut rows = column![];
    let lead: Vec<&AgentInfo> = floor
        .agents
        .iter()
        .filter(|a| a.kind == AgentKind::Lead && !a.is_archived() && matches_filter(app, a))
        .collect();
    let agents: Vec<&AgentInfo> = floor
        .agents
        .iter()
        .filter(|a| a.kind == AgentKind::Agent && !a.is_archived() && matches_filter(app, a))
        .collect();
    let temps: Vec<&AgentInfo> = floor
        .agents
        .iter()
        .filter(|a| a.kind == AgentKind::Temp && !a.is_archived() && matches_filter(app, a))
        .collect();
    let archived: Vec<&AgentInfo> = floor
        .agents
        .iter()
        .filter(|a| a.is_archived() && matches_filter(app, a))
        .collect();

    let running_temps = floor
        .agents
        .iter()
        .filter(|a| a.kind == AgentKind::Temp && !a.is_archived())
        .count();
    if !lead.is_empty() {
        rows = rows.push(group_row(app, "Orchestrator".into(), None, None));
        for a in &lead {
            rows = rows.push(agent_row(app, a));
        }
    }
    if !agents.is_empty() {
        rows = rows.push(group_row(
            app,
            format!("Agents · {}", agents.len()),
            None,
            None,
        ));
        for a in &agents {
            rows = rows.push(agent_row(app, a));
        }
    }
    if !temps.is_empty() || running_temps > 0 {
        let sw = if floor.temps.allowed {
            ""
        } else {
            " · switched off"
        };
        rows = rows.push(group_row(
            app,
            format!(
                "Temps · {running_temps} running · cap {}{sw}",
                floor.temps.cap
            ),
            Some(("change", Message::Nav(crate::app::Screen::Guardrails))),
            None,
        ));
        for a in &temps {
            rows = rows.push(agent_row(app, a));
        }
    }
    if !archived.is_empty() {
        let open = app.archived_open || app.filter == Filter::Archived;
        let caret = if open { "▾" } else { "▸" };
        rows = rows.push(group_row(
            app,
            format!("{caret} Archived · {}", archived.len()),
            None,
            Some(Message::ToggleArchived),
        ));
        if open {
            for a in &archived {
                rows = rows.push(agent_row(app, a));
            }
        }
    }
    if lead.is_empty() && agents.is_empty() && temps.is_empty() && archived.is_empty() {
        let none_at_all = app.floor.as_ref().is_none_or(|f| f.agents.is_empty());
        rows = rows.push(if none_at_all {
            empty_state(
                &app.t,
                "No agents yet",
                "An agent runs a CLI in its own terminal, in a folder, with a role and a goal.",
                Some(("New agent", Message::NewAgent)),
            )
        } else {
            empty_state(
                &app.t,
                "No agent matches this filter",
                "Clear the filter to see every agent of this folder.",
                Some(("Show all", Message::SetFilter(Filter::All))),
            )
        });
    }

    let bg = app.t.bg_surface;
    let mut pane_col = column![head];
    if let Some(banner) = wf_banner {
        pane_col = pane_col.push(banner);
    }
    pane_col = pane_col
        .push(header)
        .push(hline(&app.t))
        .push(scrollable(rows).height(Length::Fill).width(Length::Fill));
    container(pane_col)
        .style(move |_| fill(bg))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn th<'a>(s: &'static str) -> iced::widget::Text<'a> {
    // Header text colour comes from the caller's theme through a fixed faint grey that works
    // in both themes; it is re-tinted by `container` text colour where needed.
    label(s, TS_XS, iced::Color::from_rgb8(0x7b, 0x84, 0x94)).font(UI_BOLD)
}

fn group_row<'a>(
    app: &'a App,
    title: String,
    link: Option<(&'static str, Message)>,
    toggle: Option<Message>,
) -> Element<'a, Message> {
    let t = app.t;
    let mut r = row![label(title.to_uppercase(), TS_XS, t.text_muted).font(UI_BOLD)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if let Some((txt, msg)) = link {
        r = r.push(
            button(label(txt, TS_XS, t.accent))
                .padding(Padding::ZERO)
                .style(move |_, _| iced::widget::button::Style {
                    text_color: t.accent,
                    ..Default::default()
                })
                .on_press(msg),
        );
    }
    let c = container(r)
        .width(Length::Fill)
        .height(Length::Fixed(30.0))
        .padding(Padding::from([0.0, SP_3]))
        .align_y(Alignment::Center)
        .style(move |_| fill(t.bg_app));
    match toggle {
        Some(m) => button(c)
            .padding(Padding::ZERO)
            .width(Length::Fill)
            .style(move |_, _| iced::widget::button::Style {
                text_color: t.text,
                ..Default::default()
            })
            .on_press(m)
            .into(),
        None => c.into(),
    }
}

/// The duty mark of the meeting assistant (F19, plan 2.14): "meeting assistant" on its row.
pub fn assist_badge<'a>(t: &Tokens, a: &AgentInfo) -> Option<Element<'a, Message>> {
    a.assist
        .then(|| badge(crate::assist::DUTY_WORDS, t.accent, t.accent_weak))
}

/// Text, colors, and extra-pause count `(label, fg, bg, extra_pauses)` for an agent row's
/// state cell (shared by main floor, moved floor window, and unit tests, M23b).
pub fn state_cell_parts(
    t: Tokens,
    guard: Option<&GuardData>,
    a: &AgentInfo,
) -> (String, Color, Color, usize) {
    if a.stopping {
        return ("stopping…".to_string(), t.warn, t.state_paused_weak, 0);
    }
    if a.is_handed_off() {
        return (
            "↗ handed off".to_string(),
            t.state_handoff,
            t.state_handoff_weak,
            0,
        );
    }
    if a.is_sleeping() {
        return (
            "☽ sleeping".to_string(),
            t.state_sleep,
            t.state_sleep_weak,
            0,
        );
    }
    let reasons = guard
        .and_then(|g| g.agent(&a.id))
        .map(|g| g.pause.clone())
        .unwrap_or_default();
    match strongest(&reasons) {
        Some(r) if !a.is_archived() && a.health == Health::Ok => {
            let (fg, bg) = match r {
                PauseReason::BreakerStop | PauseReason::Constrain => (t.danger, t.danger_weak),
                _ => (t.warn, t.state_paused_weak),
            };
            (
                r.chip_text().to_string(),
                fg,
                bg,
                reasons.len().saturating_sub(1),
            )
        }
        _ => match a.health.label() {
            Some(s) => {
                let (fg, bg) = if a.health == Health::LoginChecking {
                    (t.accent, t.accent_weak)
                } else {
                    (t.danger, t.danger_weak)
                };
                (s.to_string(), fg, bg, 0)
            }
            None => {
                let (s, fg, bg) = state_badge_parts(&t, a);
                (s, fg, bg, 0)
            }
        },
    }
}

/// Red badge for a start problem (brief unconfirmed, not logged in), else the state badge.
/// The state badge, or `paused · <reason>` when a guardrail or the user holds the agent.
pub fn state_cell_with<'a>(
    t: Tokens,
    guard: Option<&'a GuardData>,
    a: &'a AgentInfo,
) -> Element<'a, Message> {
    if !a.stopping && a.is_handed_off() {
        let mut r = row![handoff_badge(&t)]
            .spacing(4)
            .align_y(Alignment::Center);
        if let Some(target) = &a.handed_off_to {
            r = r.push(label("to", TS_XS, t.text_muted)).push(
                button(label(target.clone(), TS_XS, t.accent).font(MONO_BOLD))
                    .padding(0)
                    .style(move |_, _| button::Style {
                        text_color: t.accent,
                        ..Default::default()
                    })
                    .on_press(Message::OpenDetail(target.clone())),
            );
        }
        return r.into();
    }
    if !a.stopping && a.is_sleeping() {
        let mut r = row![sleep_badge(&t)].spacing(4).align_y(Alignment::Center);
        if a.wake_failed.is_some() {
            r = r.push(label("wake failed", TS_XS, t.danger));
        } else if let Some(sub) = a.sleep_sub_label() {
            r = r.push(label(sub, TS_XS, t.text_faint));
        }
        return r.into();
    }
    let (txt, fg, bg, extra) = state_cell_parts(t, guard, a);
    let main = badge(txt, fg, bg);
    if extra > 0 {
        row![main, tag(format!("+{extra}"), t.text_muted)]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
    } else {
        main
    }
}

fn state_cell<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    state_cell_with(app.t, app.floor.as_ref().map(|f| &f.guard), a)
}

pub fn status_badge_parts(t: &Tokens, a: &AgentInfo) -> (String, Color, Color) {
    if a.stopping {
        return ("stopping…".to_string(), t.warn, t.state_paused_weak);
    }
    if a.is_handed_off() {
        return (
            "↗ handed off".to_string(),
            t.state_handoff,
            t.state_handoff_weak,
        );
    }
    if a.is_sleeping() {
        return ("☽ sleeping".to_string(), t.state_sleep, t.state_sleep_weak);
    }
    if let Some(s) = a.health.label() {
        let (fg, bg) = if a.health == Health::LoginChecking {
            (t.accent, t.accent_weak)
        } else {
            (t.danger, t.danger_weak)
        };
        return (s.to_string(), fg, bg);
    }
    state_badge_parts(t, a)
}

pub fn status_badge<'a>(t: &Tokens, a: &AgentInfo) -> Element<'a, Message> {
    if a.stopping {
        return badge("stopping…", t.warn, t.state_paused_weak);
    }
    if a.is_handed_off() {
        return handoff_badge(t);
    }
    if a.is_sleeping() {
        return sleep_badge(t);
    }
    let (s, fg, bg) = status_badge_parts(t, a);
    badge(s, fg, bg)
}

/// Queue count on the agent row: ☰ waiting, ⏸ paused, ! failed · waiting. Opens the Queue tab.
fn queue_cell<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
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
        .on_press(Message::OpenQueue(a.id.clone()))
        .into()
}

fn agent_row<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    let selected = app.selected.as_deref() == Some(a.id.as_str());
    let dim = a.is_archived();
    let fg = if dim { t.text_faint } else { t.text };
    let sub = match a.kind {
        AgentKind::Temp => ellipsize(
            &format!(
                "{} · from {}",
                a.objective.clone().unwrap_or_default(),
                a.from.clone().unwrap_or_else(|| "lead".into())
            ),
            46,
        ),
        _ => ellipsize(&a.role, 40),
    };
    // The name never pushes past its cell: cut at 24 characters here, and the cell clips the rest.
    let mut name_line = row![label(ellipsize(&a.name, 24), TS_MD, fg)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if let Some(b) = assist_badge(&t, a) {
        name_line = name_line.push(b);
    }
    if let Some(from) = &a.handed_off_from {
        name_line = name_line.push(tag(format!("from {from}"), t.state_handoff));
    }
    let who = row![
        avatar(&t, a, 26.0),
        container(column![name_line, label(sub, TS_XS, t.text_faint)].spacing(0))
            .width(Length::Fill)
            .clip(true)
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let mut prov = row![label(
        format!("{} · {}", a.provider.name(), a.model),
        TS_SM,
        t.text_muted
    )]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if a.provider.is_generic() {
        prov = prov.push(tag("generic", t.text_muted));
    }
    if let Some(b) = &a.branch {
        prov = prov.push(tag(format!("⎇ {b}"), t.text_muted));
    }
    if let Some(b) = super::skip::skip_badge(app, a) {
        prov = prov.push(b);
    }
    if let Some(b) = super::skip::restart_note(app, a) {
        prov = prov.push(b);
    }
    // Meter chip: the provider's usage-limit window in use (n/a is not drawn).
    if let Some(g) = app.floor.as_ref().and_then(|f| f.guard.agent(&a.id)) {
        if let (Some(p), false) = (g.limit_pct, a.is_archived()) {
            let c = if p >= 90 {
                t.danger
            } else if p >= 80 {
                t.warn
            } else {
                t.text_muted
            };
            prov = prov.push(tag(
                match &g.limit_group {
                    Some(gp) => format!("{gp} {p}%"),
                    None => format!("5h {p}%"),
                },
                c,
            ));
        }
    }

    let na = |s: &'static str| label(s, TS_SM, t.text_faint);
    let tool: Element<'_, Message> = match &a.last_tool {
        Some((tool, arg)) => row![
            mono(tool.clone(), TS_SM, fg),
            mono(ellipsize(arg, 16), TS_SM, t.text_faint)
        ]
        .spacing(SP_1)
        .into(),
        None if a.is_archived() => label("—", TS_SM, t.text_faint).into(),
        None => na("n/a").into(),
    };
    // Milestone 5: breaker level next to the last tool, the usage-limit chip in the provider cell.
    let guard = app.floor.as_ref().and_then(|f| f.guard.agent(&a.id));
    let tool: Element<'_, Message> = match guard.map(|g| g.level) {
        Some(l) if l != BreakerLevel::None && !a.is_archived() => row![
            tool,
            button(crate::screens::fleet::breaker_chip(&t, l))
                .padding(0)
                .style(move |_, _| button::Style::default())
                .on_press(Message::Nav(crate::app::Screen::Guardrails))
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center)
        .into(),
        _ => tool,
    };
    let tokens: Element<'_, Message> = match a.tokens {
        Some(n) => label(fmt_tokens(n), TS_SM, fg).into(),
        None => na("n/a").into(),
    };
    let cost: Element<'_, Message> = match a.cost_usd {
        Some(c) => label(format!("${c:.2} est."), TS_SM, fg).into(),
        None => na("n/a").into(),
    };
    let ctx: Element<'_, Message> = match a.context_pct {
        Some(p) if !a.is_archived() => meter(&t, p, 56.0),
        _ if a.is_archived() => label("—", TS_SM, t.text_faint).into(),
        _ => na("n/a").into(),
    };

    // Every cell clips: text longer than its column is cut, never drawn over the next cell.
    let cells = row![
        container(who).width(W_AGENT).clip(true),
        container(prov).width(W_PROV).clip(true),
        container(state_cell(app, a)).width(W_STATE).clip(true),
        container(tool).width(W_TOOL).clip(true),
        container(tokens).width(W_TOK).align_right(W_TOK).clip(true),
        container(cost).width(W_COST).align_right(W_COST).clip(true),
        container(ctx)
            .width(W_CTX)
            .padding(Padding {
                left: SP_3,
                ..Padding::ZERO
            })
            .clip(true),
        container(queue_cell(app, a)).width(W_Q).clip(true),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let bar_color = if selected {
        t.accent
    } else {
        iced::Color::TRANSPARENT
    };
    let select = button(
        row![
            container(iced::widget::Space::new())
                .width(Length::Fixed(3.0))
                .height(Length::Fill)
                .style(move |_| fill(bar_color)),
            // Room for the action buttons, which are drawn over the right end of this button.
            container(cells)
                .padding(Padding {
                    left: SP_3,
                    right: ACT_W,
                    ..Padding::ZERO
                })
                .width(Length::Fill),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(H_ROW))
    .padding(Padding::ZERO)
    .style(move |_, s| {
        let mut st = button_style(&t, Btn::Row, s);
        st.border.radius = 0.into();
        if selected {
            st.background = Some(iced::Background::Color(t.bg_selected));
        }
        st
    })
    .on_press(Message::SelectAgent(a.id.clone()));

    let mut actions = row![].spacing(SP_1).align_y(Alignment::Center);
    if a.is_archived() {
        actions = actions.push(btn_sm(
            &t,
            "Restore",
            Btn::Default,
            Some(Message::Restore(a.id.clone())),
        ));
        if a.kind != AgentKind::Lead {
            actions = actions.push(btn_sm(
                &t,
                "Remove",
                Btn::Danger,
                Some(Message::Remove(a.id.clone())),
            ));
        }
    } else {
        actions = actions.push(btn_sm(
            &t,
            "Open",
            Btn::Default,
            Some(Message::OpenDetail(a.id.clone())),
        ));
        if a.stopping && a.kind != AgentKind::Temp && !a.assist {
            actions = actions.push(btn_sm(&t, "Stopping…", Btn::Default, None));
        } else if a.is_handed_off() {
            actions = actions.push(btn_sm(
                &t,
                "▶ Start…",
                Btn::Default,
                Some(Message::StartHandedOffAsk(a.id.clone())),
            ));
        } else if a.is_sleeping() || a.is_stopped_permanent() {
            let lbl = if a.wake_failed.is_some() {
                "▶ Retry start"
            } else {
                "▶ Start"
            };
            actions = actions.push(btn_sm(
                &t,
                lbl,
                Btn::Primary,
                Some(Message::WakeAgent(a.id.clone())),
            ));
        } else if a.can_sleep_manual() {
            actions = actions.push(btn_sm(
                &t,
                "☽ Sleep",
                Btn::Default,
                Some(Message::SleepAgent(a.id.clone())),
            ));
        }
        if a.can_handoff_worker() {
            actions = actions.push(btn_sm(
                &t,
                "↗ Hand off",
                Btn::Default,
                Some(Message::OpenHandoffWorker(a.id.clone())),
            ));
        }
        match a.kind {
            AgentKind::Agent => {
                actions = actions.push(btn_sm(
                    &t,
                    "Archive",
                    Btn::Default,
                    Some(Message::Archive(a.id.clone())),
                ));
            }
            AgentKind::Temp => {
                actions = actions.push(btn_sm(
                    &t,
                    "Stop",
                    Btn::Danger,
                    Some(Message::StopTemp(a.id.clone())),
                ));
            }
            AgentKind::Lead => {}
        }
    }
    let line = t.border;
    column![
        // The highlight (hover, selected) covers the whole row, the Open button area included;
        // the buttons sit on top and still take their own clicks.
        iced::widget::stack![
            select,
            container(actions)
                .width(Length::Fill)
                .height(Length::Fixed(H_ROW))
                .padding(Padding {
                    right: SP_3,
                    ..Padding::ZERO
                })
                .align_right(Length::Fill)
                .align_y(Alignment::Center)
        ]
        .width(Length::Fill)
        .height(Length::Fixed(H_ROW)),
        container(iced::widget::Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| fill(line)),
    ]
    .into()
}

/// The terminal pane under the list: bar, canvas, footer.
fn terminal_pane(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let Some(id) = app.selected.as_deref() else {
        return container(label(
            "Select an agent to watch its terminal.",
            TS_SM,
            t.text_faint,
        ))
        .center(Length::Fill)
        .style(move |_| fill(t.bg_sunken))
        .into();
    };
    let Some(a) = app.agent(id) else {
        return container(label("Agent not found.", TS_SM, t.text_faint))
            .center(Length::Fill)
            .into();
    };
    if app
        .active_floor_id()
        .is_some_and(|fid| super::popout::is_popped(app, fid, &a.id))
    {
        return super::popout::popped_panel(app, a);
    }
    let (cols, rows) = app.term_grid;
    let who = row![
        avatar(&t, a, 20.0),
        bold(ellipsize(&a.name, 28), TS_SM, t.text),
        state_badge(&t, a),
        super::skip::skip_badge(app, a).unwrap_or_else(|| Space::new().into()),
        assist_badge(&t, a).unwrap_or_else(|| Space::new().into()),
        container(mono(a.cwd.clone(), TS_XS, t.text_faint))
            .width(Length::Fill)
            .clip(true),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let mut act_row = row![
        label(format!("{cols}×{rows}"), TS_XS, t.text_faint),
        super::popout::dock_switch(app),
        super::popout::pop_button(app, &a.id),
        btn_sm(&t, "Find", Btn::Ghost, Some(Message::TermFindOpen)),
    ];
    if a.is_handed_off() {
        act_row = act_row.push(btn_sm(
            &t,
            "▶ Start…",
            Btn::Default,
            Some(Message::StartHandedOffAsk(a.id.clone())),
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
            Some(Message::WakeAgent(a.id.clone())),
        ));
    } else if a.can_sleep_manual() {
        act_row = act_row.push(btn_sm(
            &t,
            "☽ Sleep",
            Btn::Default,
            Some(Message::SleepAgent(a.id.clone())),
        ));
    }
    if a.can_handoff_lead() {
        act_row = act_row.push(btn_sm(
            &t,
            "↗ Continue on another model",
            Btn::Default,
            Some(Message::OpenHandoffLead),
        ));
    } else if a.can_handoff_worker() {
        act_row = act_row.push(btn_sm(
            &t,
            "↗ Hand off job",
            Btn::Default,
            Some(Message::OpenHandoffWorker(a.id.clone())),
        ));
    }
    let actions = super::popout::bar_actions(
        act_row
            .push(btn_sm(
                &t,
                "Clear",
                Btn::Ghost,
                (!a.is_archived()).then(|| Message::Clear(a.id.clone())),
            ))
            .push(btn_sm(
                &t,
                "Open detail ↗",
                Btn::Default,
                Some(Message::OpenDetail(a.id.clone())),
            )),
    );
    let bar = container(
        row![container(who).width(Length::Fill).clip(true), actions]
            .spacing(SP_2)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([0.0, SP_3]))
    .height(Length::Fixed(36.0))
    .align_y(Alignment::Center)
    .style(move |_| fill(t.bg_surface));

    column![
        bar,
        hline(&t),
        recovery_banner(app, a),
        terminal_canvas(app, a),
        hline(&t),
        term_foot(app, a),
        hline(&t),
        super::composer::view(app, a)
    ]
    .into()
}

/// Whether the recovery banner shows: the CLI lost the saved session and the agent is not archived.
pub fn needs_recovery(a: &AgentInfo) -> bool {
    a.session_missing && !a.is_archived()
}

/// Banner above the terminal when the saved session was not found (M22.2); empty otherwise.
pub fn recovery_banner_with<'a>(
    t: Tokens,
    a: &'a AgentInfo,
    on_start_fresh: Message,
) -> Element<'a, Message> {
    if !needs_recovery(a) {
        return Space::new().into();
    }
    container(
        row![
            label("●", 8.0, t.danger),
            container(label(
                format!(
                    "{}: the CLI could not find its saved session. Start fresh to forget it and begin a new one; memory and files are kept.",
                    a.name
                ),
                TS_SM,
                t.text
            ))
            .width(Length::Fill),
            btn_sm(&t, "Start fresh", Btn::Primary, Some(on_start_fresh)),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_3]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface))
    .into()
}

/// Banner above the terminal when the saved session was not found (M22.2); empty otherwise.
pub fn recovery_banner<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    recovery_banner_with(app.t, a, Message::StartFresh(a.id.clone()))
}

/// Id of the terminal search box (Ctrl+Shift+F focuses it).
pub const TERM_FIND_ID: &str = "term-find";

/// Handed-off terminal placeholder shown when a source agent was handed off (`M23d`).
pub fn handed_off_terminal_placeholder<'a>(t: Tokens, a: &AgentInfo) -> Element<'a, Message> {
    let target = a.handed_off_to.as_deref().unwrap_or("another agent");
    let title = format!("{} was handed off to {target}", a.name);
    let mut acts = row![].spacing(SP_2);
    if let Some(tid) = &a.handed_off_to {
        acts = acts.push(btn_sm(
            &t,
            format!("Open {tid} →"),
            Btn::Primary,
            Some(Message::OpenDetail(tid.clone())),
        ));
    }
    acts = acts.push(btn_sm(
        &t,
        format!("▶ Start {}…", a.name),
        Btn::Default,
        Some(Message::StartHandedOffAsk(a.id.clone())),
    ));
    let card = column![
        container(label("↗", TS_LG, t.state_handoff))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(34.0))
            .style(move |_| boxed(t.state_handoff_weak, t.state_handoff_border, R_PILL)),
        bold(title, TS_MD, t.text),
        label(
            "This agent is stopped and kept on the Floor for history (not archived). It will not auto-start on app restart, limit reset, or Start all.",
            TS_SM,
            t.text_muted,
        ),
        acts,
    ]
    .spacing(SP_2)
    .align_x(Alignment::Center);

    container(
        container(card)
            .padding(Padding::from([SP_4, SP_5]))
            .max_width(480.0)
            .style(move |_| boxed(t.bg_surface, t.state_handoff_border, R_LG)),
    )
    .center(Length::Fill)
    .padding(SP_5)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| fill(t.bg_sunken))
    .into()
}

/// Sleeping (or wake-failed permanent stopped, S1) terminal placeholder shown in place of the PTY canvas (`M23c`).
pub fn sleeping_terminal_placeholder<'a>(t: Tokens, a: &AgentInfo) -> Element<'a, Message> {
    let sleeping = a.is_sleeping();
    let sub = a
        .sleep_sub_label()
        .map(|s| format!(" · {s}"))
        .unwrap_or_default();
    let title = if sleeping {
        format!("{} is sleeping{sub}", a.name)
    } else {
        format!("{} failed to start", a.name)
    };
    let (glyph, g_fg, g_bg, g_border) = if sleeping {
        ("☽", t.state_sleep, t.state_sleep_weak, t.state_sleep_border)
    } else {
        ("✕", t.danger, t.danger_weak, t.danger)
    };
    let mut card = column![
        container(label(glyph, TS_LG, g_fg))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(34.0))
            .style(move |_| boxed(g_bg, g_border, R_PILL)),
        bold(title, TS_MD, t.text),
    ]
    .spacing(SP_2)
    .align_x(Alignment::Center);

    if let Some(reason) = &a.wake_failed {
        card = card.push(label(
            format!(
                "Last wake attempt failed: {reason}. Auto-wake is paused to avoid retry loops."
            ),
            TS_SM,
            t.danger,
        ));
        let mut acts = row![btn_sm(
            &t,
            "▶ Retry start",
            Btn::Primary,
            Some(Message::WakeAgent(a.id.clone()))
        )]
        .spacing(SP_2);
        if a.session_missing {
            acts = acts.push(btn_sm(
                &t,
                "Start fresh",
                Btn::Default,
                Some(Message::StartFresh(a.id.clone())),
            ));
        }
        acts = acts.push(btn_sm(
            &t,
            "Providers →",
            Btn::Default,
            Some(Message::Nav(crate::app::Screen::Providers)),
        ));
        card = card.push(acts);
    } else {
        let desc = if a.session_missing {
            format!(
                "{} is sleeping. Saved CLI session was not found; click Start to wake or Start fresh to begin a clean session.",
                a.name
            )
        } else {
            format!(
                "{} is sleeping. Send a message or click Start to wake it.",
                a.name
            )
        };
        card = card.push(label(desc, TS_SM, t.text_muted));
        let mut acts = row![btn_sm(
            &t,
            "▶ Start",
            Btn::Primary,
            Some(Message::WakeAgent(a.id.clone()))
        )]
        .spacing(SP_2);
        if a.session_missing {
            acts = acts.push(btn_sm(
                &t,
                "Start fresh",
                Btn::Default,
                Some(Message::StartFresh(a.id.clone())),
            ));
        }
        card = card.push(acts);
    }

    container(
        container(card)
            .padding(Padding::from([SP_4, SP_5]))
            .max_width(480.0)
            .style(move |_| boxed(t.bg_surface, g_border, R_LG)),
    )
    .center(Length::Fill)
    .padding(SP_5)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| fill(t.bg_sunken))
    .into()
}

/// Context-driven terminal canvas with optional search bar (shared by main & moved windows, M24b).
pub fn terminal_canvas_ctx<'a>(
    t: Tokens,
    snapshot: Option<&'a crate::term::TermSnapshot>,
    focused: bool,
    find: Option<&'a TermFindState>,
    find_id: iced::widget::Id,
    a: &AgentInfo,
) -> Element<'a, Message> {
    if a.is_handed_off() {
        return handed_off_terminal_placeholder(t, a);
    }
    if a.is_sleeping() || (a.wake_failed.is_some() && a.is_stopped_permanent()) {
        return sleeping_terminal_placeholder(t, a);
    }
    let placeholder = if a.is_archived() {
        "Process ended. Agent archived; folder and memory kept.\nRestore to start it again."
    } else if a.stopping {
        "Stopping process tree off-thread…"
    } else {
        "Waiting for the terminal…"
    };
    let snapshot = snapshot.filter(|_| !a.is_archived());
    let find_open = find.filter(|f| f.open);
    let matches = if let Some(f) = find_open {
        snapshot
            .map(|s| crate::term::find_matches(s, &f.query))
            .unwrap_or_default()
    } else {
        vec![]
    };
    let current = find_open.map_or(0, |f| f.current.min(matches.len().saturating_sub(1)));
    let seq = find_open.map_or(0, |f| f.seq);
    let canvas_el: Element<'a, Message> = canvas(TermCanvas {
        snapshot,
        tokens: t,
        focused,
        placeholder,
        find: (!matches.is_empty()).then(|| crate::term::FindView {
            matches: matches.clone(),
            current,
            seq,
        }),
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into();
    let Some(f) = find_open else {
        return canvas_el;
    };
    let count = if f.query.is_empty() {
        String::new()
    } else if matches.is_empty() {
        "no match".to_string()
    } else {
        format!("{} of {}", current + 1, matches.len())
    };
    let bar = container(
        row![
            label("Find", TS_XS, t.text_faint),
            text_input("Search this terminal's output…", &f.query)
                .id(find_id)
                .on_input(Message::TermFindQuery)
                .on_submit(Message::TermFindStep(true))
                .size(TS_SM)
                .padding(Padding::from([3.0, SP_2]))
                .width(Length::Fixed(280.0))
                .style(move |_, s| input_style(&t, s, false)),
            label(count, TS_XS, t.text_muted),
            btn_sm(
                &t,
                "↑ Prev",
                Btn::Default,
                Some(Message::TermFindStep(false))
            ),
            btn_sm(
                &t,
                "↓ Next",
                Btn::Default,
                Some(Message::TermFindStep(true))
            ),
            grow(),
            label("Enter next · Esc close", TS_XS, t.text_faint),
            btn_sm(&t, "✕", Btn::Ghost, Some(Message::TermFindClose)),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_1, SP_3]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface));
    column![bar, hline(&t), canvas_el].into()
}

/// The terminal canvas with the search bar above it while the bar is open.
pub fn terminal_canvas<'a>(app: &'a App, a: &AgentInfo) -> Element<'a, Message> {
    let snapshot = app
        .active_floor_id()
        .and_then(|fid| app.term_snapshot(fid, &a.id));
    let find = (app.term_find.open && app.selected.as_deref() == Some(a.id.as_str()))
        .then_some(&app.term_find);
    terminal_canvas_ctx(
        app.t,
        snapshot,
        app.term_focused,
        find,
        iced::widget::Id::new(TERM_FIND_ID),
        a,
    )
}

/// The live terminal drawer: the watched agent's terminal docked under any screen (watch and
/// type), opened with ▣ on an agent row. Esc or ✕ closes it.
pub fn drawer<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    if app
        .active_floor_id()
        .is_some_and(|fid| super::popout::is_popped(app, fid, &a.id))
    {
        return super::popout::popped_panel(app, a);
    }
    let (cols, rows) = app.term_grid;
    let who = row![
        avatar(&t, a, 20.0),
        bold(ellipsize(&a.name, 28), TS_SM, t.text),
        state_badge(&t, a),
        super::skip::skip_badge(app, a).unwrap_or_else(|| Space::new().into()),
        assist_badge(&t, a).unwrap_or_else(|| Space::new().into()),
        container(label("watching live · PTY", TS_XS, t.text_faint))
            .width(Length::Fill)
            .clip(true),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let actions = super::popout::bar_actions(row![
        label(format!("{cols}×{rows}"), TS_XS, t.text_faint),
        super::popout::pop_button(app, &a.id),
        btn_sm(&t, "Find", Btn::Ghost, Some(Message::TermFindOpen)),
        btn_sm(
            &t,
            "Open detail ↗",
            Btn::Default,
            Some(Message::OpenDetail(a.id.clone()))
        ),
        btn_sm(&t, "✕", Btn::Ghost, Some(Message::TermClose)),
    ]);
    let bar = container(
        row![container(who).width(Length::Fill).clip(true), actions]
            .spacing(SP_2)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([0.0, SP_3]))
    .height(Length::Fixed(36.0))
    .align_y(Alignment::Center)
    .style(move |_| fill(t.bg_surface));
    column![
        bar,
        hline(&t),
        terminal_canvas(app, a),
        hline(&t),
        term_foot(app, a),
        hline(&t),
        super::composer::view(app, a)
    ]
    .into()
}

pub fn term_foot<'a>(app: &'a App, a: &AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    let (msg, color) = if app.term_focused {
        (format!("● Focused — keys go to {}", a.name), t.accent)
    } else {
        (
            "○ Click the terminal to type into it".to_string(),
            t.text_faint,
        )
    };
    container(
        row![
            label(msg, TS_XS, color),
            label(
                "Drag to select · Ctrl+C or right-click copies",
                TS_XS,
                t.text_faint
            ),
            label(
                "Ctrl+Shift+F find · Ctrl+Shift+V paste",
                TS_XS,
                t.text_faint
            ),
            label(
                "Scroll for history (Shift+wheel when the CLI uses the mouse)",
                TS_XS,
                t.text_faint
            ),
        ]
        .spacing(SP_3)
        // M21 S5: the hints wrap onto more lines in a narrow pane instead of being clipped.
        .wrap()
        .vertical_spacing(2.0),
    )
    .padding(Padding::from([6.0, SP_3]))
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface))
    .into()
}

/// Confirmation before an archived agent is deleted for good.
pub fn remove_dialog<'a>(app: &'a App, _id: &'a str, name: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let body = column![
        label(format!("Remove the archived agent {name}?"), TS_MD, t.text),
        label(
            "This permanently deletes the agent and its local folder, memory and handoff. It cannot be undone.",
            TS_SM,
            t.text_muted
        ),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
        btn(&t, "Remove agent", Btn::Danger, Some(Message::RemoveGo)),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    crate::screens::tabs::dialog_frame(&t, "Remove agent", body.into(), foot.into())
}

fn workflow_banner<'a>(t: &Tokens, wf: &WorkflowSummary) -> Option<Element<'a, Message>> {
    let t = *t;
    if !(wf.flagged || wf.drift_count > 0 || (wf.half_covered && wf.has_any_file && !wf.dismissed))
    {
        return None;
    }

    let mut copy = column![].spacing(2);
    let mut acts = row![].spacing(SP_2).align_y(Alignment::Center);

    if wf.drift_count > 0 {
        copy = copy.push(bold(
            format!(
                "{} newer workflow file(s) differ from the saved master",
                wf.drift_count
            ),
            TS_SM,
            t.warn,
        ));
        acts = acts.push(btn_sm(
            &t,
            "Compare workflows",
            Btn::Primary,
            Some(Message::Workflow(WorkflowMsg::OpenScreen)),
        ));
    } else if wf.flagged {
        copy = copy.push(
            bold(
                "No CLAUDE.md or AGENTS.md in this folder. Agents start without project rules.",
                TS_SM,
                t.text,
            )
            .wrapping(iced::widget::text::Wrapping::Word),
        );
        if let Some(parent) = &wf.parent_file {
            copy = copy.push(
                label(
                    format!("A parent folder's file also applies: {}", parent.display()),
                    TS_XS,
                    t.text_muted,
                )
                .wrapping(iced::widget::text::Wrapping::Word),
            );
        }
        acts = acts
            .push(btn_sm(
                &t,
                "Create workflow",
                Btn::Primary,
                Some(Message::Workflow(WorkflowMsg::OpenCreator)),
            ))
            .push(btn_sm(
                &t,
                "Dismiss",
                Btn::Ghost,
                Some(Message::Workflow(WorkflowMsg::DismissFlag(true))),
            ));
    } else {
        let name = wf.primary_name.as_deref().unwrap_or("Workflow file");
        copy = copy.push(
            bold(
                format!("{name} does not reach every agent in this folder."),
                TS_SM,
                t.text,
            )
            .wrapping(iced::widget::text::Wrapping::Word),
        );
        copy = copy.push(super::workflow::reach_strip(&t, &wf.reach));
        if wf.primary_target != Some(WorkflowTarget::AgentsMd) {
            acts = acts
                .push(btn_sm(
                    &t,
                    "Create AGENTS.md",
                    Btn::Primary,
                    Some(Message::Workflow(WorkflowMsg::OpenTarget(
                        WorkflowTarget::AgentsMd,
                    ))),
                ))
                .push(btn_sm(
                    &t,
                    "Edit",
                    Btn::Default,
                    Some(Message::Workflow(WorkflowMsg::OpenScreen)),
                ));
        } else {
            acts = acts.push(btn_sm(
                &t,
                "Fix / Edit",
                Btn::Primary,
                Some(Message::Workflow(WorkflowMsg::OpenScreen)),
            ));
        }
        acts = acts.push(btn_sm(
            &t,
            "Dismiss",
            Btn::Ghost,
            Some(Message::Workflow(WorkflowMsg::DismissFlag(true))),
        ));
    }

    let content = row![
        label("⚑", TS_MD, t.warn).font(UI_BOLD),
        container(copy).width(Length::Fill),
        acts.wrap().vertical_spacing(SP_1),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(SP_2);

    Some(
        column![
            container(content)
                .padding(Padding::from([SP_2, SP_4]))
                .width(Length::Fill)
                .style(move |_| fill(t.state_paused_weak)),
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| fill(t.warn)),
        ]
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;

    #[test]
    fn m23b_stopping_pill_helpers_override_state_pause_and_health_consistently() {
        use crate::bridge::Backend;

        let mut fake = FakeBackend::new();
        let dir = std::env::temp_dir();
        let fid = fake.open_floor(dir.clone()).unwrap();
        let (mut app, _) = App::new(Box::new(fake));
        let mut t0 = crate::app::Tab::new(1, dir);
        t0.id = Some(fid);
        t0.ready = true;
        app.tabs = vec![t0];
        app.active = 0;
        let _ = app.update(Message::Tick);

        let t = app.t;
        let mut a = app.floor.as_ref().unwrap().agents[0].clone();
        a.state = AgentState::Active;
        a.health = Health::NotLoggedIn;
        a.stopping = true;

        let mut guard = GuardData::default();
        guard.agents.insert(
            a.id.clone(),
            AgentGuard {
                pause: vec![PauseReason::BreakerStop, PauseReason::User],
                ..Default::default()
            },
        );

        let (lbl, fg, bg) = state_badge_parts(&t, &a);
        assert_eq!(lbl, "stopping…");
        assert_eq!(fg, t.warn);
        assert_eq!(bg, t.state_paused_weak);

        let (cell_lbl, cell_fg, cell_bg, extra) = state_cell_parts(t, Some(&guard), &a);
        assert_eq!(cell_lbl, "stopping…");
        assert_eq!(cell_fg, t.warn);
        assert_eq!(cell_bg, t.state_paused_weak);
        assert_eq!(extra, 0);

        assert_eq!(
            crate::screens::fleet::state_text(&a, guard.agent(&a.id)),
            "stopping…"
        );

        // Render widgets across floor, detail, popout, and fleet without panic.
        let _ = state_badge(&t, &a);
        let _ = status_badge(&t, &a);
        let _ = state_cell_with(t, Some(&guard), &a);
        let _ = crate::screens::fleet::pause_chip(&t, &a, guard.agent(&a.id));

        let agent_id = if let Some(floor) = app.floor.as_mut() {
            floor.agents[0].stopping = true;
            let id = floor.agents[0].id.clone();
            app.selected = Some(id.clone());
            id
        } else {
            unreachable!("floor loaded");
        };
        let _ = view(&app);
        let _ = crate::screens::detail::view(&app, &agent_id);
        let pop = crate::app::PopOut {
            win: iced::window::Id::unique(),
            floor: fid,
            agent: agent_id,
            grid: (80, 24),
            focused: false,
            shown: true,
        };
        let _ = crate::screens::popout::window(&app, &pop);

        // Clearing stopping falls back to pause / health / state.
        a.stopping = false;
        let (cell_lbl2, _, _, extra2) = state_cell_parts(t, Some(&guard), &a);
        assert_eq!(cell_lbl2, "not logged in");
        assert_eq!(extra2, 0);

        a.health = Health::Ok;
        let (cell_lbl3, _, _, extra3) = state_cell_parts(t, Some(&guard), &a);
        assert_eq!(cell_lbl3, PauseReason::BreakerStop.chip_text());
        assert_eq!(extra3, 1);
    }

    #[test]
    fn status_badge_prefers_handed_off_over_limit_reached_and_not_logged_in() {
        use crate::bridge::Backend;

        let t = Tokens::dark();
        let mut fake = FakeBackend::new();
        let dir = std::env::temp_dir().join(format!("am-floor-s5-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let fid = fake.open_floor(dir.clone()).unwrap();
        let (mut app, _) = App::new(Box::new(fake));
        let mut t0 = crate::app::Tab::new(1, dir.clone());
        t0.id = Some(fid);
        t0.ready = true;
        app.tabs = vec![t0];
        for _ in 0..3 {
            let _ = app.update(Message::Tick);
        }
        let mut a = app.floor.as_ref().unwrap().agents[0].clone();
        a.stopping = false;
        a.stop_reason = Some(StopReason::HandedOff);
        a.handed_off_to = Some("bob".into());

        for health in [Health::LimitReached, Health::NotLoggedIn] {
            a.health = health;
            let (lbl, fg, bg) = status_badge_parts(&t, &a);
            assert_eq!(lbl, "↗ handed off");
            assert_eq!(fg, t.state_handoff);
            assert_eq!(bg, t.state_handoff_weak);
            let _ = status_badge(&t, &a);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
