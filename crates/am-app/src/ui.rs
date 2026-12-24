//! Small reusable widgets that mirror the CSS components in `design/styles.css`
//! (badge, tag, avatar, meter, buttons, panel, callout, segmented control).

use iced::widget::{button, column, container, progress_bar, row, text, Space};
use iced::{border, Alignment, Border, Color, Element, Length, Padding};

use crate::app::Message;
use crate::model::{Act, AgentInfo, AgentKind, AgentState};
use crate::theme::*;

pub type El<'a> = Element<'a, Message>;

pub fn label<'a>(
    s: impl text::IntoFragment<'a>,
    size: f32,
    color: Color,
) -> iced::widget::Text<'a> {
    text(s).size(size).color(color)
}

pub fn mono<'a>(s: impl text::IntoFragment<'a>, size: f32, color: Color) -> iced::widget::Text<'a> {
    text(s).size(size).color(color).font(MONO)
}

pub fn bold<'a>(s: impl text::IntoFragment<'a>, size: f32, color: Color) -> iced::widget::Text<'a> {
    text(s).size(size).color(color).font(UI_BOLD)
}

pub fn grow() -> Space {
    Space::new().width(Length::Fill)
}

pub fn vgap(v: f32) -> Space {
    Space::new().height(Length::Fixed(v))
}

/// 1 px horizontal rule.
pub fn hline<'a>(t: &Tokens) -> El<'a> {
    let c = t.border;
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| fill(c))
        .into()
}

pub fn vsep<'a>(t: &Tokens) -> El<'a> {
    let c = t.border;
    container(Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(20.0))
        .style(move |_| fill(c))
        .into()
}

// ---- buttons ----

/// Content of a fixed-height button, centred vertically. An Iced button puts its content at the
/// top of the padded area, so a text in a 26 or 32 px button sat high; every fixed-height button
/// wraps its content with this.
pub fn vcenter<'a>(content: impl Into<El<'a>>) -> El<'a> {
    container(content)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .into()
}

pub fn btn<'a>(t: &Tokens, text_: impl Into<String>, kind: Btn, msg: Option<Message>) -> El<'a> {
    let t = *t;
    button(vcenter(text(text_.into()).size(TS_MD)))
        .height(Length::Fixed(H_CONTROL))
        .padding(Padding::from([0.0, SP_3]))
        .style(move |_, s| button_style(&t, kind, s))
        .on_press_maybe(msg)
        .into()
}

pub fn btn_sm<'a>(t: &Tokens, text_: impl Into<String>, kind: Btn, msg: Option<Message>) -> El<'a> {
    let t = *t;
    button(vcenter(text(text_.into()).size(TS_SM)))
        .height(Length::Fixed(26.0))
        .padding(Padding::from([0.0, SP_2]))
        .style(move |_, s| button_style(&t, kind, s))
        .on_press_maybe(msg)
        .into()
}

pub fn btn_lg<'a>(t: &Tokens, text_: impl Into<String>, kind: Btn, msg: Option<Message>) -> El<'a> {
    let t = *t;
    button(vcenter(text(text_.into()).size(TS_MD).font(UI_BOLD)))
        .height(Length::Fixed(40.0))
        .padding(Padding::from([0.0, SP_5]))
        .style(move |_, s| button_style(&t, kind, s))
        .on_press_maybe(msg)
        .into()
}

/// Segmented filter control: one selected button.
pub fn segmented<'a, V: Copy + PartialEq + 'a>(
    t: &Tokens,
    items: Vec<(String, V)>,
    current: V,
    on: impl Fn(V) -> Message + 'a,
) -> El<'a> {
    let mut r = row![].spacing(0);
    for (label_, v) in items {
        let kind = if v == current {
            Btn::Selected
        } else {
            Btn::Default
        };
        let tt = *t;
        r = r.push(
            button(vcenter(text(label_).size(TS_SM)))
                .height(Length::Fixed(28.0))
                .padding(Padding::from([0.0, SP_3]))
                .style(move |_, s| {
                    let mut st = button_style(&tt, kind, s);
                    st.border.radius = border::radius(0.0);
                    st.border.color = tt.border_strong;
                    st.border.width = 1.0;
                    st
                })
                .on_press(on(v)),
        );
    }
    r.into()
}

// ---- badges, tags, avatar ----

