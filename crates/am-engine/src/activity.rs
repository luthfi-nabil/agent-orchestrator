//! The agent activity log (milestone 12, Feature 20; `docs/plan-m12.md` section 2.9).
//!
//! `Activity` is owned by `Floor` and has its own state. It takes three inputs and writes one
//! record file per agent (`agents/<id>/activity.jsonl`, formats in `am_core::activity`):
//!
//! 1. the parsed telemetry of a tick (hook providers),
//! 2. turn edges seen without hooks (screen providers, the fallback stretch, interrupts, exits),
//! 3. a tap on `Floor::log` (messages, deliveries, guardrail and session events).
//!
//! Inputs are queued during the tick and written once, in time order, by `Floor::flush_activity`.

use crate::api::EngineEvent;
use crate::floor::{now_iso, Floor};
use crate::runtime::{FlightInfo, TeleRec, TurnEdge, TurnOutcome};
use am_core::activity::{self as act, Entry, Record};
use am_core::budget::CallCounter;
use am_core::eventlog::{EventKind, LogEvent};
use am_core::layout::AgentLayout;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;

/// What the log tap does with an event kind. Exhaustive on purpose: a new `EventKind` does not
/// compile until someone decides whether it belongs in an agent's timeline (plan-m12 risks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tap {
    /// Becomes one or more activity records.
    Mapped,
    /// Stays in the event log only.
    NotShown,
}

pub(crate) fn tap_rule(kind: EventKind) -> Tap {
    use EventKind::*;
    match kind {
        Message | Submit | QueueFail | Breaker | Budget | Limit | Pause | Resume | SteerDenied
        | Spawn | Exit | Clear | Archive | Restore => Tap::Mapped,
        AppStart | Wake | TempStart | TempDone | Mission | Webhook | Slack | FloorOpen
        | FloorClose | QueueAdd | QueueEdit | QueueCancel | QueueMove | QueuePause | Brief
        | LoginCheck | Board | Ask | Answer | PlanRevert | MemoryArchive | Skill | AppStop
        | Settings | TrustAccepted | ModelMismatch | TempHeld | Steer | Secret | Connection
        | ChatPost | ChatAnswer | ChatClose | ChatRefused | Error | Recovery | MeetingStart
        | MeetingStop | MeetingTranscribed | MeetingNotes | MeetingCard | MeetingFailed
        | ModelDownload | VoiceInput | Remove | AssistStart | AssistStop | AssistSuggestion
        | AssistStalled | AssistRefresh | LiveBehind | Cancel | Workflow | Prd | Sleep
        | Handoff => Tap::NotShown,
    }
}

/// One queued input, with the time it happened (ISO, so strings sort in time order).
#[allow(clippy::large_enum_variant)] // short-lived queue entries; boxing buys nothing
pub(crate) enum Input {
    Tele {
        agent: String,
        rec: TeleRec,
    },
    Edge {
        agent: String,
        edge: TurnEdge,
        quiet: bool,
    },
    Log(LogEvent),
}

/// A fixed field of a record to write, built from a log event.
pub(crate) struct Mapped {
    agent: String,
    kind: &'static str,
    fields: Vec<(&'static str, Value)>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_owned)
}

fn masked(text: &str) -> String {
    act::mask_and_cut(text, act::ERROR_CHARS).0
}

fn mask_opt(v: &Value, k: &str) -> Value {
    s(v, k).map(|t| json!(masked(&t))).unwrap_or(Value::Null)
}

/// The records a log event stands for (plan-m12 2.9, item 3). Pure; empty for `NotShown`.
fn map_log(ev: &LogEvent) -> Vec<Mapped> {
    if tap_rule(ev.kind) == Tap::NotShown {
        return vec![];
    }
    let d = &ev.data;
    let agent = ev.agent.clone();
    let one = |agent: Option<String>, kind: &'static str, fields: Vec<(&'static str, Value)>| {
        agent
            .map(|a| {
                vec![Mapped {
                    agent: a,
                    kind,
                    fields,
                }]
            })
            .unwrap_or_default()
    };
    match ev.kind {
        EventKind::Message => {
            if d["failed"] == json!(true) {
                return one(
                    agent,
                    act::kind::MSG_OUT,
                    vec![("failed", mask_opt(d, "reason"))],
                );
            }
            let mut out = vec![];
            if let Some(from) = s(d, "from") {
                out.push(Mapped {
                    agent: from,
                    kind: act::kind::MSG_OUT,
                    fields: vec![
                        ("msg", mask_opt(d, "id")),
                        ("to", mask_opt(d, "to")),
                        ("act", mask_opt(d, "act")),
                        ("subject", mask_opt(d, "subject")),
                        ("work", mask_opt(d, "work")),
                    ],
                });
            }
            if let Some(to) = s(d, "to") {
                out.push(Mapped {
                    agent: to,
                    kind: act::kind::MSG_IN,
                    fields: vec![
                        ("msg", mask_opt(d, "id")),
                        ("from", mask_opt(d, "from")),
                        ("act", mask_opt(d, "act")),
                        ("subject", mask_opt(d, "subject")),
                        ("work", mask_opt(d, "work")),
                    ],
                });
            }
            out
        }
        EventKind::Submit | EventKind::QueueFail => {
            let failed = ev.kind == EventKind::QueueFail || d["outcome"] == "failed";
            one(
                agent,
                act::kind::DELIVERY,
                vec![
                    ("item", mask_opt(d, "item")),
                    ("source", mask_opt(d, "source")),
                    ("itemKind", mask_opt(d, "kind")),
                    (
                        "mode",
                        json!(if !d["steer"].is_null() || d["delivery"] == "now" {
                            "now"
                        } else {
                            "idle"
                        }),
                    ),
                    (
                        "proof",
                        json!(s(d, "proof").unwrap_or_else(|| "none".into())),
                    ),
                    (
                        "outcome",
                        json!(if failed { "failed" } else { "delivered" }),
                    ),
                    ("ms", d.get("ms").cloned().unwrap_or(Value::Null)),
                    ("error", mask_opt(d, "reason")),
                ],
            )
        }
        EventKind::Breaker => {
            let level = s(d, "level").or_else(|| s(d, "to")).unwrap_or_default();
            let rule = s(d, "rule").or_else(|| s(d, "action")).unwrap_or_default();
            let detail = s(d, "detail").or_else(|| {
                s(d, "from").map(|f| format!("{f} -> {}", s(d, "to").unwrap_or_default()))
            });
            one(
                agent,
                act::kind::GUARD,
                vec![
                    ("what", json!("breaker")),
                    ("level", json!(level)),
                    ("rule", json!(rule)),
                    (
                        "detail",
                        detail.map(|t| json!(masked(&t))).unwrap_or(Value::Null),
                    ),
                ],
            )
        }
        EventKind::Budget => one(
            agent,
            act::kind::GUARD,
            vec![
                ("what", json!("budget")),
                ("level", mask_opt(d, "level")),
                ("rule", mask_opt(d, "scope")),
                (
                    "detail",
                    match (d.get("used"), d.get("limit")) {
                        (Some(u), Some(l)) => json!(format!("{u} of {l} tokens")),
                        _ => Value::Null,
                    },
                ),
            ],
        ),
        EventKind::Limit => one(
            agent,
            act::kind::GUARD,
            vec![
                ("what", json!("limit")),
                ("level", mask_opt(d, "status")),
                ("rule", mask_opt(d, "provider")),
                ("detail", mask_opt(d, "detail")),
            ],
        ),
        EventKind::Pause | EventKind::Resume => one(
            agent,
            act::kind::GUARD,
            vec![
                (
                    "what",
                    json!(if ev.kind == EventKind::Pause {
                        "pause"
                    } else {
                        "resume"
                    }),
                ),
                ("rule", mask_opt(d, "reason")),
                ("detail", mask_opt(d, "detail")),
            ],
        ),
        EventKind::SteerDenied => one(
            agent,
            act::kind::GUARD,
            vec![
                ("what", json!("steer-denied")),
                ("rule", mask_opt(d, "to")),
                ("detail", mask_opt(d, "subject")),
            ],
        ),
        EventKind::Spawn if d["event"] == json!("resume-fallback") => one(
            agent,
            act::kind::SESSION,
            vec![
                ("what", json!("resume-fallback")),
                ("detail", mask_opt(d, "reason")),
            ],
        ),
        EventKind::Spawn if d["event"] == json!("manual-fresh-start") => one(
            agent,
            act::kind::SESSION,
            vec![("what", json!("manual-fresh-start"))],
        ),
        EventKind::Spawn => one(
            agent,
            act::kind::SESSION,
            vec![(
                "what",
                json!(if d["resume"] == json!(true) {
                    "resume"
                } else {
                    "start"
                }),
            )],
        ),
        EventKind::Exit => one(
            agent,
            act::kind::SESSION,
            vec![
                ("what", json!("exit")),
                (
                    "detail",
                    match (d.get("code"), s(d, "error")) {
                        (_, Some(e)) => json!(masked(&e)),
                        (Some(c), None) if !c.is_null() => json!(format!("exit code {c}")),
                        _ => Value::Null,
                    },
                ),
            ],
        ),
        // Only the reset itself: the summary stages are bookkeeping.
        EventKind::Clear if d.get("method").is_some() => one(
            agent,
            act::kind::SESSION,
            vec![("what", json!("clear")), ("detail", mask_opt(d, "method"))],
        ),
        EventKind::Clear => vec![],
        EventKind::Archive => one(agent, act::kind::SESSION, vec![("what", json!("archive"))]),
        EventKind::Restore => one(agent, act::kind::SESSION, vec![("what", json!("restore"))]),
        _ => vec![],
    }
}

