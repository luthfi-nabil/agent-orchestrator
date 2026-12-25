//! S9 Event log (milestone 5, M5-F03; mockup: design/event-log.html). Newest first, filters by
//! kind group, single kind, agent and time range, search over text, agent, card and raw JSON,
//! live tail with an "n new" bar while the user is scrolled or has an event selected, a side
//! pane with the raw JSON line, and the older rotated files (`log.1.jsonl` to `log.3.jsonl`).

use std::collections::{HashMap, HashSet};

use iced::widget::{button, column, container, pick_list, row, scrollable};
use iced::{border, Alignment, Border, Color, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

/// Most rows drawn at once (the rest are counted in the footer).
pub const MAX_SHOWN: usize = 400;

/// Kind groups of the mockup. A kind that is in no group falls under `other`.
pub const GROUPS: [(&str, &[&str]); 8] = [
    (
        "app",
        &[
            "app-start",
            "app-stop",
            "settings",
            "floor-open",
            "floor-close",
            "login-check",
            "error",
            "recovery",
        ],
    ),
    (
        "agents",
        &[
            "spawn",
            "exit",
            "archive",
            "restore",
            "remove",
            "clear",
            "brief",
            "skill",
            "memory-archive",
        ],
    ),
    ("temps", &["temp-start", "temp-done", "temp-held"]),
    (
        "messages",
        &[
            "message",
            "wake",
            "queue-fail",
            "ask",
            "answer",
            "board",
            "plan-revert",
        ],
    ),
    (
        "queue",
        &[
            "queue-add",
            "queue-edit",
            "queue-cancel",
            "queue-move",
            "queue-pause",
            "submit",
        ],
    ),
    (
        "guardrails",
        &["breaker", "budget", "pause", "resume", "limit", "slack"],
    ),
    (
        "chat",
        &["chat-post", "chat-answer", "chat-close", "chat-refused"],
    ),
    (
        "automations",
        &["mission", "webhook", "secret", "connection"],
    ),
];

pub fn group_of(kind: &str) -> usize {
    GROUPS
        .iter()
        .position(|(_, ks)| ks.contains(&kind))
        .unwrap_or_else(|| {
            // Unknown kinds: keep a queue-* or temp-* family together, everything else is "other".
            if kind.starts_with("queue") {
                4
            } else if kind.starts_with("temp") {
                2
            } else {
                GROUPS.len()
            }
        })
}

pub fn group_name(i: usize) -> &'static str {
    GROUPS.get(i).map(|g| g.0).unwrap_or("other")
}

fn group_color(t: &Tokens, i: usize) -> Color {
    match i {
        0 => t.text_muted,
        1 => t.accent,
        2 => t.kind_temp,
        3 => t.ok,
        4 => t.state_idle,
        5 => t.danger,
        _ => t.text_faint,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogRange {
    #[default]
    Today,
    Hour,
    Week,
    All,
}

impl LogRange {
    pub const ALL: [LogRange; 4] = [Self::Today, Self::Hour, Self::Week, Self::All];
}

impl std::fmt::Display for LogRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Today => "Today",
            Self::Hour => "Last hour",
            Self::Week => "Last 7 days",
            Self::All => "All files",
        })
    }
}

/// One floor's log as the screen holds it. Rows are newest first.
#[derive(Debug, Default)]
pub struct FloorLog {
    pub rows: Vec<LogRow>,
    /// Live rows held back while the user reads (newest first).
    pub pending: Vec<LogRow>,
    pub bytes: u64,
    pub older: u8,
    pub all_loaded: bool,
    pub loaded: bool,
}

pub struct LogUi {
    pub floors: HashMap<FloorId, FloorLog>,
    pub tail: bool,
    pub query: String,
    /// Empty = every agent.
    pub agent: String,
    pub range: LogRange,
    /// Kinds switched off by the chips.
    pub off: HashSet<String>,
    pub selected: Option<String>,
    /// The list is scrolled away from the newest event.
    pub scrolled: bool,
    /// Result of the last export, shown in the header.
    pub note: Option<String>,
}

