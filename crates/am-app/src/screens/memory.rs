//! S4 Agent detail, Memory tab and the Clear flow (mockup: design/agent-detail.html, `#memory`,
//! `#clear`). Shows `memory.md` (Rules pinned, notes oldest first), `handoff.md` (newest first,
//! 12 kept), the archive index and the raw archive files word for word, with the size against the
//! cap, a plain text search, "Compact now" and the clear dialog.

use iced::widget::{button, column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, ClearPhase, ClearState, MemFile, Message};
use crate::bridge::ClearStep;
use crate::model::*;
use crate::screens::tabs::dialog_frame;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

/// Cap entered in KB (2 KB is the engine minimum).
pub fn parse_cap_kb(s: &str) -> Option<u64> {
    let kb: u64 = s.trim().parse().ok()?;
    let bytes = kb.checked_mul(1024)?;
    (MEMORY_CAP_MIN..=64 * 1024 * 1024)
        .contains(&bytes)
        .then_some(bytes)
}

/// Lines of `text` that contain `q` (case-insensitive), with their line number, at most `max`.
pub fn search_lines(text: &str, q: &str, max: usize) -> Vec<(usize, String)> {
    let q = q.to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.to_lowercase().contains(&q))
        .take(max)
        .map(|(i, l)| (i + 1, l.trim().to_string()))
        .collect()
}

pub fn view<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    let key = app.active_floor_id().map(|f| (f, a.id.clone()));
    let Some(d) = key.and_then(|k| app.mem_ui.data.get(&k)) else {
        return container(
            column![
                label("Reading the memory files…", TS_MD, t.text_muted),
                btn(
                    &t,
                    "Retry",
                    Btn::Default,
                    Some(Message::Retry(crate::bridge::RetryTarget::Memory(
                        a.id.clone()
                    )))
                ),
            ]
            .spacing(SP_3)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .into();
    };
    let file = app.mem_ui.file.clone().unwrap_or(MemFile::Memory);
    let fid = app.active_floor_id();

    // ---- top bar: size against the cap, actions
    let pct = if d.cap_bytes == 0 {
        0
    } else {
        ((d.memory_bytes * 100) / d.cap_bytes).min(100) as u8
    };
    let near = pct >= 90;
    let bar = container(
        row![
            bold("Memory", TS_LG, t.text),
            label(
                format!(
                    "memory.md {} of {} cap",
                    fmt_bytes(d.memory_bytes),
                    fmt_bytes(d.cap_bytes)
                ),
                TS_SM,
                if near { t.warn } else { t.text_muted }
            ),
            meter(&t, pct, 120.0),
            if near {
                tag("near cap: oldest notes move next", t.warn)
            } else {
                tag("Rules never move", t.text_faint)
            },
            grow(),
            btn_sm(
                &t,
                "Refresh",
                Btn::Ghost,
                Some(Message::MemRefresh(a.id.clone()))
            ),
            btn_sm(&t, "Cap…", Btn::Default, Some(Message::MemCapOpen)),
            btn_sm(
                &t,
                "Compact now",
                Btn::Default,
                Some(Message::MemCompact(a.id.clone()))
            ),
            btn_sm(
                &t,
                "Clear…",
                Btn::Danger,
                (!a.is_archived()).then(|| Message::Clear(a.id.clone()))
            ),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_4]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface));

    // ---- file list
    let n_hand = d.handoff_sections.len();
    let mut files = column![].spacing(SP_1);
    let file_btn = |f: MemFile, name: String, sub: String| {
        let on = file == f;
        let (bg, fg) = if on {
            (t.bg_selected, t.text)
        } else {
            (iced::Color::TRANSPARENT, t.text_muted)
        };
        button(column![mono(name, TS_SM, fg), label(sub, TS_XS, t.text_faint)].spacing(2))
            .width(Length::Fill)
            .padding(Padding::from([SP_2, SP_3]))
            .style(move |_, _| button::Style {
                background: Some(iced::Background::Color(bg)),
                text_color: fg,
                border: iced::Border {
                    radius: R_MD.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .on_press(Message::MemFile(f))
    };
    files = files.push(file_btn(
        MemFile::Memory,
        "memory.md".into(),
        format!(
            "{} of {}",
            fmt_bytes(d.memory_bytes),
            fmt_bytes(d.cap_bytes)
        ),
    ));
    files = files.push(file_btn(
        MemFile::Handoff,
        "handoff.md".into(),
        format!("{n_hand} of {HANDOFF_KEEP} sections"),
    ));
    files = files.push(file_btn(
        MemFile::Index,
        "memory-archive.md".into(),
        format!("{} lines (index)", d.archive_index.len()),
    ));
    for f in &d.archive_files {
        let n = d.archive_index.iter().filter(|e| &e.file == f).count();
        files = files.push(file_btn(
            MemFile::Raw(f.clone()),
            f.clone(),
            format!("{n} moved sections, word for word"),
        ));
    }
    let search = undo_input(
        UndoKey::new("memory.search", app.undo_scope("")),
        "Search all files",
        &app.mem_ui.search,
        Message::MemSearch,
    )
    .size(TS_SM)
    .padding(Padding::from([5.0, SP_2]))
    .style(move |_, s| input_style(&t, s, false));
    let side = container(column![search, vgap(SP_2), files].spacing(SP_1))
        .padding(SP_3)
        .width(Length::Fixed(260.0))
        .height(Length::Fill)
        .style(move |_| fill(t.bg_surface));

    // ---- main
    let main: Element<'a, Message> = if !app.mem_ui.search.trim().is_empty() {
        search_results(app, d, a)
    } else {
        match &file {
            MemFile::Memory => memory_main(app, d),
            MemFile::Handoff => handoff_main(app, d),
            MemFile::Index => index_main(app, d),
            MemFile::Raw(name) => {
                let text = fid
                    .and_then(|f| app.mem_ui.archive.get(&(f, a.id.clone(), name.clone())))
                    .cloned();
                raw_main(app, name, text)
            }
        }
    };
    column![
        bar,
        hline(&t),
        row![
            side,
            vsep(&t),
            container(main).width(Length::Fill).height(Length::Fill)
        ]
        .height(Length::Fill)
    ]
    .into()
}

fn pad<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    scrollable(container(content).padding(SP_5).width(Length::Fill))
        .height(Length::Fill)
        .into()
}