// ---- per agent state ---------------------------------------------------------------------------

struct OpenTurn {
    start: Record,
    tools: u64,
    failed: u64,
    files: BTreeSet<String>,
    tokens: u64,
    has_tokens: bool,
}

struct OpenTool {
    start: Record,
    call_id: Option<String>,
    tool: String,
    files: Vec<act::FileChange>,
}

#[derive(Default)]
struct AgentAct {
    loaded: bool,
    seq: u64,
    turn: u64,
    last_t: Option<String>,
    open_turn: Option<OpenTurn>,
    open_tools: Vec<OpenTool>,
    counter: CallCounter,
    seen_msgs: VecDeque<String>,
    /// Hooks went silent and a screen turn was written (one `gap` per stretch).
    tele_lost: bool,
    write_failed: bool,
    /// The last `activityOn` off-and-on epoch this agent has written its `off` gap for.
    seen_epoch: u64,
}

/// What a write of one agent's inputs needs from the floor.
pub(crate) struct Ctx {
    pub layout: AgentLayout,
    pub cwd: PathBuf,
    pub max_input: usize,
    pub max_bytes: u64,
    /// The provider reports state through hooks (`Provider::uses_telemetry`).
    pub hooks: bool,
}

/// The result of writing one agent's inputs.
#[derive(Default)]
pub(crate) struct Written {
    /// Entries created or changed, oldest first (for `ActivityNew`).
    pub changed: Vec<Entry>,
    /// The first write error of this flush, once per agent until a write succeeds.
    pub error: Option<String>,
}

struct Writer<'a> {
    ctx: &'a Ctx,
    out: &'a mut Written,
    failed_now: bool,
}

impl AgentAct {
    fn put(
        &mut self,
        w: &mut Writer,
        t: &str,
        kind: &str,
        turn: Option<u64>,
        src: &str,
        fields: Vec<(&str, Value)>,
    ) -> Record {
        self.seq += 1;
        let mut rec = Record::new(self.seq, t, kind, turn, src);
        for (k, v) in fields {
            rec = rec.with(k, v);
        }
        if let Err(e) = act::append(&w.ctx.layout, &rec, w.ctx.max_bytes) {
            if !self.write_failed {
                w.out.error = Some(e.to_string());
            }
            self.write_failed = true;
            w.failed_now = true;
        }
        self.last_t = Some(t.to_owned());
        rec
    }

    fn open_turn_no(&self) -> Option<u64> {
        self.open_turn.as_ref().map(|t| t.start.turn.unwrap_or(0))
    }

