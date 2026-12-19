//! Milestone 11, M11-B04: the life of the meeting assistant of a Realtime recording, with no sound
//! hardware (the microphone and the system sound are WAV files) and a fake provider (a plain shell
//! that reads Claude Code's hook and status-line files, as in `guardrails.rs`).
//!
//! Criteria covered: F19.1c F19.6a F19.6c F19.6d F19.8a (not logged in, brief unconfirmed, process
//! ended, permission prompt, storm; "no answer" is in `assisttests.rs` because the update that is
//! answered comes with M11-B05) F19.8b (the refresh of the context). Also: the start with the digest
//! and the brief, "Start again", "Pause suggestions", the teardown at the stop, After finished starts
//! nothing. NOT RUN here (hardware, real CLI): the delay, a real provider's usage limit.
#![cfg(feature = "media")]

mod common;
use common::{shell_cmd, tmp, Rig};

use am_core::assist::{AssistSettings, AssistState, AssistantMode, StallReason, DUTY_ASSIST};
use am_core::eventlog::{self, EventKind};
use am_core::meeting::MeetingState;
use am_core::queue::{ItemState, PauseKind};
use am_engine::media::{MediaConfig, MediaHandle};
use am_engine::provider::{
    Capabilities, ClaudeProvider, LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry,
};
use am_engine::provider_login::LoginState;
use am_engine::{
    Assist, AssistEvent, EngineCommand, EngineConfig, EngineEvent, GuardCommand, GuardView,
    MeetingMode,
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
    /// The login check takes this many milliseconds (a real one runs a CLI).
    delay_ms: Arc<std::sync::atomic::AtomicU64>,
    /// The brief goes on the launch line (as Antigravity, OpenCode, Codex and Cursor do); the
    /// fake CLI "reads" it and writes the receipt code into `.ack` at once.
    launch_brief: bool,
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
    fn launch_with_brief(
        &self,
        ctx: &LaunchCtx,
        brief: Option<&str>,
    ) -> Result<LaunchSpec, ProviderError> {
        if let Some(code) = brief
            .and_then(|b| b.split_whitespace().find(|w| w.starts_with("BR-")))
            .filter(|_| self.launch_brief)
        {
            let _ = std::fs::write(ctx.layout.agent(&ctx.agent.id).ack(), code);
        }
        self.launch(ctx)
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            login_check: self.login.is_some(),
            brief_at_launch: if self.launch_brief {
                am_engine::provider::BriefAtLaunch::Flag("-i")
            } else {
                am_engine::provider::BriefAtLaunch::No
            },
            ..ClaudeProvider::default().capabilities()
        }
    }
    fn check_login(
        &self,
        _command: &str,
        _runner: &dyn am_engine::provider_login::Runner,
    ) -> LoginState {
        std::thread::sleep(Duration::from_millis(
            self.delay_ms.load(std::sync::atomic::Ordering::Relaxed),
        ));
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
    delay_ms: Arc<std::sync::atomic::AtomicU64>,
}

struct Opts {
    assist: Box<dyn Fn(&mut AssistSettings)>,
    /// Extra keys of the floor's `settings.json`.
    settings: serde_json::Value,
    login: bool,
    /// The login check says "logged in" from the start.
    logged_in: bool,
    tweak: Box<dyn Fn(&mut EngineConfig)>,
    /// The fake provider takes its brief on the launch line.
    launch_brief: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            assist: Box::new(|_| {}),
            settings: json!({}),
            login: false,
            logged_in: false,
            tweak: Box::new(|_| {}),
            launch_brief: false,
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
    let login = Arc::new(Mutex::new(if o.logged_in {
        LoginState::LoggedIn
    } else {
        LoginState::NotLoggedIn("sign in please".into())
    }));
    let delay_ms: Arc<std::sync::atomic::AtomicU64> = Arc::default();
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
            delay_ms: delay_ms.clone(),
            launch_brief: o.launch_brief,
        }),
        Arc::new(Prov {
            name: "claude2",
            login: None,
            delay_ms: Arc::default(),
            launch_brief: false,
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
    W { r, login, delay_ms }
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

// ---- tests -------------------------------------------------------------------------------------

/// F19.1c: with the assistant set to "None: live transcript only", a Realtime meeting starts no
/// agent; the panel says so.
#[test]
fn f19_1c_live_transcript_only_starts_no_agent() {
    let mut w = world(Opts {
        assist: Box::new(|a| a.assistant = AssistantMode::None),
        ..Default::default()
    });
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("No helper", Assist::Realtime);
    wait_state(&mut w, "live only", |v| v.live_only);
    std::thread::sleep(Duration::from_millis(600));
    assert!(w.assistant().is_none(), "no assistant agent");
    let v = w.assist_view().unwrap();
    assert_eq!(v.state, AssistState::Off);
    assert!(v.agent.is_none());
    let mv = w.r.view().meeting.unwrap().assist.unwrap();
    assert!(mv.live_only);
    // "Pause" and "Start again" have nothing to act on
    w.r.h.send(EngineCommand::AssistRestart);
    w.r.wait("a refusal", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Assist(AssistEvent::Refused { .. })))
    });
    assert!(w.log().iter().all(|e| e.kind != EventKind::AssistStart));
    w.stop_meeting();
    wait_state(&mut w, "off after the stop", |v| {
        v.state == AssistState::Off && !v.live_only
    });
    w.r.h.shutdown();
}

