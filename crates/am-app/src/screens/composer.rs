//! The composer: one message box under every agent's terminal (plan 3.10, M6-F01/F02, criteria
//! F16.1 to F16.4; mockup `design/composer.html`, CSS block "MILESTONE 6"). Send queues the message
//! for when the agent is idle; Steer types it now. State is `composer::Draft`; actions are
//! `app/update/composer.rs`.

use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::text_editor::{self, Binding};
use iced::widget::{
    button, column, container, responsive, row, scrollable, text, text_editor as te, tooltip, Space,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message, TabKey};
use crate::composer::{
    size_text, Chip, ComposerMsg, ComposerOrigin, Draft, Notice, NoticeKind, SendMode, LIM_COUNT,
    LIM_MSG,
};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::voice::VoiceTarget;

fn origin_msg(origin: ComposerOrigin, agent: &str, m: ComposerMsg) -> Message {
    match origin {
        ComposerOrigin::Main { .. } => Message::Composer(m),
        ComposerOrigin::Moved { .. } | ComposerOrigin::Popout { .. } => {
            Message::ComposerIn(origin, agent.to_string(), m)
        }
    }
}

/// Window- and floor-scoped context for rendering the composer (M24b).
pub struct ComposerCtx<'a> {
    pub origin: ComposerOrigin,
    pub win: Option<iced::window::Id>,
    pub tab_key: TabKey,
    pub floor: FloorId,
    pub agent: &'a AgentInfo,
    pub queue: Option<&'a QueueView>,
    /// M25: per-floor PRD summaries & composer preferences (sourced from `floor_snapshot_by_id`, never `app.floor`).
    pub prds: &'a crate::prd::PrdSummaryList,
    pub win_h: f32,
    pub composer_drag: bool,
    pub editor_id: iced::widget::Id,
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

/// Look up persisted prompt history for `target` on `floor` (M14.2, M24b).
pub(crate) fn history_for_floor<'a>(app: &'a App, floor: FloorId, target: &str) -> &'a [String] {
    let key = crate::composer::history_target(target).to_string();
    app.composer
        .history
        .get(&(floor, key))
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Look up persisted prompt history for `target` (agent id, `"chat"`, or `"thread:..."`).
pub(crate) fn history_for<'a>(app: &'a App, target: &str) -> &'a [String] {
    app.active_floor_id()
        .map(|fid| history_for_floor(app, fid, target))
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
                if alt_only
                    || (modifiers.is_empty()
                        && self.has_history
                        && (self.on_first_line || self.pristine))
                {
                    Some(ComposerMsg::HistoryPrev)
                } else {
                    None
                }
            }
            Key::Named(Named::ArrowDown) => {
                if alt_only
                    || (modifiers.is_empty()
                        && self.browsing
                        && (self.on_last_line || self.pristine))
                {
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

/// Minimum inner toolbar width (px) before switching from a single wide row
/// (tools flush left, controls flush right) to the two-row wrapped layout (M23.4).
pub(crate) fn toolbar_wide_threshold(has_voice: bool, has_cancel: bool, is_chat: bool) -> f32 {
    let tools_est = 310.0 + if has_voice { 130.0 } else { 0.0 };
    let controls_est = if is_chat { 110.0 } else { 225.0 } + if has_cancel { 90.0 } else { 0.0 };
    tools_est + controls_est + SP_2
}

/// Shared responsive composer toolbar (M23.4):
/// - Wide (`>= threshold`): tools flush left, controls flush right on one row (no dead gap).
/// - Medium/narrow (`< threshold`): tools wrap on row 1, controls right-align/wrap on row 2.
///
/// Uses `responsive(...).width(Fill).height(Shrink)` so height shrinks to content.
pub(crate) fn composer_toolbar<'a, M: 'a, R: iced::advanced::Renderer + 'a>(
    has_voice: bool,
    has_cancel: bool,
    is_chat: bool,
    make_tools: impl Fn() -> iced::widget::Row<'a, M, iced::Theme, R> + 'a,
    make_controls: impl Fn() -> iced::widget::Row<'a, M, iced::Theme, R> + 'a,
) -> Element<'a, M, iced::Theme, R> {
    let threshold = toolbar_wide_threshold(has_voice, has_cancel, is_chat);
    responsive(move |size| {
        let tools = make_tools().wrap().vertical_spacing(SP_2);
        let controls = make_controls();
        if size.width >= threshold {
            row![
                container(tools).width(Length::Fill),
                container(controls).width(Length::Shrink),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        } else {
            column![
                container(tools).width(Length::Fill),
                container(
                    controls
                        .wrap()
                        .vertical_spacing(SP_2)
                        .align_x(iced::alignment::Horizontal::Right),
                )
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Right),
            ]
            .spacing(SP_2)
            .width(Length::Fill)
            .into()
        }
    })
    .width(Length::Fill)
    .height(Length::Shrink)
    .into()
}

