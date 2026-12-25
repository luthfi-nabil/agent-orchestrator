//! Per-agent runtime state and the steps of one engine tick for one agent.

use crate::brief::{BriefAction, BriefPlan, BriefTracker};
use crate::floor::{now_iso, Floor};
use crate::protocol;
use crate::provider::{Provider, Telemetry, TimedTelemetry};
use crate::provider_login::LoginState;
use crate::provider_screen::{self, CursorRow, ScreenState};
use am_core::eventlog::EventKind;
use am_core::fsutil;
use am_core::queue::{Queue, QueueItem, QueueKind, QueueSource};
use am_core::registry::AgentState;
use am_term::PtySession;
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The prompt being typed into an agent: from the paste until the turn it starts has ended.
#[derive(Debug, Clone)]
pub(crate) struct InFlight {
    pub item_id: String,
    pub kind: QueueKind,
    pub source: QueueSource,
    /// Inbox messages printed by this prompt; filed in `.done` when the turn ends.
    pub message_ids: Vec<String>,
    /// First words of the prompt, used by the screen proof.
    pub snippet: String,
    /// The snippet was visible on screen just before Enter. Screen proof needs this: a CLI that
    /// collapses a paste to a placeholder never shows it, so its repaint proves nothing (R1).
    pub snippet_seen: bool,
    /// Times the snippet was in the whole terminal text (history included) before the paste.
    pub snippet_before: usize,
    /// PTY output counter captured at `inject_begin`, never overwritten on retry (M14.1).
    pub paste_baseline_bytes: u64,
    /// True when the CLI was already busy or the item is a `join` Steer before paste.
    pub was_busy_before: bool,
    /// Times the snippet appeared in transcript history above the input box before paste.
    pub history_before: usize,
    /// Visible screen text snapshot before paste.
    #[allow(dead_code)]
    pub screen_before: String,
    /// True when a steer-hold marker was already on screen before paste.
    pub had_steer_hold_before: bool,
    /// One-time code the agent may write to `.ack` as proof.
    pub code: Option<String>,
    /// Last paste, Enter or retry.
    pub at: Instant,
    pub started: Instant,
    /// Enter has been sent.
    pub submitted: bool,
    /// PTY output counter when Enter was sent.
    pub baseline_bytes: u64,
    /// Proof of submit seen; the item is `Delivered` and the turn is running.
    pub proven: bool,
    pub retried: bool,
    /// Set for a Steer: `idle`, `join` or `interrupt` (the `steer` event reports it).
    pub steer_method: Option<&'static str>,
    /// Bytes typed a second after Enter on a `join` (Antigravity: Alt+M).
    pub send_key: Vec<u8>,
    pub key_due: Option<Instant>,
}

/// A previous `InFlight` turn whose messages were carried forward when a `Join` Steer took over.
#[derive(Debug, Clone)]
pub(crate) struct CarriedTurn {
    pub item_id: String,
    pub source: QueueSource,
    pub message_ids: Vec<String>,
}

pub(crate) struct Runtime {
    pub session: Option<Arc<PtySession>>,
    pub started_at: Instant,
    pub state: AgentState,
    pub ready: bool,
    pub telemetry_seen: bool,
    /// The last exit said the session was missing and was not auto-recovered (M22.2).
    pub session_missing: bool,
    /// Session id of a fresh (`startup` or `clear`) session: saved only once the conversation
    /// has activity, because the CLI cannot resume a session without a transcript (M22).
    pub pending_session_id: Option<String>,
    /// The session id the running process was started to resume, until the CLI reports a
    /// session (M22: a missing session is recovered with one fresh start).
    pub resumed_session: Option<String>,
    pub tele_offset: u64,
    pub last_tool: Option<String>,
    pub tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub context_pct: Option<f64>,
    pub model_seen: Option<String>,
    /// The model the CLI really runs, as the CLI names it, and where that came from.
    pub model_detected: Option<String>,
    pub model_source: crate::model_detect::ModelSource,
    /// When the screen or the CLI log was last read for the model.
    pub model_checked: Option<Instant>,
    /// The detected model a `model-mismatch` event was already written for.
    pub model_mismatch_logged: Option<String>,
    /// Bytes of the Antigravity CLI log that belong to an earlier process.
    pub model_log_from: u64,
    pub last_active: Option<String>,
    pub queue: Queue,
    pub(crate) bot_outcomes: Vec<(String, crate::BotOutcome)>,
    pub in_flight: Option<InFlight>,
    pub dirty: Arc<AtomicBool>,
    pub exit_logged: bool,
    pub last_inject_at: Option<Instant>,
    /// When telemetry last arrived (or the session started); drives interrupt recovery (M3).
    pub last_tele_at: Instant,
    pub start_error: Option<String>,
    /// Start brief passed at launch, waiting for proof.
    pub brief: Option<BriefTracker>,
    pub brief_plan: Option<BriefPlan>,
    pub brief_unconfirmed: bool,
    /// Skip-permissions value the running process was started with (F21.5c).
    pub launched_skip: Option<bool>,
    /// The orchestrator was told about this unconfirmed brief already (M2-R3).
    pub brief_reported: bool,
    /// Startup dialogs (trust, new directory, bypass warning) answered on screen.
    pub startup: StartupDialogs,
    /// Login check running before the first start.
    pub login_checking: bool,
    /// "Not logged in" reason; the agent was not started.
    pub not_logged_in: Option<String>,
    /// The start brief was proven (hook, screen or acknowledgement).
    pub brief_confirmed: bool,
    /// A clear waiting for the agent to save its summary (memory.md, handoff.md) first.
    pub clear_flow: Option<ClearFlow>,
    /// The reset is confirmed; waiting for the new start brief to be delivered (stage `Brief`).
    /// 0 = none, 1 = reset confirmed (stage `Brief` not sent yet), 2 = `Brief` sent.
    pub clear_brief_wait: u8,
    /// Messages printed by a turn that a forced prompt joined: filed when the turn ends.
    pub carried_turns: Vec<CarriedTurn>,
    /// Esc was sent to make room for a forced prompt (CLIs that cannot take input mid-turn).
    pub interrupt_sent: Option<Instant>,
    /// Last visible `session.text()` when idle (M14.1 idle repaint suppression).
    pub last_idle_screen: String,
    /// Last `provider_screen::transcript_tail` when idle (M14.1 idle repaint & breaker dedup).
    pub last_idle_tail: String,
    /// True if `ScreenState::Busy` or a proven `in_flight` prompt ran during the active stretch.
    pub turn_saw_busy: bool,
    /// True once `TurnEdge::Start` has been emitted for the current non-hook turn and not yet
    /// closed by `TurnEdge::End`.
    pub quiet_turn_open: bool,
    /// Interactive question/plan tools (`AskUserQuestion`, `ExitPlanMode`) waiting for the user.
    pub open_questions: OpenQuestions,
    /// How many turns started on this process (a prompt hook, or a busy screen). The meeting
    /// assistant reads it to see that a turn followed a failed delivery.
    pub turn_starts: u32,
    /// Background tasks / session crons state from the last Claude `Stop` hook (M23c-B02).
    pub bg_work: am_core::sleep::BgWorkState,
    /// Open queue items that were already waiting when this session started (a restart): none is
    /// typed while the new terminal still shows nothing, as a dialog may be about to be painted.
    pub restored_open: std::collections::HashSet<String>,
    /// Since when such an item is held because the terminal is still blank.
    pub blank_held: Option<Instant>,
}

fn is_question_tool(name: &str) -> bool {
    matches!(name, "AskUserQuestion" | "ExitPlanMode")
}

#[derive(Debug, Clone)]
pub(crate) struct OpenQuestion {
    pub id: Option<String>,
    pub tool: String,
    pub opened_at: Instant,
    /// True once the question dialog screen marker has been observed while this call is open.
    pub saw_on_screen: bool,
}

