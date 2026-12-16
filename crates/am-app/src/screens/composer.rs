//! The composer: one message box under every agent's terminal (plan 3.10, M6-F01/F02, criteria
//! F16.1 to F16.4; mockup `design/composer.html`, CSS block "MILESTONE 6"). Send queues the message
//! for when the agent is idle; Steer types it now. State is `composer::Draft`; actions are
//! `app/update/composer.rs`.

use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::text_editor::{self, Binding};
use iced::widget::{
    button, column, container, row, scrollable, text, text_editor as te, tooltip, Space,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message};
use crate::composer::{
    size_text, Chip, ComposerMsg, Draft, Notice, NoticeKind, SendMode, LIM_COUNT, LIM_MSG,
};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;

fn msg(m: ComposerMsg) -> Message {
    Message::Composer(m)
}

/// How a Steer reaches this agent when it is busy: the provider's own setting from Providers.
fn steer_way(app: &App, a: &AgentInfo) -> (MidTurn, String) {
    app.provider(a.provider)
        .map(|p| (p.cfg.mid_turn, p.cfg.send_key.clone()))
        .unwrap_or_else(|| {
            (
                a.provider.default_mid_turn(),
                a.provider.default_send_key().to_string(),
            )
        })
}

/// "Alt+M" from "alt+m".
fn key_name(k: &str) -> String {
    k.split('+')
        .map(|p| {
            let mut c = p.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Id of the message box, so `Ctrl+L` can focus it.
pub const COMPOSER_ID: &str = "composer-box";

/// Look up persisted prompt history for `target` (agent id, `"chat"`, or `"thread:..."`).
pub(crate) fn history_for<'a>(app: &'a App, target: &str) -> &'a [String] {
    let key = crate::composer::history_target(target).to_string();
    app.active_floor_id()
        .and_then(|fid| app.composer.history.get(&(fid, key)))
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Snapshot of cursor/history state used inside Iced `text_editor::key_binding` (M14.2).
#[derive(Debug, Clone, Copy)]
pub(crate) struct HistoryNavCtx {
    pub no_sel: bool,
    pub on_first_line: bool,
    pub on_last_line: bool,
    pub browsing: bool,
    pub pristine: bool,
    pub has_history: bool,
    pub history_open: bool,
}

impl HistoryNavCtx {
    pub fn from_draft(draft: &Draft, has_history: bool) -> Self {
        let cursor = draft.text.cursor();
        Self {
            no_sel: cursor.selection.is_none(),
            on_first_line: cursor.position.line == 0,
            on_last_line: cursor.position.line + 1 >= draft.text.line_count().max(1),
            browsing: draft.history_idx.is_some(),
            pristine: draft.history_pristine,
            has_history,
            history_open: draft.history_open,
        }
    }

    pub fn key_action(
        self,
        key: &Key<&str>,
        modifiers: Modifiers,
        focused: bool,
    ) -> Option<ComposerMsg> {
        if !focused || !self.no_sel {
            return None;
        }
        let alt_only = modifiers.alt() && !modifiers.control() && !modifiers.shift();
        match key {
            Key::Named(Named::ArrowUp) => {
                if alt_only || (modifiers.is_empty() && self.has_history && (self.on_first_line || self.pristine)) {
                    Some(ComposerMsg::HistoryPrev)
                } else {
                    None
                }
            }
            Key::Named(Named::ArrowDown) => {
                if alt_only || (modifiers.is_empty() && self.browsing && (self.on_last_line || self.pristine)) {
                    Some(ComposerMsg::HistoryNext)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

pub(crate) fn history_button<'a>(
    t: &Tokens,
    enabled: bool,
    open: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    let t = *t;
    button(vcenter(label("↺ History", TS_SM, t.text_muted)))
        .height(Length::Fixed(26.0))
        .padding(Padding::from([0.0, SP_2]))
        .style(move |_, s| button_style(&t, if open { Btn::Selected } else { Btn::Ghost }, s))
        .on_press_maybe(enabled.then_some(on_toggle))
        .into()
}

pub(crate) fn history_popover<'a>(
    t: &Tokens,
    hist: &[String],
    current_idx: Option<usize>,
    on_pick: impl Fn(usize) -> Message + 'a,
) -> Element<'a, Message> {
    let t = *t;
    let mut col = column![label("Recent prompts", TS_XS, t.text_faint)].spacing(2);
    for (idx, entry) in hist.iter().enumerate().rev() {
        let active = current_idx == Some(idx);
        let one_line = entry.replace('\r', "").replace('\n', " ↵ ");
        col = col.push(
            button(label(ellipsize(&one_line, 90), TS_SM, t.text))
                .width(Length::Fill)
                .padding(Padding::from([4.0, SP_2]))
                .style(move |_, s| {
                    let mut st =
                        button_style(&t, if active { Btn::Selected } else { Btn::Ghost }, s);
                    st.border.width = 0.0;
                    st
                })
                .on_press(on_pick(idx)),
        );
    }
    container(scrollable(col).height(Length::Shrink))
        .max_height(220.0)
        .padding(SP_1)
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
        .into()
}

pub fn view<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    let draft: &Draft = app
        .composer
        .drafts
        .get(&(app.tab_key(), a.id.clone()))
        .unwrap_or(&app.composer.empty);
    let empty = QueueView::default();
    let q = app
        .floor
        .as_ref()
        .and_then(|f| f.queues.get(&a.id))
        .unwrap_or(&empty);
    let steer = draft.mode == SendMode::Steer;
    let busy = a.state == AgentState::Active;
    let off = crate::composer::off_reason(a);
    let sending = draft.sending.is_some();
    let locked = sending || q.steer_hold.is_some();
    let waiting = q.items.len();
    let (mid, key) = steer_way(app, a);
    let accent = if steer { t.steer } else { t.accent };
    let name = if a.kind == AgentKind::Lead {
        format!("{} (orchestrator)", a.name)
    } else {
        a.name.clone()
    };

    // ---- chips
    let mut col = column![].spacing(6);
    if app.composer.drag {
        col = col.push(
            row![
                bold(
                    format!("↓ Drop to attach to the message for {}", a.name),
                    TS_SM,
                    t.accent
                ),
                label(
                    "files and images are copied when you send · a folder is passed as a path",
                    TS_XS,
                    t.text_faint
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        );
    }
    if !draft.chips.is_empty() {
        let mut chips = row![].spacing(6).align_y(Alignment::Center);
        for (i, c) in draft.chips.iter().enumerate() {
            chips = chips.push(chip_view(&t, c, i, locked, &|i| {
                msg(ComposerMsg::Remove(i))
            }));
        }
        let chips = chips.wrap();
        let (n, bytes) = draft.totals();
        let over = n >= LIM_COUNT || bytes > LIM_MSG * 9 / 10;
        col = col.push(
            row![
                chips,
                Space::new().width(Length::Fill),
                label(
                    format!(
                        "{n} of {LIM_COUNT} · {} of {} MB",
                        size_text(Some(bytes)),
                        LIM_MSG / 1024 / 1024
                    ),
                    TS_XS,
                    if over { t.danger } else { t.text_faint }
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Start),
        );
    }
    if let Some(s) = &draft.sending {
        let what = if s.files > 0 {
            format!(
                "attaching {} file{}",
                s.files,
                if s.files == 1 { "" } else { "s" }
            )
        } else {
            "sending".to_string()
        };
        col = col.push(
            row![
                label(what, TS_SM, t.accent),
                label(
                    "copying into the floor · the message is queued when every copy is finished",
                    TS_XS,
                    t.text_faint
                ),
            ]
            .spacing(SP_2),
        );
    }

    // ---- text
    let hist = history_for(app, &a.id);
    let hctx = HistoryNavCtx::from_draft(draft, !hist.is_empty());
    let auto_h = auto_height(draft.text.line_count());
    let box_h = app
        .composer_h
        .map_or(auto_h, |h| clamp_height(h, app.win_size.height));
    let (voice_on, ptt) = (app.voice_shown(), app.media.data.settings.ptt.clone());
    let placeholder = if steer {
        format!("Steer {name} now. Enter sends, Shift+Enter adds a line.")
    } else {
        format!(
            "Message {name}. Enter sends, Shift+Enter adds a line; paste an image or drop files to attach."
        )
    };
    let editor = te(&draft.text)
        .id(COMPOSER_ID)
        .placeholder(placeholder)
        .on_action(|a| msg(ComposerMsg::Edit(a)))
        .key_binding(move |kp| {
            let focused = matches!(kp.status, text_editor::Status::Focused { .. });
            if voice_on && crate::voice::ptt_down(&ptt, &kp.key, kp.modifiers) {
                return Some(Binding::Custom(Message::Voice(
                    crate::voice::VoiceMsg::KeyDown {
                        key: kp.key.clone(),
                        modifiers: kp.modifiers,
                    },
                )));
            }
            if let Some(cm) = hctx.key_action(&kp.key.as_ref(), kp.modifiers, focused) {
                return Some(Binding::Custom(msg(cm)));
            }
            match kp.key.as_ref() {
                Key::Named(Named::Escape) if hctx.history_open => {
                    Some(Binding::Custom(Message::Escape))
                }
                Key::Named(Named::Enter) if !kp.modifiers.shift() && focused => {
                    Some(Binding::Custom(msg(ComposerMsg::Send)))
                }
                Key::Character("v") if kp.modifiers.command() => {
                    Some(Binding::Custom(msg(ComposerMsg::PasteKey)))
                }
                _ => Binding::from_key_press(kp),
            }
        })
        .size(TS_MD)
        .height(Length::Fixed(box_h))
        .padding(Padding::from([2.0, 0.0]))
        .style(move |_, status| {
            let mut s = editor_style(&t, status, false);
            s.background = iced::Background::Color(Color::TRANSPARENT);
            s.border.width = 0.0;
            s
        });
    col = col.push(handle(app));
    if draft.history_open && !hist.is_empty() {
        col = col.push(history_popover(&t, hist, draft.history_idx, |idx| {
            msg(ComposerMsg::HistoryPick(idx))
        }));
    }
    col = col.push(editor);

    // ---- bar
    let add = |text_: &str, m: ComposerMsg| {
        let on = off.is_none() && !locked;
        button(vcenter(label(text_.to_string(), TS_SM, t.text_muted)))
            .height(Length::Fixed(26.0))
            .padding(Padding::from([0.0, SP_2]))
            .style(move |_, s| button_style(&t, Btn::Ghost, s))
            .on_press_maybe(on.then(|| msg(m)))
    };
    let effect: Element<Message> = if steer {
        let how = if !busy {
            "idle, typed at once".to_string()
        } else if mid == MidTurn::Join {
            if key.is_empty() {
                "joins the running turn".to_string()
            } else {
                format!("joins the running turn, then {}", key_name(&key))
            }
        } else {
            "interrupts (Esc), then types".to_string()
        };
        row![
            bold("delivers now", TS_SM, t.steer),
            label(format!(" · {how}"), TS_SM, t.text_muted)
        ]
        .into()
    } else {
        let more = if off.is_some() {
            String::new()
        } else if q.pause.is_paused() {
            " · queue paused, it waits".to_string()
        } else if busy {
            format!(" · busy, {waiting} ahead")
        } else if waiting > 0 {
            format!(" · {waiting} ahead")
        } else {
            " · idle, goes in next".to_string()
        };
        row![
            bold("delivers when idle", TS_SM, t.text),
            label(more, TS_SM, t.text_muted)
        ]
        .into()
    };
    let mode_btn = |s: &str, mode: SendMode| {
        let on = draft.mode == mode;
        let (bg, fg) = if on {
            if mode == SendMode::Steer {
                (t.steer_weak, t.steer)
            } else {
                (t.accent_weak, t.text)
            }
        } else {
            (t.bg_surface, t.text_muted)
        };
        let line = if on { accent } else { t.border_strong };
        button(if on {
            bold(s.to_string(), TS_SM, fg)
        } else {
            label(s.to_string(), TS_SM, fg)
        })
        .height(Length::Fixed(26.0))
        .padding(Padding::from([0.0, SP_3]))
        .style(move |_, _| button::Style {
            background: Some(iced::Background::Color(bg)),
            text_color: fg,
            border: iced::Border {
                color: line,
                width: 1.0,
                radius: iced::border::radius(R_SM),
            },
            ..Default::default()
        })
        .on_press_maybe((!locked).then(|| msg(ComposerMsg::SetMode(mode))))
    };
    let can =
        off.is_none() && !locked && draft.can_send() && !(steer && steer_blocked(q).is_some());
    let send_text = if sending {
        "Attaching…"
    } else if q.steer_hold.is_some() {
        "Waiting…"
    } else if steer {
        "↯ Steer now"
    } else {
        "➤ Send"
    };
    let send_btn = button(vcenter(text(send_text).size(TS_MD)))
        .height(Length::Fixed(H_CONTROL))
        .padding(Padding::from([0.0, SP_3]))
        .width(Length::Fixed(100.0))
        .style(move |_, s| button_style(&t, if steer { Btn::Steer } else { Btn::Primary }, s))
        .on_press_maybe(can.then(|| msg(ComposerMsg::Send)));
    let send: Element<Message> = if can || locked {
        send_btn.into()
    } else {
        let why = match (off, steer.then(|| steer_blocked(q)).flatten()) {
            (Some(_), _) => "This agent cannot receive messages now".to_string(),
            (_, Some(w)) => format!("Steer refused: {w}"),
            _ => draft.why_not().to_string(),
        };
        tooltip(send_btn, label(why, TS_XS, t.text), tooltip::Position::Top)
            .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
            .padding(SP_1)
            .into()
    };
    let mut left = row![
        add("＋ File or image", ComposerMsg::PickFiles),
        add("＋ Folder", ComposerMsg::PickFolder),
        history_button(
            &t,
            !hist.is_empty() && off.is_none() && !locked,
            draft.history_open,
            msg(ComposerMsg::HistoryToggle),
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if let Some(m) = mic(app, &a.id) {
        left = left.push(m);
    }
    col = col.push(
        row![
            left,
            Space::new().width(Length::Fill),
            effect,
            row![
                mode_btn("Send", SendMode::Send),
                mode_btn("Steer", SendMode::Steer)
            ]
            .spacing(0),
            send,
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    );

    let boxed_inner = container(col)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| {
            let mut s = boxed(
                t.bg_raised,
                if steer { t.steer } else { t.border_strong },
                R_LG,
            );
            if app_drag(app) {
                s.border.color = t.accent;
            }
            s
        });

    // ---- one line each, under the box
    let mut lines_col = column![boxed_inner].spacing(6);
    if let Some(l) = voice_line(app, &a.id) {
        lines_col = lines_col.push(l);
    }
    for l in notices(app, a, draft, q, off, steer) {
        lines_col = lines_col.push(l);
    }
    container(lines_col)
        .padding(Padding {
            top: SP_2,
            right: SP_3,
            bottom: SP_3,
            left: SP_3,
        })
        .width(Length::Fill)
        .style(move |_| fill(t.bg_surface))
        .into()
}

/// Shortest and tallest text box the user can drag to. The tallest is also half the window.
pub const BOX_MIN_H: f32 = 30.0;
pub const BOX_MAX_H: f32 = 420.0;

/// The box height that fits `lines` lines, up to six (what it was before it could be resized).
pub fn auto_height(lines: usize) -> f32 {
    lines.clamp(1, 6) as f32 * 20.0 + 10.0
}

/// A dragged height held to the minimum, the maximum and half of the window.
pub fn clamp_height(h: f32, win_h: f32) -> f32 {
    let max = if win_h.is_finite() && win_h > 0.0 {
        BOX_MAX_H.min(win_h * 0.5)
    } else {
        BOX_MAX_H
    }
    .max(BOX_MIN_H);
    if h.is_finite() {
        h.clamp(BOX_MIN_H, max)
    } else {
        BOX_MIN_H
    }
}

/// The grip above the text box: drag up to grow, down to shrink, double click to go back to
/// growing with the text.
fn handle<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let on = app.composer_drag.is_some();
    iced::widget::mouse_area(
        container(
            container(Space::new())
                .width(Length::Fixed(36.0))
                .height(Length::Fixed(3.0))
                .style(move |_| fill(if on { t.accent } else { t.border_strong })),
        )
        .width(Length::Fill)
        .height(Length::Fixed(10.0))
        .center_x(Length::Fill)
        .align_y(Alignment::Center),
    )
    .on_press(Message::ComposerResizeStart)
    .on_double_click(Message::ComposerResizeReset)
    .interaction(iced::mouse::Interaction::ResizingVertically)
    .into()
}

/// While the grip is held: a transparent layer over the whole window that follows the pointer,
/// so the drag continues outside the grip.
pub fn drag_overlay<'a>(app: &App) -> Option<Element<'a, Message>> {
    app.composer_drag?;
    Some(
        iced::widget::mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_move(|p| Message::ComposerResizeMove(p.y))
            .interaction(iced::mouse::Interaction::ResizingVertically)
            .into(),
    )
}

fn app_drag(app: &App) -> bool {
    app.composer.drag
}

/// Why a Steer is refused up front (plan 3.10 "Steer against the other rules").
fn steer_blocked(q: &QueueView) -> Option<&'static str> {
    match q.pause {
        QueuePause::ByUser => Some("the queue is paused by you"),
        QueuePause::AfterFailure => Some("the queue is paused after a failed delivery"),
        QueuePause::Running => None,
    }
}

pub(crate) fn chip_view<'a>(
    t: &Tokens,
    c: &'a Chip,
    i: usize,
    locked: bool,
    remove: &dyn Fn(usize) -> Message,
) -> Element<'a, Message> {
    let t = *t;
    let bad = c.bad.is_some();
    let kind = match c.att.kind {
        AttKind::Image => "IMG",
        AttKind::File => "FILE",
        AttKind::Folder => "DIR",
        AttKind::Audio => "WAV",
    };
    let kd = container(text(kind).size(8).color(if c.att.kind == AttKind::Folder {
        t.warn
    } else {
        t.text_muted
    }))
    .width(Length::Fixed(24.0))
    .height(Length::Fixed(20.0))
    .center_x(Length::Fixed(24.0))
    .center_y(Length::Fixed(20.0))
    .style(move |_| boxed(t.bg_sunken, t.border_strong, 3.0));
    let name = label(
        crate::ui::ellipsize(&c.att.name, 28),
        TS_SM,
        if bad { t.text_muted } else { t.text },
    );
    let mut r = row![kd, name].spacing(6).align_y(Alignment::Center);
    r = match &c.bad {
        Some(why) => r.push(bold(why.clone(), TS_XS, t.danger)),
        None => r.push(label(size_text(c.att.size), TS_XS, t.text_faint)),
    };
    if !locked {
        r = r.push(
            button(label("✕", 10.0, t.text_faint))
                .padding(Padding::from([0.0, 4.0]))
                .style(move |_, s| button_style(&t, Btn::Ghost, s))
                .on_press(remove(i)),
        );
    }
    container(r)
        .padding(Padding::from([0.0, 4.0]))
        .height(Length::Fixed(28.0))
        .center_y(Length::Fixed(28.0))
        .style(move |_| {
            if bad {
                boxed(t.danger_weak, t.danger, R_MD)
            } else {
                boxed(t.bg_surface, t.border_strong, R_MD)
            }
        })
        .into()
}

fn notices<'a>(
    app: &'a App,
    a: &'a AgentInfo,
    draft: &'a Draft,
    q: &QueueView,
    off: Option<&'static str>,
    steer: bool,
) -> Vec<Element<'a, Message>> {
    let t = app.t;
    let line =
        |color: Color, body: String, acts: Vec<Element<'a, Message>>| -> Element<'a, Message> {
            let mut r = row![label("●", 8.0, color), label(body, TS_SM, t.text)]
                .spacing(SP_2)
                .align_y(Alignment::Center);
            for x in acts {
                r = r.push(x);
            }
            container(r).padding(Padding::from([0.0, SP_1])).into()
        };
    let mut v = Vec::new();
    if let Some(why) = off {
        let act = if a.is_archived() {
            btn_sm(
                &t,
                "Restore",
                Btn::Default,
                Some(Message::Restore(a.id.clone())),
            )
        } else {
            btn_sm(
                &t,
                "Restart",
                Btn::Default,
                Some(Message::Restart(a.id.clone())),
            )
        };
        let mut acts = vec![act];
        let text = if a.is_archived() {
            format!("Cannot send: {} {why}. Your draft is kept.", a.name)
        } else {
            acts.push(btn_sm(
                &t,
                "Start fresh",
                if a.session_missing {
                    Btn::Primary
                } else {
                    Btn::Default
                },
                Some(Message::StartFresh(a.id.clone())),
            ));
            if a.session_missing {
                format!(
                    "Cannot send: {} {why}; its saved session was not found. Start fresh to continue. Your draft is kept.",
                    a.name
                )
            } else {
                format!("Cannot send: {} {why}. Your draft is kept.", a.name)
            }
        };
        v.push(line(t.text_faint, text, acts));
    } else if steer {
        if let Some(w) = steer_blocked(q) {
            v.push(line(
                t.danger,
                format!("Steer refused: {} · {w}.", a.name),
                vec![
                    btn_sm(
                        &t,
                        "Resume queue",
                        Btn::Default,
                        Some(Message::QueuePauseToggle(a.id.clone())),
                    ),
                    btn_sm(
                        &t,
                        "Use Send instead",
                        Btn::Default,
                        Some(msg(ComposerMsg::SetMode(SendMode::Send))),
                    ),
                ],
            ));
        }
    } else if q.pause.is_paused() {
        v.push(line(
            t.text_faint,
            format!(
                "{} queue is paused. A Send waits in the queue until it resumes.",
                a.name
            ),
            vec![],
        ));
    }
    if let Some(h) = q.steer_hold {
        let why = match h {
            SteerHold::PermissionPrompt => {
                "permission prompt on screen. It is typed when the prompt is answered."
            }
            SteerHold::Typing => "you typed in this terminal less than 2 s ago.",
        };
        v.push(line(
            t.warn,
            format!("Steer waiting: {why}"),
            vec![btn_sm(
                &t,
                "Cancel Steer",
                Btn::Default,
                Some(msg(ComposerMsg::CancelSteer)),
            )],
        ));
    }
    if let Some(Notice { kind, text }) = &draft.notice {
        let c = match kind {
            NoticeKind::Ok => t.ok,
            NoticeKind::Refused | NoticeKind::Failed => t.danger,
        };
        let body = match kind {
            NoticeKind::Ok => text.clone(),
            NoticeKind::Refused => format!("Not queued: {text}"),
            NoticeKind::Failed => {
                format!("Steer failed: {text}. Nothing was sent; the text is back in the box.")
            }
        };
        let mut acts = vec![];
        if *kind == NoticeKind::Failed {
            acts.push(btn_sm(
                &t,
                "Send when idle instead",
                Btn::Default,
                Some(msg(ComposerMsg::SetMode(SendMode::Send))),
            ));
        }
        v.push(line(c, body, acts));
    }
    v
}

// ---- voice input (milestone 10, M10-F05) ---------------------------------------------------------

/// The microphone button of the composer with this draft key, and its hint (mockup `voice()`).
/// `None` when the build has no recording.
pub(crate) fn mic<'a>(app: &'a App, target: &str) -> Option<Element<'a, Message>> {
    use crate::voice::{mmss, Off, Stage, VoiceMsg};
    if !app.voice_shown() {
        return None;
    }
    let t = app.t;
    let mine = app.voice.stage.target() == Some(target);
    let pill = |text_: String,
                fg: Color,
                bg: Color,
                line: Color,
                msg_: Option<Message>|
     -> Element<'a, Message> {
        let body = container(label(text_, TS_SM, fg))
            .height(Length::Fixed(26.0))
            .padding(Padding::from([0.0, SP_2]))
            .center_y(Length::Fixed(26.0))
            .style(move |_| boxed(bg, line, R_MD));
        match msg_ {
            Some(m) => iced::widget::mouse_area(body)
                .on_press(m)
                .on_release(Message::Voice(VoiceMsg::MouseUp))
                .into(),
            None => body.into(),
        }
    };
    let down = Message::Voice(VoiceMsg::MouseDown(target.to_string()));
    let hint = |s: String| label(s, TS_XS, t.text_muted);
    let mut r = row![].spacing(SP_2).align_y(Alignment::Center);
    match (&app.voice.stage, mine) {
        (
            Stage::Held {
                secs,
                level,
                latched,
                ..
            },
            true,
        ) => {
            r = r
                .push(pill(
                    format!("● {}", mmss(*secs)),
                    t.text_on_accent,
                    t.danger,
                    t.danger,
                    Some(down),
                ))
                .push(meter(&t, *level, 60.0))
                .push(hint(if *latched {
                    "click again to stop · Esc cancels".into()
                } else {
                    "release to finish · Esc cancels".into()
                }));
        }
        (Stage::Loading { .. }, true) => {
            r = r
                .push(pill(
                    "◌ loading the speech model…".into(),
                    t.accent,
                    t.bg_surface,
                    t.accent,
                    None,
                ))
                .push(hint(
                    "first use after 10 idle minutes, a few seconds".into(),
                ));
        }
        (Stage::Busy { secs, .. }, true) => {
            r = r
                .push(pill(
                    format!("◌ transcribing {}…", mmss(*secs)),
                    t.accent,
                    t.bg_surface,
                    t.accent,
                    None,
                ))
                .push(hint("on this PC".into()));
        }
        (Stage::Idle, _) => match app.voice_off() {
            Some(Off::NoModel) => {
                r = r.push(pill(
                    "◉ download the speech model".into(),
                    t.text_muted,
                    t.bg_surface,
                    t.border_strong,
                    Some(down),
                ));
            }
            Some(Off::Meeting) => {
                r = r
                    .push(pill(
                        "◉ Voice".into(),
                        t.text_faint,
                        t.bg_surface,
                        t.border,
                        None,
                    ))
                    .push(hint(Off::Meeting.word().into()));
            }
            None => {
                r = r
                    .push(pill(
                        "◉ Voice".into(),
                        t.text_muted,
                        t.bg_surface,
                        t.border_strong,
                        Some(down),
                    ))
                    .push(label(
                        app.media.data.settings.ptt.replace('+', " + "),
                        TS_XS,
                        t.text_faint,
                    ));
            }
        },
        // Another composer is recording or transcribing.
        _ => {
            r = r.push(pill(
                "◉ Voice".into(),
                t.text_faint,
                t.bg_surface,
                t.border,
                None,
            ));
        }
    }
    Some(r.into())
}

