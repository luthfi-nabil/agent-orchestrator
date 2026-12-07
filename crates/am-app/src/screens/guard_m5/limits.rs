//! Guardrails screen part: limits (moved out of `guard_m5.rs`, M9-F01).

use super::*;
use iced::widget::{column, container, row};
use iced::{Alignment, Element, Length, Padding};

pub(super) fn limits_panel<'a>(
    app: &'a App,
    floor: &'a FloorSnapshot,
    g: &'a GuardData,
) -> Element<'a, Message> {
    let t = app.t;
    let mut lm = column![];
    if g.limits.is_empty() {
        lm = lm.push(
            container(label(
                "No provider reports usage limits for this floor.",
                TS_SM,
                t.text_faint,
            ))
            .padding(SP_4),
        );
    }
    for l in &g.limits {
        let block = match l.status {
            LimitStatus::Ok | LimitStatus::NoReading => limit_live_block(app, floor, l),
            _ => limit_na_row(&t, l),
        };
        lm = lm.push(block);
        lm = lm.push(hline(&t));
    }
    lm = lm.push(
        container(label(
            "Warn and pause marks are set per provider and apply to every folder: the limits belong to the account, not to this floor. At the pause mark every agent on that provider (Antigravity: on that model group) pauses after its running turn, in every open tab, until the window resets. A provider that reports no limits is never paused by the meter.",
            TS_XS,
            t.text_muted,
        ))
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill),
    );
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Usage limits", TS_LG, t.text),
                    grow(),
                    label(
                        "Each provider's own limit windows, read from its CLI without a model turn",
                        TS_XS,
                        t.text_muted
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center)
            ),
            lm
        ],
    )
}

pub(super) fn limit_live_block<'a>(
    app: &'a App,
    floor: &'a FloorSnapshot,
    l: &'a ProviderLimit,
) -> Element<'a, Message> {
    let t = app.t;
    let p = l.provider;
    let plan_tag = match &l.plan {
        Some(pl) => tag(pl.clone(), t.text_muted),
        None => tag("plan not reported", t.text_faint),
    };
    let status_tag: Element<'a, Message> = if l.status == LimitStatus::NoReading {
        tag("no reading yet", t.text_faint)
    } else if l.stale() {
        let mins = l.read_ago.unwrap_or(900) / 60;
        row![
            tag(format!("stale · read {mins} min ago"), t.warn),
            label("refreshing…", TS_XS, t.text_faint)
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center)
        .into()
    } else {
        tag("ok", t.ok)
    };
    let age_src = l.read_ago.map(|s| {
        let age = if s == 0 {
            "read just now".to_string()
        } else if s < 90 {
            format!("read {s} s ago")
        } else {
            format!("read {} min ago", s / 60)
        };
        match &l.source {
            Some(src) => format!("{age} · {src}"),
            None => age,
        }
    });
    let mut head = row![bold(p.name(), TS_SM, t.text), plan_tag, status_tag]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if let Some(a) = age_src {
        head = head.push(label(a, TS_XS, t.text_faint));
    }
    head = head
        .push(grow())
        .push(label("Warn at", TS_XS, t.text_muted))
        .push(pct_box(app, GuardField::LimitWarn(p), l.warn_pct))
        .push(label("%", TS_XS, t.text_faint))
        .push(label("Pause at", TS_XS, t.text_muted))
        .push(pct_box(app, GuardField::LimitPause(p), l.pause_pct))
        .push(label("%", TS_XS, t.text_faint))
        .push(btn_sm(
            &t,
            "↻ Refresh",
            Btn::Default,
            Some(Message::Guard(GuardCmd::RefreshLimits(p))),
        ));

    let mut body = column![head].spacing(SP_2);
    if l.status == LimitStatus::NoReading || l.windows.is_empty() {
        body = body.push(
            container(label(
                format!(
                    "No reading yet. The first one arrives when a {} agent finishes a reply, or press Refresh. Agents are not paused by the meter until a reading exists.",
                    p.name()
                ),
                TS_XS,
                t.text_muted,
            ))
            .padding(Padding::from([SP_2, SP_3]))
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_app, t.border, R_SM)),
        );
    } else {
        let mut last_group: Option<&str> = None;
        for w in &l.windows {
            if let Some(gp) = w.group.as_deref() {
                if last_group != Some(gp) {
                    last_group = Some(gp);
                    body = body.push(bold(gp.to_string(), TS_XS, t.text_muted));
                }
            }
            let paused_n = floor
                .agents
                .iter()
                .filter(|a| {
                    a.provider == p
                        && floor
                            .guard
                            .agent(&a.id)
                            .is_some_and(|ag| ag.pause.contains(&PauseReason::Limit))
                })
                .count();
            let reset_txt = match (w.used_pct >= l.pause_pct, &w.resets_at) {
                (true, Some(at)) => label(
                    format!("paused {} agent(s) · resets at {at}", paused_n.max(1)),
                    TS_XS,
                    t.danger,
                ),
                (true, None) => label(
                    format!("paused · resets in {}", w.resets_in),
                    TS_XS,
                    t.danger,
                ),
                (false, Some(at)) => label(
                    format!("resets in {} · {at}", w.resets_in),
                    TS_XS,
                    t.text_faint,
                ),
                (false, None) => label(format!("resets in {}", w.resets_in), TS_XS, t.text_faint),
            };
            let pct_col = if w.used_pct >= l.pause_pct {
                t.danger
            } else if w.used_pct >= l.warn_pct {
                t.warn
            } else {
                t.text
            };
            body = body.push(
                row![
                    container(label(w.window.clone(), TS_SM, t.text_muted))
                        .width(Length::Fixed(180.0)),
                    meter_at(&t, w.used_pct, l.warn_pct, l.pause_pct, 220.0),
                    container(mono(format!("{} %", w.used_pct), TS_XS, pct_col))
                        .width(Length::Fixed(48.0)),
                    reset_txt,
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            );
        }
    }
    container(body).padding(Padding::from([SP_3, SP_4])).into()
}