/// Interactive question/plan-approval tool calls waiting for the user's answer (AMN-82).
#[derive(Debug, Default)]
pub(crate) struct OpenQuestions {
    pub entries: Vec<OpenQuestion>,
    /// Consecutive quiet ticks showing positive return to Claude's normal input prompt (M23aR-1).
    pub clear_quiet_ticks: u8,
}

impl OpenQuestions {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.clear_quiet_ticks = 0;
    }

    pub(crate) fn on_pre_tool(&mut self, call_id: Option<&str>, tool: &str) {
        if !is_question_tool(tool) {
            return;
        }
        if let Some(cid) = call_id {
            if self.entries.iter().any(|q| q.id.as_deref() == Some(cid)) {
                return;
            }
        }
        self.clear_quiet_ticks = 0;
        self.entries.push(OpenQuestion {
            id: call_id.map(str::to_owned),
            tool: tool.to_owned(),
            opened_at: Instant::now(),
            saw_on_screen: false,
        });
    }

    pub(crate) fn on_tool_done(&mut self, call_id: Option<&str>, tool: &str) {
        let removed = if let Some(cid) = call_id {
            if let Some(pos) = self
                .entries
                .iter()
                .position(|q| q.id.as_deref() == Some(cid))
            {
                self.entries.remove(pos);
                true
            } else if let Some(pos) = self
                .entries
                .iter()
                .position(|q| q.id.is_none() && q.tool == tool)
            {
                self.entries.remove(pos);
                true
            } else {
                false
            }
        } else if let Some(pos) = self.entries.iter().position(|q| q.tool == tool) {
            self.entries.remove(pos);
            true
        } else {
            false
        };
        // Give any remaining open question a fresh window to draw on screen before Esc-absence
        // detection can fire during a transition between two dialogs.
        if removed {
            self.clear_quiet_ticks = 0;
            let now = Instant::now();
            for q in &mut self.entries {
                q.saw_on_screen = false;
                q.opened_at = now;
            }
        }
    }
}

const STARTUP_WINDOW: Duration = Duration::from_secs(180);
const STARTUP_MAX_ANSWERS: u8 = 8;
/// A dialog needs this long to redraw after an answer, so the old screen is not answered twice.
const STARTUP_GAP: Duration = Duration::from_millis(1500);
/// Down and Enter go in two writes: the CLI ignores them in one chunk (spike 2026-11-19).
const KEY_ENTER: &[u8] = &[13];
const KEY_DOWN: &[u8] = &[0x1b, b'[', b'B'];
const STARTUP_ENTER_DELAY: Duration = Duration::from_millis(350);
/// Downs sent for one dialog before the answer gives up (the cursor never reached the accept row).
const STARTUP_MAX_DOWNS: u8 = 3;

/// What one tick of [`StartupDialogs::step`] decided.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct StartupStep {
    /// Bytes to type now.
    pub bytes: Option<&'static [u8]>,
    /// A dialog was recognised this tick (its `kind`, for the event log).
    pub answered: Option<&'static str>,
    /// The answer was given up: why (for the event log). Nothing more is typed for dialogs.
    pub gave_up: Option<&'static str>,
}

/// A Down was sent; the screen is read again when `due` passes.
#[derive(Debug, Clone, Copy)]
struct PendingKey {
    due: Instant,
    downs: u8,
    kind: &'static str,
}

/// The answers to the dialogs a CLI shows before its first prompt, so the start brief is never
/// typed into a dialog and lost (F15.6 fallback). Enter is typed only when the bottom rows show
/// the cursor on the accept row, so "No, exit" is never confirmed. Once the agent is ready
/// (first ready screen, `SessionStart` telemetry or a confirmed brief) nothing is answered any
/// more: a later screen that shows the same words is a chat, not a dialog.
#[derive(Debug, Default)]
pub(crate) struct StartupDialogs {
    pub answers: u8,
    pending: Option<PendingKey>,
    last: Option<Instant>,
    /// The agent is ready or the answer was given up: the screen is not read for dialogs.
    finished: bool,
}

impl StartupDialogs {
    pub(crate) fn is_waiting(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// The agent is ready (or the dialogs are done): stop answering.
    pub(crate) fn finish(&mut self) {
        self.finished = true;
        self.pending = None;
    }

    /// True while the screen is worth reading for a dialog.
    pub(crate) fn wants_screen(&self, since_start: Duration) -> bool {
        !self.finished && self.answers < STARTUP_MAX_ANSWERS && since_start < STARTUP_WINDOW
    }

    pub(crate) fn step(
        &mut self,
        now: Instant,
        since_start: Duration,
        provider: &str,
        screen: &str,
    ) -> StartupStep {
        if !self.wants_screen(since_start) {
            self.pending = None;
            return StartupStep::default();
        }
        if let Some(p) = self.pending {
            if now < p.due {
                return StartupStep::default();
            }
            return self.after_down(now, p, provider, screen);
        }
        if self
            .last
            .is_some_and(|t| now.duration_since(t) < STARTUP_GAP)
        {
            return StartupStep::default();
        }
        let Some(a) = provider_screen::startup_prompt(provider, screen) else {
            if provider_screen::classify(provider, screen) == ScreenState::Ready {
                self.finish();
            }
            return StartupStep::default();
        };
        match provider_screen::startup_cursor(screen) {
            // Already on "yes": Enter alone.
            CursorRow::Accept => {
                self.answers += 1;
                self.last = Some(now);
                StartupStep {
                    bytes: Some(KEY_ENTER),
                    answered: Some(a.kind),
                    gave_up: None,
                }
            }
            // On "No, exit": Down first, the screen is read again before the Enter.
            CursorRow::Other => {
                self.answers += 1;
                self.last = Some(now);
                self.pending = Some(PendingKey {
                    due: now + STARTUP_ENTER_DELAY,
                    downs: 1,
                    kind: a.kind,
                });
                StartupStep {
                    bytes: Some(KEY_DOWN),
                    answered: Some(a.kind),
                    gave_up: None,
                }
            }
            // Still being drawn: nothing is typed, the next tick reads it again.
            CursorRow::Unknown => StartupStep::default(),
        }
    }

    /// The screen after a Down: Enter on the accept row, else Down again, else give up.
    fn after_down(
        &mut self,
        now: Instant,
        p: PendingKey,
        provider: &str,
        screen: &str,
    ) -> StartupStep {
        self.pending = None;
        self.last = Some(now);
        if provider_screen::startup_prompt(provider, screen).is_none() {
            // The dialog is gone (the Down was enough or it was answered by other means).
            if provider_screen::classify(provider, screen) == ScreenState::Ready {
                self.finish();
            }
            return StartupStep::default();
        }
        if provider_screen::startup_cursor(screen) == CursorRow::Accept {
            return StartupStep {
                bytes: Some(KEY_ENTER),
                answered: None,
                gave_up: None,
            };
        }
        if p.downs >= STARTUP_MAX_DOWNS {
            self.finish();
            return StartupStep {
                bytes: None,
                answered: None,
                gave_up: Some(
                    "the cursor did not reach the accept row after 3 Down keys; no Enter was sent",
                ),
            };
        }
        self.pending = Some(PendingKey {
            due: now + STARTUP_ENTER_DELAY,
            downs: p.downs + 1,
            kind: p.kind,
        });
        StartupStep {
            bytes: Some(KEY_DOWN),
            answered: None,
            gave_up: None,
        }
    }
}

/// Step 1 of a clear (plan 3.5): the summary prompt is queued; the reset follows when its turn
/// has ended, or after the timeout.
pub(crate) struct ClearFlow {
    /// Queue item holding the summary prompt.
    pub item_id: String,
    /// `handoff.md` must be newer than this, else the app stamps a section itself.
    pub since: std::time::SystemTime,
    /// Set when the summary prompt is delivered (M4-R1): the timeout runs from then, not from the
    /// request, so a busy agent still gets its turn to write.
    pub started: Option<Instant>,
}

/// A start waiting for the login check (it runs off the engine thread).
pub(crate) struct LoginPending {
    pub id: String,
    pub provider: String,
    pub boot: Option<String>,
    pub rx: Receiver<LoginState>,
}

impl Runtime {
    pub(crate) fn new(queue: Queue) -> Self {
        Self {
            session: None,
            started_at: Instant::now(),
            state: AgentState::Idle,
            ready: false,
            telemetry_seen: false,
            session_missing: false,
            pending_session_id: None,
            resumed_session: None,
            tele_offset: 0,
            last_tool: None,
            tokens: None,
            cost_usd: None,
            context_pct: None,
            model_seen: None,
            model_detected: None,
            model_source: crate::model_detect::ModelSource::Unknown,
            model_checked: None,
            model_mismatch_logged: None,
            model_log_from: 0,
            last_active: None,
            queue,
            bot_outcomes: vec![],
            in_flight: None,
            dirty: Arc::new(AtomicBool::new(false)),
            exit_logged: false,
            last_inject_at: None,
            last_tele_at: Instant::now(),
            start_error: None,
            brief: None,
            brief_plan: None,
            brief_unconfirmed: false,
            launched_skip: None,
            brief_reported: false,
            startup: StartupDialogs::default(),
            login_checking: false,
            not_logged_in: None,
            brief_confirmed: false,
            clear_flow: None,
            clear_brief_wait: 0,
            carried_turns: vec![],
            interrupt_sent: None,
            last_idle_screen: String::new(),
            last_idle_tail: String::new(),
            turn_saw_busy: false,
            quiet_turn_open: false,
            open_questions: OpenQuestions::default(),
            turn_starts: 0,
            bg_work: am_core::sleep::BgWorkState::None,
            restored_open: Default::default(),
            blank_held: None,
        }
    }