pub fn badge<'a>(label_: impl Into<String>, fg: Color, bg: Color) -> El<'a> {
    container(
        row![
            label("●", 8.0, fg),
            label(label_.into(), TS_XS, fg).font(UI_BOLD)
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([3.0, SP_2]))
    .style(move |_| boxed_noborder(bg, R_PILL))
    .into()
}

/// Muted slate-blue sleeping pill with moon glyph (`M23c`, `sleep-wake-m23c.html`).
pub fn sleep_badge<'a>(t: &Tokens) -> El<'a> {
    let (fg, bg, line) = (t.state_sleep, t.state_sleep_weak, t.state_sleep_border);
    container(
        row![
            label("☽", TS_XS, fg),
            label("sleeping", TS_XS, fg).font(UI_BOLD)
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([3.0, SP_2]))
    .style(move |_| boxed(bg, line, R_PILL))
    .into()
}

/// Indigo handed-off pill with arrow glyph (`M23d`, `handoff-m23d.html`).
pub fn handoff_badge<'a>(t: &Tokens) -> El<'a> {
    let (fg, bg, line) = (
        t.state_handoff,
        t.state_handoff_weak,
        t.state_handoff_border,
    );
    container(
        row![
            label("↗", TS_XS, fg),
            label("handed off", TS_XS, fg).font(UI_BOLD)
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([3.0, SP_2]))
    .style(move |_| boxed(bg, line, R_PILL))
    .into()
}

/// Text and colors `(label, fg, bg)` for an agent's state pill (`state_badge`, M23b/M23c/M23d).
pub fn state_badge_parts(t: &Tokens, a: &AgentInfo) -> (String, Color, Color) {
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
    let (fg, bg) = t.state_colors(a.state);
    let mut s = a.state.label().to_string();
    if matches!(a.state, AgentState::Idle) {
        if let Some(m) = a.state_age_min {
            s = format!("idle · {m} min");
        }
    }
    (s, fg, bg)
}

pub fn state_badge<'a>(t: &Tokens, a: &AgentInfo) -> El<'a> {
    if !a.stopping && a.is_handed_off() {
        return handoff_badge(t);
    }
    if !a.stopping && a.is_sleeping() {
        return sleep_badge(t);
    }
    let (s, fg, bg) = state_badge_parts(t, a);
    badge(s, fg, bg)
}

fn boxed_noborder(bg: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(iced::Background::Color(bg)),
        border: Border {
            radius: border::radius(radius),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn tag<'a>(label_: impl Into<String>, color: Color) -> El<'a> {
    // One line: a tag that does not fit is cut by its cell, never wrapped into a tall box.
    container(
        label(label_.into(), TS_XS, color)
            .font(UI_BOLD)
            .wrapping(iced::widget::text::Wrapping::None),
    )
    .padding(Padding::from([1.0, 6.0]))
    .style(move |_| boxed(Color::TRANSPARENT, color, R_SM))
    .into()
}

/// Empty state of a list (plan-m9.md 2.8, H6c): what the thing is, in one sentence, and the one
/// button that fills it. `action` is (button text, message); `None` when nothing the user can do
/// here fills it.
pub fn empty_state<'a>(
    t: &Tokens,
    title: &str,
    sentence: &str,
    action: Option<(&str, Message)>,
) -> El<'a> {
    let mut col = column![
        bold(title.to_string(), TS_MD, t.text),
        label(sentence.to_string(), TS_SM, t.text_muted),
    ]
    .spacing(SP_2)
    .align_x(Alignment::Center);
    if let Some((text_, msg)) = action {
        col = col.push(btn(t, text_.to_string(), Btn::Primary, Some(msg)));
    }
    container(col)
        .padding(SP_6)
        .width(Length::Fill)
        .center_x(Length::Fill)
        .into()
}

pub fn count<'a>(t: &Tokens, n: usize) -> El<'a> {
    let (bg, fg) = (t.accent, t.text_on_accent);
    container(label(n.to_string(), TS_XS, fg).font(UI_BOLD))
        .padding(Padding::from([1.0, 6.0]))
        .style(move |_| boxed_noborder(bg, R_PILL))
        .into()
}

pub fn act_badge<'a>(t: &Tokens, a: Act) -> El<'a> {
    let c = t.act_color(a);
    container(mono(a.label(), TS_XS, c).font(MONO_BOLD))
        .padding(Padding::from([1.0, 6.0]))
        .style(move |_| boxed(Color::TRANSPARENT, c, R_SM))
        .into()
}

pub fn avatar<'a>(t: &Tokens, a: &AgentInfo, size: f32) -> El<'a> {
    let (fg, line) = match a.kind {
        AgentKind::Lead => (t.kind_lead, t.kind_lead),
        AgentKind::Temp => (t.kind_temp, t.kind_temp),
        AgentKind::Agent => (t.text_muted, t.border_strong),
    };
    let bg = t.bg_raised;
    let dim = a.is_archived();
    container(label(a.initials(), TS_XS, if dim { t.text_faint } else { fg }).font(UI_BOLD))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(move |_| boxed(bg, line, R_MD))
        .into()
}

pub fn avatar_text<'a>(t: &Tokens, s: &str, accent: Option<Color>, size: f32) -> El<'a> {
    let (fg, line) = match accent {
        Some(c) => (c, c),
        None => (t.text_muted, t.border_strong),
    };
    let bg = t.bg_raised;
    container(label(s.to_string(), TS_XS, fg).font(UI_BOLD))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(move |_| boxed(bg, line, R_MD))
        .into()
}

/// Context % meter (Iced progress_bar) plus number.
pub fn meter<'a>(t: &Tokens, pct: u8, width: f32) -> El<'a> {
    let (track, bar, line) = (t.bg_raised, t.meter_color(pct), t.border);
    row![
        progress_bar(0.0..=100.0, pct as f32)
            .length(Length::Fixed(width))
            .girth(Length::Fixed(6.0))
            .style(move |_| progress_bar::Style {
                background: iced::Background::Color(track),
                bar: iced::Background::Color(bar),
                border: Border {
                    color: line,
                    width: 1.0,
                    radius: border::radius(R_PILL)
                },
            }),
        label(format!("{pct}%"), TS_SM, t.text),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center)
    .into()
}

// ---- panels ----

pub fn panel<'a>(t: &Tokens, content: impl Into<El<'a>>) -> El<'a> {
    let (bg, line) = (t.bg_surface, t.border);
    container(content)
        .width(Length::Fill)
        .style(move |_| boxed(bg, line, R_LG))
        .into()
}

pub fn panel_head<'a>(t: &Tokens, content: impl Into<El<'a>>) -> El<'a> {
    let t = *t;
    column![
        container(content)
            .padding(Padding::from([SP_3, SP_4]))
            .height(Length::Fixed(44.0))
            .align_y(Alignment::Center),
        hline(&t)
    ]
    .into()
}