/// After finished starts no assistant, whatever the setting says.
#[test]
fn after_finished_starts_no_assistant() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Plain", Assist::After);
    std::thread::sleep(Duration::from_millis(800));
    assert!(w.assistant().is_none());
    assert!(w.assist_view().is_none());
    assert!(w.r.view().meeting.unwrap().assist.is_none());
    w.stop_meeting();
    w.r.h.shutdown();
}

/// The start: an agent with `duty: "assist"` outside the temps switch and cap, the brief with the
/// digest, `digest.md`, the provider and model of the orchestrator, one `assist-start` log line.
#[test]
fn the_assistant_starts_with_a_digest_outside_the_temps_switch_and_ends_with_the_recording() {
    let mut w = world(Opts {
        settings: json!({ "tempsEnabled": false, "maxTemps": 0 }),
        ..Default::default()
    });
    seed_board(&project_of(&w));
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Weekly", Assist::Realtime);
    w.r.wait("the assistant agent", |r| {
        r.view().agents.iter().any(|a| a.record.id == ID)
    });
    let a = w.assistant().unwrap();
    assert!(a.record.is_temp && a.record.is_assist());
    assert_eq!(
        (a.record.provider.as_str(), a.record.model.as_str()),
        ("claude", "lead-model"),
        "default: the orchestrator's provider and model"
    );
    assert_eq!(w.r.view().running_temps, 0, "not counted in the cap");
    // digest.md and the brief hold the floor
    let digest = std::fs::read_to_string(w.r.h.layout().agent(ID).dir().join("digest.md")).unwrap();
    assert!(
        digest.contains("AMN-1") && digest.contains("Login page"),
        "{digest}"
    );
    assert!(digest.contains("Ship the release on Friday"), "{digest}");
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    let brief =
        w.r.queue(ID)
            .unwrap()
            .items
            .iter()
            .filter_map(|i| i.item.text.clone())
            .find(|t| t.contains("[MEETING ASSISTANT]"))
            .expect("the brief is a queue item");
    assert!(brief.contains("AMN-1") && brief.contains("\"to\": \"meeting\""));
    assert!(brief.contains("Suggest only"));
    // the panel and the floor view agree
    let v = w.assist_view().unwrap();
    assert_eq!(v.agent.as_deref(), Some(ID));
    w.r.wait("the floor view shows the state", |r| {
        r.view()
            .meeting
            .and_then(|m| m.assist)
            .is_some_and(|a| a.state == AssistState::Listening)
    });
    // F19.8d (the part of this task): one assist-start, with agent, provider and model, no text
    let starts: Vec<_> = w
        .log()
        .into_iter()
        .filter(|e| e.kind == EventKind::AssistStart)
        .collect();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].data["provider"], "claude");
    assert_eq!(starts[0].data["model"], "lead-model");

    // "Pause suggestions" and "Resume"
    w.r.h.send(EngineCommand::AssistPause { on: true });
    wait_state(&mut w, "paused", |v| v.state == AssistState::Paused);
    w.r.h.send(EngineCommand::AssistPause { on: false });
    wait_state(&mut w, "listening again", |v| {
        v.state == AssistState::Listening
    });

    // the stop: the assistant is torn down, the recording is not touched by it
    w.stop_meeting();
    wait_for(&mut w, "the agent is gone", |w| w.assistant().is_none());
    wait_state(&mut w, "off", |v| {
        v.state == AssistState::Off && v.agent.is_none()
    });
    assert!(w
        .log()
        .iter()
        .any(|e| e.kind == EventKind::AssistStop && e.data["reason"] == "recording ended"));
    assert!(!w.r.h.layout().agent(ID).dir().exists());
    w.r.h.shutdown();
}

