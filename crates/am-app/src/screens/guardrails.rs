//! S7 Guardrails, milestone 1 part: temps switch, cap, running/held/finished temps
//! (mockup: design/guardrails.html). Budgets and breaker are placeholders for M4.

use iced::widget::{column, container, row, scrollable, toggler};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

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

    // --- M23c: Sleep panel (orchestrator auto-sleep & background tabs at start)
    page = page.push(sleep_panel(app, floor));

    // --- M23d: Orchestrator limit fallback panel (One click vs Automatic + AGENTS.md chain)
    page = page.push(lead_fallback_panel(app, floor));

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

fn sleep_panel<'a>(app: &'a App, floor: &'a FloorSnapshot) -> Element<'a, Message> {
    let t = app.t;
    let mins = floor.auto_sleep_minutes;
    let is_custom = app.guard_ui.sleep_custom || !matches!(mins, 0 | 15 | 30 | 60);

    let preset_btn = |lbl: &'static str, val: Option<u32>, active: bool, msg: Message| {
        let _ = val;
        btn_sm(
            &t,
            lbl,
            if active { Btn::Selected } else { Btn::Default },
            Some(msg),
        )
    };

    let custom_msg = {
        let draft = if !app.guard_ui.sleep_custom_draft.is_empty() {
            app.guard_ui.sleep_custom_draft.clone()
        } else if mins > 0 {
            mins.to_string()
        } else {
            "45".to_string()
        };
        Message::AutoSleepDraft(draft)
    };

    let mut auto_ctl = row![
        preset_btn(
            "Off",
            Some(0),
            !is_custom && mins == 0,
            Message::SetAutoSleep(0)
        ),
        preset_btn(
            "15m",
            Some(15),
            !is_custom && mins == 15,
            Message::SetAutoSleep(15)
        ),
        preset_btn(
            "30m (default)",
            Some(30),
            !is_custom && mins == 30,
            Message::SetAutoSleep(30),
        ),
        preset_btn(
            "60m",
            Some(60),
            !is_custom && mins == 60,
            Message::SetAutoSleep(60)
        ),
        preset_btn("Custom", None, is_custom, custom_msg),
    ]
    .spacing(SP_1)
    .align_y(Alignment::Center);

    if is_custom {
        let val = if !app.guard_ui.sleep_custom_draft.is_empty() {
            app.guard_ui.sleep_custom_draft.clone()
        } else if mins > 0 {
            mins.to_string()
        } else {
            "45".to_string()
        };
        let invalid = val
            .trim()
            .parse::<u32>()
            .is_err_and(|_| !val.trim().is_empty())
            || val.trim().parse::<u32>().is_ok_and(|n| n == 0 || n > 480);
        auto_ctl = auto_ctl
            .push(
                undo_input(
                    UndoKey::new("guardrails.autosleep", app.undo_scope("")),
                    "min",
                    &val,
                    Message::AutoSleepDraft,
                )
                .on_submit(Message::AutoSleepCommit)
                .size(TS_SM)
                .padding(Padding::from([4.0, SP_2]))
                .width(Length::Fixed(64.0))
                .style(move |_, s| input_style(&t, s, invalid)),
            )
            .push(label("min", TS_XS, t.text_muted))
            .push(btn_sm(
                &t,
                "Apply",
                Btn::Primary,
                (!invalid && !val.trim().is_empty()).then_some(Message::AutoSleepCommit),
            ));
    }

    let lead_prov = floor
        .agents
        .iter()
        .find(|a| a.kind == AgentKind::Lead)
        .map(|a| a.provider);
    let lead_non_resumable = lead_prov
        .and_then(|p| app.provider(p))
        .is_some_and(|info| !info.resume_by_id);

    let mut auto_hint = column![label(
        "Automatically puts lead to sleep after being idle (spawn, turn end, delivery, or terminal keypress — also in the front tab). Permanent workers sleep by hand only; temps and assistants never sleep.",
        TS_SM,
        t.text_faint,
    )]
    .spacing(2);
    if lead_non_resumable {
        let pname = lead_prov.map_or("This provider", |p| p.name());
        auto_hint = auto_hint.push(label(
            format!(
                "Note: {pname} does not support resume by session ID — lead wakes with a compact handoff.md + memory.md brief."
            ),
            TS_XS,
            t.state_sleep,
        ));
    }

    let bg_on = floor.sleep_background_tabs_on_start;
    let bg_switch = row![
        label(if bg_on { "On" } else { "Off" }, TS_SM, t.text_muted),
        switch(&t, bg_on, Message::SetSleepBackgroundTabs),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    section_title(&t, "Sleep"),
                    label(
                        "Idle sleep for the orchestrator (lead) and startup policy for background tabs",
                        TS_SM,
                        t.text_faint,
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            ),
            setting(
                &t,
                "Orchestrator auto-sleep",
                auto_hint.into(),
                auto_ctl.into(),
                false,
            ),
            hline(&t),
            setting(
                &t,
                "Keep background tabs asleep at app start",
                label(
                    "App-wide: only the active tab starts its agents on launch. Background tabs stay ticking (missions, webhooks, outboxes) with zero CLI processes until woken.",
                    TS_SM,
                    t.text_faint,
                )
                .into(),
                bg_switch.into(),
                false,
            ),
        ],
    )
}

