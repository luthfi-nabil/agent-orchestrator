//! Terminal placement controls (milestone 14): the dock switch, the pop-out button, the panel
//! that stands in for a popped-out terminal, and the contents of the terminal window itself.
//!
//! Design chosen (see `Progress\Frontend-terminal-ui-2026-11-19.md`): the terminal pane has
//! two states. Docked it sits Bottom or Right of the agent list (`TermDock`, saved in `ui.json`).
//! Popped out it moves to a second Iced window (daemon, multi-window) and the pane shows a short
//! "open in its own window" panel with a Dock back button. The window holds no process: it draws
//! the snapshot the adapter streams for that agent and sends keys through `PopKey`.

use iced::widget::{canvas, column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message, PopOut};
use crate::model::*;
use crate::term::TermCanvas;
use crate::theme::*;
use crate::ui::*;
use crate::uiprefs::TermDock;

/// True when this agent's terminal on `floor` is shown in its own window.
pub fn is_popped(app: &App, floor: FloorId, agent: &str) -> bool {
    app.popout
        .as_ref()
        .is_some_and(|p| p.floor == floor && p.agent == agent)
}

/// "Bottom | Right": where the terminal sits in the agent view.
pub fn dock_switch<'a>(app: &App) -> Element<'a, Message> {
    let t = app.t;
    let on = |d: TermDock| {
        if app.term_dock == d {
            Btn::Selected
        } else {
            Btn::Ghost
        }
    };
    row![
        btn_sm(
            &t,
            "⬓ Bottom",
            on(TermDock::Bottom),
            Some(Message::TermDockSet(TermDock::Bottom))
        ),
        btn_sm(
            &t,
            "◧ Right",
            on(TermDock::Right),
            Some(Message::TermDockSet(TermDock::Right))
        ),
    ]
    .spacing(2)
    .into()
}

pub fn pop_button<'a>(app: &App, agent: &str) -> Element<'a, Message> {
    btn_sm(
        &app.t,
        "⧉ Pop out",
        Btn::Default,
        Some(Message::TermPopOut(agent.to_string())),
    )
}

/// The right-hand buttons of a terminal bar. When the pane is narrower than the buttons they
/// scroll sideways (thin bar) instead of pushing past the pane edge.
pub fn bar_actions<'a>(r: iced::widget::Row<'a, Message>) -> Element<'a, Message> {
    scrollable(r.spacing(SP_2).align_y(Alignment::Center))
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(3).scroller_width(3),
        ))
        .width(Length::Shrink)
        .into()
}

