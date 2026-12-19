//! Unit tests for `Runtime::detect_quiet_state` and screen-mode `repeat` breaker suppression (`M14.1`, AC-3, AC-4).

use crate::floor::Floor;
use crate::provider::{
    Capabilities, LaunchCtx, LaunchSpec, Provider, ProviderError, Telemetry, TokenSource,
};
use crate::provider_screen::ScreenState;
use crate::runtime::{InFlight, Runtime, StepCfg, TurnEdge, TurnOutcome};
use crate::EngineConfig;
use am_core::breaker::BreakerLevel;
use am_core::queue::{Queue, QueueKind, QueueSource};
use am_core::registry::{AgentState, NewAgent};
use am_core::FloorLayout;
use am_term::{PtySession, SpawnConfig};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static N: AtomicU64 = AtomicU64::new(0);

fn tmp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-rt-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

struct ScreenFake {
    state: Arc<Mutex<ScreenState>>,
}

impl Provider for ScreenFake {
    fn name(&self) -> &str {
        "antigravity"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        crate::GenericProvider {
            name: "antigravity".into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        false
    }
    fn parse_telemetry(&self, _line: &str) -> Option<Telemetry> {
        None
    }
    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            screen_detection: true,
            tokens: TokenSource::None,
            ..Capabilities::GENERIC
        }
    }
    fn screen_state(&self, _screen: &str) -> ScreenState {
        *self.state.lock().unwrap()
    }
}

fn idle_shell_session() -> PtySession {
    #[cfg(windows)]
    let cfg = SpawnConfig::new("cmd.exe");
    #[cfg(not(windows))]
    let cfg = SpawnConfig::new("sh");
    let s = PtySession::spawn(cfg).unwrap();
    // Wait briefly for initial shell output, then let since_output age past screen_quiet.
    std::thread::sleep(Duration::from_millis(200));
    s
}

fn step_cfg(screen_quiet_ms: u64) -> StepCfg {
    StepCfg {
        quiet: Duration::from_millis(screen_quiet_ms),
        screen_quiet: Duration::from_millis(screen_quiet_ms),
        fallback: Duration::from_secs(30),
        submit_timeout: Duration::from_secs(8),
        interrupt_idle: Duration::from_secs(60),
        typing_guard: Duration::from_millis(0),
        pause_on_failure: true,
    }
}

const AGY_READY_FRAME_1: &str = "header\n> previous reply\n  done\n────────────\n>\n────────────\n? for shortcuts                                  Gemini 4 Argon · medium";
const AGY_READY_FRAME_2: &str = "header\n> previous reply\n  done\n────────────\n>\n────────────\n? for shortcuts                                  Gemini 4 Argon · medium ";
const AGY_BUSY_FRAME: &str =
    "header\n> previous reply\n  done\n────────────\n>\n────────────\nesc to cancel";