#[derive(Clone, Copy)]
pub enum CalloutKind {
    Info,
    Warn,
    Danger,
}

pub fn callout<'a>(
    t: &Tokens,
    kind: CalloutKind,
    glyph: &'a str,
    content: impl Into<El<'a>>,
) -> El<'a> {
    let (line, bg) = match kind {
        CalloutKind::Info => (t.accent, t.accent_weak),
        CalloutKind::Warn => (t.warn, t.state_paused_weak),
        CalloutKind::Danger => (t.danger, t.danger_weak),
    };
    container(
        row![
            label(glyph, TS_MD, line),
            container(content).width(Length::Fill)
        ]
        .spacing(SP_3),
    )
    .padding(Padding::from([SP_3, SP_4]))
    .width(Length::Fill)
    .style(move |_| boxed(bg, line, R_MD))
    .into()
}

pub fn section_title<'a>(t: &Tokens, s: &'a str) -> iced::widget::Text<'a> {
    bold(s, TS_LG, t.text)
}

pub fn page_title<'a>(t: &Tokens, s: &'a str) -> iced::widget::Text<'a> {
    bold(s, TS_XL, t.text)
}

/// Truncate to a character count with an ellipsis (iced text has no ellipsis).
pub fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut o: String = s.chars().take(max.saturating_sub(1)).collect();
        o.push('…');
        o
    }
}

/// On/off switch in the app's colours (the guardrails temps switch and the settings toggles).
pub fn switch<'a>(
    t: &Tokens,
    on: bool,
    f: impl Fn(bool) -> Message + 'a,
) -> iced::widget::Toggler<'a, Message> {
    let t = *t;
    iced::widget::toggler(on)
        .on_toggle(f)
        .size(20.0)
        .style(move |_, status| {
            use iced::widget::toggler;
            let is_on = matches!(
                status,
                toggler::Status::Active { is_toggled: true }
                    | toggler::Status::Hovered { is_toggled: true }
                    | toggler::Status::Disabled { is_toggled: true }
            );
            toggler::Style {
                background: iced::Background::Color(if is_on { t.accent } else { t.border_strong }),
                background_border_width: 0.0,
                background_border_color: Color::TRANSPARENT,
                foreground: iced::Background::Color(if is_on { t.text_on_accent } else { t.text }),
                foreground_border_width: 0.0,
                foreground_border_color: Color::TRANSPARENT,
                text_color: Some(t.text),
                border_radius: None,
                padding_ratio: 0.2,
            }
        })
}

