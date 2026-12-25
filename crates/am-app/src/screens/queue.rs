//! S4 Agent detail, Queue tab (mockup: design/agent-detail.html, `#queue`).
//! Ordered list of what will be typed into the agent when it is idle: position, source, preview,
//! age, state; add a prompt, edit your own, cancel any, move, pause and resume, retry a failure.

use iced::widget::{button, column, container, row, scrollable, tooltip};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message, QueueOp};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

const W_POS: Length = Length::Fixed(36.0);
const W_SRC: Length = Length::Fixed(170.0);
const W_AGE: Length = Length::Fixed(64.0);
const W_STATE: Length = Length::Fixed(190.0);
const W_ACT: Length = Length::Fixed(356.0);

fn source_cell<'a>(
    t: &Tokens,
    prds: Option<&crate::prd::PrdSummaryList>,
    it: &QueueItem,
) -> Element<'a, Message> {
    let mut r = row![].spacing(SP_1).align_y(Alignment::Center);
    if let Some(origin) = &it.bot {
        return column![
            tag(origin.platform.label(), t.accent),
            mono(origin.sender_id.clone(), TS_XS, t.text)
        ]
        .spacing(1)
        .into();
    }
    match it.source {
        QueueSource::User => {
            r = r.push(tag("you", t.accent));
            if it.steer {
                r = r.push(tag("steer", t.steer));
            }
            if let Some(pid) = &it.prd_id {
                let status = prds.and_then(|list| list.find(pid)).map(|p| p.status);
                r = r.push(super::prd::prd_key_chip(t, pid, status));
            }
        }
        QueueSource::Agent => {
            r = r.push(tag(it.who.clone(), t.kind_lead));
            for a in &it.acts {
                r = r.push(act_badge(t, *a));
            }
        }
        QueueSource::App => {
            r = r
                .push(tag("app", t.text_muted))
                .push(label(it.kind.label(), TS_XS, t.text_faint));
        }
        QueueSource::Automation => {
            r = r.push(tag("automation", t.warn)).push(label(
                ellipsize(&it.who, 14),
                TS_XS,
                t.text_faint,
            ));
        }
    }
    r.into()
}

