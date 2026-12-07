//! Usage: what each provider's subscription has used and has left. One compact panel inside the
//! Providers screen and a separate window (opened with the Usage button) that shows the same
//! data live. Data is the guardrails' limits (`FloorSnapshot::guard.limits`, read by the engine
//! from each CLI) plus the tokens and cost estimate the front floor's agents report. Nothing here
//! talks to the engine.

use iced::widget::{column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::screens::guard_m5::meter_at;
use crate::theme::*;
use crate::ui::*;

/// One limit window of a provider.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowRow {
    /// Antigravity model group.
    pub group: Option<String>,
    /// "5h", "weekly", ...
    pub name: String,
    pub used: u8,
    /// `100 - used`, never below 0.
    pub left: u8,
    pub resets_in: String,
    pub resets_at: Option<String>,
}

/// What the reading of a provider is.
#[derive(Debug, Clone, PartialEq)]
pub enum UsageState {
    /// A fresh reading.
    Live,
    /// A reading older than 15 minutes (minutes old); the numbers are shown but marked.
    Stale(u64),
    /// The CLI reports limits but there is no reading yet.
    NoReading,
    /// No figures: the reason, e.g. "not logged in".
    Na(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderUsage {
    pub provider: Provider,
    pub plan: Option<String>,
    pub state: UsageState,
    pub windows: Vec<WindowRow>,
    pub warn_pct: u8,
    pub pause_pct: u8,
    /// Tokens the front floor's agents of this provider report; `None` when none reports any.
    pub tokens: Option<u64>,
    /// Cost estimate of the same agents; `None` when none reports one.
    pub cost: Option<f64>,
    pub agents: usize,
}

impl ProviderUsage {
    /// The window with the most use, for the compact line.
    pub fn fullest(&self) -> Option<&WindowRow> {
        self.windows.iter().max_by_key(|w| w.used)
    }
}

fn na_reason(s: LimitStatus) -> &'static str {
    match s {
        LimitStatus::NotLoggedIn => "n/a · not logged in",
        LimitStatus::NotInstalled => "n/a · not installed",
        LimitStatus::Error => "n/a · the last reading failed",
        _ => "n/a · this CLI reports no usage limits",
    }
}

/// Every provider the app knows, in the Providers screen's order, with its windows and the
/// tokens and cost of the front floor's agents on it.
pub fn collect(app: &App) -> Vec<ProviderUsage> {
    let limits: &[ProviderLimit] = app.floor.as_ref().map_or(&[], |f| &f.guard.limits);
    let agents: &[AgentInfo] = app.floor.as_ref().map_or(&[], |f| &f.agents);
    app.providers
        .iter()
        .map(|info| {
            let p = info.cfg.provider;
            let mine: Vec<&AgentInfo> = agents.iter().filter(|a| a.provider == p).collect();
            let tokens = mine
                .iter()
                .filter_map(|a| a.tokens)
                .fold(None, |s: Option<u64>, n| Some(s.unwrap_or(0) + n));
            let cost = mine
                .iter()
                .filter_map(|a| a.cost_usd)
                .fold(None, |s: Option<f64>, c| Some(s.unwrap_or(0.0) + c));
            let lim = limits.iter().find(|l| l.provider == p);
            let (state, windows, plan, warn, pause) = match lim {
                None => (
                    UsageState::Na("n/a · no reading for this provider"),
                    vec![],
                    None,
                    app.floor.as_ref().map_or(80, |f| f.guard.limit_warn),
                    app.floor.as_ref().map_or(90, |f| f.guard.limit_pause),
                ),
                Some(l) => {
                    let windows: Vec<WindowRow> = l
                        .windows
                        .iter()
                        .map(|w| WindowRow {
                            group: w.group.clone(),
                            name: w.window.clone(),
                            used: w.used_pct.min(100),
                            left: 100u8.saturating_sub(w.used_pct.min(100)),
                            resets_in: w.resets_in.clone(),
                            resets_at: w.resets_at.clone(),
                        })
                        .collect();
                    let state = match l.status {
                        LimitStatus::Ok if windows.is_empty() => UsageState::NoReading,
                        LimitStatus::Ok if l.stale() => {
                            UsageState::Stale(l.read_ago.unwrap_or(900) / 60)
                        }
                        LimitStatus::Ok => UsageState::Live,
                        LimitStatus::NoReading => UsageState::NoReading,
                        other => UsageState::Na(na_reason(other)),
                    };
                    // A failed or missing reading shows no bars: never a made-up "0 %".
                    let windows = match state {
                        UsageState::Live | UsageState::Stale(_) => windows,
                        _ => vec![],
                    };
                    (state, windows, l.plan.clone(), l.warn_pct, l.pause_pct)
                }
            };
            ProviderUsage {
                provider: p,
                plan,
                state,
                windows,
                warn_pct: warn,
                pause_pct: pause,
                tokens,
                cost,
                agents: mine.len(),
            }
        })
        .collect()
}

fn used_color(t: &Tokens, u: &ProviderUsage, used: u8) -> iced::Color {
    if used >= u.pause_pct {
        t.danger
    } else if used >= u.warn_pct {
        t.warn
    } else {
        t.text
    }
}

fn state_tag<'a>(t: &Tokens, u: &ProviderUsage) -> Element<'a, Message> {
    match &u.state {
        UsageState::Live => tag("live", t.ok),
        UsageState::Stale(m) => tag(format!("stale · read {m} min ago"), t.warn),
        UsageState::NoReading => tag("no reading yet", t.text_faint),
        UsageState::Na(_) => tag("n/a", t.text_faint),
    }
}

/// Tokens and cost line of a provider; the figures are the agents' own reports.
pub fn totals_text(u: &ProviderUsage) -> String {
    match (u.tokens, u.cost) {
        (None, None) => "no token figures (this CLI reports none)".to_string(),
        (tok, cost) => {
            let tok = tok.map_or("n/a".to_string(), fmt_tokens);
            let cost = cost.map_or("n/a".to_string(), |c| format!("${c:.2} est."));
            format!("{tok} tokens · {cost}")
        }
    }
}

/// The compact panel in the Providers screen: one line per provider and a Usage button.
pub fn compact<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let mut body = column![].spacing(0);
    for u in collect(app) {
        let line: Element<'a, Message> = match (&u.state, u.fullest()) {
            (UsageState::Na(why), _) => label(*why, TS_XS, t.text_faint).into(),
            (UsageState::NoReading, _) => label("no reading yet", TS_XS, t.text_faint).into(),
            (_, Some(w)) => {
                // One line: the fullest window; the rest is in the Usage window.
                let more = u.windows.len() - 1;
                let name = match &w.group {
                    Some(g) => format!("{g} {}", w.name),
                    None => w.name.clone(),
                };
                let mut text = format!("{name}: {}% used · {}% left", w.used, w.left);
                if more > 0 {
                    text.push_str(&format!("  (fullest of {} windows)", more + 1));
                }
                label(ellipsize(&text, 90), TS_XS, used_color(&t, &u, w.used)).into()
            }
            _ => label("n/a", TS_XS, t.text_faint).into(),
        };
        body = body.push(
            container(
                row![
                    container(bold(u.provider.name(), TS_SM, t.text)).width(Length::Fixed(130.0)),
                    container(state_tag(&t, &u)).width(Length::Fixed(190.0)),
                    container(line).width(Length::Fill).clip(true),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([SP_2, SP_4])),
        );
        body = body.push(hline(&t));
    }
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Usage", TS_MD, t.text),
                    label(
                        "used and remaining per limit window, read from each CLI",
                        TS_XS,
                        t.text_faint
                    ),
                    grow(),
                    btn_sm(
                        &t,
                        if app.usage_win.is_some() {
                            "⧉ Usage window is open"
                        } else {
                            "⧉ Usage"
                        },
                        Btn::Default,
                        Some(Message::UsageOpen),
                    ),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center)
            ),
            body,
        ],
    )
}