pub fn view<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let floor = app.active_floor_id().unwrap_or(0);
    let tab_key = app.tab_key();
    let snap = app.floor_snapshot_by_id(floor);
    let queue = snap.and_then(|f| f.queues.get(&a.id));
    let prds = snap.map(|f| &f.prds).unwrap_or(&app.composer.empty_prds);
    view_ctx(
        app,
        ComposerCtx {
            origin: ComposerOrigin::Main { tab_key, floor },
            win: app.main_win,
            tab_key,
            floor,
            agent: a,
            queue,
            prds,
            win_h: app.win_size.height,
            composer_drag: app.composer_drag.is_some(),
            editor_id: iced::widget::Id::new(COMPOSER_ID),
        },
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PrdChoiceItem {
    id: String,
    label: String,
}

impl std::fmt::Display for PrdChoiceItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

fn prd_picker<'a>(
    t: &Tokens,
    choices: Vec<PrdChoiceItem>,
    selected: Option<PrdChoiceItem>,
    placeholder: &'static str,
    locked: bool,
    on_pick: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    let t = *t;
    if locked {
        let (text, color) = match selected {
            Some(item) => (item.label, t.text_muted),
            None => (placeholder.to_owned(), t.text_faint),
        };
        return container(
            row![label(text, TS_XS, color), label("▾", TS_XS, t.text_faint)]
                .spacing(SP_1)
                .align_y(Alignment::Center),
        )
        .padding(Padding::from([3.0, SP_2]))
        .style(move |_| boxed(t.bg_raised, t.border_strong, R_MD))
        .into();
    }
    let mut pl = iced::widget::pick_list(choices, selected, move |c| on_pick(c.id))
        .text_size(TS_XS)
        .padding(Padding::from([3.0, SP_2]))
        .width(Length::Shrink)
        .style(move |_, s| pick_style(&t, s))
        .menu_style(move |_| menu_style(&t));
    if !placeholder.is_empty() {
        pl = pl.placeholder(placeholder);
    }
    pl.into()
}

/// Compact `Normal | PRD dev` context strip shared by terminal & Chat composers (M25.2).
/// Returns `(element, prd_blocks_send, optional_disable_reason, active_prd_id)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prd_context_strip<'a>(
    t: &Tokens,
    prds: &'a crate::prd::PrdSummaryList,
    target: &str,
    locked: bool,
    on_mode: impl Fn(crate::prd::PromptInjectMode) -> Message + 'a,
    on_pick: impl Fn(String) -> Message + 'a,
    on_open: impl Fn(Option<String>) -> Message + 'a,
    on_create: Message,
) -> (
    Element<'a, Message>,
    bool,
    Option<&'static str>,
    Option<String>,
) {
    use crate::prd::PromptInjectMode;
    let t = *t;
    let pref = prds.pref_for(target);
    let mode_btn = |txt: &'static str, m: PromptInjectMode| {
        let on = pref.mode == m;
        let (bg, fg, line) = if on {
            if m == PromptInjectMode::PrdDev {
                (t.accent_weak, t.accent, t.accent)
            } else {
                (t.bg_selected, t.text, t.border_strong)
            }
        } else {
            (t.bg_surface, t.text_muted, t.border_strong)
        };
        button(vcenter(if on {
            bold(txt, TS_XS, fg)
        } else {
            label(txt, TS_XS, fg)
        }))
        .height(Length::Fixed(24.0))
        .padding(Padding::from([0.0, SP_2]))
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
        .on_press_maybe((!locked).then(|| on_mode(m)))
    };

    let mut strip = row![row![
        mode_btn("Normal", PromptInjectMode::Normal),
        mode_btn("◫ PRD dev", PromptInjectMode::PrdDev),
    ]
    .spacing(0)]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    if pref.mode == PromptInjectMode::Normal {
        strip = strip.push(label(
            "Standard prompt · zero extra context",
            TS_XS,
            t.text_faint,
        ));
        let el = container(strip.wrap().vertical_spacing(4.0))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 4.0,
                left: 0.0,
            });
        return (el.into(), false, None, None);
    }

    let targetable = prds.targetable_items();
    let choices: Vec<PrdChoiceItem> = targetable
        .iter()
        .map(|p| PrdChoiceItem {
            id: p.id.clone(),
            label: p.display_label(),
        })
        .collect();
    let selected_summary = pref.prd_id.as_deref().and_then(|id| prds.find(id));

    match selected_summary {
        Some(p) if !p.status.is_targetable() || p.file_missing => {
            let state_word = if p.file_missing {
                "missing"
            } else {
                match p.status {
                    crate::prd::PrdStatus::Done => "done",
                    crate::prd::PrdStatus::Archived => "archived",
                    _ => "unavailable",
                }
            };
            strip = strip.push(
                container(bold(format!("⚠ {} ({state_word})", p.id), TS_XS, t.warn))
                    .padding(Padding::from([2.0, 6.0]))
                    .style(move |_| boxed(t.state_paused_weak, t.warn, R_SM)),
            );
            if !choices.is_empty() {
                strip = strip.push(prd_picker(
                    &t,
                    choices,
                    None::<PrdChoiceItem>,
                    "Switch PRD…",
                    locked,
                    on_pick,
                ));
            }
            strip = strip.push(btn_sm(
                &t,
                "Use Normal",
                Btn::Ghost,
                (!locked).then(|| on_mode(PromptInjectMode::Normal)),
            ));
            let el = container(strip.wrap().vertical_spacing(4.0))
                .width(Length::Fill)
                .padding(Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 4.0,
                    left: 0.0,
                });
            (
                el.into(),
                true,
                Some("Selected PRD is archived or done — switch PRD or use Normal"),
                None,
            )
        }
        Some(p) => {
            let cur = choices.iter().find(|c| c.id == p.id).cloned();
            strip = strip.push(prd_picker(&t, choices, cur, "", locked, on_pick));
            strip = strip.push(btn_sm(
                &t,
                "Open ↗",
                Btn::Ghost,
                Some(on_open(Some(p.id.clone()))),
            ));
            strip = strip.push(label("● PRD context", TS_XS, t.accent).font(UI_BOLD));
            let el = container(strip.wrap().vertical_spacing(4.0))
                .width(Length::Fill)
                .padding(Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 4.0,
                    left: 0.0,
                });
            (el.into(), false, None, Some(p.id.clone()))
        }
        None => {
            if choices.is_empty() {
                strip = strip.push(label(
                    "No active or draft PRDs in this folder",
                    TS_XS,
                    t.warn,
                ));
                strip = strip.push(btn_sm(&t, "+ Create PRD", Btn::Primary, Some(on_create)));
                let el = container(strip.wrap().vertical_spacing(4.0))
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 0.0,
                        right: 0.0,
                        bottom: 4.0,
                        left: 0.0,
                    });
                (
                    el.into(),
                    true,
                    Some("Create a PRD or switch to Normal"),
                    None,
                )
            } else {
                strip = strip.push(prd_picker(
                    &t,
                    choices,
                    None::<PrdChoiceItem>,
                    "Pick PRD…",
                    locked,
                    on_pick,
                ));
                strip = strip.push(btn_sm(&t, "Open ↗", Btn::Ghost, Some(on_open(None))));
                let el = container(strip.wrap().vertical_spacing(4.0))
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 0.0,
                        right: 0.0,
                        bottom: 4.0,
                        left: 0.0,
                    });
                (el.into(), true, Some("Pick an active or draft PRD"), None)
            }
        }
    }
}