/// Up to two small chips, then "+N" (plan 3.10, Queue tab).
fn mini_chips<'a>(t: &Tokens, atts: &[AttachDraft]) -> Element<'a, Message> {
    let t = *t;
    let mut r = row![].spacing(4).align_y(Alignment::Center);
    for a in atts.iter().take(2) {
        let kind = match a.kind {
            AttKind::Image => "IMG",
            AttKind::File => "FILE",
            AttKind::Audio => "WAV",
            AttKind::Folder => "DIR",
        };
        r = r.push(
            container(
                row![
                    label(kind, 8.0, t.text_faint),
                    label(ellipsize(&a.name, 18), TS_XS, t.text_muted),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([0.0, 5.0]))
            .style(move |_| boxed(t.bg_surface, t.border_strong, R_SM)),
        );
    }
    if atts.len() > 2 {
        r = r.push(label(format!("+{}", atts.len() - 2), TS_XS, t.text_faint));
    }
    r.into()
}

/// (text, colour) of the state cell. `is_next` marks the next queued item to deliver when idle.
fn state_cell(t: &Tokens, it: &QueueItem, is_next: bool, pause: QueuePause) -> (String, Color) {
    match it.state {
        QueueState::Failed => ("failed · not submitted".into(), t.danger),
        QueueState::Delivering => ("delivering…".into(), t.accent),
        QueueState::Delivered => (
            format!(
                "delivered · {}",
                it.confirmed_by
                    .clone()
                    .unwrap_or_else(|| "unconfirmed".into())
            ),
            t.ok,
        ),
        QueueState::Cancelled => ("cancelled".into(), t.text_faint),
        QueueState::Queued if pause.is_paused() => ("queued · queue paused".into(), t.warn),
        QueueState::Queued if is_next => ("next · when idle".into(), t.text),
        QueueState::Queued => ("queued".into(), t.text_muted),
    }
}

pub fn view<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    let empty = QueueView::default();
    let q = app
        .floor
        .as_ref()
        .and_then(|f| f.queues.get(&a.id))
        .unwrap_or(&empty);
    let prds = app.floor.as_ref().map(|f| &f.prds);
    let paused = q.pause.is_paused();
    let waiting = q.items.len();
    let id = a.id.clone();

    // ---- head
    let (status, status_color) = match q.pause {
        QueuePause::AfterFailure => ("Paused after a failed delivery".to_string(), t.danger),
        QueuePause::AfterCancel => (
            "Paused after cancel · Send, Steer, or Resume to continue".to_string(),
            t.warn,
        ),
        QueuePause::ByUser => (
            "Paused by you · items keep arriving, nothing is typed".to_string(),
            t.warn,
        ),
        QueuePause::Running if a.state == AgentState::Active => (
            format!(
                "Running · {} is busy, the next item goes in when it is idle",
                a.name
            ),
            t.accent,
        ),
        QueuePause::Running => (format!("Running · {} is idle", a.name), t.text_muted),
    };
    let cont_toggle = tooltip(
        row![
            switch(
                &t,
                app.queue_continue_on_failure,
                Message::QueueContinueOnFailure
            ),
            label("Continue on failure", TS_SM, t.text_muted),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center),
        label(
            "App-wide setting (app.json): failed items stay marked Failed with Retry while subsequent queued items keep delivering.",
            TS_XS,
            t.text,
        ),
        tooltip::Position::Bottom,
    )
    .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
    .padding(SP_1);
    let head = row![
        column![
            row![
                section_title(&t, "Queue"),
                label(format!("{waiting} waiting"), TS_SM, t.text_muted)
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
            label(status, TS_SM, status_color),
        ]
        .spacing(2),
        grow(),
        cont_toggle,
        btn(
            &t,
            if paused {
                "▶ Resume queue"
            } else {
                "⏸ Pause queue"
            },
            if paused { Btn::Primary } else { Btn::Default },
            (!a.is_archived() || paused).then(|| Message::QueuePauseToggle(id.clone())),
        ),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);

    let mut body = column![head].spacing(SP_3);

    let failed_count = q
        .items
        .iter()
        .filter(|i| i.state == QueueState::Failed)
        .count();
    if failed_count > 0 {
        let (title, msg_txt) = if q.pause == QueuePause::AfterFailure {
            let why = q
                .failed()
                .and_then(|f| f.error.clone())
                .unwrap_or_else(|| "unknown reason".into());
            (
                "An item was not submitted.".to_string(),
                format!(
                    "{why}. The queue paused so nothing else is typed on top. Retry, edit or cancel it, then resume."
                ),
            )
        } else {
            (
                format!(
                    "{failed_count} item{} failed delivery.",
                    if failed_count == 1 { "" } else { "s" }
                ),
                "Non-blocking mode is on, so subsequent queued items continue delivering. Use Retry, Copy, or Cancel on each failed item.".to_string(),
            )
        };
        body = body.push(callout(
            &t,
            CalloutKind::Danger,
            "!",
            column![bold(title, TS_SM, t.text), label(msg_txt, TS_SM, t.text)].spacing(2),
        ));
    }

    // ---- now
    if let Some(n) = &q.now {
        let how = n
            .confirmed_by
            .clone()
            .unwrap_or_else(|| "unconfirmed".into());
        body = body.push(
            container(
                row![
                    container(label("NOW", TS_XS, t.text_faint)).width(Length::Fixed(40.0)),
                    source_cell(&t, prds, n),
                    label(ellipsize(&n.text, 90), TS_SM, t.text_muted),
                    grow(),
                    label(
                        format!(
                            "delivered · confirmed by {how} · turn running {}",
                            q.now_turn
                        ),
                        TS_XS,
                        t.ok
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([SP_2, SP_3]))
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_raised, t.border, R_MD)),
        );
    }

    // ---- table
    let th = |s: &'static str| label(s, TS_XS, t.text_faint).font(UI_BOLD);
    let header = row![
        container(th("#")).width(W_POS),
        container(th("SOURCE")).width(W_SRC),
        container(th("PREVIEW")).width(Length::Fill),
        container(th("AGE")).width(W_AGE),
        container(th("STATE")).width(W_STATE),
        container(th("")).width(W_ACT),
    ]
    .spacing(SP_2)
    .padding(Padding::from([0.0, SP_3]))
    .height(Length::Fixed(28.0))
    .align_y(Alignment::Center);

    let mut rows = column![];
    if q.items.is_empty() {
        rows = rows.push(
            container(label(
                format!(
                    "Queue is empty. Prompts and messages for {} wait here until it is idle.",
                    a.name
                ),
                TS_SM,
                t.text_faint,
            ))
            .width(Length::Fill)
            .height(Length::Fixed(80.0))
            .center_x(Length::Fill)
            .center_y(Length::Fixed(80.0)),
        );
    }
    let copy_btn = |item_id: &str, enabled: bool| {
        let copied = app
            .queue_ui
            .copied
            .as_ref()
            .is_some_and(|(cid, at)| cid == item_id && app.ticks.saturating_sub(*at) <= 30);
        btn_sm(
            &t,
            if copied { "Copied" } else { "Copy" },
            if copied { Btn::Selected } else { Btn::Ghost },
            enabled.then(|| Message::QueueCopy {
                agent: a.id.clone(),
                item: item_id.to_owned(),
            }),
        )
    };
    let next_queued_idx = (!paused && (app.queue_continue_on_failure || q.failed().is_none()))
        .then(|| q.items.iter().position(|i| i.state == QueueState::Queued))
        .flatten();
    let last = q.items.len().saturating_sub(1);
    for (idx, it) in q.items.iter().enumerate() {
        let editing_this = app
            .queue_ui
            .editing
            .as_ref()
            .filter(|(ag, item, _)| *ag == a.id && *item == it.id);
        let (st_text, st_color) = state_cell(&t, it, next_queued_idx == Some(idx), q.pause);
        let failed = it.state == QueueState::Failed;
        let line = t.border;
        let mut cells = row![
            container(label((idx + 1).to_string(), TS_SM, t.text_faint)).width(W_POS),
            container(source_cell(&t, prds, it)).width(W_SRC),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center);

        if let Some((_, _, content)) = editing_this {
            let mut keep = row![].spacing(4).align_y(Alignment::Center);
            for (i, c) in app.queue_ui.edit_draft.chips.iter().enumerate() {
                let a = &c.att;
                let tint = if c.bad.is_some() {
                    t.danger
                } else {
                    t.text_muted
                };
                let name = match &c.bad {
                    Some(why) => format!("{} ({why}) ✕", ellipsize(&a.name, 18)),
                    None => format!("{} ✕", ellipsize(&a.name, 18)),
                };
                keep = keep.push(
                    button(label(name, TS_XS, tint))
                        .padding(Padding::from([1.0, 6.0]))
                        .style(move |_, s| button_style(&t, Btn::Default, s))
                        .on_press(Message::QueueEditRemoveAtt(i)),
                );
            }
            keep = keep
                .push(btn_sm(
                    &t,
                    "＋ File or image",
                    Btn::Default,
                    Some(Message::QueueEditPickFiles),
                ))
                .push(btn_sm(
                    &t,
                    "＋ Folder",
                    Btn::Default,
                    Some(Message::QueueEditPickFolder),
                ));
            cells = cells
                .push(
                    container(
                        column![
                            undo_editor(
                                UndoKey::new("queue.edit", app.undo_scope(&it.id)),
                                content,
                                Message::QueueEditAction,
                            )
                            .size(TS_SM)
                            .height(Length::Fixed(64.0))
                            .padding(Padding::from([SP_1, SP_2]))
                            .style(move |_, s| editor_style(&t, s, false)),
                            keep,
                        ]
                        .spacing(4),
                    )
                    .width(Length::Fill),
                )
                .push(
                    container(
                        row![
                            btn_sm(&t, "Cancel", Btn::Default, Some(Message::QueueEditCancel)),
                            btn_sm(
                                &t,
                                "Save",
                                Btn::Primary,
                                (!app.queue_ui.edit_draft.has_bad())
                                    .then_some(Message::QueueEditSave)
                            ),
                        ]
                        .spacing(SP_1),
                    )
                    .width(Length::Fixed(W_AGE_STATE_ACT)),
                );
        } else {
            let mut preview = column![label(ellipsize(&it.text, 110), TS_SM, t.text)].spacing(2);
            if !it.attachments.is_empty() {
                preview = preview.push(mini_chips(&t, &it.attachments));
            }
            if let Some(e) = &it.error {
                // A held item is still queued: it says why it waits, without the failed look.
                if failed {
                    preview = preview.push(label(format!("Reason: {e}"), TS_XS, t.danger));
                } else if it.state == QueueState::Queued {
                    preview = preview.push(label(e.clone(), TS_XS, t.warn));
                }
            }
            let mut acts = row![].spacing(SP_1).align_y(Alignment::Center);
            if failed {
                acts = acts.push(btn_sm(
                    &t,
                    "Retry",
                    Btn::Primary,
                    Some(Message::QueueItemOp {
                        agent: a.id.clone(),
                        item: it.id.clone(),
                        op: QueueOp::Retry,
                    }),
                ));
            }
            let can_move = it.state != QueueState::Delivering;
            let mv = |glyph: &'static str, op: QueueOp, on: bool| {
                btn_sm(
                    &t,
                    glyph,
                    Btn::Ghost,
                    (can_move && on).then(|| Message::QueueItemOp {
                        agent: a.id.clone(),
                        item: it.id.clone(),
                        op,
                    }),
                )
            };
            acts = acts
                .push(copy_btn(&it.id, !it.copy_text().is_empty()))
                .push(mv("⤒", QueueOp::Move(MoveTo::Top), idx > 0))
                .push(mv("▲", QueueOp::Move(MoveTo::Up), idx > 0))
                .push(mv("▼", QueueOp::Move(MoveTo::Down), idx < last))
                .push(btn_sm(
                    &t,
                    "Edit",
                    Btn::Default,
                    it.editable().then(|| Message::QueueEditStart {
                        agent: a.id.clone(),
                        item: it.id.clone(),
                    }),
                ))
                .push(btn_sm(
                    &t,
                    "Cancel",
                    Btn::Danger,
                    it.cancellable().then(|| Message::QueueItemOp {
                        agent: a.id.clone(),
                        item: it.id.clone(),
                        op: QueueOp::Cancel,
                    }),
                ));
            cells = cells
                .push(container(preview).width(Length::Fill))
                .push(container(label(fmt_age(it.age_secs), TS_SM, t.text_faint)).width(W_AGE))
                .push(container(label(st_text, TS_SM, st_color)).width(W_STATE))
                .push(container(acts).width(W_ACT));
        }
        let bg = if failed {
            t.danger_weak
        } else {
            Color::TRANSPARENT
        };
        rows = rows.push(column![
            container(cells)
                .padding(Padding::from([SP_2, SP_3]))
                .width(Length::Fill)
                .style(move |_| fill(bg)),
            container(iced::widget::Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| fill(line)),
        ]);
    }

    // ---- history
    let mut history = column![row![btn_sm(
        &t,
        format!(
            "{} History · last 20 (delivered and cancelled)",
            if app.queue_ui.history_open {
                "▾"
            } else {
                "▸"
            }
        ),
        Btn::Ghost,
        Some(Message::QueueHistory),
    ),]];
    if app.queue_ui.history_open {
        if q.history.is_empty() {
            history = history.push(label("Nothing yet.", TS_XS, t.text_faint));
        }
        for h in &q.history {
            let (txt, col) = state_cell(&t, h, false, QueuePause::Running);
            let mark = if h.state == QueueState::Cancelled {
                "✕"
            } else {
                "✓"
            };
            history = history.push(
                row![
                    container(label(mark, TS_SM, t.text_faint)).width(W_POS),
                    container(source_cell(&t, prds, h)).width(W_SRC),
                    container(label(ellipsize(&h.text, 100), TS_SM, t.text_muted))
                        .width(Length::Fill),
                    container(label(fmt_age(h.age_secs), TS_SM, t.text_faint)).width(W_AGE),
                    container(label(txt, TS_SM, col)).width(W_STATE),
                    container(copy_btn(&h.id, !h.copy_text().is_empty())).width(W_ACT),
                ]
                .spacing(SP_2)
                .padding(Padding::from([SP_1, SP_3]))
                .align_y(Alignment::Center),
            );
        }
    }

    let list = scrollable(column![rows, history].spacing(SP_2))
        .height(Length::Fill)
        .width(Length::Fill);
    body = body.push(
        container(column![header, hline(&t), list])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| boxed(t.bg_surface, t.border, R_LG)),
    );

    // ---- the composer is the one place to write to an agent (plan 3.10)
    body = body.push(
        row![
            label(
                "To add a prompt, write it in the composer under the terminal. ",
                TS_XS,
                t.text_faint
            ),
            bold("Send", TS_XS, t.text_muted),
            label(" queues it here; ", TS_XS, t.text_faint),
            bold("Steer", TS_XS, t.steer),
            label(" delivers it now.", TS_XS, t.text_faint),
            grow(),
            label(
                format!("{waiting} / {QUEUE_CAP}"),
                TS_XS,
                if waiting as u32 >= QUEUE_CAP {
                    t.danger
                } else {
                    t.text_faint
                }
            ),
        ]
        .align_y(Alignment::Center),
    );

    container(body)
        .padding(Padding::from([SP_4, SP_6]))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Width of the age + state + actions columns together (edit mode spans them).
const W_AGE_STATE_ACT: f32 = 64.0 + 190.0 + 356.0 + 16.0;
