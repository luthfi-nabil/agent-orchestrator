//! The live panel of a Realtime meeting (milestone 11, M11-F04; mockups `design/meeting-live.html`
//! and `meeting-live-states.html`; plan-m11.md 2.7, 2.9, 2.11; criteria F19.2a, F19.2b, F19.3e,
//! F19.3i, F19.4a, F19.8a).
//!
//! Left: the live text with times, You and Others, a language mark where the language changes, and
//! the "behind", "skipped" and "muted" notes. Right: the topic line, the state line, the
//! suggestions newest first, "Ask the assistant". The assistant only suggests: no button here moves
//! a card or messages an agent (plan 11, decision "suggest only"). No tokens, no cost, no turn count.

use iced::widget::{column, container, rich_text, row, scrollable, span};
use iced::{Alignment, Color, Length, Padding};

use crate::app::{App, Message};
use crate::assist::*;
use crate::media::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

fn m(x: MediaMsg) -> Message {
    Message::Media(x)
}

/// Height of the panel; the page around it scrolls, so the two lists need a fixed one.
pub const PANEL_HEIGHT: f32 = 520.0;

pub fn kind_color(t: &Tokens, k: SuggestionKind) -> Color {
    match k {
        SuggestionKind::Info => t.accent,
        SuggestionKind::Suggest => t.ok,
        SuggestionKind::Warn => t.warn,
        SuggestionKind::Action => t.kind_temp,
        SuggestionKind::Answer => t.kind_lead,
    }
}

fn tone_colors(t: &Tokens, tone: Tone) -> (Color, Color) {
    // (line, background)
    match tone {
        Tone::Run => (t.accent, t.accent_weak),
        Tone::Ok => (t.ok, t.bg_raised),
        Tone::Pause => (t.warn, t.state_paused_weak),
        Tone::Off => (t.border, t.bg_raised),
        Tone::Bad => (t.danger, t.danger_weak),
    }
}

// ------------------------------------------------------------------------------ the live text

fn legend<'a>(t: &Tokens, who: &'static str, c: Color) -> El<'a> {
    row![label("●", TS_XS, c), bold(who, TS_XS, t.text)]
        .spacing(SP_1)
        .align_y(Alignment::Center)
        .into()
}

fn speaker_color(t: &Tokens, s: Speaker) -> Color {
    match s {
        Speaker::You => t.accent,
        Speaker::Others => t.kind_temp,
    }
}

fn live_rows<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let p = &app.media.assist;
    let mut col = column![].spacing(SP_1).padding(Padding::from([SP_2, SP_4]));
    if p.items.is_empty() && p.muted_since.is_none() {
        return col
            .push(bold("Nothing said yet", TS_MD, t.text))
            .push(label(
                "Lines show here a few seconds after they are said, marked You (your microphone) or Others (the sound of this PC).",
                TS_SM,
                t.text_muted,
            ))
            .into();
    }
    let mut last_lang: Option<&str> = None;
    let mut last_who: Option<Speaker> = None;
    for it in &p.items {
        match it {
            LiveItem::Seg(s) => {
                let new_who = last_who != Some(s.speaker);
                let who: El<'a> = if new_who {
                    bold(s.speaker.word(), TS_SM, speaker_color(&t, s.speaker)).into()
                } else {
                    label("", TS_SM, t.text).into()
                };
                let lang: El<'a> = if last_lang != Some(s.lang.as_str()) && !s.lang.is_empty() {
                    tag(s.lang.clone(), t.text_muted)
                } else {
                    label("", TS_XS, t.text).into()
                };
                col = col.push(
                    row![
                        mono(clock(s.t), TS_XS, t.text_faint).width(Length::Fixed(70.0)),
                        container(who).width(Length::Fixed(52.0)),
                        container(lang).width(Length::Fixed(34.0)),
                        label(s.text.clone(), TS_MD, t.text).width(Length::Fill),
                    ]
                    .spacing(SP_2)
                    .padding(Padding {
                        top: if new_who { SP_2 } else { 0.0 },
                        ..Padding::ZERO
                    }),
                );
                last_lang = Some(s.lang.as_str());
                last_who = Some(s.speaker);
            }
            LiveItem::Skipped { from, to } => {
                col = col.push(label(
                    format!(
                        "[{} to {} not transcribed live; it is in the final transcript]",
                        clock(*from),
                        clock(*to)
                    ),
                    TS_SM,
                    t.warn,
                ));
                last_who = None;
            }
            LiveItem::Muted { from, to } => {
                col = col.push(label(
                    format!(
                        "microphone muted {} to {} · your side is not transcribed",
                        clock(*from),
                        clock(*to)
                    ),
                    TS_SM,
                    t.text_faint,
                ));
                last_who = None;
            }
        }
    }
    if let Some(from) = p.muted_since {
        col = col.push(label(
            format!(
                "microphone muted since {} · your side is not transcribed",
                clock(from)
            ),
            TS_SM,
            t.text_faint,
        ));
    }
    col.into()
}

