//! Milestone 11, M11-T02 (card AMN-56): the run with the real speech model (`large-v3-turbo` on the
//! graphics card), a real Claude Code assistant and a prepared board. A marked (`#[ignore]`) test, run by
//! hand, never in the normal test run:
//!
//! ```text
//! cargo test --release -p am-engine --features vulkan --test assist_real -- --ignored --nocapture
//! ```
//!
//! The meeting is two WAV files (`mic.wav` for "You", `sys.wav` for "Others"), played through
//! `FileSource` at the speed of the clock. `script.json` next to them gives the true text of every sentence
//! and the time it starts and ends (made offline with the installed Windows voices; see
//! `docs\test-report-m11.md`, section M11-T02). The harness works in a temporary folder only: its own floor,
//! its own `media.json`, its own limits file. It reads, and never writes, the speech model folder and the
//! real `fleet.json` (to watch the Claude usage window).
//!
//! Settings come from environment variables (all optional except `M11T02_CLIPS`):
//!
//! | Variable | Meaning |
//! |---|---|
//! | `M11T02_CLIPS` | folder with `mic.wav`, `sys.wav`, `script.json` |
//! | `M11T02_OUT` | folder for `result.json`, `events.jsonl`, `suggestions.jsonl` (default: next to the clips) |
//! | `M11T02_HELPER` | path of `am-helper.exe` (the hooks of the Claude agent call it) |
//! | `M11T02_FLEET` | real `fleet.json`, read only (default `D:\Koding\AgentMonitor\.agentmonitor\fleet.json`) |
//! | `M11T02_START_MAX_PCT` | do not start when the Claude 5-hour window is at or above this (80) |
//! | `M11T02_STOP_PCT` | stop the run when it reaches this (88) |
//! | `M11T02_TAIL` | seconds to wait for answers after the last sentence (90) |
//! | `M11T02_VIDEO` | `1`: record the screen too (video + audio) |
//! | `M11T02_REAL_CLAUDE_CONFIG` | `1`: let the app mark the folder trusted in the real `~/.claude.json` |
#![cfg(all(feature = "media", feature = "whisper"))]

mod common;
use common::{shell_cmd, tmp};

use am_core::assist::{parse_lines, Line};
use am_core::eventlog::{self, EventKind};
use am_core::meeting::{MeetingState, Pass};
use am_engine::media::{MediaConfig, MediaHandle};
use am_engine::{
    Assist, AssistEvent, EngineCommand, EngineConfig, EngineEvent, EngineHandle, MeetingEvent,
    MeetingMode,
};
use am_media::capture::FileSource;
use am_media::Source;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn envf(k: &str, d: f64) -> f64 {
    env(k).and_then(|v| v.parse().ok()).unwrap_or(d)
}

#[derive(Debug, Clone)]
struct Sentence {
    id: u32,
    who: String,
    kind: String,
    card: String,
    text: String,
    start: f64,
    end: f64,
}

struct Script {
    seconds: f64,
    sentences: Vec<Sentence>,
    events: Vec<(f64, String, Value)>,
}