/// Vertical margin left around a modal dialog by the scrim (`padding(SP_6)` top and bottom).
pub const MODAL_MARGIN_Y: f32 = SP_6 * 2.0;

/// Smallest target height for a scrolling modal dialog before Iced clamps it to the viewport.
pub const MODAL_MIN_H: f32 = 240.0;

/// Bounded height of a scrolling modal dialog: at most `cap`, and never taller than the window
/// height minus the scrim margin (`MODAL_MARGIN_Y`). Paired with `Length::Fixed` on the dialog
/// container and `Length::Fill` on its scrollable body, header and footer stay pinned and visible
/// while only the body scrolls; Iced's `Length::Fixed` also clamps down further when banners or
/// screen chrome narrow the viewport.
pub fn modal_height(win_h: f32, cap: f32) -> f32 {
    let cap = if cap.is_finite() && cap > 0.0 {
        cap
    } else {
        MODAL_MIN_H
    };
    let avail = if win_h.is_finite() && win_h > 0.0 {
        win_h - MODAL_MARGIN_Y
    } else {
        cap
    };
    avail.min(cap).max(MODAL_MIN_H.min(cap))
}

// ---- text boxes with undo/redo (M27 F7) ----

/// The type of an editor made by [`undo_editor`].
pub type UndoEditor<'a> =
    iced::widget::TextEditor<'a, iced::advanced::text::highlighter::PlainText, Message>;

/// A text input whose edits are recorded for Ctrl+Z / Ctrl+Y. Use it for every text input; chain
/// `.size()`, `.style()` and the rest as with a plain one. `on_input` is the screen's own message
/// constructor; the recorded step replays it, so no getter or setter is needed.
pub fn undo_input<'a>(
    key: crate::undo::UndoKey,
    placeholder: &str,
    value: &str,
    on_input: impl Fn(String) -> Message + Send + Sync + 'static,
) -> iced::widget::TextInput<'a, Message> {
    undo_input_with(key, placeholder, value, |s| s, on_input)
}

/// Like [`undo_input`] for a box whose handler changes what was typed (the ticket prefix turns it
/// into upper case). `normalize` is that same change: the step records the text the box ends up
/// with, so the next keystroke continues the same history instead of restarting it.
pub fn undo_input_with<'a>(
    key: crate::undo::UndoKey,
    placeholder: &str,
    value: &str,
    normalize: fn(String) -> String,
    on_input: impl Fn(String) -> Message + Send + Sync + 'static,
) -> iced::widget::TextInput<'a, Message> {
    let id = key.id();
    let f = crate::undo::InputFn(std::sync::Arc::new(on_input));
    let id_in = id.clone();
    crate::undo::shown_input(&id, value);
    // The step needs the text before the edit; the box owns its own copy, so keep one too.
    let before = value.to_owned();
    iced::widget::text_input(placeholder, value)
        .id(iced::widget::Id::from(id))
        .on_input(move |after| {
            Message::Undo(crate::undo::UndoMsg::Input {
                id: id_in.clone(),
                before: before.clone(),
                after: normalize(after),
                f: f.clone(),
            })
        })
}

/// A text input with no undo history, for a field that can hold a secret. `reason` says why, and
/// Ctrl+Z does nothing in it.
pub fn plain_input<'a>(
    _reason: &'static str,
    placeholder: &str,
    value: &str,
) -> iced::widget::TextInput<'a, Message> {
    iced::widget::text_input(placeholder, value)
}

/// A multi-line editor with no undo history, for a field that can hold a secret. `reason` says why.
pub fn plain_editor<'a>(
    _reason: &'static str,
    content: &'a iced::widget::text_editor::Content,
) -> UndoEditor<'a> {
    iced::widget::text_editor(content)
}