fn memory_main<'a>(app: &'a App, d: &'a MemoryData) -> Element<'a, Message> {
    let t = app.t;
    let head = row![
        bold("memory.md", TS_LG, t.text),
        grow(),
        segmented(
            &t,
            vec![
                ("Sections".to_string(), false),
                ("Source".to_string(), true)
            ],
            app.mem_ui.source,
            Message::MemSource
        ),
    ]
    .align_y(Alignment::Center);
    if app.mem_ui.source {
        return pad(column![head, mono(d.memory.clone(), TS_SM, t.text),]
            .spacing(SP_3)
            .into());
    }
    let secs = split_sections(&d.memory);
    let mut col = column![head].spacing(SP_3);
    if secs.is_empty() {
        col = col.push(empty_state(
            &t,
            "memory.md is empty",
            "The agent writes durable notes here; the Rules section is never moved.",
            None,
        ));
    }
    let mut marked = false;
    for (h, body) in secs {
        let rules = is_rules_heading(&h);
        let mut top = row![bold(h.clone(), TS_MD, t.text)]
            .spacing(SP_2)
            .align_y(Alignment::Center);
        if rules {
            top = top.push(tag("🔒 pinned, never moved", t.ok));
        } else if !marked {
            marked = true;
            top = top.push(tag("moves first", t.warn));
        }
        let (bg, line) = if rules {
            (t.accent_weak, t.accent)
        } else {
            (t.bg_surface, t.border)
        };
        col = col.push(
            container(column![top, mono(body, TS_SM, t.text_muted)].spacing(SP_2))
                .padding(SP_3)
                .width(Length::Fill)
                .style(move |_| boxed(bg, line, R_MD)),
        );
    }
    pad(col.into())
}

