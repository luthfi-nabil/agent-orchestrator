//! S9 Folder tabs (mockup: design/folder-tabs.html): the tab bar under the title bar, its two
//! dropdowns ("⋯ n" overflow and "＋" add / reopen), the open-folder dialog and the close-tab
//! confirmation. Fixed-width tabs keep the dropdown positions predictable.

use iced::widget::{button, column, container, mouse_area, row, scrollable, tooltip, Space};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message, TabKey, TabMenu};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

pub const H_TABBAR: f32 = 40.0;
const TAB_W: f32 = 214.0;
const TAB_GAP: f32 = 2.0;
const DOTS_W: f32 = 20.0;
const CLOSE_W: f32 = 22.0;
const TAB_SCROLLBAR_H: f32 = 4.0;
/// Space the bar keeps for the "⋯", "＋" buttons and the tab counter.
const BAR_RESERVED: f32 = 8.0 + 60.0 + 40.0 + 120.0;

/// A small coloured badge (running, questions, failures).
pub fn pill<'a>(s: String, fg: Color, bg: Color) -> Element<'a, Message> {
    container(label(s, TS_XS, fg).font(UI_BOLD))
        .padding(Padding::from([1.0, 6.0]))
        .style(move |_| boxed(bg, bg, R_PILL))
        .into()
}

/// Faint muted pill for the `idle` tab mark (regular weight, per M23a mockup).
pub fn faint_pill<'a>(s: String, fg: Color, bg: Color) -> Element<'a, Message> {
    container(label(s, TS_XS, fg))
        .padding(Padding::from([1.0, 6.0]))
        .style(move |_| boxed(bg, bg, R_PILL))
        .into()
}

/// True iff any non-archived agent (regular, lead, temp, or meeting assistant) is in a turn (M23.6).
pub(crate) fn floor_is_working(f: &FloorSnapshot) -> bool {
    f.agents
        .iter()
        .any(|a| !a.is_archived() && a.state == AgentState::Active)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct TabStats {
    pub running: usize,
    pub ask: usize,
    pub failed: usize,
    /// Unread posts in the You box of the chat.
    pub unread: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotifySeverity {
    Danger,
    Accent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CombinedNotify {
    pub total: usize,
    pub severity: NotifySeverity,
    pub badge_text: String,
    pub tooltip: String,
}

/// Combine `failed`, `ask`, and `unread` counts into a single unified badge + breakdown tooltip (M17).
pub(crate) fn combine_notifications(s: TabStats) -> Option<CombinedNotify> {
    let total = s.failed + s.ask + s.unread;
    if total == 0 {
        return None;
    }
    let count_str = if total > 99 {
        "99+".to_string()
    } else {
        total.to_string()
    };
    let severity = if s.failed > 0 {
        NotifySeverity::Danger
    } else {
        NotifySeverity::Accent
    };
    let badge_text = match severity {
        NotifySeverity::Danger => format!("! {count_str}"),
        NotifySeverity::Accent => count_str,
    };
    let mut parts = Vec::new();
    if s.failed > 0 {
        parts.push(format!("{} failed", s.failed));
    }
    if s.ask > 0 {
        parts.push(if s.ask == 1 {
            "1 question".to_string()
        } else {
            format!("{} questions", s.ask)
        });
    }
    if s.unread > 0 {
        parts.push(format!("{} unread", s.unread));
    }
    Some(CombinedNotify {
        total,
        severity,
        badge_text,
        tooltip: parts.join(" · "),
    })
}

/// Character budget for a tab title so the close button stays pinned on the right (M17).
pub(crate) fn tab_title_max_chars(has_notify: bool, ready: bool) -> usize {
    if !ready || has_notify {
        8
    } else {
        12
    }
}

/// True when `a` should count toward a tab's failure badge (M23b.2d).
/// Intentional stop reasons (`Sleeping`, `HandedOff`, `BreakerStop`, `LimitRefused`,
/// `BackgroundDeferred`) never count as tab failures, while genuine failures (`NotLoggedIn`,
/// `StartFailed`, queue failures, or start errors without an intentional stop reason) do.
pub(crate) fn is_tab_failure(a: &AgentInfo) -> bool {
    if a.is_archived() {
        return false;
    }
    if a.queue.failed > 0 || a.queue.pause == QueuePause::AfterFailure {
        return !matches!(a.stop_reason, Some(StopReason::HandedOff));
    }
    if a.stop_reason.is_some_and(StopReason::is_intentional) {
        return false;
    }
    a.stop_reason.is_some_and(StopReason::is_failure)
        || !matches!(a.health, Health::Ok | Health::LoginChecking)
}

/// Counts for the badges of tab `i`: active agents in a turn, open questions (milestone 3) and things
/// that need the user: a failed queue item, brief unconfirmed, not logged in, or start failure.
fn stats(app: &App, i: usize) -> TabStats {
    let Some(f) = app.tab_snapshot(i) else {
        return TabStats::default();
    };
    let running = f
        .agents
        .iter()
        .filter(|a| !a.is_archived() && a.state == AgentState::Active)
        .count();
    let failed = f.agents.iter().filter(|a| is_tab_failure(a)).count();
    TabStats {
        running,
        ask: f.board.open_asks(),
        failed,
        unread: f.chat_unread.0,
    }
}

/// Summary line for a tab's hover tooltip (M23.6, `folder-tabs-m23a.html`).
pub(crate) fn tab_status_summary(app: &App, i: usize) -> String {
    let tab = &app.tabs[i];
    if !tab.ready {
        return "Starting… restoring floor in the background".to_string();
    }
    let mut parts = Vec::new();
    if app.records_in(i) {
        if let Some(rec) = &app.media.data.recording {
            parts.push(format!("Recording {}", crate::media::clock(rec.seconds)));
        }
    }
    if let Some(f) = app.tab_snapshot(i) {
        let non_archived: Vec<&AgentInfo> = f.agents.iter().filter(|a| !a.is_archived()).collect();
        let active: Vec<&str> = non_archived
            .iter()
            .filter(|a| a.state == AgentState::Active)
            .map(|a| a.name.as_str())
            .collect();
        let sleeping_n = non_archived
            .iter()
            .filter(|a| a.kind != AgentKind::Temp && !a.assist && a.is_sleeping())
            .count();
        if !active.is_empty() {
            let mut s = format!(
                "Working · {} of {} agents in a turn ({})",
                active.len(),
                non_archived.len(),
                active.join(", ")
            );
            if sleeping_n > 0 {
                s.push_str(&format!(" · {sleeping_n} sleeping"));
            }
            parts.push(s);
        } else if tab.is_working() {
            parts.push("Working · holding after last turn (anti-flicker)".to_string());
        } else if non_archived.is_empty() {
            parts.push("Idle · no agents".to_string());
        } else if sleeping_n > 0 {
            let awake_n = non_archived.len().saturating_sub(sleeping_n);
            if awake_n == 0 {
                parts.push(format!(
                    "Idle · {sleeping_n} sleeping (all {} agents asleep)",
                    non_archived.len()
                ));
            } else {
                parts.push(format!("Idle · {sleeping_n} sleeping · {awake_n} idle"));
            }
        } else {
            parts.push(format!("Idle · all {} agents idle", non_archived.len()));
        }
    } else if tab.is_working() {
        parts.push("Working".to_string());
    } else {
        parts.push("Idle".to_string());
    }
    parts.join(" · ")
}

fn tab_tooltip<'a>(app: &'a App, i: usize) -> Element<'a, Message> {
    let t = app.t;
    let tab = &app.tabs[i];
    let s = stats(app, i);
    let mut col = column![
        row![
            bold(tab.name.clone(), TS_XS, t.text),
            mono(tab.path.display().to_string(), TS_XS, t.text_faint),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
        label(tab_status_summary(app, i), TS_XS, t.text_muted),
    ]
    .spacing(2);
    if let Some(notify) = combine_notifications(s) {
        let fg = match notify.severity {
            NotifySeverity::Danger => t.danger,
            NotifySeverity::Accent => t.accent,
        };
        col = col.push(label(notify.tooltip, TS_XS, fg));
    }
    col.into()
}

fn badges<'a>(app: &'a App, i: usize, with_notify_tip: bool) -> iced::widget::Row<'a, Message> {
    let t = app.t;
    let tab = &app.tabs[i];
    let front = i == app.active;
    let mut r = row![].spacing(SP_1).align_y(Alignment::Center);
    if !tab.ready {
        return r.push(label("starting…", TS_XS, t.text_faint));
    }
    if app.records_in(i) {
        if let Some(rec) = &app.media.data.recording {
            r = r.push(pill(rec.tab_mark(), t.danger, t.danger_weak));
        }
    }
    let s = stats(app, i);
    let sleeping_n = app.tab_snapshot(i).map_or(0, |f| {
        f.agents
            .iter()
            .filter(|a| a.kind != AgentKind::Temp && !a.assist && a.is_sleeping())
            .count()
    });
    r = r.push(if tab.is_working() {
        pill("● working".into(), t.state_active, t.state_active_weak)
    } else if sleeping_n > 0 && !front {
        pill(format!("☽ {sleeping_n}"), t.state_sleep, t.state_sleep_weak)
    } else if front {
        faint_pill("idle".into(), t.state_idle, t.state_idle_weak)
    } else {
        faint_pill("idle".into(), t.text_faint, t.bg_raised)
    });
    if let Some(notify) = combine_notifications(s) {
        let (fg, bg) = match notify.severity {
            NotifySeverity::Danger => (t.danger, t.danger_weak),
            NotifySeverity::Accent => (t.accent, t.accent_weak),
        };
        let badge = pill(notify.badge_text, fg, bg);
        if with_notify_tip {
            let tip = tooltip(
                badge,
                label(notify.tooltip, TS_XS, t.text),
                tooltip::Position::Bottom,
            )
            .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
            .padding(SP_1);
            r = r.push(tip);
        } else {
            r = r.push(badge);
        }
    }
    r
}