pub(super) fn limit_na_row<'a>(t: &Tokens, l: &'a ProviderLimit) -> Element<'a, Message> {
    let t = *t;
    let col = match l.status {
        LimitStatus::NotLoggedIn => t.warn,
        LimitStatus::Error => t.danger,
        _ => t.text_faint,
    };
    let act: Element<'a, Message> = match l.status {
        LimitStatus::NotLoggedIn => btn_sm(
            &t,
            "Log in →",
            Btn::Ghost,
            Some(Message::Nav(Screen::Providers)),
        ),
        LimitStatus::NotInstalled => btn_sm(
            &t,
            "Providers →",
            Btn::Ghost,
            Some(Message::Nav(Screen::Providers)),
        ),
        _ => row![].into(),
    };
    container(
        row![
            container(bold(l.provider.name(), TS_SM, t.text_muted)).width(Length::Fixed(120.0)),
            container(tag(l.status.chip_text(), col)).width(Length::Fixed(165.0)),
            label(l.status.why_text(l.provider), TS_XS, t.text_faint).width(Length::Fill),
            act,
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_4]))
    .into()
}

pub(super) fn floor_over_callout<'a>(t: &Tokens, g: &'a GuardData) -> Option<Element<'a, Message>> {
    let (u, l) = (g.floor_used?, g.floor_limit?);
    if u < l {
        return None;
    }
    let raise = l + l / 4;
    let msg = if g.period == BudgetPeriod::Daily {
        format!(
            "Floor budget crossed ({} / {} counted tokens today). Every agent on this floor is paused after its running turn. Raise the floor budget or wait for the daily reset at 00:00.",
            fmt_tokens(u),
            fmt_tokens(l)
        )
    } else {
        format!(
            "Floor budget crossed ({} / {} counted tokens in the last 5 hours). Every agent on this floor is paused after its running turn. Raise the floor budget, or wait: the pause clears by itself when use in the last 5 hours falls under the limit.",
            fmt_tokens(u),
            fmt_tokens(l)
        )
    };
    Some(callout(
        t,
        CalloutKind::Danger,
        "⏸",
        row![
            label(msg, TS_SM, t.text).width(Length::Fill),
            btn_sm(
                t,
                format!("Raise to {} and resume", fmt_tokens(raise)),
                Btn::Primary,
                Some(Message::Guard(GuardCmd::RaiseFloorAndResume(raise))),
            ),
            btn_sm(
                t,
                "Resume until the window clears",
                Btn::Default,
                Some(Message::Guard(GuardCmd::ResumeFloor)),
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    ))
}
