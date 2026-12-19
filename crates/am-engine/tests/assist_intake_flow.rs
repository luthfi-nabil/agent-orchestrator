//! Milestone 11, M11-B06: taking in the meeting assistant's suggestions. A fake provider (a plain
//! shell) stands in for the CLI; the test writes the assistant's outbox files itself.
//!
//! Criteria: F19.3f (suggest-only: every other message, spawn request and agent request is refused,
//! `tasks.json` and `board.md` stay as they were), F19.3g (kind, time, at most 240 characters, a
//! card key not on the board is dropped, at most 5 per answer), F19.3h (the same suggestion twice is
//! shown once), F19.5b (marks and the pinned list of a past meeting), F19.5c (the notes temp is
//! given `suggestions.jsonl`; checked in `meeting_notes.rs`), F19.8d (log without any text).
#![cfg(feature = "media")]
#![allow(dead_code)]

mod common;
use common::{shell_cmd, tmp, Rig};

use am_core::assist::{AssistSettings, AssistState, DUTY_ASSIST};
use am_core::eventlog::{self, EventKind};
use am_core::meeting::MeetingState;
use am_core::queue::{ItemState, PauseKind};
use am_engine::media::{MediaConfig, MediaHandle};
use am_engine::provider::{
    Capabilities, ClaudeProvider, LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry,
};
use am_engine::provider_login::LoginState;
use am_engine::{
    Assist, AssistEvent, EngineCommand, EngineConfig, EngineEvent, GuardView, MeetingMode,
};
use am_media::capture::FileSource;
use am_media::speech::{Backend, LoadInfo, LoadRequest, Segment};
use am_media::wav::WavAppender;
use am_media::Source;
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ID: &str = "meeting-assistant";

// ---- the fake provider -------------------------------------------------------------------------

/// A shell that reads Claude Code's hooks. `login` is what the login check says (`None`: no check).
struct Prov {
    name: &'static str,
    login: Option<Arc<Mutex<LoginState>>>,
}

impl am_engine::Provider for Prov {
    fn name(&self) -> &str {
        self.name
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        am_engine::GenericProvider {
            name: self.name.into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        ClaudeProvider::default().parse_telemetry(line)
    }
    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }
    fn mid_turn_input(&self) -> MidTurnInput {
        MidTurnInput::Join
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            login_check: self.login.is_some(),
            ..ClaudeProvider::default().capabilities()
        }
    }
    fn check_login(
        &self,
        _command: &str,
        _runner: &dyn am_engine::provider_login::Runner,
    ) -> LoginState {
        match &self.login {
            Some(l) => l.lock().unwrap().clone(),
            None => LoginState::NotRequired,
        }
    }
}

struct Fake;

impl Backend for Fake {
    fn load(&mut self, _r: &LoadRequest) -> am_media::Result<LoadInfo> {
        Ok(LoadInfo {
            gpu: true,
            device: "fake card".into(),
            memory_bytes: 1 << 30,
        })
    }
    fn lang_probs(&mut self, _a: &[f32]) -> am_media::Result<Vec<(String, f32)>> {
        Ok(vec![("en".into(), 0.9)])
    }
    fn transcribe(
        &mut self,
        a: &[f32],
        _l: Option<&str>,
        _p: &str,
    ) -> am_media::Result<Vec<Segment>> {
        Ok(vec![Segment {
            start: 0.0,
            end: a.len() as f64 / 16_000.0,
            text: "words".into(),
            lang: None,
            no_speech_prob: 0.0,
        }])
    }
    fn unload(&mut self) {}
}

fn tone_file(path: &Path, secs: u32) {
    let mut w = WavAppender::create(path, 1, 16_000).unwrap();
    for s in 0..secs {
        let b: Vec<f32> = (0..16_000)
            .map(|i| {
                let t = s as f64 + i as f64 / 16_000.0;
                0.4 * (t * 2.0 * std::f64::consts::PI * 220.0).sin() as f32
            })
            .collect();
        w.write_f32(&b).unwrap();
    }
    w.finish().unwrap();
}

// ---- the rig -----------------------------------------------------------------------------------

struct W {
    r: Rig,
    login: Arc<Mutex<LoginState>>,
}