pub fn view_ctx<'a>(app: &'a App, ctx: ComposerCtx<'a>) -> Element<'a, Message> {
    let t = app.t;
    let a = ctx.agent;
    let empty = QueueView::default();
    let q = ctx.queue.unwrap_or(&empty);
    let origin = ctx.origin;
    let draft: &Draft = app
        .composer
        .drafts
        .get(&(ctx.tab_key, a.id.clone()))
        .unwrap_or(&app.composer.empty);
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
    let aid_prd_mode = a.id.clone();
    let aid_prd_pick = a.id.clone();
    let aid_prd_open = a.id.clone();
    let aid_prd_create = a.id.clone();
    let (prd_strip_el, prd_blocks_send, prd_why, active_prd_id) = prd_context_strip(
        &t,
        ctx.prds,
        &a.id,
        locked,
        move |m| origin_msg(origin, &aid_prd_mode, ComposerMsg::SetPrdMode(m)),
        move |id| origin_msg(origin, &aid_prd_pick, ComposerMsg::PickPrd(id)),
        move |opt| origin_msg(origin, &aid_prd_open, ComposerMsg::OpenPrd(opt)),
        origin_msg(origin, &aid_prd_create, ComposerMsg::CreatePrd),
    );
    col = col.push(prd_strip_el).push(hline(&t));
    if app.composer.drag_in(ctx.win) {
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
            let aid = a.id.clone();
            chips = chips.push(chip_view(&t, c, i, locked, &move |i| {
                origin_msg(origin, &aid, ComposerMsg::Remove(i))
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
    let hist = history_for_floor(app, ctx.floor, &a.id);
    let hctx = HistoryNavCtx::from_draft(draft, !hist.is_empty());
    let auto_h = auto_height(draft.text.line_count());
    let box_h = app
        .composer_h
        .map_or(auto_h, |h| clamp_height(h, ctx.win_h));
    let (voice_on, ptt) = (app.voice_shown(), app.media.data.settings.ptt.clone());
    let placeholder = if let Some(ref pid) = active_prd_id {
        if steer {
            format!("Steer {name} in {pid} mode. Enter sends, Shift+Enter adds a line.")
        } else {
            format!("Message {name} against {pid}. Enter sends, Shift+Enter adds a line.")
        }
    } else if steer {
        format!("Steer {name} now. Enter sends, Shift+Enter adds a line.")
    } else {
        format!(
            "Message {name}. Enter sends, Shift+Enter adds a line; paste an image or drop files to attach."
        )
    };
    let aid_action = a.id.clone();
    let aid_key = a.id.clone();
    let aid_pick = a.id.clone();
    let ctx_win = ctx.win;
    let undo_key = crate::composer::undo_key(ctx.floor, &a.id);
    let undo_key_kb = undo_key.clone();
    let editor =
        te(&draft.text) // undo-wired
            .id(ctx.editor_id)
            .placeholder(placeholder)
            .on_action(crate::ui::undo_on_action(
                &undo_key,
                &draft.text,
                move |act| origin_msg(origin, &aid_action, ComposerMsg::Edit(act)),
            ))
            .key_binding(move |kp| {
                if let Some(b) = crate::ui::undo_key_binding(&undo_key_kb, &draft.text, &kp) {
                    return Some(b);
                }
                let focused = matches!(kp.status, text_editor::Status::Focused { .. });
                if voice_on && crate::voice::ptt_down(&ptt, &kp.key, kp.modifiers) {
                    return Some(Binding::Custom(Message::Voice(
                        crate::voice::VoiceMsg::KeyDown {
                            win: ctx_win,
                            key: kp.key.clone(),
                            modifiers: kp.modifiers,
                        },
                    )));
                }
                if let Some(cm) = hctx.key_action(&kp.key.as_ref(), kp.modifiers, focused) {
                    return Some(Binding::Custom(origin_msg(origin, &aid_key, cm)));
                }
                match kp.key.as_ref() {
                    Key::Named(Named::Escape) if hctx.history_open => Some(Binding::Custom(
                        ctx_win.map_or(Message::Escape, Message::WindowEscape),
                    )),
                    Key::Named(Named::Enter) if !kp.modifiers.shift() && focused => Some(
                        Binding::Custom(origin_msg(origin, &aid_key, ComposerMsg::Send)),
                    ),
                    Key::Character("v") if kp.modifiers.command() => Some(Binding::Custom(
                        origin_msg(origin, &aid_key, ComposerMsg::PasteKey),
                    )),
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
    col = col.push(handle_with(t, ctx.composer_drag));
    if draft.history_open && !hist.is_empty() {
        col = col.push(history_popover(&t, hist, draft.history_idx, move |idx| {
            origin_msg(origin, &aid_pick, ComposerMsg::HistoryPick(idx))
        }));
    }
    col = col.push(editor);

    // ---- bar
    let sleeping = a.is_sleeping();
    let effect: Element<Message> = if sleeping {
        if steer {
            row![
                bold("Wakes & queues", TS_SM, t.state_sleep),
                label(" · normal queued prompt on wake", TS_SM, t.text_muted),
            ]
            .into()
        } else {
            row![
                bold("Wakes agent", TS_SM, t.state_sleep),
                label(
                    " · sending wakes this agent automatically",
                    TS_SM,
                    t.text_muted
                ),
            ]
            .into()
        }
    } else if steer {
        let how = if !busy {
            if q.pause == QueuePause::AfterCancel {
                "idle, typed at once · resumes queue after cancel".to_string()
            } else {
                "idle, typed at once".to_string()
            }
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
        } else if q.pause == QueuePause::AfterCancel {
            " · queue paused after cancel (your Send resumes it)".to_string()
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
    let can = off.is_none()
        && !locked
        && !prd_blocks_send
        && draft.can_send()
        && !(steer && steer_blocked(q).is_some());
    let send_text = if sending {
        "Attaching…"
    } else if q.steer_hold.is_some() {
        "Waiting…"
    } else if steer {
        "↯ Steer now"
    } else {
        "➤ Send"
    };
    let send_why = if !(can || locked) {
        Some(
            match (off, prd_why, steer.then(|| steer_blocked(q)).flatten()) {
                (Some(_), _, _) => "This agent cannot receive messages now".to_string(),
                (_, Some(w), _) => w.to_string(),
                (_, _, Some(w)) => format!("Steer refused: {w}"),
                _ => draft.why_not().to_string(),
            },
        )
    } else {
        None
    };
    let show_cancel = !a.assist;
    let prov_info = app.provider(a.provider);
    let prov_cancel_enabled = prov_info.is_some_and(|p| p.cancel_enabled);
    let cancel_key_lbl = prov_info
        .map(|p| key_name(&p.cfg.cancel_key))
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| key_name(a.provider.default_cancel_key()));
    let can_cancel = show_cancel
        && off.is_none()
        && !sleeping
        && a.state == AgentState::Active
        && !a.cancelling
        && prov_cancel_enabled;
    let cancel_label = if a.cancelling {
        "■ Cancelling…"
    } else {
        "■ Cancel"
    };
    let cancel_tip = cancel_tooltip(a, prov_info, off, &cancel_key_lbl);
    let is_cancelling = a.cancelling;
    let has_voice = app.voice_shown();
    let history_open = draft.history_open;
    let has_history = !hist.is_empty();
    let draft_mode = draft.mode;
    let vt = VoiceTarget {
        win: ctx.win,
        tab_key: ctx.tab_key,
        floor: ctx.floor,
        key: a.id.clone(),
    };
    let aid_tools = a.id.clone();
    let aid_controls = a.id.clone();
    // M23.4: responsive toolbar (wide: tools flush left, controls flush right; narrow: wraps cleanly).
    col = col.push(composer_toolbar(
        has_voice,
        show_cancel,
        false,
        move || {
            let aid = aid_tools.clone();
            let add = |text_: &str, m: ComposerMsg| {
                let on = off.is_none() && !locked;
                button(vcenter(label(text_.to_string(), TS_SM, t.text_muted)))
                    .height(Length::Fixed(26.0))
                    .padding(Padding::from([0.0, SP_2]))
                    .style(move |_, s| button_style(&t, Btn::Ghost, s))
                    .on_press_maybe(on.then(|| origin_msg(origin, &aid, m)))
            };
            let mut tools = row![
                add("＋ File or image", ComposerMsg::PickFiles),
                add("＋ Folder", ComposerMsg::PickFolder),
                history_button(
                    &t,
                    has_history && off.is_none() && !locked,
                    history_open,
                    origin_msg(origin, &aid_tools, ComposerMsg::HistoryToggle),
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center);
            if let Some(m) = mic(app, vt.clone()) {
                tools = tools.push(m);
            }
            tools
        },
        move || {
            let aid_mode = aid_controls.clone();
            let mode_btn = |s: &str, mode: SendMode| {
                let on = draft_mode == mode;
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
                button(vcenter(if on {
                    bold(s.to_string(), TS_SM, fg)
                } else {
                    label(s.to_string(), TS_SM, fg)
                }))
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
                .on_press_maybe(
                    (!locked).then(|| origin_msg(origin, &aid_mode, ComposerMsg::SetMode(mode))),
                )
            };
            let send_btn = button(vcenter(text(send_text).size(TS_MD)))
                .height(Length::Fixed(H_CONTROL))
                .padding(Padding::from([0.0, SP_3]))
                .width(Length::Fixed(100.0))
                .style(move |_, s| {
                    button_style(&t, if steer { Btn::Steer } else { Btn::Primary }, s)
                })
                .on_press_maybe(can.then(|| origin_msg(origin, &aid_controls, ComposerMsg::Send)));
            let send: Element<Message> = match &send_why {
                None => send_btn.into(),
                Some(why) => tooltip(
                    send_btn,
                    label(why.clone(), TS_XS, t.text),
                    tooltip::Position::Top,
                )
                .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
                .padding(SP_1)
                .into(),
            };
            let mut controls = row![].spacing(SP_2).align_y(Alignment::Center);
            if show_cancel {
                let cbtn = button(vcenter(
                    label(
                        cancel_label,
                        TS_SM,
                        if is_cancelling { t.warn } else { t.danger },
                    )
                    .font(UI_BOLD)
                    .wrapping(iced::widget::text::Wrapping::None),
                ))
                .height(Length::Fixed(H_CONTROL))
                .padding(Padding::from([0.0, SP_3]))
                .style(move |_, s| {
                    button_style(
                        &t,
                        if is_cancelling {
                            Btn::Default
                        } else {
                            Btn::Danger
                        },
                        s,
                    )
                })
                .on_press_maybe(
                    can_cancel.then(|| origin_msg(origin, &aid_controls, ComposerMsg::CancelTurn)),
                );
                let cancel_el: Element<Message> = tooltip(
                    cbtn,
                    label(cancel_tip.clone(), TS_XS, t.text),
                    tooltip::Position::Top,
                )
                .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
                .padding(SP_1)
                .into();
                controls = controls.push(cancel_el);
            }
            let steer_btn = mode_btn("Steer", SendMode::Steer);
            let steer_el: Element<Message> = if sleeping {
                tooltip(
                    steer_btn,
                    label(
                        "Wakes sleeping agent as a normal queued prompt",
                        TS_XS,
                        t.text,
                    ),
                    tooltip::Position::Top,
                )
                .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
                .padding(SP_1)
                .into()
            } else {
                steer_btn.into()
            };
            controls
                .push(row![mode_btn("Send", SendMode::Send), steer_el].spacing(0))
                .push(send)
        },
    ));
    col = col.push(container(effect).width(Length::Fill));

    let drag_active = app.composer.drag_in(ctx.win);
    let prd_active_border = active_prd_id.is_some();
    let boxed_inner = container(col)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| {
            let border_c = if drag_active || (prd_active_border && !steer) {
                t.accent
            } else if prd_blocks_send {
                t.warn
            } else if steer {
                t.steer
            } else {
                t.border_strong
            };
            boxed(t.bg_raised, border_c, R_LG)
        });

    // ---- one line each, under the box
    let mut lines_col = column![boxed_inner].spacing(6);
    if let Some(l) = voice_line(app, ctx.tab_key, &a.id) {
        lines_col = lines_col.push(l);
    }
    for l in notices(app, origin, a, draft, q, off, steer) {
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

fn handle_with<'a>(t: Tokens, on: bool) -> Element<'a, Message> {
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
pub fn drag_overlay_for<'a>(
    active: bool,
    on_move: impl Fn(f32) -> Message + 'a,
) -> Option<Element<'a, Message>> {
    if !active {
        return None;
    }
    Some(
        iced::widget::mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_move(move |p| on_move(p.y))
            .interaction(iced::mouse::Interaction::ResizingVertically)
            .into(),
    )
}

/// Main/popout composer drag overlay.
pub fn drag_overlay<'a>(app: &App) -> Option<Element<'a, Message>> {
    drag_overlay_for(app.composer_drag.is_some(), Message::ComposerResizeMove)
}

/// Why a Steer is refused up front (plan 3.10 "Steer against the other rules").
fn steer_blocked(q: &QueueView) -> Option<&'static str> {
    match q.pause {
        QueuePause::ByUser => Some("the queue is paused by you"),
        QueuePause::AfterFailure => Some("the queue is paused after a failed delivery"),
        QueuePause::AfterCancel | QueuePause::Running => None,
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

fn cancel_tooltip(
    a: &AgentInfo,
    prov_info: Option<&ProviderInfo>,
    off: Option<&str>,
    cancel_key_lbl: &str,
) -> String {
    let prov_cancel_enabled = prov_info.is_some_and(|p| p.cancel_enabled);
    if a.cancelling {
        format!("Sent {cancel_key_lbl} once. Waiting for the turn to end.")
    } else if a.is_sleeping() {
        "Agent is sleeping".to_string()
    } else if off.is_some() {
        format!("Cannot cancel: {} is not running.", a.name)
    } else if !prov_cancel_enabled {
        let explicitly_disabled = prov_info.is_some_and(|p| {
            let k = p.cfg.cancel_key.trim();
            k.eq_ignore_ascii_case("none") || k.eq_ignore_ascii_case("off")
        }) || a.provider.cancel_verified_builtin();
        if explicitly_disabled {
            format!(
                "Cancel disabled for {} — configure in Providers settings",
                a.provider.name()
            )
        } else {
            format!(
                "Cancel key not tested for {} — configure in Providers settings",
                a.provider.name()
            )
        }
    } else if a.state != AgentState::Active {
        "Agent is idle".to_string()
    } else {
        format!("Stop the running turn (sends {cancel_key_lbl} once)")
    }
}

fn handoff_action_btn<'a>(t: &Tokens, a: &AgentInfo) -> Option<Element<'a, Message>> {
    if a.can_handoff_lead() {
        Some(btn_sm(
            t,
            "↗ Continue on another model",
            Btn::Default,
            Some(Message::OpenHandoffLead),
        ))
    } else if a.can_handoff_worker() {
        Some(btn_sm(
            t,
            "↗ Hand off job",
            Btn::Default,
            Some(Message::OpenHandoffWorker(a.id.clone())),
        ))
    } else {
        None
    }
}

fn notices<'a>(
    app: &'a App,
    origin: ComposerOrigin,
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
    if a.is_handed_off() {
        let target = a.handed_off_to.as_deref().unwrap_or("target");
        let mut acts = vec![];
        if let Some(tid) = &a.handed_off_to {
            acts.push(btn_sm(
                &t,
                format!("Open {tid} →"),
                Btn::Default,
                Some(Message::OpenDetail(tid.clone())),
            ));
        }
        acts.push(btn_sm(
            &t,
            "▶ Start…",
            Btn::Default,
            Some(Message::StartHandedOffAsk(a.id.clone())),
        ));
        v.push(line(
            t.state_handoff,
            format!(
                "{} was handed off to {target} (not archived). Starting clears the handed-off mark.",
                a.name
            ),
            acts,
        ));
    } else if let Some(reason) = &a.wake_failed {
        let mut acts = vec![btn_sm(
            &t,
            "▶ Retry start",
            Btn::Primary,
            Some(Message::WakeAgent(a.id.clone())),
        )];
        if a.session_missing {
            acts.push(btn_sm(
                &t,
                "Start fresh",
                Btn::Default,
                Some(Message::StartFresh(a.id.clone())),
            ));
        }
        if let Some(hb) = handoff_action_btn(&t, a) {
            acts.push(hb);
        }
        v.push(line(
            t.danger,
            format!("Wake failed: {reason} (no automatic retry)."),
            acts,
        ));
    } else if a.is_sleeping() {
        v.push(
            container(
                row![
                    label("☽", TS_XS, t.state_sleep),
                    label(
                        "Sleeping — sending wakes this agent automatically. Steer sends as a normal queued prompt.",
                        TS_SM,
                        t.state_sleep,
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([SP_1, SP_3]))
            .width(Length::Fill)
            .style(move |_| boxed(t.state_sleep_weak, t.state_sleep_border, R_MD))
            .into(),
        );
    } else if let Some(why) = off {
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
            if let Some(hb) = handoff_action_btn(&t, a) {
                acts.push(hb);
            }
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
    } else if a.cancelling {
        v.push(line(
            t.warn,
            format!(
                "Cancelling… cancel key sent once to {}; waiting for the turn to end.",
                a.name
            ),
            vec![],
        ));
    } else if let Some(c) = &draft.cancelled {
        let mut msg_txt = if let Some(warn) = &c.input_warning {
            format!("Turn cancelled. Queue paused — Send, Steer, or Resume to continue. {warn}")
        } else {
            "Turn cancelled. Queue paused — Send, Steer, or Resume to continue.".to_string()
        };
        if let Some(prev) = &c.preview {
            let trimmed = prev.trim();
            if !trimmed.is_empty() {
                msg_txt.push_str(&format!(" ({})", crate::ui::ellipsize(trimmed, 48)));
            }
        }
        let mut acts = vec![];
        if c.can_resend {
            if let Some(item) = &c.item {
                acts.push(btn_sm(
                    &t,
                    "Send again",
                    Btn::Default,
                    Some(origin_msg(
                        origin,
                        &a.id,
                        ComposerMsg::ResendCancelled(item.clone()),
                    )),
                ));
            }
        }
        if q.pause == QueuePause::AfterCancel {
            acts.push(btn_sm(
                &t,
                "Resume queue",
                Btn::Default,
                Some(origin_msg(origin, &a.id, ComposerMsg::ResumeQueue)),
            ));
        }
        let color = if c.input_warning.is_some() {
            t.danger
        } else {
            t.warn
        };
        v.push(line(color, msg_txt, acts));
    } else if steer {
        if let Some(w) = steer_blocked(q) {
            let mut acts = vec![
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
                    Some(origin_msg(
                        origin,
                        &a.id,
                        ComposerMsg::SetMode(SendMode::Send),
                    )),
                ),
            ];
            if let Some(hb) = handoff_action_btn(&t, a) {
                acts.push(hb);
            }
            v.push(line(
                t.danger,
                format!("Steer refused: {} · {w}.", a.name),
                acts,
            ));
        }
    } else if q.pause == QueuePause::AfterCancel {
        v.push(line(
            t.warn,
            "Queue paused after cancel. Send or Steer lifts it; other items wait for Resume."
                .to_string(),
            vec![btn_sm(
                &t,
                "Resume queue",
                Btn::Default,
                Some(origin_msg(origin, &a.id, ComposerMsg::ResumeQueue)),
            )],
        ));
    } else if q.pause.is_paused() || a.state == AgentState::Paused {
        let acts = handoff_action_btn(&t, a).into_iter().collect();
        v.push(line(
            t.text_faint,
            format!(
                "{} queue is paused. A Send waits in the queue until it resumes.",
                a.name
            ),
            acts,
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
                Some(origin_msg(origin, &a.id, ComposerMsg::CancelSteer)),
            )],
        ));
    }
    if let Some(Notice { kind, text }) = &draft.notice {
        let c = match kind {
            NoticeKind::Ok => t.ok,
            NoticeKind::CancelRefused => t.warn,
            NoticeKind::Refused | NoticeKind::Failed | NoticeKind::CancelFailed => t.danger,
        };
        let body = match kind {
            NoticeKind::Ok => text.clone(),
            NoticeKind::Refused => format!("Not queued: {text}"),
            NoticeKind::Failed => {
                format!("Steer failed: {text}. Nothing was sent; the text is back in the box.")
            }
            NoticeKind::CancelRefused => format!("Cancel refused: {text}"),
            NoticeKind::CancelFailed => format!("Cancel did not end the turn: {text}"),
        };
        let mut acts = vec![];
        if *kind == NoticeKind::Failed {
            acts.push(btn_sm(
                &t,
                "Send when idle instead",
                Btn::Default,
                Some(origin_msg(
                    origin,
                    &a.id,
                    ComposerMsg::SetMode(SendMode::Send),
                )),
            ));
        }
        v.push(line(c, body, acts));
    }
    v
}

// ---- voice input (milestone 10, M10-F05) ---------------------------------------------------------

/// The microphone button of the composer with this target, and its hint (mockup `voice()`).
/// `None` when the build has no recording.
pub(crate) fn mic<'a>(app: &'a App, target: VoiceTarget) -> Option<Element<'a, Message>> {
    use crate::voice::{mmss, Off, Stage, VoiceMsg};
    if !app.voice_shown() {
        return None;
    }
    let t = app.t;
    let mine = app.voice.stage.matches(target.tab_key, &target.key);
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
    let down = Message::Voice(VoiceMsg::MouseDown(target));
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
pub(crate) fn voice_line<'a>(
    app: &'a App,
    tab_key: TabKey,
    target: &str,
) -> Option<Element<'a, Message>> {
    use crate::voice::{note_text, Note};
    let t = app.t;
    let n = app.voice.notes.get(&(tab_key, target.to_string()))?;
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

    /// M21.1 / M23.4 layout logic, headless (null renderer): exercises the actual
    /// `composer_toolbar` widget (`responsive(...).width(Fill).height(Shrink)`) at arbitrary
    /// widths, with the status line underneath.
    fn toolbar_nodes(
        width: f32,
        has_voice: bool,
        has_cancel: bool,
        chat: bool,
    ) -> (iced::Rectangle, iced::Rectangle, iced::Size) {
        use iced::advanced::layout::Limits;
        use iced::advanced::widget::Tree;
        use iced::widget::{button, column, container, row, text};
        use iced::{Element, Size};

        fn tb<'a>(s: &'a str, w: f32) -> Element<'a, (), iced::Theme, ()> {
            button(text(s))
                .width(Length::Fixed(w))
                .height(Length::Fixed(26.0))
                .into()
        }
        let bar = super::composer_toolbar::<(), ()>(
            has_voice,
            has_cancel,
            chat,
            move || {
                let mut r = row![
                    tb("+ File or image", 130.0),
                    tb("+ Folder", 80.0),
                    tb("History", 80.0),
                ]
                .spacing(SP_2);
                if has_voice {
                    r = r.push(tb("Voice", 120.0));
                }
                r
            },
            move || {
                if chat {
                    row![tb("Post", 100.0)].spacing(SP_2)
                } else {
                    let mut r = row![].spacing(SP_2);
                    if has_cancel {
                        r = r.push(tb("Cancel", 82.0));
                    }
                    r.push(row![tb("Send", 60.0), tb("Steer", 60.0)].spacing(0))
                        .push(tb("Send", 100.0))
                }
            },
        );
        let mut el: Element<(), iced::Theme, ()> = column![
            bar,
            container(text("delivers when idle")).width(Length::Fill)
        ]
        .width(Length::Fill)
        .into();
        let mut tree = Tree::new(el.as_widget());
        let n = el.as_widget_mut().layout(
            &mut tree,
            &(),
            &Limits::new(Size::ZERO, Size::new(width, 2000.0)),
        );
        let resp = &n.children()[0];
        let inner = &resp.children()[0];
        let tools_box = &inner.children()[0];
        let controls_outer = &inner.children()[1];
        let controls_inner = &controls_outer.children()[0];
        let c_rel = controls_inner.bounds();
        let c_abs = iced::Rectangle {
            x: controls_outer.bounds().x + c_rel.x,
            y: controls_outer.bounds().y + c_rel.y,
            ..c_rel
        };
        (tools_box.bounds(), c_abs, resp.bounds().size())
    }

    #[test]
    fn m21_1_send_controls_are_never_crushed_or_overlapped_at_narrow_widths() {
        for chat in [false, true] {
            let need = if chat {
                100.0
            } else {
                60.0 + 60.0 + 100.0 + SP_2
            };
            for w in [250.0_f32, 400.0, 800.0] {
                let (t, c, _) = toolbar_nodes(w, true, false, chat);
                assert!(
                    c.width >= need - 0.5,
                    "chat={chat} w={w}: controls crushed to {}",
                    c.width
                );
                assert!(
                    c.x + c.width <= w + 0.5,
                    "chat={chat} w={w}: controls overflow the right edge"
                );
                assert!(
                    t.x + t.width <= w + 0.5,
                    "chat={chat} w={w}: tools overflow the right edge"
                );
                assert!(
                    t.intersection(&c)
                        .is_none_or(|i| i.width < 0.5 || i.height < 0.5),
                    "chat={chat} w={w}: tools {t:?} overlap controls {c:?}"
                );
            }
        }
    }

    #[test]
    fn m23_4_composer_toolbar_wide_medium_narrow_and_shrink_height() {
        // Wide (900 px): single row, tools flush left, controls flush right with zero dead gap.
        for (has_voice, has_cancel, chat) in [
            (true, true, false),
            (true, false, false),
            (false, true, false),
            (true, false, true),
            (false, false, true),
        ] {
            let (t, c, sz) = toolbar_nodes(900.0, has_voice, has_cancel, chat);
            assert!(
                t.x <= 0.5,
                "wide tools not flush left: {t:?} (voice={has_voice}, cancel={has_cancel}, chat={chat})"
            );
            assert!(
                (c.x + c.width - 900.0).abs() <= 0.5,
                "wide controls not flush right (dead gap): c={c:?}"
            );
            assert!(
                c.x >= t.x + t.width - 0.5 || t.intersection(&c).is_none(),
                "wide tools {t:?} overlap controls {c:?}"
            );
            assert!(
                (t.y - c.y).abs() < 20.0,
                "wide layout should stay on one row: t={t:?}, c={c:?}"
            );
            assert!(
                sz.height > 10.0 && sz.height < 80.0,
                "wide responsive height should shrink to content, got {}",
                sz.height
            );
        }

        // Medium (550 px) for agent+voice+cancel and chat+voice: wraps cleanly, controls flush right.
        for (has_cancel, chat) in [(true, false), (false, false), (false, true)] {
            let (t, c, sz) = toolbar_nodes(550.0, true, has_cancel, chat);
            assert!(
                c.y >= t.y + t.height - 0.5,
                "medium controls should be below tools: t={t:?} c={c:?}"
            );
            assert!(
                (c.x + c.width - 550.0).abs() <= 0.5,
                "medium controls not flush right: {c:?}"
            );
            assert!(
                t.x + t.width <= 550.5 && c.x + c.width <= 550.5,
                "medium overflowed 550 px: t={t:?} c={c:?}"
            );
            assert!(
                sz.height < 140.0,
                "medium responsive height should shrink to content, got {}",
                sz.height
            );
        }

        // Narrow (300 px): wraps cleanly with cancel button included, zero overflow or overlap.
        for (has_cancel, chat) in [(true, false), (false, false), (false, true)] {
            let (t, c, sz) = toolbar_nodes(300.0, true, has_cancel, chat);
            assert!(
                t.x + t.width <= 300.5,
                "narrow tools overflowed 300 px: {t:?}"
            );
            assert!(
                c.x + c.width <= 300.5,
                "narrow controls overflowed 300 px: {c:?}"
            );
            assert!(
                t.intersection(&c)
                    .is_none_or(|i| i.width < 0.5 || i.height < 0.5),
                "narrow overlap: t={t:?} c={c:?}"
            );
            assert!(
                sz.height < 220.0,
                "narrow responsive height should shrink to content, got {}",
                sz.height
            );
        }
    }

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

    #[test]
    fn m23_7_steer_blocked_allows_after_cancel_and_blocks_user_or_failure() {
        let mut q = QueueView::default();
        assert_eq!(steer_blocked(&q), None);
        q.pause = QueuePause::AfterCancel;
        assert_eq!(steer_blocked(&q), None);
        q.pause = QueuePause::ByUser;
        assert!(steer_blocked(&q).is_some());
        q.pause = QueuePause::AfterFailure;
        assert!(steer_blocked(&q).is_some());
    }

    #[test]
    fn m23a_cancel_tooltip_distinguishes_disabled_none_from_untested_and_shows_esc_esc() {
        let (mut app, _) = crate::app::App::new(Box::new(crate::fake::FakeBackend::new()));
        let _ = app.update(Message::OpenFolderGo(std::env::temp_dir()));
        for _ in 0..3 {
            let _ = app.update(Message::Tick);
        }
        let mut a = app.agent("api-dev").unwrap().clone();
        a.state = AgentState::Active;
        a.provider = Provider::ClaudeCode;

        // Verified provider explicitly set to "none": says disabled, not "not tested".
        let mut claude_disabled = app.provider(Provider::ClaudeCode).unwrap().clone();
        claude_disabled.cfg.cancel_key = "none".into();
        claude_disabled.sync_cancel();
        assert!(!claude_disabled.cancel_enabled);
        let tip = cancel_tooltip(&a, Some(&claude_disabled), None, "None");
        assert!(tip.starts_with("Cancel disabled for Claude Code"), "{tip}");

        // Untested provider with no key set: says not tested.
        a.provider = Provider::Gemini;
        let gemini_default = app.provider(Provider::Gemini).unwrap().clone();
        assert!(!gemini_default.cancel_enabled);
        let tip_gem = cancel_tooltip(&a, Some(&gemini_default), None, "Esc");
        assert!(
            tip_gem.starts_with("Cancel key not tested for Gemini CLI"),
            "{tip_gem}"
        );

        // Verified OpenCode with esc+esc: active tooltip names Esc+Esc.
        a.provider = Provider::OpenCode;
        let opencode = app.provider(Provider::OpenCode).unwrap().clone();
        assert!(opencode.cancel_enabled);
        let lbl = key_name(&opencode.cfg.cancel_key);
        let tip_op = cancel_tooltip(&a, Some(&opencode), None, &lbl);
        assert_eq!(tip_op, "Stop the running turn (sends Esc+Esc once)");
    }
}
