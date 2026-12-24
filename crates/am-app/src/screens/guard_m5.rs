//! S7 Guardrails, milestone 5 sections (M5-F01 / M5-D02; mockup: design/guardrails.html):
//! usage-limits meter, token budgets with counted tokens and a budget period, the circuit breaker
//! (rules with Covers column, per-agent level, reset and restart), recent trips, resume dialog,
//! and the orchestrator guardrail banner. Plan section 3.9.

use std::collections::HashMap;

use iced::widget::{column, container, progress_bar, row};
use iced::{border, Alignment, Border, Element, Length, Padding};

use crate::app::{App, Message, Screen};
use crate::model::*;
use crate::screens::fleet::{breaker_chip, pause_chip};
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

/// Number fields of the screen that are typed and applied on Enter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GuardField {
    FloorLimit,
    AgentDefault,
    Spend,
    Agent(String),
    LimitWarn(Provider),
    LimitPause(Provider),
}

/// Text typed into the number boxes (the engine's value shows while a box is untouched).
#[derive(Debug, Default)]
pub struct GuardUi {
    pub drafts: HashMap<GuardField, String>,
    /// M23c: custom auto-sleep minutes input active & current draft.
    pub sleep_custom: bool,
    pub sleep_custom_draft: String,
}

/// "2 000 000", "400k", "2.5M", "80_000" → tokens. `None` when it is not a positive number.
pub fn parse_tokens(s: &str) -> Option<u64> {
    let t: String = s
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_' && *c != ',')
        .collect::<String>()
        .to_lowercase();
    if t.is_empty() {
        return None;
    }
    let (num, mult) = match t.chars().last()? {
        'k' => (&t[..t.len() - 1], 1_000.0),
        'm' => (&t[..t.len() - 1], 1_000_000.0),
        _ => (t.as_str(), 1.0),
    };
    let v: f64 = num.parse().ok()?;
    (v > 0.0 && v.is_finite()).then(|| (v * mult).round() as u64)
}

/// "80", "90%" → percentage in `1..=100`.
pub fn parse_pct(s: &str) -> Option<u8> {
    let clean = s.trim().trim_end_matches('%').trim();
    let v: u8 = clean.parse().ok()?;
    (1..=100).contains(&v).then_some(v)
}

/// 2000000 → "2 000 000".
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out.chars().rev().collect()
}

fn input_box<'a>(
    app: &'a App,
    field: GuardField,
    current: Option<u64>,
    w: f32,
) -> Element<'a, Message> {
    let t = app.t;
    let shown = app
        .guard_ui
        .drafts
        .get(&field)
        .cloned()
        .unwrap_or_else(|| current.map(group_digits).unwrap_or_default());
    let bad = app
        .guard_ui
        .drafts
        .get(&field)
        .is_some_and(|d| parse_tokens(d).is_none());
    let f2 = field.clone();
    undo_input(
        UndoKey::new("guard.tokens", app.undo_scope(&format!("{field:?}"))),
        "n/a",
        &shown,
        move |v| Message::GuardDraft(f2.clone(), v),
    )
    .on_submit(Message::GuardCommit(field))
    .size(TS_SM)
    .padding(Padding::from([4.0, SP_2]))
    .width(Length::Fixed(w))
    .style(move |_, s| input_style(&t, s, bad))
    .into()
}

fn pct_box<'a>(app: &'a App, field: GuardField, current: u8) -> Element<'a, Message> {
    let t = app.t;
    let shown = app
        .guard_ui
        .drafts
        .get(&field)
        .cloned()
        .unwrap_or_else(|| current.to_string());
    let bad = app
        .guard_ui
        .drafts
        .get(&field)
        .is_some_and(|d| parse_pct(d).is_none());
    let f2 = field.clone();
    undo_input(
        UndoKey::new("guard.pct", app.undo_scope(&format!("{field:?}"))),
        "80",
        &shown,
        move |v| Message::GuardDraft(f2.clone(), v),
    )
    .on_submit(Message::GuardCommit(field))
    .size(TS_XS)
    .padding(Padding::from([3.0, 6.0]))
    .width(Length::Fixed(44.0))
    .style(move |_, s| input_style(&t, s, bad))
    .into()
}