    pub(crate) fn alive(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.is_exited())
    }

    pub(crate) fn question_waiting(&self, provider: &dyn Provider, screen: Option<&str>) -> bool {
        if !self.open_questions.is_empty() {
            return true;
        }
        match screen {
            Some(s) => provider.at_question_dialog(s),
            None => self
                .session
                .as_ref()
                .is_some_and(|s| !s.is_exited() && provider.at_question_dialog(&s.text())),
        }
    }
}

/// The queue item whose turn is running, as the activity log records it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FlightInfo {
    pub item: String,
    pub source: &'static str,
    pub kind: &'static str,
    /// `now` for a Steer, `idle` otherwise.
    pub mode: &'static str,
}

impl InFlight {
    pub(crate) fn info(&self) -> FlightInfo {
        FlightInfo {
            item: self.item_id.clone(),
            source: crate::queue::source_name(self.source),
            kind: crate::queue::kind_name(self.kind),
            mode: if self.steer_method.is_some() {
                "now"
            } else {
                "idle"
            },
        }
    }
}

/// One parsed telemetry line of a tick with the queue item in flight when it was read.
#[derive(Debug, Clone)]
pub(crate) struct TeleRec {
    pub timed: TimedTelemetry,
    pub flight: Option<FlightInfo>,
}

/// A turn edge the state machine saw without a hook (screen providers, the fallback stretch, an
/// interrupted turn, an exit). Hook providers get their edges from the telemetry itself.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TurnEdge {
    Start {
        at: String,
        flight: Option<FlightInfo>,
    },
    /// `stop`, `interrupted` or `exit`.
    End { at: String, end: &'static str },
}

/// What the steps of one agent's update decided. The effects (logs, messages, files) run after
/// the borrows of the runtime end, in [`Floor::finish_turn_effects`].
#[derive(Default)]
pub(crate) struct TurnOutcome {
    pub done_ids: Vec<String>,
    pub log_exit: Option<Option<i32>>,
    pub session_file: Option<String>,
    /// Delete the saved session id (before `session_file` is written).
    pub session_forget: bool,
    /// The CLI could not resume this session: forget it and start fresh.
    pub resume_fallback: Option<String>,
    pub submit_logs: Vec<Value>,
    pub brief_events: Vec<Value>,
    pub brief_report: bool,
    pub qchanged: bool,
    pub tool_calls: Vec<(String, String)>,
    pub tool_errors: u32,
    pub call_usages: Vec<am_core::budget::CallUsage>,
    pub status_limits: Vec<am_core::limits::LimitWindowRecord>,
    pub turn_finished: bool,
    /// True when the finished turn represents real work (not an idle screen repaint, M14.1).
    pub turn_substantive: bool,
    pub context_cleared: bool,
    /// The tick's parsed telemetry, for the activity log (milestone 12).
    pub tele: Vec<TeleRec>,
    /// Turn edges without hooks, for the activity log.
    pub edges: Vec<TurnEdge>,
    /// State came from the screen this tick (a CLI without hooks, or hooks silent).
    pub quiet_mode: bool,
    /// Second unrequested interrupted turn marked `Failed` (M23a L1, AMN-67): `(item_id, reason, paused)`.
    pub interrupt_failed: Option<(String, String, bool)>,
    /// Telemetry `Stop` arrived while a user CancelTurn is pending (M23a-B04).
    pub cancel_stop_seen: bool,
    /// Telemetry `PostToolUseFailure` with `is_interrupt: true` arrived while cancelling (M23a-B04).
    pub cancel_interrupt_hook: bool,
}

/// The timing settings the steps read.
#[derive(Clone, Copy)]
pub(crate) struct StepCfg {
    pub quiet: Duration,
    pub screen_quiet: Duration,
    pub fallback: Duration,
    pub submit_timeout: Duration,
    pub interrupt_idle: Duration,
    pub typing_guard: Duration,
    pub pause_on_failure: bool,
}

/// What a CLI prints when the session it should resume does not exist.
const MISSING_SESSION: [&str; 4] = [
    "no conversation found with session id",
    "session not found",
    "conversation not found",
    "invalid session id",
];

/// True when the terminal text says the session to resume does not exist. Case and white space
/// are ignored, so a message wrapped by the terminal is found too.
pub(crate) fn is_missing_session(text: &str) -> bool {
    let squash = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let text = squash(text);
    MISSING_SESSION.iter().any(|m| text.contains(&squash(m)))
}

