//! Milestone 11, M11-B05: the updates to the meeting assistant, with no sound hardware (WAV files
//! played by `FileSource`) and a fake provider (a plain shell that reads Claude Code's hook files).
//!
//! Criteria covered (the part the app owns; the assistant's own answers are M11-T02 with a real CLI):
//! F19.3a (speech reaches the assistant as one update, with a `turn` line), F19.3d (a card moved to
//! done while the meeting runs reaches the assistant in the next update), F19.3i (pause stops the
//! updates while the live text goes on; a question is typed as an update of its own), F19.1c and the
//! `MeetingStart.assistant` choice (none, a pick, the saved settings).
#![cfg(feature = "media")]

mod common;
use common::{shell_cmd, tmp, Rig};

use am_core::assist::{AssistSettings, AssistState, AssistantMode, DUTY_ASSIST};
use am_core::eventlog::{self, EventKind};
use am_core::meeting::MeetingState;
use am_core::queue::{ItemState, QueueKind};
use am_engine::media::{MediaConfig, MediaHandle};
use am_engine::provider::{
    Capabilities, ClaudeProvider, LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry,
};
use am_engine::provider_login::LoginState;
use am_engine::{Assist, AssistEvent, EngineCommand, EngineConfig, EngineEvent, MeetingMode};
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

type AckSlot = Arc<Mutex<Option<(PathBuf, String)>>>;

/// A shell that reads Claude Code's hooks. `login` is what the login check says (`None`: no check).
struct Prov {
    name: &'static str,
    login: Option<Arc<Mutex<LoginState>>>,
    /// When `Some`, uses `BriefAtLaunch::Flag("-i")` and stores `(ack_path, code)` here instead of
    /// writing `.ack` automatically, so tests can hold `Starting` with `awaiting_since == None`.
    hold_ack: Option<AckSlot>,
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
    fn launch_with_brief(
        &self,
        ctx: &LaunchCtx,
        brief: Option<&str>,
    ) -> Result<LaunchSpec, ProviderError> {
        if let (Some(slot), Some(code)) = (
            &self.hold_ack,
            brief.and_then(|b| b.split_whitespace().find(|w| w.starts_with("BR-"))),
        ) {
            *slot.lock().unwrap() = Some((ctx.layout.agent(&ctx.agent.id).ack(), code.to_owned()));
        }
        self.launch(ctx)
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
            brief_at_launch: if self.hold_ack.is_some() {
                am_engine::provider::BriefAtLaunch::Flag("-i")
            } else {
                ClaudeProvider::default().capabilities().brief_at_launch
            },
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

const SENTENCE: &str = "we still need to check the login page before the release on friday and then write the release notes for everybody who joins the call this afternoon ok";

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
            text: SENTENCE.into(),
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
    held_ack: AckSlot,
}

struct Opts {
    assist: Box<dyn Fn(&mut AssistSettings)>,
    /// Extra keys of the floor's `settings.json`.
    settings: serde_json::Value,
    login: bool,
    tone_secs: u32,
    extra_providers: Vec<Arc<dyn am_engine::Provider>>,
    tweak: Box<dyn Fn(&mut EngineConfig)>,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            assist: Box::new(|_| {}),
            settings: json!({}),
            login: false,
            tone_secs: 150,
            extra_providers: vec![],
            tweak: Box::new(|_| {}),
        }
    }
}

