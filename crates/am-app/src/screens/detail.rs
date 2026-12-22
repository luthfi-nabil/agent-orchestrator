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
            (!archived).then(|| {
                if a.is_handed_off() {
                    Message::StartHandedOffAsk(a.id.clone())
                } else {
                    Message::Restart(a.id.clone())
                }
            }),
        ))
        .push(btn(
            &t,
            "Start fresh",
            if a.session_missing && !archived {
                Btn::Primary
            } else {
                Btn::Default
            },
            (!archived).then(|| {
                if a.is_handed_off() {
                    Message::StartHandedOffAsk(a.id.clone())
                } else {
                    Message::StartFresh(a.id.clone())
                }
            }),
        ));
    if a.is_handed_off() {
        if let Some(tid) = &a.handed_off_to {
            actions = actions.push(btn(
                &t,
                format!("Open {tid} →"),
                Btn::Primary,
                Some(Message::OpenDetail(tid.clone())),
            ));
        }
        actions = actions.push(btn(
            &t,
            "▶ Start…",
            Btn::Default,
            Some(Message::StartHandedOffAsk(a.id.clone())),
        ));
    } else if a.is_sleeping() || a.is_stopped_permanent() {
        let lbl = if a.wake_failed.is_some() {
            "▶ Retry start"
        } else {
            "▶ Start"
        };
        actions = actions.push(btn(
            &t,
            lbl,
            Btn::Primary,
            Some(Message::WakeAgent(a.id.clone())),
        ));
    } else if a.can_sleep_manual() {
        actions = actions.push(btn(
            &t,
            "☽ Sleep",
            Btn::Default,
            Some(Message::SleepAgent(a.id.clone())),
        ));
    }
    if a.can_handoff_lead() {
        actions = actions.push(btn(
            &t,
            "↗ Continue on another model",
            Btn::Default,
            Some(Message::OpenHandoffLead),
        ));
    } else if a.can_handoff_worker() {
        actions = actions.push(btn(
            &t,
            "↗ Hand off job",
            Btn::Default,
            Some(Message::OpenHandoffWorker(a.id.clone())),
        ));
    }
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
    if a.is_handed_off() {
        if let Some(tid) = &a.handed_off_to {
            title = title.push(label("to", TS_SM, t.text_muted)).push(
                button(label(tid.clone(), TS_SM, t.accent).font(MONO_BOLD))
                    .padding(0)
                    .style(move |_, _| button::Style {
                        text_color: t.accent,
                        ..Default::default()
                    })
                    .on_press(Message::OpenDetail(tid.clone())),
            );
        }
    } else if let Some(sub) = a.sleep_sub_label() {
        if a.is_sleeping() {
            title = title.push(label(sub, TS_SM, t.text_faint));
        }
    }
    if let Some(from) = &a.handed_off_from {
        title = title.push(tag(format!("from {from}"), t.state_handoff));
    }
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

/// Confirmation modal before manually sleeping a non-resumable agent (`M23c`).
pub fn sleep_confirm_dialog<'a>(
    app: &'a App,
    floor: FloorId,
    agent: &str,
    provider: &str,
) -> Element<'a, Message> {
    let name = app
        .agent_in_floor(floor, agent)
        .map_or_else(|| agent.to_string(), |a| a.name.clone());
    let prov_name = Provider::from_id(provider).name().to_string();
    sleep_confirm_dialog_with(
        app.t,
        &name,
        &prov_name,
        Message::CloseModal,
        Message::SleepConfirmGo,
    )
}

pub fn sleep_confirm_dialog_with<'a>(
    t: Tokens,
    agent_name: &str,
    provider_name: &str,
    on_cancel: Message,
    on_confirm: Message,
) -> Element<'a, Message> {
    let lost_box = container(
        column![
            bold("LOST ON SLEEP", TS_XS, t.warn),
            label(
                "• CLI chat history for the current session",
                TS_SM,
                t.text_muted
            ),
            label(
                "• Next wake starts a fresh CLI session",
                TS_SM,
                t.text_muted
            ),
        ]
        .spacing(SP_1),
    )
    .padding(SP_3)
    .width(Length::FillPortion(1))
    .style(move |_| boxed(t.state_paused_weak, t.warn, R_MD));

    let kept_box = container(
        column![
            bold("KEPT INTACT", TS_XS, t.ok),
            label("• memory.md & handoff.md", TS_SM, t.text_muted),
            label("• queue.json (queued prompts)", TS_SM, t.text_muted),
            label("• inbox/ messages & attachments", TS_SM, t.text_muted),
            label("• Assigned tasks.json cards", TS_SM, t.text_muted),
        ]
        .spacing(SP_1),
    )
    .padding(SP_3)
    .width(Length::FillPortion(1))
    .style(move |_| boxed(t.bg_surface, t.state_active, R_MD));

    let body = column![
        callout(
            &t,
            CalloutKind::Warn,
            "⚠",
            label(
                format!(
                    "{provider_name} does not support resuming a CLI conversation by session ID. Putting {agent_name} to sleep ends its current CLI chat history."
                ),
                TS_SM,
                t.text,
            ),
        ),
        row![lost_box, kept_box].spacing(SP_3),
    ]
    .spacing(SP_3);

    let foot = row![
        label(
            "Permanent workers wake on Start or any new work.",
            TS_XS,
            t.text_faint,
        ),
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(on_cancel)),
        btn(&t, "☽ Sleep anyway", Btn::Primary, Some(on_confirm)),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    crate::screens::tabs::dialog_frame(
        &t,
        &format!("Put {agent_name} to sleep?"),
        body.into(),
        foot.into(),
    )
}