impl Floor {
    /// One engine tick for one agent: read telemetry, derive state, prove submits, finish turns.
    /// The steps are methods of [`Runtime`] below; nothing here knows a rule.
    pub(crate) fn update_runtime(&mut self, id: &str) {
        if self.teardowns.is_tearing_down(id) {
            return;
        }
        let Some(rec) = self.registry.get(id).cloned() else {
            return;
        };
        if rec.archived {
            return;
        }
        let provider = self.provider_for(&rec.provider);
        let ack_path = self.layout.agent(id).ack();
        let model_log = crate::model_detect::agy_log_path(self.layout.agent(id).dir());
        let cfg = StepCfg {
            quiet: self.cfg.quiet,
            screen_quiet: self.cfg.screen_quiet,
            fallback: self.cfg.telemetry_fallback,
            submit_timeout: self.cfg.submit_timeout,
            interrupt_idle: self.cfg.interrupt_idle,
            typing_guard: self.cfg.typing_guard,
            pause_on_failure: !self.cfg.queue_continue_on_failure,
        };
        let lines = self.read_telemetry(id, &*provider);
        let cancelling = self.cancels.is_pending(id);
        let mut out = TurnOutcome::default();
        {
            let wf_for_agent = self
                .registry
                .get(id)
                .and_then(|r| self.workflow_path_for_agent(r));
            // Text of the brief that follows a confirmed `/clear`; built only when needed.
            let layout = &self.layout;
            let registry = &self.registry;
            let clear_brief = || {
                registry
                    .agents
                    .iter()
                    .find(|a| a.id == id)
                    .map(|r| protocol::start_prompt(layout, r, wf_for_agent.as_deref()))
            };
            let Some(rt) = self.rts.get_mut(id) else {
                return;
            };
            let Some(session) = rt.session.clone() else {
                return;
            };
            if session.is_exited() {
                // The last hook lines of a process that ended between two ticks.
                rt.apply_telemetry_with(&*provider, &lines, &clear_brief, cancelling, &mut out);
                rt.handle_exit(&session, &mut out);
            } else {
                rt.send_enter(&session);
                rt.send_pending_key(&session);
                rt.apply_telemetry_with(&*provider, &lines, &clear_brief, cancelling, &mut out);
                let quiet_mode = !provider.uses_telemetry()
                    || (!rt.telemetry_seen && rt.started_at.elapsed() > cfg.fallback);
                out.quiet_mode = quiet_mode;
                rt.check_submit_proof(&session, &*provider, &ack_path, quiet_mode, &mut out);
                rt.retry_or_fail_submit(&session, &cfg, &mut out);
                rt.answer_startup_dialogs(&session, &rec.provider, &mut out);
                rt.detect_model(&session, &rec.provider, &model_log);
                let caps = provider.capabilities();
                let screen_text = if cancelling
                    || rt.brief.is_some()
                    || !rt.open_questions.is_empty()
                    || (quiet_mode && caps.screen_detection)
                {
                    Some(session.text())
                } else {
                    None
                };
                rt.track_brief(&rec.provider, screen_text.as_deref(), &ack_path, &mut out);
                if !cancelling {
                    if !quiet_mode && !rt.open_questions.is_empty() {
                        rt.reconcile_open_questions(
                            &session,
                            &*provider,
                            screen_text.as_deref().unwrap_or(""),
                            &cfg,
                        );
                    }
                    if quiet_mode {
                        rt.detect_quiet_state(
                            &session,
                            &*provider,
                            caps.screen_detection,
                            screen_text.as_deref(),
                            &cfg,
                            &mut out,
                        );
                    }
                    rt.recover_interrupted(
                        &session,
                        &*provider,
                        quiet_mode,
                        screen_text.as_deref(),
                        &cfg,
                        &mut out,
                    );
                }
            }
        }
        self.cancels_note_signals(id, out.cancel_stop_seen, out.cancel_interrupt_hook);
        self.finish_turn_effects(id, &rec, out);
        self.check_model_mismatch(id, &rec);
    }

    /// New complete lines of the agent's telemetry file (hooks and status line).
    fn read_telemetry(&mut self, id: &str, provider: &dyn Provider) -> Vec<String> {
        let tele_path = self.layout.agent(id).telemetry_events();
        let mut lines: Vec<String> = vec![];
        if let Some(rt) = self.rts.get_mut(id) {
            if rt.session.is_some() && provider.uses_telemetry() {
                lines = read_new_lines(&tele_path, &mut rt.tele_offset);
                if !lines.is_empty() {
                    rt.last_tele_at = Instant::now();
                }
            }
        }
        lines
    }

    /// The effects of the steps: save the queue, write the log, tell the orchestrator, file the
    /// messages a finished turn printed.
    fn finish_turn_effects(&mut self, id: &str, rec: &am_core::AgentRecord, out: TurnOutcome) {
        self.apply_guard_turn_outcome(id, rec, &out);
        self.sleep_observe_outcome(id, &out);
        self.activity_observe(id, &out);
        if out.qchanged {
            self.qdirty.insert(id.to_owned());
        }
        let mut brief_report = out.brief_report;
        for mut data in out.submit_logs {
            if let Some(o) = data.as_object_mut() {
                o.insert("provider".into(), json!(rec.provider));
            }
            if let Some(m) = data["steer"].as_str().map(str::to_owned) {
                let ev = json!({ "source": data["source"], "method": m, "outcome": data["outcome"],
                    "proof": data["proof"], "ms": data["ms"], "item": data["item"] });
                self.log(EventKind::Steer, Some(id), ev);
            }
            let failed = data["outcome"] == "failed";
            if failed && data["kind"] == "brief" {
                brief_report = true;
            }
            if failed {
                if let Some(reason) = data["reason"].as_str() {
                    self.fault(
                        "queue.delivery_failed",
                        Some(id),
                        format!("{}: {reason}", rec.name),
                    );
                    self.log(
                        EventKind::QueueFail,
                        Some(id),
                        json!({ "item": data["item"], "reason": reason, "delivery": "idle" }),
                    );
                    if data["paused"].as_bool() == Some(true) {
                        self.log(
                            EventKind::Pause,
                            Some(id),
                            json!({ "reason": "delivery-failed", "detail": reason }),
                        );
                    }
                }
            }
            self.log(EventKind::Submit, Some(id), data);
        }
        for ev in out.brief_events {
            if ev["event"] == "resume-full" {
                self.log(
                    EventKind::Wake,
                    Some(id),
                    json!({ "dialog": "resume-full", "provider": rec.provider }),
                );
                continue;
            }
            if ev["event"] == "trust-accepted" {
                self.log(
                    EventKind::TrustAccepted,
                    Some(id),
                    json!({ "via": "screen", "provider": rec.provider, "prompt": ev["prompt"] }),
                );
            }
            self.log(EventKind::Brief, Some(id), ev);
        }
        let already = self.rts.get(id).is_some_and(|r| r.brief_reported);
        if brief_report && !already && id != am_core::layout::LEAD_ID {
            if let Some(rt) = self.rts.get_mut(id) {
                rt.brief_reported = true;
            }
            self.send_app_message(
                am_core::layout::LEAD_ID,
                &format!("Agent {} has an unconfirmed brief", rec.name),
                &format!(
                    "Agent `{id}` ({}) did not confirm that it received its start brief (no hook, screen or acknowledgement proof after a retry). It is not ready. Restart it from the UI or check its terminal.",
                    rec.provider
                ),
            );
        }
        if let Some((item_id, reason, paused)) = out.interrupt_failed {
            self.fault(
                "queue.delivery_failed",
                Some(id),
                format!("{}: {reason}", rec.name),
            );
            self.log(
                EventKind::QueueFail,
                Some(id),
                json!({ "item": item_id, "reason": reason, "delivery": "idle" }),
            );
            if paused {
                self.log(
                    EventKind::Pause,
                    Some(id),
                    json!({ "reason": "delivery-failed", "detail": reason }),
                );
            }
        }
        if let Some(code) = out.log_exit {
            self.log(EventKind::Exit, Some(id), json!({ "code": code }));
        }
        if out.session_forget {
            self.forget_session(id);
        }
        if let Some(sid) = out.session_file {
            {
                let res = fsutil::atomic_write(&self.session_id_file(id), sid.as_bytes());
                self.note_err("session.file", None, "save the session id", res)
            };
        }
        if !out.done_ids.is_empty() {
            self.file_done(id, &out.done_ids);
        }
        if let Some(stale) = out.resume_fallback {
            self.start_fresh_after_failed_resume(id, &stale);
        }
    }
}

impl Runtime {
    /// The process ended: log it once, the agent is idle.
    fn handle_exit(&mut self, session: &PtySession, out: &mut TurnOutcome) {
        if !self.exit_logged {
            self.exit_logged = true;
            let missing = is_missing_session(&session.full_text());
            match self.resumed_session.take() {
                Some(stale) if !self.telemetry_seen && missing => {
                    out.resume_fallback = Some(stale);
                }
                // Not recovered by the engine: the user decides (M22.2).
                _ if missing => self.session_missing = true,
                _ => {}
            }
            out.log_exit = Some(session.exit_code());
            out.edges.push(TurnEdge::End {
                at: now_iso(),
                end: "exit",
            });
        }
        self.state = AgentState::Idle;
        self.quiet_turn_open = false;
        self.open_questions.clear();
    }

    /// Step 2 of an injection (M4): Enter once the TUI has taken the paste in.
    fn send_enter(&mut self, session: &PtySession) {
        if !(session.inject_pending() && session.inject_enter_ready()) {
            return;
        }
        // Before Enter: is the pasted text on screen at all? (screen proof, R1)
        let seen = self.in_flight.as_ref().is_some_and(|f| {
            crate::submit_proof::snippet_count(&session.full_text(), &f.snippet) > f.snippet_before
        });
        // harmless: a dead terminal is found by the session exit check
        let _ = session.inject_finish();
        if let Some(f) = self.in_flight.as_mut() {
            f.snippet_seen = seen;
        }
        self.last_inject_at = Some(Instant::now());
        if let Some(f) = self.in_flight.as_mut() {
            f.at = Instant::now();
            f.submitted = true;
            f.baseline_bytes = session.output_bytes();
            if !f.send_key.is_empty() {
                f.key_due = Some(Instant::now() + Duration::from_secs(1));
            }
        }
    }