fn world(o: Opts) -> W {
    let dir = tmp("assist");
    tone_file(&dir.join("mic.wav"), o.tone_secs);
    tone_file(&dir.join("sys.wav"), o.tone_secs);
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
        "providerCommands": { "claude": shell_cmd(), "claude2": shell_cmd(), "launch_hold": shell_cmd() }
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
    let held_ack: AckSlot = Arc::default();
    c.providers = vec![
        Arc::new(Prov {
            name: "claude",
            login: o.login.then(|| login.clone()),
            hold_ack: None,
        }),
        Arc::new(Prov {
            name: "claude2",
            login: None,
            hold_ack: None,
        }),
        Arc::new(Prov {
            name: "launch_hold",
            login: None,
            hold_ack: Some(held_ack.clone()),
        }),
    ];
    c.providers.extend(o.extra_providers);
    (o.tweak)(&mut c);
    let r = Rig::open_with(&p, c);
    // a Realtime recording needs the speech model on the PC (M11-B03): a file that looks like one
    let model = dir.join("fake-model.bin");
    let mut b = b"lmgg".to_vec();
    b.resize(11_000_000, 0);
    std::fs::write(&model, b).unwrap();
    r.h.send(EngineCommand::ModelUseFile { path: model });
    std::thread::sleep(Duration::from_millis(300));
    W { r, held_ack }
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

impl W {
    fn start(&mut self, title: &str, assist: Assist, assistant: Option<AssistSettings>) {
        self.r.h.send(EngineCommand::MeetingStart {
            title: title.into(),
            mode: MeetingMode::Audio,
            assist,
            source: None,
            notes: false,
            assistant,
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
    while t.elapsed() < Duration::from_secs(60) {
        if w.assist_view().is_some_and(|v| f(&v)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    panic!("timed out waiting for: {what}; last: {:?}", w.assist_view());
}

fn wait_for(w: &mut W, what: &str, f: impl Fn(&mut W) -> bool) {
    let t = std::time::Instant::now();
    while t.elapsed() < Duration::from_secs(60) {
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

/// The text of every update and question typed to the assistant, open and finished.
fn meeting_items(w: &mut W) -> Vec<String> {
    w.r.queue(ID)
        .map(|q| {
            q.items
                .iter()
                .filter(|i| i.item.kind == QueueKind::Meeting)
                .map(|i| i.item.text.clone().unwrap_or_default())
                .collect()
        })
        .unwrap_or_default()
}

/// The assistant takes the item in its queue and answers (its turn starts and ends).
fn finish_turn(w: &W) {
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "update"}));
    hook(&w.r, ID, "Stop", json!({}));
}

fn find_file(root: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
    }
    None
}

fn turns(w: &W) -> Vec<am_core::assist::TurnLine> {
    find_file(&w.r.project, "suggestions.jsonl")
        .map(|p| am_core::assist::load_lines(&p))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|l| match l {
            am_core::assist::Line::Turn(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn meeting_id(w: &mut W) -> String {
    w.r.view().meeting.expect("a meeting").id
}

fn set_card(p: &Path, key: &str, status: &str) {
    let f = p.join(".agentmonitor").join("tasks.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    for c in v["tasks"].as_array_mut().unwrap() {
        if c["id"] == key {
            c["status"] = json!(status);
        }
    }
    std::fs::write(f, v.to_string()).unwrap();
}

/// F19.3a and F19.3d: what was said reaches the assistant as one update (header, `You:`/`Others:`
/// lines), a `turn` line is written, and a card moved to done while the meeting runs is named in
/// the next update under "Floor changes".
#[test]
fn f19_3a_f19_3d_speech_and_floor_changes_reach_the_assistant() {
    let mut w = world(Opts::default());
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Planning", Assist::Realtime, None);
    w.settle();
    wait_for(&mut w, "the first update", |w| !meeting_items(w).is_empty());
    let first = meeting_items(&mut w).remove(0);
    assert!(first.starts_with("Meeting update "), "{first}");
    assert!(first.contains("check the login page"), "{first}");
    assert!(
        first.contains("Others:") || first.contains("You:"),
        "{first}"
    );
    assert!(first.chars().count() <= 6_000);
    assert!(
        !first.contains("Floor changes:"),
        "nothing changed yet: {first}"
    );
    let t = turns(&w);
    assert_eq!(t.len(), 1, "{t:?}");
    assert_eq!(t[0].turn, 1);
    assert!(t[0].words >= 12 && !t[0].sent_at.is_empty());
    assert_eq!(t[0].changes, 0);
    // the assistant answers; the card is finished; the next update says so
    finish_turn(&w);
    set_card(&w.r.project, "AMN-2", "done");
    wait_for(&mut w, "the second update", |w| meeting_items(w).len() >= 2);
    let all = meeting_items(&mut w);
    let second = all
        .iter()
        .find(|t| t.contains("Floor changes:"))
        .unwrap_or_else(|| panic!("no update names the change: {all:?}"));
    assert!(second.contains("AMN-2"), "{second}");
    let t = turns(&w);
    assert!(t.len() >= 2 && t[1].turn == 2 && t[1].changes >= 1, "{t:?}");
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.3i: "Pause suggestions" stops the updates while the live text goes on; "Resume" sends what
/// gathered in one update.
#[test]
fn f19_3i_pause_stops_the_updates_and_resume_sends_what_gathered() {
    let mut w = world(Opts::default());
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Paused", Assist::Realtime, None);
    w.settle();
    w.r.h.send(EngineCommand::AssistPause { on: true });
    wait_state(&mut w, "paused", |v| v.state == AssistState::Paused);
    // live text goes on: the transcript grows while nothing is typed
    wait_for(&mut w, "live text", |w| {
        find_file(&w.r.project, "transcript.jsonl")
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|t| t.lines().count() >= 2)
    });
    std::thread::sleep(Duration::from_secs(8));
    assert!(meeting_items(&mut w).is_empty(), "paused: no update");
    w.r.h.send(EngineCommand::AssistPause { on: false });
    wait_for(&mut w, "an update after the resume", |w| {
        !meeting_items(w).is_empty()
    });
    let text = meeting_items(&mut w).remove(0);
    assert!(text.lines().count() >= 3, "several lines gathered: {text}");
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.3i: a question typed in "Ask the assistant" is an update of its own, marked as a question;
/// a wrong meeting or an empty text is refused.
#[test]
fn f19_3i_a_question_is_typed_as_an_update_of_its_own() {
    let mut w = world(Opts::default());
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Ask", Assist::Realtime, None);
    w.settle();
    let id = meeting_id(&mut w);
    w.r.h.send(EngineCommand::AssistAsk {
        meeting: "nope".into(),
        text: "is the login page done?".into(),
    });
    w.r.h.send(EngineCommand::AssistAsk {
        meeting: id.clone(),
        text: "   ".into(),
    });
    wait_for(&mut w, "two refusals", |w| {
        w.r.drain();
        w.r.events
            .iter()
            .filter(|e| matches!(e, EngineEvent::Assist(AssistEvent::Refused { .. })))
            .count()
            >= 2
    });
    // the question goes before any update of the speech
    w.r.h.send(EngineCommand::AssistAsk {
        meeting: id,
        text: "is the login page done?".into(),
    });
    wait_for(&mut w, "the question", |w| {
        meeting_items(w)
            .iter()
            .any(|t| t.contains("Question from the user") && t.contains("is the login page done?"))
    });
    assert!(turns(&w).iter().any(|t| t.words == 5), "{:?}", turns(&w));
    w.stop_meeting();
    w.r.h.shutdown();
}

/// `MeetingStart.assistant`: `None` takes the saved settings, `Some(none)` is "Live transcript
/// only", `Some(pick)` starts that provider for this meeting only.
#[test]
fn the_assistant_of_a_meeting_comes_with_the_start() {
    // saved: the orchestrator's provider; this meeting: no assistant
    let mut w = world(Opts::default());
    w.r.wait("lead running", |r| r.running("lead"));
    w.start(
        "Only text",
        Assist::Realtime,
        Some(AssistSettings {
            assistant: AssistantMode::None,
            ..Default::default()
        }),
    );
    wait_state(&mut w, "live only", |v| v.live_only);
    std::thread::sleep(Duration::from_millis(500));
    assert!(w.assistant().is_none());
    w.stop_meeting();
    wait_state(&mut w, "off", |v| {
        v.state == AssistState::Off && !v.live_only
    });
    w.r.h.shutdown();

    // saved: no assistant; this meeting: a pick
    let mut w = world(Opts {
        assist: Box::new(|a| a.assistant = AssistantMode::None),
        ..Default::default()
    });
    w.r.wait("lead running", |r| r.running("lead"));
    w.start(
        "Picked",
        Assist::Realtime,
        Some(AssistSettings {
            assistant: AssistantMode::Pick,
            provider: Some("claude2".into()),
            model: Some("m".into()),
            ..Default::default()
        }),
    );
    w.r.wait("assistant running", |r| r.running(ID));
    let a = w.assistant().expect("an assistant");
    assert_eq!(a.record.provider, "claude2");
    assert!(w.log().iter().any(|e| e.kind == EventKind::AssistStart));
    w.stop_meeting();
    w.r.h.shutdown();
}

/// F19.3 pace "Calm" (plan 2.6, risk 8; gap reported by M11-B05): at most one update per minute.
/// The first update is sent at once; with speech going on and the assistant idle again, the second
/// waits until 60 seconds have passed since the first (Fast would send it 10 seconds after the turn
/// ended: see the first test), and then is sent. Added by the Tester (M11-T01).
#[test]
fn f19_3_calm_pace_sends_at_most_one_update_a_minute() {
    let mut w = world(Opts {
        assist: Box::new(|a| a.pace = am_core::assist::AssistPace::Calm),
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Calm", Assist::Realtime, None);
    w.settle();
    wait_for(&mut w, "the first update", |w| !meeting_items(w).is_empty());
    let first_seen = std::time::Instant::now();
    finish_turn(&w);
    // 40 seconds of speech go by (the live text goes on), the assistant sits idle: no second update
    std::thread::sleep(Duration::from_secs(40));
    assert_eq!(
        meeting_items(&mut w).len(),
        1,
        "Calm: nothing within the minute"
    );
    wait_for(&mut w, "the second update after the minute", |w| {
        meeting_items(w).len() >= 2
    });
    let gap = first_seen.elapsed();
    assert!(
        gap >= Duration::from_secs(55),
        "second update came {gap:?} after the first"
    );
    assert!(
        gap < Duration::from_secs(100),
        "and not much later: {gap:?}"
    );
    w.stop_meeting();
    w.r.h.shutdown();
}

// ---- M11 fix (D1, card AMN-62): an update whose delivery failed ----------------------------------
//
// In the real run an update was typed at 269.8 s and no proof (hook, screen) came within two
// submit timeouts, so the queue item failed and the queue paused; the CLI took the prompt a little
// later and answered. The panel then stayed at "Starting" to the end of the recording.

use am_core::queue::PauseKind;

fn short_submit(c: &mut EngineConfig) {
    c.submit_timeout = Duration::from_secs(1);
}

/// The queue item of the first update (kind `meeting`) in the assistant's queue.
fn first_update(w: &mut W) -> Option<am_engine::QueueItemView> {
    w.r.queue(ID)?
        .items
        .into_iter()
        .find(|i| i.item.kind == QueueKind::Meeting)
}

fn delivery_failed_pause(w: &mut W) -> bool {
    w.r.queue(ID).is_some_and(|q| {
        q.pause_reasons
            .iter()
            .any(|e| e.reason == PauseKind::DeliveryFailed)
    })
}

/// Start a meeting and wait until the first update was typed and its delivery failed (no proof).
fn world_with_a_failed_update(tweak: Box<dyn Fn(&mut EngineConfig)>) -> W {
    let mut w = world(Opts {
        tweak,
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Failing", Assist::Realtime, None);
    w.settle();
    wait_for(&mut w, "the first update failed", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Failed)
    });
    w
}

fn late_answer(w: &mut W, name: &str) {
    let meeting = meeting_id(w);
    w.r.send_file(
        ID,
        name,
        json!({ "to": "meeting", "act": "inform", "work": meeting,
          "suggestions": [ { "kind": "info", "text": "AMN-1 is already done." } ] }),
    );
}

/// What a recovered update must look like: delivered once, no pause, no second typing of it, and
/// the panel back to Listening with a next update going out.
fn assert_recovered_and_going_on(w: &mut W, first_id: &str) {
    wait_for(w, "the first update delivered, no pause", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Delivered)
            && !delivery_failed_pause(w)
    });
    let it = first_update(w).unwrap();
    assert_eq!(it.item.id, first_id);
    assert_eq!(it.item.attempts, 1, "typed once, never again");
    wait_for(w, "a next update", |w| meeting_items(w).len() >= 2);
    let ids: Vec<String> =
        w.r.queue(ID)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.item.kind == QueueKind::Meeting)
            .map(|i| i.item.id.clone())
            .collect();
    assert!(ids.len() >= 2 && ids[0] != ids[1], "{ids:?}");
    finish_turn(w);
    wait_state(w, "listening again", |v| v.state == AssistState::Listening);
}

/// D1, the real case: the proof is late and it is an answer to `meeting`. The failed update counts
/// as delivered, the pause goes, nothing is typed a second time, the next update goes out and the
/// panel returns to Listening.
#[test]
fn d1_a_late_answer_proves_a_failed_update_delivered() {
    let mut w = world_with_a_failed_update(Box::new(|c| {
        short_submit(c);
        // the assistant's own recovery must not step in before the late answer
        c.assist_redeliver_wait = Duration::from_secs(120);
    }));
    assert!(delivery_failed_pause(&mut w), "the queue paused");
    let first = first_update(&mut w).unwrap().item.id;
    late_answer(&mut w, "late1.json");
    assert_recovered_and_going_on(&mut w, &first);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// D1: the late proof is a turn that starts (no answer yet): same result.
#[test]
fn d1_a_late_turn_start_proves_a_failed_update_delivered() {
    let mut w = world_with_a_failed_update(Box::new(|c| {
        short_submit(c);
        c.assist_redeliver_wait = Duration::from_secs(120);
    }));
    let first = first_update(&mut w).unwrap().item.id;
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "update"}));
    wait_for(&mut w, "the first update delivered, no pause", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Delivered)
            && !delivery_failed_pause(w)
    });
    // the turn is running: the panel reads, it does not sit at Starting
    wait_state(&mut w, "reading", |v| v.state == AssistState::Reading);
    hook(&w.r, ID, "Stop", json!({}));
    assert_recovered_and_going_on(&mut w, &first);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// An ordinary agent keeps Feature 12: a failed delivery shows its reason and pauses the queue,
/// and nothing types the prompt again by itself, however late a turn starts.
#[test]
fn d1_an_ordinary_agents_queue_still_pauses_on_a_failed_delivery() {
    let mut w = world(Opts {
        tweak: Box::new(|c| {
            short_submit(c);
            c.assist_redeliver_wait = Duration::from_secs(1);
        }),
        ..Default::default()
    });
    w.r.wait("lead running", |r| r.running("lead"));
    w.r.create("Worker", "claude");
    w.r.wait("worker running", |r| r.running("worker"));
    hook(
        &w.r,
        "worker",
        "SessionStart",
        json!({"source": "startup", "model": "m"}),
    );
    wait_for(&mut w, "brief delivering", |w| {
        w.r.queue("worker").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.state == ItemState::Delivering)
        })
    });
    hook(
        &w.r,
        "worker",
        "UserPromptSubmit",
        json!({"prompt": "brief"}),
    );
    hook(&w.r, "worker", "Stop", json!({}));
    w.r.settle("worker");
    w.r.h.send(EngineCommand::QueueAdd {
        agent: "worker".into(),
        text: "do the thing".into(),
        attachments: vec![],
        delivery: am_core::queue::Delivery::Idle,
        top: false,
        prd_id: None,
    });
    wait_for(&mut w, "the prompt failed and the queue paused", |w| {
        w.r.queue("worker").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Prompt && i.item.state == ItemState::Failed)
                && q.pause_reasons
                    .iter()
                    .any(|e| e.reason == PauseKind::DeliveryFailed)
        })
    });
    // well past any recovery wait of the assistant: still failed, still paused, typed once
    std::thread::sleep(Duration::from_secs(4));
    let q = w.r.queue("worker").unwrap();
    let it = q
        .items
        .iter()
        .find(|i| i.item.kind == QueueKind::Prompt)
        .unwrap();
    assert_eq!(it.item.state, ItemState::Failed);
    assert_eq!(it.item.attempts, 1);
    assert!(q.paused);
    w.r.h.shutdown();
}