fn tab_width(app: &App, i: usize) -> f32 {
    // The recording tab grows by the width of the mark; its name is not cut.
    if app.records_in(i) {
        TAB_W + 96.0
    } else {
        TAB_W
    }
}

/// Total width of all open non-moved tabs laid out side by side.
fn total_tabs_width(app: &App) -> f32 {
    let vis: Vec<usize> = (0..app.tabs.len())
        .filter(|&i| !app.is_tab_moved(app.tabs[i].key))
        .collect();
    if vis.is_empty() {
        return 0.0;
    }
    let sum: f32 = vis.iter().map(|&i| tab_width(app, i)).sum();
    sum + TAB_GAP * (vis.len().saturating_sub(1) as f32)
}

/// Maximum horizontal width available to the scrollable tab strip.
fn max_strip_width(app: &App) -> f32 {
    (app.window_w - BAR_RESERVED).max(TAB_W)
}

/// Actual width of the scrollable tab strip (shrinks to fit tabs until it overflows, then scrolls).
fn strip_width(app: &App) -> f32 {
    total_tabs_width(app).min(max_strip_width(app))
}

/// True when the open tabs exceed the visible strip width and horizontal scrolling is active.
fn tabs_overflow(app: &App) -> bool {
    total_tabs_width(app) > max_strip_width(app) + 0.5
}

/// Indexes of the tabs shown in the bar without scrolling: the first ones that fit, plus the front tab.
fn visible(app: &App) -> Vec<usize> {
    let all_vis: Vec<usize> = (0..app.tabs.len())
        .filter(|&i| !app.is_tab_moved(app.tabs[i].key))
        .collect();
    let room = ((app.window_w - BAR_RESERVED) / (TAB_W + TAB_GAP)).floor();
    let n = (room as usize).clamp(1, MAX_TABS);
    let mut v: Vec<usize> = all_vis.iter().copied().take(n).collect();
    if !v.contains(&app.active) && all_vis.contains(&app.active) {
        v.push(app.active);
    }
    v
}

