//! Guardrails screen part: budgets (moved out of `guard_m5.rs`, M9-F01).

use super::*;
use iced::widget::{column, container, row};
use iced::{Alignment, Element, Length, Padding};

pub(super) fn budgets_panel<'a>(
    app: &'a App,
    floor: &'a FloorSnapshot,
    g: &'a GuardData,
) -> Element<'a, Message> {
    let t = app.t;
    let used_meter: Element<'_, Message> = match (g.floor_used, g.floor_limit) {
        (Some(u), Some(l)) if l > 0 => {
            let pct = ((u * 100) / l).min(100) as u8;
            row![
                label(g.period.used_col(), TS_XS, t.text_faint),
                meter(&t, pct, 150.0),
                mono(
                    format!("{} / {} ({pct}%)", fmt_tokens(u), fmt_tokens(l)),
                    TS_XS,
                    t.text_muted
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center)
            .into()
        }
        _ => label("counted tokens n/a", TS_XS, t.text_faint).into(),
    };
    let period = segmented(
        &t,
        vec![
            ("Rolling 5 hours".to_string(), BudgetPeriod::Rolling5h),
            ("Daily, resets 00:00".to_string(), BudgetPeriod::Daily),
        ],
        g.period,
        |p| Message::Guard(GuardCmd::Period(p)),
    );
    let mut bt = column![
        container(label(
            "Counted: output and uncached input tokens. Cache reads are not counted.",
            TS_XS,
            t.text_muted
        ))
        .padding(Padding::from([SP_2, SP_4])),
        hline(&t),
        setting_row(
            &t,
            "Period",
            "How the token budgets below are measured. Stored in settings.json; usage is kept in log.jsonl so a restart does not zero the counter.",
            label("", TS_XS, t.text_faint).into(),
            period,
        ),
        hline(&t),
        setting_row(
            &t,
            format!("Floor budget {}", g.period.per()),
            "Sum of counted tokens across every agent on this floor, including temps.",
            used_meter,
            row![input_box(app, GuardField::FloorLimit, g.floor_limit, 120.0), label("tokens", TS_XS, t.text_faint)]
                .spacing(SP_1)
                .align_y(Alignment::Center)
                .into(),
        ),
        hline(&t),
        setting_row(
            &t,
            format!("Default budget per agent {}", g.period.per()),
            "Applies to each agent unless overridden in the table below. Temps use their spawn request's tokenCap when set.",
            label("", TS_XS, t.text_faint).into(),
            row![input_box(app, GuardField::AgentDefault, g.agent_default, 120.0), label("tokens", TS_XS, t.text_faint)]
                .spacing(SP_1)
                .align_y(Alignment::Center)
                .into(),
        ),
        hline(&t),
        setting_row(
            &t,
            "When a budget is crossed",
            format!(
                "At 80 % an event is logged. At 100 % the running turn finishes, then no new wakes are sent and the queue holds. If the orchestrator is paused, a card appears in Ask me and a banner shows at the top of the window. The pause clears by itself {}.",
                g.period.clears()
            ),
            label("", TS_XS, t.text_faint).into(),
            mono("Automatic · 80 % warn, 100 % pause", TS_XS, t.text_muted).into(),
        ),
        hline(&t),
    ];

    let mut tbl = column![row![
        th(&t, "AGENT", Length::FillPortion(20)),
        th(&t, "STATE", Length::FillPortion(15)),
        th(&t, g.period.used_col(), Length::FillPortion(28)),
        th(&t, "LIMIT FROM", Length::Fixed(165.0)),
        th(&t, "COST (EST.)", Length::Fixed(85.0)),
        th(&t, "", Length::Fixed(165.0)),
    ]
    .spacing(SP_2)
    .padding(Padding::from([6.0, SP_4]))];
    tbl = tbl.push(hline(&t));
    for a in floor.agents.iter().filter(|a| !a.is_archived()) {
        let ag = g.agent(&a.id).cloned().unwrap_or_default();
        tbl = tbl.push(budget_agent_row(app, g, a, &ag));
        tbl = tbl.push(hline(&t));
    }
    bt = bt.push(tbl);
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Token budgets", TS_LG, t.text),
                    grow(),
                    label(
                        format!(
                            "Counted from each CLI's own token figures · window: {}",
                            g.period.window_desc()
                        ),
                        TS_XS,
                        t.text_muted
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center)
            ),
            bt
        ],
    )
}

