//! Guardrails screen part: breaker (moved out of `guard_m5.rs`, M9-F01).

use super::*;
use iced::widget::{button, column, container, row};
use iced::{Alignment, Color, Element, Length, Padding};

pub(super) fn breaker_panel<'a>(
    app: &'a App,
    floor: &'a FloorSnapshot,
    g: &'a GuardData,
) -> Element<'a, Message> {
    let t = app.t;
    let level_box = |lvl: &'static str, text_: &'static str, col: Color| {
        container(column![bold(lvl, TS_SM, col), label(text_, TS_XS, t.text_muted)].spacing(2))
            .padding(SP_3)
            .width(Length::FillPortion(1))
            .style(move |_| boxed(t.bg_app, t.border, R_MD))
    };
    let levels = row![
        level_box(
            "steer",
            "First trip. A Circuit breaker: steer message, delivered at once, also in the middle of a turn.",
            t.warn
        ),
        label("→", TS_LG, t.text_faint),
        level_box(
            "constrain",
            "Trips again. Message, and the agent's queue holds everything except items from you and the orchestrator.",
            t.danger
        ),
        label("→", TS_LG, t.text_faint),
        level_box(
            "stop",
            "Trips again. The process is ended; the agent shows stopped until you restart it.",
            t.danger
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let r = g.rules;
    let mut br = column![
        container(levels).padding(SP_4),
        hline(&t),
        row![
            th(&t, "RULE", Length::Fixed(110.0)),
            th(&t, "TRIPS WHEN", Length::FillPortion(36)),
            th(&t, "THRESHOLD", Length::Fixed(230.0)),
            th(&t, "COVERS", Length::FillPortion(22)),
        ]
        .spacing(SP_3)
        .padding(Padding::from([6.0, SP_4])),
        hline(&t),
        breaker_rule_row(
            &t,
            "Loop",
            "The same tool with the same input this many times in a row.",
            row![stepper(&t, RuleKey::Loop, r.loop_n, 2), label("in a row", TS_XS, t.text_faint)]
                .spacing(SP_2)
                .align_y(Alignment::Center)
                .into(),
            "Claude Code",
            Some("needs tool hooks"),
        ),
        hline(&t),
        breaker_rule_row(
            &t,
            "Storm",
            "This many failed tool calls within 10 minutes.",
            row![stepper(&t, RuleKey::Storm, r.storm_n, 2), label("in 10 min", TS_XS, t.text_faint)]
                .spacing(SP_2)
                .align_y(Alignment::Center)
                .into(),
            "Claude Code",
            Some("needs tool hooks"),
        ),
        hline(&t),
        breaker_rule_row(
            &t,
            "Repeat",
            "The same outbox message (same to, act, subject, body) in 10 minutes, or the same screen text at the end of N turns in a row.",
            column![
                row![stepper(&t, RuleKey::Repeat, r.repeat_n, 2), label("messages in 10 min", TS_XS, t.text_faint)]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                row![stepper(&t, RuleKey::RepeatTurns, r.repeat_turns_n, 2), label("turns in a row", TS_XS, t.text_faint)]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
            ]
            .spacing(4)
            .into(),
            "All providers",
            None,
        ),
        hline(&t),
        breaker_rule_row(
            &t,
            "Spend",
            "More than this many counted tokens by one agent within 10 minutes.",
            row![input_box(app, GuardField::Spend, Some(r.spend_tokens), 100.0), label("per 10 min", TS_XS, t.text_faint)]
                .spacing(SP_2)
                .align_y(Alignment::Center)
                .into(),
            "Providers with token figures",
            Some("Claude Code; OpenCode best effort"),
        ),
        hline(&t),
        breaker_rule_row(
            &t,
            "Ping-pong",
            "Messages in 10 minutes between the same two agents, none with in_reply_to (notes not counted). Both agents trip.",
            row![stepper(&t, RuleKey::PingPong, r.pingpong_n, 2), label("messages in 10 min", TS_XS, t.text_faint)]
                .spacing(SP_2)
                .align_y(Alignment::Center)
                .into(),
            "All providers",
            None,
        ),
        hline(&t),
    ];

    br = br.push(
        row![
            th(&t, "AGENT", Length::FillPortion(16)),
            th(&t, "LEVEL", Length::FillPortion(11)),
            th(&t, "RULE", Length::FillPortion(10)),
            th(&t, "WHY IT TRIPPED", Length::FillPortion(34)),
            th(&t, "SINCE", Length::Fixed(60.0)),
            th(&t, "", Length::Fixed(195.0)),
        ]
        .spacing(SP_2)
        .padding(Padding::from([6.0, SP_4])),
    );
    br = br.push(hline(&t));
    for a in floor.agents.iter().filter(|a| !a.is_archived()) {
        let ag = g.agent(&a.id).cloned().unwrap_or_default();
        let tripped = ag.level != BreakerLevel::None;
        let mut acts = row![btn_sm(
            &t,
            "▣",
            Btn::Ghost,
            Some(Message::TermOpen(a.id.clone()))
        )]
        .spacing(SP_1);
        if ag.level == BreakerLevel::Stop {
            acts = acts.push(btn_sm(
                &t,
                "Restart",
                Btn::Primary,
                Some(Message::Restart(a.id.clone())),
            ));
        } else if tripped {
            acts = acts.push(btn_sm(
                &t,
                "Reset level",
                Btn::Default,
                Some(Message::Guard(GuardCmd::ResetBreaker(a.id.clone()))),
            ));
        }
        if tripped {
            acts = acts.push(btn_sm(&t, "Log", Btn::Ghost, Some(Message::LogGuardrails)));
        }
        br = br.push(
            row![
                container(
                    row![avatar(&t, a, 20.0), bold(a.name.clone(), TS_SM, t.text)]
                        .spacing(SP_2)
                        .align_y(Alignment::Center)
                )
                .width(Length::FillPortion(16)),
                container(breaker_chip(&t, ag.level)).width(Length::FillPortion(11)),
                container(mono(
                    ag.trip_rule.clone().unwrap_or_else(|| "—".into()),
                    TS_XS,
                    t.text_muted
                ))
                .width(Length::FillPortion(10)),
                container(label(
                    ag.trip_why.clone().unwrap_or_else(|| "no trips".into()),
                    TS_XS,
                    if tripped { t.text_muted } else { t.text_faint },
                ))
                .width(Length::FillPortion(34)),
                container(mono(
                    ag.trip_since.clone().unwrap_or_else(|| "—".into()),
                    TS_XS,
                    t.text_faint
                ))
                .width(Length::Fixed(60.0)),
                container(acts).width(Length::Fixed(195.0)),
            ]
            .spacing(SP_2)
            .padding(Padding::from([5.0, SP_4]))
            .align_y(Alignment::Center),
        );
        br = br.push(hline(&t));
    }
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Circuit breaker", TS_LG, t.text),
                    grow(),
                    label("Spots agents that are stuck or overspending · drops one level after 30 quiet minutes", TS_XS, t.text_muted),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center)
            ),
            br
        ],
    )
}