fn hidden(app: &App) -> Vec<usize> {
    let v = visible(app);
    (0..app.tabs.len())
        .filter(|&i| !app.is_tab_moved(app.tabs[i].key) && !v.contains(&i))
        .collect()
}

pub fn bar(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let mut tabs_row = row![].spacing(TAB_GAP).align_y(Alignment::End);
    for i in 0..app.tabs.len() {
        let tab = &app.tabs[i];
        if app.is_tab_moved(tab.key) {
            continue;
        }
        let front = i == app.active;
        let dragging = app.drag == Some(tab.key);
        let key: TabKey = tab.key;
        let rejoin_hl = app.is_rejoin_highlighted(key);
        let accent = if front || rejoin_hl {
            t.accent
        } else {
            Color::TRANSPARENT
        };
        let (bg, fg) = if front {
            (t.bg_surface, t.text)
        } else {
            (t.bg_app, t.text_muted)
        };
        let s = stats(app, i);
        let has_notify = combine_notifications(s).is_some();
        let max_chars = tab_title_max_chars(has_notify, tab.ready);
        let title = container(
            label(ellipsize(&tab.name, max_chars), TS_SM, fg)
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .width(Length::Fill)
        .clip(true);
        let menu_open = app.tab_menu == Some(TabMenu::Tab(key));
        let dots = button(
            container(label(
                "⋯",
                TS_XS,
                if menu_open { t.accent } else { t.text_faint },
            ))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(DOTS_W))
        .height(Length::Fixed(22.0))
        .padding(0)
        .style(move |_, s| {
            let mut st = button_style(&t, if menu_open { Btn::Selected } else { Btn::Ghost }, s);
            st.border.width = 0.0;
            st
        })
        .on_press(Message::TabMenu(Some(TabMenu::Tab(key))));
        let close = button(
            container(label("✕", TS_XS, t.text_faint))
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(CLOSE_W))
        .height(Length::Fixed(22.0))
        .padding(0)
        .style(move |_, s| {
            let mut st = button_style(&t, Btn::Ghost, s);
            st.border.width = 0.0;
            st
        })
        .on_press(Message::TabClose(key));
        let inner = row![title, badges(app, i, false), dots, close]
            .spacing(SP_1)
            .width(Length::Fill)
            .align_y(Alignment::Center);
        let body = column![
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(2.0))
                .style(move |_| fill(accent)),
            container(inner)
                .width(Length::Fill)
                .padding(Padding::from([0.0, SP_1]))
                .height(Length::Fixed(H_TABBAR - TAB_SCROLLBAR_H - 3.0))
                .align_y(Alignment::Center),
        ];
        let line = if dragging || rejoin_hl {
            t.accent
        } else {
            t.border
        };
        let w = tab_width(app, i);
        let cell = container(body)
            .width(Length::Fixed(w))
            .style(move |_| boxed(bg, line, 0.0));
        let tab_btn = tooltip(
            crate::app::tab_area(cell, key),
            tab_tooltip(app, i),
            tooltip::Position::Bottom,
        )
        .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
        .padding(SP_1);
        tabs_row = tabs_row.push(tab_btn);
    }

    let mut r = row![].spacing(TAB_GAP).align_y(Alignment::End);
    if app.main_visible_tab_count() > 0 {
        let strip = scrollable(tabs_row)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new()
                    .width(TAB_SCROLLBAR_H)
                    .scroller_width(TAB_SCROLLBAR_H)
                    .margin(0.0),
            ))
            .width(Length::Fixed(strip_width(app)))
            .height(Length::Fixed(H_TABBAR));
        r = r.push(strip);
    }
    if tabs_overflow(app) {
        let hid_count = hidden(app).len().max(1);
        r = r.push(
            container(btn_sm(
                &t,
                format!("⋯ {hid_count}"),
                Btn::Ghost,
                Some(Message::TabMenu(Some(TabMenu::More))),
            ))
            .padding(Padding::from([6.0, 0.0])),
        );
    }
    r = r.push(
        container(btn_sm(
            &t,
            "＋",
            Btn::Ghost,
            Some(Message::TabMenu(Some(TabMenu::Add))),
        ))
        .padding(Padding::from([6.0, 0.0])),
    );
    let bg = t.bg_app;
    container(
        row![
            r,
            grow(),
            container(label(
                format!("{} of {} tabs", app.tabs.len(), MAX_TABS),
                TS_XS,
                t.text_faint
            ))
            .padding(Padding::from([0.0, SP_2]))
            .align_y(Alignment::Center)
            .height(Length::Fixed(H_TABBAR)),
        ]
        .align_y(Alignment::End),
    )
    .padding(Padding::from([0.0, SP_2]))
    .height(Length::Fixed(H_TABBAR))
    .width(Length::Fill)
    .style(move |_| fill(bg))
    .into()
}

// ---- dropdowns ----------------------------------------------------------------------------------

fn menu_item<'a>(
    t: &Tokens,
    content: impl Into<Element<'a, Message>>,
    msg: Option<Message>,
) -> Element<'a, Message> {
    let t = *t;
    button(vcenter(content))
        .width(Length::Fill)
        .height(Length::Fixed(32.0))
        .padding(Padding::from([0.0, SP_3]))
        .style(move |_, s| {
            let mut st = button_style(&t, Btn::Row, s);
            st.border.width = 0.0;
            st.border.radius = 0.into();
            st
        })
        .on_press_maybe(msg)
        .into()
}

fn menu_label<'a>(t: &Tokens, s: &'a str) -> Element<'a, Message> {
    container(label(s.to_uppercase(), TS_XS, t.text_faint))
        .padding(Padding::from([SP_2, SP_3]))
        .into()
}