/// D1, a real failure: the CLI took nothing. No turn and no answer within the wait, so the same
/// item (the speech of that update is in it) is typed one more time, once; when that is taken, the
/// updates go on. The speech is not lost and no second update item is made for it.
#[test]
fn d1_a_really_failed_update_is_typed_once_more_with_its_speech() {
    let mut w = world_with_a_failed_update(Box::new(|c| {
        short_submit(c);
        c.assist_redeliver_wait = Duration::from_secs(2);
    }));
    let first = first_update(&mut w).unwrap().item;
    assert!(first
        .text
        .as_deref()
        .is_some_and(|t| t.contains("check the login page")));
    wait_for(&mut w, "the same item typed again", |w| {
        first_update(w)
            .is_some_and(|i| i.item.attempts == 2 && i.item.state == ItemState::Delivering)
    });
    let again = first_update(&mut w).unwrap().item;
    assert_eq!(again.id, first.id, "the same item");
    assert_eq!(again.text, first.text, "with the same speech");
    assert_eq!(
        meeting_items(&mut w).len(),
        1,
        "no second item for that speech"
    );
    assert!(
        !delivery_failed_pause(&mut w),
        "the pause went when it was put back"
    );
    // now the CLI takes it and answers
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "update"}));
    wait_for(&mut w, "delivered", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Delivered)
    });
    assert_eq!(
        first_update(&mut w).unwrap().item.attempts,
        2,
        "typed twice in all, once after the failure"
    );
    hook(&w.r, ID, "Stop", json!({}));
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    wait_for(&mut w, "a next update", |w| meeting_items(w).len() >= 2);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// D1, a delivery that keeps failing: after the one new try the panel says so (a stall with a
/// reason, not "Starting"), and "Start again" starts a new assistant that works.
#[test]
fn d1_a_delivery_that_keeps_failing_stalls_and_start_again_works() {
    let mut w = world_with_a_failed_update(Box::new(|c| {
        short_submit(c);
        c.assist_redeliver_wait = Duration::from_secs(2);
    }));
    wait_state(&mut w, "a stall with its reason", |v| {
        v.state == AssistState::Stalled && v.reason == Some(am_core::assist::StallReason::Other)
    });
    let v = w.assist_view().unwrap();
    assert!(
        v.reason_text
            .as_deref()
            .is_some_and(|t| t.contains("did not take the update")),
        "{v:?}"
    );
    assert_eq!(w.r.view().meeting.unwrap().state, MeetingState::Recording);
    assert!(w.log().iter().any(|e| e.kind == EventKind::AssistStalled));
    w.r.h.send(EngineCommand::AssistRestart);
    wait_state(&mut w, "not stalled again", |v| {
        v.state != AssistState::Stalled && v.agent.is_some()
    });
    wait_for(&mut w, "a second assist-start", |w| {
        w.log()
            .iter()
            .filter(|e| e.kind == EventKind::AssistStart)
            .count()
            == 2
    });
    w.settle();
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// D1, the safety net: an assistant that sits at Starting with no message for `assist_no_answer`
/// (here a brief nobody proves is not what this is: the CLI took the brief but the state never
/// moves on) becomes a stall with a reason, and an answer clears it.
#[test]
fn d1_a_state_that_never_moves_on_becomes_a_stall() {
    let mut w = world(Opts {
        tweak: Box::new(|c| {
            short_submit(c);
            c.assist_no_answer = Duration::from_secs(4);
            // a failed update stays failed and is not typed again within this test
            c.assist_redeliver_wait = Duration::from_secs(600);
        }),
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("Net", Assist::Realtime, None);
    w.settle();
    // the update fails and nothing else happens: stuck at Starting
    wait_for(&mut w, "the first update failed", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Failed)
    });
    wait_state(&mut w, "a stall, not Starting", |v| {
        v.state == AssistState::Stalled
    });
    let v = w.assist_view().unwrap();
    assert_eq!(v.reason, Some(am_core::assist::StallReason::NoAnswer));
    assert!(v.reason_text.is_some());
    // it does not flip back to Starting while nothing changed
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(w.assist_view().unwrap().state, AssistState::Stalled);
    // a late answer clears it
    late_answer(&mut w, "late-net.json");
    wait_state(&mut w, "not stalled any more", |v| {
        v.state != AssistState::Stalled
    });
    w.stop_meeting();
    w.r.h.shutdown();
}

/// S13: exercise `assist_follow`'s safety net directly with `awaiting_since == None` (no update
/// sent yet: launch brief never proved, so stuck at `Starting`), then clear the stall when the
/// brief completes.
#[test]
fn s13_safety_net_stalls_stuck_starting_without_update_and_clears_when_ready() {
    let mut w = world(Opts {
        tweak: Box::new(|c| {
            short_submit(c);
            c.assist_no_answer = Duration::from_secs(3);
            c.brief_timeout = Duration::from_secs(60);
        }),
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    let pick = AssistSettings {
        assistant: AssistantMode::Pick,
        provider: Some("launch_hold".into()),
        model: Some("m".into()),
        ..Default::default()
    };
    w.start("NetStarting", Assist::Realtime, Some(pick));
    wait_state(&mut w, "starting", |v| v.state == AssistState::Starting);
    wait_state(&mut w, "safety net stall", |v| {
        v.state == AssistState::Stalled
    });
    let v = w.assist_view().unwrap();
    assert_eq!(v.reason, Some(am_core::assist::StallReason::NoAnswer));
    assert!(
        v.reason_text
            .as_deref()
            .is_some_and(|t| t.contains("with no progress")),
        "{v:?}"
    );
    // Now the CLI confirms its launch brief via `.ack`: the state moves on and the stall clears.
    let (ack_path, code) = w.held_ack.lock().unwrap().clone().unwrap();
    std::fs::write(ack_path, code).unwrap();
    wait_state(&mut w, "listening after brief", |v| {
        v.state == AssistState::Listening
    });
    w.stop_meeting();
    w.r.h.shutdown();
}

/// M11R-5: pausing suggestions while stuck at `Starting` must not disable the safety net; a normal
/// `Paused` state after the brief is delivered must still never stall.
#[test]
fn m11r5_pausing_while_starting_still_stalls_and_normal_pause_stays_paused() {
    let mut w = world(Opts {
        tweak: Box::new(|c| {
            short_submit(c);
            c.assist_no_answer = Duration::from_secs(3);
            c.brief_timeout = Duration::from_secs(60);
        }),
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    let pick = AssistSettings {
        assistant: AssistantMode::Pick,
        provider: Some("launch_hold".into()),
        model: Some("m".into()),
        ..Default::default()
    };
    w.start("PauseStarting", Assist::Realtime, Some(pick));
    wait_state(&mut w, "starting", |v| v.state == AssistState::Starting);
    w.r.h.send(EngineCommand::AssistPause { on: true });
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(w.assist_view().unwrap().state, AssistState::Starting);
    wait_state(&mut w, "safety net stall while paused at Starting", |v| {
        v.state == AssistState::Stalled
    });
    let v = w.assist_view().unwrap();
    assert_eq!(v.reason, Some(am_core::assist::StallReason::NoAnswer));
    assert!(
        v.reason_text
            .as_deref()
            .is_some_and(|t| t.contains("with no progress")),
        "{v:?}"
    );
    // When the brief succeeds while still paused, it enters normal Paused and never stalls.
    let (ack_path, code) = w.held_ack.lock().unwrap().clone().unwrap();
    std::fs::write(ack_path, code).unwrap();
    wait_state(&mut w, "paused once delivered", |v| {
        v.state == AssistState::Paused
    });
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(w.assist_view().unwrap().state, AssistState::Paused);
    w.stop_meeting();
    w.r.h.shutdown();
}

/// M11R-6: a late turn caught via `turn_starts` that already ended without an outbox answer must
/// clear `awaiting_since` and not trigger a false `NoAnswer` stall later.
#[test]
fn m11r6_completed_late_turn_without_answer_clears_awaiting_since() {
    let mut w = world_with_a_failed_update(Box::new(|c| {
        short_submit(c);
        c.assist_no_answer = Duration::from_secs(4);
        c.assist_redeliver_wait = Duration::from_secs(120);
    }));
    let first = first_update(&mut w).unwrap().item.id;
    // Complete the late turn before `assist_watch` sees it running, with no outbox answer.
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "update"}));
    hook(&w.r, ID, "Stop", json!({}));
    wait_for(&mut w, "late-turn proof recorded", |w| {
        first_update(w).is_some_and(|i| i.item.id == first && i.item.state == ItemState::Delivered)
            && !delivery_failed_pause(w)
    });
    wait_state(&mut w, "listening after completed late turn", |v| {
        v.state == AssistState::Listening
    });
    // Pause updates so no second update resets `awaiting_since`, and wait past `assist_no_answer`.
    w.r.h.send(EngineCommand::AssistPause { on: true });
    wait_state(&mut w, "paused", |v| v.state == AssistState::Paused);
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(
        w.assist_view().unwrap().state,
        AssistState::Paused,
        "must not hit a false NoAnswer stall after the late turn already finished"
    );
    w.stop_meeting();
    w.r.h.shutdown();
}

/// M11R-7: restarting the assistant (`StartFreshAgent`) while a meeting update is `Failed` must
/// clear `rt.failed_at` and drop the stale `Failed` meeting item so the new process's brief turn
/// does not falsely mark the old update `late-turn` or re-type it.
#[test]
fn m11r7_start_fresh_with_failed_update_does_not_prove_old_update_on_brief() {
    let mut w = world_with_a_failed_update(Box::new(|c| {
        short_submit(c);
        c.assist_redeliver_wait = Duration::from_secs(120);
    }));
    let old_id = first_update(&mut w).unwrap().item.id;
    assert!(delivery_failed_pause(&mut w));
    w.r.h.send(EngineCommand::StartFreshAgent(ID.into()));
    // Wait for the fresh process's brief to start delivering, then complete its brief turn.
    wait_for(&mut w, "fresh brief delivering", |w| {
        w.r.queue(ID).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Brief && i.item.state == ItemState::Delivering)
        })
    });
    hook(
        &w.r,
        ID,
        "SessionStart",
        json!({"source": "startup", "model": "m"}),
    );
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "brief"}));
    hook(&w.r, ID, "Stop", json!({}));
    wait_state(&mut w, "listening on fresh assistant", |v| {
        v.state == AssistState::Listening
    });
    assert!(
        !delivery_failed_pause(&mut w),
        "old DeliveryFailed pause must not persist onto the fresh process"
    );
    assert!(
        !w.r.queue(ID)
            .unwrap()
            .items
            .iter()
            .any(|i| i.item.id == old_id && i.item.kind == QueueKind::Meeting),
        "stale Failed meeting item {old_id} must not survive into the fresh process"
    );
    let late_logs = w
        .log()
        .into_iter()
        .filter(|e| {
            e.kind == EventKind::Submit
                && e.data.get("proof").and_then(|v| v.as_str()) == Some("late-turn")
        })
        .count();
    assert_eq!(late_logs, 0, "fresh brief must not log a bogus late-turn");
    w.stop_meeting();
    w.r.h.shutdown();
}