impl Default for LogUi {
    fn default() -> Self {
        Self {
            floors: HashMap::new(),
            tail: true,
            query: String::new(),
            agent: String::new(),
            range: LogRange::Today,
            off: HashSet::new(),
            selected: None,
            scrolled: false,
            note: None,
        }
    }
}

impl LogUi {
    pub fn floor(&self, f: FloorId) -> Option<&FloorLog> {
        self.floors.get(&f)
    }

    /// A read from disk replaces the rows; live rows that are already in it are not repeated.
    pub fn apply_file(&mut self, floor: FloorId, data: LogFileData) {
        let fl = self.floors.entry(floor).or_default();
        let mut rows = data.rows;
        rows.reverse();
        fl.rows = rows;
        fl.pending.clear();
        fl.bytes = data.bytes;
        fl.older = data.older;
        fl.all_loaded = data.all;
        fl.loaded = true;
    }

    /// One new event. Returns true when it was added to the visible list at once.
    pub fn apply_line(&mut self, floor: FloorId, row: LogRow) -> bool {
        let engaged = !self.tail || self.scrolled || self.selected.is_some();
        let fl = self.floors.entry(floor).or_default();
        if !fl.loaded {
            // The first read has not arrived; it will contain this line.
            return false;
        }
        if fl
            .rows
            .iter()
            .take(60)
            .chain(fl.pending.iter().take(60))
            .any(|r| r.raw == row.raw)
        {
            return false;
        }
        if engaged {
            fl.pending.insert(0, row);
            false
        } else {
            fl.rows.insert(0, row);
            true
        }
    }

    /// Move held rows into the list ("n new").
    pub fn show_new(&mut self, floor: FloorId) {
        if let Some(fl) = self.floors.get_mut(&floor) {
            let mut p = std::mem::take(&mut fl.pending);
            p.append(&mut fl.rows);
            fl.rows = p;
        }
    }

    /// Show only the kinds of one group (the "All in event log" link of Guardrails).
    pub fn only_group(&mut self, group: usize, seen: &[String]) {
        self.reset_filters();
        self.range = LogRange::All;
        for k in seen {
            if group_of(k) != group {
                self.off.insert(k.clone());
            }
        }
    }

    pub fn reset_filters(&mut self) {
        self.query.clear();
        self.agent.clear();
        self.off.clear();
        self.range = LogRange::Today;
    }

    pub fn toggle_kind(&mut self, kind: &str) {
        if !self.off.remove(kind) {
            self.off.insert(kind.to_string());
        }
    }

    /// Switch a whole group: when every kind of the group is on, all go off; otherwise all go on.
    pub fn toggle_group(&mut self, group: usize, seen: &[String]) {
        let kinds: Vec<&String> = seen.iter().filter(|k| group_of(k) == group).collect();
        let all_on = kinds.iter().all(|k| !self.off.contains(*k));
        for k in kinds {
            if all_on {
                self.off.insert(k.clone());
            } else {
                self.off.remove(k);
            }
        }
    }

    /// True when `row` passes every filter.
    pub fn passes(&self, row: &LogRow, now: chrono::DateTime<chrono::Utc>) -> bool {
        if self.off.contains(&row.kind) {
            return false;
        }
        if !self.agent.is_empty() && row.agent.as_deref() != Some(self.agent.as_str()) {
            return false;
        }
        let in_range = match self.range {
            LogRange::All => true,
            LogRange::Hour => row.age_secs(now).is_none_or(|a| a <= 3600),
            LogRange::Week => row.age_secs(now).is_none_or(|a| a <= 7 * 86400),
            LogRange::Today => chrono::DateTime::parse_from_rfc3339(&row.time)
                .map(|t| {
                    t.with_timezone(&chrono::Local).date_naive()
                        == now.with_timezone(&chrono::Local).date_naive()
                })
                .unwrap_or(true),
        };
        if !in_range {
            return false;
        }
        let q = self.query.trim().to_lowercase();
        q.is_empty()
            || row.text.to_lowercase().contains(&q)
            || row.kind.contains(&q)
            || row
                .agent
                .as_deref()
                .is_some_and(|a| a.to_lowercase().contains(&q))
            || row.raw.to_lowercase().contains(&q)
    }