/// The open dropdown, placed under the bar. A full-window catcher closes it on any click.
pub fn menu_layer(app: &App, menu: TabMenu) -> Element<'_, Message> {
    let t = app.t;
    let mut top = H_TITLEBAR + 1.0 + H_TABBAR + 1.0 + 2.0;
    let more_left = (SP_2 + strip_width(app)).min((app.window_w - 300.0).max(SP_2));
    let (left, panel): (f32, Element<'_, Message>) = match menu {
        TabMenu::More => {
            let mut c = column![menu_label(&t, "All open tabs")];
            for (i, tab) in app.tabs.iter().enumerate() {
                let moved = app.is_tab_moved(tab.key);
                let prefix = if i == app.active { "● " } else { "" };
                let mut item_row = row![
                    label(format!("{prefix}{}", tab.name), TS_SM, t.text),
                    grow()
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center);
                if moved {
                    item_row = item_row.push(tag("in own window ↗", t.accent));
                } else {
                    item_row = item_row.push(badges(app, i, true));
                }
                c = c.push(menu_item(
                    &t,
                    item_row,
                    Some(if moved {
                        Message::FocusMovedTab(tab.key)
                    } else {
                        Message::TabPress(tab.key)
                    }),
                ));
            }
            (more_left, scrollable(c).height(Length::Shrink).into())
        }
        TabMenu::Add => {
            let left = (more_left + if tabs_overflow(app) { 60.0 } else { 0.0 })
                .min((app.window_w - 300.0).max(SP_2));
            let mut c = column![menu_item(
                &t,
                row![
                    label("Open folder…", TS_SM, t.text),
                    grow(),
                    label("Ctrl+T", TS_XS, t.text_faint)
                ]
                .align_y(Alignment::Center),
                Some(Message::OpenFolderDialog),
            )];
            c = c.push(hline(&t));
            c = c.push(menu_label(&t, "Reopen closed tab · Ctrl+Shift+T"));
            if app.closed.is_empty() {
                c = c.push(
                    container(label("Nothing closed yet.", TS_XS, t.text_faint))
                        .padding(Padding::from([SP_2, SP_3])),
                );
            }
            for p in app.closed.iter().take(10) {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.display().to_string());
                c = c.push(menu_item(
                    &t,
                    row![
                        label(name, TS_SM, t.text),
                        mono(ellipsize(&p.display().to_string(), 28), TS_XS, t.text_faint)
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                    Some(Message::ReopenClosed(p.clone())),
                ));
            }
            (left, c.into())
        }
        TabMenu::Tab(key) => {
            let Some(i) = app.tabs.iter().position(|x| x.key == key) else {
                return container(Space::new()).into();
            };
            let tab = &app.tabs[i];
            let offset: f32 = (0..i)
                .filter(|&j| !app.is_tab_moved(app.tabs[j].key))
                .map(|j| tab_width(app, j) + TAB_GAP)
                .sum();
            let strip_room = (max_strip_width(app) - TAB_W).max(0.0);
            let left = (SP_2 + offset.min(strip_room))
                .min((app.window_w - 330.0).max(SP_2))
                .max(SP_2);
            let can_move = app.main_visible_tab_count() > 1;
            let move_item: Element<'_, Message> = if can_move {
                menu_item(
                    &t,
                    row![
                        bold("Move to new window", TS_SM, t.text),
                        grow(),
                        label("⧉", TS_XS, t.text_faint),
                    ]
                    .align_y(Alignment::Center),
                    Some(Message::MoveTabToWindow(key)),
                )
            } else {
                let disabled_row = menu_item(
                    &t,
                    row![
                        label("Move to new window", TS_SM, t.text_faint),
                        grow(),
                        label("disabled", TS_XS, t.text_faint),
                    ]
                    .align_y(Alignment::Center),
                    None,
                );
                tooltip(
                    disabled_row,
                    label(
                        "Only tab open — open another folder to move one out",
                        TS_XS,
                        t.text,
                    ),
                    tooltip::Position::Right,
                )
                .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
                .padding(SP_1)
                .into()
            };
            let c = column![
                container(label(tab.name.clone(), TS_XS, t.text_faint))
                    .padding(Padding::from([SP_2, SP_3])),
                move_item,
                menu_item(
                    &t,
                    row![
                        label("Close tab", TS_SM, t.text),
                        grow(),
                        label("Ctrl+W", TS_XS, t.text_faint),
                    ]
                    .align_y(Alignment::Center),
                    Some(Message::TabClose(key)),
                ),
                hline(&t),
                menu_item(
                    &t,
                    label("Copy folder path", TS_SM, t.text),
                    Some(Message::TabCopyPath(key)),
                ),
                menu_item(
                    &t,
                    label("Show in Explorer", TS_SM, t.text),
                    Some(Message::TabShowInExplorer(key)),
                ),
            ];
            (left, c.into())
        }
        TabMenu::Moved => {
            top = H_TITLEBAR + 2.0;
            let mut c = column![menu_label(&t, "Open in other windows")];
            let mut count = 0usize;
            for tab in &app.tabs {
                if !app.is_tab_moved(tab.key) {
                    continue;
                }
                count += 1;
                let status = if !tab.ready {
                    label("starting…", TS_XS, t.text_faint).into()
                } else if tab.is_working() {
                    pill("● working".into(), t.state_active, t.state_active_weak)
                } else {
                    faint_pill("idle".into(), t.state_idle, t.state_idle_weak)
                };
                c = c.push(menu_item(
                    &t,
                    row![
                        bold(tab.name.clone(), TS_SM, t.text),
                        grow(),
                        status,
                        label("Focus ↗", TS_XS, t.text_faint),
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                    Some(Message::FocusMovedTab(tab.key)),
                ));
            }
            if count == 0 {
                c = c.push(
                    container(label("No folders in other windows.", TS_XS, t.text_faint))
                        .padding(Padding::from([SP_2, SP_3])),
                );
            }
            let left = 260.0_f32.min((app.window_w - 330.0).max(SP_2));
            (left, scrollable(c).height(Length::Shrink).into())
        }
    };
    let panel = container(panel)
        .width(Length::Fixed(320.0))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_MD));
    let catcher = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(Message::TabMenu(None));
    iced::widget::stack![
        catcher,
        container(panel).padding(Padding {
            top,
            left,
            right: 0.0,
            bottom: 0.0
        })
    ]
    .into()
}

// ---- dialogs ------------------------------------------------------------------------------------