fn handoff_main<'a>(app: &'a App, d: &'a MemoryData) -> Element<'a, Message> {
    let t = app.t;
    let n = d.handoff_sections.len();
    let head = row![
        bold("handoff.md", TS_LG, t.text),
        label(
            format!("showing {n} of {HANDOFF_KEEP}, newest first"),
            TS_SM,
            t.text_muted
        ),
        grow(),
        segmented(
            &t,
            vec![
                ("Sections".to_string(), false),
                ("Source".to_string(), true)
            ],
            app.mem_ui.source,
            Message::MemSource
        ),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);
    if app.mem_ui.source {
        return pad(column![head, mono(d.handoff.clone(), TS_SM, t.text)]
            .spacing(SP_3)
            .into());
    }
    let bodies = split_sections(&d.handoff);
    let mut col = column![head].spacing(SP_3);
    if n == 0 {
        col = col.push(label(
            "No sections yet. The agent writes one per piece of work.",
            TS_MD,
            t.text_faint,
        ));
    }
    // Newest touched first, the same order the trim uses (oldest `touched` moves out first);
    // a section with no readable time ranks by its place in the file (M4-R17).
    let order = handoff_order(&d.handoff_sections);
    for (rank, &idx) in order.iter().enumerate() {
        let h = &d.handoff_sections[idx];
        let i = order.len() - 1 - rank;
        let body = bodies
            .iter()
            .find(|(title, _)| *title == h.title)
            .map(|(_, b)| b.clone())
            .unwrap_or_default();
        let body = body
            .lines()
            .filter(|l| !l.trim_start().starts_with("_touched:"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut top = row![bold(h.title.clone(), TS_MD, t.text)]
            .spacing(SP_2)
            .align_y(Alignment::Center);
        if let Some(touched) = &h.touched {
            top = top.push(label(format!("touched {touched}"), TS_XS, t.text_faint));
        }
        if i == 0 && n >= HANDOFF_KEEP {
            top = top.push(tag("moves out at #13", t.warn));
        }
        col = col.push(
            container(
                column![top, mono(body.trim().to_string(), TS_SM, t.text_muted)].spacing(SP_2),
            )
            .padding(SP_3)
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_surface, t.border, R_MD)),
        );
    }
    pad(col.into())
}

/// Indexes of the handoff sections, newest first. Sections with a `touched` time sort by it;
/// the others by their position in the file (later = newer).
pub fn handoff_order(secs: &[HandoffSec]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..secs.len()).collect();
    idx.sort_by(|&a, &b| {
        let ka = (secs[a].touched.clone().unwrap_or_default(), a);
        let kb = (secs[b].touched.clone().unwrap_or_default(), b);
        kb.cmp(&ka)
    });
    idx
}