pub(super) fn breaker_rule_row<'a>(
    t: &Tokens,
    rule: &'static str,
    when: &'static str,
    threshold: Element<'a, Message>,
    covers_tag: &'static str,
    covers_note: Option<&'static str>,
) -> Element<'a, Message> {
    let t = *t;
    let mut cov = row![tag(covers_tag, t.text_muted)]
        .spacing(SP_1)
        .align_y(Alignment::Center);
    if let Some(n) = covers_note {
        cov = cov.push(label(n, TS_XS, t.text_faint));
    }
    container(
        row![
            container(bold(rule, TS_SM, t.text)).width(Length::Fixed(110.0)),
            container(label(when, TS_XS, t.text_muted)).width(Length::FillPortion(36)),
            container(threshold).width(Length::Fixed(230.0)),
            container(cov).width(Length::FillPortion(22)),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_4]))
    .into()
}

pub(super) fn trips_panel<'a>(t: &Tokens, g: &'a GuardData) -> Element<'a, Message> {
    let t = *t;
    let mut tr = column![row![
        th(&t, "TIME", Length::Fixed(64.0)),
        th(&t, "AGENT", Length::FillPortion(14)),
        th(&t, "LEVEL", Length::FillPortion(10)),
        th(&t, "RULE", Length::FillPortion(10)),
        th(&t, "DETAIL", Length::FillPortion(40)),
    ]
    .spacing(SP_2)
    .padding(Padding::from([6.0, SP_4]))];
    tr = tr.push(hline(&t));
    if g.trips.is_empty() {
        tr = tr.push(container(label("No trips yet.", TS_SM, t.text_faint)).padding(SP_4));
    }
    for x in g.trips.iter().take(8) {
        tr = tr.push(
            row![
                container(mono(x.time.clone(), TS_XS, t.text_faint)).width(Length::Fixed(64.0)),
                container(label(x.agent.clone(), TS_SM, t.text)).width(Length::FillPortion(14)),
                container(breaker_chip(&t, x.level)).width(Length::FillPortion(10)),
                container(mono(x.rule.clone(), TS_XS, t.text_muted)).width(Length::FillPortion(10)),
                container(label(x.detail.clone(), TS_SM, t.text_muted))
                    .width(Length::FillPortion(40)),
            ]
            .spacing(SP_2)
            .padding(Padding::from([5.0, SP_4])),
        );
    }
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Recent trips", TS_LG, t.text),
                    grow(),
                    button(label("All in event log →", TS_SM, t.accent))
                        .padding(0)
                        .style(move |_, _| button::Style {
                            text_color: t.accent,
                            ..Default::default()
                        })
                        .on_press(Message::LogGuardrails),
                ]
                .align_y(Alignment::Center)
            ),
            tr
        ],
    )
}
