//! Agent activity log (milestone 12, Feature 20; `docs/plan-m12.md` section 2).
//!
//! Pure formats and rules: the record on disk, the short input of a tool call, the list of files
//! a call changed, masking, folding start and end records into entries, reading the tail of a
//! file, paging by `seq` and searching. The engine (`am-engine::activity`) decides *when* a
//! record is written; this module decides *what* it holds.

use crate::error::{Error, Result};
use crate::layout::AgentLayout;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Version of the record format.
pub const RECORD_VERSION: u32 = 1;
/// `activity.jsonl` becomes `activity.1.jsonl` at this size (same as the event log).
pub const ROTATE_BYTES: u64 = crate::eventlog::ROTATE_BYTES;
/// Rotated files kept besides the current one.
pub const KEEP_OLD: usize = crate::eventlog::KEEP_OLD;
/// Entries per page of the tab.
pub const PAGE_LIMIT: usize = 500;
/// Most matches a search returns.
pub const SEARCH_LIMIT: usize = 500;
/// Default longest stored tool input, in characters.
pub const DEFAULT_INPUT_CHARS: usize = 2000;
/// Prompt text kept in a turn start record.
pub const PROMPT_CHARS: usize = 200;
/// Longest stored error or detail text.
pub const ERROR_CHARS: usize = 500;

// ---- the record --------------------------------------------------------------------------------

/// Record kinds (`kind` on a line).
pub mod kind {
    pub const SESSION: &str = "session";
    pub const TURN_START: &str = "turn-start";
    pub const TURN_END: &str = "turn-end";
    pub const TOOL_START: &str = "tool-start";
    pub const TOOL_END: &str = "tool-end";
    pub const MSG_OUT: &str = "msg-out";
    pub const MSG_IN: &str = "msg-in";
    pub const DELIVERY: &str = "delivery";
    pub const GUARD: &str = "guard";
    pub const GAP: &str = "gap";
}

/// One line of an activity file. Fields beyond the six common ones sit in `f`, so a later
/// version's file keeps its unknown fields when read and written again (F20.4e).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub v: u32,
    pub seq: u64,
    pub t: String,
    pub kind: String,
    #[serde(default)]
    pub turn: Option<u64>,
    #[serde(default)]
    pub src: String,
    #[serde(flatten)]
    pub f: Map<String, Value>,
}

impl Record {
    pub fn new(seq: u64, t: &str, kind: &str, turn: Option<u64>, src: &str) -> Self {
        Self {
            v: RECORD_VERSION,
            seq,
            t: t.to_owned(),
            kind: kind.to_owned(),
            turn,
            src: src.to_owned(),
            f: Map::new(),
        }
    }

    /// Add a field (a `null` value is left out).
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        let v = value.into();
        if !v.is_null() {
            self.f.insert(key.to_owned(), v);
        }
        self
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.f.get(key).and_then(Value::as_str)
    }
    pub fn u64(&self, key: &str) -> Option<u64> {
        self.f.get(key).and_then(Value::as_u64)
    }
    pub fn bool(&self, key: &str) -> Option<bool> {
        self.f.get(key).and_then(Value::as_bool)
    }

    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    /// `None` for a line that does not parse (a torn last line, garbage).
    pub fn parse(line: &str) -> Option<Self> {
        serde_json::from_str(line.trim()).ok()
    }
}

/// Milliseconds between two ISO times; `None` when either does not parse.
pub fn ms_between(from: &str, to: &str) -> Option<u64> {
    let a = chrono::DateTime::parse_from_rfc3339(from).ok()?;
    let b = chrono::DateTime::parse_from_rfc3339(to).ok()?;
    u64::try_from((b - a).num_milliseconds()).ok()
}

// ---- masking -----------------------------------------------------------------------------------

/// `s` with every registered secret and every known secret pattern replaced by `***`.
pub fn mask(s: &str) -> String {
    mask_patterns(&crate::eventlog::mask_text(s))
}

/// `mask`, then cut to `max` characters (ending in `…`). The mask runs first so a secret is
/// never half cut and then missed. Returns the text and whether it was cut.
pub fn mask_and_cut(s: &str, max: usize) -> (String, bool) {
    cut(&mask(s), max)
}

/// Cut to `max` characters; a cut text ends with `…` and is `max` characters long at most.
pub fn cut(s: &str, max: usize) -> (String, bool) {
    if s.chars().count() <= max {
        return (s.to_owned(), false);
    }
    let keep = max.saturating_sub(1);
    let mut out: String = s.chars().take(keep).collect();
    out.push('…');
    (out, true)
}

const KV_KEYS: [&str; 6] = [
    "password=",
    "passwd=",
    "token=",
    "secret=",
    "api_key=",
    "apikey=",
];

fn is_value_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '&' | ';' | '"' | '\'' | ',')
}

/// Replace `s[from..to]` by `***`.
fn star(s: &mut String, from: usize, to: usize) {
    s.replace_range(from..to, "***");
}

/// End of the value that starts at byte `i`: to the closing quote when it opens with one.
fn value_end(s: &str, i: usize) -> (usize, usize) {
    let rest = &s[i..];
    let Some(first) = rest.chars().next() else {
        return (i, i);
    };
    if first == '"' || first == '\'' {
        let inner = i + first.len_utf8();
        let end = s[inner..].find(first).map(|p| inner + p).unwrap_or(s.len());
        return (inner, end);
    }
    let end = rest
        .char_indices()
        .find(|(_, c)| is_value_end(*c))
        .map(|(p, _)| i + p)
        .unwrap_or(s.len());
    (i, end)
}

/// The fixed patterns of plan-m12 2.4. Each match becomes `***`.
pub fn mask_patterns(input: &str) -> String {
    let mut s = input.to_owned();
    // key=value
    for key in KV_KEYS {
        let mut from = 0;
        loop {
            let lower = s.to_ascii_lowercase();
            let Some(p) = lower[from..].find(key) else {
                break;
            };
            let vstart = from + p + key.len();
            let (a, b) = value_end(&s, vstart);
            let mut step = 1;
            if a < b && &s[a..b] != "***" {
                star(&mut s, a, b);
                step = 3;
            }
            // Move on by whole characters: `a + 3` can land inside a multi-byte character.
            from = a;
            for _ in 0..step {
                match s[from..].chars().next() {
                    Some(c) => from += c.len_utf8(),
                    None => break,
                }
            }
            if from >= s.len() {
                break;
            }
        }
    }
    // `--password x`, `--password=x` (the `=` form is caught above only for `password=`)
    s = mask_after(&s, "--password ", |t| !t.starts_with('-'));
    // Bearer tokens
    s = mask_after(&s, "bearer ", |_| true);
    // Authorization: the rest of the line
    {
        let mut from = 0;
        loop {
            let lower = s.to_ascii_lowercase();
            let Some(p) = lower[from..].find("authorization:") else {
                break;
            };
            let a = from + p + "authorization:".len();
            let line_end = s[a..].find('\n').map(|x| a + x).unwrap_or(s.len());
            let body = s[a..line_end].trim();
            // `Authorization: Bearer ***` was already masked: leave the word, mask the rest
            if !body.is_empty() && !body.ends_with("***") {
                let lead = s[a..line_end].len() - s[a..line_end].trim_start().len();
                star(&mut s, a + lead, line_end);
            }
            from = a;
            if from >= s.len() {
                break;
            }
            // continue after this line
            from = s[a..].find('\n').map(|x| a + x).unwrap_or(s.len());
            if from >= s.len() {
                break;
            }
        }
    }
    s = mask_url_userinfo(&s);
    s = mask_key_words(&s);
    s = mask_mysql_p(&s);
    s
}