pub(super) fn budget_agent_row<'a>(
    app: &'a App,
    g: &'a GuardData,
    a: &'a AgentInfo,
    ag: &AgentGuard,
) -> Element<'a, Message> {
    let t = app.t;
    let pl = g.provider_limit(a.provider);
    let win = pl.and_then(|l| l.fullest(ag.limit_group.as_deref()));
    let lim_pct = ag.limit_pct.or_else(|| win.map(|w| w.used_pct));
    let warn_p = pl.map(|l| l.warn_pct).unwrap_or(g.limit_warn);
    let pause_p = pl.map(|l| l.pause_pct).unwrap_or(g.limit_pause);

    let (used_cell, src_label, has_tok_input): (Element<'a, Message>, &'static str, bool) =
        match (ag.counted, ag.budget_limit) {
            (Some(c), Some(l)) => {
                let src = if a.kind == AgentKind::Temp {
                    "tokenCap"
                } else if ag.limit_own {
                    "own"
                } else {
                    "default"
                };
                let cell = row![
                    meter(&t, ag.budget_pct().unwrap_or(0).min(100), 90.0),
                    mono(
                        format!("{} / {}", fmt_tokens(c), fmt_tokens(l)),
                        TS_XS,
                        t.text_muted
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center)
                .into();
                (cell, src, true)
            }
            _ if lim_pct.is_some() => {
                let pct = lim_pct.unwrap_or(0);
                let w_lbl = match (&ag.limit_group, win) {
                    (Some(gp), Some(w)) => format!("{gp} · {} {pct} %", w.short_name()),
                    (None, Some(w)) => format!("{} {pct} %", w.short_name()),
                    (Some(gp), None) => format!("{gp} · {pct} %"),
                    (None, None) => format!("5h {pct} %"),
                };
                let cell = row![
                    meter_at(&t, pct, warn_p, pause_p, 70.0),
                    mono(w_lbl, TS_XS, t.text_muted),
                    tag("budgeted by limits meter", t.text_muted),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center)
                .into();
                (cell, "meter", false)
            }
            _ => {
                let cell = row![
                    tag("not budgeted", t.text_faint),
                    label("no token figures, no limit reading", TS_XS, t.text_faint),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center)
                .into();
                (cell, "—", false)
            }
        };

    let limit_from: Element<'a, Message> = if has_tok_input {
        row![
            container(tag(src_label, t.text_muted)).width(Length::Fixed(58.0)),
            input_box(app, GuardField::Agent(a.id.clone()), ag.budget_limit, 96.0),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center)
        .into()
    } else {
        row![
            tag(src_label, t.text_faint),
            mono("n/a", TS_XS, t.text_faint)
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center)
        .into()
    };

    let mut name_col = row![avatar(&t, a, 20.0), bold(a.name.clone(), TS_SM, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if a.kind == AgentKind::Lead {
        name_col = name_col.push(tag("orchestrator", t.accent));
    } else if a.kind == AgentKind::Temp {
        name_col = name_col.push(tag("temp", t.kind_temp));
    }
    let cost: Element<'a, Message> = match a.cost_usd {
        Some(c) => mono(format!("${c:.2}"), TS_SM, t.text).into(),
        None => mono("n/a", TS_SM, t.text_faint).into(),
    };
    let mut act = row![].spacing(SP_1).align_y(Alignment::Center);
    if ag.pause.contains(&PauseReason::Limit) {
        if let Some(at) = ag
            .resumes_at
            .as_deref()
            .or_else(|| win.and_then(|w| w.resets_at.as_deref()))
        {
            act = act.push(label(format!("resumes {at}"), TS_XS, t.text_faint));
        }
        act = act.push(btn_sm(
            &t,
            "Resume anyway",
            Btn::Default,
            Some(Message::ResumeAsk(a.id.clone())),
        ));
    } else if ag.pause.contains(&PauseReason::Budget) {
        act = act.push(btn_sm(
            &t,
            "Resume…",
            Btn::Primary,
            Some(Message::ResumeAsk(a.id.clone())),
        ));
    }
    act = act.push(btn_sm(
        &t,
        "▣",
        Btn::Ghost,
        Some(Message::TermOpen(a.id.clone())),
    ));

    row![
        container(name_col).width(Length::FillPortion(20)),
        container(pause_chip(&t, a, Some(ag))).width(Length::FillPortion(15)),
        container(used_cell).width(Length::FillPortion(28)),
        container(limit_from).width(Length::Fixed(165.0)),
        container(cost).width(Length::Fixed(85.0)),
        container(act).width(Length::Fixed(165.0)),
    ]
    .spacing(SP_2)
    .padding(Padding::from([6.0, SP_4]))
    .align_y(Alignment::Center)
    .into()
}