fn index_main<'a>(app: &'a App, d: &'a MemoryData) -> Element<'a, Message> {
    let t = app.t;
    let mut col = column![
        bold("memory-archive.md", TS_LG, t.text),
        label(
            "One line per moved section. Click a line to open the raw file: the text is kept word for word.",
            TS_SM,
            t.text_muted
        ),
    ]
    .spacing(SP_3);
    if d.archive_index.is_empty() {
        col = col.push(label(
            "Nothing has moved yet. Memory is under its cap and handoff has 12 sections or fewer.",
            TS_MD,
            t.text_faint,
        ));
    }
    for e in d.archive_index.iter().rev() {
        let file = e.file.clone();
        col = col.push(
            button(
                row![
                    label(e.time.clone(), TS_XS, t.text_faint).width(Length::Fixed(150.0)),
                    tag(e.source.clone(), t.text_muted),
                    label(ellipsize(&e.title, 60), TS_SM, t.text).width(Length::Fill),
                    mono(e.file.clone(), TS_XS, t.accent),
                    label(fmt_bytes(e.bytes), TS_XS, t.text_faint),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([SP_2, SP_3]))
            .style(move |_, _| button::Style {
                background: Some(iced::Background::Color(t.bg_surface)),
                text_color: t.text,
                border: iced::Border {
                    color: t.border,
                    width: 1.0,
                    radius: R_MD.into(),
                },
                ..Default::default()
            })
            .on_press(Message::MemFile(MemFile::Raw(file))),
        );
    }
    pad(col.into())
}

fn raw_main<'a>(app: &'a App, name: &str, text: Option<String>) -> Element<'a, Message> {
    let t = app.t;
    pad(column![
        row![
            bold(name.to_string(), TS_LG, t.text),
            tag("word for word", t.ok),
            grow(),
            btn_sm(
                &t,
                "← Index",
                Btn::Default,
                Some(Message::MemFile(MemFile::Index))
            ),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
        match text {
            Some(x) => mono(x, TS_SM, t.text),
            None => label("Reading…", TS_MD, t.text_faint),
        }
    ]
    .spacing(SP_3)
    .into())
}

fn search_results<'a>(app: &'a App, d: &'a MemoryData, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    let q = app.mem_ui.search.trim().to_string();
    type Hit = (usize, String);
    let mut groups: Vec<(MemFile, String, Vec<Hit>)> = vec![
        (
            MemFile::Memory,
            "memory.md".into(),
            search_lines(&d.memory, &q, 20),
        ),
        (
            MemFile::Handoff,
            "handoff.md".into(),
            search_lines(&d.handoff, &q, 20),
        ),
    ];
    let idx: String = d
        .archive_index
        .iter()
        .map(|e| format!("{} {} {}", e.source, e.file, e.title))
        .collect::<Vec<_>>()
        .join("\n");
    groups.push((
        MemFile::Index,
        "memory-archive.md".into(),
        search_lines(&idx, &q, 20),
    ));
    if let Some(fid) = app.active_floor_id() {
        for f in &d.archive_files {
            if let Some(text) = app.mem_ui.archive.get(&(fid, a.id.clone(), f.clone())) {
                groups.push((
                    MemFile::Raw(f.clone()),
                    f.clone(),
                    search_lines(text, &q, 20),
                ));
            }
        }
    }
    let total: usize = groups.iter().map(|g| g.2.len()).sum();
    let mut col = column![
        row![
            bold(
                format!("{total} hit{} for “{q}”", if total == 1 { "" } else { "s" }),
                TS_LG,
                t.text
            ),
            grow(),
            btn_sm(
                &t,
                "Clear search",
                Btn::Default,
                Some(Message::MemSearch(String::new()))
            ),
        ]
        .align_y(Alignment::Center),
        label(
            "Raw archive files are searched once opened.",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_2);
    for (f, name, hits) in groups {
        if hits.is_empty() {
            continue;
        }
        let mut g = column![button(mono(name, TS_SM, t.accent))
            .padding(0)
            .style(move |_, _| button::Style {
                text_color: t.accent,
                ..Default::default()
            })
            .on_press(Message::MemFile(f))]
        .spacing(2);
        for (n, line) in hits {
            g = g.push(
                row![
                    mono(format!("{n:>4}"), TS_XS, t.text_faint),
                    label(ellipsize(&line, 110), TS_SM, t.text)
                ]
                .spacing(SP_3),
            );
        }
        col = col.push(
            container(g)
                .padding(SP_3)
                .width(Length::Fill)
                .style(move |_| boxed(t.bg_surface, t.border, R_MD)),
        );
    }
    pad(col.into())
}

// ---- dialogs --------------------------------------------------------------------------------------

/// What the memory cap box keeps of the typed text: digits, at most 5.
pub fn normalize_cap(s: String) -> String {
    s.chars().filter(char::is_ascii_digit).take(5).collect()
}