    /// Read the counters of an earlier run and close what it left open (F20.4c).
    fn ensure_loaded(&mut self, w: &mut Writer, now: &str) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let st = act::tail_state(&w.ctx.layout);
        self.seq = st.seq;
        self.turn = st.turn;
        let Some(last_t) = st.last_t else {
            return;
        };
        self.last_t = Some(last_t.clone());
        // A torn last line is left in place but must not swallow the next record.
        if let Err(e) = act::repair_tail(&w.ctx.layout.activity()) {
            w.out.error = Some(e.to_string());
        }
        let recs = act::read_tail_records(&w.ctx.layout.activity(), 256 * 1024);
        let entries = act::fold(&recs);
        for e in entries.iter().filter(|e| e.running) {
            match &e.detail {
                act::Detail::Tool { .. } => {
                    let rec = self.put(
                        w,
                        &last_t,
                        act::kind::TOOL_END,
                        e.turn,
                        "app",
                        vec![
                            ("ref", json!(e.seq)),
                            ("ms", json!(act::ms_between(&e.time, &last_t))),
                        ],
                    );
                    if let Some(start) = recs.iter().find(|r| r.seq == e.seq) {
                        if let Some(x) = act::fold(&[start.clone(), rec]).into_iter().next() {
                            w.out.changed.push(x);
                        }
                    }
                }
                act::Detail::Turn { .. } => {
                    let (mut tools, mut failed) = (0u64, 0u64);
                    for r in recs.iter().filter(|r| r.turn == e.turn) {
                        if r.kind == act::kind::TOOL_START {
                            tools += 1;
                        }
                        if r.kind == act::kind::TOOL_END && r.bool("ok") == Some(false) {
                            failed += 1;
                        }
                    }
                    let rec = self.put(
                        w,
                        &last_t,
                        act::kind::TURN_END,
                        e.turn,
                        "app",
                        vec![
                            ("ref", json!(e.seq)),
                            ("ms", json!(act::ms_between(&e.time, &last_t))),
                            ("end", json!("unknown")),
                            ("tools", json!(tools)),
                            ("failed", json!(failed)),
                        ],
                    );
                    if let Some(start) = recs.iter().find(|r| r.seq == e.seq) {
                        if let Some(x) = act::fold(&[start.clone(), rec]).into_iter().next() {
                            w.out.changed.push(x);
                        }
                    }
                }
                _ => {}
            }
        }
        let gap = self.put(
            w,
            now,
            act::kind::GAP,
            None,
            "app",
            vec![
                ("why", json!("app-closed")),
                ("from", json!(last_t)),
                ("to", json!(now)),
            ],
        );
        w.out.changed.extend(act::fold(&[gap]));
    }

    fn note_off_gap(&mut self, w: &mut Writer, now: &str, epoch: u64, from: Option<&str>) {
        if self.seen_epoch >= epoch {
            return;
        }
        self.seen_epoch = epoch;
        if let Some(from) = from {
            let gap = self.put(
                w,
                now,
                act::kind::GAP,
                None,
                "app",
                vec![
                    ("why", json!("off")),
                    ("from", json!(from)),
                    ("to", json!(now)),
                ],
            );
            w.out.changed.extend(act::fold(&[gap]));
        }
    }

    fn start_turn(
        &mut self,
        w: &mut Writer,
        t: &str,
        src: &str,
        by: &str,
        prompt: Option<String>,
        flight: Option<&FlightInfo>,
    ) {
        if self.open_turn.is_some() {
            // A new prompt while one is open: the earlier end was never seen.
            self.close_turn(w, t, "unknown");
        }
        self.turn += 1;
        let mut fields: Vec<(&str, Value)> = vec![("by", json!(by))];
        if let Some(f) = flight {
            fields.push(("item", json!(f.item)));
            fields.push(("source", json!(f.source)));
            fields.push(("mode", json!(f.mode)));
        }
        if let Some(p) = prompt {
            fields.push(("prompt", json!(act::mask_and_cut(&p, act::PROMPT_CHARS).0)));
        }
        let rec = self.put(w, t, act::kind::TURN_START, Some(self.turn), src, fields);
        w.out.changed.extend(act::fold(std::slice::from_ref(&rec)));
        self.open_turn = Some(OpenTurn {
            start: rec,
            tools: 0,
            failed: 0,
            files: BTreeSet::new(),
            tokens: 0,
            has_tokens: false,
        });
    }

    fn close_turn(&mut self, w: &mut Writer, t: &str, end: &str) {
        for tool in std::mem::take(&mut self.open_tools) {
            self.finish_tool(w, tool, t, None, None, None, false);
        }
        let Some(turn) = self.open_turn.take() else {
            return;
        };
        let ms = act::ms_between(&turn.start.t, t);
        let rec = self.put(
            w,
            t,
            act::kind::TURN_END,
            turn.start.turn,
            &turn.start.src,
            vec![
                ("ref", json!(turn.start.seq)),
                ("ms", json!(ms)),
                ("end", json!(end)),
                ("tools", json!(turn.tools)),
                ("failed", json!(turn.failed)),
                ("files", json!(turn.files.len())),
                (
                    "tokens",
                    if turn.has_tokens {
                        json!(turn.tokens)
                    } else {
                        Value::Null
                    },
                ),
            ],
        );
        w.out
            .changed
            .extend(act::fold(&[turn.start, rec]).into_iter().take(1));
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_tool(
        &mut self,
        w: &mut Writer,
        tool: OpenTool,
        t: &str,
        ok: Option<bool>,
        error: Option<String>,
        duration_ms: Option<u64>,
        interrupt: bool,
    ) {
        let ms = duration_ms.or_else(|| act::ms_between(&tool.start.t, t));
        let mut fields: Vec<(&str, Value)> =
            vec![("ref", json!(tool.start.seq)), ("ms", json!(ms))];
        if let Some(ok) = ok {
            fields.push(("ok", json!(ok)));
        }
        if let Some(e) = &error {
            fields.push(("error", json!(masked(e))));
        }
        if interrupt {
            fields.push(("interrupt", json!(true)));
        }
        let rec = self.put(
            w,
            t,
            act::kind::TOOL_END,
            tool.start.turn,
            &tool.start.src,
            fields,
        );
        if let Some(turn) = self.open_turn.as_mut() {
            turn.tools += 1;
            if ok == Some(false) {
                turn.failed += 1;
            }
            if ok == Some(true) {
                for f in &tool.files {
                    turn.files.insert(f.path.clone());
                }
            }
        }
        w.out
            .changed
            .extend(act::fold(&[tool.start, rec]).into_iter().take(1));
    }

    fn observe_tele(&mut self, w: &mut Writer, rec: &TeleRec) {
        use crate::provider::Telemetry;
        let now = now_iso();
        let t = rec.timed.t.clone().unwrap_or(now);
        self.tele_lost = false;
        let extra = &rec.timed.extra;
        match &rec.timed.item {
            None => {
                // an interrupted tool call: kept, not a failure
                if let Some(tool) =
                    self.take_open_tool(extra.call_id.as_deref(), extra.tool.as_deref())
                {
                    let msg = extra.error_text.clone();
                    self.finish_tool(w, tool, &t, None, msg, extra.duration_ms, true);
                }
            }
            Some(Telemetry::Session { source, .. }) => {
                if !matches!(source.as_str(), "startup" | "resume" | "clear") {
                    let r = self.put(
                        w,
                        &t,
                        act::kind::SESSION,
                        None,
                        "hook",
                        vec![("what", json!("start")), ("detail", json!(source))],
                    );
                    w.out.changed.extend(act::fold(&[r]));
                }
            }
            Some(Telemetry::Prompt { text }) => {
                let by = if rec.flight.is_some() {
                    "queue"
                } else {
                    "typed"
                };
                self.start_turn(w, &t, "hook", by, text.clone(), rec.flight.as_ref());
            }
            Some(Telemetry::Tool { name, input }) => {
                let input_v = extra
                    .input
                    .clone()
                    .or_else(|| serde_json::from_str::<Value>(input).ok())
                    .unwrap_or(Value::Null);
                let (short, cut) = act::short_input(name, &input_v, w.ctx.max_input);
                let files = act::files_of(name, &input_v, &w.ctx.cwd);
                let mut fields: Vec<(&str, Value)> =
                    vec![("tool", json!(name)), ("input", json!(short))];
                if !files.is_empty() {
                    fields.push(("files", json!(files)));
                }
                if let Some(c) = &extra.call_id {
                    fields.push(("callId", json!(c)));
                }
                if cut {
                    fields.push(("cut", json!(true)));
                }
                let turn = self.open_turn_no();
                let r = self.put(w, &t, act::kind::TOOL_START, turn, "hook", fields);
                w.out.changed.extend(act::fold(std::slice::from_ref(&r)));
                self.open_tools.push(OpenTool {
                    start: r,
                    call_id: extra.call_id.clone(),
                    tool: name.clone(),
                    files,
                });
            }
            Some(Telemetry::ToolDone { name, error }) => {
                if let Some(tool) = self.take_open_tool(extra.call_id.as_deref(), Some(name)) {
                    let text = if *error {
                        Some(extra.error_text.clone().unwrap_or_else(|| "failed".into()))
                    } else {
                        None
                    };
                    self.finish_tool(w, tool, &t, Some(!*error), text, extra.duration_ms, false);
                }
            }
            Some(Telemetry::Stop { .. }) => self.close_turn(w, &t, "stop"),
            Some(Telemetry::Status { current_usage, .. }) => {
                if let Some(cu) = current_usage {
                    let n = self.counter.observe(*cu);
                    if let Some(turn) = self.open_turn.as_mut() {
                        turn.tokens += n;
                        turn.has_tokens = true;
                    }
                }
            }
        }
    }

    /// Pair an end with its start: by call id, else the oldest open call of the same tool.
    fn take_open_tool(&mut self, call_id: Option<&str>, tool: Option<&str>) -> Option<OpenTool> {
        let idx = call_id
            .and_then(|c| {
                self.open_tools
                    .iter()
                    .position(|o| o.call_id.as_deref() == Some(c))
            })
            .or_else(|| tool.and_then(|n| self.open_tools.iter().position(|o| o.tool == n)))?;
        Some(self.open_tools.remove(idx))
    }

    fn observe_edge(&mut self, w: &mut Writer, edge: &TurnEdge, quiet: bool) {
        match edge {
            TurnEdge::Start { at, flight } => {
                if self.open_turn.is_some() {
                    return;
                }
                if w.ctx.hooks && quiet && !self.tele_lost {
                    self.tele_lost = true;
                    let g = self.put(
                        w,
                        at,
                        act::kind::GAP,
                        None,
                        "app",
                        vec![("why", json!("telemetry-lost")), ("from", json!(at))],
                    );
                    w.out.changed.extend(act::fold(&[g]));
                }
                let by = if flight.is_some() { "queue" } else { "unknown" };
                self.start_turn(w, at, "screen", by, None, flight.as_ref());
            }
            TurnEdge::End { at, end } => self.close_turn(w, at, end),
        }
    }

    fn observe_mapped(&mut self, w: &mut Writer, t: &str, m: Mapped) {
        if m.kind == act::kind::MSG_OUT || m.kind == act::kind::MSG_IN {
            if let Some(id) = m
                .fields
                .iter()
                .find(|(k, _)| *k == "msg")
                .and_then(|(_, v)| v.as_str())
            {
                let key = format!("{}:{id}", m.kind);
                if self.seen_msgs.contains(&key) {
                    return;
                }
                self.seen_msgs.push_back(key);
                if self.seen_msgs.len() > 200 {
                    self.seen_msgs.pop_front();
                }
            }
        }
        let turn = match m.kind {
            act::kind::SESSION | act::kind::GAP => None,
            _ => self.open_turn_no(),
        };
        let r = self.put(w, t, m.kind, turn, "app", m.fields);
        w.out.changed.extend(act::fold(&[r]));
    }
}

// ---- the owner ---------------------------------------------------------------------------------