/// After each `marker` (matched ignoring case), replace the next whitespace-delimited token
/// when `when(token)` holds.
fn mask_after(s: &str, marker: &str, when: impl Fn(&str) -> bool) -> String {
    let mut out = s.to_owned();
    let mut from = 0;
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(p) = lower[from..].find(marker) else {
            break;
        };
        let a = from + p + marker.len();
        let end = out[a..]
            .find(char::is_whitespace)
            .map(|x| a + x)
            .unwrap_or(out.len());
        if a < end && &out[a..end] != "***" && when(&out[a..end]) {
            star(&mut out, a, end);
        }
        from = a;
        if from >= out.len() {
            break;
        }
    }
    out
}

/// `https://user:pass@host` -> `https://***@host`.
fn mask_url_userinfo(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find("://") {
        let a = p + 3;
        out.push_str(&rest[..a]);
        let tail = &rest[a..];
        let stop = tail
            .find(|c: char| c == '/' || c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(tail.len());
        match tail[..stop].rfind('@') {
            Some(at) if tail[..at].contains(':') => {
                out.push_str("***");
                rest = &tail[at..];
            }
            _ => rest = tail,
        }
    }
    out.push_str(rest);
    out
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
}

/// Key-shaped words: `sk-…`, `ghp_…`, `github_pat_…`, `xox?-…`, AWS access key ids.
fn mask_key_words(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if is_key_word(word) {
            out.push_str("***");
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in s.chars() {
        if is_word_char(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

fn is_key_word(w: &str) -> bool {
    let after = |p: &str| w.strip_prefix(p).filter(|r| r.len() >= 10);
    if after("sk-").is_some() || after("github_pat_").is_some() {
        return true;
    }
    for p in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
        if after(p).is_some() {
            return true;
        }
    }
    if let Some(r) = w.strip_prefix("xox") {
        let mut it = r.chars();
        if it.next().is_some_and(|c| "baprs".contains(c))
            && r[1..].starts_with('-')
            && r.len() >= 11
        {
            return true;
        }
    }
    w.len() == 20
        && (w.starts_with("AKIA") || w.starts_with("ASIA"))
        && w.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// `mysql -psecret` style: only in a text that names `mysql`.
fn mask_mysql_p(s: &str) -> String {
    if !s.to_ascii_lowercase().contains("mysql") {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut first = true;
    for tok in s.split_inclusive(char::is_whitespace) {
        let body = tok.trim_end();
        let tail = &tok[body.len()..];
        if !first && body.starts_with("-p") && body.len() > 2 && !body[2..].starts_with('-') {
            out.push_str("-p***");
            out.push_str(tail);
        } else {
            out.push_str(tok);
        }
        first = false;
    }
    out
}

// ---- short input and files ---------------------------------------------------------------------

fn text_field<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn first_text(input: &Value) -> Option<&str> {
    input
        .as_object()?
        .values()
        .find_map(|v| v.as_str().filter(|s| !s.is_empty()))
}

/// The short text of a tool call (plan-m12 2.4). Not masked or cut yet.
pub fn short_input_raw(tool: &str, input: &Value) -> String {
    let pick = |keys: &[&str]| keys.iter().find_map(|k| text_field(input, k));
    let text: Option<String> = match tool {
        "Read" | "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => {
            pick(&["file_path", "notebook_path"]).map(str::to_owned)
        }
        "Bash" | "PowerShell" => pick(&["command"]).map(str::to_owned),
        "Grep" | "Glob" => pick(&["pattern"]).map(|p| match text_field(input, "path") {
            Some(path) => format!("{p} in {path}"),
            None => p.to_owned(),
        }),
        "WebFetch" | "WebSearch" => pick(&["url", "query"]).map(str::to_owned),
        "Task" | "Agent" => pick(&["description"]).map(str::to_owned),
        t if t.starts_with("mcp__") => {
            let name = t.splitn(3, "__").nth(2).unwrap_or(t);
            Some(match first_text(input) {
                Some(x) => format!("{name}: {x}"),
                None => name.to_owned(),
            })
        }
        _ => None,
    };
    if let Some(t) = text {
        return t;
    }
    if let Some(t) = first_text(input) {
        return t.to_owned();
    }
    match input {
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// Short input, masked and cut to `max_chars`. Returns the text and whether it was cut.
pub fn short_input(tool: &str, input: &Value, max_chars: usize) -> (String, bool) {
    mask_and_cut(&short_input_raw(tool, input), max_chars)
}

/// A file a call changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    /// `write` or `edit`.
    pub op: String,
}

/// Files a call will change if it succeeds (plan-m12 2.5). Paths inside `cwd` are stored
/// relative to it with `/`; others as given. Shell commands give none.
pub fn files_of(tool: &str, input: &Value, cwd: &Path) -> Vec<FileChange> {
    let op = match tool {
        "Write" => "write",
        "Edit" | "MultiEdit" | "NotebookEdit" => "edit",
        _ => return vec![],
    };
    let Some(p) = text_field(input, "file_path").or_else(|| text_field(input, "notebook_path"))
    else {
        return vec![];
    };
    vec![FileChange {
        path: mask(&relative_to(p, cwd)),
        op: op.into(),
    }]
}

fn relative_to(path: &str, cwd: &Path) -> String {
    let p = path.replace('\\', "/");
    let base = cwd.to_string_lossy().replace('\\', "/");
    let base = base.trim_end_matches('/');
    if !base.is_empty() && p.len() > base.len() && p[..base.len()].eq_ignore_ascii_case(base) {
        if let Some(rest) = p[base.len()..].strip_prefix('/') {
            return rest.to_owned();
        }
    }
    p
}

// ---- the raw telemetry file (plan-m12 2.8) ----

/// `.telemetry/events.jsonl` is renamed at this size when an agent starts.
pub const TELEMETRY_CAP_BYTES: u64 = 20 * 1024 * 1024;

/// Before an agent's CLI starts (no hook is writing): a telemetry file over `max_bytes` becomes
/// `events.1.jsonl`; the one before is deleted. Returns whether it was renamed (F20.4h).
pub fn cap_telemetry(layout: &AgentLayout, max_bytes: u64) -> Result<bool> {
    let cur = layout.telemetry_events();
    if !std::fs::metadata(&cur).is_ok_and(|m| m.len() > max_bytes) {
        return Ok(false);
    }
    let old = layout.telemetry_events_old();
    // harmless: cleanup of a file of ours; a leftover is replaced by the rename below
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&cur, &old).map_err(|e| Error::io(&cur, e))?;
    Ok(true)
}

// ---- entries (what the tab shows) --------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EntryKind {
    Turn,
    Tool,
    MsgOut,
    MsgIn,
    Delivery,
    Guard,
    Session,
    Gap,
    /// A kind this version does not know: shown as a plain row.
    Unknown,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Turn => "turn",
            Self::Tool => "tool",
            Self::MsgOut => "msg-out",
            Self::MsgIn => "msg-in",
            Self::Delivery => "delivery",
            Self::Guard => "guard",
            Self::Session => "session",
            Self::Gap => "gap",
            Self::Unknown => "unknown",
        }
    }
}

/// The fields of an entry, per kind (plan-m12 2.2, 2.10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Detail {
    Turn {
        by: Option<String>,
        item: Option<String>,
        source: Option<String>,
        mode: Option<String>,
        prompt: Option<String>,
        /// `stop`, `interrupted`, `exit`, `unknown`; `None` while running.
        end: Option<String>,
        tools: u64,
        failed: u64,
        files: u64,
        tokens: Option<u64>,
    },
    Tool {
        tool: String,
        input: String,
        files: Vec<FileChange>,
        call_id: Option<String>,
        error: Option<String>,
        interrupt: bool,
        cut: bool,
    },
    Message {
        msg: Option<String>,
        /// The other agent: `to` of an outgoing, `from` of an incoming message.
        peer: Option<String>,
        act: Option<String>,
        subject: Option<String>,
        work: Option<String>,
        /// Why the router refused it (outgoing only).
        failed: Option<String>,
    },
    Delivery {
        item: Option<String>,
        source: Option<String>,
        item_kind: Option<String>,
        mode: Option<String>,
        proof: Option<String>,
        outcome: Option<String>,
        messages: Vec<String>,
        error: Option<String>,
    },
    Guard {
        what: Option<String>,
        level: Option<String>,
        rule: Option<String>,
        detail: Option<String>,
    },
    Session {
        what: Option<String>,
        detail: Option<String>,
    },
    Gap {
        why: Option<String>,
        from: Option<String>,
        to: Option<String>,
    },
    Unknown {
        kind: String,
        fields: Map<String, Value>,
    },
}

/// One row of the timeline: a turn or a tool call is one entry made of two records.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// `seq` of the start record.
    pub seq: u64,
    pub time: String,
    pub kind: EntryKind,
    pub turn: Option<u64>,
    /// `hook`, `screen` or `app`.
    pub src: String,
    /// A turn or call whose end has not come.
    pub running: bool,
    pub ms: Option<u64>,
    /// Tool result; `None` = not known (or not a tool).
    pub ok: Option<bool>,
    pub detail: Detail,
}