    /// The send key of a joined Steer, one second after Enter (spike M6: Alt+M on Antigravity).
    fn send_pending_key(&mut self, session: &PtySession) {
        let Some(f) = self.in_flight.as_mut() else {
            return;
        };
        if f.key_due.is_some_and(|t| Instant::now() >= t) {
            f.key_due = None;
            // harmless: a dead terminal is found by the session exit check
            let _ = session.write_raw(&f.send_key);
        }
    }

    /// Apply the new telemetry lines to the state, the figures and the in-flight prompt.
    /// `clear_brief` builds the start brief that goes in after a confirmed `/clear`.
    #[cfg(test)]
    pub(crate) fn apply_telemetry(
        &mut self,
        provider: &dyn Provider,
        lines: &[String],
        clear_brief: &dyn Fn() -> Option<String>,
        out: &mut TurnOutcome,
    ) {
        self.apply_telemetry_with(provider, lines, clear_brief, false, out);
    }

    fn apply_telemetry_with(
        &mut self,
        provider: &dyn Provider,
        lines: &[String],
        clear_brief: &dyn Fn() -> Option<String>,
        cancelling: bool,
        out: &mut TurnOutcome,
    ) {
        for l in lines {
            let Some(timed) = provider.parse_telemetry_timed(l) else {
                continue;
            };
            if !(cancelling && matches!(timed.item, Some(Telemetry::Stop { .. }))) {
                out.tele.push(TeleRec {
                    timed: timed.clone(),
                    flight: self.in_flight.as_ref().map(InFlight::info),
                });
            }
            if cancelling && timed.extra.interrupt {
                out.cancel_interrupt_hook = true;
            }
            let Some(t) = timed.item else {
                if timed.extra.interrupt {
                    if let Some(tool) = timed.extra.tool.as_deref() {
                        self.open_questions
                            .on_tool_done(timed.extra.call_id.as_deref(), tool);
                    }
                }
                continue;
            };
            self.telemetry_seen = true;
            match t {
                Telemetry::Session {
                    source,
                    model,
                    session_id,
                } => {
                    self.open_questions.clear();
                    self.ready = true;
                    if matches!(source.as_str(), "startup" | "resume" | "clear") {
                        self.bg_work = am_core::sleep::BgWorkState::None;
                    }
                    // The agent is up: a dialog is not on screen any more.
                    self.startup.finish();
                    if let Some(m) = &model {
                        self.note_model(m.clone(), crate::model_detect::ModelSource::Telemetry);
                    }
                    if model.is_some() {
                        self.model_seen = model;
                    }
                    self.resumed_session = None;
                    if source == "clear" {
                        // The old conversation is gone, also if the new one never gets a turn.
                        self.pending_session_id = None;
                        out.session_file = None;
                        out.session_forget = true;
                    }
                    if let Some(s) = session_id {
                        if matches!(source.as_str(), "startup" | "clear") {
                            self.pending_session_id = Some(s);
                        } else {
                            self.pending_session_id = None;
                            out.session_file = Some(s);
                        }
                    }
                    if self.state != AgentState::Active {
                        self.state = AgentState::Idle;
                    }
                    if source == "clear" {
                        out.context_cleared = true;
                    }
                    if source == "clear"
                        && self
                            .in_flight
                            .as_ref()
                            .is_some_and(|f| f.kind == QueueKind::Clear)
                    {
                        self.tokens = None;
                        self.cost_usd = None;
                        self.context_pct = None;
                        self.last_tool = None;
                        if let Some(log) = self.prove("hook") {
                            out.submit_logs.push(log);
                        }
                        // The clear has no turn: the new start brief goes in front.
                        self.in_flight = None;
                        if let Some(text) = clear_brief() {
                            self.queue.add_forced(QueueItem::brief(text, None), true);
                        }
                        self.clear_brief_wait = 1;
                        out.qchanged = true;
                    }
                }
                Telemetry::Prompt { text } => {
                    self.open_questions.clear();
                    self.bg_work = am_core::sleep::BgWorkState::Unknown;
                    self.keep_session_id(out);
                    self.turn_starts += 1;
                    self.state = AgentState::Active;
                    self.quiet_turn_open = false;
                    self.last_active = Some(now_iso());
                    if let (Some(b), Some(t)) = (self.brief.as_mut(), text.as_deref()) {
                        if b.observe_hook_prompt(t) {
                            out.qchanged = true;
                        }
                    }
                    if self
                        .in_flight
                        .as_ref()
                        .is_some_and(|f| !f.proven && f.kind != QueueKind::Clear)
                    {
                        if let Some(log) = self.prove("hook") {
                            out.submit_logs.push(log);
                        }
                        out.qchanged = true;
                    }
                }
                Telemetry::Tool { name, input } => {
                    self.open_questions
                        .on_pre_tool(timed.extra.call_id.as_deref(), &name);
                    self.bg_work = am_core::sleep::BgWorkState::Unknown;
                    self.keep_session_id(out);
                    if self.state != AgentState::Active {
                        self.turn_starts += 1;
                    }
                    self.last_tool = Some(name.clone());
                    self.state = AgentState::Active;
                    out.tool_calls.push((name, input));
                }
                Telemetry::ToolDone { name, error } => {
                    self.open_questions
                        .on_tool_done(timed.extra.call_id.as_deref(), &name);
                    if error {
                        out.tool_errors += 1;
                    }
                }
                Telemetry::Stop { bg_work } if cancelling => {
                    self.open_questions.clear();
                    self.bg_work = bg_work;
                    self.keep_session_id(out);
                    out.cancel_stop_seen = true;
                }
                Telemetry::Stop { bg_work } => {
                    self.open_questions.clear();
                    self.bg_work = bg_work;
                    self.keep_session_id(out);
                    if self.state != AgentState::Active {
                        self.turn_starts += 1;
                    }
                    self.state = AgentState::Idle;
                    self.quiet_turn_open = false;
                    self.last_active = Some(now_iso());
                    out.done_ids.extend(self.finish_turn());
                    out.turn_finished = true;
                    out.turn_substantive = true;
                    out.qchanged = true;
                }
                Telemetry::Status {
                    tokens,
                    cost_usd,
                    context_pct,
                    model,
                    model_name,
                    current_usage,
                    rate_limits,
                } => {
                    self.tokens = tokens.or(self.tokens);
                    self.cost_usd = cost_usd.or(self.cost_usd);
                    self.context_pct = context_pct;
                    if let Some(m) = model_name.as_ref().or(model.as_ref()) {
                        self.note_model(m.clone(), crate::model_detect::ModelSource::Telemetry);
                    }
                    if model.is_some() {
                        self.model_seen = model;
                    }
                    if let Some(cu) = current_usage {
                        out.call_usages.push(cu);
                    }
                    if !rate_limits.is_empty() {
                        out.status_limits = rate_limits;
                    }
                    self.ready = true;
                }
            }
        }
    }

    /// The conversation has activity, so its transcript exists: the session id can be saved.
    fn keep_session_id(&mut self, out: &mut TurnOutcome) {
        if let Some(s) = self.pending_session_id.take() {
            out.session_file = Some(s);
        }
    }