/// The assistant takes the per-meeting pick ("Pick" provider and model) over the orchestrator's.
#[test]
fn a_picked_provider_and_model_win_over_the_orchestrators() {
    let mut w = world(Opts {
        assist: Box::new(|a| {
            a.assistant = AssistantMode::Pick;
            a.provider = Some("claude2".into());
            a.model = Some("pick-model".into());
        }),
        ..Default::default()
    });
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Pick", Assist::Realtime);
    w.r.wait("the assistant agent", |r| {
        r.view().agents.iter().any(|a| a.record.id == ID)
    });
    let a = w.assistant().unwrap();
    assert_eq!(
        (a.record.provider.as_str(), a.record.model.as_str()),
        ("claude2", "pick-model")
    );
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.6a and F19.6c: neither the floor budget, an agent budget nor the breaker's `loop`,
/// `repeat` and `spend` rules touch the assistant, and its tokens are not added to the floor's.
#[test]
fn f19_6a_6c_no_budget_or_breaker_rule_stops_the_assistant() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Long", Assist::Realtime);
    w.r.wait("the assistant agent", |r| {
        r.view().agents.iter().any(|a| a.record.id == ID)
    });
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);

    // a floor budget the assistant alone would pass, and tight rules
    w.r.h
        .send(EngineCommand::Guard(GuardCommand::FloorLimit(1_000)));
    w.r.h
        .send(EngineCommand::Guard(GuardCommand::AgentDefault(1_000)));
    w.r.h.send(EngineCommand::Guard(GuardCommand::Rule(
        am_core::breaker::RuleKey::Loop,
        2,
    )));
    w.r.h.send(EngineCommand::Guard(GuardCommand::Rule(
        am_core::breaker::RuleKey::Spend,
        2_000,
    )));
    wait_for(&mut w, "rules set", |w| {
        w.guard()
            .is_some_and(|g| g.rules.loop_n == 2 && g.rules.spend_tokens == 2_000)
    });
    // the assistant works: same tool, same input, many turns, 200,000 tokens
    for n in 0..30 {
        hook(
            &w.r,
            ID,
            "UserPromptSubmit",
            json!({"prompt": format!("update {n}")}),
        );
        for _ in 0..4 {
            hook(
                &w.r,
                ID,
                "PreToolUse",
                json!({"tool_name": "Read", "tool_input": {"file_path": "tasks.json"}}),
            );
        }
        statusline(&w.r, ID, tokens(6_000 * (n + 1)));
        hook(&w.r, ID, "Stop", json!({}));
    }
    std::thread::sleep(Duration::from_millis(1500));
    // not paused, not stopped, no breaker level
    assert!(!w.has_pause(ID, PauseKind::Budget), "no budget pause");
    assert!(!w.has_pause(ID, PauseKind::Constrain));
    assert!(!w.has_pause(ID, PauseKind::BreakerStop));
    assert!(w.r.running(ID));
    let g = w.guard().unwrap();
    assert_eq!(
        g.agents.get(ID).map(|a| a.level),
        Some(am_core::breaker::BreakerLevel::None),
        "no breaker level"
    );
    // F19.6c: its tokens are not on the floor's budget, so nobody else is paused
    assert!(g.floor_used.unwrap_or(0) < 1_000, "{:?}", g.floor_used);
    assert!(!w.has_pause("lead", PauseKind::Budget));
    assert!(w
        .log()
        .iter()
        .all(|e| e.kind != EventKind::Breaker || e.agent.as_deref() != Some(ID)));
    // the assistant is not shown to be over a budget
    wait_state(&mut w, "still listening", |v| {
        v.state == AssistState::Listening
    });

    // control: the same rules do apply to a normal agent (so the test could fail)
    w.r.create("Ann", "claude");
    w.r.wait("ann running", |r| r.running("ann"));
    for _ in 0..2 {
        hook(
            &w.r,
            "ann",
            "PreToolUse",
            json!({"tool_name": "Read", "tool_input": {"file_path": "tasks.json"}}),
        );
    }
    wait_for(&mut w, "ann is steered", |w| {
        w.guard().and_then(|g| g.agents.get("ann").map(|a| a.level))
            != Some(am_core::breaker::BreakerLevel::None)
    });
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.8a, not logged in: the panel names the reason and offers "Start again"; the recording
/// goes on; after the login "Start again" starts a new assistant.
#[test]
fn f19_8a_not_logged_in_stalls_and_start_again_recovers() {
    let mut w = world(Opts {
        login: true,
        ..Default::default()
    });
    w.r.wait("lead running", |_| true);
    w.start("Login", Assist::Realtime);
    wait_state(&mut w, "not logged in", |v| {
        v.state == AssistState::Stalled && v.reason == Some(StallReason::NotLoggedIn)
    });
    let v = w.assist_view().unwrap();
    assert!(v.reason_text.unwrap().contains("sign in please"));
    assert_eq!(
        w.r.view().meeting.unwrap().state,
        MeetingState::Recording,
        "the recording goes on"
    );
    assert!(w
        .log()
        .iter()
        .any(|e| e.kind == EventKind::AssistStalled && e.data["reason"] == "not-logged-in"));
    // the user logs in and presses "Start again"
    *w.login.lock().unwrap() = LoginState::LoggedIn;
    // the login result is cached for a while: start again must not need the old answer
    w.r.h.send(EngineCommand::AssistRestart);
    wait_state(&mut w, "starting again", |v| {
        v.state != AssistState::Stalled && v.agent.is_some()
    });
    // S6: the new assistant is logged, too
    wait_for(&mut w, "a second assist-start", |w| {
        w.log()
            .iter()
            .filter(|e| e.kind == EventKind::AssistStart)
            .count()
            == 2
    });
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.8a, brief unconfirmed: the assistant never shows its brief.
#[test]
fn f19_8a_an_unconfirmed_brief_stalls() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Brief", Assist::Realtime);
    w.r.wait("assistant running", |r| r.running(ID));
    // the CLI starts, takes the brief into its queue, and never proves it
    hook(
        &w.r,
        ID,
        "SessionStart",
        json!({"source": "startup", "model": "m"}),
    );
    wait_state(&mut w, "brief unconfirmed", |v| {
        v.state == AssistState::Stalled && v.reason == Some(StallReason::BriefUnconfirmed)
    });
    assert_eq!(w.r.view().meeting.unwrap().state, MeetingState::Recording);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.8a, the process ended.
#[test]
fn f19_8a_an_ended_process_stalls() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Exit", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    let t = w.r.h.terminal(ID).expect("terminal");
    let _ = t.write_user(b"exit\r\n");
    wait_state(&mut w, "exited", |v| {
        v.state == AssistState::Stalled && v.reason == Some(StallReason::Exited)
    });
    assert_eq!(w.r.view().meeting.unwrap().state, MeetingState::Recording);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.8a, a permission prompt is waiting; it goes away when the prompt is answered.
#[test]
fn f19_8a_a_waiting_permission_prompt_stalls_and_clears() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Perm", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    let t = w.r.h.terminal(ID).expect("terminal");
    let _ = t.write_user(b"echo Do you want to proceed\r\n");
    wait_state(&mut w, "permission prompt", |v| {
        v.state == AssistState::Stalled && v.reason == Some(StallReason::PermissionPrompt)
    });
    let _ = t.write_user(b"cls\r\n");
    wait_state(&mut w, "listening again", |v| {
        v.state != AssistState::Stalled
    });
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.8a, the breaker's `storm` rule is the one rule that applies: it stalls the assistant.
#[test]
fn f19_8a_a_storm_stalls_the_assistant() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Storm", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    for i in 0..9 {
        hook(
            &w.r,
            ID,
            "PostToolUseFailure",
            json!({"tool_name": "Bash", "tool_input": {"command": format!("fail {i}")}}),
        );
    }
    wait_state(&mut w, "storm", |v| {
        v.state == AssistState::Stalled && v.reason == Some(StallReason::Storm)
    });
    // no steer prompt, no constrain pause: the stall is the whole answer
    assert!(!w.has_pause(ID, PauseKind::Constrain));
    assert_eq!(w.r.view().meeting.unwrap().state, MeetingState::Recording);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.6d: the provider's usage limit: the panel says so with the reset time and the recording