/// The line under the box after a voice input: text added, nothing heard, or a failure.
pub(crate) fn voice_line<'a>(app: &'a App, target: &str) -> Option<Element<'a, Message>> {
    use crate::voice::{note_text, Note};
    let t = app.t;
    let n = app.voice.notes.get(target)?;
    let color = match n {
        Note::Added { .. } => t.ok,
        Note::Nothing { .. } => t.text_faint,
        Note::Failed(_) => t.danger,
    };
    let mut r = row![label("●", 8.0, color), label(note_text(n), TS_SM, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if matches!(n, Note::Failed(_)) {
        r = r.push(btn_sm(
            &t,
            "Choose a microphone",
            Btn::Default,
            Some(Message::Nav(crate::app::Screen::Media)),
        ));
    }
    Some(container(r).padding(Padding::from([0.0, SP_1])).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_nav_ctx_preserves_multiline_cursor_and_selection_and_allows_alt() {
        let up = Key::Named(Named::ArrowUp);
        let down = Key::Named(Named::ArrowDown);
        let none = Modifiers::empty();
        let alt = Modifiers::ALT;

        // Middle line of a 3-line draft (not pristine): plain Up/Down moves cursor normally.
        let mid = HistoryNavCtx {
            no_sel: true,
            on_first_line: false,
            on_last_line: false,
            browsing: true,
            pristine: false,
            has_history: true,
            history_open: false,
        };
        assert!(mid.key_action(&up, none, true).is_none());
        assert!(mid.key_action(&down, none, true).is_none());
        // Alt+Up / Alt+Down still recall from the middle line.
        assert!(matches!(
            mid.key_action(&up, alt, true),
            Some(ComposerMsg::HistoryPrev)
        ));
        assert!(matches!(
            mid.key_action(&down, alt, true),
            Some(ComposerMsg::HistoryNext)
        ));

        // First line triggers Prev; last line while browsing triggers Next.
        let first = HistoryNavCtx {
            on_first_line: true,
            ..mid
        };
        assert!(matches!(
            first.key_action(&up, none, true),
            Some(ComposerMsg::HistoryPrev)
        ));
        let last = HistoryNavCtx {
            on_last_line: true,
            ..mid
        };
        assert!(matches!(
            last.key_action(&down, none, true),
            Some(ComposerMsg::HistoryNext)
        ));

        // Non-empty selection or unfocused editor never hijacks Up/Down.
        let selected = HistoryNavCtx {
            no_sel: false,
            on_first_line: true,
            ..mid
        };
        assert!(selected.key_action(&up, none, true).is_none());
        assert!(selected.key_action(&up, alt, true).is_none());
        assert!(first.key_action(&up, none, false).is_none());
    }
}
