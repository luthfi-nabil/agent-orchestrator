//! `log.jsonl`: one JSON object per line (plan.md section 2.5).

use crate::error::Result;
use crate::layout::FloorLayout;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventKind {
    AppStart,
    Spawn,
    Exit,
    Message,
    Wake,
    Clear,
    Breaker,
    Budget,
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
    Submit,
    Brief,
    LoginCheck,
    /// A ticket key was assigned, a card was created or moved by the user, an assignee restored.
    Board,
    /// An agent asked the user a question (`humanQA`).
    Ask,
    /// The user answered a question.
    Answer,
    /// An edit of `board.md` by someone other than the orchestrator was reverted.
    PlanRevert,
    /// Notes or handoff sections moved to the archive (memory cap, 12-section handoff).
    MemoryArchive,
    /// A skill was installed or removed.
    Skill,
    AppStop,
    Settings,
    Archive,
    Restore,
    /// An archived agent was removed for good: record and folder deleted (milestone 18).
    Remove,
    TrustAccepted,
    /// The model the CLI really runs differs from the configured one (agent, configured,
    /// detected, source).
    ModelMismatch,
    TempHeld,
    QueueFail,
    Pause,
    Resume,
    Limit,
    /// A Steer (forced message) was typed or failed (milestone 6, F16.7).
    Steer,
    /// A Steer from an agent other than the orchestrator was delivered as a normal message.
    SteerDenied,
    /// A secret was saved, deleted or used by an agent; the name only (milestone 8).
    Secret,
    /// A connection request was applied, refused or denied; the floor copy was restored.
    Connection,
    /// A post was added to the chat (milestone 7): from, to, tag, attachment count, thread.
    ChatPost,
    /// A question was answered: the post and where (`card` or `chat`).
    ChatAnswer,
    /// A question without a card was closed or dismissed.
    ChatClose,
    /// A chat post or an agent post to the user was refused, with the reason.
    ChatRefused,
    /// An engine error with its code (milestone 9). Group "app".
    Error,
    /// One step of the recovery pass after a crash or a kill (milestone 9). Group "app".
    Recovery,
    /// A recording started (milestone 10). Group "meeting": the kinds down to `VoiceInput`.
    MeetingStart,
    MeetingStop,
    /// The final pass finished: segments, seconds, model, language, dropped lines.
    MeetingTranscribed,
    /// The notes step ended: `ok` or the reason.
    MeetingNotes,
    /// A proposed card was created from the notes.
    MeetingCard,
    MeetingFailed,
    /// A speech model download: name, state, bytes. Never a URL with secrets.
    ModelDownload,
    /// One voice input: seconds, characters, language, milliseconds. Never the text.
    VoiceInput,
    /// The meeting assistant started (agent, provider, model). Group "meeting" (milestone 11).
    AssistStart,
    AssistStop,
    /// A suggestion was shown: seq, kind, cards. Never its text.
    AssistSuggestion,
    /// The assistant stalled: the reason.
    AssistStalled,
    /// The assistant was cleared and briefed again.
    AssistRefresh,
    /// The live text is this many seconds behind.
    LiveBehind,
    /// User cancelled a running turn (M23a).
    Cancel,
    /// Project workflow file (AGENTS.md / CLAUDE.md) scan, dismiss, or save (M24a).
    Workflow,
    /// Product Requirements Document (PRD) create, save, metadata, delete, or composer pref (M25).
    Prd,
    /// An agent was put to sleep (M23b/M23c).
    Sleep,
    /// An agent's job or the orchestrator was handed off (M23b/M23d).
    Handoff,
}