/// goes on; it clears when the window does.
#[test]
fn f19_6d_a_usage_limit_is_shown_with_its_reset_time() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Limit", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    let resets = chrono::Utc::now().timestamp() + 3600;
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "x"}));
    statusline(
        &w.r,
        ID,
        json!({ "rate_limits": { "five_hour": { "used_percentage": 96.0, "resets_at": resets } } }),
    );
    hook(&w.r, ID, "Stop", json!({}));
    wait_state(&mut w, "usage limit", |v| {
        v.state == AssistState::Stalled && v.reason == Some(StallReason::UsageLimit)
    });
    let v = w.assist_view().unwrap();
    assert!(v.resets_at.is_some(), "the reset time is shown");
    assert!(!v.backup_active);
    assert_eq!(w.r.view().meeting.unwrap().state, MeetingState::Recording);
    // the window clears
    statusline(
        &w.r,
        ID,
        json!({ "rate_limits": { "five_hour": { "used_percentage": 10.0, "resets_at": resets + 7200 } } }),
    );
    wait_state(&mut w, "back to work", |v| v.state != AssistState::Stalled);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.6d: with a backup provider set, a new assistant starts on it, once, by itself.
#[test]
fn f19_6d_a_backup_provider_takes_over_once() {
    let mut w = world(Opts {
        assist: Box::new(|a| {
            a.backup_provider = Some("claude2".into());
            a.backup_model = Some("backup-model".into());
        }),
        ..Default::default()
    });
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Backup", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    let resets = chrono::Utc::now().timestamp() + 3600;
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "x"}));
    statusline(
        &w.r,
        ID,
        json!({ "rate_limits": { "five_hour": { "used_percentage": 97.0, "resets_at": resets } } }),
    );
    hook(&w.r, ID, "Stop", json!({}));
    wait_state(&mut w, "backup active", |v| v.backup_active);
    wait_for(&mut w, "the assistant runs on the backup", |w| {
        w.assistant()
            .is_some_and(|a| a.record.provider == "claude2" && a.record.model == "backup-model")
    });
    // once: two starts in the log, the second on the backup, and no third
    std::thread::sleep(Duration::from_millis(800));
    let starts: Vec<_> = w
        .log()
        .into_iter()
        .filter(|e| e.kind == EventKind::AssistStart)
        .collect();
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[1].data["provider"], "claude2");
    assert_eq!(w.r.view().meeting.unwrap().state, MeetingState::Recording);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.8b: the context passes 70 %: the assistant is cleared and briefed again with a new digest,