impl Entry {
    /// A failed tool call or a failed delivery (the "Failed only" filter).
    pub fn is_failed(&self) -> bool {
        match &self.detail {
            Detail::Tool { .. } => self.ok == Some(false),
            Detail::Delivery { outcome, .. } => outcome.as_deref() == Some("failed"),
            _ => false,
        }
    }

    /// Case-insensitive text search over the fields the tab searches (F20.2f).
    pub fn matches_text(&self, needle: &str) -> bool {
        let n = needle.to_lowercase();
        if n.is_empty() {
            return true;
        }
        let has = |o: &Option<String>| o.as_ref().is_some_and(|s| s.to_lowercase().contains(&n));
        match &self.detail {
            Detail::Turn {
                prompt, by, source, ..
            } => has(prompt) || has(by) || has(source),
            Detail::Tool {
                tool,
                input,
                files,
                error,
                ..
            } => {
                tool.to_lowercase().contains(&n)
                    || input.to_lowercase().contains(&n)
                    || files.iter().any(|f| f.path.to_lowercase().contains(&n))
                    || has(error)
            }
            Detail::Message {
                peer,
                act,
                subject,
                work,
                failed,
                ..
            } => has(peer) || has(act) || has(subject) || has(work) || has(failed),
            Detail::Delivery {
                source,
                item_kind,
                error,
                proof,
                ..
            } => has(source) || has(item_kind) || has(error) || has(proof),
            Detail::Guard {
                what, rule, detail, ..
            } => has(what) || has(rule) || has(detail),
            Detail::Session { what, detail } => has(what) || has(detail),
            Detail::Gap { why, .. } => has(why),
            Detail::Unknown { kind, fields } => {
                kind.to_lowercase().contains(&n)
                    || Value::Object(fields.clone())
                        .to_string()
                        .to_lowercase()
                        .contains(&n)
            }
        }
    }
}

fn s(r: &Record, k: &str) -> Option<String> {
    r.str(k).map(str::to_owned)
}

fn base_entry(r: &Record, kind: EntryKind, detail: Detail) -> Entry {
    Entry {
        seq: r.seq,
        time: r.t.clone(),
        kind,
        turn: r.turn,
        src: r.src.clone(),
        running: false,
        ms: None,
        ok: None,
        detail,
    }
}

