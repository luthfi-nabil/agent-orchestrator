//! The suggestions window (milestone 11, M11-F05; mockup `design/overlay.html`; plan-m11.md 2.11;
//! criteria F19.4b-F19.4h, F19.7a, F19.7b).
//!
//! Its own window, see-through at the chosen level. The background is the only see-through part:
//! the text, the marks and the buttons are solid, and each row has its own dark backing so the text
//! reads over a white screen at any level. No text box and no button that changes a card: it only
//! shows (suggest only). No tokens, no cost. The theme does not change it: it floats over other
//! apps, so it keeps one dark look.

use iced::widget::{button, column, container, mouse_area, row, slider, text, Space};
use iced::{border, Alignment, Background, Border, Color, Length, Padding};

use crate::app::{App, Message};
use crate::assist::*;
use crate::media::*;
use crate::overlay::OverlayMsg;
use crate::theme::*;
use crate::ui::*;

const INK: Color = Color::from_rgb(0.93, 0.95, 0.97);
const INK_MUTED: Color = Color::from_rgb(0.66, 0.70, 0.76);
const BACKING: Color = Color::from_rgba(0.05, 0.06, 0.08, 0.93);
const RED: Color = Color::from_rgb(0.95, 0.27, 0.27);
const GREEN: Color = Color::from_rgb(0.30, 0.82, 0.55);

fn o(m: OverlayMsg) -> Message {
    Message::Overlay(m)
}

/// A flat text button: solid text, no fill.
fn flat<'a>(label_: &str, color: Color, size: f32, msg: Option<Message>) -> El<'a> {
    button(text(label_.to_owned()).size(size).color(color))
        .padding(Padding::from([1.0, 5.0]))
        .style(move |_, s| button::Style {
            background: matches!(s, button::Status::Hovered | button::Status::Pressed)
                .then_some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.14))),
            text_color: color,
            border: Border {
                radius: border::radius(R_SM),
                ..Border::default()
            },
            ..button::Style::default()
        })
        .on_press_maybe(msg)
        .into()
}

fn suggestion_row<'a>(t: &Tokens, s: &SuggestionView) -> El<'a> {
    let (mark, name) = kind_words(s.kind);
    let color = crate::screens::assist::kind_color(t, s.kind);
    let pinned = s.state == MarkState::Pinned;
    let mut cards = row![].spacing(SP_1);
    for c in &s.cards {
        cards = cards.push(flat(
            c,
            color,
            TS_XS,
            Some(Message::Media(MediaMsg::AssistCard(c.clone()))),
        ));
    }
    let head = row![
        bold(mark.to_owned(), TS_SM, color),
        label(name, TS_XS, INK_MUTED),
        label(s.time.clone(), TS_XS, INK_MUTED),
        grow(),
        flat(
            if pinned { "★" } else { "☆" },
            if pinned { t.warn } else { INK_MUTED },
            TS_SM,
            Some(Message::Media(MediaMsg::AssistPin(s.seq)))
        ),
        flat(
            "✕",
            INK_MUTED,
            TS_SM,
            Some(Message::Media(MediaMsg::AssistDismiss(s.seq)))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let body = column![head, label(s.text.clone(), TS_SM, INK), cards].spacing(2);
    let edge = container(Space::new())
        .width(Length::Fixed(3.0))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            ..Default::default()
        });
    container(row![
        edge,
        container(body).padding(Padding::from([SP_1, SP_2]))
    ])
    .width(Length::Fill)
    .height(Length::Shrink)
    .style(|_| container::Style {
        background: Some(Background::Color(BACKING)),
        border: border::rounded(R_SM),
        ..Default::default()
    })
    .into()
}

/// The sharing mark: it says which is true, read back from Windows (F19.7b).
pub fn sharing_mark(hide_wanted: bool, hidden: bool) -> (&'static str, Color) {
    match (hide_wanted, hidden) {
        (true, true) => ("⦸ hidden from sharing", GREEN),
        (true, false) => ("⚠ cannot be hidden here", Color::from_rgb(0.96, 0.69, 0.25)),
        (false, _) => ("◉ visible in sharing", INK_MUTED),
    }
}

/// The words after "Now" in the window: the topic the meeting is on, when there is one. Its own
/// function so a test reads what the window says.
pub fn topic_line(app: &App) -> Option<String> {
    app.media
        .assist
        .topic
        .clone()
        .filter(|t| !t.trim().is_empty())
}