/// the suggestions already made and the last minutes; the panel says "catching up" meanwhile.
#[test]
fn f19_8b_a_full_context_clears_and_briefs_again() {
    let mut w = world(Opts::default());
    seed_board(&project_of(&w));
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Refresh", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    // one suggestion was made already
    let dir = project_of(&w).join("meetings");
    let mdir = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    std::fs::write(
        mdir.join("suggestions.jsonl"),
        format!(
            "{}\n",
            json!({"type": "suggestion", "seq": 1, "time": "2026-12-16T10:00:00Z", "t": 12.0,
                   "turn": 1, "kind": "info", "text": "AMN-1 is already done, no need to check it",
                   "cards": ["AMN-1"], "agents": [], "quote": "", "t0": 0.0, "t1": 5.0})
        ),
    )
    .unwrap();
    // the context is at 75 %
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "x"}));
    statusline(
        &w.r,
        ID,
        json!({ "context_window": { "used_percentage": 75.0, "total_input_tokens": 10,
            "total_output_tokens": 1, "current_usage": { "input_tokens": 10, "output_tokens": 1,
            "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0 } } }),
    );
    hook(&w.r, ID, "Stop", json!({}));
    wait_for(&mut w, "a refresh in the log", |w| {
        w.log().iter().any(|e| e.kind == EventKind::AssistRefresh)
    });
    wait_for(&mut w, "the panel says it is catching up", |w| {
        w.states().contains(&AssistState::CatchingUp)
    });
    // the new brief says what was said already
    let digest = std::fs::read_to_string(w.r.h.layout().agent(ID).dir().join("digest.md")).unwrap();
    assert!(digest.contains("AMN-1"));
    w.r.wait("the new brief", |r| {
        r.queue(ID).is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref().is_some_and(|t| {
                    t.contains("You were briefed again") && t.contains("AMN-1 is already done")
                })
            })
        })
    });
    // not a second agent, and the log has no assist-stop
    assert_eq!(
        w.r.view()
            .agents
            .iter()
            .filter(|a| a.record.duty == DUTY_ASSIST)
            .count(),
        1
    );
    assert!(w.log().iter().all(|e| e.kind != EventKind::AssistStop));
    w.stop_meeting();
    w.r.h.shutdown();
}