fn window_line<'a>(t: &Tokens, u: &ProviderUsage, w: &WindowRow) -> Element<'a, Message> {
    let t = *t;
    // The group (Antigravity) is the heading above its windows.
    let name = w.name.clone();
    let reset = match &w.resets_at {
        Some(at) => format!("resets in {} · {at}", w.resets_in),
        None => format!("resets in {}", w.resets_in),
    };
    let col = used_color(&t, u, w.used);
    row![
        container(label(name, TS_SM, t.text_muted))
            .width(Length::Fixed(170.0))
            .clip(true),
        meter_at(&t, w.used, u.warn_pct, u.pause_pct, 200.0),
        container(mono(format!("{:>3}% used", w.used), TS_XS, col)).width(Length::Fixed(80.0)),
        container(mono(format!("{:>3}% left", w.left), TS_XS, t.text)).width(Length::Fixed(80.0)),
        container(label(reset, TS_XS, t.text_faint))
            .width(Length::Fill)
            .clip(true),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .into()
}

fn provider_block<'a>(t: &Tokens, u: &ProviderUsage) -> Element<'a, Message> {
    let t = *t;
    let plan = match &u.plan {
        Some(p) => tag(p.clone(), t.text_muted),
        None => tag("plan not reported", t.text_faint),
    };
    let mut head = row![
        bold(u.provider.name(), TS_MD, t.text),
        plan,
        state_tag(&t, u)
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    head = head
        .push(grow())
        .push(label(format!("{} agent(s)", u.agents), TS_XS, t.text_faint));
    let mut body = column![head].spacing(SP_2);
    match &u.state {
        UsageState::Na(why) => body = body.push(label(*why, TS_SM, t.text_faint)),
        UsageState::NoReading => {
            body = body.push(label(
                "No reading yet. It arrives when an agent of this provider finishes a reply, or press Refresh on the Guardrails screen.",
                TS_XS,
                t.text_muted,
            ));
        }
        _ => {
            let mut last: Option<&str> = None;
            for w in &u.windows {
                if let Some(g) = w.group.as_deref() {
                    if last != Some(g) {
                        last = Some(g);
                        body = body.push(bold(g.to_string(), TS_XS, t.text_muted));
                    }
                }
                body = body.push(window_line(&t, u, w));
            }
        }
    }
    body = body.push(label(
        format!("Front folder · {}", totals_text(u)),
        TS_XS,
        t.text_muted,
    ));
    container(body)
        .padding(Padding::from([SP_3, SP_4]))
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_surface, t.border, R_MD))
        .into()
}