pub fn window(app: &App) -> El<'_> {
    let t = app.t;
    let ov = &app.overlay;
    let set = &app.media.data.settings.assist;
    let level = ov.level(set.overlay_opacity);
    let locked = ov.place.locked;
    let ended = ov.ended.is_some();
    // The only see-through part: the background of the root container.
    let (bg, edge) = (
        Color::from_rgba(0.075, 0.09, 0.115, level),
        if locked {
            Color::from_rgb(0.96, 0.69, 0.25)
        } else {
            Color::from_rgba(1.0, 1.0, 1.0, 0.20)
        },
    );

    let seconds = app.media.data.recording.as_ref().map_or(0, |r| r.seconds);
    let blink = (app.ticks / 15) % 2 == 0;
    let dot = text("●").size(TS_SM).color(if ended || !blink {
        Color::from_rgba(0.95, 0.27, 0.27, 0.35)
    } else {
        RED
    });
    let (mark, mark_color) = sharing_mark(set.hide_overlay_from_capture, ov.capture_hidden);

    let mut head = row![dot]
        .spacing(SP_1)
        .align_y(Alignment::Center)
        .push(if ended {
            bold("Meeting ended", TS_SM, INK)
        } else {
            bold(clock(seconds), TS_SM, INK)
        })
        .push(label(mark, TS_XS, mark_color));
    if locked {
        head = head.push(label("🔒 locked", TS_XS, Color::from_rgb(0.96, 0.69, 0.25)));
    }
    head = head.push(grow());
    if !locked && !ended {
        head = head
            .push(
                slider(
                    40..=100u32,
                    ov.level_live.unwrap_or(set.overlay_opacity),
                    |v| o(OverlayMsg::Opacity(v)),
                )
                .on_release(o(OverlayMsg::OpacityDone))
                .width(Length::Fixed(70.0)),
            )
            .push(flat("Lock", INK, TS_XS, Some(o(OverlayMsg::Lock))))
            .push(flat(
                "Attach back",
                INK,
                TS_XS,
                Some(o(OverlayMsg::AttachBack)),
            ));
    }

    let mut body = column![head].spacing(SP_2);
    if ended {
        body = body.push(
            container(label(
                "The recording stopped. The suggestions stay on the meeting's page.",
                TS_SM,
                INK,
            ))
            .padding(SP_2)
            .style(|_| container::Style {
                background: Some(Background::Color(BACKING)),
                border: border::rounded(R_SM),
                ..Default::default()
            }),
        );
    } else {
        if let Some(topic) = topic_line(app) {
            body = body.push(
                container(
                    row![bold("Now", TS_XS, INK_MUTED), label(topic, TS_SM, INK)].spacing(SP_2),
                )
                .padding(Padding::from([SP_1, SP_2]))
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(BACKING)),
                    border: border::rounded(R_SM),
                    ..Default::default()
                }),
            );
        }
        let rows = set.overlay_rows.clamp(1, 8) as usize;
        let mut shown = 0;
        for s in app.media.assist.shown(&set.kinds).take(rows) {
            body = body.push(suggestion_row(&t, s));
            shown += 1;
        }
        if shown == 0 {
            body = body.push(
                container(label("No suggestions yet.", TS_SM, INK_MUTED))
                    .padding(SP_2)
                    .style(|_| container::Style {
                        background: Some(Background::Color(BACKING)),
                        border: border::rounded(R_SM),
                        ..Default::default()
                    }),
            );
        }
        if set.overlay_live_line {
            if let Some(line) = app.media.assist.items.iter().rev().find_map(|i| match i {
                LiveItem::Seg(s) => Some(s.text.clone()),
                _ => None,
            }) {
                body = body.push(label(line, TS_XS, INK_MUTED));
            }
        }
    }

    // The body drags the window; the grip sizes it. Locked: neither (the clicks pass through).
    let body_area =
        mouse_area(container(body).padding(SP_2).width(Length::Fill)).on_press(o(OverlayMsg::Drag));
    let grip = mouse_area(label("◢", TS_SM, INK_MUTED)).on_press(o(OverlayMsg::Grip));
    let foot = row![Space::new().width(Length::Fill), grip].padding(Padding::from([0.0, SP_1]));
    container(
        column![container(body_area).height(Length::Fill).clip(true), foot].width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: edge,
            width: if locked { 2.0 } else { 1.0 },
            radius: border::radius(R_LG),
        },
        ..Default::default()
    })
    .into()
}