/// Stands in for the terminal pane while the terminal is in its own window.
pub fn popped_panel<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    let bar = container(
        row![
            avatar(&t, a, 20.0),
            container(bold(ellipsize(&a.name, 28), TS_SM, t.text))
                .width(Length::Fill)
                .clip(true),
            btn_sm(&t, "⇲ Dock back", Btn::Primary, Some(Message::TermDockBack)),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([0.0, SP_3]))
    .height(Length::Fixed(36.0))
    .align_y(Alignment::Center)
    .style(move |_| fill(t.bg_surface));
    let body = container(
        column![
            label(
                format!("The terminal of {} is open in its own window.", a.name),
                TS_SM,
                t.text_muted
            ),
            label(
                "Close that window, or press Dock back, to bring it here.",
                TS_XS,
                t.text_faint
            ),
        ]
        .spacing(SP_1)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .clip(true)
    .style(move |_| fill(t.bg_sunken));
    column![bar, hline(&t), body].into()
}

/// Contents of the terminal window: bar, the live screen, a footer and the composer.
pub fn window<'a>(app: &'a App, p: &'a PopOut) -> Element<'a, Message> {
    let t = app.t;
    let Some(a) = app.agent_in_floor(p.floor, &p.agent) else {
        return container(label("Agent not found.", TS_SM, t.text_faint))
            .center(Length::Fill)
            .style(move |_| fill(t.bg_app))
            .into();
    };
    let (cols, rows) = p.grid;
    let who = row![
        avatar(&t, a, 20.0),
        bold(ellipsize(&a.name, 28), TS_SM, t.text),
        state_badge(&t, a),
        container(mono(a.cwd.clone(), TS_XS, t.text_faint))
            .width(Length::Fill)
            .clip(true),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let mut bar_row = row![
        container(who).width(Length::Fill).clip(true),
        label(format!("{cols}×{rows}"), TS_XS, t.text_faint),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if a.is_handed_off() {
        bar_row = bar_row.push(btn_sm(
            &t,
            "▶ Start…",
            Btn::Default,
            Some(Message::PopStartHandedOffAsk(a.id.clone())),
        ));
    } else if a.is_sleeping() || a.is_stopped_permanent() {
        let lbl = if a.wake_failed.is_some() {
            "▶ Retry start"
        } else {
            "▶ Start"
        };
        bar_row = bar_row.push(btn_sm(
            &t,
            lbl,
            Btn::Primary,
            Some(Message::PopWakeAgent(a.id.clone())),
        ));
    } else if a.can_sleep_manual() {
        bar_row = bar_row.push(btn_sm(
            &t,
            "☽ Sleep",
            Btn::Default,
            Some(Message::PopSleepAgent(a.id.clone())),
        ));
    }
    if a.can_handoff_lead() {
        bar_row = bar_row.push(btn_sm(
            &t,
            "↗ Continue on another model",
            Btn::Default,
            Some(Message::PopOpenHandoffLead),
        ));
    } else if a.can_handoff_worker() {
        bar_row = bar_row.push(btn_sm(
            &t,
            "↗ Hand off job",
            Btn::Default,
            Some(Message::PopOpenHandoffWorker(a.id.clone())),
        ));
    }
    bar_row = bar_row.push(btn_sm(
        &t,
        "⇲ Dock back",
        Btn::Primary,
        Some(Message::TermDockBack),
    ));
    let bar = container(bar_row)
        .padding(Padding::from([0.0, SP_3]))
        .height(Length::Fixed(36.0))
        .align_y(Alignment::Center)
        .style(move |_| fill(t.bg_surface));

    let screen: Element<'a, Message> = if a.is_handed_off() {
        super::floor::handed_off_terminal_placeholder(t, a).map(|m| match m {
            Message::StartHandedOffAsk(id) => Message::PopStartHandedOffAsk(id),
            Message::OpenDetail(id) => Message::PopOpenDetail(id),
            other => other,
        })
    } else if a.is_sleeping() || (a.wake_failed.is_some() && a.is_stopped_permanent()) {
        super::floor::sleeping_terminal_placeholder(t, a).map(|m| match m {
            Message::WakeAgent(id) => Message::PopWakeAgent(id),
            Message::StartFresh(id) => Message::PopStartFresh(id),
            Message::Nav(crate::app::Screen::Providers) => Message::PopOpenProviders,
            other => other,
        })
    } else {
        let placeholder = if a.is_archived() {
            "Process ended. Agent archived; folder and memory kept."
        } else {
            "Waiting for the terminal…"
        };
        let canvas_el: Element<'a, Message> = canvas(TermCanvas {
            snapshot: app
                .term_snapshot(p.floor, &a.id)
                .filter(|_| !a.is_archived()),
            tokens: t,
            focused: p.focused,
            placeholder,
            find: None,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
        // Keys, size, focus and paste of this canvas belong to the popped-out agent only.
        canvas_el.map(|m| match m {
            Message::TermKey(b) => Message::PopKey(b),
            Message::TermFocus(f) => Message::PopFocus(f),
            Message::TermResized { cols, rows } => Message::PopResized { cols, rows },
            Message::TermPaste => Message::PopPaste,
            Message::TermFindOpen => Message::MainOpened,
            other => other,
        })
    };
    let foot = container(
        row![
            label(
                if p.focused {
                    format!("● Focused — keys go to {}", a.name)
                } else {
                    "○ Click the terminal to type into it".to_string()
                },
                TS_XS,
                if p.focused { t.accent } else { t.text_faint }
            ),
            label(
                "Drag to select · right-click copies · wheel or scrollbar for history · Shift+PageUp/Down",
                TS_XS,
                t.text_faint
            ),
        ]
        .spacing(SP_3),
    )
    .padding(Padding::from([0.0, SP_3]))
    .height(Length::Fixed(28.0))
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .clip(true)
    .style(move |_| fill(t.bg_surface));
    let tab_key = app
        .tab_key_of_floor(p.floor)
        .unwrap_or_else(|| app.tab_key());
    let snap = app.floor_snapshot_by_id(p.floor);
    let queue = snap.and_then(|f| f.queues.get(&a.id));
    let prds = snap.map(|f| &f.prds).unwrap_or(&app.composer.empty_prds);
    let body = container(column![
        bar,
        hline(&t),
        screen,
        hline(&t),
        foot,
        hline(&t),
        super::composer::view_ctx(
            app,
            super::composer::ComposerCtx {
                origin: crate::composer::ComposerOrigin::Popout {
                    win: p.win,
                    tab_key,
                    floor: p.floor,
                },
                win: Some(p.win),
                tab_key,
                floor: p.floor,
                agent: a,
                queue,
                prds,
                win_h: app.win_size.height,
                composer_drag: app.composer_drag.is_some(),
                editor_id: iced::widget::Id::from(format!("composer-box-pop-{}", p.floor)),
            },
        )
        .map(|m| match m {
            Message::Restore(id) => Message::PopRestore(id),
            Message::Restart(id) => Message::PopRestart(id),
            Message::StartFresh(id) => Message::PopStartFresh(id),
            Message::QueuePauseToggle(id) => Message::PopQueuePauseToggle(id),
            Message::WakeAgent(id) => Message::PopWakeAgent(id),
            Message::OpenHandoffLead => Message::PopOpenHandoffLead,
            Message::OpenHandoffWorker(id) => Message::PopOpenHandoffWorker(id),
            Message::StartHandedOffAsk(id) => Message::PopStartHandedOffAsk(id),
            Message::OpenDetail(id) => Message::PopOpenDetail(id),
            other => other,
        })
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| fill(t.bg_app));
    match super::composer::drag_overlay(app) {
        Some(o) => iced::widget::stack![body, o].into(),
        None => body.into(),
    }
}
