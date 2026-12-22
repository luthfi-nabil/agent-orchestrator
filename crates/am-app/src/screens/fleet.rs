//! S14 Fleet status (milestone 5, M5-F02 / M5-D02; mockup: design/fleet.html). One row per agent
//! from the floor state, five tiles on top, a usage-limits strip, a stale warning when `fleet.json`
//! is older than 10 seconds, sortable headers (including Limit), ▣ / row click for the live
//! terminal drawer, ↗ for the detail drawer, and the raw `fleet.json`.

use std::collections::HashMap;

use iced::widget::{button, column, container, row, scrollable};
use iced::{Alignment, Border, Element, Length, Padding};

use crate::app::{App, Message, Screen};
use crate::model::*;
use crate::screens::guard_m5::meter_at;
use crate::theme::*;
use crate::ui::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FleetSort {
    Agent,
    State,
    Breaker,
    Tokens,
    Budget,
    Limit,
    Cost,
    Context,
    Inbox,
    Queue,
}

pub struct FleetUi {
    /// The table follows `fleet.json`; off freezes the view.
    pub live: bool,
    pub sort: FleetSort,
    pub desc: bool,
    pub files: HashMap<FloorId, FleetFile>,
}

impl Default for FleetUi {
    fn default() -> Self {
        Self {
            live: true,
            sort: FleetSort::Agent,
            desc: false,
            files: HashMap::new(),
        }
    }
}

impl FleetUi {
    /// Click on a header: a new column sorts ascending, the same column flips the direction.
    pub fn sort_by(&mut self, s: FleetSort) {
        if self.sort == s {
            self.desc = !self.desc;
        } else {
            self.sort = s;
            self.desc = false;
        }
    }
}

/// The state text of a row: stopping, sleeping, strongest pause chip text when a pause reason holds, else agent state.
pub fn state_text(a: &AgentInfo, g: Option<&AgentGuard>) -> String {
    if a.stopping {
        return "stopping…".to_string();
    }
    if a.is_handed_off() {
        return "handed off".to_string();
    }
    if a.is_sleeping() {
        return "sleeping".to_string();
    }
    match g.and_then(|g| strongest(&g.pause)) {
        Some(r) => r.chip_text().to_string(),
        None => a.state.label().to_string(),
    }
}

/// State / pause chip with `+N` badge when multiple pause reasons hold.
pub fn pause_chip<'a>(t: &Tokens, a: &AgentInfo, g: Option<&AgentGuard>) -> Element<'a, Message> {
    if a.stopping {
        return badge("stopping…", t.warn, t.state_paused_weak);
    }
    if a.is_archived() {
        return badge("archived", t.state_archived, t.state_archived_weak);
    }
    if a.is_handed_off() {
        let mut r = row![handoff_badge(t)].spacing(4).align_y(Alignment::Center);
        if let Some(target) = &a.handed_off_to {
            r = r.push(label(format!("to {target}"), TS_XS, t.text_faint));
        }
        return r.into();
    }
    if a.is_sleeping() {
        let mut r = row![sleep_badge(t)].spacing(4).align_y(Alignment::Center);
        if let Some(sub) = a.sleep_sub_label() {
            r = r.push(label(sub, TS_XS, t.text_faint));
        }
        return r.into();
    }
    if a.health == Health::NotLoggedIn {
        return badge("not logged in", t.danger, t.danger_weak);
    }
    if a.health == Health::LimitReached {
        return badge("limit reached", t.danger, t.danger_weak);
    }
    if a.health == Health::BriefUnconfirmed {
        return badge("brief unconfirmed", t.warn, t.state_paused_weak);
    }
    if let Some(ag) = g {
        if let Some(r) = strongest(&ag.pause) {
            let (col, bg) = match r {
                PauseReason::BreakerStop | PauseReason::Constrain => (t.danger, t.danger_weak),
                _ => (t.warn, t.state_paused_weak),
            };
            let main = badge(r.chip_text(), col, bg);
            if ag.pause.len() > 1 {
                return row![main, tag(format!("+{}", ag.pause.len() - 1), t.text_muted)]
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .into();
            }
            return main;
        }
    }
    state_badge(t, a)
}