/// "Open a folder in a new tab": path, Browse, recent list, the 8-tab limit.
pub fn open_dialog<'a>(app: &'a App, path: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let full = app.tabs.len() >= MAX_TABS;
    let p = std::path::PathBuf::from(path.trim());
    let typed_ok = !path.trim().is_empty() && p.is_dir();
    let already = app.tabs.iter().any(|x| x.path == p);

    let mut body = column![].spacing(SP_4);
    if full {
        body = body.push(callout(
            &t,
            CalloutKind::Warn,
            "⚠",
            label(
                format!("{MAX_TABS} of {MAX_TABS} tabs are open (the limit). Close a tab first."),
                TS_SM,
                t.text,
            ),
        ));
    }
    body = body.push(
        column![
            bold("Folder", TS_SM, t.text),
            row![
                undo_input(
                    UndoKey::new("tabs.path", ""),
                    "D:\\Projects\\my-project",
                    path,
                    Message::OpenFolderPath
                )
                .on_submit(Message::OpenFolderGo(p.clone()))
                .font(MONO)
                .size(TS_MD)
                .padding(Padding::from([6.0, SP_3]))
                .style(move |_, s| input_style(
                    &t,
                    s,
                    !path.trim().is_empty() && !typed_ok
                )),
                btn(&t, "Browse…", Btn::Default, Some(Message::OpenFolderBrowse)),
            ]
            .spacing(SP_2),
            row![
                label("The folder gets its own floor in ", TS_SM, t.text_faint),
                mono(".agentmonitor\\", TS_SM, t.text_faint),
                label(" and its own orchestrator.", TS_SM, t.text_faint),
            ],
        ]
        .spacing(6),
    );
    let mut recent = column![].spacing(0);
    for r in &app.recent {
        let open_tab = app.tabs.iter().find(|x| x.path == r.path);
        let action: Element<'_, Message> = if let Some(tab) = open_tab {
            let moved = app.is_tab_moved(tab.key);
            row![
                tag(
                    if moved {
                        "in own window"
                    } else {
                        "already open"
                    },
                    if moved { t.accent } else { t.text_muted }
                ),
                btn_sm(
                    &t,
                    if moved { "Focus window" } else { "Go to tab" },
                    Btn::Default,
                    Some(Message::OpenFolderGo(r.path.clone()))
                )
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center)
            .into()
        } else {
            btn_sm(
                &t,
                "Open",
                Btn::Default,
                (!full && r.exists).then(|| Message::OpenFolderGo(r.path.clone())),
            )
        };
        recent = recent.push(
            container(
                row![
                    label(r.name.clone(), TS_SM, t.text),
                    mono(
                        ellipsize(&r.path.display().to_string(), 40),
                        TS_XS,
                        t.text_faint
                    ),
                    grow(),
                    action,
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            )
            .height(Length::Fixed(34.0))
            .align_y(Alignment::Center),
        );
    }
    body = body.push(
        column![
            label("RECENT", TS_XS, t.text_faint).font(UI_BOLD),
            scrollable(recent).height(Length::Fixed(150.0)),
        ]
        .spacing(SP_1),
    );
    let go_label = if already { "Go to tab" } else { "Open" };
    let foot = row![
        label(
            "A folder that is already open is brought to the front, never opened twice.",
            TS_XS,
            t.text_faint
        ),
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
        btn(
            &t,
            go_label,
            Btn::Primary,
            (typed_ok && (already || !full)).then(|| Message::OpenFolderGo(p.clone())),
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    dialog_frame(&t, "Open a folder in a new tab", body.into(), foot.into())
}

/// Confirmation before closing a tab whose agents are running.
pub fn close_dialog(app: &App, key: TabKey) -> Element<'_, Message> {
    let t = app.t;
    let Some(i) = app.tabs.iter().position(|x| x.key == key) else {
        return label("Tab not found.", TS_SM, t.text_faint).into();
    };
    let tab = &app.tabs[i];
    let n = app.tab_snapshot(i).map_or(0, |f| {
        f.agents
            .iter()
            .filter(|a| a.state == AgentState::Active)
            .count()
    });
    let body = column![
        label(
            format!(
                "{n} agent{} active on this floor. Closing the tab stops their processes.",
                if n == 1 { " is" } else { "s are" }
            ),
            TS_MD,
            t.text
        ),
        label(
            "• Sessions stay resumable. Reopening the tab starts them again.",
            TS_SM,
            t.text_muted
        ),
        label(
            "• Queued items stay in each agent's queue.",
            TS_SM,
            t.text_muted
        ),
        label("• Other tabs keep running.", TS_SM, t.text_muted),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
        btn(
            &t,
            "Stop agents and close",
            Btn::Danger,
            Some(Message::CloseTabConfirmed(key))
        ),
    ]
    .spacing(SP_2);
    dialog_frame(
        &t,
        &format!("Close {}?", tab.name),
        body.into(),
        foot.into(),
    )
}

/// Confirmation when closing the main window while folders are open in other windows (D9, G8).
pub fn quit_with_moved_dialog(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let moved_tabs: Vec<(usize, &crate::app::Tab)> = app
        .tabs
        .iter()
        .enumerate()
        .filter(|(_, tab)| app.is_tab_moved(tab.key))
        .collect();
    let n = moved_tabs.len();
    let lead_copy = if n == 1 {
        "Quit Agent Monitor? 1 folder is open in another window. Its agents stop, and the folder comes back as a tab next time.".to_string()
    } else {
        format!(
            "Quit Agent Monitor? {n} folders are open in other windows. Their agents stop, and the folders come back as tabs next time."
        )
    };

    let mut list_col =
        column![label("OPEN IN OTHER WINDOWS", TS_XS, t.text_faint).font(UI_BOLD)].spacing(SP_1);
    for (i, tab) in moved_tabs {
        let status = if !tab.ready {
            label("starting…", TS_XS, t.text_faint).into()
        } else if tab.is_working() {
            pill("● working".into(), t.state_active, t.state_active_weak)
        } else {
            faint_pill("idle".into(), t.state_idle, t.state_idle_weak)
        };
        let active_n = app.tab_snapshot(i).map_or(0, |f| {
            f.agents
                .iter()
                .filter(|a| a.state == AgentState::Active)
                .count()
        });
        let active_label = if active_n == 1 {
            "1 agent active".to_string()
        } else {
            format!("{active_n} agents active")
        };
        list_col = list_col.push(
            row![
                bold(tab.name.clone(), TS_SM, t.text),
                status,
                grow(),
                label(active_label, TS_XS, t.text_faint),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        );
    }

    let list_box = container(list_col)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_app, t.border, R_MD));

    let body = column![
        label(lead_copy, TS_MD, t.text).wrapping(iced::widget::text::Wrapping::Word),
        list_box,
    ]
    .spacing(SP_3);

    let foot = row![
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
        btn(&t, "Quit", Btn::Danger, Some(Message::QuitConfirmed)),
    ]
    .spacing(SP_2);

    dialog_frame(&t, "Quit Agent Monitor?", body.into(), foot.into())
}