pub fn meter_at<'a>(
    t: &Tokens,
    pct: u8,
    warn_pct: u8,
    pause_pct: u8,
    width: f32,
) -> Element<'a, Message> {
    let t = *t;
    let bar = if pct >= pause_pct {
        t.danger
    } else if pct >= warn_pct {
        t.warn
    } else {
        t.ok
    };
    let (track, line) = (t.bg_raised, t.border);
    progress_bar(0.0..=100.0, pct.min(100) as f32)
        .length(Length::Fixed(width))
        .girth(Length::Fixed(6.0))
        .style(move |_| progress_bar::Style {
            background: iced::Background::Color(track),
            bar: iced::Background::Color(bar),
            border: Border {
                color: line,
                width: 1.0,
                radius: border::radius(R_PILL),
            },
        })
        .into()
}

fn stepper<'a>(t: &Tokens, key: RuleKey, value: u32, min: u32) -> Element<'a, Message> {
    row![
        btn_sm(
            t,
            "−",
            Btn::Default,
            (value > min).then_some(Message::GuardStep(key, -1))
        ),
        container(bold(value.to_string(), TS_MD, t.text))
            .width(Length::Fixed(32.0))
            .center_x(Length::Fixed(32.0)),
        btn_sm(t, "+", Btn::Default, Some(Message::GuardStep(key, 1))),
    ]
    .spacing(SP_1)
    .align_y(Alignment::Center)
    .into()
}

fn setting_row<'a>(
    t: &Tokens,
    title: impl Into<String>,
    hint: impl Into<String>,
    extra: Element<'a, Message>,
    control: Element<'a, Message>,
) -> Element<'a, Message> {
    let (title, hint) = (title.into(), hint.into());
    container(
        row![
            column![
                bold(title, TS_SM, t.text),
                label(hint, TS_XS, t.text_muted),
                extra
            ]
            .spacing(2)
            .width(Length::Fill),
            control
        ]
        .spacing(SP_4)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_4]))
    .into()
}

fn th<'a>(t: &Tokens, s: impl Into<String>, w: Length) -> Element<'a, Message> {
    container(label(s.into(), TS_XS, t.text_faint).font(UI_BOLD))
        .width(w)
        .into()
}

/// The milestone 5 panels, in M5-D02 page order: Usage limits → Floor-over callout → Token budgets
/// → Circuit breaker → Recent trips.
pub fn sections(app: &App) -> Vec<Element<'_, Message>> {
    let t = app.t;
    let Some(floor) = app.floor.as_ref() else {
        return vec![];
    };
    let g = &floor.guard;
    let mut out: Vec<Element<'_, Message>> = vec![];

    if !g.live {
        out.push(callout(
            &t,
            CalloutKind::Info,
            "i",
            label(
                "Budgets, usage limits and breaker levels come from the engine's guardrails. Until they are reported every figure shows n/a and the controls change nothing.",
                TS_SM,
                t.text,
            ),
        ));
    }

    out.push(limits_panel(app, floor, g));
    if let Some(c) = floor_over_callout(&t, g) {
        out.push(c);
    }
    out.push(budgets_panel(app, floor, g));
    out.push(breaker_panel(app, floor, g));
    out.push(trips_panel(&t, g));
    out
}

/// "Resume…" dialog for a budget or limit pause (M5-D02).
pub fn resume_dialog<'a>(app: &'a App, agent: &str) -> Element<'a, Message> {
    let t = app.t;
    let floor = app.floor.as_ref();
    let name = floor
        .and_then(|f| f.agents.iter().find(|a| a.id == agent))
        .map(|a| a.name.clone())
        .unwrap_or_else(|| agent.to_string());
    let period = floor
        .map(|f| f.guard.period)
        .unwrap_or(BudgetPeriod::Rolling5h);
    let ag = floor
        .and_then(|f| f.guard.agent(agent))
        .cloned()
        .unwrap_or_default();
    let by_limit = ag.pause.contains(&PauseReason::Limit);

    let mut actions =
        row![btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal))].spacing(SP_2);
    let body: Element<'a, Message> = if by_limit {
        actions = actions.push(btn(
            &t,
            "Resume anyway",
            Btn::Primary,
            Some(Message::ResumeNow(agent.to_string())),
        ));
        column![
            label(
                format!("{name} is paused because its provider's usage window reached the pause mark."),
                TS_SM,
                t.text_muted
            ),
            callout(
                &t,
                CalloutKind::Warn,
                "⚠",
                label(
                    format!("Resume anyway lets {name} work until the window resets. The provider may refuse requests in the meantime."),
                    TS_SM,
                    t.text,
                ),
            ),
        ]
        .spacing(SP_3)
        .into()
    } else {
        let l = ag.budget_limit.unwrap_or(20_000);
        let raised = l + l / 2;
        actions = actions
            .push(btn(
                &t,
                format!("Raise to {} and resume", fmt_tokens(raised)),
                Btn::Primary,
                Some(Message::ResumeRaise(agent.to_string(), raised)),
            ))
            .push(btn(
                &t,
                "Resume until the window clears",
                Btn::Default,
                Some(Message::ResumeNow(agent.to_string())),
            ));
        let when = if period == BudgetPeriod::Daily {
            "today"
        } else {
            "in the last 5 hours"
        };
        column![
            label(
                format!(
                    "{name} has used {} of its {} counted-token budget {when}.",
                    ag.counted.map(fmt_tokens).unwrap_or_else(|| "all".into()),
                    fmt_tokens(l)
                ),
                TS_SM,
                t.text_muted
            ),
            label(
                format!("• Raise this agent's limit {} so it can keep working within a higher cap.", period.per()),
                TS_XS,
                t.text_muted
            ),
            label(
                format!("• Resume until the window clears lets it work without raising the limit; the pause will not trigger again {}.", period.clears()),
                TS_XS,
                t.text_muted
            ),
        ]
        .spacing(SP_2)
        .into()
    };

    container(column![bold(format!("Resume {name}"), TS_LG, t.text), body, actions].spacing(SP_3))
        .padding(SP_5)
        .width(Length::Fixed(540.0))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
        .into()
}