fn effective_limit_pct(a: &AgentInfo, ag: &AgentGuard, guard: &GuardData) -> Option<u8> {
    ag.limit_pct.or_else(|| {
        guard
            .provider_limit(a.provider)
            .and_then(|l| l.fullest(ag.limit_group.as_deref()))
            .map(|w| w.used_pct)
    })
}

/// Agents in the order the table shows them. Archived agents are kept (totals only).
pub fn sorted<'a>(
    agents: &'a [AgentInfo],
    guard: &GuardData,
    sort: FleetSort,
    desc: bool,
) -> Vec<&'a AgentInfo> {
    let mut v: Vec<&AgentInfo> = agents.iter().collect();
    let g = |a: &AgentInfo| guard.agent(&a.id).cloned().unwrap_or_default();
    v.sort_by(|a, b| {
        let (ga, gb) = (g(a), g(b));
        let o = match sort {
            FleetSort::Agent => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            FleetSort::State => state_text(a, Some(&ga)).cmp(&state_text(b, Some(&gb))),
            FleetSort::Breaker => ga.level.cmp(&gb.level),
            FleetSort::Tokens => a.tokens.cmp(&b.tokens),
            FleetSort::Budget => ga.budget_pct().cmp(&gb.budget_pct()),
            FleetSort::Limit => {
                effective_limit_pct(a, &ga, guard).cmp(&effective_limit_pct(b, &gb, guard))
            }
            FleetSort::Cost => a
                .cost_usd
                .partial_cmp(&b.cost_usd)
                .unwrap_or(std::cmp::Ordering::Equal),
            FleetSort::Context => a.context_pct.cmp(&b.context_pct),
            FleetSort::Inbox => a.inbox_waiting.cmp(&b.inbox_waiting),
            FleetSort::Queue => a.queue.waiting.cmp(&b.queue.waiting),
        };
        if desc {
            o.reverse()
        } else {
            o
        }
    });
    v
}

/// Totals for the tiles.
#[derive(Debug, Default, PartialEq)]
pub struct Totals {
    pub agents: usize,
    pub active: usize,
    pub idle: usize,
    pub sleeping: usize,
    pub paused: usize,
    pub tokens: u64,
    pub counted: u64,
    pub cost: f64,
    /// Agents with no cost figure.
    pub cost_na: usize,
    pub steer: usize,
    pub constrain: usize,
    pub stopped: usize,
    pub inbox: usize,
    pub queued: usize,
}

pub fn totals(agents: &[AgentInfo], guard: &GuardData) -> Totals {
    let mut t = Totals::default();
    for a in agents.iter().filter(|a| !a.is_archived()) {
        let g = guard.agent(&a.id);
        t.agents += 1;
        if g.is_some_and(|g| !g.pause.is_empty()) || a.state == AgentState::Paused {
            t.paused += 1;
        } else if a.is_handed_off() {
            t.stopped += 1;
        } else if a.is_sleeping() {
            t.sleeping += 1;
        } else if a.state == AgentState::Active {
            t.active += 1;
        } else {
            t.idle += 1;
        }
        t.tokens += a.tokens.unwrap_or(0);
        t.counted += g.and_then(|g| g.counted).unwrap_or(0);
        match a.cost_usd {
            Some(c) => t.cost += c,
            None => t.cost_na += 1,
        }
        match g.map(|g| g.level) {
            Some(BreakerLevel::Steer) => t.steer += 1,
            Some(BreakerLevel::Constrain) => t.constrain += 1,
            Some(BreakerLevel::Stop) => t.stopped += 1,
            _ => {}
        }
        t.inbox += a.inbox_waiting as usize;
        t.queued += a.queue.waiting as usize;
    }
    t
}

fn breaker_color(t: &Tokens, l: BreakerLevel) -> iced::Color {
    match l {
        BreakerLevel::None => t.text_faint,
        BreakerLevel::Steer => t.warn,
        BreakerLevel::Constrain | BreakerLevel::Stop => t.danger,
    }
}

