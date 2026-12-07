//! The Activity tab of the agent detail screen (milestone 12, M12-F02 and F03; mockups
//! `design/activity.html`, `activity-states.html`, CSS `m12.css`). State is
//! `activity::AgentActivity` (pure, tested there); actions are `app/update/activity.rs`.

use std::sync::OnceLock;

use iced::widget::{button, column, container, row, scrollable, stack, text_input, Space};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::activity::*;
use crate::app::{App, Message};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;

fn m(a: ActivityMsg) -> Message {
    Message::Activity(a)
}

fn empty_state_data() -> &'static AgentActivity {
    static EMPTY: OnceLock<AgentActivity> = OnceLock::new();
    EMPTY.get_or_init(AgentActivity::default)
}

pub fn view<'a>(app: &'a App, a: &'a AgentInfo) -> El<'a> {
    let t = app.t;
    let st = app
        .active_floor_id()
        .and_then(|f| app.activity_ui.get(&(f, a.id.clone())))
        .unwrap_or_else(|| empty_state_data());

    if !st.on && st.loaded {
        return container(empty_state(
            &t,
            "Activity log is off",
            "Nothing is written for any agent of this folder while it is off. Turning it on adds a gap entry to the timeline.",
            Some(("Turn the log on", m(ActivityMsg::SetOn(true)))),
        ))
        .center_x(Length::Fill)
        .padding(Padding::from([SP_8, 0.0]))
        .into();
    }
    if !st.loaded {
        return container(label(
            "Loading the activity of this agent…",
            TS_SM,
            t.text_faint,
        ))
        .center(Length::Fill)
        .into();
    }

    let mut col = column![head(app, st)].spacing(0);
    if st.partial {
        col = col.push(
            container(callout(
                &t,
                CalloutKind::Info,
                "ⓘ",
                label(
                    "Partial: this CLI reports no tool calls. Turns, messages, deliveries and guardrail events are shown.",
                    TS_SM,
                    t.text,
                ),
            ))
            .padding(Padding::from([0.0, SP_4])),
        );
        col = col.push(vgap(SP_2));
    }
    if let Some(n) = &st.note {
        col = col.push(
            container(label(n.clone(), TS_SM, t.text_muted)).padding(Padding::from([0.0, SP_4])),
        );
    }
    if st.files_open {
        col = col.push(files_panel(app, st));
    }
    col = col.push(hline(&t));

    let body: El<'a> = if let Some(f) = &st.found {
        found_view(app, st, f)
    } else if st.entries.is_empty() {
        container(empty_state(
            &t,
            "Nothing yet",
            "This agent has not run a turn. Its turns, tool calls and messages appear here as they happen.",
            None,
        ))
        .center_x(Length::Fill)
        .padding(Padding::from([SP_8, 0.0]))
        .into()
    } else {
        timeline(app, st)
    };
    col.push(body).height(Length::Fill).into()
}

// ---------------------------------------------------------------------------------- head

fn chip_btn<'a>(app: &'a App, st: &AgentActivity, c: Chip, n: usize) -> El<'a> {
    let t = app.t;
    let on = st.chip_on(c);
    let disabled = st.partial && c.needs_tools();
    let kind = if on { Btn::Selected } else { Btn::Default };
    let txt = format!(
        "{} {} {}",
        c.glyph(),
        c.label(),
        if disabled {
            String::new()
        } else {
            n.to_string()
        }
    );
    let b = button(label(
        txt.trim().to_string(),
        TS_SM,
        if disabled { t.text_faint } else { t.text },
    ))
    .height(Length::Fixed(28.0))
    .padding(Padding::from([0.0, SP_3]))
    .style(move |_, s| button_style(&t, kind, s));
    let b = if disabled {
        b
    } else {
        b.on_press(m(ActivityMsg::Chip(c)))
    };
    if disabled {
        iced::widget::tooltip(
            b,
            container(label("This CLI reports no tool calls.", TS_XS, t.text))
                .padding(SP_2)
                .style(move |_| boxed(t.bg_raised, t.border, R_SM)),
            iced::widget::tooltip::Position::Bottom,
        )
        .into()
    } else {
        b.into()
    }
}