/// S17: an update typed with its Prompt hook dropped, answered to `meeting` before
/// `submit_timeout` expires, must be proved delivered ("answer"), never failed, and never
/// typed a second time.
#[test]
fn s17_answer_before_submit_timeout_proves_update_and_prevents_retype() {
    let mut w = world(Opts {
        tweak: Box::new(|c| {
            c.submit_timeout = Duration::from_secs(3);
            c.assist_redeliver_wait = Duration::from_secs(1);
        }),
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("S17", Assist::Realtime, None);
    w.settle();
    wait_for(&mut w, "first update delivering", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Delivering)
    });
    let first_id = first_update(&mut w).unwrap().item.id;
    // Prompt hook is dropped; assistant answers to `meeting` and stops BEFORE 2 * submit_timeout.
    late_answer(&mut w, "s17.json");
    hook(&w.r, ID, "Stop", json!({}));
    wait_for(&mut w, "first update proved delivered by answer", |w| {
        first_update(w).is_some_and(|i| {
            i.item.id == first_id
                && i.item.state == ItemState::Delivered
                && i.item.proof.as_deref() == Some("answer")
        }) && !delivery_failed_pause(w)
    });
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    // Wait past what would have been 2 * submit_timeout + redeliver_wait: never failed or retyped.
    std::thread::sleep(Duration::from_secs(4));
    let it = first_update(&mut w).unwrap().item;
    assert_eq!(it.id, first_id);
    assert_eq!(it.state, ItemState::Delivered);
    assert_eq!(it.attempts, 1, "must never be typed a second time");
    assert!(
        !w.log()
            .iter()
            .any(|e| e.kind == EventKind::QueueFail && e.agent.as_deref() == Some(ID)),
        "must not fail after answer already arrived"
    );
    w.stop_meeting();
    w.r.h.shutdown();
}