/// One input of one agent, in the order it is written.
pub(crate) enum Item<'a> {
    Tele(&'a TeleRec),
    Edge(&'a TurnEdge, bool),
    Mapped(Mapped),
}

pub(crate) struct Activity {
    inputs: Mutex<Vec<(String, Input)>>,
    agents: HashMap<String, AgentAct>,
    pub(crate) watched: HashSet<String>,
    on: bool,
    off_since: Option<String>,
    off_epoch: u64,
    off_from: Option<String>,
    /// Entries created or changed this tick, per agent, kept only for watched agents.
    pub(crate) fresh: HashMap<String, Vec<Entry>>,
    /// Searches running on a helper thread.
    searches: Vec<SearchJob>,
    /// Rotation limit; tests use a small one.
    pub(crate) max_bytes: u64,
}

impl Activity {
    pub(crate) fn new(on: bool) -> Self {
        Self {
            inputs: Mutex::new(vec![]),
            agents: HashMap::new(),
            watched: HashSet::new(),
            on,
            off_since: (!on).then(now_iso),
            off_epoch: 0,
            off_from: None,
            fresh: HashMap::new(),
            searches: vec![],
            max_bytes: act::ROTATE_BYTES,
        }
    }

    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    /// The switch (`activityOn`). Turning it on again writes a `gap` before the next record.
    pub(crate) fn set_on(&mut self, on: bool) {
        if on == self.on {
            return;
        }
        self.on = on;
        if on {
            self.off_epoch += 1;
            self.off_from = self.off_since.take();
        } else {
            self.off_since = Some(now_iso());
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(String, Input)>> {
        self.inputs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The tap on `Floor::log`: queue the event when its kind is mapped.
    pub(crate) fn push_log(&self, ev: &LogEvent) {
        if !self.on || tap_rule(ev.kind) == Tap::NotShown {
            return;
        }
        self.lock().push((ev.time.clone(), Input::Log(ev.clone())));
    }

    /// Queue what one tick of one agent produced (telemetry items and turn edges).
    pub(crate) fn push_outcome(&self, agent: &str, out: &TurnOutcome) {
        if !self.on || (out.tele.is_empty() && out.edges.is_empty()) {
            return;
        }
        let mut q = self.lock();
        for rec in &out.tele {
            let t = rec.timed.t.clone().unwrap_or_else(now_iso);
            q.push((
                t,
                Input::Tele {
                    agent: agent.to_owned(),
                    rec: rec.clone(),
                },
            ));
        }
        for e in &out.edges {
            let at = match e {
                TurnEdge::Start { at, .. } | TurnEdge::End { at, .. } => at.clone(),
            };
            q.push((
                at,
                Input::Edge {
                    agent: agent.to_owned(),
                    edge: e.clone(),
                    quiet: out.quiet_mode,
                },
            ));
        }
    }

    pub(crate) fn drain(&self) -> Vec<(String, Input)> {
        let mut v = std::mem::take(&mut *self.lock());
        v.sort_by(|a, b| a.0.cmp(&b.0)); // stable: ties keep the order they were queued
        v
    }

    /// Close what an earlier run left open (and write the `app-closed` gap) before a page is
    /// read, so a restart shows the gap without waiting for the agent's next record (M12-2).
    pub(crate) fn prepare_agent(&mut self, agent: &str, ctx: &Ctx) -> Written {
        let mut out = Written::default();
        let a = self.agents.entry(agent.to_owned()).or_default();
        let mut w = Writer {
            ctx,
            out: &mut out,
            failed_now: false,
        };
        a.ensure_loaded(&mut w, &now_iso());
        out
    }

    /// Write the inputs of one agent. `ctx` comes from the floor.
    pub(crate) fn write_agent(
        &mut self,
        agent: &str,
        ctx: &Ctx,
        items: Vec<(String, Item<'_>)>,
    ) -> Written {
        let mut out = Written::default();
        let (epoch, from) = (self.off_epoch, self.off_from.clone());
        let a = self.agents.entry(agent.to_owned()).or_default();
        let mut w = Writer {
            ctx,
            out: &mut out,
            failed_now: false,
        };
        for (i, (t, item)) in items.into_iter().enumerate() {
            if i == 0 {
                a.ensure_loaded(&mut w, &t);
                a.note_off_gap(&mut w, &t, epoch, from.as_deref());
            }
            match item {
                Item::Tele(rec) => a.observe_tele(&mut w, rec),
                Item::Edge(e, quiet) => a.observe_edge(&mut w, e, quiet),
                Item::Mapped(m) => a.observe_mapped(&mut w, &t, m),
            }
        }
        if !w.failed_now {
            a.write_failed = false;
        }
        out
    }
}

impl Floor {
    /// Queue a tick's telemetry and edges (called from `finish_turn_effects`).
    pub(crate) fn activity_observe(&self, agent: &str, out: &TurnOutcome) {
        self.activity.push_outcome(agent, out);
    }

    /// Write everything queued since the last tick, once, in time order (F20.5a).
    pub(crate) fn flush_activity(&mut self) {
        let on = self.settings.activity_on;
        self.activity.set_on(on);
        let inputs = self.activity.drain();
        if !on || inputs.is_empty() {
            self.emit_activity_new();
            return;
        }
        // Split by agent, keeping time order.
        let mut per: Vec<(String, Vec<(String, Item<'_>)>)> = vec![];
        let mut slot: HashMap<String, usize> = HashMap::new();
        for (t, input) in &inputs {
            match input {
                Input::Tele { agent, rec } => add(&mut per, &mut slot, agent, t, Item::Tele(rec)),
                Input::Edge { agent, edge, quiet } => {
                    add(&mut per, &mut slot, agent, t, Item::Edge(edge, *quiet))
                }
                Input::Log(ev) => {
                    for m in map_log(ev) {
                        let agent = m.agent.clone();
                        add(&mut per, &mut slot, &agent, t, Item::Mapped(m));
                    }
                }
            }
        }
        // The delivery of a failed queue item is logged twice (`queue-fail`, then `submit`):
        // keep the first of each item per flush.
        for (_, items) in &mut per {
            dedupe_failed_deliveries(items);
        }
        let mut errors: Vec<(String, String)> = vec![];
        for (agent, items) in per {
            if self.teardowns.is_tearing_down(&agent) {
                continue;
            }
            let Some(rec) = self.registry.get(&agent).cloned() else {
                continue;
            };
            let ctx = Ctx {
                layout: self.layout.agent(&agent),
                cwd: rec.cwd.clone(),
                max_input: self.settings.activity_input_chars.max(1),
                max_bytes: self.activity.max_bytes,
                hooks: self.provider_for(&rec.provider).uses_telemetry(),
            };
            let written = self.activity.write_agent(&agent, &ctx, items);
            if let Some(e) = written.error {
                errors.push((agent.clone(), e));
            }
            if self.activity.watched.contains(&agent) && !written.changed.is_empty() {
                self.activity
                    .fresh
                    .entry(agent.clone())
                    .or_default()
                    .extend(written.changed);
            }
        }
        for (agent, e) in errors {
            self.fault(
                "activity.write",
                Some(&agent),
                format!("cannot write the activity log: {e}"),
            );
        }
        self.emit_activity_new();
    }

    /// One `ActivityNew` per watched agent that changed this tick (F20.5b).
    fn emit_activity_new(&mut self) {
        let fresh = std::mem::take(&mut self.activity.fresh);
        for (agent, entries) in fresh {
            if entries.is_empty() || !self.activity.watched.contains(&agent) {
                continue;
            }
            self.emit(EngineEvent::ActivityNew { agent, entries });
        }
    }
}

/// A search of all files of one agent, running on a helper thread.
struct SearchJob {
    agent: String,
    query: String,
    rx: std::sync::mpsc::Receiver<(Vec<Entry>, bool)>,
}

impl Floor {
    /// `ActivityLoad`: a page from disk. The queue is written first so the page is current.
    pub(crate) fn activity_load(&mut self, agent: &str, before: Option<u64>, limit: usize) {
        let Some(rec) = self.registry.get(agent).cloned() else {
            self.fault("floor.unknown_agent", None, format!("no agent {agent}"));
            return;
        };
        self.flush_activity();
        if self.activity.is_on() {
            let ctx = Ctx {
                layout: self.layout.agent(agent),
                cwd: rec.cwd.clone(),
                max_input: self.settings.activity_input_chars.max(1),
                max_bytes: self.activity.max_bytes,
                hooks: self.provider_for(&rec.provider).uses_telemetry(),
            };
            let written = self.activity.prepare_agent(agent, &ctx);
            if let Some(e) = written.error {
                self.fault(
                    "activity.write",
                    Some(agent),
                    format!("cannot write the activity log: {e}"),
                );
            }
        }
        self.activity.watched.insert(agent.to_owned());
        let limit = if limit == 0 { act::PAGE_LIMIT } else { limit };
        let page = act::load_page(&self.layout.agent(agent), before, limit);
        let partial = !self.provider_for(&rec.provider).uses_telemetry();
        self.emit(EngineEvent::Activity {
            agent: agent.to_owned(),
            page: crate::api::ActivityPage {
                entries: page.entries,
                has_older: page.has_older,
                partial,
                on: self.activity.is_on(),
            },
        });
    }

    /// `ActivitySearch`: start the scan on a helper thread; a newer search of the same agent
    /// replaces the older one.
    pub(crate) fn activity_search(
        &mut self,
        agent: &str,
        text: String,
        kinds: Vec<act::EntryKind>,
        failed_only: bool,
        limit: usize,
    ) {
        if self.registry.get(agent).is_none() {
            self.fault("floor.unknown_agent", None, format!("no agent {agent}"));
            return;
        }
        self.flush_activity();
        self.activity.searches.retain(|j| j.agent != agent);
        let layout = self.layout.agent(agent);
        let query = text.clone();
        let q = act::Query {
            text,
            kinds,
            failed_only,
            limit,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // harmless: the floor may have closed before the scan ended
            let _ = tx.send(act::search(&layout, &q));
        });
        self.activity.searches.push(SearchJob {
            agent: agent.to_owned(),
            query,
            rx,
        });
    }

    /// Hand finished searches to the UI (the `poll_login` pattern).
    pub(crate) fn poll_activity_search(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let mut i = 0;
        while i < self.activity.searches.len() {
            match self.activity.searches[i].rx.try_recv() {
                Ok((entries, more)) => {
                    let job = self.activity.searches.remove(i);
                    self.emit(EngineEvent::ActivityFound {
                        agent: job.agent,
                        query: job.query,
                        entries,
                        more,
                    });
                }
                Err(TryRecvError::Empty) => i += 1,
                Err(TryRecvError::Disconnected) => {
                    self.activity.searches.remove(i);
                }
            }
        }
    }

    /// `SetActivity`: the floor setting, saved at once.
    pub(crate) fn set_activity(&mut self, on: bool) {
        if self.settings.activity_on == on {
            return;
        }
        self.settings.activity_on = on;
        self.activity.set_on(on);
        if let Err(e) = self.settings.save(&self.layout) {
            self.fault(
                "floor.settings_save",
                None,
                format!("cannot save settings: {e}"),
            );
        }
        self.log(
            EventKind::Settings,
            None,
            json!({ "key": "activityOn", "value": on }),
        );
    }
}

type PerAgent<'a> = Vec<(String, Vec<(String, Item<'a>)>)>;

fn add<'a>(
    per: &mut PerAgent<'a>,
    slot: &mut HashMap<String, usize>,
    agent: &str,
    t: &str,
    item: Item<'a>,
) {
    let i = *slot.entry(agent.to_owned()).or_insert_with(|| {
        per.push((agent.to_owned(), vec![]));
        per.len() - 1
    });
    per[i].1.push((t.to_owned(), item));
}

fn dedupe_failed_deliveries(items: &mut Vec<(String, Item<'_>)>) {
    let mut seen: HashSet<String> = HashSet::new();
    items.retain(|(_, it)| {
        let Item::Mapped(m) = it else {
            return true;
        };
        if m.kind != act::kind::DELIVERY {
            return true;
        }
        let failed = m
            .fields
            .iter()
            .any(|(k, v)| *k == "outcome" && v == "failed");
        let item = m
            .fields
            .iter()
            .find(|(k, _)| *k == "item")
            .and_then(|(_, v)| v.as_str())
            .map(str::to_owned);
        match (failed, item) {
            (true, Some(i)) => seen.insert(i),
            _ => true,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{ClaudeProvider, Provider};
    use am_core::activity::{Detail, EntryKind};
    use am_core::layout::FloorLayout;
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    fn tmp() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "am-engine-act-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    struct Rig {
        dir: PathBuf,
        layout: AgentLayout,
        act: Activity,
        hooks: bool,
        max_bytes: u64,
    }

    impl Rig {
        fn new() -> Self {
            let dir = tmp();
            let layout = FloorLayout::new(&dir).agent("a");
            Rig {
                dir,
                layout,
                act: Activity::new(true),
                hooks: true,
                max_bytes: act::ROTATE_BYTES,
            }
        }
        fn ctx(&self) -> Ctx {
            Ctx {
                layout: self.layout.clone(),
                cwd: self.dir.clone(),
                max_input: 2000,
                max_bytes: self.max_bytes,
                hooks: self.hooks,
            }
        }
        fn write(&mut self, items: Vec<(String, Item<'_>)>) -> Written {
            let ctx = self.ctx();
            self.act.write_agent("a", &ctx, items)
        }
        fn entries(&self) -> Vec<Entry> {
            act::load_page(&self.layout, None, 5000).entries
        }
        fn raw(&self) -> String {
            act::files_newest_first(&self.layout)
                .iter()
                .map(|p| std::fs::read_to_string(p).unwrap_or_default())
                .collect()
        }
    }

    fn rec(ev: &str, t: &str, payload: Value, flight: Option<FlightInfo>) -> TeleRec {
        let line = json!({ "ev": ev, "t": t, "payload": payload }).to_string();
        TeleRec {
            timed: ClaudeProvider::default()
                .parse_telemetry_timed(&line)
                .expect(ev),
            flight,
        }
    }

    fn at(i: u32) -> String {
        format!("2026-11-17T10:00:{:02}.{:03}Z", i / 1000, i % 1000)
    }

    fn items(recs: &[TeleRec]) -> Vec<(String, Item<'_>)> {
        recs.iter()
            .map(|r| (r.timed.t.clone().unwrap(), Item::Tele(r)))
            .collect()
    }

    fn flight() -> FlightInfo {
        FlightInfo {
            item: "q1".into(),
            source: "user",
            kind: "prompt",
            mode: "idle",
        }
    }

    fn tool<'a>(e: &'a [Entry], name: &str) -> &'a Entry {
        e.iter()
            .find(|x| matches!(&x.detail, Detail::Tool { tool, .. } if tool == name))
            .unwrap_or_else(|| panic!("no {name} entry in {e:?}"))
    }

    // ---- turns and tool calls (F20.1b-d, F20.3a) ----

    #[test]
    fn a_hook_turn_becomes_a_turn_with_paired_tool_calls() {
        let mut r = Rig::new();
        let recs = [
            rec(
                "UserPromptSubmit",
                &at(0),
                json!({"prompt":"do it"}),
                Some(flight()),
            ),
            rec(
                "PreToolUse",
                &at(100),
                json!({"tool_name":"Read","tool_use_id":"c1","tool_input":{"file_path":"a.rs"}}),
                None,
            ),
            rec(
                "PostToolUse",
                &at(350),
                json!({"tool_name":"Read","tool_use_id":"c1","tool_response":{"ok":1}}),
                None,
            ),
            rec(
                "PreToolUse",
                &at(400),
                json!({"tool_name":"Bash","tool_use_id":"c2","tool_input":{"command":"cargo test"}}),
                None,
            ),
            rec(
                "PostToolUseFailure",
                &at(900),
                json!({"tool_name":"Bash","tool_use_id":"c2","error":"exit 101"}),
                None,
            ),
            rec("Stop", &at(1200), json!({}), None),
        ];
        let w = r.write(items(&recs));
        assert!(w.error.is_none());
        let e = r.entries();
        assert_eq!(e.len(), 3, "{e:?}");
        assert!(
            matches!(&e[0].detail, Detail::Turn { by: Some(b), item: Some(i), source: Some(s), mode: Some(m), prompt: Some(p), end: Some(en), tools: 2, failed: 1, .. }
            if b == "queue" && i == "q1" && s == "user" && m == "idle" && p == "do it" && en == "stop")
        );
        assert_eq!(e[0].ms, Some(1200));
        assert_eq!(e[0].src, "hook");
        assert_eq!(e[0].time, at(0), "the hook time, not the tick time");
        let read = tool(&e, "Read");
        assert_eq!(
            (read.ok, read.ms, read.running),
            (Some(true), Some(250), false)
        );
        assert!(matches!(&read.detail, Detail::Tool { input, .. } if input == "a.rs"));
        let bash = tool(&e, "Bash");
        assert_eq!(bash.ok, Some(false));
        assert!(
            matches!(&bash.detail, Detail::Tool { error: Some(x), interrupt: false, .. } if x == "exit 101")
        );
        assert!(e.iter().all(|x| x.turn == Some(1)));
        // the open tab gets: turn start, 2 tool starts, 2 tool ends, the turn end
        assert_eq!(w.changed.len(), 6);
    }

    #[test]
    fn a_turn_typed_in_the_terminal_says_typed() {
        let mut r = Rig::new();
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({"prompt":"hi"}), None),
            rec("Stop", &at(10), json!({}), None),
        ];
        r.write(items(&recs));
        assert!(matches!(&r.entries()[0].detail, Detail::Turn { by: Some(b), .. } if b == "typed"));
    }

    #[test]
    fn a_running_turn_and_call_show_as_running_and_close_later() {
        let mut r = Rig::new();
        let first = [
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec(
                "PreToolUse",
                &at(5),
                json!({"tool_name":"Bash","tool_use_id":"c1","tool_input":{"command":"sleep 9"}}),
                None,
            ),
        ];
        r.write(items(&first));
        let e = r.entries();
        assert!(e.iter().all(|x| x.running), "{e:?}");
        let second = [
            rec(
                "PostToolUse",
                &at(900),
                json!({"tool_name":"Bash","tool_use_id":"c1","tool_response":{}}),
                None,
            ),
            rec("Stop", &at(950), json!({}), None),
        ];
        let w = r.write(items(&second));
        let e = r.entries();
        assert!(e.iter().all(|x| !x.running));
        assert!(
            w.changed.iter().all(|x| !x.running),
            "the tab gets the closed entries"
        );
        assert_eq!(w.changed.len(), 2);
    }

    #[test]
    fn parallel_calls_pair_by_call_id_and_fall_back_to_the_tool_name() {
        let mut r = Rig::new();
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec(
                "PreToolUse",
                &at(10),
                json!({"tool_name":"Read","tool_use_id":"A","tool_input":{"file_path":"one"}}),
                None,
            ),
            rec(
                "PreToolUse",
                &at(20),
                json!({"tool_name":"Read","tool_use_id":"B","tool_input":{"file_path":"two"}}),
                None,
            ),
            rec(
                "PostToolUseFailure",
                &at(30),
                json!({"tool_name":"Read","tool_use_id":"B","error":"nope"}),
                None,
            ),
            rec(
                "PostToolUse",
                &at(40),
                json!({"tool_name":"Read","tool_use_id":"A","tool_response":{}}),
                None,
            ),
            rec(
                "PreToolUse",
                &at(50),
                json!({"tool_name":"Grep","tool_input":{"pattern":"x"}}),
                None,
            ),
            rec(
                "PreToolUse",
                &at(60),
                json!({"tool_name":"Grep","tool_input":{"pattern":"y"}}),
                None,
            ),
            rec(
                "PostToolUse",
                &at(70),
                json!({"tool_name":"Grep","tool_response":{}}),
                None,
            ),
            rec(
                "PostToolUseFailure",
                &at(80),
                json!({"tool_name":"Grep","error":"bad"}),
                None,
            ),
            rec("Stop", &at(90), json!({}), None),
        ];
        r.write(items(&recs));
        let e = r.entries();
        let named = |n: &str| -> Vec<Entry> {
            e.iter()
                .filter(|x| matches!(&x.detail, Detail::Tool { tool, .. } if tool == n))
                .cloned()
                .collect()
        };
        let reads = named("Read");
        assert_eq!(
            (reads[0].ok, reads[1].ok),
            (Some(true), Some(false)),
            "A ok, B failed"
        );
        assert_eq!((reads[0].ms, reads[1].ms), (Some(30), Some(10)));
        let greps = named("Grep");
        assert_eq!(
            (greps[0].ok, greps[1].ok),
            (Some(true), Some(false)),
            "oldest first"
        );
    }

    #[test]
    fn a_call_from_a_sub_agent_lands_in_the_same_turn() {
        let mut r = Rig::new();
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec(
                "PreToolUse",
                &at(5),
                json!({"tool_name":"Task","tool_use_id":"t","tool_input":{"description":"scan repo","prompt":"long"}}),
                None,
            ),
            rec(
                "PreToolUse",
                &at(6),
                json!({"tool_name":"Grep","tool_use_id":"g","tool_input":{"pattern":"x"}}),
                None,
            ),
            rec(
                "PostToolUse",
                &at(7),
                json!({"tool_name":"Grep","tool_use_id":"g","tool_response":{}}),
                None,
            ),
            rec(
                "PostToolUse",
                &at(8),
                json!({"tool_name":"Task","tool_use_id":"t","tool_response":{}}),
                None,
            ),
            rec("Stop", &at(9), json!({}), None),
        ];
        r.write(items(&recs));
        let e = r.entries();
        assert!(
            matches!(&tool(&e, "Task").detail, Detail::Tool { input, .. } if input == "scan repo")
        );
        assert!(e.iter().all(|x| x.turn == Some(1)));
        assert!(matches!(&e[0].detail, Detail::Turn { tools: 2, .. }));
    }

    #[test]
    fn an_interrupted_call_is_marked_interrupted_not_failed() {
        let mut r = Rig::new();
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec(
                "PreToolUse",
                &at(5),
                json!({"tool_name":"Bash","tool_use_id":"c","tool_input":{"command":"x"}}),
                None,
            ),
            rec(
                "PostToolUseFailure",
                &at(50),
                json!({"tool_name":"Bash","tool_use_id":"c","is_interrupt":true,"error":"interrupted"}),
                None,
            ),
            rec("Stop", &at(60), json!({}), None),
        ];
        r.write(items(&recs));
        let e = r.entries();
        let b = tool(&e, "Bash");
        assert_eq!(b.ok, None);
        assert!(!b.is_failed());
        assert!(matches!(
            &b.detail,
            Detail::Tool {
                interrupt: true,
                ..
            }
        ));
        assert!(matches!(&e[0].detail, Detail::Turn { failed: 0, .. }));
    }

    #[test]
    fn a_new_prompt_while_a_turn_is_open_closes_the_old_turn_as_unknown() {
        let mut r = Rig::new();
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({"prompt":"one"}), None),
            rec(
                "PreToolUse",
                &at(5),
                json!({"tool_name":"Bash","tool_input":{"command":"x"}}),
                None,
            ),
            rec("UserPromptSubmit", &at(500), json!({"prompt":"two"}), None),
            rec("Stop", &at(600), json!({}), None),
        ];
        r.write(items(&recs));
        let e = r.entries();
        let turns: Vec<&Entry> = e.iter().filter(|x| x.kind == EntryKind::Turn).collect();
        assert_eq!(turns.len(), 2);
        assert!(matches!(&turns[0].detail, Detail::Turn { end: Some(x), .. } if x == "unknown"));
        assert_eq!(tool(&e, "Bash").ok, None);
        assert!(matches!(&turns[1].detail, Detail::Turn { end: Some(x), .. } if x == "stop"));
    }

    #[test]
    fn interrupt_and_exit_edges_close_the_turn() {
        for end in ["interrupted", "exit"] {
            let mut r = Rig::new();
            let recs = [
                rec("UserPromptSubmit", &at(0), json!({}), None),
                rec(
                    "PreToolUse",
                    &at(5),
                    json!({"tool_name":"Bash","tool_input":{"command":"x"}}),
                    None,
                ),
            ];
            let mut it = items(&recs);
            let edge = TurnEdge::End { at: at(800), end };
            it.push((at(800), Item::Edge(&edge, false)));
            r.write(it);
            let e = r.entries();
            assert!(
                matches!(&e[0].detail, Detail::Turn { end: Some(x), .. } if x == end),
                "{e:?}"
            );
            assert_eq!(tool(&e, "Bash").ok, None);
            assert!(e.iter().all(|x| !x.running));
        }
    }

    #[test]
    fn an_end_edge_with_no_open_turn_writes_no_turn() {
        let mut r = Rig::new();
        let edge = TurnEdge::End {
            at: at(1),
            end: "exit",
        };
        r.write(vec![(at(1), Item::Edge(&edge, false))]);
        assert!(r.entries().iter().all(|e| e.kind != EntryKind::Turn));
    }

    #[test]
    fn tokens_of_a_turn_use_the_counted_rule() {
        let mut r = Rig::new();
        let status = |t: &str, inp: u64, out: u64| {
            rec(
                "statusline",
                t,
                json!({"context_window":{"current_usage":{
                "input_tokens": inp, "cache_creation_input_tokens": 0,
                "cache_read_input_tokens": 500, "output_tokens": out}}}),
                None,
            )
        };
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({}), None),
            status(&at(10), 100, 5),
            status(&at(20), 100, 40), // same call: only the output grows
            status(&at(30), 120, 10), // a new call: input + output
            rec("Stop", &at(40), json!({}), None),
        ];
        r.write(items(&recs));
        assert!(
            matches!(&r.entries()[0].detail, Detail::Turn { tokens: Some(t), .. } if *t == 100 + 5 + 35 + 120 + 10)
        );
        // a provider with no figures: none
        let mut r2 = Rig::new();
        r2.write(items(&[
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec("Stop", &at(5), json!({}), None),
        ]));
        assert!(matches!(
            &r2.entries()[0].detail,
            Detail::Turn { tokens: None, .. }
        ));
    }

    // ---- files (F20.1g) ----

    #[test]
    fn files_show_on_the_call_and_a_failed_call_adds_none() {
        let mut r = Rig::new();
        let p = r
            .dir
            .join("src")
            .join("a.rs")
            .to_string_lossy()
            .into_owned();
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec(
                "PreToolUse",
                &at(1),
                json!({"tool_name":"Edit","tool_use_id":"e1","tool_input":{"file_path":p,"old_string":"SECRETOLD","new_string":"SECRETNEW"}}),
                None,
            ),
            rec(
                "PostToolUse",
                &at(2),
                json!({"tool_name":"Edit","tool_use_id":"e1","tool_response":{}}),
                None,
            ),
            rec(
                "PreToolUse",
                &at(3),
                json!({"tool_name":"Write","tool_use_id":"w1","tool_input":{"file_path":"b.rs","content":"BODY"}}),
                None,
            ),
            rec(
                "PostToolUseFailure",
                &at(4),
                json!({"tool_name":"Write","tool_use_id":"w1","error":"denied"}),
                None,
            ),
            rec("Stop", &at(5), json!({}), None),
        ];
        r.write(items(&recs));
        let e = r.entries();
        assert!(
            matches!(&tool(&e, "Edit").detail, Detail::Tool { files, .. } if files.len() == 1 && files[0].path == "src/a.rs" && files[0].op == "edit")
        );
        assert!(matches!(&e[0].detail, Detail::Turn { files: 1, .. }));
        let changed = act::files_changed(&e);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].path, "src/a.rs");
        let raw = r.raw();
        assert!(
            !raw.contains("SECRETOLD") && !raw.contains("SECRETNEW") && !raw.contains("BODY"),
            "{raw}"
        );
    }

    // ---- masking (F20.2e) ----

    #[test]
    fn a_registered_secret_and_the_patterns_never_reach_the_file() {
        am_core::eventlog::register_mask("zq-registered-VALUE");
        let mut r = Rig::new();
        let recs = [
            rec(
                "UserPromptSubmit",
                &at(0),
                json!({"prompt":"use zq-registered-VALUE please"}),
                None,
            ),
            rec(
                "PreToolUse",
                &at(1),
                json!({"tool_name":"Bash","tool_use_id":"c","tool_input":{"command":"curl -H 'Authorization: Bearer abc.def.ghi' --password hunter2 https://u:pw@h.io zq-registered-VALUE"}}),
                None,
            ),
            rec(
                "PostToolUseFailure",
                &at(2),
                json!({"tool_name":"Bash","tool_use_id":"c","error":"token=leakedtoken failed zq-registered-VALUE"}),
                None,
            ),
            rec("Stop", &at(3), json!({}), None),
        ];
        r.write(items(&recs));
        let raw = r.raw();
        for bad in [
            "zq-registered-VALUE",
            "abc.def.ghi",
            "hunter2",
            "u:pw",
            "leakedtoken",
        ] {
            assert!(!raw.contains(bad), "{bad} leaked: {raw}");
        }
        assert!(raw.contains("***"));
        am_core::eventlog::unregister_mask("zq-registered-VALUE");
    }

    #[test]
    fn long_input_is_cut_at_the_setting_and_marked() {
        let mut r = Rig::new();
        let long = "x".repeat(5000);
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({"prompt": long}), None),
            rec(
                "PreToolUse",
                &at(1),
                json!({"tool_name":"Bash","tool_input":{"command": long}}),
                None,
            ),
            rec("Stop", &at(2), json!({}), None),
        ];
        r.write(items(&recs));
        let e = r.entries();
        assert!(
            matches!(&tool(&e, "Bash").detail, Detail::Tool { input, cut: true, .. } if input.chars().count() == 2000)
        );
        assert!(
            matches!(&e[0].detail, Detail::Turn { prompt: Some(p), .. } if p.chars().count() == 200)
        );
    }

    // ---- screen providers, partial (F20.3b, F20.3c) ----

    #[test]
    fn a_screen_provider_gets_turns_from_edges_and_no_gap() {
        let mut r = Rig::new();
        r.hooks = false;
        let s = TurnEdge::Start {
            at: at(0),
            flight: Some(flight()),
        };
        let e = TurnEdge::End {
            at: at(2000),
            end: "stop",
        };
        r.write(vec![
            (at(0), Item::Edge(&s, true)),
            (at(2000), Item::Edge(&e, true)),
        ]);
        let got = r.entries();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].src, "screen");
        assert_eq!(got[0].ms, Some(2000));
        assert!(
            matches!(&got[0].detail, Detail::Turn { by: Some(b), end: Some(en), tools: 0, .. } if b == "queue" && en == "stop")
        );
    }

    #[test]
    fn hooks_silent_marks_one_gap_and_takes_the_turn_from_the_screen() {
        let mut r = Rig::new(); // a hook provider
        let s1 = TurnEdge::Start {
            at: at(0),
            flight: None,
        };
        let e1 = TurnEdge::End {
            at: at(100),
            end: "stop",
        };
        let s2 = TurnEdge::Start {
            at: at(200),
            flight: None,
        };
        r.write(vec![
            (at(0), Item::Edge(&s1, true)),
            (at(100), Item::Edge(&e1, true)),
            (at(200), Item::Edge(&s2, true)),
        ]);
        let got = r.entries();
        let gaps: Vec<&Entry> = got.iter().filter(|x| x.kind == EntryKind::Gap).collect();
        assert_eq!(gaps.len(), 1, "one per silent stretch: {got:?}");
        assert!(
            matches!(&gaps[0].detail, Detail::Gap { why: Some(w), .. } if w == "telemetry-lost")
        );
        assert_eq!(got.iter().filter(|x| x.kind == EntryKind::Turn).count(), 2);
        assert!(got
            .iter()
            .filter(|x| x.kind == EntryKind::Turn)
            .all(|x| x.src == "screen"));
    }

    // ---- the log tap (F20.1e, F20.1f, F20.1h) ----

    fn ev(kind: EventKind, agent: Option<&str>, data: Value) -> LogEvent {
        let mut e = LogEvent::new(kind, agent, data);
        e.time = at(5);
        e
    }

    #[test]
    fn every_event_kind_is_decided() {
        // The match in `tap_rule` is exhaustive: this lists what it decides today.
        use EventKind::*;
        let mapped = [
            Message,
            Submit,
            QueueFail,
            Breaker,
            Budget,
            Limit,
            Pause,
            Resume,
            SteerDenied,
            Spawn,
            Exit,
            Clear,
            Archive,
            Restore,
        ];
        for k in mapped {
            assert_eq!(tap_rule(k), Tap::Mapped, "{k:?}");
        }
        let log_only = [
            AppStart,
            Wake,
            TempStart,
            TempDone,
            Mission,
            Webhook,
            Slack,
            FloorOpen,
            FloorClose,
            QueueAdd,
            QueueEdit,
            QueueCancel,
            QueueMove,
            QueuePause,
            Brief,
            LoginCheck,
            Board,
            Ask,
            Answer,
            PlanRevert,
            MemoryArchive,
            Skill,
            AppStop,
            Settings,
            TrustAccepted,
            ModelMismatch,
            TempHeld,
            Steer,
            Secret,
            Connection,
            ChatPost,
            ChatAnswer,
            ChatClose,
            ChatRefused,
            Error,
            Recovery,
        ];
        for k in log_only {
            assert_eq!(tap_rule(k), Tap::NotShown, "{k:?}");
            assert!(map_log(&ev(k, Some("a"), json!({"from":"a","to":"b"}))).is_empty());
        }
        assert_eq!(
            mapped.len() + log_only.len(),
            50,
            "a kind was added to EventKind: decide it in tap_rule and list it here"
        );
    }

    fn mapped(e: LogEvent) -> Vec<(String, &'static str, Value)> {
        map_log(&e)
            .into_iter()
            .map(|m| {
                (
                    m.agent,
                    m.kind,
                    Value::Object(
                        m.fields
                            .into_iter()
                            .map(|(k, v)| (k.to_owned(), v))
                            .collect(),
                    ),
                )
            })
            .collect()
    }

    #[test]
    fn a_message_gives_an_out_record_for_the_sender_and_an_in_record_for_the_receiver() {
        let m = mapped(ev(
            EventKind::Message,
            Some("a"),
            json!({"id":"m1","from":"a","to":"b","act":"request","subject":"Do X","work":"AMN-1"}),
        ));
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].0.as_str(), m[0].1), ("a", "msg-out"));
        assert_eq!(m[0].2["to"], "b");
        assert_eq!((m[1].0.as_str(), m[1].1), ("b", "msg-in"));
        assert_eq!(m[1].2["from"], "a");
        assert_eq!(m[1].2["work"], "AMN-1");
        // refused: only on the sender, with the reason
        let f = mapped(ev(
            EventKind::Message,
            Some("a"),
            json!({"failed":true,"file":"x.json","reason":"no such agent"}),
        ));
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].0.as_str(), f[0].1), ("a", "msg-out"));
        assert_eq!(f[0].2["failed"], "no such agent");
    }

    #[test]
    fn deliveries_come_from_submit_and_a_failed_one_is_written_once() {
        let ok = mapped(ev(
            EventKind::Submit,
            Some("a"),
            json!({"source":"user","kind":"prompt","proof":"hook","outcome":"ok","ms":120,"item":"q1","steer":null}),
        ));
        assert_eq!(ok[0].1, "delivery");
        assert_eq!(ok[0].2["outcome"], "delivered");
        assert_eq!(ok[0].2["mode"], "idle");
        assert_eq!(ok[0].2["proof"], "hook");
        let steer = mapped(ev(
            EventKind::Submit,
            Some("a"),
            json!({"source":"user","kind":"prompt","proof":"screen","outcome":"ok","ms":1,"item":"q2","steer":"join"}),
        ));
        assert_eq!(steer[0].2["mode"], "now");
        // queue-fail + submit(failed) for one item: one record
        let mut r = Rig::new();
        let mut v = vec![];
        for e in [
            ev(
                EventKind::QueueFail,
                Some("a"),
                json!({"item":"q9","reason":"no proof","delivery":"idle"}),
            ),
            ev(
                EventKind::Submit,
                Some("a"),
                json!({"source":"user","kind":"prompt","proof":null,"outcome":"failed","reason":"no proof","ms":9,"item":"q9"}),
            ),
        ] {
            for m in map_log(&e) {
                v.push((at(5), Item::Mapped(m)));
            }
        }
        dedupe_failed_deliveries(&mut v);
        r.write(v);
        let d: Vec<Entry> = r
            .entries()
            .into_iter()
            .filter(|x| x.kind == EntryKind::Delivery)
            .collect();
        assert_eq!(d.len(), 1);
        assert!(d[0].is_failed());
        assert!(
            matches!(&d[0].detail, Detail::Delivery { error: Some(e), proof: Some(p), .. } if e == "no proof" && p == "none")
        );
    }

    #[test]
    fn guardrail_and_session_events_map_to_records() {
        let g = |k, d| mapped(ev(k, Some("a"), d)).remove(0);
        let b = g(
            EventKind::Breaker,
            json!({"rule":"storm","level":"steer","detail":"8 errors"}),
        );
        assert_eq!(b.1, "guard");
        assert_eq!(
            (
                b.2["what"].as_str(),
                b.2["level"].as_str(),
                b.2["rule"].as_str()
            ),
            (Some("breaker"), Some("steer"), Some("storm"))
        );
        let sd = g(
            EventKind::Breaker,
            json!({"action":"step-down","from":"steer","to":"none"}),
        );
        assert_eq!(sd.2["rule"], "step-down");
        assert_eq!(
            g(
                EventKind::Budget,
                json!({"scope":"agent","level":"pause","used":10,"limit":5})
            )
            .2["what"],
            "budget"
        );
        assert_eq!(
            g(EventKind::Pause, json!({"reason":"budget","detail":"x"})).2["what"],
            "pause"
        );
        assert_eq!(
            g(EventKind::Resume, json!({"reason":"budget"})).2["what"],
            "resume"
        );
        assert_eq!(
            g(
                EventKind::SteerDenied,
                json!({"from":"a","to":"b","subject":"s"})
            )
            .2["what"],
            "steer-denied"
        );
        assert_eq!(
            g(
                EventKind::Limit,
                json!({"provider":"claude","status":"error"})
            )
            .2["what"],
            "limit"
        );
        assert_eq!(
            g(EventKind::Spawn, json!({"resume":false})).2["what"],
            "start"
        );
        assert_eq!(
            g(EventKind::Spawn, json!({"resume":true})).2["what"],
            "resume"
        );
        let x = g(EventKind::Exit, json!({"code":1}));
        assert_eq!((x.1, x.2["what"].as_str()), ("session", Some("exit")));
        assert_eq!(
            g(EventKind::Clear, json!({"method":"inject"})).2["what"],
            "clear"
        );
        assert!(mapped(ev(EventKind::Clear, Some("a"), json!({"stage":"summary"}))).is_empty());
        assert_eq!(g(EventKind::Archive, json!({})).2["what"], "archive");
        assert_eq!(g(EventKind::Restore, json!({})).2["what"], "restore");
        // an event with no agent (a floor-wide budget warning) has nobody to show it to
        assert!(mapped(ev(EventKind::Budget, None, json!({"scope":"floor"}))).is_empty());
    }

    #[test]
    fn a_message_is_not_doubled_when_logged_twice() {
        let mut r = Rig::new();
        let m = |t: &str| {
            let e = ev(
                EventKind::Message,
                Some("b"),
                json!({"id":"m1","from":"b","to":"a","act":"note","subject":"s"}),
            );
            let mut x = map_log(&e);
            let item = x.remove(1);
            (t.to_owned(), Item::Mapped(item))
        };
        r.write(vec![m(&at(1)), m(&at(2))]);
        assert_eq!(r.entries().len(), 1);
    }

    #[test]
    fn the_tap_queues_only_mapped_kinds_and_only_when_on() {
        let a = Activity::new(true);
        a.push_log(&ev(EventKind::QueueAdd, Some("a"), json!({})));
        assert!(a.drain().is_empty());
        a.push_log(&ev(EventKind::Pause, Some("a"), json!({"reason":"x"})));
        assert_eq!(a.drain().len(), 1);
        let off = Activity::new(false);
        off.push_log(&ev(EventKind::Pause, Some("a"), json!({"reason":"x"})));
        assert!(off.drain().is_empty());
    }

    // ---- restart, gaps, switch (F20.4c, F20.4f) ----

    #[test]
    fn prepare_closes_open_entries_and_writes_the_gap_without_any_new_input() {
        // M12-2: the Activity tab reads the page after a restart before the agent writes again.
        let mut r = Rig::new();
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec(
                "PreToolUse",
                &at(10),
                json!({"tool_name":"Bash","tool_input":{"command":"x"}}),
                None,
            ),
        ];
        r.write(items(&recs));
        assert!(r.entries().iter().any(|x| x.running));
        r.act = Activity::new(true); // the app restarts
        let ctx = r.ctx();
        r.act.prepare_agent("a", &ctx);
        let e = r.entries();
        assert!(e.iter().all(|x| !x.running), "{e:?}");
        assert!(matches!(&e[0].detail, Detail::Turn { end: Some(x), .. } if x == "unknown"));
        let gaps = e.iter().filter(|x| x.kind == EntryKind::Gap).count();
        assert_eq!(gaps, 1, "{e:?}");
        // a second call (the tab opened again) adds nothing
        r.act.prepare_agent("a", &ctx);
        assert_eq!(r.entries().len(), e.len());
    }

    #[test]
    fn after_a_restart_open_entries_are_closed_once_and_a_gap_marks_the_time() {
        let mut r = Rig::new();
        let recs = [
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec(
                "PreToolUse",
                &at(10),
                json!({"tool_name":"Bash","tool_input":{"command":"x"}}),
                None,
            ),
        ];
        r.write(items(&recs));
        let before = r.entries();
        assert_eq!(before.len(), 2);
        let last_seq = before.last().unwrap().seq;
        // the app restarts: a new Activity reads the file
        r.act = Activity::new(true);
        let next = [
            rec(
                "UserPromptSubmit",
                &at(5000),
                json!({"prompt":"again"}),
                None,
            ),
            rec("Stop", &at(5100), json!({}), None),
        ];
        r.write(items(&next));
        let e = r.entries();
        assert_eq!(e.len(), 4, "old turn, old tool, gap, new turn: {e:?}");
        assert!(e.iter().all(|x| !x.running));
        assert!(matches!(&e[0].detail, Detail::Turn { end: Some(x), .. } if x == "unknown"));
        assert_eq!(e[1].ok, None);
        let gap = e.iter().find(|x| x.kind == EntryKind::Gap).unwrap();
        assert!(
            matches!(&gap.detail, Detail::Gap { why: Some(w), from: Some(_), to: Some(_) } if w == "app-closed")
        );
        assert!(gap.seq > last_seq);
        let new_turn = e
            .iter()
            .filter(|x| x.kind == EntryKind::Turn)
            .next_back()
            .unwrap();
        assert_eq!(new_turn.turn, Some(2), "the counter continues");
        // seq values never repeat
        let mut seqs: Vec<u64> = act::read_tail_records(&r.layout.activity(), 1 << 20)
            .iter()
            .map(|x| x.seq)
            .collect();
        let n = seqs.len();
        seqs.sort_unstable();
        seqs.dedup();
        assert_eq!(seqs.len(), n);
        // a second flush in the same run adds no second gap
        r.write(items(&[rec(
            "UserPromptSubmit",
            &at(6000),
            json!({}),
            None,
        )]));
        assert_eq!(
            r.entries()
                .iter()
                .filter(|x| x.kind == EntryKind::Gap)
                .count(),
            1
        );
    }

    #[test]
    fn a_torn_last_line_does_not_swallow_the_first_new_record() {
        let mut r = Rig::new();
        r.write(items(&[
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec("Stop", &at(5), json!({}), None),
        ]));
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(r.layout.activity())
                .unwrap();
            f.write_all(b"{\"v\":1,\"seq\":99,\"t\":\"20").unwrap();
        }
        r.act = Activity::new(true);
        r.write(items(&[rec(
            "UserPromptSubmit",
            &at(9000),
            json!({}),
            None,
        )]));
        let e = r.entries();
        assert!(
            e.iter()
                .any(|x| x.kind == EntryKind::Turn && x.turn == Some(2)),
            "{e:?}"
        );
    }

    #[test]
    fn switching_the_log_back_on_writes_an_off_gap() {
        let mut r = Rig::new();
        r.write(items(&[
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec("Stop", &at(5), json!({}), None),
        ]));
        r.act.set_on(false);
        assert!(!r.act.is_on());
        r.act.set_on(true);
        r.write(items(&[rec("UserPromptSubmit", &at(900), json!({}), None)]));
        let e = r.entries();
        let gap = e.iter().find(|x| x.kind == EntryKind::Gap).expect("gap");
        assert!(matches!(&gap.detail, Detail::Gap { why: Some(w), .. } if w == "off"));
        // only once
        r.write(items(&[rec("Stop", &at(950), json!({}), None)]));
        assert_eq!(
            r.entries()
                .iter()
                .filter(|x| x.kind == EntryKind::Gap)
                .count(),
            1
        );
    }

    // ---- storage (F20.4b, F20.5a) ----

    #[test]
    fn the_file_rotates_at_the_cap_and_seq_continues() {
        let mut r = Rig::new();
        r.max_bytes = 600;
        for i in 0..30u32 {
            let recs = [
                rec("UserPromptSubmit", &at(i * 10), json!({"prompt":"p"}), None),
                rec("Stop", &at(i * 10 + 5), json!({}), None),
            ];
            r.write(items(&recs));
        }
        assert!(r.layout.activity_old(1).exists());
        assert!(!r.layout.activity_old(4).exists());
        let e = r.entries();
        let seqs: Vec<u64> = e.iter().map(|x| x.seq).collect();
        assert!(seqs.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(act::tail_state(&r.layout).turn, 30);
    }

    #[test]
    fn a_write_failure_is_reported_once_and_the_rest_goes_on() {
        let mut r = Rig::new();
        // a folder where the file should be: every append fails
        std::fs::create_dir_all(r.layout.activity()).unwrap();
        let w1 = r.write(items(&[
            rec("UserPromptSubmit", &at(0), json!({}), None),
            rec("Stop", &at(5), json!({}), None),
        ]));
        assert!(w1.error.is_some(), "the first failure is reported");
        let w2 = r.write(items(&[rec("UserPromptSubmit", &at(10), json!({}), None)]));
        assert!(w2.error.is_none(), "not again for the same agent");
        // the agent state in memory still moves on
        assert!(r.act.agents["a"].open_turn.is_some());
        // the disk recovers
        std::fs::remove_dir_all(r.layout.activity()).unwrap();
        let w3 = r.write(items(&[rec("Stop", &at(20), json!({}), None)]));
        assert!(w3.error.is_none());
        assert!(!r.act.agents["a"].write_failed);
    }

    #[test]
    fn a_session_hook_other_than_start_resume_clear_is_kept() {
        let mut r = Rig::new();
        r.write(items(&[
            rec("SessionStart", &at(0), json!({"source":"startup"}), None),
            rec("SessionStart", &at(1), json!({"source":"compact"}), None),
        ]));
        let e = r.entries();
        assert_eq!(e.len(), 1);
        assert!(matches!(&e[0].detail, Detail::Session { detail: Some(d), .. } if d == "compact"));
    }
}