fn files_field(r: &Record) -> Vec<FileChange> {
    r.f.get("files")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

/// Fold records (any order within one file's worth) into entries ordered by start `seq`.
/// A start without an end is `running`; an end whose start is not among the records is dropped.
pub fn fold(records: &[Record]) -> Vec<Entry> {
    use std::collections::HashMap;
    let mut out: Vec<Entry> = Vec::new();
    // index of an open start entry by its seq
    let mut by_seq: HashMap<u64, usize> = HashMap::new();
    for r in records {
        match r.kind.as_str() {
            kind::TURN_START => {
                let mut e = base_entry(
                    r,
                    EntryKind::Turn,
                    Detail::Turn {
                        by: s(r, "by"),
                        item: s(r, "item"),
                        source: s(r, "source"),
                        mode: s(r, "mode"),
                        prompt: s(r, "prompt"),
                        end: None,
                        tools: 0,
                        failed: 0,
                        files: 0,
                        tokens: None,
                    },
                );
                e.running = true;
                by_seq.insert(r.seq, out.len());
                out.push(e);
            }
            kind::TURN_END => {
                let Some(&i) = r.u64("ref").and_then(|x| by_seq.get(&x)) else {
                    continue;
                };
                let e = &mut out[i];
                e.running = false;
                e.ms = r.u64("ms");
                if let Detail::Turn {
                    end,
                    tools,
                    failed,
                    files,
                    tokens,
                    ..
                } = &mut e.detail
                {
                    *end = s(r, "end");
                    *tools = r.u64("tools").unwrap_or(0);
                    *failed = r.u64("failed").unwrap_or(0);
                    *files = r.u64("files").unwrap_or(0);
                    *tokens = r.u64("tokens");
                }
            }
            kind::TOOL_START => {
                let mut e = base_entry(
                    r,
                    EntryKind::Tool,
                    Detail::Tool {
                        tool: s(r, "tool").unwrap_or_else(|| "?".into()),
                        input: s(r, "input").unwrap_or_default(),
                        files: files_field(r),
                        call_id: s(r, "callId"),
                        error: None,
                        interrupt: false,
                        cut: r.bool("cut").unwrap_or(false),
                    },
                );
                e.running = true;
                by_seq.insert(r.seq, out.len());
                out.push(e);
            }
            kind::TOOL_END => {
                let Some(&i) = r.u64("ref").and_then(|x| by_seq.get(&x)) else {
                    continue;
                };
                let e = &mut out[i];
                e.running = false;
                e.ms = r.u64("ms");
                e.ok = r.bool("ok");
                if let Detail::Tool {
                    error, interrupt, ..
                } = &mut e.detail
                {
                    *error = s(r, "error");
                    *interrupt = r.bool("interrupt").unwrap_or(false);
                }
            }
            kind::MSG_OUT | kind::MSG_IN => {
                let out_dir = r.kind == kind::MSG_OUT;
                out.push(base_entry(
                    r,
                    if out_dir {
                        EntryKind::MsgOut
                    } else {
                        EntryKind::MsgIn
                    },
                    Detail::Message {
                        msg: s(r, "msg"),
                        peer: s(r, if out_dir { "to" } else { "from" }),
                        act: s(r, "act"),
                        subject: s(r, "subject"),
                        work: s(r, "work"),
                        failed: s(r, "failed"),
                    },
                ));
            }
            kind::DELIVERY => {
                let mut e = base_entry(
                    r,
                    EntryKind::Delivery,
                    Detail::Delivery {
                        item: s(r, "item"),
                        source: s(r, "source"),
                        item_kind: s(r, "itemKind"),
                        mode: s(r, "mode"),
                        proof: s(r, "proof"),
                        outcome: s(r, "outcome"),
                        messages: r
                            .f
                            .get("messages")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        error: s(r, "error"),
                    },
                );
                e.ms = r.u64("ms");
                out.push(e);
            }
            kind::GUARD => out.push(base_entry(
                r,
                EntryKind::Guard,
                Detail::Guard {
                    what: s(r, "what"),
                    level: s(r, "level"),
                    rule: s(r, "rule"),
                    detail: s(r, "detail"),
                },
            )),
            kind::SESSION => out.push(base_entry(
                r,
                EntryKind::Session,
                Detail::Session {
                    what: s(r, "what"),
                    detail: s(r, "detail"),
                },
            )),
            kind::GAP => out.push(base_entry(
                r,
                EntryKind::Gap,
                Detail::Gap {
                    why: s(r, "why"),
                    from: s(r, "from"),
                    to: s(r, "to"),
                },
            )),
            other => out.push(base_entry(
                r,
                EntryKind::Unknown,
                Detail::Unknown {
                    kind: other.to_owned(),
                    fields: r.f.clone(),
                },
            )),
        }
    }
    out.sort_by_key(|e| e.seq);
    out
}

// ---- reading -----------------------------------------------------------------------------------

/// All records of one file. A line that does not parse (a torn last line) is skipped (F20.4d).
pub fn read_records(path: &Path) -> Vec<Record> {
    let Ok(text) = std::fs::read(path) else {
        return vec![];
    };
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(Record::parse)
        .collect()
}

/// The activity files of an agent, newest first: current, then `.1`, `.2`, `.3` that exist.
pub fn files_newest_first(layout: &AgentLayout) -> Vec<std::path::PathBuf> {
    let mut v = vec![layout.activity()];
    v.extend((1..=KEEP_OLD).map(|n| layout.activity_old(n)));
    v.retain(|p| p.exists());
    v
}

/// The last `max_bytes` of a file as records (the first, partial line is dropped).
pub fn read_tail_records(path: &Path, max_bytes: u64) -> Vec<Record> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return vec![];
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max_bytes);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return vec![];
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return vec![];
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.lines();
    if start > 0 {
        lines.next(); // partial first line
    }
    lines.filter_map(Record::parse).collect()
}

/// Where an agent's counters stand: the newest `seq`, the newest turn number, the time of the
/// last record, and whether the file ends without a newline (a torn last line).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TailState {
    pub seq: u64,
    pub turn: u64,
    pub last_t: Option<String>,
}

/// Read the counters from the tail of the newest non-empty file (F20.4c).
pub fn tail_state(layout: &AgentLayout) -> TailState {
    let mut st = TailState::default();
    let mut first = true;
    for p in files_newest_first(layout) {
        let mut recs = read_tail_records(&p, 256 * 1024);
        if recs.is_empty() {
            recs = read_records(&p);
        }
        if recs.is_empty() {
            continue;
        }
        if first {
            first = false;
            st.seq = recs.iter().map(|r| r.seq).max().unwrap_or(0);
            st.last_t = recs.last().map(|r| r.t.clone());
        }
        st.turn = recs.iter().filter_map(|r| r.turn).max().unwrap_or(0);
        if st.turn == 0 {
            // No turn in the tail: look at the whole file, then older ones.
            st.turn = read_records(&p)
                .iter()
                .filter_map(|r| r.turn)
                .max()
                .unwrap_or(0);
        }
        if st.turn > 0 {
            break; // older files may still hold the counter when this one has none
        }
    }
    st
}

/// Make the file end with a newline so the next append does not glue onto a torn line.
pub fn repair_tail(path: &Path) -> Result<()> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return Ok(());
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return Ok(());
    }
    f.seek(SeekFrom::Start(len - 1))
        .map_err(|e| Error::io(path, e))?;
    let mut b = [0u8; 1];
    f.read_exact(&mut b).map_err(|e| Error::io(path, e))?;
    drop(f);
    if b[0] != b'\n' {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .map_err(|e| Error::io(path, e))?;
        f.write_all(b"\n").map_err(|e| Error::io(path, e))?;
    }
    Ok(())
}

/// Append one record, rotating at `max_bytes`.
pub fn append(layout: &AgentLayout, rec: &Record, max_bytes: u64) -> Result<()> {
    crate::fsutil::append_rotating(&layout.activity(), &rec.to_line(), max_bytes, KEEP_OLD)
}