fn head<'a>(app: &'a App, st: &'a AgentActivity) -> El<'a> {
    let t = app.t;
    let counts = chip_counts(&st.entries);
    let mut chips = row![].spacing(SP_1).align_y(Alignment::Center);
    for (i, c) in Chip::ALL.into_iter().enumerate() {
        chips = chips.push(chip_btn(app, st, c, counts[i]));
    }
    let n_files = files_changed(&st.entries).len();
    let search = text_input(
        "Search input, tool, subject, agent, path, error…  ( / )",
        &st.search,
    )
    .id(iced::widget::Id::new(SEARCH_ID))
    .on_input(|s| m(ActivityMsg::Search(s)))
    .size(TS_SM)
    .padding(Padding::from([4.0, SP_2]))
    .width(Length::Fixed(280.0))
    .style(move |_, s| input_style(&t, s, false));
    let tools = row![
        label("Failed only", TS_SM, t.text_muted),
        switch(&t, st.failed_only, |b| m(ActivityMsg::FailedOnly(b))),
        search,
        btn_sm(
            &t,
            "Search all history",
            Btn::Default,
            (!st.search.trim().is_empty() && !st.searching).then(|| m(ActivityMsg::SearchAll)),
        ),
        grow(),
        btn_sm(
            &t,
            format!("Files changed {n_files}"),
            if st.files_open {
                Btn::Selected
            } else {
                Btn::Default
            },
            Some(m(ActivityMsg::FilesToggle)),
        ),
        btn_sm(
            &t,
            "Export…",
            Btn::Default,
            (!st.entries.is_empty()).then(|| m(ActivityMsg::Export))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    container(column![chips, tools].spacing(SP_2))
        .padding(Padding::from([SP_3, SP_4]))
        .width(Length::Fill)
        .into()
}

fn files_panel<'a>(app: &'a App, st: &'a AgentActivity) -> El<'a> {
    let t = app.t;
    let files = files_changed(&st.entries);
    let mut col = column![
        bold("Files changed", TS_SM, t.text),
        label(
            "Files written or edited through a file tool, in the loaded range. Changes made by a shell command are not covered.",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_1);
    if files.is_empty() {
        col = col.push(label("None yet.", TS_SM, t.text_faint));
    }
    for f in files.into_iter().take(50) {
        let ops = f
            .ops
            .iter()
            .map(|o| {
                if *o == FileOp::Write {
                    "written"
                } else {
                    "edited"
                }
            })
            .collect::<Vec<_>>()
            .join(" + ");
        col = col.push(
            row![
                mono(ellipsize(&f.path, 70), TS_SM, t.text),
                grow(),
                label(
                    format!(
                        "{ops} ×{} · last {}{}",
                        f.times,
                        f.last_time,
                        f.last_turn
                            .map(|n| format!(" in turn {n}"))
                            .unwrap_or_default()
                    ),
                    TS_XS,
                    t.text_muted
                ),
            ]
            .spacing(SP_3),
        );
    }
    container(panel(&t, container(col).padding(SP_3)))
        .padding(Padding::from([0.0, SP_4]))
        .into()
}

// ----------------------------------------------------------------------------- timeline

fn timeline<'a>(app: &'a App, st: &'a AgentActivity) -> El<'a> {
    let t = app.t;
    let mut list = column![].spacing(1).width(Length::Fill);
    if st.has_older {
        list = list.push(
            container(btn_sm(
                &t,
                if st.loading_older {
                    "Loading…"
                } else {
                    "Load older"
                },
                Btn::Default,
                (!st.loading_older).then(|| m(ActivityMsg::LoadOlder)),
            ))
            .center_x(Length::Fill)
            .padding(Padding::from([SP_2, 0.0])),
        );
    }
    let blocks = st.blocks();
    if blocks.is_empty() {
        list = list.push(
            container(label("No entry matches the filters.", TS_SM, t.text_faint))
                .center_x(Length::Fill)
                .padding(SP_6),
        );
    }
    for b in blocks {
        match b {
            Block::Loose(i) => list = list.push(entry_row(app, st, &st.entries[i], false)),
            Block::Turn {
                head,
                kids,
                expanded,
            } => {
                let h = &st.entries[head];
                let kid_refs: Vec<&ActivityEntry> = st
                    .entries
                    .iter()
                    .filter(|e| !e.is_turn() && e.turn == h.turn)
                    .collect();
                list = list.push(turn_row(app, st, h, &kid_refs, expanded));
                if expanded {
                    if let Detail::Turn {
                        prompt: Some(p), ..
                    } = &h.detail
                    {
                        list = list.push(
                            container(label(
                                format!("“{}”", ellipsize(p, 400)),
                                TS_SM,
                                t.text_muted,
                            ))
                            .padding(Padding {
                                top: 2.0,
                                right: SP_3,
                                bottom: 4.0,
                                left: 96.0,
                            }),
                        );
                    }
                    for k in kids {
                        list = list.push(entry_row(app, st, &st.entries[k], true));
                    }
                }
            }
        }
    }
    let sc = scrollable(container(list).padding(Padding::from([SP_1, SP_2])))
        .id(iced::widget::Id::new(SCROLL_ID))
        .anchor_bottom()
        .on_scroll(|v| m(ActivityMsg::Scrolled(v.absolute_offset_reversed().y < 24.0)))
        .height(Length::Fill)
        .width(Length::Fill);
    if st.pill > 0 {
        let pill = button(label(format!("↓ {} new", st.pill), TS_SM, t.text_on_accent))
            .padding(Padding::from([4.0, SP_3]))
            .style(move |_, s| {
                let mut b = button_style(&t, Btn::Primary, s);
                b.border.radius = iced::border::radius(R_PILL);
                b
            })
            .on_press(m(ActivityMsg::JumpBottom));
        stack![
            sc,
            container(pill)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::End)
                .padding(SP_3)
        ]
        .into()
    } else {
        sc.into()
    }
}

fn found_view<'a>(app: &'a App, st: &'a AgentActivity, f: &'a Found) -> El<'a> {
    let t = app.t;
    let head = container(
        row![
            label(
                format!(
                    "{} match{} for “{}” in all history{}",
                    f.entries.len(),
                    if f.entries.len() == 1 { "" } else { "es" },
                    f.query,
                    if f.more {
                        " (the newest 500 are shown)"
                    } else {
                        ""
                    }
                ),
                TS_SM,
                t.text_muted
            ),
            grow(),
            btn_sm(
                &t,
                "← Back to timeline",
                Btn::Default,
                Some(m(ActivityMsg::BackToTimeline))
            ),
        ]
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_4]));
    let mut list = column![].spacing(1);
    if f.entries.is_empty() {
        list = list.push(container(label("No match.", TS_SM, t.text_faint)).padding(SP_6));
    }
    for e in &f.entries {
        list = list.push(entry_row(app, st, e, false));
    }
    column![
        head,
        hline(&t),
        scrollable(container(list).padding(Padding::from([SP_1, SP_2])))
            .height(Length::Fill)
            .width(Length::Fill)
    ]
    .into()
}