pub fn breaker_chip<'a>(t: &Tokens, l: BreakerLevel) -> Element<'a, Message> {
    if l == BreakerLevel::None {
        return tag("clear", t.text_faint);
    }
    tag(l.label(), breaker_color(t, l))
}

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let (Some(floor), Some(fid)) = (app.floor.as_ref(), app.active_floor_id()) else {
        return label("No folder open.", TS_SM, t.text_faint).into();
    };
    let ui = &app.fleet_ui;
    let guard = &floor.guard;
    let file = ui.files.get(&fid).cloned().unwrap_or_default();
    let tot = totals(&floor.agents, guard);

    let age_txt = match file.age_secs {
        Some(s) => format!("fleet.json · updated {s} s ago · every 3 s"),
        None => "fleet.json · not written yet".to_string(),
    };
    let head = container(
        row![
            page_title(&t, "Fleet status"),
            label(
                age_txt,
                TS_XS,
                if file.stale() { t.warn } else { t.text_faint }
            ),
            grow(),
            label("Live", TS_SM, t.text_muted),
            switch(&t, ui.live, Message::FleetLive),
            btn_sm(&t, "{ } fleet.json", Btn::Default, Some(Message::FleetJson)),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_6]));

    let mut body = column![tiles_row(&t, guard, &tot), limits_strip(&t, guard)].spacing(SP_3);
    if file.stale() {
        body = body.push(callout(
            &t,
            CalloutKind::Warn,
            "⚠",
            label(
                format!(
                    "fleet.json is {} s old. The fleet writer missed refreshes; the figures may be out of date. Shown values are the last good ones.",
                    file.age_secs.unwrap_or(0)
                ),
                TS_SM,
                t.text,
            ),
        ));
    }
    if !guard.live {
        body = body.push(callout(
            &t,
            CalloutKind::Info,
            "i",
            label(
                "Budgets, breaker levels and usage limits come from the engine's guardrails and show n/a until they are reported.",
                TS_SM,
                t.text,
            ),
        ));
    }
    body = body.push(fleet_table(&t, floor, guard, ui));
    body = body.push(label(
        "Read from .agentmonitor\\fleet.json, rewritten by the app every 3 s while it runs. Click any row or ▣ to watch and type in that agent's live terminal; ↗ opens its detail drawer. An agent whose provider does not report token counts shows by meter in Budget when its provider reports usage limits, or not budgeted when it reports neither.",
        TS_XS,
        t.text_faint,
    ));

    let bg = t.bg_app;
    container(column![
        head,
        hline(&t),
        scrollable(container(body).padding(Padding::from([SP_4, SP_6]))).height(Length::Fill)
    ])
    .style(move |_| fill(bg))
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn tiles_row<'a>(t: &Tokens, guard: &GuardData, tot: &Totals) -> Element<'a, Message> {
    let t = *t;
    let tile = |title: String, big: String, sub: Element<'a, Message>| {
        container(
            column![
                label(title, TS_XS, t.text_faint),
                bold(big, TS_XL, t.text),
                sub
            ]
            .spacing(2),
        )
        .padding(SP_3)
        .width(Length::FillPortion(1))
        .style(move |_| boxed(t.bg_surface, t.border, R_LG))
    };
    let sub = |s: String| -> Element<'a, Message> { label(s, TS_XS, t.text_muted).into() };
    let used_tok = guard.floor_used.unwrap_or(tot.counted);
    let bud: Element<'a, Message> = match (guard.floor_used, guard.floor_limit) {
        (Some(u), Some(l)) if l > 0 => column![
            row![
                meter(&t, ((u * 100) / l).min(100) as u8, 80.0),
                mono(
                    format!("{} / {}", fmt_tokens(u), fmt_tokens(l)),
                    TS_XS,
                    t.text_muted
                ),
            ]
            .spacing(SP_1)
            .align_y(Alignment::Center),
            label("counted, against the floor budget", TS_XS, t.text_faint),
        ]
        .spacing(2)
        .into(),
        _ => sub("counted, against the floor budget".into()),
    };
    let mut ag_parts = vec![
        format!("{} active", tot.active),
        format!("{} idle", tot.idle),
    ];
    if tot.sleeping > 0 {
        ag_parts.push(format!("{} sleeping", tot.sleeping));
    }
    ag_parts.push(format!("{} paused", tot.paused));
    if tot.stopped > 0 {
        ag_parts.push(format!("{} stopped", tot.stopped));
    }
    let ag_sub = ag_parts.join(" · ");
    let cost_lbl = if guard.period == BudgetPeriod::Daily {
        "Cost today (est.)".to_string()
    } else {
        "Cost · last 5 h (est.)".to_string()
    };
    row![
        tile("Agents".into(), tot.agents.to_string(), sub(ag_sub)),
        tile(
            format!("Tokens · {}", guard.period.short()),
            fmt_tokens(used_tok),
            bud
        ),
        tile(
            cost_lbl,
            format!("${:.2}", tot.cost),
            sub(if tot.cost_na > 0 {
                format!("from the CLIs' own figures; {} agents n/a", tot.cost_na)
            } else {
                "from the CLIs' own figures".into()
            })
        ),
        tile(
            "Breaker".into(),
            (tot.steer + tot.constrain + tot.stopped).to_string(),
            sub(format!(
                "{} steer · {} constrain · {} stop",
                tot.steer, tot.constrain, tot.stopped
            ))
        ),
        tile(
            "Backlog".into(),
            (tot.inbox + tot.queued).to_string(),
            sub(format!("{} inbox · {} queued", tot.inbox, tot.queued))
        ),
    ]
    .spacing(SP_3)
    .into()
}