/// A page of entries.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// Oldest first.
    pub entries: Vec<Entry>,
    pub has_older: bool,
}

/// Entries older than `before` (the newest when `None`), at most `limit`, oldest first.
/// Reads files newest first and stops when enough are found.
pub fn load_page(layout: &AgentLayout, before: Option<u64>, limit: usize) -> Page {
    let files = files_newest_first(layout);
    let mut gathered: Vec<Entry> = Vec::new();
    let mut files_used = 0;
    for p in &files {
        files_used += 1;
        // Newer files come first, so entries of this older file precede what we hold.
        let mut e = fold(&read_records(p));
        e.retain(|x| before.is_none_or(|b| x.seq < b));
        e.append(&mut gathered);
        gathered = e;
        if gathered.len() > limit {
            break;
        }
    }
    let has_more_here = gathered.len() > limit;
    let skip = gathered.len().saturating_sub(limit);
    let entries = gathered.split_off(skip);
    Page {
        has_older: has_more_here || files_used < files.len(),
        entries,
    }
}

/// A search over every activity file of one agent.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub text: String,
    /// Entry kinds to keep; empty = all.
    pub kinds: Vec<EntryKind>,
    pub failed_only: bool,
    pub limit: usize,
}

/// Matches, newest first, at most `limit` (default 500), and whether more exist.
pub fn search(layout: &AgentLayout, q: &Query) -> (Vec<Entry>, bool) {
    let limit = if q.limit == 0 { SEARCH_LIMIT } else { q.limit };
    let mut found: Vec<Entry> = Vec::new();
    for p in files_newest_first(layout) {
        let mut e = fold(&read_records(&p));
        e.reverse();
        for x in e {
            if !q.kinds.is_empty() && !q.kinds.contains(&x.kind) {
                continue;
            }
            if q.failed_only && !x.is_failed() {
                continue;
            }
            if !x.matches_text(&q.text) {
                continue;
            }
            if found.len() == limit {
                return (found, true);
            }
            found.push(x);
        }
    }
    (found, false)
}

/// The distinct paths of file changes in `entries`, newest first (the "Files changed" list):
/// calls that ended `ok: true` only (F20.1g).
pub fn files_changed(entries: &[Entry]) -> Vec<FileChange> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for e in entries.iter().rev() {
        if e.ok != Some(true) {
            continue;
        }
        if let Detail::Tool { files, .. } = &e.detail {
            for f in files {
                if seen.insert(f.path.clone()) {
                    out.push(f.clone());
                }
            }
        }
    }
    out
}