    /// Rows after filters, newest first.
    pub fn visible<'a>(
        &self,
        fl: &'a FloorLog,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<&'a LogRow> {
        fl.rows.iter().filter(|r| self.passes(r, now)).collect()
    }
}

/// Kinds present in the rows plus every kind the mockup lists, in group order.
pub fn kinds_seen(rows: &[LogRow]) -> Vec<String> {
    let mut seen: Vec<String> = GROUPS
        .iter()
        .flat_map(|(_, ks)| ks.iter().map(|k| k.to_string()))
        .collect();
    for r in rows {
        if !seen.contains(&r.kind) {
            seen.push(r.kind.clone());
        }
    }
    seen
}

/// Agent ids that wrote events (and the live agents), for the agent list.
pub fn agents_in(rows: &[LogRow], live: &[String]) -> Vec<String> {
    let mut v: Vec<String> = live.to_vec();
    for r in rows {
        if let Some(a) = &r.agent {
            if !v.contains(a) {
                v.push(a.clone());
            }
        }
    }
    v.sort();
    v
}

/// Card keys of the floor named anywhere in the raw line.
pub fn cards_in(raw: &str, board: &BoardData) -> Vec<String> {
    board
        .cards
        .iter()
        .filter(|c| raw.contains(&c.id))
        .map(|c| c.id.clone())
        .take(3)
        .collect()
}

#[derive(Clone, PartialEq, Eq)]
struct AgentOpt(String);