fn limits_strip<'a>(t: &Tokens, guard: &'a GuardData) -> Element<'a, Message> {
    let t = *t;
    let mut r = row![bold("Usage limits", TS_XS, t.text_faint)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    for l in &guard.limits {
        let chip: Element<'a, Message> = match (l.status, l.fullest(None)) {
            (LimitStatus::Ok, Some(w)) => {
                let txt = format!("{} {} {} %", l.provider.name(), w.short_name(), w.used_pct);
                let col = if w.used_pct >= l.pause_pct {
                    t.danger
                } else if w.used_pct >= l.warn_pct {
                    t.warn
                } else {
                    t.text_muted
                };
                let mut c = row![tag(txt, col)].spacing(4).align_y(Alignment::Center);
                if w.used_pct >= l.pause_pct {
                    c = c.push(tag("pausing", t.danger));
                } else if l.stale() {
                    c = c.push(tag("stale", t.warn));
                }
                c.into()
            }
            _ => tag(
                format!("{} {}", l.provider.name(), l.status.chip_text()),
                t.text_faint,
            ),
        };
        r = r.push(chip);
    }
    r = r.push(grow()).push(btn_sm(
        &t,
        "Guardrails →",
        Btn::Ghost,
        Some(Message::Nav(Screen::Guardrails)),
    ));
    container(r)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_surface, t.border, R_MD))
        .into()
}

