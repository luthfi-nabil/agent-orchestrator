//! S7 Guardrails, milestone 1 part: temps switch, cap, running/held/finished temps
//! (mockup: design/guardrails.html). Budgets and breaker are placeholders for M4.

use iced::widget::{column, container, row, scrollable, toggler};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let Some(floor) = app.floor.as_ref() else {
        return label("No folder open.", TS_SM, t.text_faint).into();
    };
    let temps: Vec<&AgentInfo> = floor
        .agents
        .iter()
        .filter(|a| a.kind == AgentKind::Temp && !a.is_archived())
        .collect();
    let running = temps.len() as u32;
    let cap = floor.temps.cap;
    let allowed = floor.temps.allowed;

    let head = container(
        row![
            page_title(&t, "Guardrails"),
            label(
                "Limits for this floor. Saved to settings.json and applied at once.",
                TS_SM,
                t.text_muted
            ),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_4, SP_6]));

    // --- temps panel
    let switch = row![
        label(if allowed { "On" } else { "Off" }, TS_SM, t.text_muted),
        toggler(allowed)
            .on_toggle(Message::SetTempsAllowed)
            .size(20.0)
            .style(move |_, status| {
                let on = matches!(
                    status,
                    toggler::Status::Active { is_toggled: true }
                        | toggler::Status::Hovered { is_toggled: true }
                        | toggler::Status::Disabled { is_toggled: true }
                );
                toggler::Style {
                    background: iced::Background::Color(if on {
                        t.accent
                    } else {
                        t.border_strong
                    }),
                    background_border_width: 0.0,
                    background_border_color: iced::Color::TRANSPARENT,
                    foreground: iced::Background::Color(if on { t.text_on_accent } else { t.text }),
                    foreground_border_width: 0.0,
                    foreground_border_color: iced::Color::TRANSPARENT,
                    text_color: Some(t.text),
                    border_radius: None,
                    padding_ratio: 0.2,
                }
            }),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let stepper = row![
        btn(
            &t,
            "−",
            Btn::Default,
            (allowed && cap > 1).then_some(Message::CapStep(-1))
        ),
        container(bold(cap.to_string(), TS_MD, t.text))
            .width(Length::Fixed(44.0))
            .center_x(Length::Fixed(44.0)),
        btn(
            &t,
            "+",
            Btn::Default,
            (allowed && cap < MAX_TEMPS_CAP).then_some(Message::CapStep(1))
        ),
    ]
    .spacing(SP_1)
    .align_y(Alignment::Center);

    // usage bar: one segment per slot
    let mut usage = row![].spacing(3);
    for i in 0..cap.max(1) {
        let used = i < running;
        let (bg, line) = if used {
            (t.kind_temp, t.kind_temp)
        } else {
            (t.bg_raised, t.border_strong)
        };
        usage = usage.push(
            container(iced::widget::Space::new())
                .width(Length::Fixed(28.0))
                .height(Length::Fixed(10.0))
                .style(move |_| boxed(bg, line, R_SM)),
        );
    }
    let usage_txt = if allowed {
        format!(
            "{running} of {cap} running · {} free",
            cap.saturating_sub(running)
        )
    } else {
        format!("{running} running · new requests are held")
    };

    let temps_panel = panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    section_title(&t, "Temps"),
                    label("Short-lived agents the orchestrator starts for one job", TS_SM, t.text_faint)
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            ),
            setting(&t,
                "Allow temps",
                label(
                    "When off, new spawn requests from lead are held, not refused. Running temps finish their job.",
                    TS_SM,
                    t.text_faint
                )
                .into(),
                switch.into(),
                false,
            ),
            hline(&t),
            setting(&t,
                "Max temps running at once",
                label("Requests above the cap wait in order and start as running temps finish.", TS_SM, t.text_faint).into(),
                stepper.into(),
                false,
            ),
            hline(&t),
            setting(&t,
                "In use",
                row![usage, label(usage_txt, TS_SM, t.text_muted)].spacing(SP_3).align_y(Alignment::Center).into(),
                iced::widget::Space::new().into(),
                true,
            ),
        ],
    );

    let mut page = column![temps_panel].spacing(SP_6);

    if !floor.held.is_empty() {
        let n = floor.held.len();
        let why = if allowed {
            "the cap is reached"
        } else {
            "temps are switched off"
        };
        page = page.push(callout(
            &t,
            CalloutKind::Warn,
            "⏸",
            label(
                format!(
                    "{n} request{} held because {why}. {} or discard.",
                    if n == 1 { "" } else { "s" },
                    if allowed {
                        "Raise the cap"
                    } else {
                        "Switch temps on to start"
                    },
                ),
                TS_SM,
                t.text,
            ),
        ));
    }

    // --- running and waiting
    let th = |s: &'static str| label(s, TS_XS, t.text_faint).font(UI_BOLD);
    let mut table = column![
        row![
            container(th("TEMP")).width(Length::FillPortion(14)),
            container(th("OBJECTIVE")).width(Length::FillPortion(30)),
            container(th("FROM")).width(Length::FillPortion(8)),
            container(th("ISOLATION")).width(Length::FillPortion(14)),
            container(th("STATE")).width(Length::FillPortion(12)),
            container(th("TOKENS")).width(Length::FillPortion(8)),
            container(th("")).width(Length::FillPortion(14)),
        ]
        .spacing(SP_2)
        .padding(Padding::from([SP_2, SP_3])),
        hline(&t),
    ];
    if temps.is_empty() && floor.held.is_empty() {
        table = table.push(
            container(label(
                "No temps running. The orchestrator starts them by writing a spawn request.",
                TS_SM,
                t.text_faint,
            ))
            .padding(SP_4),
        );
    }
    for a in &temps {
        table = table
            .push(
                row![
                    container(
                        row![avatar(&t, a, 24.0), label(a.name.clone(), TS_SM, t.text)]
                            .spacing(SP_2)
                            .align_y(Alignment::Center)
                    )
                    .width(Length::FillPortion(14)),
                    container(label(
                        ellipsize(a.objective.as_deref().unwrap_or(""), 44),
                        TS_SM,
                        t.text
                    ))
                    .width(Length::FillPortion(30)),
                    container(label(
                        a.from.clone().unwrap_or_else(|| "lead".into()),
                        TS_SM,
                        t.text
                    ))
                    .width(Length::FillPortion(8)),
                    container(mono(
                        a.branch
                            .as_ref()
                            .map(|b| format!("⎇ {b}"))
                            .unwrap_or_else(|| "shared folder".into()),
                        TS_SM,
                        t.text_muted
                    ))
                    .width(Length::FillPortion(14)),
                    container(crate::screens::fleet::pause_chip(
                        &t,
                        a,
                        floor.guard.agent(&a.id)
                    ))
                    .width(Length::FillPortion(12)),
                    container(label(
                        a.tokens.map(fmt_tokens).unwrap_or_else(|| "n/a".into()),
                        TS_SM,
                        t.text
                    ))
                    .width(Length::FillPortion(8)),
                    container(
                        row![
                            btn_sm(&t, "▣", Btn::Ghost, Some(Message::TermOpen(a.id.clone()))),
                            btn_sm(
                                &t,
                                "Open",
                                Btn::Default,
                                Some(Message::OpenDetail(a.id.clone()))
                            ),
                            btn_sm(
                                &t,
                                "Stop",
                                Btn::Danger,
                                Some(Message::StopTemp(a.id.clone()))
                            ),
                        ]
                        .spacing(SP_1)
                    )
                    .width(Length::FillPortion(14)),
                ]
                .spacing(SP_2)
                .padding(Padding::from([SP_2, SP_3]))
                .align_y(Alignment::Center),
            )
            .push(hline(&t));
    }
    for h in &floor.held {
        let (fg, bg) = (t.state_paused, t.state_paused_weak);
        table = table
            .push(
                row![
                    container(label(h.id.clone(), TS_SM, t.text_muted))
                        .width(Length::FillPortion(14)),
                    container(label(ellipsize(&h.objective, 44), TS_SM, t.text))
                        .width(Length::FillPortion(30)),
                    container(label(h.from.clone(), TS_SM, t.text)).width(Length::FillPortion(8)),
                    container(label(
                        if h.isolate {
                            "⎇ worktree"
                        } else {
                            "shared folder"
                        },
                        TS_SM,
                        t.text_muted
                    ))
                    .width(Length::FillPortion(14)),
                    container(badge("held", fg, bg)).width(Length::FillPortion(12)),
                    container(label(
                        format!("requested {}", h.requested),
                        TS_XS,
                        t.text_faint
                    ))
                    .width(Length::FillPortion(8)),
                    container(
                        row![
                            btn_sm(
                                &t,
                                "Start now",
                                Btn::Default,
                                Some(Message::StartHeld(h.id.clone()))
                            ),
                            btn_sm(
                                &t,
                                "Discard",
                                Btn::Ghost,
                                Some(Message::DiscardHeld(h.id.clone()))
                            ),
                        ]
                        .spacing(SP_1)
                    )
                    .width(Length::FillPortion(14)),
                ]
                .spacing(SP_2)
                .padding(Padding::from([SP_2, SP_3]))
                .align_y(Alignment::Center),
            )
            .push(hline(&t));
    }
    page = page.push(panel(
        &t,
        column![
            panel_head(&t, section_title(&t, "Running and waiting")),
            scrollable(table).direction(scrollable::Direction::Horizontal(Default::default()))
        ],
    ));

    // --- recently finished
    let mut fin = column![];
    if floor.finished.is_empty() {
        fin =
            fin.push(container(label("Nothing finished yet.", TS_SM, t.text_faint)).padding(SP_4));
    }
    for f in &floor.finished {
        let (word, color) = if f.ok {
            ("done", t.act[4])
        } else {
            ("failed", t.act[5])
        };
        let res = row![
            container(
                container(mono(word, TS_XS, color).font(MONO_BOLD))
                    .padding(Padding::from([1.0, 6.0]))
                    .style(move |_| boxed(iced::Color::TRANSPARENT, color, R_SM))
            ),
            label(
                f.result.clone(),
                TS_SM,
                if f.ok { t.text_muted } else { t.danger }
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center);
        fin = fin
            .push(
                row![
                    container(label(f.id.clone(), TS_SM, t.text)).width(Length::FillPortion(12)),
                    container(label(ellipsize(&f.objective, 40), TS_SM, t.text))
                        .width(Length::FillPortion(28)),
                    container(res).width(Length::FillPortion(30)),
                    container(mono(f.branch.clone(), TS_XS, t.text_muted))
                        .width(Length::FillPortion(22)),
                    container(label(f.ended.clone(), TS_SM, t.text_muted))
                        .width(Length::FillPortion(8)),
                ]
                .spacing(SP_2)
                .padding(Padding::from([SP_2, SP_3]))
                .align_y(Alignment::Center),
            )
            .push(hline(&t));
    }
    page = page.push(panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    section_title(&t, "Recently finished"),
                    grow(),
                    label("last 24 h", TS_XS, t.text_faint)
                ]
                .align_y(Alignment::Center)
            ),
            fin
        ],
    ));

    // --- milestone 5: budgets, usage limits, circuit breaker, recent trips
    for section in crate::screens::guard_m5::sections(app) {
        page = page.push(section);
    }

    let bg = t.bg_app;
    container(column![
        container(head).style(move |_| fill(t.bg_surface)),
        hline(&t),
        scrollable(container(page).padding(SP_6)).height(Length::Fill),
    ])
    .style(move |_| fill(bg))
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn setting<'a>(
    t: &Tokens,
    title: &'static str,
    hint: Element<'a, Message>,
    control: Element<'a, Message>,
    dim: bool,
) -> Element<'a, Message> {
    let t = *t;
    container(
        row![
            column![bold(title, TS_SM, t.text), hint]
                .spacing(2)
                .width(Length::Fill),
            control
        ]
        .spacing(SP_4)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_4]))
    .width(Length::Fill)
    .style(move |_| {
        if dim {
            boxed(t.bg_app, t.border, 0.0)
        } else {
            fill(t.bg_surface)
        }
    })
    .into()
}