/// A busy assistant is waited for after the stop, but not longer than the wait.
#[test]
fn a_busy_assistant_is_torn_down_after_the_wait() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Busy", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    hook(
        &w.r,
        ID,
        "UserPromptSubmit",
        json!({"prompt": "a long turn"}),
    );
    wait_state(&mut w, "reading", |v| v.state == AssistState::Reading);
    w.stop_meeting();
    wait_for(&mut w, "gone after the wait", |w| w.assistant().is_none());
    w.r.h.shutdown();
}

/// M11R-1: the 10-minute login cache has expired when the refresh comes (a real meeting is long
/// enough). The new process waits for its login check; that is not "the process ended". The panel
/// goes CatchingUp, then Listening, and the log has no `assist-stalled`.
#[test]
fn m11r_1_a_refresh_with_an_expired_login_cache_does_not_stall() {
    let mut w = world(Opts {
        login: true,
        logged_in: true,
        // the answer of a login check is trusted for 1 ms: the refresh checks again
        tweak: Box::new(|c| c.login_cache_ttl = Duration::from_millis(1)),
        ..Default::default()
    });
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Expired", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    // from now on the login check takes a while, longer than three looks of the assistant's watch
    w.delay_ms.store(1200, std::sync::atomic::Ordering::Relaxed);
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "x"}));
    statusline(
        &w.r,
        ID,
        json!({ "context_window": { "used_percentage": 75.0, "total_input_tokens": 10,
            "total_output_tokens": 1, "current_usage": { "input_tokens": 10, "output_tokens": 1,
            "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0 } } }),
    );
    hook(&w.r, ID, "Stop", json!({}));
    wait_for(&mut w, "a refresh in the log", |w| {
        w.log().iter().any(|e| e.kind == EventKind::AssistRefresh)
    });
    // the login check runs: the old process is gone, the new one is not there yet
    std::thread::sleep(Duration::from_millis(1000));
    assert!(
        w.log().iter().all(|e| e.kind != EventKind::AssistStalled),
        "the wait for the login check is not a stall: {:?}",
        w.assist_view()
    );
    w.delay_ms.store(0, std::sync::atomic::Ordering::Relaxed);
    w.r.wait("the new brief", |r| {
        r.queue(ID).is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item
                    .text
                    .as_deref()
                    .is_some_and(|t| t.contains("You were briefed again"))
            })
        })
    });
    w.settle();
    wait_state(&mut w, "listening again", |v| {
        v.state == AssistState::Listening
    });
    let st = w.states();
    let catching = st.iter().position(|s| *s == AssistState::CatchingUp);
    let listening_after = st
        .iter()
        .rposition(|s| *s == AssistState::Listening)
        .unwrap();
    assert!(
        catching.is_some_and(|c| c < listening_after),
        "CatchingUp then Listening: {st:?}"
    );
    assert!(w.log().iter().all(|e| e.kind != EventKind::AssistStalled));
    w.stop_meeting();
    w.r.h.shutdown();
}