impl std::fmt::Display for AgentOpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.is_empty() {
            f.write_str("All agents")
        } else {
            f.write_str(&self.0)
        }
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let (Some(floor), Some(fid)) = (app.floor.as_ref(), app.active_floor_id()) else {
        return label("No folder open.", TS_SM, t.text_faint).into();
    };
    static EMPTY: FloorLog = FloorLog {
        rows: Vec::new(),
        pending: Vec::new(),
        bytes: 0,
        older: 0,
        all_loaded: false,
        loaded: false,
    };
    let fl = app.log_ui.floor(fid).unwrap_or(&EMPTY);
    let ui = &app.log_ui;
    let now = chrono::Utc::now();
    let shown = ui.visible(fl, now);
    let total = shown.len();

    // ---- header
    let head = container(
        row![
            page_title(&t, "Event log"),
            btn_sm(
                &t,
                "Bots · all projects",
                Btn::Default,
                Some(Message::Bots(crate::bots::Action::Audit(true)))
            ),
            mono(".agentmonitor\\log.jsonl", TS_XS, t.text_faint),
            grow(),
            ui.note
                .as_ref()
                .map(|n| Element::from(label(n.clone(), TS_XS, t.text_muted)))
                .unwrap_or_else(|| Element::from(grow())),
            label("Live tail", TS_SM, t.text_muted),
            switch(&t, ui.tail, Message::LogTail),
            btn_sm(
                &t,
                "Export…",
                Btn::Default,
                (total > 0).then_some(Message::LogExport)
            ),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_4]));

    // ---- tools
    let live: Vec<String> = floor.agents.iter().map(|a| a.id.clone()).collect();
    let mut agents: Vec<AgentOpt> = vec![AgentOpt(String::new())];
    agents.extend(agents_in(&fl.rows, &live).into_iter().map(AgentOpt));
    let agent_sel = Some(AgentOpt(ui.agent.clone()));
    let tools = row![
        undo_input(
            UndoKey::new("eventlog.query", app.undo_scope("")),
            "Search text, agent, card, id…",
            &ui.query,
            Message::LogQuery
        )
        .size(TS_SM)
        .padding(Padding::from([4.0, SP_2]))
        .width(Length::Fixed(240.0))
        .style(move |_, s| input_style(&t, s, false)),
        pick_list(agents, agent_sel, |a| Message::LogAgent(a.0))
            .text_size(TS_SM)
            .padding(Padding::from([3.0, SP_2]))
            .width(Length::Fixed(150.0))
            .style(move |_, s| pick_style(&t, s))
            .menu_style(move |_| menu_style(&t)),
        pick_list(LogRange::ALL, Some(ui.range), Message::LogRange)
            .text_size(TS_SM)
            .padding(Padding::from([3.0, SP_2]))
            .width(Length::Fixed(130.0))
            .style(move |_, s| pick_style(&t, s))
            .menu_style(move |_| menu_style(&t)),
        grow(),
        btn_sm(&t, "Clear filters", Btn::Ghost, Some(Message::LogReset)),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    // ---- kind chips, wrapped by group
    let seen = kinds_seen(&fl.rows);
    let mut chip_rows = column![].spacing(SP_1);
    let mut cur = row![].spacing(SP_1).align_y(Alignment::Center);
    for g in 0..=GROUPS.len() {
        let kinds: Vec<&String> = seen.iter().filter(|k| group_of(k) == g).collect();
        if kinds.is_empty() {
            continue;
        }
        let all_on = kinds.iter().all(|k| !ui.off.contains(*k));
        cur = cur.push(chip(
            &t,
            group_name(g),
            g,
            all_on,
            true,
            Message::LogGroup(g),
        ));
        for k in kinds {
            cur = cur.push(chip(
                &t,
                k,
                g,
                !ui.off.contains(k),
                false,
                Message::LogKind(k.clone()),
            ));
        }
        chip_rows = chip_rows.push(cur);
        cur = row![].spacing(SP_1).align_y(Alignment::Center);
    }
    let kinds_bar = container(chip_rows).padding(Padding::from([SP_1, SP_4]));

    // ---- list
    let th = |s: &'static str| label(s, TS_XS, t.text_faint).font(UI_BOLD);
    let hdr = container(
        row![
            container(th("TIME")).width(Length::Fixed(74.0)),
            container(th("KIND")).width(Length::Fixed(110.0)),
            container(th("AGENT")).width(Length::Fixed(110.0)),
            container(th("WHAT HAPPENED")).width(Length::Fill),
        ]
        .spacing(SP_2),
    )
    .padding(Padding::from([4.0, SP_4]));

    let selected = ui
        .selected
        .as_ref()
        .and_then(|id| shown.iter().find(|r| &r.id == id).copied());
    let mut list = column![];
    if !fl.pending.is_empty() {
        list = list.push(
            button(
                label(
                    format!("↑ {} new — click to show", fl.pending.len()),
                    TS_SM,
                    t.text_on_accent,
                )
                .font(UI_BOLD),
            )
            .width(Length::Fill)
            .padding(Padding::from([4.0, SP_3]))
            .style(move |_, _| button::Style {
                background: Some(iced::Background::Color(t.accent)),
                text_color: t.text_on_accent,
                ..Default::default()
            })
            .on_press(Message::LogShowNew),
        );
    }
    if !fl.loaded {
        list = list.push(container(label("Reading the log…", TS_SM, t.text_muted)).padding(SP_6));
    } else if shown.is_empty() {
        list = list.push(empty_state(
            &t,
            "No events for this filter",
            "Every start, spawn, message and guardrail trip is logged here.",
            Some(("Reset filters", Message::LogReset)),
        ));
    }
    for r in shown.iter().take(MAX_SHOWN) {
        let sel = selected.is_some_and(|s| s.id == r.id);
        let g = group_of(&r.kind);
        let line = row![
            container(mono(r.clock(), TS_XS, t.text_faint)).width(Length::Fixed(74.0)),
            container(label(r.kind.clone(), TS_XS, group_color(&t, g)).font(MONO))
                .width(Length::Fixed(110.0)),
            container(label(
                r.agent.clone().unwrap_or_default(),
                TS_SM,
                t.text_muted
            ))
            .width(Length::Fixed(110.0)),
            container(label(ellipsize(&r.text, 140), TS_SM, t.text)).width(Length::Fill),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center);
        let id = r.id.clone();
        list = list.push(
            button(line)
                .width(Length::Fill)
                .padding(Padding::from([5.0, SP_4]))
                .style(move |_, s| {
                    let bg = if sel {
                        Some(iced::Background::Color(t.bg_selected))
                    } else if matches!(s, button::Status::Hovered) {
                        Some(iced::Background::Color(t.bg_raised))
                    } else {
                        None
                    };
                    button::Style {
                        background: bg,
                        text_color: t.text,
                        border: Border {
                            width: 0.0,
                            radius: border::radius(0.0),
                            color: Color::TRANSPARENT,
                        },
                        ..Default::default()
                    }
                })
                .on_press(Message::LogSelect(id)),
        );
        list = list.push(hline(&t));
    }
    let list = scrollable(list.width(Length::Fill))
        .on_scroll(|v| Message::LogScrolled(v.absolute_offset().y > 4.0))
        .height(Length::Fill);

    let size = fmt_bytes(fl.bytes);
    let foot = container(
        row![
            label(
                if total > MAX_SHOWN {
                    format!("{total} events · newest {MAX_SHOWN} shown")
                } else {
                    format!("{total} events")
                },
                TS_XS,
                t.text_muted
            ),
            grow(),
            label(
                format!(
                    "log.jsonl {size} of 10 MB · rotates to log.1.jsonl · {} older file{} kept",
                    fl.older,
                    if fl.older == 1 { "" } else { "s" }
                ),
                TS_XS,
                t.text_faint
            ),
        ]
        .spacing(SP_3),
    )
    .padding(Padding::from([SP_1, SP_4]));

    let main = column![
        tools_pad(tools),
        kinds_bar,
        hline(&t),
        hdr,
        hline(&t),
        list,
        hline(&t),
        foot
    ]
    .width(Length::Fill)
    .height(Length::Fill);
    let side = side_pane(app, selected, fid);
    let bg = t.bg_surface;
    container(column![
        head,
        hline(&t),
        row![main, vsep_full(&t), side].height(Length::Fill)
    ])
    .style(move |_| fill(bg))
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn tools_pad<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(e).padding(Padding::from([SP_2, SP_4])).into()
}