pub fn cap_dialog<'a>(app: &'a App, value: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let ok = parse_cap_kb(value).is_some();
    let input = undo_input_with(
        UndoKey::new("memory.cap", app.undo_scope("")),
        "32",
        value,
        normalize_cap,
        Message::MemCapEdit,
    )
    .on_submit(Message::MemCapSave)
    .font(MONO)
    .size(TS_MD)
    .width(Length::Fixed(120.0))
    .padding(Padding::from([6.0, SP_3]))
    .style(move |_, s| input_style(&t, s, !ok));
    let body = column![
        label("Memory cap for this folder, in KB", TS_SM, t.text_muted),
        row![input, label("KB", TS_MD, t.text_muted)]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        label(
            format!(
                "At least 2 KB. Default {} KB. Going over the cap moves the oldest notes to the archive; Rules never move. Saving trims every agent of this folder now.",
                MEMORY_CAP_DEFAULT / 1024
            ),
            TS_XS,
            if ok { t.text_faint } else { t.danger }
        ),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
        btn(&t, "Save", Btn::Primary, ok.then_some(Message::MemCapSave)),
    ]
    .spacing(SP_2);
    dialog_frame(&t, "Memory size cap", body.into(), foot.into())
}

fn step<'a>(t: &Tokens, n: u8, text: &str, state: StepState) -> Element<'a, Message> {
    let (glyph, color) = match state {
        StepState::Todo => ("○", t.text_faint),
        StepState::Now => ("◐", t.accent),
        StepState::Done => ("●", t.ok),
    };
    row![
        label(glyph, TS_MD, color),
        label(
            format!("{n}. {text}"),
            TS_MD,
            if state == StepState::Todo {
                t.text_faint
            } else {
                t.text
            }
        ),
    ]
    .spacing(SP_2)
    .into()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepState {
    Todo,
    Now,
    Done,
}

pub fn clear_dialog<'a>(app: &'a App, c: &'a ClearState) -> Element<'a, Message> {
    let t = app.t;
    let steps = |s: [StepState; 3]| {
        column![
            step(
                &t,
                1,
                "Summary: the agent saves handoff.md and memory.md",
                s[0]
            ),
            step(&t, 2, "Reset: the context is cleared (/clear)", s[1]),
            step(&t, 3, "Brief: the start brief is typed in again", s[2]),
        ]
        .spacing(SP_2)
    };
    let ctx = |v: Option<u8>| v.map_or("n/a".to_string(), |p| format!("{p}%"));
    let (body, foot): (Element<'a, Message>, Element<'a, Message>) = match &c.phase {
        ClearPhase::Confirm => {
            let (before, paused) = app.agent(&c.agent).map_or((None, false), |a| {
                (a.context_pct, a.queue.pause.is_paused())
            });
            // R4.3: a paused queue cannot take the summary request, so ask first.
            let note = if paused {
                "This agent's queue is paused, so it cannot write a summary. Clear without a summary? The app stamps handoff.md itself and resets."
            } else {
                "The summary goes first so nothing is lost. If the agent does not finish it in time, the app stamps handoff.md itself and resets anyway."
            };
            (
                column![
                    label(
                        format!(
                            "Clear the context of {} (now {} used)?",
                            c.name,
                            ctx(before)
                        ),
                        TS_MD,
                        t.text
                    ),
                    steps([StepState::Todo; 3]),
                    label(note, TS_SM, if paused { t.warn } else { t.text_muted }),
                ]
                .spacing(SP_3)
                .into(),
                row![
                    grow(),
                    btn(&t, "Cancel", Btn::Default, Some(Message::ClearClose)),
                    btn(
                        &t,
                        if paused {
                            "Clear without a summary"
                        } else {
                            "Save summary and clear"
                        },
                        Btn::Danger,
                        Some(Message::ClearGo)
                    ),
                ]
                .spacing(SP_2)
                .into(),
            )
        }
        ClearPhase::Running {
            since,
            stage,
            result,
            ..
        } => (
            column![
                label(format!("Clearing {}…", c.name), TS_MD, t.text),
                steps(match stage {
                    ClearStep::Summary => [StepState::Now, StepState::Todo, StepState::Todo],
                    ClearStep::Reset => [StepState::Done, StepState::Now, StepState::Todo],
                    ClearStep::Brief | ClearStep::Done => {
                        [StepState::Done, StepState::Done, StepState::Now]
                    }
                }),
                label(
                    format!(
                        "{}{} s so far. You can close this window; the clear carries on.",
                        match (stage, result) {
                            (ClearStep::Summary, _) => "Waiting for the summary. ".to_owned(),
                            (_, Some(r)) => format!("Summary step: {r}. "),
                            _ => String::new(),
                        },
                        since.elapsed().as_secs()
                    ),
                    TS_SM,
                    t.text_muted
                ),
            ]
            .spacing(SP_3)
            .into(),
            row![
                grow(),
                btn(&t, "Close", Btn::Default, Some(Message::ClearClose))
            ]
            .spacing(SP_2)
            .into(),
        ),
        ClearPhase::Done {
            ctx_before,
            ctx_after,
            result,
        } => (
            column![
                label(format!("Cleared {}.", c.name), TS_MD, t.text),
                label(
                    format!("Summary step: {}.", result.as_deref().unwrap_or("n/a")),
                    TS_SM,
                    t.text_muted
                ),
                steps([StepState::Done; 3]),
                label(
                    format!(
                        "Context: {} before, {} now (the CLI reports it with the next turn).",
                        ctx(*ctx_before),
                        ctx(*ctx_after)
                    ),
                    TS_SM,
                    t.text_muted
                ),
                label(
                    "The summary is in handoff.md on the Memory tab.",
                    TS_SM,
                    t.text_muted
                ),
            ]
            .spacing(SP_3)
            .into(),
            row![
                grow(),
                btn(&t, "Close", Btn::Default, Some(Message::ClearClose)),
                btn(
                    &t,
                    "Open handoff.md",
                    Btn::Primary,
                    Some(Message::ClearOpenHandoff)
                ),
            ]
            .spacing(SP_2)
            .into(),
        ),
    };
    dialog_frame(&t, &format!("Clear {}", c.name), body, foot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_is_ordered_by_touched_time_not_file_position() {
        let sec = |t: &str, at: Option<&str>| HandoffSec {
            title: t.into(),
            touched: at.map(str::to_owned),
        };
        // File order: B (touched last week), A (yesterday), C (no readable time).
        let v = vec![
            sec("B", Some("2026-11-10T09:00:00Z")),
            sec("A", Some("2026-11-16T09:00:00Z")),
            sec("C", None),
        ];
        let titles: Vec<&str> = handoff_order(&v)
            .iter()
            .map(|&i| v[i].title.as_str())
            .collect();
        assert_eq!(
            titles,
            vec!["A", "B", "C"],
            "newest first; no time ranks oldest"
        );
    }

    #[test]
    fn rules_heading_follows_the_core_rule() {
        assert!(is_rules_heading("📏 Rules (never moved)"));
        assert!(is_rules_heading("Rules"));
        assert!(!is_rules_heading("Notes about rules of thumb"));
    }

    #[test]
    fn cap_parses_kb_with_a_2_kb_floor() {
        assert_eq!(parse_cap_kb("32"), Some(32 * 1024));
        assert_eq!(parse_cap_kb(" 2 "), Some(2048));
        assert_eq!(parse_cap_kb("1"), None);
        assert_eq!(parse_cap_kb(""), None);
        assert_eq!(parse_cap_kb("abc"), None);
    }

    #[test]
    fn search_is_case_insensitive_and_numbered() {
        let hits = search_lines(
            "one\nHalf-Even rounding\nthree\nhalf-even again",
            "half-even",
            10,
        );
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].0, 2);
        assert!(search_lines("x", "", 5).is_empty());
        assert_eq!(search_lines("a\na\na", "a", 2).len(), 2);
    }
}