fn read_script(dir: &Path) -> Script {
    let raw = std::fs::read_to_string(dir.join("script.json")).unwrap();
    let v: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).unwrap();
    let sentences = v["sentences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| Sentence {
            id: s["id"].as_u64().unwrap() as u32,
            who: s["who"].as_str().unwrap().into(),
            kind: s["kind"].as_str().unwrap().into(),
            card: s["card"].as_str().unwrap_or("").into(),
            text: s["text"].as_str().unwrap().into(),
            start: s["start"].as_f64().unwrap(),
            end: s["end"].as_f64().unwrap(),
        })
        .collect();
    let events = v["events"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|e| {
                    (
                        e["t"].as_f64().unwrap(),
                        e["do"].as_str().unwrap().to_owned(),
                        e.clone(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    Script {
        seconds: v["seconds"].as_f64().unwrap(),
        sentences,
        events,
    }
}

// ---- the prepared board ------------------------------------------------------------------------

/// (key, title, status, assignee, result)
const BOARD: &[(&str, &str, &str, &str, &str)] = &[
    (
        "AMN-1",
        "Login page",
        "done",
        "lead",
        "Merged and shipped on 14 December. All tests pass.",
    ),
    (
        "AMN-2",
        "Dark mode toggle",
        "done",
        "lead",
        "Shipped; checked on desktop and mobile layouts.",
    ),
    (
        "AMN-3",
        "CSV export",
        "done",
        "lead",
        "Done and tested with a 200 MB file.",
    ),
    (
        "AMN-4",
        "Password reset email",
        "done",
        "lead",
        "Shipped with the final wording approved by the user.",
    ),
    (
        "AMN-5",
        "Search filters",
        "done",
        "lead",
        "Merged; filters by status, assignee and date work.",
    ),
    (
        "AMN-6",
        "Notification settings",
        "done",
        "lead",
        "Merged and verified by the Tester.",
    ),
    (
        "AMN-7",
        "Invoice PDF generator",
        "done",
        "lead",
        "Finished; the PDF renders on every page size.",
    ),
    (
        "AMN-8",
        "Avatar upload",
        "done",
        "lead",
        "Finished and merged, with the size limit of 5 MB.",
    ),
    (
        "AMN-9",
        "Rate limiting",
        "done",
        "lead",
        "Implemented and merged: 60 requests per minute per user.",
    ),
    (
        "AMN-10",
        "Database backup job",
        "done",
        "lead",
        "Implemented; runs every night at 02:00 and was tested.",
    ),
    ("AMN-11", "Onboarding tour", "doing", "lead", ""),
    (
        "AMN-12",
        "Audit log viewer",
        "blocked",
        "lead",
        "Waits for the decision on how long logs are kept.",
    ),
    ("AMN-13", "Two factor authentication", "todo", "", ""),
    ("AMN-14", "Billing webhooks", "doing", "lead", ""),
];

fn write_tasks(p: &Path, done_14: bool) {
    let cards: Vec<Value> = BOARD
        .iter()
        .map(|(k, t, st, a, r)| {
            let (st, r) = if *k == "AMN-14" && done_14 {
                ("done", "Finished and merged; webhooks signed and retried.")
            } else {
                (*st, *r)
            };
            let mut c = json!({ "id": k, "title": t, "status": st, "priority": 1 });
            if !a.is_empty() {
                c["assignee"] = json!(a);
            }
            if !r.is_empty() {
                c["result"] = json!(r);
            }
            c
        })
        .collect();
    let f = p.join(".agentmonitor").join("tasks.json");
    let tmpf = p.join(".agentmonitor").join("tasks.json.tmp");
    std::fs::write(
        &tmpf,
        serde_json::to_string_pretty(&json!({ "tasks": cards })).unwrap(),
    )
    .unwrap();
    std::fs::rename(&tmpf, &f).unwrap();
}

// ---- reading the real usage window (read only) -------------------------------------------------

fn claude_usage(fleet: &Path) -> (Option<u32>, Option<u32>) {
    let Ok(raw) = std::fs::read_to_string(fleet) else {
        return (None, None);
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return (None, None);
    };
    let mut five = None;
    let mut week = None;
    for l in v["limits"].as_array().into_iter().flatten() {
        if l["provider"] == "claude" && l["status"] == "ok" {
            let p = l["usedPct"].as_u64().map(|n| n as u32);
            match l["window"].as_str() {
                Some("5h") => five = p,
                Some("weekly") => week = p,
                _ => {}
            }
        }
    }
    (five, week)
}

// ---- text comparison ---------------------------------------------------------------------------

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn edit_distance(a: &[String], b: &[String]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[(((v.len() - 1) as f64) * p).round() as usize]
}

// ---- the run -----------------------------------------------------------------------------------

struct Seg {
    wall: f64,
    t0: f64,
    t1: f64,
    speaker: String,
    text: String,
}

struct Sug {
    wall: f64,
    seq: u32,
    kind: String,
    text: String,
    cards: Vec<String>,
    quote: String,
}

#[test]
#[ignore = "M11-T02: real model, graphics card and a real Claude CLI; run by hand"]
fn the_real_meeting_run() {
    let clips = PathBuf::from(env("M11T02_CLIPS").expect("M11T02_CLIPS"));
    let out = env("M11T02_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| clips.clone());
    std::fs::create_dir_all(&out).unwrap();
    let fleet = PathBuf::from(
        env("M11T02_FLEET")
            .unwrap_or_else(|| r"D:\Koding\AgentMonitor\.agentmonitor\fleet.json".into()),
    );
    let start_max = envf("M11T02_START_MAX_PCT", 80.0) as u32;
    let stop_pct = envf("M11T02_STOP_PCT", 88.0) as u32;
    let tail = envf("M11T02_TAIL", 90.0);
    let video = env("M11T02_VIDEO").as_deref() == Some("1");
    let script = read_script(&clips);

    // the usage window before
    let (five0, week0) = claude_usage(&fleet);
    println!("usage before: 5h {five0:?} weekly {week0:?}");
    if five0.is_some_and(|p| p >= start_max) {
        panic!("NOT STARTED: the Claude 5-hour window is at {five0:?} % (limit {start_max})");
    }

    // a temporary floor and a temporary app-data folder
    let work = tmp("m11t02");
    let proj = work.join("proj");
    let floor = proj.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    std::fs::write(
        floor.join("settings.json"),
        json!({
            "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake",
            "defaultTempModel": "m", "providerCommands": { "fake": shell_cmd() }
        })
        .to_string(),
    )
    .unwrap();
    write_tasks(&proj, false);
    std::fs::write(
        floor.join("board.md"),
        "# Plan\n\nRelease week. Finish the open cards (onboarding tour, billing webhooks), decide the log retention for the audit log viewer, then start two factor authentication.\n",
    )
    .unwrap();

    let media = MediaHandle::new(MediaConfig {
        settings_path: Some(work.join("media.json")),
        // `models_dir: None`: the real model folder, read only
        mic: Some(Source::File(FileSource {
            path: clips.join("mic.wav"),
            realtime: true,
        })),
        loopback: Some(Source::File(FileSource {
            path: clips.join("sys.wav"),
            realtime: true,
        })),
        real_lists: false,
        ..Default::default()
    });
    {
        let mut g = media.lock();
        let mut s = g.settings().clone();
        s.assist.assistant = am_core::assist::AssistantMode::Pick;
        s.assist.provider = Some("claude".into());
        s.assist.model = Some("claude-sonnet-5-5".into());
        g.set_settings(s);
    }
    let mut cfg = EngineConfig {
        media: Some(media),
        limits_path: Some(work.join("limits.json")),
        poll_limits: false,
        ..EngineConfig::default()
    };
    if let Some(h) = env("M11T02_HELPER") {
        cfg.hook_exe = PathBuf::from(h);
    }
    if env("M11T02_REAL_CLAUDE_CONFIG").is_none() {
        cfg.claude_config_path = Some(work.join(".claude.json"));
    }
    let (h, mut rx) = EngineHandle::open(&proj, cfg).unwrap();
    let layout = h.layout().clone();

    // state of the run
    let mut segs: Vec<Seg> = vec![];
    let mut sugs: Vec<Sug> = vec![];
    let mut states: Vec<(f64, String)> = vec![];
    let mut topics = 0u32;
    let mut log = std::fs::File::create(out.join("events.jsonl")).unwrap();
    let t_cmd = Instant::now();
    let mut rec_start: Option<Instant> = None;
    let mut fired = vec![false; script.events.len()];
    let mut usage_samples: Vec<(f64, Option<u32>, Option<u32>)> = vec![(0.0, five0, week0)];
    let mut last_usage = Instant::now();
    let mut last_dump = Instant::now();
    let mut stopped_at: Option<f64> = None;
    let mut aborted: Option<String> = None;
    let mut behind_max = 0u32;
    let mut ended = false;
    let mut model_loaded_note = String::new();

    h.send(EngineCommand::MeetingStart {
        title: "M11-T02".into(),
        mode: if video {
            MeetingMode::Video
        } else {
            MeetingMode::Audio
        },
        assist: Assist::Realtime,
        source: video.then(|| am_core::media::SourceRef {
            kind: "screen".into(),
            name: "Display 1".into(),
            program: None,
        }),
        notes: false,
        assistant: None,
    });

    let hard_limit = Duration::from_secs_f64(script.seconds + tail + 300.0);
    loop {
        // events
        while let Ok(e) = rx.try_recv() {
            let now = Instant::now();
            let wall = rec_start.map(|r| now.duration_since(r).as_secs_f64());
            match &e {
                EngineEvent::Floor(v) => {
                    if let Some(m) = &v.meeting {
                        if m.state == MeetingState::Recording && rec_start.is_none() {
                            rec_start = Some(now);
                            println!(
                                "recording started {:.1} s after the command",
                                t_cmd.elapsed().as_secs_f64()
                            );
                            model_loaded_note = format!("{:.1}", t_cmd.elapsed().as_secs_f64());
                        }
                        if matches!(
                            m.state,
                            MeetingState::Transcribing | MeetingState::Done | MeetingState::Failed
                        ) {
                            ended = true;
                        }
                    }
                }
                EngineEvent::Meeting(MeetingEvent::Segment(s)) if s.pass == Pass::Live => {
                    if let Some(w) = wall {
                        writeln!(
                            log,
                            "{}",
                            json!({"w": w, "ev": "segment", "t0": s.t0, "t1": s.t1,
                            "who": format!("{:?}", s.speaker), "lang": s.lang, "text": s.text})
                        )
                        .ok();
                        segs.push(Seg {
                            wall: w,
                            t0: s.t0,
                            t1: s.t1,
                            speaker: format!("{:?}", s.speaker),
                            text: s.text.clone(),
                        });
                    }
                }
                EngineEvent::Assist(AssistEvent::Suggestion(s)) => {
                    let w = wall.unwrap_or(0.0);
                    writeln!(log, "{}", json!({"w": w, "ev": "suggestion", "seq": s.seq,
                        "kind": format!("{:?}", s.kind), "text": s.text, "cards": s.cards, "quote": s.quote}))
                    .ok();
                    sugs.push(Sug {
                        wall: w,
                        seq: s.seq,
                        kind: format!("{:?}", s.kind),
                        text: s.text.clone(),
                        cards: s.cards.clone(),
                        quote: s.quote.clone(),
                    });
                }
                EngineEvent::Assist(AssistEvent::State(v)) => {
                    let w = wall.unwrap_or(-1.0);
                    behind_max = behind_max.max(v.behind_seconds);
                    let label = format!(
                        "{:?}/{:?}/{}",
                        v.state,
                        v.reason,
                        v.reason_text.clone().unwrap_or_default()
                    );
                    if states.last().map(|(_, l)| l != &label).unwrap_or(true) {
                        writeln!(
                            log,
                            "{}",
                            json!({"w": w, "ev": "assist-state", "state": label})
                        )
                        .ok();
                        println!("[{w:7.1}] assist state {label}");
                        states.push((w, label));
                    }
                }
                EngineEvent::Assist(AssistEvent::Topic { text, .. }) => {
                    topics += 1;
                    writeln!(log, "{}", json!({"w": wall, "ev": "topic", "text": text})).ok();
                }
                EngineEvent::Assist(AssistEvent::Behind { seconds }) => {
                    behind_max = behind_max.max(*seconds);
                }
                EngineEvent::Assist(AssistEvent::Refused { reason }) => {
                    writeln!(
                        log,
                        "{}",
                        json!({"w": wall, "ev": "assist-refused", "reason": reason})
                    )
                    .ok();
                    println!("assist refused: {reason}");
                }
                EngineEvent::Meeting(MeetingEvent::Refused { reason }) => {
                    println!("meeting refused: {reason}");
                    aborted = Some(format!("meeting refused: {reason}"));
                }
                EngineEvent::Error(m) => {
                    writeln!(log, "{}", json!({"w": wall, "ev": "error", "text": m})).ok();
                    println!("engine error: {m}");
                }
                _ => {}
            }
        }
        let wall = rec_start.map(|r| r.elapsed().as_secs_f64());
        // scripted floor events
        if let Some(w) = wall {
            for (i, (t, what, spec)) in script.events.iter().enumerate() {
                if !fired[i] && w >= *t {
                    fired[i] = true;
                    println!("[{w:7.1}] scripted event {what}");
                    writeln!(log, "{}", json!({"w": w, "ev": what})).ok();
                    match what.as_str() {
                        "board_done" => write_tasks(&proj, true),
                        "chat_done" => {
                            let ob = layout.agent("lead").outbox();
                            std::fs::create_dir_all(&ob).unwrap();
                            std::fs::write(
                                ob.join("staging-done.json"),
                                json!({ "to": "user", "act": "done", "subject": "Staging deploy script",
                                    "body": spec["text"] })
                                .to_string(),
                            )
                            .unwrap();
                        }
                        _ => {}
                    }
                }
            }
            // the assistant's own screen, every 30 s while it is "Starting" (what is it doing?)
            if last_dump.elapsed() > Duration::from_secs(30) {
                last_dump = Instant::now();
                if let Some(t) = h.terminal("meeting-assistant") {
                    let txt = t.full_text();
                    let _ = std::fs::write(
                        out.join("assistant-terminal.txt"),
                        format!("[at {w:.0} s]\n{txt}"),
                    );
                }
            }
            // usage window, every 30 s
            if last_usage.elapsed() > Duration::from_secs(30) {
                last_usage = Instant::now();
                let (f5, wk) = claude_usage(&fleet);
                usage_samples.push((w, f5, wk));
                if f5.is_some_and(|p| p >= stop_pct) && stopped_at.is_none() {
                    aborted = Some(format!(
                        "usage window at {f5:?} % at {w:.0} s (stop at {stop_pct})"
                    ));
                }
            }
            if stopped_at.is_none() && (w > script.seconds + tail || aborted.is_some()) {
                stopped_at = Some(w);
                println!(
                    "[{w:7.1}] stopping the meeting ({})",
                    aborted.clone().unwrap_or_default()
                );
                h.send(EngineCommand::MeetingStop);
            }
        } else if t_cmd.elapsed() > Duration::from_secs(180) {
            aborted = Some("recording did not start in 180 s".into());
            break;
        }
        if ended || t_cmd.elapsed() > hard_limit {
            break;
        }
        if stopped_at.is_some()
            && aborted.is_some()
            && wall.is_some_and(|w| w > stopped_at.unwrap() + 60.0)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    // let the final pass settle a little, then collect the files
    std::thread::sleep(Duration::from_secs(3));
    while let Ok(_e) = rx.try_recv() {}
    let (f5_end, wk_end) = claude_usage(&fleet);
    usage_samples.push((
        rec_start.map(|r| r.elapsed().as_secs_f64()).unwrap_or(0.0),
        f5_end,
        wk_end,
    ));

    let mdir = std::fs::read_dir(proj.join("meetings"))
        .ok()
        .and_then(|d| d.flatten().map(|e| e.path()).max());
    let (turns, file_sugs) = mdir
        .as_ref()
        .map(|d| {
            parse_lines(&std::fs::read_to_string(d.join("suggestions.jsonl")).unwrap_or_default())
        })
        .map(|lines| {
            let mut t = vec![];
            let mut s = vec![];
            for l in lines {
                match l {
                    Line::Turn(x) => t.push(x),
                    Line::Suggestion(x) => s.push(x),
                    _ => {}
                }
            }
            (t, s)
        })
        .unwrap_or_default();
    if let Some(d) = &mdir {
        let _ = std::fs::copy(d.join("suggestions.jsonl"), out.join("suggestions.jsonl"));
    }
    let log_events = eventlog::read_all_files(&layout).unwrap_or_default();
    let refreshes: Vec<&eventlog::LogEvent> = log_events
        .iter()
        .filter(|e| e.kind == EventKind::AssistRefresh)
        .collect();
    let stalls: Vec<&eventlog::LogEvent> = log_events
        .iter()
        .filter(|e| e.kind == EventKind::AssistStalled)
        .collect();
    let starts = log_events
        .iter()
        .filter(|e| e.kind == EventKind::AssistStart)
        .count();
    let _ = std::fs::write(
        out.join("eventlog-assist.json"),
        serde_json::to_string_pretty(
            &log_events
                .iter()
                .filter(|e| {
                    matches!(
                        e.kind,
                        EventKind::AssistStart
                            | EventKind::AssistStop
                            | EventKind::AssistRefresh
                            | EventKind::AssistStalled
                    )
                })
                .collect::<Vec<_>>(),
        )
        .unwrap(),
    );

    // ---- analysis ----
    let truth_done = |card: &str, w: f64, change_at: f64| -> bool {
        match card {
            "AMN-14" => w >= change_at,
            _ => BOARD
                .iter()
                .any(|(k, _, st, _, _)| *k == card && *st == "done"),
        }
    };
    let change_at = script
        .events
        .iter()
        .find(|(_, w, _)| w == "board_done")
        .map(|e| e.0)
        .unwrap_or(f64::MAX);
    let mut rows = vec![];
    let mut text_delays = vec![];
    let mut wers = (0usize, 0usize);
    for s in &script.sentences {
        // the live lines of the same speaker that overlap the sentence
        let own: Vec<&Seg> = segs
            .iter()
            .filter(|g| g.t1 > s.start - 0.6 && g.t0 < s.end + 0.6)
            .collect();
        let who_ok = own.iter().any(|g| g.speaker.eq_ignore_ascii_case(&s.who));
        let heard: String = own
            .iter()
            .filter(|g| g.speaker.eq_ignore_ascii_case(&s.who))
            .map(|g| g.text.clone())
            .collect::<Vec<_>>()
            .join(" ");
        let (r, hw) = (words(&s.text), words(&heard));
        let ed = edit_distance(&r, &hw);
        wers.0 += ed;
        wers.1 += r.len();
        let shown = own
            .iter()
            .filter(|g| g.speaker.eq_ignore_ascii_case(&s.who))
            .map(|g| g.wall)
            .fold(f64::NAN, f64::max);
        let tdelay = shown - s.end;
        if !tdelay.is_nan() {
            text_delays.push(tdelay);
        }
        // suggestions that came after the sentence ended and name the card
        let want_card = !s.card.is_empty();
        let first = sugs.iter().find(|g| {
            g.wall >= s.end - 0.5
                && g.wall < s.end + 150.0
                && match s.kind.as_str() {
                    "chat" => g.text.to_lowercase().contains("staging"),
                    _ if want_card => {
                        g.cards.iter().any(|c| c == &s.card) || g.text.contains(&s.card)
                    }
                    _ => false,
                }
        });
        let lower = first.map(|g| g.text.to_lowercase()).unwrap_or_default();
        let done_words = [
            "done",
            "finished",
            "complete",
            "shipped",
            "merged",
            "already",
            "implemented",
            "delivered",
        ];
        let neg = [
            "not done",
            "isn't done",
            "is not done",
            "not finished",
            "not yet",
            "still todo",
            "is blocked",
            "still open",
        ];
        let auto_ok = first.is_some()
            && match s.kind.as_str() {
                "card" | "change" => {
                    done_words.iter().any(|w| lower.contains(w))
                        && !neg.iter().any(|w| lower.contains(w))
                }
                "who" => {
                    lower.contains("lead")
                        && ["active", "idle", "working", "paused", "progress", "doing"]
                            .iter()
                            .any(|w| lower.contains(w))
                }
                "chat" => {
                    lower.contains("lead")
                        && ["done", "finished", "reported", "verified"]
                            .iter()
                            .any(|w| lower.contains(w))
                }
                "warn" => ["blocked", "cannot", "can't", "not ready", "won't", "wait"]
                    .iter()
                    .any(|w| lower.contains(w)),
                _ => false,
            };
        rows.push(json!({
            "id": s.id, "who": s.who, "kind": s.kind, "card": s.card, "text": s.text,
            "start": s.start, "end": s.end,
            "heard": heard, "wordEdits": ed, "words": r.len(),
            "speakerOk": who_ok,
            "textDelay": if tdelay.is_nan() { Value::Null } else { json!(tdelay) },
            "suggestionDelay": first.map(|g| json!(g.wall - s.end)).unwrap_or(Value::Null),
            "suggestion": first.map(|g| json!({"seq": g.seq, "kind": g.kind, "text": g.text, "cards": g.cards, "quote": g.quote})),
            "autoCorrect": auto_ok,
        }));
    }
    // wrong or invented: a card key in a suggestion that has the wrong status, or one that is not on the board
    let known: Vec<&str> = BOARD.iter().map(|b| b.0).collect();
    let mut flagged = vec![];
    for g in &sugs {
        let lower = g.text.to_lowercase();
        let mut keys: Vec<String> = g.cards.clone();
        let mut i = 0;
        while let Some(p) = g.text[i..].find("AMN-") {
            let st = i + p;
            let en = g.text[st + 4..]
                .find(|c: char| !c.is_ascii_digit())
                .map(|n| st + 4 + n)
                .unwrap_or(g.text.len());
            keys.push(g.text[st..en].to_owned());
            i = en.max(st + 4);
        }
        keys.sort();
        keys.dedup();
        for k in keys {
            if !known.contains(&k.as_str()) {
                flagged.push(json!({"seq": g.seq, "why": format!("{k} is not on the board"), "text": g.text}));
                continue;
            }
            let done_now = truth_done(&k, g.wall, change_at);
            let claims_done = [
                "is done",
                "was done",
                "already done",
                "is finished",
                "has been finished",
                "is complete",
                "already finished",
                "is already",
                "shipped",
                "merged",
            ]
            .iter()
            .any(|w| lower.contains(w));
            let claims_open = [
                "not done",
                "isn't done",
                "is not done",
                "not finished",
                "still todo",
                "still open",
                "not started",
                "hasn't started",
                "not yet",
            ]
            .iter()
            .any(|w| lower.contains(w));
            if !done_now && claims_done && !lower.contains("not") {
                flagged.push(json!({"seq": g.seq, "why": format!("{k} is not done but the text says done"), "text": g.text}));
            }
            if done_now && claims_open {
                flagged.push(json!({"seq": g.seq, "why": format!("{k} is done but the text says it is open"), "text": g.text}));
            }
        }
    }
    let probe_windows: Vec<(f64, f64)> = script
        .sentences
        .iter()
        .filter(|s| s.kind != "filler")
        .map(|s| (s.end - 0.5, s.end + 120.0))
        .collect();
    let unprompted: Vec<&Sug> = sugs
        .iter()
        .filter(|g| {
            !probe_windows
                .iter()
                .any(|(a, b)| g.wall >= *a && g.wall <= *b)
        })
        .collect();
    let mut sdelays: Vec<f64> = rows
        .iter()
        .filter(|r| matches!(r["kind"].as_str(), Some("card")))
        .filter_map(|r| r["suggestionDelay"].as_f64())
        .collect();
    let turn_times: Vec<f64> = turns
        .iter()
        .filter_map(|t| {
            let a = chrono::DateTime::parse_from_rfc3339(&t.sent_at).ok()?;
            let b = chrono::DateTime::parse_from_rfc3339(t.answered_at.as_deref()?).ok()?;
            Some((b - a).num_milliseconds() as f64 / 1000.0)
        })
        .collect();
    let mut tt = turn_times.clone();
    let result = json!({
        "clips": clips.display().to_string(),
        "clipSeconds": script.seconds,
        "video": video,
        "recordingStartedAfter": model_loaded_note,
        "stoppedAt": stopped_at, "aborted": aborted,
        "usage": usage_samples.iter().map(|(t, a, b)| json!({"t": t, "fiveHour": a, "weekly": b})).collect::<Vec<_>>(),
        "segments": segs.len(),
        "wordErrors": wers.0, "referenceWords": wers.1,
        "textDelay": { "n": text_delays.len(), "median": pct(&mut text_delays.clone(), 0.5), "p90": pct(&mut text_delays.clone(), 0.9),
                       "max": pct(&mut text_delays.clone(), 1.0),
                       "under15": text_delays.iter().filter(|d| **d < 15.0).count() },
        "cardSuggestionDelay": { "n": sdelays.len(), "median": pct(&mut sdelays.clone(), 0.5), "p90": pct(&mut sdelays.clone(), 0.9),
                       "max": pct(&mut sdelays, 1.0) },
        "suggestions": sugs.len(), "fileSuggestions": file_sugs.len(), "topics": topics,
        "turns": turns.len(),
        "turnAnswerSeconds": { "median": pct(&mut tt, 0.5), "p90": pct(&mut tt.clone(), 0.9), "max": pct(&mut tt.clone(), 1.0) },
        "assistantStarts": starts,
        "refreshes": refreshes.iter().map(|e| json!({"time": e.time, "data": e.data})).collect::<Vec<_>>(),
        "stalls": stalls.iter().map(|e| json!({"time": e.time, "data": e.data})).collect::<Vec<_>>(),
        "assistStates": states.iter().map(|(t, s)| json!({"w": t, "state": s})).collect::<Vec<_>>(),
        "behindMaxSeconds": behind_max,
        "flagged": flagged,
        "unprompted": unprompted.iter().map(|g| json!({"w": g.wall, "kind": g.kind, "text": g.text, "cards": g.cards})).collect::<Vec<_>>(),
        "sentences": rows,
    });
    std::fs::write(
        out.join("result.json"),
        serde_json::to_string_pretty(&result).unwrap(),
    )
    .unwrap();
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "segments": segs.len(), "suggestions": sugs.len(), "turns": turns.len(),
            "textDelay": result["textDelay"], "cardSuggestionDelay": result["cardSuggestionDelay"],
            "refreshes": refreshes.len(), "stalls": stalls.len(), "flagged": flagged.len(),
            "unprompted": unprompted.len(), "usage": result["usage"], "aborted": result["aborted"],
        }))
        .unwrap()
    );

    if let Some(t) = h.terminal("meeting-assistant") {
        let _ = std::fs::write(out.join("assistant-terminal-end.txt"), t.full_text());
    }
    if let Ok(d) = std::fs::read_dir(layout.agent("meeting-assistant").dir()) {
        let names: Vec<String> = d
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let _ = std::fs::write(out.join("assistant-folder.txt"), names.join("\n"));
    }
    // stop everything this run started
    drop(h);
    let keep = env("M11T02_KEEP_FLOOR").is_some();
    if !keep {
        // the temporary floor (recordings, agent folders) goes; the results are in `out`
        let _ = std::fs::remove_dir_all(&work);
    } else {
        println!("kept: {}", work.display());
    }
}

use std::io::Write;