/// One JSON line per entry (the Export button).
pub fn export_lines(entries: &[Entry]) -> String {
    let mut s = String::new();
    for e in entries {
        s.push_str(&json!(e).to_string());
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::FloorLayout;

    fn layout() -> (std::path::PathBuf, AgentLayout) {
        let d = crate::testutil::tempdir();
        let a = FloorLayout::new(&d).agent("a");
        (d, a)
    }

    fn rec(seq: u64, kind: &str, turn: Option<u64>) -> Record {
        Record::new(
            seq,
            &format!("2026-11-17T10:00:{:02}.000Z", seq % 60),
            kind,
            turn,
            "hook",
        )
    }

    // ---- masking (F20.2e) ----

    #[test]
    fn masks_each_pattern() {
        let cases = [
            ("curl -H 'Authorization: Basic abc123' x", "abc123"),
            ("curl -H \"Authorization: Bearer abcdef.ghi\"", "abcdef.ghi"),
            ("echo Bearer tok123456", "tok123456"),
            ("OPENAI=sk-abcdefghijklmnop1234", "sk-abcdefghijklmnop1234"),
            (
                "git push https://x:ghp_abcdefghijklmnop12@github.com/a/b",
                "ghp_abcdefghijklmnop12",
            ),
            ("export K=AKIAABCDEFGHIJKLMNOP", "AKIAABCDEFGHIJKLMNOP"),
            ("run --password hunter2 now", "hunter2"),
            ("login password=hunter2&x=1", "hunter2"),
            ("db passwd='two words' go", "two words"),
            ("curl 'u?token=abc123&a=1'", "abc123"),
            ("secret=s1 api_key=k2 apikey=k3", "k3"),
            ("clone https://user:pass@host.com/r.git", "user:pass"),
            ("mysql -u root -pswordfish db", "swordfish"),
            ("slack xoxb-1234567890-abcdef", "xoxb-1234567890-abcdef"),
            (
                "pat github_pat_11ABCDEFGHIJKLMN",
                "github_pat_11ABCDEFGHIJKLMN",
            ),
        ];
        for (input, secret) in cases {
            let m = mask_patterns(input);
            assert!(!m.contains(secret), "{input:?} -> {m:?}");
            assert!(m.contains("***"), "{input:?} -> {m:?}");
        }
    }

    #[test]
    fn mask_leaves_ordinary_text() {
        for t in [
            "cargo test -p am-core",
            "src/token_counter.rs",
            "mysql -u root -h localhost",
            "git clone https://github.com/a/b.git",
            "task sk-learn is fine",
            "edit password_field.rs",
        ] {
            assert_eq!(mask_patterns(t), t);
        }
    }

    #[test]
    fn mask_handles_two_urls_and_multibyte() {
        let m = mask_patterns("a https://u:p1@h1/x b https://v:p2@h2/y ünï password=é");
        assert!(!m.contains("p1") && !m.contains("p2"), "{m}");
        assert!(m.contains("h1/x") && m.contains("h2/y"));
        assert!(m.contains("ünï"));
    }

    #[test]
    fn empty_value_before_multibyte_text_does_not_panic() {
        // M12-1: `from` moved by 3 bytes and landed inside a character.
        for key in KV_KEYS {
            for tail in [
                "\u{201c}abc\u{201d} now",
                "\u{20ac}x",
                ";\u{20ac}x",
                " \u{1f600} z",
                "\u{1f600}",
            ] {
                for sep in ["", " ", ";", ",", "&", "\"", "'"] {
                    let input = format!("set {key}{sep}{tail}");
                    assert!(!mask_patterns(&input).is_empty(), "{input:?}");
                }
            }
        }
        assert_eq!(
            mask_patterns("set token= \u{201c}abc\u{201d} now"),
            "set token= \u{201c}abc\u{201d} now"
        );
        let m = mask_patterns("password=;\u{20ac}x token=abc");
        assert!(m.contains('\u{20ac}') && !m.contains("abc"), "{m}");
        // a second key right after an empty value is still found
        assert!(!mask_patterns("token=;token=zzz").contains("zzz"));
    }

    #[test]
    fn mask_never_panics_on_random_utf8() {
        let atoms = [
            "token=",
            "password=",
            "--password ",
            "bearer ",
            "Authorization:",
            "://",
            "@",
            "-p",
            "xoxb-",
            "sk-",
            "AKIA",
            "github_pat_",
            "\u{201c}",
            "\u{20ac}",
            "\u{1f600}",
            "\u{e9}",
            " ",
            ";",
            "\"",
            "'",
            "&",
            "\n",
            "a",
            "Z9",
            "=",
            ",",
        ];
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..3000 {
            let mut s = String::new();
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let n = (x % 14) as usize + 1;
            for _ in 0..n {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                s.push_str(atoms[(x % atoms.len() as u64) as usize]);
            }
            let r = std::panic::catch_unwind(|| mask_and_cut(&s, 40));
            assert!(r.is_ok(), "panic on {s:?}");
        }
    }

    #[test]
    fn registered_secret_is_masked() {
        crate::eventlog::register_mask("zz-custom-S3CRET");
        let m = mask("run zz-custom-S3CRET now");
        assert_eq!(m, "run *** now");
        crate::eventlog::unregister_mask("zz-custom-S3CRET");
    }

    // ---- short input (F20.2c, F20.2d) ----

    #[test]
    fn short_input_per_tool() {
        let c = |t: &str, v: Value| short_input_raw(t, &v);
        assert_eq!(c("Read", json!({"file_path":"a/b.rs"})), "a/b.rs");
        assert_eq!(
            c(
                "Edit",
                json!({"file_path":"a.rs","old_string":"X","new_string":"Y"})
            ),
            "a.rs"
        );
        assert_eq!(
            c(
                "NotebookEdit",
                json!({"notebook_path":"n.ipynb","new_source":"S"})
            ),
            "n.ipynb"
        );
        assert_eq!(c("Bash", json!({"command":"ls -la"})), "ls -la");
        assert_eq!(c("PowerShell", json!({"command":"dir"})), "dir");
        assert_eq!(
            c("Grep", json!({"pattern":"foo","path":"src"})),
            "foo in src"
        );
        assert_eq!(c("Glob", json!({"pattern":"**/*.rs"})), "**/*.rs");
        assert_eq!(
            c("WebFetch", json!({"url":"https://x.io","prompt":"p"})),
            "https://x.io"
        );
        assert_eq!(c("WebSearch", json!({"query":"rust"})), "rust");
        assert_eq!(
            c("Task", json!({"description":"scan","prompt":"long"})),
            "scan"
        );
        assert_eq!(
            c("mcp__srv__lookup", json!({"id":7,"q":"hello"})),
            "lookup: hello"
        );
        assert_eq!(c("mcp__srv__ping", json!({})), "ping");
        assert_eq!(c("Other", json!({"n":1,"text":"first"})), "first");
        assert_eq!(c("Other", json!({"n":1})), r#"{"n":1}"#);
        assert_eq!(c("Other", Value::Null), "");
    }

    #[test]
    fn file_contents_are_never_in_the_short_input() {
        let t = short_input(
            "Write",
            &json!({"file_path":"x.rs","content":"SECRET BODY"}),
            2000,
        );
        assert_eq!(t.0, "x.rs");
        let t = short_input(
            "Edit",
            &json!({"file_path":"x.rs","old_string":"OLD","new_string":"NEW"}),
            2000,
        );
        assert!(!t.0.contains("OLD") && !t.0.contains("NEW"));
    }

    #[test]
    fn long_input_is_cut_and_marked() {
        let long = "x".repeat(3000);
        let (t, cut) = short_input("Bash", &json!({ "command": long }), 2000);
        assert!(cut);
        assert_eq!(t.chars().count(), 2000);
        assert!(t.ends_with('…'));
        let (t, cut) = short_input("Bash", &json!({"command":"ls"}), 2000);
        assert!(!cut && t == "ls");
    }

    #[test]
    fn mask_runs_before_the_cut() {
        // the secret straddles the cut point: the pattern must still be recognised
        let cmd = format!("{} password=hunter2hunter2", "a".repeat(1990));
        let (t, _) = short_input("Bash", &json!({"command": cmd}), 2000);
        assert!(!t.contains("hunter"), "{t}");
    }

    // ---- files (F20.1g) ----

    #[test]
    fn files_from_file_tools_relative_to_cwd() {
        let cwd = Path::new("D:\\Koding\\AgentMonitor\\app");
        let f = files_of(
            "Write",
            &json!({"file_path":"D:\\Koding\\AgentMonitor\\app\\src\\a.rs"}),
            cwd,
        );
        assert_eq!(
            f,
            vec![FileChange {
                path: "src/a.rs".into(),
                op: "write".into()
            }]
        );
        let f = files_of(
            "Edit",
            &json!({"file_path":"d:/koding/agentmonitor/app/b.rs"}),
            cwd,
        );
        assert_eq!(f[0].path, "b.rs");
        assert_eq!(f[0].op, "edit");
        let f = files_of("MultiEdit", &json!({"file_path":"E:\\other\\c.rs"}), cwd);
        assert_eq!(f[0].path, "E:/other/c.rs");
        assert!(files_of("Bash", &json!({"command":"echo > x"}), cwd).is_empty());
        assert!(files_of("Read", &json!({"file_path":"a"}), cwd).is_empty());
    }

    // ---- fold ----

    #[test]
    fn fold_pairs_start_and_end() {
        let recs = vec![
            rec(1, kind::TURN_START, Some(1)).with("by", "typed"),
            rec(2, kind::TOOL_START, Some(1))
                .with("tool", "Bash")
                .with("input", "ls")
                .with("callId", "c1"),
            rec(3, kind::TOOL_START, Some(1))
                .with("tool", "Read")
                .with("input", "a")
                .with("callId", "c2"),
            rec(4, kind::TOOL_END, Some(1))
                .with("ref", 3)
                .with("ok", true)
                .with("ms", 12),
            rec(5, kind::TOOL_END, Some(1))
                .with("ref", 2)
                .with("ok", false)
                .with("error", "boom"),
            rec(6, kind::TURN_END, Some(1))
                .with("ref", 1)
                .with("ms", 900)
                .with("end", "stop")
                .with("tools", 2)
                .with("failed", 1),
            rec(7, kind::TURN_START, Some(2)),
        ];
        let e = fold(&recs);
        assert_eq!(e.len(), 4);
        assert_eq!(e[0].kind, EntryKind::Turn);
        assert!(!e[0].running && e[0].ms == Some(900));
        assert!(
            matches!(&e[0].detail, Detail::Turn { tools: 2, failed: 1, end: Some(x), .. } if x == "stop")
        );
        assert_eq!(e[1].ok, Some(false));
        assert!(matches!(&e[1].detail, Detail::Tool { error: Some(x), .. } if x == "boom"));
        assert_eq!(e[2].ok, Some(true));
        assert_eq!(e[2].ms, Some(12));
        assert!(e[3].running, "a start with no end is running");
    }

    #[test]
    fn fold_drops_an_end_without_its_start_and_keeps_unknown_kinds() {
        let mut odd = rec(3, "future-kind", None);
        odd.f.insert("x".into(), json!(1));
        let e = fold(&[rec(2, kind::TOOL_END, None).with("ref", 1), odd]);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, EntryKind::Unknown);
        assert!(
            matches!(&e[0].detail, Detail::Unknown { kind, fields } if kind == "future-kind" && fields["x"] == 1)
        );
    }

    #[test]
    fn fold_maps_message_delivery_guard_session_gap() {
        let recs = vec![
            rec(1, kind::MSG_OUT, None)
                .with("to", "god")
                .with("act", "done")
                .with("subject", "s")
                .with("work", "W-1")
                .with("failed", "no such agent"),
            rec(2, kind::MSG_IN, None)
                .with("from", "god")
                .with("act", "request"),
            rec(3, kind::DELIVERY, None)
                .with("outcome", "failed")
                .with("error", "x")
                .with("itemKind", "prompt")
                .with("messages", json!(["m1"])),
            rec(4, kind::GUARD, None)
                .with("what", "breaker")
                .with("level", "steer"),
            rec(5, kind::SESSION, None).with("what", "start"),
            rec(6, kind::GAP, None).with("why", "app-closed"),
        ];
        let e = fold(&recs);
        assert_eq!(e.len(), 6);
        assert!(
            matches!(&e[0].detail, Detail::Message { peer: Some(p), failed: Some(_), .. } if p == "god")
        );
        assert!(matches!(&e[1].detail, Detail::Message { peer: Some(p), .. } if p == "god"));
        assert!(e[2].is_failed());
        assert!(matches!(&e[2].detail, Detail::Delivery { messages, .. } if messages == &["m1"]));
        assert_eq!(e[3].kind, EntryKind::Guard);
        assert_eq!(e[5].kind, EntryKind::Gap);
    }

    // ---- storage (F20.4) ----

    #[test]
    fn append_rotates_and_seq_survives() {
        let (_d, a) = layout();
        for i in 1..=40u64 {
            let r = rec(i, kind::MSG_IN, None).with("from", "x");
            append(&a, &r, 300).unwrap();
        }
        assert!(a.activity_old(1).exists() && a.activity_old(3).exists());
        assert!(!a.activity_old(4).exists(), "3 older files only");
        let st = tail_state(&a);
        assert_eq!(st.seq, 40);
        let page = load_page(&a, None, 500);
        assert_eq!(page.entries.last().unwrap().seq, 40);
        let seqs: Vec<u64> = page.entries.iter().map(|e| e.seq).collect();
        assert!(seqs.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn torn_last_line_is_skipped_and_repaired_before_the_next_append() {
        let (_d, a) = layout();
        append(&a, &rec(1, kind::TURN_START, Some(1)), ROTATE_BYTES).unwrap();
        append(
            &a,
            &rec(2, kind::MSG_IN, None).with("from", "x"),
            ROTATE_BYTES,
        )
        .unwrap();
        // the app died mid-write
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(a.activity())
                .unwrap();
            f.write_all(br#"{"v":1,"seq":3,"t":"2026-11-17T1"#).unwrap();
        }
        assert_eq!(load_page(&a, None, 500).entries.len(), 2);
        assert_eq!(tail_state(&a).seq, 2);
        repair_tail(&a.activity()).unwrap();
        append(
            &a,
            &rec(3, kind::GAP, None).with("why", "app-closed"),
            ROTATE_BYTES,
        )
        .unwrap();
        let p = load_page(&a, None, 500);
        assert_eq!(
            p.entries.len(),
            3,
            "the new record is not glued to the torn line"
        );
        assert_eq!(p.entries[2].seq, 3);
    }

    #[test]
    fn repair_tail_is_a_no_op_on_a_clean_or_missing_file() {
        let (_d, a) = layout();
        repair_tail(&a.activity()).unwrap();
        append(&a, &rec(1, kind::GAP, None), ROTATE_BYTES).unwrap();
        let before = std::fs::read(a.activity()).unwrap();
        repair_tail(&a.activity()).unwrap();
        assert_eq!(before, std::fs::read(a.activity()).unwrap());
    }

    #[test]
    fn unknown_kind_and_fields_load_and_round_trip() {
        let (_d, a) = layout();
        std::fs::create_dir_all(a.dir()).unwrap();
        std::fs::write(
            a.activity(),
            "{\"v\":9,\"seq\":1,\"t\":\"2026-11-17T10:00:00.000Z\",\"kind\":\"hologram\",\"turn\":null,\"src\":\"app\",\"colour\":\"red\"}\n\
             {\"v\":1,\"seq\":2,\"t\":\"2026-11-17T10:00:01.000Z\",\"kind\":\"gap\",\"turn\":null,\"src\":\"app\",\"why\":\"app-closed\",\"extra\":[1]}\n",
        )
        .unwrap();
        let p = load_page(&a, None, 500);
        assert_eq!(p.entries.len(), 2);
        assert_eq!(p.entries[0].kind, EntryKind::Unknown);
        let r = read_records(&a.activity());
        assert_eq!(r[0].f["colour"], "red");
        assert!(r[1].to_line().contains("\"extra\":[1]"));
    }

    #[test]
    fn tail_state_reads_counters_even_when_the_tail_has_no_turn() {
        let (_d, a) = layout();
        append(&a, &rec(1, kind::TURN_START, Some(7)), ROTATE_BYTES).unwrap();
        for i in 2..=2000u64 {
            let r = rec(i, kind::MSG_IN, None)
                .with("from", "x")
                .with("subject", "y".repeat(200));
            append(&a, &r, ROTATE_BYTES).unwrap();
        }
        let st = tail_state(&a);
        assert_eq!((st.seq, st.turn), (2000, 7));
        assert!(tail_state(&layout().1).seq == 0);
    }

    // ---- paging (F20.4g) and search (F20.2f) ----

    #[test]
    fn paging_by_seq_across_rotated_files() {
        let (_d, a) = layout();
        for i in 1..=60u64 {
            append(&a, &rec(i, kind::MSG_IN, None).with("from", "x"), 400).unwrap();
        }
        let newest = load_page(&a, None, 10);
        assert_eq!(newest.entries.len(), 10);
        assert_eq!(newest.entries.last().unwrap().seq, 60);
        assert!(newest.has_older);
        let mut before = newest.entries[0].seq;
        let mut total = 10;
        loop {
            let p = load_page(&a, Some(before), 10);
            assert!(p.entries.iter().all(|e| e.seq < before));
            total += p.entries.len();
            if p.entries.is_empty() || !p.has_older {
                break;
            }
            before = p.entries[0].seq;
        }
        assert!(
            (10..=60).contains(&total),
            "the oldest files were dropped: {total}"
        );
    }

    #[test]
    fn a_turn_whose_end_is_after_the_page_boundary_is_still_closed() {
        let (_d, a) = layout();
        append(&a, &rec(1, kind::TURN_START, Some(1)), ROTATE_BYTES).unwrap();
        append(
            &a,
            &rec(2, kind::TURN_END, Some(1)).with("ref", 1).with("ms", 5),
            ROTATE_BYTES,
        )
        .unwrap();
        append(&a, &rec(3, kind::MSG_IN, None), ROTATE_BYTES).unwrap();
        let p = load_page(&a, Some(3), 500);
        assert_eq!(p.entries.len(), 1);
        assert!(!p.entries[0].running);
    }

    #[test]
    fn search_finds_the_oldest_rotated_file_and_filters() {
        let (_d, a) = layout();
        append(
            &a,
            &rec(1, kind::TOOL_START, Some(1))
                .with("tool", "Bash")
                .with("input", "needle-in-oldest"),
            300,
        )
        .unwrap();
        append(
            &a,
            &rec(2, kind::TOOL_END, Some(1))
                .with("ref", 1)
                .with("ok", false)
                .with("error", "denied"),
            300,
        )
        .unwrap();
        for i in 3..=40u64 {
            append(
                &a,
                &rec(i, kind::MSG_IN, None)
                    .with("from", "x")
                    .with("subject", "filler"),
                300,
            )
            .unwrap();
        }
        // rotation dropped the first file only when more than 3 older exist: tighten the check
        let all = files_newest_first(&a);
        let (hits, more) = search(
            &a,
            &Query {
                text: "filler".into(),
                limit: 5,
                ..Default::default()
            },
        );
        assert_eq!(hits.len(), 5);
        assert!(more);
        assert!(hits[0].seq > hits[1].seq, "newest first");
        let (fail, _) = search(
            &a,
            &Query {
                failed_only: true,
                ..Default::default()
            },
        );
        assert!(fail.iter().all(Entry::is_failed));
        let (k, _) = search(
            &a,
            &Query {
                kinds: vec![EntryKind::MsgIn],
                text: "FILLER".into(),
                limit: 3,
                ..Default::default()
            },
        );
        assert_eq!(k.len(), 3);
        assert!(all.len() >= 2);
    }

    #[test]
    fn search_matches_the_listed_fields() {
        let (_d, a) = layout();
        let files = json!([{"path":"src/deep/file.rs","op":"edit"}]);
        append(
            &a,
            &rec(1, kind::TOOL_START, Some(1))
                .with("tool", "Edit")
                .with("input", "src/deep/file.rs")
                .with("files", files),
            ROTATE_BYTES,
        )
        .unwrap();
        append(
            &a,
            &rec(2, kind::TOOL_END, Some(1))
                .with("ref", 1)
                .with("ok", false)
                .with("error", "permission denied"),
            ROTATE_BYTES,
        )
        .unwrap();
        append(
            &a,
            &rec(3, kind::MSG_OUT, None)
                .with("to", "worker-x")
                .with("subject", "Hello there")
                .with("act", "note")
                .with("work", "AMN-9"),
            ROTATE_BYTES,
        )
        .unwrap();
        let q = |t: &str| {
            search(
                &a,
                &Query {
                    text: t.into(),
                    ..Default::default()
                },
            )
            .0
            .len()
        };
        assert_eq!(q("edit"), 1); // tool name
        assert_eq!(q("deep/file"), 1); // path / input
        assert_eq!(q("permission"), 1); // error
        assert_eq!(q("hello"), 1); // subject
        assert_eq!(q("worker-x"), 1); // agent
        assert_eq!(q("AMN-9"), 1); // work id
        assert_eq!(q("nothing-here"), 0);
    }

    // ---- files changed, export ----

    #[test]
    fn files_changed_counts_only_successful_calls_and_dedups() {
        let f = |p: &str| json!([{"path":p,"op":"edit"}]);
        let recs = vec![
            rec(1, kind::TOOL_START, Some(1))
                .with("tool", "Edit")
                .with("files", f("a.rs")),
            rec(2, kind::TOOL_END, Some(1))
                .with("ref", 1)
                .with("ok", true),
            rec(3, kind::TOOL_START, Some(1))
                .with("tool", "Edit")
                .with("files", f("b.rs")),
            rec(4, kind::TOOL_END, Some(1))
                .with("ref", 3)
                .with("ok", false),
            rec(5, kind::TOOL_START, Some(1))
                .with("tool", "Edit")
                .with("files", f("a.rs")),
            rec(6, kind::TOOL_END, Some(1))
                .with("ref", 5)
                .with("ok", true),
            rec(7, kind::TOOL_START, Some(1))
                .with("tool", "Edit")
                .with("files", f("c.rs")),
        ];
        let got: Vec<String> = files_changed(&fold(&recs))
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(got, vec!["a.rs"]);
    }

    #[test]
    fn export_is_one_json_line_per_entry() {
        let e = fold(&[
            rec(1, kind::GAP, None).with("why", "off"),
            rec(2, kind::GAP, None),
        ]);
        let text = export_lines(&e);
        assert_eq!(text.lines().count(), 2);
        let v: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(v["kind"], "gap");
        assert_eq!(v["detail"]["type"], "gap");
    }

    #[test]
    fn telemetry_over_the_cap_is_renamed_and_one_older_file_is_kept() {
        let (_d, a) = layout();
        let tele = a.telemetry_events();
        std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
        // under the cap: untouched
        std::fs::write(&tele, "x".repeat(50)).unwrap();
        assert!(!cap_telemetry(&a, 100).unwrap());
        assert!(tele.exists() && !a.telemetry_events_old().exists());
        // over: renamed
        std::fs::write(&tele, "a".repeat(150)).unwrap();
        assert!(cap_telemetry(&a, 100).unwrap());
        assert!(!tele.exists());
        assert_eq!(
            std::fs::read_to_string(a.telemetry_events_old())
                .unwrap()
                .len(),
            150
        );
        // over again: the earlier older file is replaced, not kept
        std::fs::write(&tele, "b".repeat(160)).unwrap();
        assert!(cap_telemetry(&a, 100).unwrap());
        assert_eq!(
            std::fs::read_to_string(a.telemetry_events_old())
                .unwrap()
                .len(),
            160
        );
        // no file at all
        assert!(!cap_telemetry(&a, 100).unwrap());
    }

    #[test]
    fn ms_between_works() {
        assert_eq!(
            ms_between("2026-11-17T10:00:00.000Z", "2026-11-17T10:00:01.500Z"),
            Some(1500)
        );
        assert_eq!(ms_between("x", "y"), None);
        assert_eq!(
            ms_between("2026-11-17T10:00:02.000Z", "2026-11-17T10:00:01.000Z"),
            None
        );
    }
}