fn fleet_table<'a>(
    t: &Tokens,
    floor: &'a FloorSnapshot,
    guard: &'a GuardData,
    ui: &FleetUi,
) -> Element<'a, Message> {
    let t = *t;
    let hd = |title: String, key: Option<FleetSort>, w: Length| {
        let arrow = match key {
            Some(k) if k == ui.sort => {
                if ui.desc {
                    " ▼"
                } else {
                    " ▲"
                }
            }
            _ => "",
        };
        let txt = label(format!("{title}{arrow}"), TS_XS, t.text_faint).font(UI_BOLD);
        let el: Element<'a, Message> = match key {
            Some(k) => button(txt)
                .padding(0)
                .style(move |_, _| button::Style {
                    text_color: t.text_faint,
                    ..Default::default()
                })
                .on_press(Message::FleetSort(k))
                .into(),
            None => txt.into(),
        };
        container(el).width(w)
    };
    let widths = [
        Length::FillPortion(16),
        Length::FillPortion(13),
        Length::FillPortion(8),
        Length::FillPortion(12),
        Length::Fixed(58.0),
        Length::FillPortion(13),
        Length::FillPortion(10),
        Length::Fixed(70.0),
        Length::FillPortion(9),
        Length::Fixed(42.0),
        Length::Fixed(50.0),
        Length::Fixed(76.0),
        Length::Fixed(62.0),
    ];
    let header = row![
        hd("AGENT".into(), Some(FleetSort::Agent), widths[0]),
        hd("STATE".into(), Some(FleetSort::State), widths[1]),
        hd("BREAKER".into(), Some(FleetSort::Breaker), widths[2]),
        hd("LAST TOOL".into(), None, widths[3]),
        hd("TOKENS".into(), Some(FleetSort::Tokens), widths[4]),
        hd(
            format!("BUDGET · {}", guard.period.short().to_uppercase()),
            Some(FleetSort::Budget),
            widths[5]
        ),
        hd("LIMIT".into(), Some(FleetSort::Limit), widths[6]),
        hd("COST EST.".into(), Some(FleetSort::Cost), widths[7]),
        hd("CONTEXT".into(), Some(FleetSort::Context), widths[8]),
        hd("INBOX".into(), Some(FleetSort::Inbox), widths[9]),
        hd("QUEUE".into(), Some(FleetSort::Queue), widths[10]),
        hd("LAST ACTIVE".into(), None, widths[11]),
        hd("".into(), None, widths[12]),
    ]
    .spacing(SP_2)
    .padding(Padding::from([6.0, SP_3]))
    .align_y(Alignment::Center);

    let mut rows = column![];
    for a in sorted(&floor.agents, guard, ui.sort, ui.desc) {
        let g = guard.agent(&a.id).cloned().unwrap_or_default();
        rows = rows.push(fleet_row(&t, guard, a, &g, &widths));
        rows = rows.push(hline(&t));
    }
    panel(&t, column![header, hline(&t), rows])
}