pub(crate) fn dialog_frame<'a>(
    t: &Tokens,
    title: &str,
    body: Element<'a, Message>,
    foot: Element<'a, Message>,
) -> Element<'a, Message> {
    let t = *t;
    let head = container(
        row![
            bold(title.to_string(), TS_LG, t.text),
            grow(),
            btn_sm(&t, "✕", Btn::Ghost, Some(Message::CloseModal)),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_4, SP_6]));
    container(column![
        head,
        hline(&t),
        container(body).padding(SP_6),
        hline(&t),
        container(foot).padding(Padding::from([SP_3, SP_6])),
    ])
    .width(Length::Fixed(W_DIALOG))
    .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
    .into()
}

/// Same visual frame as [`dialog_frame`], with a bounded outer height and a `Fill` scrollable
/// body so header and footer stay pinned and visible while only the body scrolls.
pub(crate) fn scrollable_dialog_frame<'a>(
    t: &Tokens,
    title: &str,
    body: Element<'a, Message>,
    foot: Element<'a, Message>,
    height: f32,
) -> Element<'a, Message> {
    let t = *t;
    let head = container(
        row![
            bold(title.to_string(), TS_LG, t.text),
            grow(),
            btn_sm(&t, "✕", Btn::Ghost, Some(Message::CloseModal)),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_4, SP_6]));
    container(
        column![
            head,
            hline(&t),
            scrollable(container(body).padding(SP_6).width(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill),
            hline(&t),
            container(foot).padding(Padding::from([SP_3, SP_6])),
        ]
        .height(Length::Fill),
    )
    .width(Length::Fixed(W_DIALOG))
    .height(Length::Fixed(height))
    .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, Tab};
    use crate::fake::FakeBackend;

    #[test]
    fn combine_notifications_merges_categories_severity_and_99_cap() {
        assert_eq!(
            combine_notifications(TabStats {
                running: 3,
                ask: 0,
                failed: 0,
                unread: 0
            }),
            None
        );

        let accent = combine_notifications(TabStats {
            running: 2,
            ask: 1,
            failed: 0,
            unread: 3,
        })
        .unwrap();
        assert_eq!(accent.total, 4);
        assert_eq!(accent.severity, NotifySeverity::Accent);
        assert_eq!(accent.badge_text, "4");
        assert_eq!(accent.tooltip, "1 question · 3 unread");

        let danger = combine_notifications(TabStats {
            running: 2,
            ask: 2,
            failed: 1,
            unread: 3,
        })
        .unwrap();
        assert_eq!(danger.total, 6);
        assert_eq!(danger.severity, NotifySeverity::Danger);
        assert_eq!(danger.badge_text, "! 6");
        assert_eq!(danger.tooltip, "1 failed · 2 questions · 3 unread");

        let capped = combine_notifications(TabStats {
            running: 1,
            ask: 50,
            failed: 2,
            unread: 60,
        })
        .unwrap();
        assert_eq!(capped.total, 112);
        assert_eq!(capped.badge_text, "! 99+");
    }

    #[test]
    fn tab_title_budget_shrinks_when_notified_or_starting() {
        assert_eq!(tab_title_max_chars(false, true), 12);
        assert_eq!(tab_title_max_chars(true, true), 8);
        assert_eq!(tab_title_max_chars(false, false), 8);
    }

    #[test]
    fn tab_bar_and_overflow_render_long_names_and_nonblocking_failures_without_panic() {
        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        app.window_w = 500.0;
        let long_name = "very-long-workspace-folder-name-that-exceeds-forty-characters";
        let mut t1 = Tab::new(1, std::path::PathBuf::from(long_name));
        t1.id = Some(1);
        t1.ready = true;
        let mut t2 = Tab::new(
            2,
            std::path::PathBuf::from("second-very-long-project-folder"),
        );
        t2.id = Some(2);
        t2.ready = true;
        let mut snap = FloorSnapshot {
            folder_name: long_name.into(),
            folder_path: std::path::PathBuf::from(long_name),
            ticket_prefix: "APP".into(),
            agents: vec![],
            messages: vec![],
            temps: TempSettings {
                allowed: true,
                cap: 3,
            },
            held: vec![],
            finished: vec![],
            tokens_today: 0,
            queues: std::collections::HashMap::new(),
            board: BoardData::default(),
            plan: PlanData::default(),
            guard: GuardData::default(),
            chat_unread: (4, 0),
            chat_confirm: false,
            workflow: Default::default(),
            prds: Default::default(),
            auto_sleep_minutes: 30,
            sleep_background_tabs_on_start: true,
        };
        snap.agents.push(AgentInfo {
            id: "api-dev".into(),
            name: "api-dev".into(),
            role: "dev".into(),
            goal: String::new(),
            kind: AgentKind::Agent,
            provider: Provider::ClaudeCode,
            model: "sonnet-5.5".into(),
            cwd: ".".into(),
            permission: PermissionMode::Ask,
            skip_override: None,
            skip_effective: true,
            skip_launched: Some(true),
            assist: false,
            state: AgentState::Idle,
            state_age_min: Some(0),
            last_tool: None,
            tokens: Some(0),
            cost_usd: Some(0.0),
            context_pct: Some(0),
            branch: None,
            objective: None,
            from: None,
            inbox_waiting: 0,
            queue: QueueSummary {
                waiting: 2,
                failed: 1,
                pause: QueuePause::Running,
            },
            health: Health::Ok,
            session_missing: false,
            cancelling: false,
            stopping: false,
            stop_reason: None,
            sleep_at: None,
            wake_failed: None,
            handed_off_to: None,
            handed_off_at: None,
            handed_off_from: None,
        });
        snap.board.asks.push(AskItem {
            card: "APP-1".into(),
            card_title: "t".into(),
            card_status: CardStatus::Blocked,
            index: 0,
            agent: "api-dev".into(),
            q: "q?".into(),
            options: vec![],
            recommended: None,
            multi: false,
            asked_at: None,
            answer: None,
            answered_at: None,
            chosen: vec![],
            delivery: None,
            proof: None,
            chat: false,
            post: None,
        });
        t2.snap = Some(snap.clone());
        app.tabs = vec![t1, t2];
        app.active = 0;
        app.floor = Some(snap);

        let s = stats(&app, 0);
        assert_eq!(s.failed, 1);
        assert_eq!(s.ask, 1);
        assert_eq!(s.unread, 4);
        let combined = combine_notifications(s).unwrap();
        assert_eq!(combined.badge_text, "! 6");
        assert_eq!(combined.tooltip, "1 failed · 1 question · 4 unread");

        let _ = bar(&app);
        let _ = menu_layer(&app, TabMenu::More);
    }

    #[test]
    fn scrollable_tab_bar_handles_20_tabs_and_temp_cap_reaches_15() {
        assert_eq!(MAX_TABS, 20);
        assert_eq!(MAX_TEMPS_CAP, 15);

        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        app.window_w = 1200.0;
        app.tabs = (0..MAX_TABS)
            .map(|i| {
                let mut t = Tab::new(
                    (i + 1) as TabKey,
                    std::path::PathBuf::from(format!("proj-{i}")),
                );
                t.id = Some((i + 1) as FloorId);
                t.ready = true;
                t
            })
            .collect();
        app.active = 19;

        assert!(tabs_overflow(&app));
        assert!((strip_width(&app) - max_strip_width(&app)).abs() < 0.01);
        let _ = bar(&app);
        let _ = menu_layer(&app, TabMenu::More);
        let _ = menu_layer(&app, TabMenu::Add);

        // Verify CapStep allows raising temp cap up to 15 and clamps there.
        use crate::bridge::Backend;
        let mut fake = FakeBackend::new();
        let dir = std::env::temp_dir();
        let fid = fake.open_floor(dir.clone()).unwrap();
        let (mut app2, _) = App::new(Box::new(fake));
        let mut t0 = Tab::new(1, dir);
        t0.id = Some(fid);
        t0.ready = true;
        app2.tabs = vec![t0];
        app2.active = 0;
        let _ = app2.update(Message::Tick);
        if let Some(f) = app2.floor.as_mut() {
            f.temps.allowed = true;
            f.temps.cap = 14;
        }
        let _ = app2.update(Message::CapStep(1));
        let _ = app2.update(Message::Tick);
        assert_eq!(app2.floor.as_ref().unwrap().temps.cap, 15);
        let _ = app2.update(Message::CapStep(1));
        let _ = app2.update(Message::Tick);
        assert_eq!(app2.floor.as_ref().unwrap().temps.cap, 15);
    }

    fn mk_agent(id: &str, kind: AgentKind, state: AgentState, assist: bool) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: id.into(),
            role: "dev".into(),
            goal: String::new(),
            kind,
            provider: Provider::ClaudeCode,
            model: "sonnet-5.5".into(),
            cwd: ".".into(),
            permission: PermissionMode::Ask,
            skip_override: None,
            skip_effective: true,
            skip_launched: Some(true),
            assist,
            state,
            state_age_min: Some(0),
            last_tool: None,
            tokens: Some(0),
            cost_usd: Some(0.0),
            context_pct: Some(0),
            branch: None,
            objective: None,
            from: None,
            inbox_waiting: 0,
            queue: QueueSummary::default(),
            health: Health::Ok,
            session_missing: false,
            cancelling: false,
            stopping: false,
            stop_reason: None,
            sleep_at: None,
            wake_failed: None,
            handed_off_to: None,
            handed_off_at: None,
            handed_off_from: None,
        }
    }

    fn mk_floor(name: &str, agents: Vec<AgentInfo>) -> FloorSnapshot {
        FloorSnapshot {
            folder_name: name.into(),
            folder_path: std::path::PathBuf::from(name),
            ticket_prefix: "APP".into(),
            agents,
            messages: vec![],
            temps: TempSettings {
                allowed: true,
                cap: 3,
            },
            held: vec![],
            finished: vec![],
            tokens_today: 0,
            queues: std::collections::HashMap::new(),
            board: BoardData::default(),
            plan: PlanData::default(),
            guard: GuardData::default(),
            chat_unread: (0, 0),
            chat_confirm: false,
            workflow: Default::default(),
            prds: Default::default(),
            auto_sleep_minutes: 30,
            sleep_background_tabs_on_start: true,
        }
    }

    #[test]
    fn m23_6_floor_is_working_includes_temps_and_assistant_and_ignores_archived_or_idle() {
        assert_eq!(TAB_W, 214.0);
        assert!(!floor_is_working(&mk_floor("empty", vec![])));
        assert!(!floor_is_working(&mk_floor(
            "all-idle",
            vec![
                mk_agent("lead", AgentKind::Lead, AgentState::Idle, false),
                mk_agent("dev", AgentKind::Agent, AgentState::Paused, false),
                mk_agent("old", AgentKind::Temp, AgentState::Archived, false),
            ]
        )));
        assert!(floor_is_working(&mk_floor(
            "lead-active",
            vec![mk_agent("lead", AgentKind::Lead, AgentState::Active, false)]
        )));
        assert!(floor_is_working(&mk_floor(
            "temp-active",
            vec![
                mk_agent("lead", AgentKind::Lead, AgentState::Idle, false),
                mk_agent("temp-1", AgentKind::Temp, AgentState::Active, false),
            ]
        )));
        assert!(floor_is_working(&mk_floor(
            "assist-active",
            vec![
                mk_agent("lead", AgentKind::Lead, AgentState::Idle, false),
                mk_agent("assist", AgentKind::Temp, AgentState::Active, true),
            ]
        )));
    }

    #[test]
    fn m23_6_tab_hold_keeps_working_for_3s_and_expires_cleanly() {
        use std::time::{Duration, Instant};

        let mut tab = Tab::new(1, std::path::PathBuf::from("proj"));
        let t0 = Instant::now();
        assert!(!tab.is_working_at(t0));

        tab.observe_working(true, t0);
        assert!(tab.working_now);
        assert!(tab.is_working_at(t0));

        let t1 = t0 + Duration::from_secs(5);
        tab.observe_working(false, t1);
        assert!(!tab.working_now);
        assert!(tab.working_hold_until.is_some());
        assert!(tab.is_working_at(t1 + Duration::from_millis(2900)));
        assert!(!tab.is_working_at(t1 + Duration::from_secs(3)));

        tab.expire_working_hold(t1 + Duration::from_millis(2900));
        assert!(tab.working_hold_until.is_some());
        tab.expire_working_hold(t1 + Duration::from_secs(3));
        assert!(tab.working_hold_until.is_none());

        // New turn during hold clears hold and resumes working immediately.
        tab.observe_working(true, t1);
        tab.observe_working(false, t1 + Duration::from_secs(1));
        assert!(tab.is_working_at(t1 + Duration::from_secs(2)));
        tab.observe_working(true, t1 + Duration::from_secs(2));
        assert!(tab.working_now);
        assert!(tab.working_hold_until.is_none());
    }

    #[test]
    fn m23_6_background_tab_updates_live_and_idle_or_paused_not_marked_failed() {
        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        let mut t0 = Tab::new(1, std::path::PathBuf::from("front"));
        t0.id = Some(10);
        t0.ready = true;
        let mut t1 = Tab::new(2, std::path::PathBuf::from("bg"));
        t1.id = Some(20);
        t1.ready = true;
        app.tabs = vec![t0, t1];
        app.active = 0;

        // Background tab receives a working snapshot without becoming active.
        let bg_work = mk_floor(
            "bg",
            vec![
                mk_agent("lead", AgentKind::Lead, AgentState::Idle, false),
                mk_agent("temp-1", AgentKind::Temp, AgentState::Active, false),
            ],
        );
        app.apply_floor(20, bg_work);
        assert_eq!(app.active, 0);
        assert!(app.tabs[1].working_now);
        assert!(app.tabs[1].is_working());
        assert_eq!(stats(&app, 1).running, 1);
        assert_eq!(stats(&app, 1).failed, 0);
        assert!(tab_status_summary(&app, 1).contains("Working · 1 of 2 agents in a turn (temp-1)"));

        // Paused / idle agents never count as failed.
        let paused_snap = mk_floor(
            "bg",
            vec![
                mk_agent("lead", AgentKind::Lead, AgentState::Paused, false),
                mk_agent("dev", AgentKind::Agent, AgentState::Idle, false),
            ],
        );
        app.apply_floor(20, paused_snap);
        assert!(!app.tabs[1].working_now);
        assert_eq!(stats(&app, 1).running, 0);
        assert_eq!(stats(&app, 1).failed, 0);
        let _ = bar(&app);
        let _ = menu_layer(&app, TabMenu::More);
    }

    #[test]
    fn m23b_tab_failure_count_ignores_intentional_stops_and_counts_real_failures() {
        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        let mut t0 = Tab::new(1, std::path::PathBuf::from("proj"));
        t0.id = Some(10);
        t0.ready = true;
        app.tabs = vec![t0];
        app.active = 0;

        let mk_stopped = |id: &str, reason: StopReason, health: Health| -> AgentInfo {
            let mut a = mk_agent(id, AgentKind::Agent, AgentState::Idle, false);
            a.stop_reason = Some(reason);
            a.health = health;
            a
        };

        // Intentional stop reasons (including LimitRefused with Health::LimitReached) never
        // count as tab failures, nor does a clean Exited agent with Health::Ok.
        let intentional_snap = mk_floor(
            "proj",
            vec![
                mk_stopped("sleep-1", StopReason::Sleeping, Health::Ok),
                mk_stopped("handoff-1", StopReason::HandedOff, Health::Ok),
                mk_stopped("bg-1", StopReason::BackgroundDeferred, Health::Ok),
                mk_stopped("brk-1", StopReason::BreakerStop, Health::Ok),
                mk_stopped("lim-1", StopReason::LimitRefused, Health::LimitReached),
                mk_stopped("exit-1", StopReason::Exited, Health::Ok),
            ],
        );
        app.apply_floor(10, intentional_snap);
        let s = stats(&app, 0);
        assert_eq!(s.failed, 0);
        assert_eq!(combine_notifications(s), None);

        // Genuine failures: NotLoggedIn, StartFailed (even if health == Ok), and real start errors
        // without an intentional stop reason.
        let failure_snap = mk_floor(
            "proj",
            vec![
                mk_stopped("sleep-1", StopReason::Sleeping, Health::Ok),
                mk_stopped("nli-1", StopReason::NotLoggedIn, Health::NotLoggedIn),
                mk_stopped("start-fail-1", StopReason::StartFailed, Health::Ok),
                mk_stopped("brief-1", StopReason::Exited, Health::BriefUnconfirmed),
            ],
        );
        app.apply_floor(10, failure_snap);
        let s2 = stats(&app, 0);
        assert_eq!(s2.failed, 3);
        let badge = combine_notifications(s2).expect("failure badge");
        assert_eq!(badge.severity, NotifySeverity::Danger);
        assert_eq!(badge.badge_text, "! 3");
        assert_eq!(badge.tooltip, "3 failed");
    }
}