// -------------------------------------------------------------------------------- rows

fn act_color(t: &Tokens, act: &str) -> Color {
    match act {
        "request" | "propose" => t.act[0],
        "inform" | "agree" => t.act[1],
        "note" => t.act[2],
        "query" => t.act[3],
        "done" => t.act[4],
        "refuse" => t.act[5],
        _ => t.text_muted,
    }
}

fn source_text(s: &Source) -> String {
    match s {
        Source::User => "you".into(),
        Source::Agent(a) => a.clone(),
        Source::App => "app".into(),
        Source::Automation => "automation".into(),
    }
}

/// The shared look of a row: time, glyph, main text, duration; `bad` tints it red.
#[allow(clippy::too_many_arguments)]
fn shell<'a>(
    app: &App,
    time: &str,
    glyph: &'a str,
    glyph_color: Color,
    main: impl Into<El<'a>>,
    dur: Option<String>,
    bad: bool,
    indent: bool,
    press: Option<Message>,
) -> El<'a> {
    let t = app.t;
    let r = row![
        container(mono(time.to_string(), TS_XS, t.text_faint)).width(Length::Fixed(64.0)),
        container(label(glyph, TS_SM, glyph_color)).width(Length::Fixed(18.0)),
        container(main).width(Length::Fill),
        container(label(dur.unwrap_or_default(), TS_XS, t.text_muted)).width(Length::Shrink),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let inner = container(r)
        .padding(Padding {
            top: 4.0,
            right: SP_3,
            bottom: 4.0,
            left: if indent { 28.0 } else { SP_3 },
        })
        .width(Length::Fill)
        .style(move |_| {
            if bad {
                fill(t.danger_weak)
            } else {
                Default::default()
            }
        });
    match press {
        Some(p) => button(inner)
            .padding(0)
            .width(Length::Fill)
            .style(move |_, s| button_style(&t, Btn::Row, s))
            .on_press(p)
            .into(),
        None => inner.into(),
    }
}