#[test]
fn idle_repaints_on_ready_screen_produce_no_phantom_turns_and_no_repeat_trip() {
    let p = tmp_dir("idle-repaint");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "antigravity", "leadModel": "m",
        "defaultProvider": "antigravity", "defaultTempModel": "m",
        "providerCommands": { "antigravity": "cmd.exe" }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();

    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let provider = ScreenFake {
        state: state.clone(),
    };
    let cfg = EngineConfig {
        start_sessions: false,
        poll_limits: false,
        ..EngineConfig::default()
    };
    let mut f = Floor::open(
        "f1".into(),
        p.clone(),
        cfg,
        Arc::new(|_| {}),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::default(),
        true,
    )
    .unwrap();
    let rec = f.registry.get("lead").unwrap().clone();
    let session = idle_shell_session();
    let scfg = step_cfg(80);
    let mut rt = Runtime::new(Queue::default());

    // First idle settle initializes last_idle_screen / last_idle_tail.
    std::thread::sleep(Duration::from_millis(120));
    let mut out0 = TurnOutcome::default();
    rt.detect_quiet_state(
        &session,
        &provider,
        true,
        Some(AGY_READY_FRAME_1),
        &scfg,
        &mut out0,
    );
    assert_eq!(rt.state, AgentState::Idle);
    assert!(!out0.turn_finished);

    // Simulate 6 consecutive PTY output bursts (e.g. cursor blink / footer redraw) on Ready screen.
    for i in 0..6 {
        let _ = session.write_raw(b"\x1b[?25h");
        let frame = if i % 2 == 0 {
            AGY_READY_FRAME_1
        } else {
            AGY_READY_FRAME_2
        };
        let mut out = TurnOutcome::default();
        rt.detect_quiet_state(&session, &provider, true, Some(frame), &scfg, &mut out);
        assert_eq!(rt.state, AgentState::Idle, "must stay Idle on frame {i}");
        assert!(!out.turn_finished, "no phantom turn_finished on frame {i}");
        assert!(out.edges.is_empty(), "no phantom TurnEdge on frame {i}");
        f.apply_guard_turn_outcome("lead", &rec, &out);
    }

    assert_eq!(
        f.breaker.level("lead"),
        BreakerLevel::None,
        "idle Ready repaints must never trip repeat"
    );
    session.kill();
}