fn live_side<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let p = &app.media.assist;
    let head = row![
        bold("Live text", TS_MD, t.text),
        legend(&t, "You", t.accent),
        legend(&t, "Others", t.kind_temp),
        grow(),
        label(
            "made on this PC · a whole sentence at a time",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .padding(Padding::from([SP_2, SP_4]));
    let list = scrollable(live_rows(app))
        .id(iced::widget::Id::new(LIVE_SCROLL))
        .anchor_bottom()
        .on_scroll(|v| {
            m(MediaMsg::AssistScrolled(at_end(
                v.absolute_offset_reversed().y,
            )))
        })
        .width(Length::Fill)
        .height(Length::Fill);
    let mut foot = column![].spacing(SP_1).padding(Padding::from([SP_2, SP_4]));
    if p.behind > 0 {
        foot = foot
            .push(bold(
                format!("▲ The live text is {} seconds behind.", p.behind),
                TS_SM,
                t.warn,
            ))
            .push(label(
                "The speech model is busy; the recording is complete.",
                TS_XS,
                t.text_muted,
            ));
    } else {
        foot = foot.push(label(
            "The exact transcript is made again after the meeting and replaces this text.",
            TS_XS,
            t.text_faint,
        ));
    }
    let mut body = column![head, hline(&t), list].width(Length::Fill);
    if !p.follow {
        body = body.push(
            container(btn_sm(
                &t,
                "↓ Latest",
                Btn::Default,
                Some(m(MediaMsg::AssistLatest)),
            ))
            .padding(Padding::from([SP_1, SP_4])),
        );
    }
    body = body.push(hline(&t)).push(foot);
    container(panel(&t, body.height(Length::Fill)))
        .width(Length::FillPortion(3))
        .height(Length::Fill)
        .into()
}

// ------------------------------------------------------------------------------ the side

fn state_box<'a>(t: &Tokens, l: StateLine) -> El<'a> {
    let (line, bg) = tone_colors(t, l.tone);
    let mut acts = row![].spacing(SP_2).align_y(Alignment::Center);
    match l.button {
        Some(LineBtn::Resume) => {
            acts = acts.push(btn_sm(
                t,
                "Resume",
                Btn::Primary,
                Some(m(MediaMsg::AssistResume)),
            ))
        }
        Some(LineBtn::PickOther) => {
            acts = acts.push(btn_sm(
                t,
                "Pick another AI…",
                Btn::Default,
                Some(m(MediaMsg::AssistPickOther)),
            ))
        }
        _ => {}
    }
    if l.restart {
        acts = acts.push(btn_sm(
            t,
            "Start again",
            Btn::Default,
            Some(m(MediaMsg::AssistRestart)),
        ));
    }
    let mut r = row![
        label(l.icon, TS_MD, line),
        column![
            bold(l.title, TS_SM, t.text),
            label(l.detail, TS_XS, t.text_muted)
        ]
        .spacing(2)
        .width(Length::Fill),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if l.button.is_some() || l.restart {
        r = r.push(acts);
    }
    container(r)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| boxed(bg, line, R_MD))
        .into()
}

/// The suggestion text with card keys as links.
fn suggestion_text<'a>(t: &Tokens, s: &SuggestionView) -> El<'a> {
    let spans: Vec<iced::widget::text::Span<'a, String>> = pieces(&s.text, &s.cards)
        .into_iter()
        .map(|p| match p {
            Piece::Text(x) => span(x).color(t.text).size(TS_MD),
            Piece::Card(k) => span(k.clone())
                .color(t.accent)
                .size(TS_MD)
                .underline(true)
                .link(k),
        })
        .collect();
    rich_text(spans)
        .on_link_click(|k: String| m(MediaMsg::AssistCard(k)))
        .font(UI)
        .width(Length::Fill)
        .into()
}

fn suggestion<'a>(app: &'a App, s: &'a SuggestionView) -> El<'a> {
    let t = app.t;
    let (mark, name) = kind_words(s.kind);
    let c = kind_color(&t, s.kind);
    let pinned = s.state == MarkState::Pinned;
    let copied = app.media.assist.copied == Some(s.seq);
    let mut head = row![
        bold(mark, TS_MD, c),
        bold(name, TS_SM, c),
        mono(clock(s.t.max(0.0) as u32), TS_XS, t.text_faint),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if pinned {
        head = head.push(label("★ pinned", TS_XS, t.warn));
    }
    head = head
        .push(grow())
        .push(btn_sm(
            &t,
            if pinned { "Unpin" } else { "Pin" },
            Btn::Ghost,
            Some(m(MediaMsg::AssistPin(s.seq))),
        ))
        .push(btn_sm(
            &t,
            if copied { "Copied" } else { "Copy" },
            Btn::Ghost,
            Some(m(MediaMsg::AssistCopy(s.seq))),
        ))
        .push(btn_sm(
            &t,
            "Dismiss",
            Btn::Ghost,
            Some(m(MediaMsg::AssistDismiss(s.seq))),
        ));
    let mut col = column![head, suggestion_text(&t, s)].spacing(SP_1);
    if !s.quote.trim().is_empty() {
        col = col.push(label(format!("heard: “{}”", s.quote), TS_XS, t.text_faint));
    }
    let (bg, line) = (
        if pinned { t.accent_weak } else { t.bg_raised },
        if pinned { t.accent } else { t.border },
    );
    container(col)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| boxed(bg, line, R_MD))
        .into()
}

fn suggestion_list<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let mut col = column![].spacing(SP_2).padding(Padding::from([SP_2, SP_3]));
    let mut any = false;
    for s in app.media.assist.shown(app.assist_kinds()) {
        any = true;
        col = col.push(suggestion(app, s));
    }
    if !any {
        col = col
            .push(bold("No suggestion yet", TS_MD, t.text))
            .push(label(
                "The assistant writes one only when it has something useful: a card that is already done, who is on a task, a plan that does not match the board.",
                TS_SM,
                t.text_muted,
            ));
    }
    scrollable(col)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn ask_box<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let p = &app.media.assist;
    let tt = t;
    let can = !p.ask.trim().is_empty();
    let mut col = column![].spacing(SP_1);
    if let Some(q) = &p.asked {
        col = col.push(
            row![
                label("you asked", TS_XS, t.text_faint),
                label(ellipsize(q, 90), TS_SM, t.text).width(Length::Fill),
                label("◌ on its way", TS_XS, t.text_faint),
            ]
            .spacing(SP_2),
        );
    }
    col.push(
        row![
            undo_input(
                UndoKey::new("assist.ask", app.undo_scope("")),
                "Ask the assistant, e.g. is the login page done?",
                &p.ask,
                |s| m(MediaMsg::AssistAskEdit(s))
            )
            .on_submit(m(MediaMsg::AssistAskSend))
            .size(TS_MD)
            .padding(Padding::from([6.0, SP_3]))
            .style(move |_, s| input_style(&tt, s, false)),
            btn(
                &t,
                "Ask",
                Btn::Default,
                can.then(|| m(MediaMsg::AssistAskSend))
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .into()
}

fn side<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let p = &app.media.assist;
    let on = p.assistant_on();
    let shown = p.shown(app.assist_kinds()).count();
    let mut head = row![bold("Suggestions", TS_MD, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if shown > 0 {
        head = head.push(label(shown.to_string(), TS_XS, t.text_faint));
    }
    if p.pinned() > 0 {
        head = head.push(label(format!("★ {} kept", p.pinned()), TS_XS, t.warn));
    }
    head = head.push(grow());
    if on {
        if p.view.state != AssistState::Paused {
            head = head.push(btn_sm(
                &t,
                "Pause suggestions",
                Btn::Ghost,
                Some(m(MediaMsg::AssistPause)),
            ));
        }
        head = head
            .push(btn_sm(
                &t,
                "Clear all",
                Btn::Ghost,
                (shown > 0).then(|| m(MediaMsg::AssistClear)),
            ))
            .push(if app.overlay.win.is_some() {
                btn_sm(
                    &t,
                    "Attach back",
                    Btn::Default,
                    Some(Message::Overlay(crate::overlay::OverlayMsg::AttachBack)),
                )
            } else {
                btn_sm(
                    &t,
                    "Detach ↗",
                    Btn::Default,
                    Some(m(MediaMsg::AssistDetach)),
                )
            });
        if app.overlay.is_locked() {
            head = head.push(btn_sm(
                &t,
                "🔒 Unlock window",
                Btn::Default,
                Some(Message::Overlay(crate::overlay::OverlayMsg::Unlock)),
            ));
        }
    }
    let head = head.padding(Padding::from([SP_2, SP_4]));
    let mut body = column![head, hline(&t)].width(Length::Fill);
    if !on {
        body = body.push(
            column![
                bold("Live transcript only", TS_MD, t.text),
                label(
                    "This meeting has no assistant, so there are no suggestions. Nothing leaves this PC during the meeting.",
                    TS_SM,
                    t.text_muted
                ),
                label(
                    "You chose this in the start dialog. It cannot be changed while the meeting records.",
                    TS_XS,
                    t.text_faint
                ),
            ]
            .spacing(SP_1)
            .padding(SP_4),
        );
        return container(panel(&t, body.height(Length::Fill)))
            .width(Length::FillPortion(2))
            .height(Length::Fill)
            .into();
    }
    // the topic line
    let topic: El<'a> = match &p.topic {
        Some(x) => label(x.clone(), TS_MD, t.text).into(),
        None => label(
            "The assistant has not named a topic yet.",
            TS_MD,
            t.text_faint,
        )
        .into(),
    };
    body = body.push(
        row![
            label("Now", TS_XS, t.text_faint).width(Length::Fixed(30.0)),
            container(topic).width(Length::Fill)
        ]
        .spacing(SP_2)
        .padding(Padding::from([SP_2, SP_4])),
    );
    let mut mid = column![state_box(&t, state_line(&p.view))].spacing(SP_2);
    if let Some(why) = &p.refusal {
        mid = mid.push(callout(
            &t,
            CalloutKind::Warn,
            "▲",
            label(why.clone(), TS_SM, t.text),
        ));
    }
    body = body
        .push(container(mid).padding(Padding::from([0.0, SP_3])))
        .push(suggestion_list(app))
        .push(hline(&t))
        .push(container(ask_box(app)).padding(Padding::from([SP_2, SP_3])))
        .push(
            container(label(
                format!(
                    "{}it only suggests: it changes no card and messages no agent.",
                    match &p.view.agent {
                        Some(a) => format!("Assistant: {a} · "),
                        None => String::new(),
                    }
                ),
                TS_XS,
                t.text_faint,
            ))
            .padding(Padding::from([0.0, SP_4])),
        );
    container(panel(&t, body.height(Length::Fill)))
        .width(Length::FillPortion(2))
        .height(Length::Fill)
        .into()
}

/// The panel: live text on the left, the assistant's side on the right.
pub fn panel_view<'a>(app: &'a App) -> El<'a> {
    row![live_side(app), side(app)]
        .spacing(SP_3)
        .height(Length::Fixed(PANEL_HEIGHT))
        .into()
}