    /// Proof of submit by other means than the hook (plan 3.6): the acknowledgement file, and
    /// for CLIs without hooks the screen.
    fn check_submit_proof(
        &mut self,
        session: &PtySession,
        provider: &dyn Provider,
        ack_path: &std::path::Path,
        quiet_mode: bool,
        out: &mut TurnOutcome,
    ) {
        let Some(f) = self.in_flight.as_ref() else {
            return;
        };
        if !(f.submitted && !f.proven && f.kind != QueueKind::Clear) {
            return;
        }
        let mut proof: Option<&'static str> = None;
        if let Some(code) = &f.code {
            if std::fs::read_to_string(ack_path).is_ok_and(|t| t.contains(code.as_str())) {
                proof = Some("ack");
            }
        }
        if proof.is_none() && quiet_mode {
            let caps = provider.capabilities();
            let screen_state = if caps.screen_detection {
                provider.screen_state(&session.text())
            } else {
                ScreenState::Unknown
            };
            if crate::submit_proof::screen_shows_submit(
                session,
                provider.name(),
                caps.screen_detection,
                screen_state,
                f,
            ) {
                proof = Some("screen");
            }
        }
        if let Some(p) = proof {
            if let Some(log) = self.prove(p) {
                out.submit_logs.push(log);
                if quiet_mode && !self.quiet_turn_open {
                    self.quiet_turn_open = true;
                    out.edges.push(TurnEdge::Start {
                        at: now_iso(),
                        flight: self.in_flight.as_ref().map(InFlight::info),
                    });
                }
            }
            out.qchanged = true;
        }
    }

    /// No proof in time: one retry of Enter, then the item fails (and pauses when configured).
    fn retry_or_fail_submit(&mut self, session: &PtySession, cfg: &StepCfg, out: &mut TurnOutcome) {
        let Some(f) = self.in_flight.as_mut() else {
            return;
        };
        if !f.submitted
            || f.proven
            || session.inject_pending()
            || f.at.elapsed() <= cfg.submit_timeout
        {
            return;
        }
        if !f.retried {
            if session
                .since_user_input()
                .is_none_or(|d| d >= cfg.typing_guard)
            {
                // Keep paste_baseline_bytes and baseline_bytes intact so post-paste evidence is not lost.
                f.retried = true;
                f.at = Instant::now();
                // harmless: a dead terminal is found by the session exit check
                let _ = session.write_raw(b"\r");
            }
        } else {
            let reason = if f.kind == QueueKind::Clear {
                "no confirmation that the context was cleared after 2 tries"
            } else {
                "no proof the prompt was submitted (hook, screen or acknowledgement) after 2 tries"
            };
            if let Some(log) = self.fail(reason, cfg.pause_on_failure) {
                out.submit_logs.push(log);
            }
            out.qchanged = true;
        }
    }

    /// Answer a known startup dialog (trust, new directory, bypass warning) before anything is
    /// typed, so the brief is not lost in it; logged as `trust-accepted` via `screen`.
    fn answer_startup_dialogs(
        &mut self,
        session: &PtySession,
        provider_name: &str,
        out: &mut TurnOutcome,
    ) {
        let since = self.started_at.elapsed();
        if self.brief_confirmed {
            self.startup.finish();
        }
        let screen = if self.startup.wants_screen(since) {
            session.text()
        } else {
            String::new()
        };
        let step = self
            .startup
            .step(Instant::now(), since, provider_name, &screen);
        if let Some(b) = step.bytes {
            // harmless: a dead terminal is found by the session exit check
            let _ = session.write_user(b);
        }
        if let Some(why) = step.gave_up {
            out.brief_events.push(
                json!({ "event": "startup-dialog-gave-up", "provider": provider_name, "reason": why }),
            );
        }
        if let Some(kind) = step.answered {
            let ev = if kind == "resume-full" {
                json!({ "event": "resume-full", "provider": provider_name })
            } else {
                json!({ "event": "trust-accepted", "provider": provider_name, "prompt": kind })
            };
            out.brief_events.push(ev);
        }
    }

    /// A start brief passed at launch: proof by screen or `.ack`, one retry, then give up.
    fn track_brief(
        &mut self,
        provider_name: &str,
        screen_text: Option<&str>,
        ack_path: &std::path::Path,
        out: &mut TurnOutcome,
    ) {
        let Some(b) = self.brief.as_mut() else {
            return;
        };
        let screen = screen_text.unwrap_or("");
        let mut proven = b.observe_screen(screen);
        if !proven {
            if let Ok(t) = std::fs::read_to_string(ack_path) {
                proven = b.observe_ack(&t);
            }
        }
        if proven {
            out.brief_events.push(json!({ "event": "confirmed", "provider": provider_name, "proof": format!("{:?}", b.state()) }));
            self.brief = None;
            self.brief_unconfirmed = false;
            self.brief_reported = false;
            self.brief_confirmed = true;
            out.qchanged = true;
            return;
        }
        match b.tick(Instant::now()) {
            BriefAction::None => {}
            BriefAction::Retry => {
                if let Some(p) = self.brief_plan.clone() {
                    self.queue.add_forced(
                        QueueItem::brief(p.full_text.clone(), Some(p.code.clone())),
                        true,
                    );
                }
                b.mark_sent(Instant::now());
                out.brief_events
                    .push(json!({ "event": "retry", "provider": provider_name }));
                out.qchanged = true;
            }
            BriefAction::Failed => {
                self.brief_unconfirmed = true;
                out.brief_events
                    .push(json!({ "event": "unconfirmed", "provider": provider_name }));
                out.brief_report = true;
                out.qchanged = true;
            }
        }
    }

    /// Quiet-time detection: generic providers, or Claude whose hooks never reported.
    pub(crate) fn detect_quiet_state(
        &mut self,
        session: &PtySession,
        provider: &dyn Provider,
        screen_mode: bool,
        screen_text: Option<&str>,
        cfg: &StepCfg,
        out: &mut TurnOutcome,
    ) {
        // Do not flip to Idle or emit turn_finished while an unproven in_flight prompt is waiting
        // inside its submit_timeout window (M14.1).
        if self.in_flight.as_ref().is_some_and(|f| !f.proven) {
            self.state = AgentState::Active;
            return;
        }
        let st = if screen_mode {
            screen_text
                .map(|t| provider.screen_state(t))
                .unwrap_or(ScreenState::Unknown)
        } else {
            ScreenState::Unknown
        };
        let screen_busy = screen_mode && st == ScreenState::Busy;
        let out_window = if screen_mode {
            cfg.screen_quiet
        } else {
            cfg.quiet
        };
        let recently_inj = self
            .last_inject_at
            .is_some_and(|t| t.elapsed() < out_window);
        let screen = screen_text.unwrap_or("");
        let tail = if screen_mode {
            provider_screen::transcript_tail(provider.name(), screen, 10)
        } else {
            String::new()
        };

        // Stay Idle when an already-Ready screen merely emits cursor-blink / ANSI / footer repaints.
        if screen_mode
            && self.state == AgentState::Idle
            && !screen_busy
            && !recently_inj
            && self.in_flight.is_none()
            && st == ScreenState::Ready
            && (screen == self.last_idle_screen || tail == self.last_idle_tail)
        {
            self.ready = true;
            return;
        }

        let recently_out = screen_busy || session.since_output().is_some_and(|d| d < out_window);
        let was_active = self.state == AgentState::Active;
        if recently_out || recently_inj {
            let proven_unstarted =
                !self.quiet_turn_open && self.in_flight.as_ref().is_some_and(|f| f.proven);
            if !self.quiet_turn_open && (!was_active || proven_unstarted) {
                self.last_active = Some(now_iso());
                self.quiet_turn_open = true;
                out.edges.push(TurnEdge::Start {
                    at: now_iso(),
                    flight: self.in_flight.as_ref().map(InFlight::info),
                });
            }
            let now_busy = screen_busy || self.in_flight.as_ref().is_some_and(|f| f.proven);
            if now_busy && !self.turn_saw_busy {
                self.turn_starts += 1;
            }
            if now_busy {
                self.turn_saw_busy = true;
            }
            self.state = AgentState::Active;
        } else {
            self.state = AgentState::Idle;
            self.ready = true;
            if was_active {
                let tail_now = if screen_mode {
                    tail
                } else {
                    provider_screen::transcript_tail(provider.name(), &session.text(), 10)
                };
                let had_proven = self.in_flight.as_ref().is_some_and(|f| f.proven);
                let content_changed = !tail_now.is_empty() && tail_now != self.last_idle_tail;
                let substantive =
                    had_proven || self.turn_saw_busy || (!screen_mode && content_changed);
                self.last_idle_screen = if screen_mode {
                    screen.to_owned()
                } else {
                    session.text()
                };
                self.last_idle_tail = tail_now;
                self.turn_saw_busy = false;

                self.last_active = Some(now_iso());
                self.quiet_turn_open = false;
                out.edges.push(TurnEdge::End {
                    at: now_iso(),
                    end: "stop",
                });
                out.done_ids.extend(self.finish_turn());
                out.turn_finished = true;
                out.turn_substantive = substantive;
                out.qchanged = true;
            } else if screen_mode && st == ScreenState::Ready {
                self.last_idle_screen = screen.to_owned();
                self.last_idle_tail = tail;
            }
        }
    }