/// S18: cancelling a failed meeting update must stop the no-answer clock immediately so silence
/// for `assist_no_answer` leaves the assistant `Listening` with no false `NoAnswer` stall.
#[test]
fn s18_cancelling_failed_update_stops_no_answer_clock() {
    let mut w = world(Opts {
        tone_secs: 2,
        tweak: Box::new(|c| {
            short_submit(c);
            c.assist_no_answer = Duration::from_secs(4);
            c.assist_redeliver_wait = Duration::from_secs(120);
        }),
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("S18", Assist::Realtime, None);
    w.settle();
    wait_for(&mut w, "the first update failed", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Failed)
    });
    let first_id = first_update(&mut w).unwrap().item.id;
    w.r.h.send(EngineCommand::QueueCancel {
        agent: ID.into(),
        item: first_id,
    });
    wait_for(&mut w, "delivery failed pause cleared", |w| {
        !delivery_failed_pause(w)
    });
    wait_state(&mut w, "listening after cancel", |v| {
        v.state == AssistState::Listening
    });
    std::thread::sleep(Duration::from_secs(5));
    let v = w.assist_view().unwrap();
    assert_eq!(
        v.state,
        AssistState::Listening,
        "cancelled update must not leave no-answer clock running: {v:?}"
    );
    assert_eq!(
        meeting_items(&mut w).len(),
        1,
        "expected silence after cancelling"
    );
    w.stop_meeting();
    w.r.h.shutdown();
}