fn lead_fallback_panel<'a>(app: &'a App, floor: &'a FloorSnapshot) -> Element<'a, Message> {
    let t = app.t;
    let g = &floor.guard;
    let mode = g.lead_limit_fallback;

    let mode_ctl = segmented(
        &t,
        vec![
            (
                "One click (default)".to_string(),
                LeadLimitFallback::OneClick,
            ),
            ("Automatic".to_string(), LeadLimitFallback::Automatic),
        ],
        mode,
        |m| Message::Guard(GuardCmd::LeadLimitFallback(m)),
    );

    let chain_el: Element<'a, Message> = if g.lead_backup_models.is_empty() {
        let mut warn_col = column![
            row![
                bold("⚠ No backup model defined in AGENTS.md", TS_SM, t.warn),
                grow(),
                btn_sm(
                    &t,
                    "Edit workflow file →",
                    Btn::Primary,
                    Some(Message::Nav(crate::app::Screen::Workflow)),
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
            label(
                "Add 'Orchestrator backup: provider / model' or an Orchestrator row under ### Model reference. While none is defined, Automatic mode falls back cleanly to the One click banner.",
                TS_XS,
                t.text_muted,
            ),
        ]
        .spacing(SP_1);
        if let Some(status) = &g.lead_fallback_status {
            warn_col = warn_col.push(label(status.clone(), TS_XS, t.warn));
        }
        container(warn_col)
            .padding(SP_3)
            .width(Length::Fill)
            .style(move |_| boxed(t.state_paused_weak, t.warn, R_MD))
            .into()
    } else {
        let mut rows = column![row![
            bold(
                "Detected backup chain from workflow file",
                TS_XS,
                t.text_faint
            ),
            grow(),
            btn_sm(
                &t,
                "Edit workflow file →",
                Btn::Ghost,
                Some(Message::Nav(crate::app::Screen::Workflow)),
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center)]
        .spacing(SP_1);
        for (idx, b) in g.lead_backup_models.iter().enumerate() {
            let warn =
                crate::handoff::candidate_limit_warning(g, &app.providers, b.provider, &b.model);
            let meter = crate::handoff::candidate_limit_meter(g, b.provider, &b.model);
            let status_tag = match (&warn, &meter) {
                (Some(_), _) => tag("blocked", t.danger),
                (None, Some((_, _, true, _))) => tag("at limit", t.danger),
                (None, _) => tag("ready", t.ok),
            };
            let meter_el: Element<'a, Message> = match meter {
                Some((_, _, _, lbl)) => label(lbl, TS_XS, t.text_muted).into(),
                None => label("limits n/a", TS_XS, t.text_faint).into(),
            };
            rows = rows.push(
                container(
                    row![
                        bold(format!("{}.", idx + 1), TS_XS, t.text_muted),
                        mono(format!("{} / {}", b.provider.id(), b.model), TS_SM, t.text),
                        grow(),
                        meter_el,
                        status_tag,
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([SP_1, SP_2]))
                .width(Length::Fill)
                .style(move |_| boxed(t.bg_surface, t.border, R_SM)),
            );
        }
        if let Some(status) = &g.lead_fallback_status {
            rows = rows.push(callout(
                &t,
                CalloutKind::Warn,
                "⚠",
                label(status.clone(), TS_XS, t.text),
            ));
        }
        container(rows)
            .padding(SP_3)
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_app, t.border, R_MD))
            .into()
    };

    let hint_col = column![
        label(
            "One click (default) shows the limit banner with Continue on another model…. Automatic switches idle lead to the first ready backup model in AGENTS.md (10m cooldown, max 3/hr).",
            TS_SM,
            t.text_faint,
        ),
        chain_el,
    ]
    .spacing(SP_2);

    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    section_title(&t, "Orchestrator limit fallback"),
                    label(
                        "What happens when lead hits its provider usage limit",
                        TS_SM,
                        t.text_faint,
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            ),
            setting(&t, "Fallback mode", hint_col.into(), mode_ctl, false,),
        ],
    )
}