fn mark<'a>(app: &App, e: &ActivityEntry) -> El<'a> {
    let t = app.t;
    let (txt, c) = if e.running {
        ("● running", t.accent)
    } else if matches!(
        &e.detail,
        Detail::Tool {
            interrupt: true,
            ..
        }
    ) {
        ("⏹ interrupted", t.warn)
    } else {
        match e.ok {
            Some(true) => ("✓ ok", t.ok),
            Some(false) => ("✕ failed", t.danger),
            None => ("? not known", t.text_faint),
        }
    };
    label(txt, TS_XS, c).into()
}

fn turn_row<'a>(
    app: &'a App,
    st: &AgentActivity,
    h: &'a ActivityEntry,
    kids: &[&ActivityEntry],
    expanded: bool,
) -> El<'a> {
    let t = app.t;
    let Detail::Turn {
        n,
        by,
        source,
        kind_text,
        steer,
        end,
        tokens,
        ..
    } = &h.detail
    else {
        return Space::new().into();
    };
    let (tools, failed, files) = turn_counts(h, kids);
    let how = match (by, source) {
        (TurnBy::Queue, Some(s)) => format!(
            "from the queue · {}{}",
            source_text(s),
            if kind_text.is_empty() {
                String::new()
            } else {
                format!(" · {kind_text}")
            }
        ),
        (TurnBy::Queue, None) => "from the queue".to_string(),
        (TurnBy::Typed, _) => "typed in the terminal".to_string(),
        (TurnBy::Unknown, _) => "start not known".to_string(),
    };
    let status: El = if h.running {
        label("● running", TS_XS, t.accent).into()
    } else {
        let end_txt = end.map(|e| e.label()).unwrap_or("");
        label(
            format!(
                "{}{}",
                h.ms.map(fmt_ms).unwrap_or_default(),
                if matches!(end, Some(TurnEnd::Stop)) || end.is_none() {
                    String::new()
                } else {
                    format!(" · {end_txt}")
                }
            ),
            TS_XS,
            if matches!(end, Some(TurnEnd::Interrupted)) {
                t.warn
            } else {
                t.text_muted
            },
        )
        .into()
    };
    let mut counts = format!("{tools} tool{}", if tools == 1 { "" } else { "s" });
    if failed > 0 {
        counts.push_str(&format!(" · {failed} failed"));
    }
    if files > 0 {
        counts.push_str(&format!(
            " · {files} file{}",
            if files == 1 { "" } else { "s" }
        ));
    }
    if let Some(n) = tokens {
        counts.push_str(&format!(" · {} tokens", fmt_tokens(*n)));
    }
    let mut main = row![
        bold(format!("Turn {n}"), TS_SM, t.text),
        label(how, TS_SM, t.text_muted),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if *steer {
        main = main.push(tag("steer", t.steer));
    }
    if h.src == Src::Screen {
        main = main.push(label("from the screen", TS_XS, t.text_faint));
    }
    main = main.push(grow()).push(label(
        counts,
        TS_XS,
        if failed > 0 { t.danger } else { t.text_muted },
    ));
    let main = row![main.width(Length::Fill), status]
        .spacing(SP_3)
        .align_y(Alignment::Center);
    let _ = st;
    shell(
        app,
        &h.time,
        if expanded { "▾" } else { "▸" },
        t.accent,
        main,
        None,
        false,
        false,
        Some(m(ActivityMsg::ToggleTurn(*n))),
    )
}