/// S19: `RestartAgent` and `StartFreshAgent` on the assistant's own row must route through
/// `assist_restart` and deliver a meeting brief carrying the last 3 minutes of live text.
#[test]
fn s19_restart_and_start_fresh_on_assistant_route_through_assist_restart() {
    let mut w = world(Opts {
        tweak: Box::new(|c| {
            short_submit(c);
            c.assist_redeliver_wait = Duration::from_secs(120);
        }),
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    w.start("S19", Assist::Realtime, None);
    w.settle();
    wait_for(&mut w, "first update failed", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Failed)
    });

    // 1. RestartAgent on the assistant row -> assist_restart with meeting brief + live text.
    w.r.h.send(EngineCommand::RestartAgent(ID.into()));
    wait_for(&mut w, "second AssistStart logged", |w| {
        w.log()
            .iter()
            .filter(|e| e.kind == EventKind::AssistStart)
            .count()
            == 2
    });
    wait_for(&mut w, "restarted brief delivering", |w| {
        w.r.queue(ID).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Brief && i.item.state == ItemState::Delivering)
        })
    });
    let brief1 =
        w.r.queue(ID)
            .unwrap()
            .items
            .into_iter()
            .find(|i| i.item.kind == QueueKind::Brief)
            .and_then(|i| i.item.text)
            .unwrap_or_default();
    assert!(
        brief1.contains("[MEETING ASSISTANT]") && brief1.contains("You were briefed again"),
        "RestartAgent must send meeting refresh brief, got: {brief1}"
    );
    assert!(
        brief1.contains("check the login page"),
        "RestartAgent brief must carry recent live text, got: {brief1}"
    );
    assert!(
        !brief1.contains("First read the file"),
        "RestartAgent must not send generic start brief"
    );
    hook(
        &w.r,
        ID,
        "SessionStart",
        json!({"source": "startup", "model": "m"}),
    );
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "brief"}));
    hook(&w.r, ID, "Stop", json!({}));
    wait_state(&mut w, "listening after RestartAgent", |v| {
        v.state == AssistState::Listening
    });
    assert!(!delivery_failed_pause(&mut w));

    // 2. StartFreshAgent on the assistant row while an update is delivering -> assist_restart.
    wait_for(&mut w, "next update delivering", |w| {
        w.r.queue(ID).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Meeting && i.item.state == ItemState::Delivering)
        })
    });
    w.r.h.send(EngineCommand::StartFreshAgent(ID.into()));
    wait_for(&mut w, "third AssistStart logged", |w| {
        w.log()
            .iter()
            .filter(|e| e.kind == EventKind::AssistStart)
            .count()
            == 3
    });
    wait_for(&mut w, "fresh brief delivering", |w| {
        w.r.queue(ID).is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.kind == QueueKind::Brief && i.item.state == ItemState::Delivering)
        })
    });
    let brief2 =
        w.r.queue(ID)
            .unwrap()
            .items
            .into_iter()
            .find(|i| i.item.kind == QueueKind::Brief)
            .and_then(|i| i.item.text)
            .unwrap_or_default();
    assert!(
        brief2.contains("[MEETING ASSISTANT]") && brief2.contains("You were briefed again"),
        "StartFreshAgent must send meeting refresh brief, got: {brief2}"
    );
    assert!(
        brief2.contains("check the login page"),
        "StartFreshAgent brief must carry recent live text, got: {brief2}"
    );
    assert!(
        !brief2.contains("First read the file"),
        "StartFreshAgent must not send generic start brief"
    );
    hook(
        &w.r,
        ID,
        "SessionStart",
        json!({"source": "startup", "model": "m"}),
    );
    hook(&w.r, ID, "UserPromptSubmit", json!({"prompt": "brief"}));
    hook(&w.r, ID, "Stop", json!({}));
    wait_state(&mut w, "listening after StartFreshAgent", |v| {
        v.state == AssistState::Listening
    });
    w.stop_meeting();
    w.r.h.shutdown();
}