impl EventKind {
    /// True for the kinds of the "meeting" group of the event log (milestone 10).
    pub fn is_meeting_group(self) -> bool {
        matches!(
            self,
            EventKind::MeetingStart
                | EventKind::MeetingStop
                | EventKind::MeetingTranscribed
                | EventKind::MeetingNotes
                | EventKind::MeetingCard
                | EventKind::MeetingFailed
                | EventKind::ModelDownload
                | EventKind::VoiceInput
                | EventKind::AssistStart
                | EventKind::AssistStop
                | EventKind::AssistSuggestion
                | EventKind::AssistStalled
                | EventKind::AssistRefresh
                | EventKind::LiveBehind
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogEvent {
    pub time: String,
    pub kind: EventKind,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub data: Value,
}

impl LogEvent {
    pub fn new(kind: EventKind, agent: Option<&str>, data: Value) -> Self {
        Self {
            time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            kind,
            agent: agent.map(str::to_owned),
            data,
        }
    }
}

/// `log.jsonl` becomes `log.1.jsonl` at this size (plan 3.9).
pub const ROTATE_BYTES: u64 = 10 * 1024 * 1024;
/// Rotated files kept besides the current one.
pub const KEEP_OLD: usize = 3;

/// Values that must never reach a log line (secrets, from milestone 6). Process wide, like the
/// writer it belongs to; empty until something registers a value.
static MASKS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Register a value to be replaced by `***` in every field of every line written from now on.
pub fn register_mask(value: &str) {
    if value.is_empty() {
        return;
    }
    let mut m = MASKS.lock().unwrap_or_else(|e| e.into_inner());
    if !m.iter().any(|v| v == value) {
        m.push(value.to_owned());
    }
}

/// Forget a registered value (the secret was deleted).
pub fn unregister_mask(value: &str) {
    MASKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|v| v != value);
}

/// `s` with every registered secret value replaced by `***` (the app log uses this).
pub fn mask_text(s: &str) -> String {
    let masks = MASKS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    mask_str(s, &masks)
}

fn mask_str(s: &str, masks: &[String]) -> String {
    let mut out = s.to_owned();
    for m in masks {
        if out.contains(m.as_str()) {
            out = out.replace(m.as_str(), "***");
        }
    }
    out
}

fn mask_value(v: &mut Value, masks: &[String]) {
    match v {
        Value::String(s) => *s = mask_str(s, masks),
        Value::Array(a) => a.iter_mut().for_each(|x| mask_value(x, masks)),
        Value::Object(o) => {
            let old = std::mem::take(o);
            for (k, mut x) in old {
                mask_value(&mut x, masks);
                o.insert(mask_str(&k, masks), x);
            }
        }
        _ => {}
    }
}

/// A copy of the event with every registered value replaced, in any string field or key.
pub fn masked(ev: &LogEvent) -> LogEvent {
    let masks = MASKS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if masks.is_empty() {
        return ev.clone();
    }
    let mut out = ev.clone();
    out.time = mask_str(&out.time, &masks);
    out.agent = out.agent.map(|a| mask_str(&a, &masks));
    mask_value(&mut out.data, &masks);
    out
}

pub fn append(layout: &FloorLayout, ev: &LogEvent) -> Result<()> {
    append_rotating(layout, ev, ROTATE_BYTES)
}

/// [`append`] with a chosen size limit (tests use a small one).
pub fn append_rotating(layout: &FloorLayout, ev: &LogEvent, max_bytes: u64) -> Result<()> {
    let ev = masked(ev);
    let line = serde_json::to_string(&ev).unwrap_or_else(|_| json!({}).to_string());
    crate::fsutil::append_rotating(&layout.log(), &line, max_bytes, KEEP_OLD)
}

fn read_file(p: &std::path::Path) -> Result<Vec<LogEvent>> {
    if !p.exists() {
        return Ok(vec![]);
    }
    let s = std::fs::read_to_string(p).map_err(|e| crate::Error::io(p, e))?;
    Ok(s.lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect())
}

/// The current file only.
pub fn read_all(layout: &FloorLayout) -> Result<Vec<LogEvent>> {
    read_file(&layout.log())
}

/// Every kept file, oldest event first (older files, then the current one).
pub fn read_all_files(layout: &FloorLayout) -> Result<Vec<LogEvent>> {
    let mut out = vec![];
    for n in (1..=KEEP_OLD).rev() {
        out.extend(read_file(&layout.log_old(n))?);
    }
    out.extend(read_file(&layout.log())?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_and_read() {
        let d = crate::testutil::tempdir();
        let l = FloorLayout::new(&d);
        append(
            &l,
            &LogEvent::new(EventKind::AppStart, None, json!({"v":1})),
        )
        .unwrap();
        append(
            &l,
            &LogEvent::new(EventKind::TempStart, Some("t1"), json!({})),
        )
        .unwrap();
        let all = read_all(&l).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].kind, EventKind::AppStart);
        assert_eq!(all[1].agent.as_deref(), Some("t1"));
        let raw = std::fs::read_to_string(l.log()).unwrap();
        assert!(raw.contains("\"kind\":\"temp-start\""));
    }

    #[test]
    fn rotates_at_the_limit_and_keeps_three_older_files() {
        let d = crate::testutil::tempdir();
        let l = FloorLayout::new(&d);
        let ev = |i: u32| LogEvent::new(EventKind::Message, Some("a"), json!({ "n": i }));
        // A tiny limit: each line is about 100 bytes, so every 2 lines rotate.
        for i in 0..20 {
            append_rotating(&l, &ev(i), 200).unwrap();
        }
        assert!(l.log().exists() && l.log_old(1).exists());
        assert!(l.log_old(2).exists() && l.log_old(3).exists());
        assert!(!l.log_old(4).exists(), "only 3 older files are kept");
        let all = read_all_files(&l).unwrap();
        // oldest first, and the newest event is last
        assert_eq!(all.last().unwrap().data["n"], 19);
        let ns: Vec<i64> = all.iter().map(|e| e.data["n"].as_i64().unwrap()).collect();
        assert!(ns.windows(2).all(|w| w[0] < w[1]), "order kept: {ns:?}");
        assert!(ns.len() < 20, "the oldest files were dropped");
    }

    #[test]
    fn registered_values_never_reach_a_line() {
        let d = crate::testutil::tempdir();
        let l = FloorLayout::new(&d);
        register_mask("s3cr3t-VALUE");
        append(
            &l,
            &LogEvent::new(
                EventKind::Message,
                Some("agent-s3cr3t-VALUE"),
                json!({ "body": "token=s3cr3t-VALUE ok", "nested": { "k": ["x s3cr3t-VALUE"] }, "s3cr3t-VALUE": 1 }),
            ),
        )
        .unwrap();
        let raw = std::fs::read_to_string(l.log()).unwrap();
        assert!(!raw.contains("s3cr3t-VALUE"), "{raw}");
        assert!(raw.contains("token=*** ok"));
        unregister_mask("s3cr3t-VALUE");
    }

    #[test]
    fn sleep_wake_and_handoff_serialize_in_kebab_case() {
        assert_eq!(
            serde_json::to_string(&EventKind::Sleep).unwrap(),
            "\"sleep\""
        );
        assert_eq!(serde_json::to_string(&EventKind::Wake).unwrap(), "\"wake\"");
        assert_eq!(
            serde_json::to_string(&EventKind::Handoff).unwrap(),
            "\"handoff\""
        );
    }
}