fn vsep_full<'a>(t: &Tokens) -> Element<'a, Message> {
    let c = t.border;
    container(iced::widget::Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| fill(c))
        .into()
}

fn chip<'a>(
    t: &Tokens,
    text_: &str,
    group: usize,
    on: bool,
    is_group: bool,
    msg: Message,
) -> Element<'a, Message> {
    let t = *t;
    let col = group_color(&t, group);
    let s = text_.to_string();
    button(if is_group {
        label(s, TS_XS, if on { col } else { t.text_faint }).font(UI_BOLD)
    } else {
        label(s, TS_XS, if on { col } else { t.text_faint }).font(MONO)
    })
    .padding(Padding::from([2.0, 7.0]))
    .style(move |_, st| button::Style {
        background: Some(iced::Background::Color(if on {
            tint(col, 0.14)
        } else if matches!(st, button::Status::Hovered) {
            t.bg_raised
        } else {
            Color::TRANSPARENT
        })),
        text_color: col,
        border: Border {
            color: if on { col } else { t.border },
            width: 1.0,
            radius: border::radius(R_PILL),
        },
        ..Default::default()
    })
    .on_press(msg)
    .into()
}

fn side_pane<'a>(app: &'a App, sel: Option<&'a LogRow>, fid: FloorId) -> Element<'a, Message> {
    let t = app.t;
    let Some(r) = sel else {
        return container(label(
            "Select an event to see its fields and raw line.",
            TS_SM,
            t.text_faint,
        ))
        .padding(SP_4)
        .width(Length::Fixed(380.0))
        .height(Length::Fill)
        .into();
    };
    let floor = app.floor.as_ref();
    let _ = fid;
    let kv = |k: &'static str, v: String| {
        row![
            container(label(k, TS_XS, t.text_faint)).width(Length::Fixed(60.0)),
            label(v, TS_SM, t.text),
        ]
        .spacing(SP_2)
    };
    let file = if r.file == 0 {
        "log.jsonl".to_string()
    } else {
        format!("log.{}.jsonl", r.file)
    };
    let mut links = row![].spacing(SP_2);
    if let (Some(a), Some(f)) = (&r.agent, floor) {
        if f.agents.iter().any(|x| &x.id == a) {
            links = links.push(btn_sm(
                &t,
                "▣ Terminal",
                Btn::Default,
                Some(Message::TermOpen(a.clone())),
            ));
            links = links.push(btn_sm(
                &t,
                "Agent detail ↗",
                Btn::Default,
                Some(Message::OpenDetail(a.clone())),
            ));
        }
        links = links.push(btn_sm(
            &t,
            "Only this agent",
            Btn::Ghost,
            Some(Message::LogAgent(a.clone())),
        ));
    }
    if let Some(f) = floor {
        for c in cards_in(&r.raw, &f.board) {
            links = links.push(btn_sm(
                &t,
                format!("Card {c}"),
                Btn::Default,
                Some(Message::BoardSelectOpen(c)),
            ));
        }
    }
    let pretty = serde_json::from_str::<serde_json::Value>(&r.raw)
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or_else(|| r.raw.clone());
    let bg = t.bg_sunken;
    let line = t.border;
    container(scrollable(
        column![
            row![
                bold("Event", TS_MD, t.text),
                grow(),
                btn_sm(
                    &t,
                    "Copy JSON",
                    Btn::Default,
                    Some(Message::LogCopy(r.raw.clone()))
                ),
            ]
            .align_y(Alignment::Center),
            kv("time", r.time.clone()),
            kv("kind", r.kind.clone()),
            kv("agent", r.agent.clone().unwrap_or_else(|| "—".into())),
            kv("file", file),
            label(r.text.clone(), TS_SM, t.text_muted),
            container(mono(pretty, TS_XS, t.text))
                .padding(SP_3)
                .width(Length::Fill)
                .style(move |_| boxed(bg, line, R_MD)),
            links.wrap(),
        ]
        .spacing(SP_3)
        .padding(SP_4),
    ))
    .width(Length::Fixed(380.0))
    .height(Length::Fill)
    .into()
}