fn entry_row<'a>(app: &'a App, st: &AgentActivity, e: &'a ActivityEntry, indent: bool) -> El<'a> {
    let t = app.t;
    let open = st.row_open.contains(&e.seq);
    match &e.detail {
        Detail::Turn { n, kind_text, .. } => {
            // Only reached in search results: a turn as a flat row.
            shell(
                app,
                &e.time,
                "◆",
                t.accent,
                label(format!("Turn {n} · {kind_text}"), TS_SM, t.text),
                e.ms.map(fmt_ms),
                false,
                indent,
                None,
            )
        }
        Detail::Tool {
            tool,
            input,
            files,
            error,
            cut,
            ..
        } => {
            let mut main = row![
                container(mono(tool.clone(), TS_SM, t.text).font(MONO_BOLD))
                    .width(Length::Fixed(72.0)),
                mono(short(input), TS_SM, t.text_muted).width(Length::Fill),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center);
            for f in files.iter().filter(|_| e.ok == Some(true)) {
                main = main.push(tag(
                    f.path
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or(&f.path)
                        .to_string(),
                    if f.op == FileOp::Write {
                        t.ok
                    } else {
                        t.accent
                    },
                ));
            }
            if *cut {
                main = main.push(tag("cut", t.warn));
            }
            let main = row![main.width(Length::Fill), mark(app, e)]
                .spacing(SP_3)
                .align_y(Alignment::Center);
            let dur = if e.running { None } else { e.ms.map(fmt_ms) };
            let top = shell(
                app,
                &e.time,
                "⚙",
                t.text_faint,
                main,
                dur,
                e.is_failed(),
                indent,
                Some(m(ActivityMsg::ToggleRow(e.seq))),
            );
            if !open {
                return top;
            }
            let mut d = column![
                row![
                    bold("Stored input", TS_XS, t.text_muted),
                    grow(),
                    btn_sm(
                        &t,
                        "Copy",
                        Btn::Ghost,
                        Some(m(ActivityMsg::Copy(input.clone())))
                    ),
                ]
                .align_y(Alignment::Center),
                mono(input.clone(), TS_SM, t.text),
            ]
            .spacing(SP_1);
            if *cut {
                d = d.push(label(
                    "Cut at the stored length; the terminal has the full text.",
                    TS_XS,
                    t.text_faint,
                ));
            }
            if let Some(err) = error {
                d = d.push(
                    row![
                        bold("Error", TS_XS, t.danger),
                        grow(),
                        btn_sm(
                            &t,
                            "Copy",
                            Btn::Ghost,
                            Some(m(ActivityMsg::Copy(err.clone())))
                        ),
                    ]
                    .align_y(Alignment::Center),
                );
                d = d.push(mono(err.clone(), TS_SM, t.danger));
            }
            column![
                top,
                container(
                    container(d)
                        .padding(SP_3)
                        .width(Length::Fill)
                        .style(move |_| boxed(t.bg_sunken, t.border, R_MD))
                )
                .padding(Padding {
                    top: 0.0,
                    right: SP_3,
                    bottom: SP_2,
                    left: if indent { 120.0 } else { 92.0 }
                })
            ]
            .into()
        }
        Detail::MsgOut {
            msg,
            to,
            act,
            subject,
            work,
            failed,
        } => msg_row(
            app,
            e,
            "↗",
            "to",
            to,
            act,
            subject,
            work,
            failed.as_deref(),
            msg,
            indent,
        ),
        Detail::MsgIn {
            msg,
            from,
            act,
            subject,
            work,
        } => msg_row(
            app, e, "↙", "from", from, act, subject, work, None, msg, indent,
        ),
        Detail::Delivery {
            source,
            kind_text,
            steer,
            proof,
            failed,
            error,
            note,
            ..
        } => {
            let mut main = row![
                label(
                    if *failed { "Delivery" } else { "Delivered" },
                    TS_SM,
                    if *failed { t.danger } else { t.text }
                ),
                tag(source_text(source), t.text_muted),
                label(kind_text.clone(), TS_SM, t.text_muted),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center);
            main = main.push(if *steer {
                tag("steer · now", t.steer)
            } else {
                label("when idle", TS_XS, t.text_faint).into()
            });
            main = main.push(label(format!("· {}", proof.label()), TS_XS, t.text_faint));
            if let Some(er) = error {
                main = main.push(label(er.clone(), TS_XS, t.danger).width(Length::Fill));
            } else if let Some(n) = note {
                main = main.push(label(n.clone(), TS_XS, t.text_faint).width(Length::Fill));
            }
            shell(
                app,
                &e.time,
                "⇣",
                t.text_faint,
                main,
                e.ms.map(fmt_ms),
                *failed,
                indent,
                None,
            )
        }
        Detail::Guard {
            what,
            level,
            rule,
            detail,
        } => {
            let name = match what.as_str() {
                "breaker" => "Circuit breaker",
                "limit" => "Usage limit",
                "budget" => "Token budget",
                other => other,
            };
            let c = match level.as_str() {
                "stop" => t.danger,
                "constrain" => t.warn,
                _ => t.accent,
            };
            let main = row![
                bold(format!("{name} · {level}"), TS_SM, c),
                label(format!("{rule}  {detail}"), TS_SM, t.text_muted).width(Length::Fill),
                btn_sm(
                    &t,
                    "Guardrails ↗",
                    Btn::Ghost,
                    Some(m(ActivityMsg::OpenGuardrails))
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center);
            shell(app, &e.time, "⛨", c, main, None, false, indent, None)
        }
        Detail::Session { what, detail } => shell(
            app,
            &e.time,
            "⏻",
            t.text_faint,
            row![
                bold(format!("Session · {what}"), TS_SM, t.text_muted),
                label(detail.clone(), TS_SM, t.text_muted)
            ]
            .spacing(SP_2),
            None,
            false,
            indent,
            None,
        ),
        Detail::Gap { why, from, to } => {
            let text = match why.as_str() {
                "app-closed" => format!("No capture from {from} to {to}: the app was closed."),
                "telemetry-lost" => format!("No capture from {from} to {to}: the CLI's hooks were silent; turns in this stretch are timed from the screen."),
                "off" => format!("No capture from {from} to {to}: the activity log was off."),
                other => format!("No capture from {from} to {to} ({other})."),
            };
            shell(
                app,
                &e.time,
                "┄",
                t.warn,
                label(text, TS_SM, t.warn),
                None,
                false,
                indent,
                None,
            )
        }
        Detail::Unknown { raw } => shell(
            app,
            &e.time,
            "·",
            t.text_faint,
            row![
                bold("Unknown entry", TS_SM, t.text_muted),
                mono(ellipsize(raw, SHORT), TS_XS, t.text_faint)
            ]
            .spacing(SP_2),
            None,
            false,
            indent,
            Some(m(ActivityMsg::ToggleRow(e.seq))),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn msg_row<'a>(
    app: &App,
    e: &ActivityEntry,
    glyph: &'a str,
    dir: &'a str,
    who: &str,
    act: &str,
    subject: &str,
    work: &str,
    failed: Option<&str>,
    msg: &str,
    indent: bool,
) -> El<'a> {
    let t = app.t;
    let mut main = row![
        label(dir, TS_XS, t.text_faint),
        bold(who.to_string(), TS_SM, t.text),
        tag(act.to_string(), act_color(&t, act)),
        mono(work.to_string(), TS_XS, t.text_faint),
        label(ellipsize(subject, 80), TS_SM, t.text_muted).width(Length::Fill),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if let Some(f) = failed {
        main = main.push(label(format!("refused: {f}"), TS_XS, t.danger));
    }
    main = main.push(btn_sm(
        &t,
        "Messages ↗",
        Btn::Ghost,
        Some(m(ActivityMsg::OpenMessage(msg.to_string()))),
    ));
    shell(
        app,
        &e.time,
        glyph,
        t.text_faint,
        main,
        None,
        failed.is_some(),
        indent,
        None,
    )
}

#[allow(dead_code)]
fn _unused(_: Element<'_, Message>) {}