fn fleet_row<'a>(
    t: &Tokens,
    guard: &'a GuardData,
    a: &'a AgentInfo,
    g: &AgentGuard,
    widths: &[Length; 13],
) -> Element<'a, Message> {
    let t = *t;
    let archived = a.is_archived();
    let fg = if archived { t.text_faint } else { t.text };
    let na = || -> Element<'a, Message> { mono("n/a", TS_XS, t.text_faint).into() };

    let name_top = row![bold(a.name.clone(), TS_SM, fg)]
        .spacing(4)
        .align_y(Alignment::Center);
    let agent_cell = row![
        avatar(&t, a, 20.0),
        column![
            name_top,
            mono(
                format!("{} · {}", a.provider.name(), a.model),
                TS_XS,
                t.text_faint
            )
        ]
        .spacing(1),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let tool: Element<'a, Message> = match &a.last_tool {
        Some((tl, arg)) => row![
            mono(tl.clone(), TS_XS, fg),
            mono(ellipsize(arg, 10), TS_XS, t.text_faint)
        ]
        .spacing(SP_1)
        .into(),
        None => na(),
    };
    let pl = guard.provider_limit(a.provider);
    let win = pl.and_then(|l| l.fullest(g.limit_group.as_deref()));
    let lim_pct = effective_limit_pct(a, g, guard);
    let warn_p = pl.map(|l| l.warn_pct).unwrap_or(guard.limit_warn);
    let pause_p = pl.map(|l| l.pause_pct).unwrap_or(guard.limit_pause);

    let budget: Element<'a, Message> = match (g.counted, g.budget_limit) {
        (Some(c), Some(l)) if !archived => row![
            meter(&t, g.budget_pct().unwrap_or(0).min(100), 42.0),
            mono(
                format!("{}/{}", fmt_tokens(c), fmt_tokens(l)),
                TS_XS,
                t.text_muted
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into(),
        _ if !archived && lim_pct.is_some() => tag("by meter", t.text_muted),
        _ if !archived => tag("not budgeted", t.text_faint),
        _ => na(),
    };
    let limit_cell: Element<'a, Message> = match lim_pct {
        Some(pct) if !archived => {
            let short = win.map(|w| w.short_name()).unwrap_or("5h");
            row![
                meter_at(&t, pct, warn_p, pause_p, 38.0),
                mono(format!("{pct}% {short}"), TS_XS, t.text_muted),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
        }
        _ => na(),
    };
    let ctx: Element<'a, Message> = match a.context_pct {
        Some(p) if !archived => row![
            meter(&t, p, 36.0),
            mono(format!("{p}%"), TS_XS, t.text_muted)
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into(),
        _ => na(),
    };
    let tokens: Element<'a, Message> = match a.tokens {
        Some(n) => mono(fmt_tokens(n), TS_XS, fg).into(),
        None => na(),
    };
    let cost: Element<'a, Message> = match a.cost_usd {
        Some(c) => mono(format!("${c:.2}"), TS_XS, fg).into(),
        None => na(),
    };
    let q_txt = if g.pause.contains(&PauseReason::Constrain) {
        format!("◐ {}", a.queue.waiting)
    } else if !g.pause.is_empty() || a.queue.pause != QueuePause::Running {
        format!("⏸ {}", a.queue.waiting)
    } else {
        a.queue.waiting.to_string()
    };
    let acts = row![
        btn_sm(
            &t,
            "▣",
            Btn::Ghost,
            (!archived).then(|| Message::TermOpen(a.id.clone()))
        ),
        btn_sm(
            &t,
            "↗",
            Btn::Ghost,
            (!archived).then(|| Message::OpenDetail(a.id.clone()))
        ),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    let cells = row![
        container(agent_cell).width(widths[0]),
        container(pause_chip(&t, a, Some(g))).width(widths[1]),
        container(breaker_chip(&t, g.level)).width(widths[2]),
        container(tool).width(widths[3]),
        container(tokens).width(widths[4]),
        container(budget).width(widths[5]),
        container(limit_cell).width(widths[6]),
        container(cost).width(widths[7]),
        container(ctx).width(widths[8]),
        container(mono(a.inbox_waiting.to_string(), TS_XS, fg)).width(widths[9]),
        container(mono(q_txt, TS_XS, fg)).width(widths[10]),
        container(label(
            g.last_active.clone().unwrap_or_else(|| "n/a".into()),
            TS_XS,
            t.text_muted
        ))
        .width(widths[11]),
        container(acts).width(widths[12]),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let id = a.id.clone();
    button(cells)
        .width(Length::Fill)
        .padding(Padding::from([5.0, SP_3]))
        .style(move |_, s| button::Style {
            background: matches!(s, button::Status::Hovered)
                .then(|| iced::Background::Color(t.bg_raised)),
            text_color: t.text,
            border: Border::default(),
            ..Default::default()
        })
        .on_press_maybe((!archived).then_some(Message::TermOpen(id)))
        .into()
}

/// The raw `fleet.json` dialog.
pub fn json_dialog(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let text = app
        .active_floor_id()
        .and_then(|f| app.fleet_ui.files.get(&f))
        .and_then(|f| f.text.clone())
        .unwrap_or_else(|| "fleet.json has not been written yet.".to_string());
    let (bg, line) = (t.bg_sunken, t.border);
    container(
        column![
            row![
                bold("fleet.json", TS_LG, t.text),
                grow(),
                btn_sm(
                    &t,
                    "Copy",
                    Btn::Default,
                    Some(Message::LogCopy(text.clone()))
                ),
                btn_sm(&t, "✕", Btn::Ghost, Some(Message::CloseModal)),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
            scrollable(
                container(mono(text, TS_XS, t.text))
                    .padding(SP_3)
                    .width(Length::Fill)
                    .style(move |_| boxed(bg, line, R_MD))
            )
            .width(Length::Fill)
            .height(Length::Fill),
        ]
        .spacing(SP_3)
        .height(Length::Fill),
    )
    .padding(SP_4)
    .width(Length::Fixed(640.0))
    .height(Length::Fixed(modal_height(app.win_size.height, 520.0)))
    .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, state: AgentState, tokens: Option<u64>, cost: Option<f64>) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: id.into(),
            role: String::new(),
            goal: String::new(),
            kind: AgentKind::Agent,
            provider: Provider::ClaudeCode,
            model: String::new(),
            cwd: String::new(),
            permission: PermissionMode::Ask,
            skip_override: None,
            skip_effective: false,
            skip_launched: None,
            assist: false,
            state,
            state_age_min: None,
            last_tool: None,
            tokens,
            cost_usd: cost,
            context_pct: None,
            branch: None,
            objective: None,
            from: None,
            inbox_waiting: 1,
            queue: QueueSummary::default(),
            health: Health::Ok,
            session_missing: false,
            cancelling: false,
            stopping: false,
            stop_reason: None,
            sleep_at: None,
            wake_failed: None,
            handed_off_to: None,
            handed_off_at: None,
            handed_off_from: None,
        }
    }

    #[test]
    fn sort_by_flips_direction_on_the_same_column() {
        let mut ui = FleetUi::default();
        ui.sort_by(FleetSort::Tokens);
        assert_eq!((ui.sort, ui.desc), (FleetSort::Tokens, false));
        ui.sort_by(FleetSort::Tokens);
        assert!(ui.desc);
        ui.sort_by(FleetSort::Limit);
        assert_eq!((ui.sort, ui.desc), (FleetSort::Limit, false));
    }

    #[test]
    fn sorted_orders_by_the_chosen_column_with_n_a_first() {
        let agents = vec![
            agent("b", AgentState::Idle, Some(500), None),
            agent("a", AgentState::Active, Some(100), Some(1.0)),
            agent("c", AgentState::Idle, None, Some(2.0)),
        ];
        let g = GuardData::default();
        let ids = |v: Vec<&AgentInfo>| v.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        assert_eq!(
            ids(sorted(&agents, &g, FleetSort::Agent, false)),
            ["a", "b", "c"]
        );
        assert_eq!(
            ids(sorted(&agents, &g, FleetSort::Tokens, false)),
            ["c", "a", "b"]
        );
        assert_eq!(
            ids(sorted(&agents, &g, FleetSort::Tokens, true)),
            ["b", "a", "c"]
        );
    }

    #[test]
    fn state_shows_the_strongest_pause_reason() {
        let a = agent("a", AgentState::Active, None, None);
        let g = AgentGuard {
            pause: vec![PauseReason::User, PauseReason::Budget],
            ..Default::default()
        };
        assert_eq!(state_text(&a, Some(&g)), "paused · budget");
        assert_eq!(state_text(&a, None), "active");
        let stopped = AgentGuard {
            pause: vec![PauseReason::BreakerStop],
            ..Default::default()
        };
        assert_eq!(state_text(&a, Some(&stopped)), "stopped");
    }

    #[test]
    fn totals_count_states_breaker_levels_and_missing_costs() {
        let agents = vec![
            agent("a", AgentState::Active, Some(100), Some(1.5)),
            agent("b", AgentState::Idle, Some(50), None),
            agent("c", AgentState::Idle, None, Some(0.5)),
            agent("z", AgentState::Archived, Some(999), Some(9.0)),
        ];
        let mut g = GuardData::default();
        g.agents.insert(
            "b".into(),
            AgentGuard {
                level: BreakerLevel::Steer,
                pause: vec![PauseReason::Budget],
                ..Default::default()
            },
        );
        let t = totals(&agents, &g);
        assert_eq!((t.agents, t.active, t.idle, t.paused), (3, 1, 1, 1));
        assert_eq!(t.tokens, 150);
        assert!((t.cost - 2.0).abs() < 1e-9);
        assert_eq!((t.cost_na, t.steer, t.inbox), (1, 1, 3));
    }
}