    /// End the telemetry question hold only on positive evidence that Claude returned to its
    /// normal input prompt (e.g. Esc dismissed the dialog without a hook) after 2+ quiet ticks.
    fn reconcile_open_questions(
        &mut self,
        session: &PtySession,
        provider: &dyn Provider,
        screen: &str,
        cfg: &StepCfg,
    ) {
        if self.open_questions.is_empty() {
            return;
        }
        if provider.at_question_dialog(screen) {
            for q in &mut self.open_questions.entries {
                q.saw_on_screen = true;
            }
            self.open_questions.clear_quiet_ticks = 0;
            return;
        }
        let quiet = session.since_output().is_none_or(|d| d >= cfg.quiet);
        if !quiet {
            self.open_questions.clear_quiet_ticks = 0;
            return;
        }
        let st = provider.screen_state(screen);
        let prompt_returned = !provider.at_permission_prompt(screen)
            && !provider_screen::is_modal_dialog(provider.name(), screen)
            && provider_screen::startup_prompt(provider.name(), screen).is_none()
            && (st == ScreenState::Ready
                || provider_screen::claude_prompt_returned(provider.name(), screen));
        if !prompt_returned {
            self.open_questions.clear_quiet_ticks = 0;
            return;
        }
        self.open_questions.clear_quiet_ticks =
            self.open_questions.clear_quiet_ticks.saturating_add(1);
        if self.open_questions.clear_quiet_ticks < 2 {
            return;
        }
        if self.open_questions.entries.iter().any(|q| q.saw_on_screen) {
            self.open_questions.clear();
            return;
        }
        let oldest = self
            .open_questions
            .entries
            .iter()
            .map(|q| q.opened_at.elapsed())
            .max()
            .unwrap_or_default();
        if oldest > cfg.interrupt_idle.saturating_mul(3) {
            self.open_questions.clear();
        }
    }

    /// Interrupted-turn recovery (M3 / M23a L1 / AMN-67). Claude Code runs no `Stop` hook when
    /// interrupted, and a failed/limit-hit turn may not either. Active with no telemetry for
    /// `interrupt_idle` and a quiet terminal means the turn ended: go Idle. An unrequested
    /// interrupted turn re-delivers its messages at most once with its original source; a second
    /// interrupted turn with the same messages marks the item Failed instead of looping.
    fn recover_interrupted(
        &mut self,
        session: &PtySession,
        provider: &dyn Provider,
        quiet_mode: bool,
        screen_text: Option<&str>,
        cfg: &StepCfg,
        out: &mut TurnOutcome,
    ) {
        if quiet_mode
            || self.state != AgentState::Active
            || session.inject_pending()
            || !self.open_questions.is_empty()
            || self.last_tele_at.elapsed() <= cfg.interrupt_idle
            || self
                .last_inject_at
                .is_some_and(|t| t.elapsed() <= cfg.interrupt_idle)
            || session.since_output().is_some_and(|d| d < cfg.quiet)
        {
            return;
        }
        let owned;
        let screen = match screen_text {
            Some(t) => t,
            None => {
                owned = session.text();
                &owned
            }
        };
        if provider.at_question_dialog(screen) || provider.at_permission_prompt(screen) {
            return;
        }
        self.state = AgentState::Idle;
        self.quiet_turn_open = false;
        self.bg_work = am_core::sleep::BgWorkState::Unknown;
        self.last_active = Some(now_iso());
        out.edges.push(TurnEdge::End {
            at: now_iso(),
            end: "interrupted",
        });
        if let Some(f) = self.in_flight.as_ref().filter(|f| f.proven) {
            let f_id = f.item_id.clone();
            let f_source = f.source;
            let carried = std::mem::take(&mut self.carried_turns);
            let f_retried = self.queue.items.iter().any(|i| {
                i.interrupt_retried && (i.id == f_id || carried.iter().any(|c| c.item_id == i.id))
            });
            let f_ids = self
                .in_flight
                .take()
                .map(|f| f.message_ids)
                .unwrap_or_default();
            let has_any = !f_ids.is_empty() || carried.iter().any(|c| !c.message_ids.is_empty());
            if has_any {
                if !f_retried {
                    if !f_ids.is_empty() {
                        let mut retry = QueueItem::messages(f_source, f_ids);
                        retry.interrupt_retried = true;
                        self.queue.add_forced(retry, true);
                    }
                    for c in carried.into_iter().rev() {
                        if !c.message_ids.is_empty() {
                            let mut retry = QueueItem::messages(c.source, c.message_ids);
                            retry.interrupt_retried = true;
                            self.queue.add_forced(retry, true);
                        }
                    }
                } else {
                    let fail_id = self
                        .queue
                        .items
                        .iter()
                        .find(|i| {
                            i.interrupt_retried
                                && (i.id == f_id || carried.iter().any(|c| c.item_id == i.id))
                        })
                        .map(|i| i.id.clone())
                        .unwrap_or(f_id);
                    let tail: String = provider_screen::transcript_tail(provider.name(), screen, 5)
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let tail_short: String = tail.chars().take(160).collect();
                    let reason = if tail_short.is_empty() {
                        "turn ended twice without an answer".to_owned()
                    } else {
                        format!("turn ended twice without an answer: {tail_short}")
                    };
                    // harmless: the item is already gone or in the state wanted
                    let _ = self.queue.mark_failed(&fail_id, &reason);
                    if cfg.pause_on_failure {
                        self.queue.pause(Some(reason.clone()));
                    }
                    out.interrupt_failed = Some((fail_id, reason, cfg.pause_on_failure));
                }
            }
            out.qchanged = true;
        }
    }
}

