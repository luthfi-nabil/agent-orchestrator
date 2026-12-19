//! S4 Agent detail: Terminal and Messages tabs (mockup: design/agent-detail.html).
//! Memory and Skills tabs (milestone 4) live in `memory.rs` and `skills.rs`.

use iced::widget::{button, column, container, row};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, DetailTab, Message, Screen};
use crate::model::*;
use crate::screens::{floor, memory, messages, queue, skills};
use crate::theme::*;
use crate::ui::*;

pub fn view<'a>(app: &'a App, id: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let Some(a) = app.agent(id) else {
        return container(label("Agent not found.", TS_SM, t.text_faint))
            .center(Length::Fill)
            .into();
    };
    let crumbs = container(
        row![
            button(label("← Agents", TS_SM, t.accent))
                .padding(0)
                .style(move |_, _| button::Style {
                    text_color: t.accent,
                    ..Default::default()
                })
                .on_press(Message::Nav(Screen::Agents)),
            label("/", TS_SM, t.text_faint),
            label(a.name.clone(), TS_SM, t.text_muted),
        ]
        .spacing(SP_2),
    )
    .padding(Padding {
        top: SP_3,
        right: SP_6,
        bottom: 0.0,
        left: SP_6,
    });

    let state_line = {
        let mut s = format!("{} · {} · {}", a.role, a.provider.name(), a.model);
        s.push_str(&format!(" · permission: {}", a.permission.label()));
        s
    };
    let archived = a.is_archived();
    let mut actions = row![].spacing(SP_2);
    actions = actions.push(btn(
        &t,
        "✉ Write",
        Btn::Default,
        (!archived).then(|| Message::OpenCompose(a.id.clone())),
    ));
    if a.kind != AgentKind::Temp {
        actions = actions.push(btn(
            &t,
            "Edit",
            Btn::Default,
            Some(Message::EditAgent(a.id.clone())),
        ));
    }
    actions = actions
        .push(btn(
            &t,
            "Clear",
            Btn::Default,
            (!archived).then(|| Message::Clear(a.id.clone())),
        ))
        .push(btn(
            &t,
            "Restart",
            Btn::Default,
            (!archived).then(|| Message::Restart(a.id.clone())),
        ))
        .push(btn(
            &t,
            "Start fresh",
            if a.session_missing && !archived {
                Btn::Primary
            } else {
                Btn::Default
            },
            (!archived).then(|| Message::StartFresh(a.id.clone())),
        ));
    match (a.kind, archived) {
        (_, true) => {
            actions = actions.push(btn(
                &t,
                "Restore",
                Btn::Primary,
                Some(Message::Restore(a.id.clone())),
            ));
            if a.kind != AgentKind::Lead {
                actions = actions.push(btn(
                    &t,
                    "Remove",
                    Btn::Danger,
                    Some(Message::Remove(a.id.clone())),
                ));
            }
        }
        (AgentKind::Agent, false) => {
            actions = actions.push(btn(
                &t,
                "Archive",
                Btn::Danger,
                Some(Message::Archive(a.id.clone())),
            ))
        }
        (AgentKind::Temp, false) => {
            actions = actions.push(btn(
                &t,
                "Stop",
                Btn::Danger,
                Some(Message::StopTemp(a.id.clone())),
            ))
        }
        (AgentKind::Lead, false) => {}
    }
    let mut title = row![h1(&t, ellipsize(&a.name, 40)), floor::status_badge(&t, a)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if let Some(b) = super::skip::skip_badge(app, a) {
        title = title.push(b);
    }
    if let Some(b) = super::skip::restart_note(app, a) {
        title = title.push(b);
    }
    let head = container(
        row![
            avatar(&t, a, 40.0),
            // The name block gives way to the buttons: clipped, never drawn over them.
            container(
                column![
                    title,
                    label(ellipsize(&state_line, 110), TS_SM, t.text_muted)
                ]
                .spacing(SP_1)
            )
            .width(Length::Fill)
            .clip(true),
            actions,
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_6]));

    let stat = |k: &'static str, v: Element<'a, Message>| -> Element<'a, Message> {
        column![label(k, TS_XS, t.text_faint), v]
            .spacing(2)
            .width(Length::Shrink)
            .into()
    };
    let na = || -> Element<'a, Message> { label("n/a", TS_MD, t.text_faint).into() };
    let tool: Element<'a, Message> = match &a.last_tool {
        Some((tool, arg)) => mono(format!("{tool} · {}", ellipsize(arg, 28)), TS_SM, t.text).into(),
        None => na(),
    };
    let tokens = a
        .tokens
        .map(|n| label(fmt_tokens(n), TS_MD, t.text).into())
        .unwrap_or_else(na);
    let cost = a
        .cost_usd
        .map(|c| label(format!("${c:.2} est."), TS_MD, t.text).into())
        .unwrap_or_else(na);
    let ctx = a
        .context_pct
        .map(|p| meter(&t, p, 120.0))
        .unwrap_or_else(na);
    let inbox = if a.inbox_waiting == 0 {
        "empty".to_string()
    } else {
        format!("{} waiting", a.inbox_waiting)
    };
    let stats = container(
        row![
            stat("Last tool", tool),
            stat("Tokens", tokens),
            stat("Cost (CLI estimate)", cost),
            stat("Context", ctx),
            stat(
                "Working folder",
                mono(ellipsize(&a.cwd, 40), TS_SM, t.text).into()
            ),
            stat("Inbox", label(inbox, TS_MD, t.text).into()),
            stat(
                "Queue",
                label(
                    match a.queue.waiting {
                        0 => "empty".to_string(),
                        n => format!("{n} waiting"),
                    },
                    TS_MD,
                    t.text
                )
                .into()
            ),
        ]
        .spacing(SP_6),
    )
    .padding(Padding::from([SP_3, SP_6]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface));

    // tabs
    let msg_count = app
        .floor
        .as_ref()
        .map(|f| messages::for_agent(&f.messages, &a.id).len())
        .unwrap_or(0);
    let tab = |name: &'static str,
               which: DetailTab,
               extra: Option<Element<'a, Message>>|
     -> Element<'a, Message> {
        let on = app.detail_tab == which;
        let mut r = row![label(name, TS_MD, if on { t.text } else { t.text_muted })]
            .spacing(SP_2)
            .align_y(Alignment::Center);
        if let Some(e) = extra {
            r = r.push(e);
        }
        let line = if on {
            t.accent
        } else {
            iced::Color::TRANSPARENT
        };
        button(column![
            container(r)
                .padding(Padding::from([0.0, SP_3]))
                .height(Length::Fixed(38.0))
                .align_y(Alignment::Center),
            container(iced::widget::Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(2.0))
                .style(move |_| fill(line)),
        ])
        .padding(0)
        .style(move |_, _| button::Style {
            text_color: t.text,
            ..Default::default()
        })
        .on_press(Message::DetailTab(which))
        .into()
    };
    let tabs = container(
        row![
            tab("Terminal", DetailTab::Terminal, None),
            tab(
                "Messages",
                DetailTab::Messages,
                (msg_count > 0).then(|| count(&t, msg_count))
            ),
            tab("Queue", DetailTab::Queue, {
                let q = a.queue;
                let failed = q.failed > 0 || q.pause == QueuePause::AfterFailure;
                let (fg, bg) = if failed {
                    (t.danger, t.danger_weak)
                } else if q.pause.is_paused() {
                    (t.warn, t.state_paused_weak)
                } else {
                    (t.accent, t.accent_weak)
                };
                (q.waiting > 0 || q.pause.is_paused() || q.failed > 0)
                    .then(|| crate::screens::tabs::pill(q.waiting.to_string(), fg, bg))
            }),
            tab("Activity", DetailTab::Activity, None),
            tab("Memory", DetailTab::Memory, None),
            tab("Skills", DetailTab::Skills, None),
        ]
        .spacing(SP_1),
    )
    .padding(Padding::from([0.0, SP_4]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface));

    let body: Element<'a, Message> = match app.detail_tab {
        DetailTab::Terminal
            if app
                .active_floor_id()
                .is_some_and(|fid| super::popout::is_popped(app, fid, &a.id)) =>
        {
            super::popout::popped_panel(app, a)
        }
        DetailTab::Terminal => {
            let (cols, rows) = app.term_grid;
            let bar = container(
                row![
                    container(mono(launch_line(a), TS_SM, t.text))
                        .width(Length::Fill)
                        .clip(true),
                    label(format!("{cols}×{rows}"), TS_XS, t.text_faint),
                    super::popout::pop_button(app, &a.id),
                    btn_sm(&t, "Find", Btn::Ghost, Some(Message::TermFindOpen)),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([0.0, SP_3]))
            .height(Length::Fixed(36.0))
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .style(move |_| fill(t.bg_surface));
            column![
                bar,
                hline(&t),
                floor::recovery_banner(app, a),
                floor::terminal_canvas(app, a),
                hline(&t),
                floor::term_foot(app, a),
                hline(&t),
                super::composer::view(app, a)
            ]
            .into()
        }
        DetailTab::Messages => messages::agent_tab(app, &a.id),
        DetailTab::Queue => queue::view(app, a),
        DetailTab::Activity => super::activity::view(app, a),
        DetailTab::Memory => memory::view(app, a),
        DetailTab::Skills => skills::view(app, a),
    };
    let bg = t.bg_app;
    container(column![
        container(column![crumbs, head, stats, hline(&t), tabs, hline(&t)])
            .style(move |_| fill(t.bg_surface)),
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| fill(bg)),
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn h1<'a>(t: &Tokens, s: String) -> iced::widget::Text<'a> {
    bold(s, TS_XL, t.text)
}

fn launch_line(a: &AgentInfo) -> String {
    match a.provider {
        Provider::ClaudeCode => format!(
            "claude --model {} --permission-mode {}",
            a.model,
            a.permission.cli_flag()
        ),
        p => format!("{} --model {}", p.default_command(), a.model),
    }
}