/// Banner at the top of every screen when the orchestrator is paused or stopped by a guardrail (F8.5).
pub fn banner<'a>(app: &'a App) -> Option<Element<'a, Message>> {
    let t = app.t;
    let g = &app.floor.as_ref()?.guard;
    let b = g.banner.as_ref()?;
    let r_low = b.reason.to_lowercase();
    let is_stop = r_low.contains("stop") || r_low.contains("breaker");
    let is_limit = r_low.contains("limit");

    let (icon, head, sub, bg, border) = if is_stop {
        (
            "⛨",
            "The orchestrator is stopped: circuit breaker.".to_string(),
            "The floor is quiet until you choose.".to_string(),
            t.danger_weak,
            t.danger,
        )
    } else if is_limit {
        let h = if r_low == "limit" {
            "The orchestrator is paused: Claude Code 5 hour limit at 92 %.".to_string()
        } else {
            format!("The orchestrator is paused: {}.", b.reason)
        };
        (
            "⏸",
            h,
            "The floor is quiet until you choose.".to_string(),
            t.state_paused_weak,
            t.warn,
        )
    } else {
        (
            "⏸",
            "The orchestrator is paused: token budget used up.".to_string(),
            format!(
                "The floor is quiet until you choose. Clears by itself {}.",
                g.period.clears()
            ),
            t.state_paused_weak,
            t.warn,
        )
    };

    let mut opts = row![].spacing(SP_2).align_y(Alignment::Center);
    for (i, o) in b.options.iter().enumerate() {
        opts = opts.push(btn_sm(
            &t,
            o.clone(),
            if i == 0 { Btn::Primary } else { Btn::Default },
            Some(Message::Guard(GuardCmd::BannerAnswer(i))),
        ));
    }
    let ask_lbl = match &b.card {
        Some(c) => format!("Open in Ask me · {c} →"),
        None => "Open in Ask me →".to_string(),
    };
    opts = opts.push(btn_sm(
        &t,
        ask_lbl,
        Btn::Ghost,
        Some(Message::Nav(Screen::Ask)),
    ));

    let mut text_col = column![
        row![bold(head, TS_SM, t.text), label(sub, TS_XS, t.text_muted)]
            .spacing(SP_2)
            .align_y(Alignment::Center)
    ]
    .spacing(SP_1)
    .width(Length::Fill);

    if is_limit && g.lead_limit_fallback == LeadLimitFallback::Automatic {
        if let Some(status) = &g.lead_fallback_status {
            text_col = text_col.push(
                row![
                    label(format!("⚠ {status}"), TS_XS, t.warn),
                    btn_sm(
                        &t,
                        "Edit workflow file →",
                        Btn::Ghost,
                        Some(Message::Nav(Screen::Workflow)),
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            );
        }
    }

    Some(
        container(
            row![label(icon, TS_MD, border), text_col, opts]
                .spacing(SP_3)
                .align_y(Alignment::Center),
        )
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| boxed(bg, border, 0.0))
        .into(),
    )
}

mod breaker;
mod budgets;
mod limits;
#[cfg(test)]
mod tests;
use breaker::*;
use budgets::*;
use limits::*;