struct Opts {
    assist: Box<dyn Fn(&mut AssistSettings)>,
    /// Extra keys of the floor's `settings.json`.
    settings: serde_json::Value,
    login: bool,
    tweak: Box<dyn Fn(&mut EngineConfig)>,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            assist: Box::new(|_| {}),
            settings: json!({}),
            login: false,
            tweak: Box::new(|_| {}),
        }
    }
}

fn world(o: Opts) -> W {
    let dir = tmp("assist");
    tone_file(&dir.join("mic.wav"), 150);
    tone_file(&dir.join("sys.wav"), 150);
    let media = MediaHandle::new(MediaConfig {
        settings_path: Some(dir.join("media.json")),
        models_dir: Some(dir.join("models")),
        backend: Some(Arc::new(|| Box::new(Fake))),
        mic: Some(Source::File(FileSource {
            path: dir.join("mic.wav"),
            realtime: true,
        })),
        loopback: Some(Source::File(FileSource {
            path: dir.join("sys.wav"),
            realtime: true,
        })),
        free_bytes: Some(Arc::new(|_| 500 * 1024 * 1024 * 1024)),
        check_every: Duration::from_millis(150),
        real_lists: false,
        ..Default::default()
    });
    {
        let mut g = media.lock();
        let mut s = g.settings().clone();
        (o.assist)(&mut s.assist);
        g.set_settings(s);
    }
    let p = dir.join("proj");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let mut st = json!({
        "leadProvider": "claude", "leadModel": "lead-model", "defaultProvider": "claude",
        "defaultTempModel": "m",
        "providerCommands": { "claude": shell_cmd(), "claude2": shell_cmd() }
    });
    for (k, v) in o.settings.as_object().unwrap() {
        st[k] = v.clone();
    }
    std::fs::write(floor.join("settings.json"), st.to_string()).unwrap();
    let login = Arc::new(Mutex::new(LoginState::NotLoggedIn("sign in please".into())));
    let mut c = common::cfg();
    c.limits_path = Some(dir.join("limits.json"));
    c.poll_limits = false;
    c.trust_folders = false;
    c.media = Some(media.clone());
    c.submit_timeout = Duration::from_secs(2);
    c.assist_stop_wait = Duration::from_secs(2);
    c.providers = vec![
        Arc::new(Prov {
            name: "claude",
            login: o.login.then(|| login.clone()),
        }),
        Arc::new(Prov {
            name: "claude2",
            login: None,
        }),
    ];
    (o.tweak)(&mut c);
    let r = Rig::open_with(&p, c);
    // a Realtime recording needs the speech model on the PC (M11-B03): a file that looks like one
    let model = dir.join("fake-model.bin");
    let mut b = b"lmgg".to_vec();
    b.resize(11_000_000, 0);
    std::fs::write(&model, b).unwrap();
    r.h.send(EngineCommand::ModelUseFile { path: model });
    std::thread::sleep(Duration::from_millis(300));
    W { r, login }
}

fn hook(r: &Rig, agent: &str, ev: &str, payload: serde_json::Value) {
    let tele = r.h.layout().agent(agent).telemetry_events();
    std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(tele)
        .unwrap();
    writeln!(f, "{}", json!({ "ev": ev, "payload": payload })).unwrap();
}

fn statusline(r: &Rig, agent: &str, payload: serde_json::Value) {
    hook(r, agent, "statusline", payload);
}