/// S20: on a provider with screen busy markers (e.g. `agy`), `ScreenState::Unknown` output without
/// a busy turn (`turn_starts` unchanged) must NOT falsely prove a failed meeting update.
#[test]
fn s20_unknown_screen_output_without_busy_turn_does_not_prove_failed_update() {
    struct NodeScreenProv {
        script: PathBuf,
    }
    impl am_engine::Provider for NodeScreenProv {
        fn name(&self) -> &str {
            "agy"
        }
        fn launch(&self, _ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
            Ok(LaunchSpec {
                program: "node".into(),
                args: vec![self.script.to_string_lossy().into_owned()],
                env: vec![],
                env_remove: vec![],
            })
        }
        fn launch_with_brief(
            &self,
            ctx: &LaunchCtx,
            brief: Option<&str>,
        ) -> Result<LaunchSpec, ProviderError> {
            if let Some(code) =
                brief.and_then(|b| b.split_whitespace().find(|w| w.starts_with("BR-")))
            {
                let ack = ctx.layout.agent(&ctx.agent.id).ack();
                let _ = std::fs::create_dir_all(ack.parent().unwrap());
                let _ = std::fs::write(ack, code);
            }
            self.launch(ctx)
        }
        fn uses_telemetry(&self) -> bool {
            false
        }
        fn parse_telemetry(&self, _line: &str) -> Option<Telemetry> {
            None
        }
        fn clear_text(&self) -> Option<&'static str> {
            None
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                brief_at_launch: am_engine::provider::BriefAtLaunch::Flag("-i"),
                screen_detection: true,
                hooks: false,
                ..Capabilities::GENERIC
            }
        }
    }

    let dir = common::tmp("s20-agy");
    let trigger = dir.join("emit-unknown.flag");
    let script = dir.join("agy-fake.cjs");
    std::fs::write(
        &script,
        format!(
            "const fs = require('fs');\n\
             process.stdin.resume();\n\
             console.log('? for shortcuts');\n\
             setInterval(() => {{\n\
               if (fs.existsSync({t})) {{\n\
                 fs.unlinkSync({t});\n\
                 console.log('background status repaint');\n\
               }}\n\
             }}, 30);\n",
            t = serde_json::to_string(&trigger.to_string_lossy().into_owned()).unwrap(),
        ),
    )
    .unwrap();

    let mut w = world(Opts {
        extra_providers: vec![Arc::new(NodeScreenProv { script })],
        tweak: Box::new(|c| {
            c.submit_timeout = Duration::from_secs(1);
            c.screen_quiet = Duration::from_secs(3);
            c.assist_redeliver_wait = Duration::from_secs(120);
        }),
        ..Default::default()
    });
    seed_board(&w.r.project);
    w.r.wait("lead running", |r| r.running("lead"));
    let pick = AssistSettings {
        assistant: AssistantMode::Pick,
        provider: Some("agy".into()),
        model: Some("m".into()),
        ..Default::default()
    };
    w.start("S20", Assist::Realtime, Some(pick));
    wait_state(&mut w, "listening", |v| v.state == AssistState::Listening);
    wait_for(&mut w, "first update failed", |w| {
        first_update(w).is_some_and(|i| i.item.state == ItemState::Failed)
    });
    assert!(delivery_failed_pause(&mut w));

    // Emit ScreenState::Unknown output without any busy marker: AgentState becomes Active,
    // turn_starts stays 0. Must NOT falsely prove the failed update.
    std::fs::write(&trigger, "1").unwrap();
    w.r.wait("agy active on unknown output", |r| {
        r.state(ID) == Some(am_core::registry::AgentState::Active)
    });
    std::thread::sleep(Duration::from_millis(700));
    let it = first_update(&mut w).unwrap().item;
    assert_eq!(
        it.state,
        ItemState::Failed,
        "ScreenState::Unknown output without a busy turn must not prove failed update"
    );
    assert!(delivery_failed_pause(&mut w));
    assert!(
        !w.log().iter().any(|e| {
            e.kind == EventKind::Submit
                && e.data.get("proof").and_then(|v| v.as_str()) == Some("late-turn")
        }),
        "must not log bogus late-turn"
    );
    w.stop_meeting();
    w.r.h.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