/// Lines of the filtered events as `.jsonl` text, oldest first (the Export button).
pub fn export_text(rows: &[&LogRow]) -> String {
    let mut s = String::new();
    for r in rows.iter().rev() {
        s.push_str(&r.raw);
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn row(time: &str, kind: &str, agent: Option<&str>, text: &str) -> LogRow {
        let raw = format!(
            r#"{{"time":"{time}","kind":"{kind}","agent":"{}","data":{{"text":"{text}"}}}}"#,
            agent.unwrap_or("")
        );
        LogRow::parse(format!("0:{text}"), 0, &raw).unwrap()
    }

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc
            .with_ymd_and_hms(2026, 11, 15, 12, 0, 0)
            .unwrap()
    }

    fn loaded(ui: &mut LogUi, rows: Vec<LogRow>) {
        ui.apply_file(
            1,
            LogFileData {
                rows,
                bytes: 10,
                older: 1,
                all: false,
            },
        );
    }

    #[test]
    fn groups_cover_known_kinds_and_fall_back() {
        assert_eq!(group_name(group_of("breaker")), "guardrails");
        assert_eq!(group_name(group_of("temp-start")), "temps");
        assert_eq!(group_name(group_of("queue-whatever")), "queue");
        assert_eq!(group_name(group_of("brand-new-kind")), "other");
        for k in ["mission", "webhook", "secret", "connection"] {
            assert_eq!(group_name(group_of(k)), "automations", "{k}");
        }
    }

    #[test]
    fn filters_by_kind_agent_range_and_text() {
        let rows = vec![
            row("2026-11-15T11:50:00Z", "breaker", Some("qa"), "loop Grep"),
            row(
                "2026-11-15T10:59:00Z",
                "message",
                Some("lead"),
                "hello INV-16",
            ),
            row("2026-11-15T08:00:00Z", "spawn", Some("qa"), "started"),
            row("2026-11-10T08:00:00Z", "spawn", Some("qa"), "old"),
        ];
        let mut ui = LogUi::default();
        loaded(&mut ui, rows);
        let fl = ui.floor(1).unwrap();
        assert_eq!(ui.visible(fl, now()).len(), 3, "today by default");
        ui.range = LogRange::Hour;
        assert_eq!(ui.visible(ui.floor(1).unwrap(), now()).len(), 1);
        ui.range = LogRange::All;
        assert_eq!(ui.visible(ui.floor(1).unwrap(), now()).len(), 4);
        ui.toggle_kind("spawn");
        assert_eq!(ui.visible(ui.floor(1).unwrap(), now()).len(), 2);
        ui.agent = "qa".into();
        assert_eq!(ui.visible(ui.floor(1).unwrap(), now()).len(), 1);
        ui.reset_filters();
        ui.query = "inv-16".into();
        ui.range = LogRange::All;
        let v = ui.visible(ui.floor(1).unwrap(), now());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, "message");
    }

    #[test]
    fn group_toggle_switches_every_kind_of_the_group() {
        let mut ui = LogUi::default();
        let seen = kinds_seen(&[]);
        ui.toggle_group(5, &seen);
        assert!(ui.off.contains("breaker") && ui.off.contains("budget"));
        assert!(!ui.off.contains("spawn"));
        ui.toggle_group(5, &seen);
        assert!(ui.off.is_empty());
    }

    #[test]
    fn live_tail_adds_at_once_but_holds_rows_while_reading() {
        let mut ui = LogUi::default();
        loaded(
            &mut ui,
            vec![row("2026-11-15T11:00:00Z", "spawn", None, "a")],
        );
        assert!(ui.apply_line(1, row("2026-11-15T11:01:00Z", "exit", None, "b")));
        assert_eq!(ui.floor(1).unwrap().rows[0].kind, "exit");
        // an event is selected: new rows queue under the "n new" bar
        ui.selected = Some("0:a".into());
        assert!(!ui.apply_line(1, row("2026-11-15T11:02:00Z", "wake", None, "c")));
        assert!(!ui.apply_line(1, row("2026-11-15T11:03:00Z", "message", None, "d")));
        assert_eq!(ui.floor(1).unwrap().pending.len(), 2);
        assert_eq!(ui.floor(1).unwrap().rows.len(), 2);
        ui.show_new(1);
        let fl = ui.floor(1).unwrap();
        assert!(fl.pending.is_empty());
        assert_eq!(fl.rows[0].kind, "message", "newest first");
        // scrolled away also holds, and so does tail off
        ui.selected = None;
        ui.scrolled = true;
        assert!(!ui.apply_line(1, row("2026-11-15T11:04:00Z", "pause", None, "e")));
        ui.scrolled = false;
        ui.tail = false;
        assert!(!ui.apply_line(1, row("2026-11-15T11:05:00Z", "resume", None, "f")));
        assert_eq!(ui.floor(1).unwrap().pending.len(), 2);
    }

    #[test]
    fn a_line_already_read_is_not_added_twice() {
        let mut ui = LogUi::default();
        let r = row("2026-11-15T11:00:00Z", "spawn", None, "a");
        loaded(&mut ui, vec![r.clone()]);
        assert!(!ui.apply_line(1, r));
        assert_eq!(ui.floor(1).unwrap().rows.len(), 1);
    }

    #[test]
    fn export_is_oldest_first_jsonl() {
        let a = row("2026-11-15T11:00:00Z", "spawn", None, "a");
        let b = row("2026-11-15T11:01:00Z", "exit", None, "b");
        let s = export_text(&[&b, &a]);
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("spawn") && lines[1].contains("exit"));
    }
}