fn tokens(total_in: u64) -> serde_json::Value {
    json!({ "context_window": { "total_input_tokens": total_in, "total_output_tokens": 0,
        "current_usage": { "input_tokens": total_in, "output_tokens": 0,
            "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0 } } })
}

impl W {
    fn start(&mut self, title: &str, assist: Assist) {
        self.r.h.send(EngineCommand::MeetingStart {
            title: title.into(),
            mode: MeetingMode::Audio,
            assist,
            source: None,
            notes: false,
            assistant: None,
        });
        self.r.wait("recording", |r| {
            r.view()
                .meeting
                .as_ref()
                .is_some_and(|m| m.state == MeetingState::Recording)
        });
    }
    fn assist_view(&mut self) -> Option<am_core::assist::AssistView> {
        self.r.drain();
        self.r.events.iter().rev().find_map(|e| match e {
            EngineEvent::Assist(AssistEvent::State(v)) => Some(v.clone()),
            _ => None,
        })
    }
    fn states(&mut self) -> Vec<AssistState> {
        self.r.drain();
        self.r
            .events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Assist(AssistEvent::State(v)) => Some(v.state),
                _ => None,
            })
            .collect()
    }
    fn assistant(&mut self) -> Option<am_engine::AgentView> {
        self.r
            .view()
            .agents
            .into_iter()
            .find(|a| a.record.duty == DUTY_ASSIST)
    }
    /// Take the brief through the hooks, so the assistant sits idle.
    fn settle(&mut self) {
        self.r.wait("assistant running", |r| r.running(ID));
        hook(
            &self.r,
            ID,
            "SessionStart",
            json!({"source": "startup", "model": "m"}),
        );
        self.r.wait("brief delivering", |r| {
            r.queue(ID).is_some_and(|q| {
                q.items
                    .iter()
                    .any(|i| i.item.state == ItemState::Delivering)
            })
        });
        hook(&self.r, ID, "UserPromptSubmit", json!({"prompt": "brief"}));
        hook(&self.r, ID, "Stop", json!({}));
    }
    fn guard(&mut self) -> Option<GuardView> {
        self.r.drain();
        self.r.events.iter().rev().find_map(|e| match e {
            EngineEvent::Guard(g) => Some((**g).clone()),
            _ => None,
        })
    }
    fn has_pause(&mut self, agent: &str, kind: PauseKind) -> bool {
        self.r
            .queue(agent)
            .is_some_and(|q| q.pause_reasons.iter().any(|p| p.reason == kind))
    }
    fn log(&self) -> Vec<eventlog::LogEvent> {
        eventlog::read_all(self.r.h.layout()).unwrap()
    }
    fn stop_meeting(&mut self) {
        self.r.h.send(EngineCommand::MeetingStop);
    }
}

/// Wait until the latest assistant state matches.
fn wait_state(w: &mut W, what: &str, f: impl Fn(&am_core::assist::AssistView) -> bool) {
    let t = std::time::Instant::now();
    while t.elapsed() < Duration::from_secs(30) {
        if w.assist_view().is_some_and(|v| f(&v)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    panic!("timed out waiting for: {what}; last: {:?}", w.assist_view());
}

fn wait_for(w: &mut W, what: &str, f: impl Fn(&mut W) -> bool) {
    let t = std::time::Instant::now();
    while t.elapsed() < Duration::from_secs(30) {
        if f(w) {
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    panic!("timed out waiting for: {what}");
}

fn seed_board(p: &Path) {
    let floor = p.join(".agentmonitor");
    std::fs::write(
        floor.join("tasks.json"),
        json!({ "tasks": [
            { "id": "AMN-1", "title": "Login page", "status": "done", "assignee": "lead",
              "result": "Backend finished the login page." },
            { "id": "AMN-2", "title": "Write the release notes", "status": "doing", "assignee": "lead" }
        ] })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        floor.join("board.md"),
        "# Plan board\n\nShip the release on Friday.\n",
    )
    .unwrap();
}

fn project_of(w: &W) -> PathBuf {
    w.r.project.clone()
}

// ---- helpers of this file -----------------------------------------------------------------------

fn start_listening(w: &mut W, title: &str) -> (String, PathBuf) {
    seed_board(&project_of(w));
    w.r.wait("lead running", |r| r.running("lead"));
    w.start(title, Assist::Realtime);
    w.settle();
    wait_state(w, "listening", |v| v.state == AssistState::Listening);
    let meeting = w.r.view().meeting.unwrap().id;
    let dir = project_of(w).join("meetings").join(&meeting);
    (meeting, dir)
}

/// What the assistant's CLI would do: drop one JSON file into its outbox.
fn assistant_writes(w: &W, name: &str, v: serde_json::Value) {
    let out = w.r.h.layout().agent(ID).outbox();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join(name), v.to_string()).unwrap();
}

fn sug_lines(dir: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(dir.join("suggestions.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn of_type(dir: &Path, t: &str) -> Vec<serde_json::Value> {
    sug_lines(dir)
        .into_iter()
        .filter(|l| l["type"] == t)
        .collect()
}

fn suggestion_events(w: &mut W) -> Vec<am_core::assist::SuggestionView> {
    w.r.drain();
    w.r.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Assist(AssistEvent::Suggestion(s)) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

fn failed_reasons(w: &W, agent: &str) -> Vec<String> {
    let d = w.r.h.layout().agent(agent).outbox_failed();
    std::fs::read_dir(d)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".reason.txt"))
                .map(|e| std::fs::read_to_string(e.path()).unwrap_or_default())
                .collect()
        })
        .unwrap_or_default()
}

fn sent_count(w: &W) -> usize {
    std::fs::read_dir(w.r.h.layout().agent(ID).outbox_sent())
        .map(|rd| rd.flatten().count())
        .unwrap_or(0)
}

// ---- tests ---------------------------------------------------------------------------------------

/// F19.3g: the answer is checked: at most 5 suggestions, an unknown kind is `info`, text over 240
/// characters is cut, a card key that is not on the board and an agent id that is not on the floor
/// are removed (the text stays), an empty text is dropped. Topic, event, file, log, `meeting.json`.
#[test]
fn f19_3g_an_answer_is_checked_and_shown() {
    let mut w = world(Opts::default());
    let (meeting, dir) = start_listening(&mut w, "Checks");
    let long = "x".repeat(400);
    assistant_writes(
        &w,
        "a1.json",
        json!({ "to": "meeting", "act": "inform", "work": meeting,
          "topic": "Planning the release; checking the open cards.",
          "suggestions": [
            { "kind": "info", "text": "AMN-1 is already done.", "cards": ["amn-1", "AMN-99"],
              "agents": ["lead", "ghost"], "quote": "we still check the login page" },
            { "kind": "banana", "text": long },
            { "kind": "warn", "text": "" },
            { "kind": "suggest", "text": "Ask who owns AMN-2." },
            { "kind": "action", "text": "Send the notes." },
            { "kind": "info", "text": "Five." },
            { "kind": "info", "text": "Six, over the limit." }
          ] }),
    );
    wait_for(&mut w, "suggestions taken in", |w| {
        suggestion_events(w).len() >= 4
    });
    std::thread::sleep(Duration::from_millis(200));
    let ev = suggestion_events(&mut w);
    // 7 sent, the first 5 looked at, the empty one dropped: 4 shown
    assert_eq!(ev.len(), 4, "{ev:?}");
    assert_eq!(
        ev[0].cards,
        vec!["AMN-1".to_string()],
        "AMN-99 is not on the board"
    );
    assert_eq!(
        ev[0].agents,
        vec!["lead".to_string()],
        "ghost is not on the floor"
    );
    assert_eq!(ev[0].quote, "we still check the login page");
    assert_eq!(ev[1].kind, am_core::assist::SuggestionKind::Info);
    assert!(ev[1].text.chars().count() <= 240 && ev[1].text.ends_with('…'));
    assert!(ev.iter().all(|s| !s.time.is_empty() && s.t >= 0.0));
    assert!(ev.windows(2).all(|p| p[0].seq < p[1].seq));
    // the file
    let lines = of_type(&dir, "suggestion");
    assert_eq!(lines.len(), 4);
    assert_eq!(of_type(&dir, "topic").len(), 1);
    assert_eq!(
        of_type(&dir, "topic")[0]["text"],
        "Planning the release; checking the open cards."
    );
    // the outbox file went to .sent, nothing to .failed
    wait_for(&mut w, "file in .sent", |w| sent_count(w) == 1);
    assert!(failed_reasons(&w, ID).is_empty());
    // the panel's count and the topic event
    wait_state(&mut w, "4 new", |v| v.new_count == 4);
    assert!(w.r.events.iter().any(|e| matches!(
        e,
        EngineEvent::Assist(AssistEvent::Topic { text, .. }) if text.starts_with("Planning")
    )));
    // F19.8d: the log has the event with seq, kind and cards, and no text
    let log = w.log();
    let s: Vec<_> = log
        .iter()
        .filter(|e| e.kind == EventKind::AssistSuggestion)
        .collect();
    assert_eq!(s.len(), 4);
    let all = serde_json::to_string(&log).unwrap();
    assert!(!all.contains("already done") && !all.contains("Ask who owns"));
    assert_eq!(s[0].data["seq"], 1);
    assert_eq!(s[0].data["kind"], "info");
    // meeting.json: the `live` block has the assistant and the count
    wait_for(&mut w, "live block", |_| {
        std::fs::read_to_string(dir.join("meeting.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .is_some_and(|v| v["live"]["suggestions"] == 4 && v["live"]["assistant"] == ID)
    });
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.3h: the same suggestion twice within 5 minutes is shown once (also with other words around
/// it when kind and cards are the same).
#[test]
fn f19_3h_the_same_suggestion_is_shown_once() {
    let mut w = world(Opts::default());
    let (meeting, dir) = start_listening(&mut w, "Doubles");
    let one = |text: &str, cards: serde_json::Value| {
        json!({ "to": "meeting", "act": "inform", "work": meeting,
          "suggestions": [ { "kind": "info", "text": text, "cards": cards } ] })
    };
    assistant_writes(
        &w,
        "a1.json",
        one("AMN-1 is already done.", json!(["AMN-1"])),
    );
    wait_for(&mut w, "first", |w| {
        of_type(&dir, "suggestion").len() == 1 && sent_count(w) == 1
    });
    // same text, other case and a full stop
    assistant_writes(&w, "a2.json", one("amn-1 is ALREADY done", json!([])));
    // other text, same kind and card
    assistant_writes(
        &w,
        "a3.json",
        one("Backend finished AMN-1.", json!(["AMN-1"])),
    );
    // a different one
    assistant_writes(
        &w,
        "a4.json",
        one("AMN-2 is in progress.", json!(["AMN-2"])),
    );
    wait_for(&mut w, "all four taken in", |w| sent_count(w) == 4);
    assert_eq!(of_type(&dir, "suggestion").len(), 2);
    assert_eq!(suggestion_events(&mut w).len(), 2);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.3f: the assistant is suggest-only. A message to an agent, to the user or to everyone, a spawn
/// request and an agent request are refused with a reason and reach nobody; the board files stay.
/// Another agent cannot write to `meeting` either.
#[test]
fn f19_3f_everything_but_the_meeting_is_refused() {
    let mut w = world(Opts::default());
    let p = project_of(&w);
    let (_meeting, _dir) = start_listening(&mut w, "Suggest only");
    let tasks = std::fs::read(p.join(".agentmonitor/tasks.json")).unwrap();
    let board = std::fs::read(p.join(".agentmonitor/board.md")).unwrap();
    for (n, to) in [
        ("m1.json", "lead"),
        ("m2.json", "broadcast"),
        ("m3.json", "user"),
    ] {
        assistant_writes(
            &w,
            n,
            json!({ "to": to, "act": "inform", "subject": "hello", "body": "I will edit the board" }),
        );
    }
    // a spawn request and an agent request in its own folder
    let a = w.r.h.layout().agent(ID);
    std::fs::create_dir_all(a.spawn_requests()).unwrap();
    std::fs::write(
        a.spawn_requests().join("s.json"),
        json!({ "objective": "do something", "cwd": p.to_string_lossy() }).to_string(),
    )
    .unwrap();
    std::fs::create_dir_all(a.agent_requests()).unwrap();
    std::fs::write(
        a.agent_requests().join("r.json"),
        json!({ "action": "create", "name": "intruder" }).to_string(),
    )
    .unwrap();
    // and the orchestrator writes to `meeting`
    let lead_out = w.r.h.layout().agent("lead").outbox();
    std::fs::create_dir_all(&lead_out).unwrap();
    std::fs::write(
        lead_out.join("l.json"),
        json!({ "to": "meeting", "act": "inform", "suggestions": [ { "text": "forged" } ] })
            .to_string(),
    )
    .unwrap();
    wait_for(&mut w, "three refusals of messages", |w| {
        failed_reasons(w, ID).len() >= 3 && !failed_reasons(w, "lead").is_empty()
    });
    assert!(failed_reasons(&w, ID)
        .iter()
        .all(|r| r.contains("may only write to the meeting")));
    assert!(failed_reasons(&w, "lead")[0].contains("only the meeting assistant"));
    wait_for(&mut w, "the requests are refused", |_| {
        std::fs::read_dir(a.spawn_requests_failed()).is_ok_and(|d| d.flatten().count() >= 2)
            && std::fs::read_dir(a.agent_requests_failed()).is_ok_and(|d| d.flatten().count() >= 2)
    });
    std::thread::sleep(Duration::from_millis(300));
    // nobody got anything: no inbox file for lead from the assistant, no temp, no new agent
    let inbox = am_core::message::list_inbox(w.r.h.layout(), "lead").unwrap_or_default();
    assert!(
        inbox.iter().all(|m| m.from != ID),
        "nothing from the assistant reaches lead"
    );
    let ids: Vec<String> =
        w.r.view()
            .agents
            .iter()
            .map(|a| a.record.id.clone())
            .collect();
    assert!(!ids.iter().any(|i| i.contains("intruder")), "{ids:?}");
    assert_eq!(
        ids.iter()
            .filter(|i| i.starts_with("do-something") || i.starts_with("temp"))
            .count(),
        0,
        "{ids:?}"
    );
    // no forged suggestion
    assert!(of_type(&_dir, "suggestion").is_empty());
    // logged
    let log = w.log();
    assert!(log.iter().any(|e| e.kind == EventKind::Message
        && e.agent.as_deref() == Some(ID)
        && e.data["failed"] == true));
    // the board files are the same as before
    assert_eq!(
        std::fs::read(p.join(".agentmonitor/tasks.json")).unwrap(),
        tasks
    );
    assert_eq!(
        std::fs::read(p.join(".agentmonitor/board.md")).unwrap(),
        board
    );
    w.stop_meeting();
    w.r.h.shutdown();
}

/// A file that is not valid JSON goes to `.failed` with a reason, as every bad outbox file.
#[test]
fn a_broken_answer_goes_to_failed() {
    let mut w = world(Opts::default());
    let (_m, dir) = start_listening(&mut w, "Broken");
    let out = w.r.h.layout().agent(ID).outbox();
    std::fs::write(
        out.join("bad.json"),
        "{ \"to\": \"meeting\", \"suggestions\": [",
    )
    .unwrap();
    wait_for(&mut w, "the failure", |w| !failed_reasons(w, ID).is_empty());
    assert!(of_type(&dir, "suggestion").is_empty());
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.5b: Pin, dismiss and "Clear all" are `mark` lines; the page of a past meeting lists every
/// suggestion with its state (pinned ones stay pinned after a clear); a mark also works after the
/// meeting.
#[test]
fn f19_5b_marks_and_the_page_of_a_past_meeting() {
    let mut w = world(Opts::default());
    let (meeting, dir) = start_listening(&mut w, "Marks");
    assistant_writes(
        &w,
        "a1.json",
        json!({ "to": "meeting", "act": "inform", "work": meeting, "topic": "Release",
          "suggestions": [
            { "kind": "info", "text": "One." }, { "kind": "suggest", "text": "Two." },
            { "kind": "warn", "text": "Three." }, { "kind": "action", "text": "Four." } ] }),
    );
    wait_state(&mut w, "4 new", |v| v.new_count == 4);
    w.r.h.send(EngineCommand::AssistMark {
        meeting: meeting.clone(),
        seq: 1,
        state: am_core::assist::MarkState::Pinned,
    });
    w.r.h.send(EngineCommand::AssistMark {
        meeting: meeting.clone(),
        seq: 2,
        state: am_core::assist::MarkState::Dismissed,
    });
    wait_state(&mut w, "2 new", |v| v.new_count == 2);
    w.r.h.send(EngineCommand::AssistClear {
        meeting: meeting.clone(),
    });
    wait_state(&mut w, "0 new", |v| v.new_count == 0);
    assert!(w.r.events.iter().any(|e| matches!(
        e,
        EngineEvent::Assist(AssistEvent::Marked {
            seq: 4,
            state: am_core::assist::MarkState::Dismissed
        })
    )));
    // a bad seq is refused
    w.r.h.send(EngineCommand::AssistMark {
        meeting: meeting.clone(),
        seq: 99,
        state: am_core::assist::MarkState::Pinned,
    });
    w.r.wait("a refusal", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Assist(AssistEvent::Refused { reason }) if reason.contains("no such")))
    });
    w.stop_meeting();
    w.r.wait("meeting over", |r| {
        r.view()
            .meeting
            .is_none_or(|m| m.state != MeetingState::Recording)
    });
    // a mark after the meeting
    w.r.h.send(EngineCommand::AssistMark {
        meeting: meeting.clone(),
        seq: 3,
        state: am_core::assist::MarkState::Pinned,
    });
    wait_for(&mut w, "the mark is written", |_| {
        of_type(&dir, "mark").len() == 1 + 1 + 2 + 1
    });
    let st = am_core::assist::SuggestionsState::load(&dir.join("suggestions.jsonl"));
    let states: Vec<_> = st.entries.iter().map(|e| e.state).collect();
    use am_core::assist::MarkState::*;
    assert_eq!(states, vec![Pinned, Dismissed, Pinned, Dismissed]);
    assert_eq!(st.pinned().len(), 2);
    // the page of the meeting
    w.r.h.send(EngineCommand::MeetingOpen {
        id: meeting.clone(),
    });
    w.r.wait("the page", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(e, EngineEvent::Meeting(am_engine::MeetingEvent::Detail(d)) if d.suggestions.len() == 4 && d.topic.as_deref() == Some("Release"))
        })
    });
    w.r.h.shutdown();
}

/// S2: the assistant's answer file is limited to 64 KB, and it is measured before it is read: a
/// file over the limit is failed with a reason, whatever it holds.
#[test]
fn s2_an_answer_over_64_kb_is_failed_unread() {
    let mut w = world(Opts::default());
    let (_m, dir) = start_listening(&mut w, "Big");
    assistant_writes(
        &w,
        "big.json",
        json!({ "to": "meeting", "act": "inform", "topic": "Big",
                "suggestions": [{ "kind": "info", "text": "AMN-1 is done" }],
                "pad": "x".repeat(70 * 1024) }),
    );
    wait_for(&mut w, "the failure", |w| {
        failed_reasons(w, ID)
            .iter()
            .any(|r| r.contains("too large"))
    });
    assert!(
        of_type(&dir, "suggestion").is_empty(),
        "nothing was taken in"
    );
    // a normal answer still goes in
    assistant_writes(
        &w,
        "small.json",
        json!({ "to": "meeting", "act": "inform",
                "suggestions": [{ "kind": "info", "text": "AMN-1 is done" }] }),
    );
    wait_for(&mut w, "the small answer", |_| {
        !of_type(&dir, "suggestion").is_empty()
    });
    w.stop_meeting();
    w.r.h.shutdown();
}

/// S3: an answer that comes in after the stop, while the busy assistant is waited for, is saved at
/// the end of the meeting, not at 00:00.
#[test]
fn s3_an_answer_during_the_teardown_keeps_the_end_time() {
    let mut w = world(Opts::default());
    let (_m, dir) = start_listening(&mut w, "Late");
    std::thread::sleep(Duration::from_millis(1500));
    // the assistant is in a turn when the recording stops
    hook(
        &w.r,
        ID,
        "UserPromptSubmit",
        json!({"prompt": "a long turn"}),
    );
    wait_state(&mut w, "reading", |v| v.state == AssistState::Reading);
    w.stop_meeting();
    assistant_writes(
        &w,
        "last.json",
        json!({ "to": "meeting", "act": "inform",
                "suggestions": [{ "kind": "info", "text": "AMN-1 is done" }] }),
    );
    wait_for(&mut w, "the last suggestion", |_| {
        !of_type(&dir, "suggestion").is_empty()
    });
    let t = of_type(&dir, "suggestion")[0]["t"].as_f64().unwrap();
    assert!(
        t >= 1.0,
        "saved at {t} s: the end of the meeting, not the start"
    );
    w.r.h.shutdown();
}

/// S5: the digest the assistant was told stays in the meeting folder after its own folder is gone.
#[test]
fn s5_the_digest_stays_in_the_meeting_folder() {
    let mut w = world(Opts::default());
    let (_m, dir) = start_listening(&mut w, "Digest");
    assert!(std::fs::read_to_string(dir.join("assistant-digest.md"))
        .unwrap()
        .contains("AMN-1"));
    w.stop_meeting();
    wait_for(&mut w, "the assistant is gone", |w| w.assistant().is_none());
    assert!(!w.r.h.layout().agent(ID).dir().exists());
    assert!(std::fs::read_to_string(dir.join("assistant-digest.md"))
        .unwrap()
        .contains("AMN-1"));
    w.r.h.shutdown();
}