/// M11R-2: the context figure of the old conversation must not start a second refresh. After the
/// new brief is delivered and the assistant is idle, with no new status line, there is exactly
/// one `assist-refresh`.
#[test]
fn m11r_2_the_old_context_figure_does_not_refresh_twice() {
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Twice", Assist::Realtime);
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "x"}));
    statusline(
        &w.r,
        ID,
        json!({ "context_window": { "used_percentage": 75.0, "total_input_tokens": 10,
            "total_output_tokens": 1, "current_usage": { "input_tokens": 10, "output_tokens": 1,
            "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0 } } }),
    );
    hook(&w.r, ID, "Stop", json!({}));
    wait_for(&mut w, "a refresh in the log", |w| {
        w.log().iter().any(|e| e.kind == EventKind::AssistRefresh)
    });
    // the new process takes its brief and goes idle; no status line comes
    w.r.wait("the new brief", |r| {
        r.queue(ID).is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item
                    .text
                    .as_deref()
                    .is_some_and(|t| t.contains("You were briefed again"))
            })
        })
    });
    w.settle();
    wait_state(&mut w, "listening again", |v| {
        v.state == AssistState::Listening
    });
    std::thread::sleep(Duration::from_millis(1500));
    let n = w
        .log()
        .iter()
        .filter(|e| e.kind == EventKind::AssistRefresh)
        .count();
    assert_eq!(n, 1, "exactly one refresh");
    w.stop_meeting();
    w.r.h.shutdown();
}

/// M11R-4: a provider that takes its brief on the launch line has `brief_confirmed` set from the
/// first start. A refresh must clear it, or the watch reads "delivered" while the login check of
/// the new process still runs and, 5 s later, records a sticky "process ended" stall. A login
/// check longer than 5 s: no `assist-stalled`, no Listening while the check runs, CatchingUp then
/// Listening, exactly one `assist-refresh`.
#[test]
fn m11r_4_a_launch_brief_refresh_with_a_slow_login_check_does_not_stall() {
    let mut w = world(Opts {
        login: true,
        logged_in: true,
        launch_brief: true,
        tweak: Box::new(|c| c.login_cache_ttl = Duration::from_millis(1)),
        ..Default::default()
    });
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Launch brief", Assist::Realtime);
    // the brief is on the launch line (and proven by `.ack`): there is no queue item to wait for
    w.r.wait("assistant running", |r| r.running(ID));
    hook(
        &w.r,
        ID,
        "SessionStart",
        json!({"source": "startup", "model": "m"}),
    );
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "brief"}));
    hook(&w.r, ID, "Stop", json!({}));
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    w.delay_ms.store(7000, std::sync::atomic::Ordering::Relaxed);
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "x"}));
    statusline(
        &w.r,
        ID,
        json!({ "context_window": { "used_percentage": 75.0, "total_input_tokens": 10,
            "total_output_tokens": 1, "current_usage": { "input_tokens": 10, "output_tokens": 1,
            "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0 } } }),
    );
    hook(&w.r, ID, "Stop", json!({}));
    wait_for(&mut w, "a refresh in the log", |w| {
        w.log().iter().any(|e| e.kind == EventKind::AssistRefresh)
    });
    wait_state(&mut w, "catching up", |v| {
        v.state == AssistState::CatchingUp
    });
    // the login check runs for 7 s: look all the way through it, past the 5 s stall limit
    let t0 = std::time::Instant::now();
    let mut seen = vec![];
    while t0.elapsed() < Duration::from_millis(6200) {
        if let Some(v) = w.assist_view() {
            seen.push(v.state);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        w.log().iter().all(|e| e.kind != EventKind::AssistStalled),
        "the wait for the login check is not a stall: {:?}",
        w.assist_view()
    );
    assert!(
        !seen.contains(&AssistState::Listening),
        "no Listening while the check runs: {seen:?}"
    );
    w.delay_ms.store(0, std::sync::atomic::Ordering::Relaxed);
    wait_state(&mut w, "listening again", |v| {
        v.state == AssistState::Listening
    });
    let st = w.states();
    let catching = st.iter().position(|s| *s == AssistState::CatchingUp);
    let listening_after = st
        .iter()
        .rposition(|s| *s == AssistState::Listening)
        .unwrap();
    assert!(
        catching.is_some_and(|c| c < listening_after),
        "CatchingUp then Listening: {st:?}"
    );
    std::thread::sleep(Duration::from_millis(1000));
    let log = w.log();
    assert!(log.iter().all(|e| e.kind != EventKind::AssistStalled));
    assert_eq!(
        log.iter()
            .filter(|e| e.kind == EventKind::AssistRefresh)
            .count(),
        1,
        "exactly one refresh"
    );
    w.stop_meeting();
    w.r.h.shutdown();
}
