//! The `F1` shortcut sheet and the `Ctrl+K` jump box (M9-F04; mockup `design/shortcuts.html`).

use iced::widget::{button, column, container, row, text_input};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::screens::tabs::{dialog_frame, scrollable_dialog_frame};
use crate::shortcuts::{jump_matches, SHEET};
use crate::theme::*;
use crate::ui::*;

/// Id of the jump box, so it takes the focus when it opens.
pub const JUMP_ID: &str = "jump-box";

pub fn sheet<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let mut body = column![].spacing(SP_3);
    for (group, rows) in SHEET {
        let mut g = column![bold(*group, TS_SM, t.text)].spacing(SP_1);
        for r in rows.iter() {
            let mut line = row![label(r.what, TS_SM, t.text_muted), grow()]
                .spacing(SP_2)
                .align_y(Alignment::Center);
            if r.terminal {
                line = line.push(tag("terminal", t.accent));
            }
            line = line.push(mono(r.keys, TS_SM, t.text));
            g = g.push(line);
        }
        body = body.push(g);
    }
    body = body.push(label(
        "While a terminal has the focus, keys go to the agent's CLI. Only the shortcuts marked terminal work there; press Ctrl+L or click outside it to use the others.",
        TS_XS,
        t.text_faint,
    ));
    scrollable_dialog_frame(
        &t,
        "Keyboard shortcuts",
        body.into(),
        row![
            label("Press F1 again or Esc to close.", TS_XS, t.text_faint),
            grow(),
            btn(&t, "Close", Btn::Primary, Some(Message::CloseModal)),
        ]
        .align_y(Alignment::Center)
        .into(),
        modal_height(app.win_size.height, 580.0),
    )
}

pub fn jump<'a>(app: &'a App, q: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let names: Vec<(String, String)> = app
        .floor
        .as_ref()
        .map(|f| {
            f.agents
                .iter()
                .map(|a| (a.id.clone(), a.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let found: Vec<(String, String)> = jump_matches(&names, q).into_iter().cloned().collect();
    let first = found.first().map(|f| f.0.clone());
    let input = text_input("Agent name", q)
        .id(JUMP_ID)
        .on_input(Message::JumpQuery)
        .on_submit_maybe(first.map(Message::JumpGo))
        .size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .style(move |_, s| input_style(&t, s, false));
    let mut list = column![].spacing(2);
    if found.is_empty() {
        list = list.push(label("No agent has that name.", TS_SM, t.text_faint));
    }
    for (id, name) in found.into_iter().take(12) {
        list = list.push(
            button(label(name, TS_MD, t.text))
                .width(Length::Fill)
                .padding(Padding::from([SP_1, SP_3]))
                .style(move |_, s| button_style(&t, Btn::Row, s))
                .on_press(Message::JumpGo(id)),
        );
    }
    dialog_frame(
        &t,
        "Jump to an agent",
        column![input, container(list).height(Length::Fixed(260.0))]
            .spacing(SP_3)
            .into(),
        row![
            label(
                "Enter opens the first match. Esc closes.",
                TS_XS,
                t.text_faint
            ),
            grow(),
            btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
        ]
        .align_y(Alignment::Center)
        .into(),
    )
}