/// Read complete lines appended since `offset` and advance it.
pub(crate) fn read_new_lines(path: &std::path::Path, offset: &mut u64) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return vec![];
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len < *offset {
        *offset = 0; // file was replaced
    }
    if len == *offset {
        return vec![];
    }
    if f.seek(SeekFrom::Start(*offset)).is_err() {
        return vec![];
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return vec![];
    }
    let Some(last_nl) = buf.iter().rposition(|b| *b == b'\n') else {
        return vec![];
    };
    *offset += (last_nl + 1) as u64;
    String::from_utf8_lossy(&buf[..last_nl])
        .lines()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADD_DIR: &str = " Adding a new directory:\n D:\\x\\.agentmonitor\n This session hasn't worked here before. Is this a directory you created or one you trust?\n Security guide\n ❯ No, exit\n   Yes, add it\n Enter to confirm · Esc to cancel";
    // The cursor moved to "Yes, add it" (the Down arrived).
    const ADD_DIR_YES: &str = " Adding a new directory:\n D:\\x\\.agentmonitor\n This session hasn't worked here before. Is this a directory you created or one you trust?\n Security guide\n   No, exit\n ❯ Yes, add it\n Enter to confirm · Esc to cancel";
    const READY: &str =
        " ▐▛███▛█   Claude Code\n────\n❯ Try \"x\"\n────\n  ⏵⏵ bypass permissions on\n  ? for shortcuts";
    const S3: Duration = Duration::from_secs(3);

    #[test]
    fn startup_dialog_down_then_enter_in_two_writes() {
        let mut s = StartupDialogs::default();
        let t0 = Instant::now();
        let a = s.step(t0, S3, "claude", ADD_DIR);
        assert_eq!(a.bytes, Some(KEY_DOWN));
        assert_eq!(a.answered, Some("add-dir"));
        // The Enter waits a moment.
        let early = t0 + Duration::from_millis(100);
        assert_eq!(
            s.step(early, S3, "claude", ADD_DIR_YES),
            StartupStep::default()
        );
        // The screen is read again: the cursor is on "Yes, add it", so Enter.
        let b = s.step(t0 + STARTUP_ENTER_DELAY, S3, "claude", ADD_DIR_YES);
        assert_eq!(b.bytes, Some(KEY_ENTER));
        assert_eq!(b.answered, None);
        // The same screen again right away (not redrawn yet) is not answered twice.
        let soon = t0 + STARTUP_ENTER_DELAY + Duration::from_millis(200);
        assert_eq!(s.step(soon, S3, "claude", ADD_DIR), StartupStep::default());
        // The next dialog (the second --add-dir folder) is answered after the gap.
        let next = s.step(
            t0 + STARTUP_GAP + STARTUP_ENTER_DELAY,
            S3,
            "claude",
            ADD_DIR,
        );
        assert_eq!(next.answered, Some("add-dir"));
        assert_eq!(s.answers, 2);
    }

    #[test]
    fn startup_dialog_never_presses_enter_on_no_exit() {
        // The Down was dropped: the screen still shows the cursor on "No, exit".
        let mut s = StartupDialogs::default();
        let t0 = Instant::now();
        assert_eq!(
            s.step(t0, S3, "claude", ADD_DIR).bytes,
            Some(KEY_DOWN),
            "first Down"
        );
        let mut t = t0;
        for _ in 0..2 {
            t += STARTUP_ENTER_DELAY;
            let n = s.step(t, S3, "claude", ADD_DIR);
            assert_eq!(n.bytes, Some(KEY_DOWN), "Down again, never Enter");
            assert_eq!(n.gave_up, None);
        }
        // Three Downs did not move it: give up, log why, and send no Enter at all.
        t += STARTUP_ENTER_DELAY;
        let n = s.step(t, S3, "claude", ADD_DIR);
        assert_eq!(n.bytes, None);
        assert!(n.gave_up.is_some());
        // Nothing more is typed for the dialog afterwards.
        t += STARTUP_GAP * 2;
        assert_eq!(s.step(t, S3, "claude", ADD_DIR), StartupStep::default());
        assert!(!s.wants_screen(S3));
    }

    #[test]
    fn startup_dialog_with_yes_already_selected_sends_only_enter() {
        let mut s = StartupDialogs::default();
        let t0 = Instant::now();
        let a = s.step(t0, S3, "claude", ADD_DIR_YES);
        assert_eq!(a.bytes, Some(KEY_ENTER));
        assert_eq!(a.answered, Some("add-dir"));
        // No Down, no second Enter.
        let later = t0 + STARTUP_ENTER_DELAY;
        assert_eq!(
            s.step(later, S3, "claude", ADD_DIR_YES),
            StartupStep::default()
        );
    }

    #[test]
    fn startup_dialog_is_not_answered_once_the_agent_is_ready() {
        let t0 = Instant::now();
        // A ready screen ends the dialog search.
        let mut s = StartupDialogs::default();
        assert_eq!(s.step(t0, S3, "claude", READY), StartupStep::default());
        assert!(!s.wants_screen(S3));
        assert_eq!(
            s.step(t0 + STARTUP_GAP, S3, "claude", ADD_DIR),
            StartupStep::default()
        );
        // SessionStart telemetry or a confirmed brief (`finish`) does the same.
        let mut s = StartupDialogs::default();
        s.finish();
        assert_eq!(s.step(t0, S3, "claude", ADD_DIR), StartupStep::default());
        let mut s = StartupDialogs::default();
        assert_eq!(
            s.step(t0, S3, "agy", AGY_CHAT_QUOTE),
            StartupStep::default()
        );
    }

    // An Antigravity chat that quotes its own trust question, with the option text in the bottom rows
    // but no cursor marker on an option row.
    const AGY_CHAT_QUOTE: &str = "Do you trust the contents of this project?\nthe dialog said: yes, I trust this folder\nno, exit\n";

    #[test]
    fn startup_dialog_ignores_a_ready_screen_and_stops_after_the_window_or_cap() {
        let mut s = StartupDialogs::default();
        let t0 = Instant::now();
        assert_eq!(s.step(t0, S3, "claude", READY), StartupStep::default());
        // Past the window nothing is answered (a chat that quotes the dialog much later).
        let late = STARTUP_WINDOW + Duration::from_secs(1);
        assert_eq!(s.step(t0, late, "claude", ADD_DIR), StartupStep::default());
        let c = StartupDialogs {
            answers: STARTUP_MAX_ANSWERS,
            ..Default::default()
        };
        assert!(!c.wants_screen(Duration::from_secs(1)));
        // A restart gives a fresh budget.
        s.answers = 5;
        s.reset();
        assert_eq!(s.answers, 0);
    }

    #[test]
    fn startup_dialog_trust_folder_is_one_enter() {
        let mut s = StartupDialogs::default();
        let screen =
            "Do you trust the contents of this project?\n> Yes, I trust this folder\n  No, exit";
        let a = s.step(Instant::now(), S3, "agy", screen);
        assert_eq!(a.bytes, Some(KEY_ENTER));
        assert_eq!(a.answered, Some("trust-folder"));
    }

    #[test]
    fn tail_reads_only_complete_new_lines() {
        let d = std::env::temp_dir().join(format!("am-tail-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("e.jsonl");
        std::fs::write(&p, "a\nb\npart").unwrap();
        let mut off = 0;
        assert_eq!(read_new_lines(&p, &mut off), vec!["a", "b"]);
        assert!(read_new_lines(&p, &mut off).is_empty());
        std::fs::write(&p, "a\nb\npartial\nc\n").unwrap();
        assert_eq!(read_new_lines(&p, &mut off), vec!["partial", "c"]);
        // replaced by a shorter file: starts over
        std::fs::write(&p, "z\n").unwrap();
        assert_eq!(read_new_lines(&p, &mut off), vec!["z"]);
    }

    #[test]
    fn s15_turn_starts_counts_tool_or_stop_when_prompt_hook_is_dropped() {
        let mut rt = Runtime::new(am_core::queue::Queue::default());
        let prov = crate::provider::ClaudeProvider::default();
        let mut out = TurnOutcome::default();
        // Dropped Prompt: Tool + Stop counts once.
        rt.apply_telemetry(
            &prov,
            &[
                r#"{"ev":"PreToolUse","payload":{"tool_name":"Read"}}"#.to_owned(),
                r#"{"ev":"Stop","payload":{}}"#.to_owned(),
            ],
            &|| None,
            &mut out,
        );
        assert_eq!(rt.turn_starts, 1);
        assert_eq!(rt.state, AgentState::Idle);
        // Dropped Prompt with no tools: Stop alone counts once.
        rt.apply_telemetry(
            &prov,
            &[r#"{"ev":"Stop","payload":{}}"#.to_owned()],
            &|| None,
            &mut out,
        );
        assert_eq!(rt.turn_starts, 2);
        // Normal turn (Prompt + Tool + Stop) still counts only once.
        rt.apply_telemetry(
            &prov,
            &[
                r#"{"ev":"UserPromptSubmit","payload":{"prompt":"hi"}}"#.to_owned(),
                r#"{"ev":"PreToolUse","payload":{"tool_name":"Read"}}"#.to_owned(),
                r#"{"ev":"Stop","payload":{}}"#.to_owned(),
            ],
            &|| None,
            &mut out,
        );
        assert_eq!(rt.turn_starts, 3);
    }
}