#[test]
fn five_genuine_busy_to_idle_screen_turns_with_identical_tail_trip_repeat() {
    let p = tmp_dir("genuine-repeat");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "antigravity", "leadModel": "m",
        "defaultProvider": "antigravity", "defaultTempModel": "m",
        "providerCommands": { "antigravity": "cmd.exe" }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();

    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let provider = ScreenFake {
        state: state.clone(),
    };
    let cfg = EngineConfig {
        start_sessions: false,
        poll_limits: false,
        ..EngineConfig::default()
    };
    let mut f = Floor::open(
        "f1".into(),
        p.clone(),
        cfg,
        Arc::new(|_| {}),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::default(),
        true,
    )
    .unwrap();
    let l = FloorLayout::new(&p);
    let ann = f
        .registry
        .add(
            &l,
            NewAgent {
                name: "Ann".into(),
                cwd: p.clone(),
                provider: "antigravity".into(),
                model: "m".into(),
                role: "worker".into(),
                goal: "work".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    f.ensure_runtime(&ann);
    let rec = f.registry.get(&ann).unwrap().clone();
    let session = idle_shell_session();
    let scfg = step_cfg(80);
    let mut rt = Runtime::new(Queue::default());

    for turn in 1..=5 {
        *state.lock().unwrap() = ScreenState::Busy;
        let mut out_busy = TurnOutcome::default();
        rt.detect_quiet_state(
            &session,
            &provider,
            true,
            Some(AGY_BUSY_FRAME),
            &scfg,
            &mut out_busy,
        );
        assert_eq!(rt.state, AgentState::Active);
        assert!(matches!(
            out_busy.edges.as_slice(),
            [TurnEdge::Start { .. }]
        ));

        std::thread::sleep(Duration::from_millis(120));
        *state.lock().unwrap() = ScreenState::Ready;
        let mut out_idle = TurnOutcome::default();
        rt.detect_quiet_state(
            &session,
            &provider,
            true,
            Some(AGY_READY_FRAME_1),
            &scfg,
            &mut out_idle,
        );
        assert_eq!(rt.state, AgentState::Idle);
        assert!(out_idle.turn_finished);
        assert!(out_idle.turn_substantive);

        f.rts.get_mut(&ann).unwrap().session = None;
        // Inject identical screen text on a dummy session-less check by directly calling
        // breaker via on_turn_end_screen through transcript_tail:
        let tail = crate::provider_screen::transcript_tail("antigravity", AGY_READY_FRAME_1, 10);
        if let Some(trip) = f
            .breaker
            .on_turn_end_screen(&ann, &tail, chrono::Utc::now())
        {
            f.apply_trip(trip);
        }
        if turn < 5 {
            assert_eq!(
                f.breaker.level(&ann),
                BreakerLevel::None,
                "turn {turn} must not trip repeat"
            );
        } else {
            assert_eq!(
                f.breaker.level(&ann),
                BreakerLevel::Steer,
                "5th genuine identical turn must trip repeat"
            );
        }
    }
    let _ = rec;
    session.kill();
}

#[test]
fn unproven_in_flight_stays_active_during_submit_timeout() {
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let provider = ScreenFake { state };
    let session = idle_shell_session();
    let scfg = step_cfg(50);
    std::thread::sleep(Duration::from_millis(100));

    let mut rt = Runtime::new(Queue::default());
    rt.in_flight = Some(InFlight {
        item_id: "q-1".into(),
        kind: QueueKind::Prompt,
        source: QueueSource::User,
        message_ids: vec![],
        snippet: "hello".into(),
        snippet_seen: false,
        snippet_before: 0,
        paste_baseline_bytes: 0,
        was_busy_before: false,
        history_before: 0,
        screen_before: String::new(),
        had_steer_hold_before: false,
        code: None,
        at: Instant::now(),
        started: Instant::now(),
        submitted: true,
        baseline_bytes: 0,
        proven: false,
        retried: false,
        steer_method: None,
        send_key: vec![],
        key_due: None,
    });

    let mut out = TurnOutcome::default();
    rt.detect_quiet_state(
        &session,
        &provider,
        true,
        Some(AGY_READY_FRAME_1),
        &scfg,
        &mut out,
    );
    assert_eq!(rt.state, AgentState::Active);
    assert!(!out.turn_finished);
    session.kill();
}

/// M22 AC-3: only the missing-session messages count, in any case and also wrapped.
#[test]
fn missing_session_output_is_recognised() {
    use crate::runtime::is_missing_session;
    for yes in [
        "No conversation found with session ID: 0f1e",
        "Error: Session Not Found",
        "conversation not found",
        "INVALID SESSION ID",
        "No conversation found with\nsession ID: 0f1e",
    ] {
        assert!(is_missing_session(yes), "{yes}");
    }
    for no in [
        "",
        "API Error: overloaded",
        "file not found",
        "invalid API key",
    ] {
        assert!(!is_missing_session(no), "{no}");
    }
}

#[test]
fn proven_queued_in_flight_emits_single_start_and_stop_end() {
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let provider = ScreenFake {
        state: state.clone(),
    };
    let session = idle_shell_session();
    let scfg = step_cfg(50);
    std::thread::sleep(Duration::from_millis(100));

    let mut rt = Runtime::new(Queue::default());
    rt.state = AgentState::Active;
    rt.last_inject_at = Some(Instant::now());
    rt.in_flight = Some(InFlight {
        item_id: "q-42".into(),
        kind: QueueKind::Prompt,
        source: QueueSource::User,
        message_ids: vec![],
        snippet: "hello".into(),
        snippet_seen: true,
        snippet_before: 0,
        paste_baseline_bytes: 0,
        was_busy_before: false,
        history_before: 0,
        screen_before: String::new(),
        had_steer_hold_before: false,
        code: None,
        at: Instant::now(),
        started: Instant::now(),
        submitted: true,
        baseline_bytes: 0,
        proven: true,
        retried: false,
        steer_method: None,
        send_key: vec![],
        key_due: None,
    });

    // First tick with proven in_flight emits exactly one TurnEdge::Start with FlightInfo.
    *state.lock().unwrap() = ScreenState::Busy;
    let mut out1 = TurnOutcome::default();
    rt.detect_quiet_state(
        &session,
        &provider,
        true,
        Some(AGY_BUSY_FRAME),
        &scfg,
        &mut out1,
    );
    assert!(rt.quiet_turn_open);
    assert_eq!(out1.edges.len(), 1);
    assert!(matches!(
        &out1.edges[0],
        TurnEdge::Start { flight: Some(f), .. } if f.item == "q-42" && f.source == "user" && f.mode == "idle"
    ));

    // Subsequent active tick does NOT emit a duplicate Start.
    let mut out2 = TurnOutcome::default();
    rt.detect_quiet_state(
        &session,
        &provider,
        true,
        Some(AGY_BUSY_FRAME),
        &scfg,
        &mut out2,
    );
    assert!(out2.edges.is_empty(), "no duplicate TurnEdge::Start");

    // Settling to Ready + quiet emits one TurnEdge::End ("stop") and clears quiet_turn_open.
    std::thread::sleep(Duration::from_millis(80));
    *state.lock().unwrap() = ScreenState::Ready;
    let mut out3 = TurnOutcome::default();
    rt.detect_quiet_state(
        &session,
        &provider,
        true,
        Some(AGY_READY_FRAME_1),
        &scfg,
        &mut out3,
    );
    assert_eq!(rt.state, AgentState::Idle);
    assert!(!rt.quiet_turn_open);
    assert!(matches!(
        out3.edges.as_slice(),
        [TurnEdge::End { end: "stop", .. }]
    ));
    session.kill();
}

#[test]
fn open_questions_track_multiple_ids_interrupt_failure_and_turn_edges() {
    let provider = crate::provider::ClaudeProvider::default();
    let mut rt = Runtime::new(Queue::default());
    let mut out = TurnOutcome::default();
    let no_brief = || None;

    let pre = |tool: &str, id: &str| {
        serde_json::json!({
            "ev": "PreToolUse",
            "payload": { "tool_name": tool, "tool_use_id": id, "tool_input": {} }
        })
        .to_string()
    };
    let post = |tool: &str, id: &str| {
        serde_json::json!({
            "ev": "PostToolUse",
            "payload": { "tool_name": tool, "tool_use_id": id, "tool_response": {} }
        })
        .to_string()
    };
    let fail = |tool: &str, id: &str, interrupt: bool| {
        serde_json::json!({
            "ev": "PostToolUseFailure",
            "payload": { "tool_name": tool, "tool_use_id": id, "is_interrupt": interrupt }
        })
        .to_string()
    };

    // Non-question tool does not hold.
    rt.apply_telemetry(&provider, &[pre("Bash", "b1")], &no_brief, &mut out);
    assert!(rt.open_questions.is_empty());

    // Two open questions (AskUserQuestion + ExitPlanMode) stay open until BOTH finish.
    rt.apply_telemetry(
        &provider,
        &[pre("AskUserQuestion", "q1"), pre("ExitPlanMode", "p1")],
        &no_brief,
        &mut out,
    );
    assert_eq!(rt.open_questions.entries.len(), 2);

    rt.apply_telemetry(
        &provider,
        &[post("AskUserQuestion", "q1")],
        &no_brief,
        &mut out,
    );
    assert_eq!(rt.open_questions.entries.len(), 1);
    assert_eq!(rt.open_questions.entries[0].id.as_deref(), Some("p1"));

    // PostToolUseFailure with is_interrupt: true also clears its matching id.
    rt.apply_telemetry(
        &provider,
        &[fail("ExitPlanMode", "p1", true)],
        &no_brief,
        &mut out,
    );
    assert!(rt.open_questions.is_empty());

    // A new UserPromptSubmit, Stop, or SessionStart clears any remaining open questions.
    rt.apply_telemetry(
        &provider,
        &[pre("AskUserQuestion", "q2")],
        &no_brief,
        &mut out,
    );
    assert!(!rt.open_questions.is_empty());
    rt.apply_telemetry(
        &provider,
        &[serde_json::json!({"ev":"UserPromptSubmit","payload":{"prompt":"next"}}).to_string()],
        &no_brief,
        &mut out,
    );
    assert!(rt.open_questions.is_empty());

    rt.apply_telemetry(
        &provider,
        &[pre("AskUserQuestion", "q3")],
        &no_brief,
        &mut out,
    );
    assert!(!rt.open_questions.is_empty());
    rt.apply_telemetry(
        &provider,
        &[serde_json::json!({"ev":"Stop","payload":{}}).to_string()],
        &no_brief,
        &mut out,
    );
    assert!(rt.open_questions.is_empty());
}

#[test]
fn s7_remove_agent_and_composer_sweep_clean_cancels_state() {
    use crate::cancel::{CancelPhase, PendingCancel};
    use am_core::queue::{QueueItem, FINISHED_KEEP};

    let dir = tmp_dir("s7-cleanup");
    let floor_dir = dir.join(".agentmonitor");
    std::fs::create_dir_all(&floor_dir).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "fake",
        "leadModel": "m",
        "defaultProvider": "fake",
        "defaultTempModel": "m",
    });
    std::fs::write(floor_dir.join("settings.json"), settings.to_string()).unwrap();
    let cfg = EngineConfig {
        start_sessions: false,
        poll_limits: false,
        ..EngineConfig::default()
    };
    let mut f = Floor::open(
        "f1".into(),
        dir.clone(),
        cfg,
        Arc::new(|_| {}),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::default(),
        true,
    )
    .unwrap();
    let ann = f
        .registry
        .add(
            &f.layout,
            NewAgent {
                name: "Ann".into(),
                cwd: dir,
                provider: "fake".into(),
                model: "m".into(),
                role: "worker".into(),
                goal: "work".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    f.ensure_runtime(&ann);

    f.cancels.retain_attachments(&ann, "q-old-trimmed");
    assert!(f.cancels.is_retained(&ann, "q-old-trimmed"));
    let keep_id = {
        let rt = f.rts.get_mut(&ann).unwrap();
        let k = rt
            .queue
            .add(QueueItem::prompt(QueueSource::User, "kept"))
            .unwrap();
        rt.queue.mark_delivering(&k).unwrap();
        rt.queue.mark_cancelled(&k).unwrap();
        k
    };
    f.cancels.retain_attachments(&ann, &keep_id);
    f.composer_sweep(&ann);
    assert!(!f.cancels.is_retained(&ann, "q-old-trimmed"));
    assert!(f.cancels.is_retained(&ann, &keep_id));

    {
        let rt = f.rts.get_mut(&ann).unwrap();
        for i in 0..=FINISHED_KEEP {
            let id = rt
                .queue
                .add(QueueItem::prompt(QueueSource::User, format!("f-{i}")))
                .unwrap();
            rt.queue.mark_delivering(&id).unwrap();
            rt.queue.mark_delivered(&id).unwrap();
        }
    }
    f.composer_sweep(&ann);
    assert!(!f.cancels.is_retained(&ann, &keep_id));

    f.cancels.pending.insert(
        ann.clone(),
        PendingCancel {
            sent_at: Instant::now(),
            item_id: None,
            kind: None,
            source: None,
            message_ids: vec![],
            snippet: None,
            telemetry_stop_seen: false,
            saw_interrupt_hook: false,
            phase: CancelPhase::WaitingEnd {
                second_key_due: None,
            },
        },
    );
    f.cancels.dirty_input.insert(ann.clone(), Some("x".into()));
    f.cancels.retain_attachments(&ann, "q-still-here");
    f.cancels
        .carried_on_cancel
        .insert((ann.clone(), "q-steer".into()), vec![]);
    f.registry.archive(&f.layout, &ann).unwrap();
    f.remove_agent(&ann);

    assert!(!f.cancels.is_pending(&ann));
    assert!(!f.cancels.has_dirty_input(&ann));
    assert!(!f.cancels.is_retained(&ann, "q-still-here"));
    assert!(f.cancels.carried_on_cancel.is_empty());
}