/// The undo / redo binding of a focused editor: Ctrl+Z undoes, Ctrl+Y and Ctrl+Shift+Z redo.
/// A custom `key_binding` calls this first and handles the other keys itself.
pub fn undo_key_binding(
    key: &crate::undo::UndoKey,
    content: &iced::widget::text_editor::Content,
    kp: &iced::widget::text_editor::KeyPress,
) -> Option<iced::widget::text_editor::Binding<Message>> {
    use iced::keyboard::Key;
    if !matches!(kp.status, iced::widget::text_editor::Status::Focused { .. })
        || !kp.modifiers.command()
    {
        return None;
    }
    let redo = match (kp.key.as_ref(), kp.modifiers.shift()) {
        (Key::Character(c), false) if c.eq_ignore_ascii_case("z") => false,
        (Key::Character(c), false) if c.eq_ignore_ascii_case("y") => true,
        (Key::Character(c), true) if c.eq_ignore_ascii_case("z") => true,
        _ => return None,
    };
    Some(iced::widget::text_editor::Binding::Custom(Message::Undo(
        crate::undo::UndoMsg::Step {
            id: key.id(),
            redo,
            current: content.text(),
        },
    )))
}

/// The wrapped `on_action` of an editor: edits are recorded, cursor moves end the typing step.
pub fn undo_on_action<'a>(
    key: &crate::undo::UndoKey,
    content: &'a iced::widget::text_editor::Content,
    on_action: impl Fn(iced::widget::text_editor::Action) -> Message + Send + Sync + 'static,
) -> impl Fn(iced::widget::text_editor::Action) -> Message + 'a {
    use iced::widget::text_editor::Action;
    let id = key.id();
    crate::undo::shown_editor(&id, || content.text());
    let f = crate::undo::ActionFn(std::sync::Arc::new(on_action));
    move |action| match action {
        Action::Edit(_) => Message::Undo(crate::undo::UndoMsg::Edited {
            id: id.clone(),
            before: content.text(),
            action,
            f: f.clone(),
        }),
        Action::Move(_)
        | Action::Click(_)
        | Action::SelectWord
        | Action::SelectLine
        | Action::SelectAll => Message::Undo(crate::undo::UndoMsg::Moved {
            id: id.clone(),
            action,
            f: f.clone(),
        }),
        other => (f.0)(other),
    }
}

/// A multi-line editor whose edits are recorded for Ctrl+Z / Ctrl+Y. For an editor that needs its
/// own `key_binding`, use [`undo_on_action`] and [`undo_key_binding`] instead.
pub fn undo_editor<'a>(
    key: crate::undo::UndoKey,
    content: &'a iced::widget::text_editor::Content,
    on_action: impl Fn(iced::widget::text_editor::Action) -> Message + Send + Sync + 'static,
) -> UndoEditor<'a> {
    let wrapped = undo_on_action(&key, content, on_action);
    let id = key.id();
    iced::widget::text_editor(content)
        .id(iced::widget::Id::from(id))
        .on_action(wrapped)
        .key_binding(move |kp| {
            undo_key_binding(&key, content, &kp)
                .or_else(|| iced::widget::text_editor::Binding::from_key_press(kp))
        })
}

#[cfg(test)]
mod tests {
    use super::{ellipsize, modal_height, MODAL_MARGIN_Y, MODAL_MIN_H};

    #[test]
    fn ellipsize_cuts_on_char_boundary() {
        assert_eq!(ellipsize("héllo wörld", 6), "héllo…");
        assert_eq!(ellipsize("short", 10), "short");
    }

    #[test]
    fn modal_height_caps_on_large_windows_and_shrinks_on_small_ones() {
        assert_eq!(modal_height(1080.0, 760.0), 760.0);
        assert_eq!(modal_height(860.0, 760.0), 760.0);
        assert_eq!(modal_height(700.0, 760.0), 700.0 - MODAL_MARGIN_Y);
        assert_eq!(modal_height(600.0, 760.0), 600.0 - MODAL_MARGIN_Y);
    }

    #[test]
    fn modal_height_respects_floor_and_handles_degenerate_inputs() {
        assert_eq!(modal_height(260.0, 760.0), MODAL_MIN_H);
        assert_eq!(modal_height(100.0, 760.0), MODAL_MIN_H);
        assert_eq!(modal_height(800.0, 200.0), 200.0);
        assert_eq!(modal_height(0.0, 760.0), 760.0);
        assert_eq!(modal_height(f32::NAN, 760.0), 760.0);
    }
}