/// Contents of the usage window.
pub fn window<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let all = collect(app);
    let mut list = column![].spacing(SP_3);
    for u in &all {
        list = list.push(provider_block(&t, u));
    }
    if all.is_empty() {
        list = list.push(label("No providers.", TS_SM, t.text_faint));
    }
    let bar = container(
        row![
            bold("Usage", TS_LG, t.text),
            label(
                "live · limits belong to the account; tokens and cost are estimates from this folder's agents",
                TS_XS,
                t.text_faint
            ),
            grow(),
            btn_sm(&t, "Close", Btn::Default, Some(Message::UsageClose)),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_4]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface));
    container(column![
        bar,
        hline(&t),
        scrollable(container(list).padding(SP_4).width(Length::Fill)).height(Length::Fill),
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| fill(t.bg_app))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(state: UsageState, tokens: Option<u64>, cost: Option<f64>) -> ProviderUsage {
        ProviderUsage {
            provider: Provider::ClaudeCode,
            plan: None,
            state,
            windows: vec![],
            warn_pct: 80,
            pause_pct: 90,
            tokens,
            cost,
            agents: 0,
        }
    }

    #[test]
    fn totals_label_cost_as_an_estimate_and_missing_as_na() {
        assert!(totals_text(&usage(UsageState::Live, Some(1500), Some(1.234))).contains("est."));
        assert!(totals_text(&usage(UsageState::Live, Some(1500), None)).contains("n/a"));
        assert!(totals_text(&usage(UsageState::Live, None, None)).contains("no token figures"));
    }

    #[test]
    fn fullest_is_the_window_with_most_use() {
        let mut u = usage(UsageState::Live, None, None);
        let w = |n: &str, used| WindowRow {
            group: None,
            name: n.into(),
            used,
            left: 100 - used,
            resets_in: String::new(),
            resets_at: None,
        };
        u.windows = vec![w("5h", 30), w("weekly", 70)];
        assert_eq!(u.fullest().unwrap().name, "weekly");
    }
}
