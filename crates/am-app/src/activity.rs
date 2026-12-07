//! The Activity tab's data (milestone 12, Feature 20; plan-m12.md 2.10 and 2.11).
//!
//! `ActivityEntry` is the view the engine sends (one entry per turn, tool call, message,
//! delivery, guardrail event, session or gap). The UI keeps a sorted list per agent and groups
//! it by turn number. Everything here is pure so it is tested without a window.

use std::collections::{HashMap, HashSet};

/// Entries asked for per page ("Load older" asks for the next page).
pub const PAGE: usize = 500;
/// Entries held per agent in the UI.
pub const HELD_MAX: usize = 3000;
/// Characters of an input shown on a collapsed row.
pub const SHORT: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Src {
    Hook,
    Screen,
    App,
}

#[allow(dead_code)] // variants the engine mapping builds
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnBy {
    Queue,
    Typed,
    Unknown,
}

#[allow(dead_code)] // variants the engine mapping builds
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnEnd {
    Stop,
    Interrupted,
    Exit,
    Unknown,
}

impl TurnEnd {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stop => "finished",
            Self::Interrupted => "interrupted",
            Self::Exit => "agent exited",
            Self::Unknown => "end not known",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOp {
    Write,
    Edit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub op: FileOp,
}

/// Who put a turn's prompt in, as the turn row says it.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    User,
    /// Another agent (its name).
    Agent(String),
    App,
    Automation,
}

/// What an entry holds, one variant per record kind of plan-m12.md 2.2.
#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    Turn {
        n: u32,
        by: TurnBy,
        source: Option<Source>,
        /// What the prompt was, in a few words ("request INV-14").
        kind_text: String,
        steer: bool,
        prompt: Option<String>,
        /// `None` while the turn runs.
        end: Option<TurnEnd>,
        tools: u32,
        failed: u32,
        files: u32,
        tokens: Option<u64>,
    },
    Tool {
        tool: String,
        input: String,
        files: Vec<FileChange>,
        error: Option<String>,
        interrupt: bool,
        cut: bool,
    },
    MsgOut {
        msg: String,
        to: String,
        act: String,
        subject: String,
        work: String,
        failed: Option<String>,
    },
    MsgIn {
        msg: String,
        from: String,
        act: String,
        subject: String,
        work: String,
    },
    Delivery {
        item: String,
        source: Source,
        kind_text: String,
        steer: bool,
        proof: Proof,
        failed: bool,
        error: Option<String>,
        note: Option<String>,
    },
    Guard {
        what: String,
        level: String,
        rule: String,
        detail: String,
    },
    Session {
        what: String,
        detail: String,
    },
    Gap {
        why: String,
        from: String,
        to: String,
    },
    /// A record kind this version does not know: shown as a plain row.
    Unknown {
        raw: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    Hook,
    Ack,
    Screen,
    None,
}

impl Proof {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hook => "proof: hook",
            Self::Ack => "proof: .ack file",
            Self::Screen => "proof: screen",
            Self::None => "no proof",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityEntry {
    pub seq: u64,
    /// `HH:MM:SS` local display time.
    pub time: String,
    pub turn: Option<u32>,
    pub src: Src,
    pub running: bool,
    pub ms: Option<u64>,
    /// Tools only: `Some(true)` ok, `Some(false)` failed, `None` not known (or running).
    pub ok: Option<bool>,
    pub detail: Detail,
}

impl ActivityEntry {
    pub fn is_turn(&self) -> bool {
        matches!(self.detail, Detail::Turn { .. })
    }

    /// A call that failed and was not an interrupt.
    pub fn is_failed(&self) -> bool {
        match &self.detail {
            Detail::Tool { interrupt, .. } => self.ok == Some(false) && !*interrupt,
            Detail::Delivery { failed, .. } => *failed,
            Detail::MsgOut { failed, .. } => failed.is_some(),
            _ => false,
        }
    }

    /// Distinct files this call changed: only calls that ended ok count (F20.1g).
    pub fn changed_files(&self) -> &[FileChange] {
        match &self.detail {
            Detail::Tool { files, .. } if self.ok == Some(true) => files,
            _ => &[],
        }
    }

    /// The text the search box matches: input, tool name, subject, agent name, path and error.
    pub fn search_text(&self) -> String {
        match &self.detail {
            Detail::Turn {
                prompt,
                kind_text,
                source,
                ..
            } => {
                let who = match source {
                    Some(Source::Agent(a)) => a.as_str(),
                    _ => "",
                };
                format!("{} {kind_text} {who}", prompt.as_deref().unwrap_or(""))
            }
            Detail::Tool {
                tool,
                input,
                files,
                error,
                ..
            } => {
                let f: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
                format!(
                    "{tool} {input} {} {}",
                    f.join(" "),
                    error.as_deref().unwrap_or("")
                )
            }
            Detail::MsgOut {
                to,
                act,
                subject,
                work,
                failed,
                ..
            } => {
                format!(
                    "{to} {act} {work} {subject} {}",
                    failed.as_deref().unwrap_or("")
                )
            }
            Detail::MsgIn {
                from,
                act,
                subject,
                work,
                ..
            } => format!("{from} {act} {work} {subject}"),
            Detail::Delivery {
                kind_text,
                error,
                note,
                source,
                ..
            } => {
                let who = match source {
                    Source::Agent(a) => a.as_str(),
                    _ => "",
                };
                format!(
                    "{who} {kind_text} {} {}",
                    error.as_deref().unwrap_or(""),
                    note.as_deref().unwrap_or("")
                )
            }
            Detail::Guard {
                what,
                level,
                rule,
                detail,
            } => format!("{what} {level} {rule} {detail}"),
            Detail::Session { what, detail } => format!("{what} {detail}"),
            Detail::Gap { why, from, to } => format!("{why} {from} {to}"),
            Detail::Unknown { raw } => raw.clone(),
        }
    }

    /// One JSON line for the Export button.
    pub fn to_json(&self) -> String {
        use serde_json::json;
        let mut v = json!({
            "seq": self.seq,
            "time": self.time,
            "turn": self.turn,
            "running": self.running,
            "ms": self.ms,
            "ok": self.ok,
        });
        let o = v.as_object_mut().expect("object");
        match &self.detail {
            Detail::Turn {
                n,
                kind_text,
                prompt,
                end,
                tools,
                failed,
                files,
                tokens,
                ..
            } => {
                o.insert("kind".into(), "turn".into());
                o.insert("n".into(), (*n).into());
                o.insert("what".into(), kind_text.clone().into());
                o.insert("prompt".into(), json!(prompt));
                o.insert("end".into(), json!(end.map(|e| e.label())));
                o.insert("tools".into(), (*tools).into());
                o.insert("failed".into(), (*failed).into());
                o.insert("files".into(), (*files).into());
                o.insert("tokens".into(), json!(tokens));
            }
            Detail::Tool {
                tool,
                input,
                files,
                error,
                interrupt,
                cut,
            } => {
                o.insert("kind".into(), "tool".into());
                o.insert("tool".into(), tool.clone().into());
                o.insert("input".into(), input.clone().into());
                o.insert(
                    "files".into(),
                    json!(files.iter().map(|f| json!({"path": f.path, "op": if f.op == FileOp::Write { "write" } else { "edit" }})).collect::<Vec<_>>()),
                );
                o.insert("error".into(), json!(error));
                o.insert("interrupt".into(), (*interrupt).into());
                o.insert("cut".into(), (*cut).into());
            }
            Detail::MsgOut {
                msg,
                to,
                act,
                subject,
                work,
                failed,
            } => {
                o.insert("kind".into(), "msg-out".into());
                o.insert("msg".into(), json!([msg, to, act, subject, work, failed]));
            }
            Detail::MsgIn {
                msg,
                from,
                act,
                subject,
                work,
            } => {
                o.insert("kind".into(), "msg-in".into());
                o.insert("msg".into(), json!([msg, from, act, subject, work]));
            }
            Detail::Delivery {
                item,
                kind_text,
                proof,
                failed,
                error,
                ..
            } => {
                o.insert("kind".into(), "delivery".into());
                o.insert("item".into(), item.clone().into());
                o.insert("what".into(), kind_text.clone().into());
                o.insert("proof".into(), proof.label().into());
                o.insert("failed".into(), (*failed).into());
                o.insert("error".into(), json!(error));
            }
            Detail::Guard {
                what,
                level,
                rule,
                detail,
            } => {
                o.insert("kind".into(), "guard".into());
                o.insert("guard".into(), json!([what, level, rule, detail]));
            }
            Detail::Session { what, detail } => {
                o.insert("kind".into(), "session".into());
                o.insert("what".into(), what.clone().into());
                o.insert("detail".into(), detail.clone().into());
            }
            Detail::Gap { why, from, to } => {
                o.insert("kind".into(), "gap".into());
                o.insert("gap".into(), json!([why, from, to]));
            }
            Detail::Unknown { raw } => {
                o.insert("kind".into(), "unknown".into());
                o.insert("raw".into(), raw.clone().into());
            }
        }
        v.to_string()
    }
}

/// What `ActivityLoad` answers with.
#[derive(Debug, Clone, Default)]
pub struct ActivityPage {
    pub entries: Vec<ActivityEntry>,
    pub has_older: bool,
    /// The provider gives no tool calls (plan 2.6).
    pub partial: bool,
    /// The `activityOn` setting.
    pub on: bool,
}

/// The engine's answers to the Activity commands.
#[derive(Debug, Clone)]
pub enum ActivityNote {
    Page {
        agent: String,
        page: ActivityPage,
    },
    New {
        agent: String,
        entries: Vec<ActivityEntry>,
    },
    Found {
        agent: String,
        query: String,
        entries: Vec<ActivityEntry>,
        more: bool,
    },
}

/// What `ActivitySearch` asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityQuery {
    pub text: String,
    pub chips: Vec<Chip>,
    pub failed_only: bool,
    pub limit: usize,
}

/// The tab's own messages.
#[derive(Debug, Clone)]
pub enum ActivityMsg {
    Chip(Chip),
    FailedOnly(bool),
    Search(String),
    ToggleTurn(u32),
    ToggleRow(u64),
    FilesToggle,
    LoadOlder,
    /// The timeline scrolled; `true` when it is at the bottom.
    Scrolled(bool),
    JumpBottom,
    SearchAll,
    BackToTimeline,
    SetOn(bool),
    Copy(String),
    Export,
    Exported(Result<String, String>),
    /// Open the Messages tab at this message id.
    OpenMessage(String),
    OpenGuardrails,
}

/// Id of the search box, for the `/` shortcut.
pub const SEARCH_ID: &str = "activity-search";
/// Id of the timeline's scrollable, for the jump to the bottom.
pub const SCROLL_ID: &str = "activity-timeline";

// ---- filters -------------------------------------------------------------------------------

/// The filter chips, in the order of the mockup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chip {
    Turns,
    Tools,
    Messages,
    Queue,
    Files,
    Guardrails,
    Session,
}

impl Chip {
    pub const ALL: [Chip; 7] = [
        Chip::Turns,
        Chip::Tools,
        Chip::Messages,
        Chip::Queue,
        Chip::Files,
        Chip::Guardrails,
        Chip::Session,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Turns => "Turns",
            Self::Tools => "Tools",
            Self::Messages => "Messages",
            Self::Queue => "Queue",
            Self::Files => "Files",
            Self::Guardrails => "Guardrails",
            Self::Session => "Session",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::Turns => "◆",
            Self::Tools => "⚙",
            Self::Messages => "✉",
            Self::Queue => "⇣",
            Self::Files => "✎",
            Self::Guardrails => "⛨",
            Self::Session => "⏻",
        }
    }

    fn idx(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }

    /// Tools and Files need hook data (plan 2.6): off for a partial agent.
    pub fn needs_tools(self) -> bool {
        matches!(self, Self::Tools | Self::Files)
    }
}

/// Counts shown on the chips.
pub fn chip_counts(entries: &[ActivityEntry]) -> [usize; 7] {
    let mut c = [0usize; 7];
    for e in entries {
        match &e.detail {
            Detail::Turn { .. } => c[Chip::Turns.idx()] += 1,
            Detail::Tool { .. } => {
                c[Chip::Tools.idx()] += 1;
                if !e.changed_files().is_empty() {
                    c[Chip::Files.idx()] += 1;
                }
            }
            Detail::MsgOut { .. } | Detail::MsgIn { .. } => c[Chip::Messages.idx()] += 1,
            Detail::Delivery { .. } => c[Chip::Queue.idx()] += 1,
            Detail::Guard { .. } => c[Chip::Guardrails.idx()] += 1,
            Detail::Session { .. } | Detail::Gap { .. } | Detail::Unknown { .. } => {
                c[Chip::Session.idx()] += 1
            }
        }
    }
    c
}

/// One row of "Files changed".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub path: String,
    pub times: u32,
    pub last_turn: Option<u32>,
    pub last_time: String,
    pub last_seq: u64,
    pub ops: Vec<FileOp>,
}

/// Distinct paths of the loaded range, newest first (plan 2.5).
pub fn files_changed(entries: &[ActivityEntry]) -> Vec<FileRow> {
    let mut m: HashMap<String, FileRow> = HashMap::new();
    for e in entries {
        for f in e.changed_files() {
            let r = m.entry(f.path.clone()).or_insert_with(|| FileRow {
                path: f.path.clone(),
                times: 0,
                last_turn: None,
                last_time: String::new(),
                last_seq: 0,
                ops: vec![],
            });
            r.times += 1;
            if e.seq >= r.last_seq {
                r.last_seq = e.seq;
                r.last_turn = e.turn;
                r.last_time = e.time.clone();
            }
            if !r.ops.contains(&f.op) {
                r.ops.push(f.op);
            }
        }
    }
    let mut v: Vec<FileRow> = m.into_values().collect();
    v.sort_by(|a, b| b.last_seq.cmp(&a.last_seq));
    v
}

/// A turn's counts: the engine's once the turn ended, the loaded calls while it runs.
pub fn turn_counts(head: &ActivityEntry, kids: &[&ActivityEntry]) -> (u32, u32, u32) {
    if let Detail::Turn {
        tools,
        failed,
        files,
        end,
        ..
    } = &head.detail
    {
        if end.is_some() {
            return (*tools, *failed, *files);
        }
    }
    let t = kids
        .iter()
        .filter(|k| matches!(k.detail, Detail::Tool { .. }))
        .count() as u32;
    let f = kids
        .iter()
        .filter(|k| k.is_failed() && matches!(k.detail, Detail::Tool { .. }))
        .count() as u32;
    let mut paths: HashSet<&str> = HashSet::new();
    for k in kids {
        for c in k.changed_files() {
            paths.insert(c.path.as_str());
        }
    }
    (t, f, paths.len() as u32)
}

/// A block of the timeline: a turn with its entries, or one entry outside any turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Turn {
        head: usize,
        kids: Vec<usize>,
        expanded: bool,
    },
    Loose(usize),
}

/// Per-agent state of the tab (kept across tab and screen switches).
#[derive(Debug, Clone)]
pub struct AgentActivity {
    pub loaded: bool,
    pub on: bool,
    pub partial: bool,
    pub has_older: bool,
    pub loading_older: bool,
    pub entries: Vec<ActivityEntry>,
    pub chips: [bool; 7],
    pub failed_only: bool,
    pub search: String,
    /// The user's own choice per turn; unset = open only while it runs.
    pub turn_open: HashMap<u32, bool>,
    pub row_open: HashSet<u64>,
    pub files_open: bool,
    pub found: Option<Found>,
    pub searching: bool,
    pub at_bottom: bool,
    /// New entries that arrived while scrolled up ("n new").
    pub pill: usize,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Found {
    pub query: String,
    pub entries: Vec<ActivityEntry>,
    pub more: bool,
}

impl Default for AgentActivity {
    fn default() -> Self {
        Self {
            loaded: false,
            on: true,
            partial: false,
            has_older: false,
            loading_older: false,
            entries: vec![],
            chips: [true; 7],
            failed_only: false,
            search: String::new(),
            turn_open: HashMap::new(),
            row_open: HashSet::new(),
            files_open: false,
            found: None,
            searching: false,
            at_bottom: true,
            pill: 0,
            note: None,
        }
    }
}

impl AgentActivity {
    pub fn chip_on(&self, c: Chip) -> bool {
        // A partial agent has no tool calls: Tools and Files are off with a reason (F20.3d).
        self.chips[c.idx()] && !(self.partial && c.needs_tools())
    }

    pub fn toggle_chip(&mut self, c: Chip) {
        if self.partial && c.needs_tools() {
            return;
        }
        self.chips[c.idx()] = !self.chips[c.idx()];
    }

    pub fn oldest_seq(&self) -> Option<u64> {
        self.entries.first().map(|e| e.seq)
    }

    /// The answer to `ActivityLoad`: the newest page, or an older one added in front.
    pub fn apply_page(&mut self, page: ActivityPage) {
        self.on = page.on;
        self.partial = page.partial;
        self.has_older = page.has_older;
        if self.loading_older {
            self.loading_older = false;
            let mut all = page.entries;
            all.extend(std::mem::take(&mut self.entries));
            self.entries = all;
            self.sort_dedup();
            // Loading older while scrolled up drops the newest beyond the cap (plan 2.11).
            if self.entries.len() > HELD_MAX {
                self.entries.truncate(HELD_MAX);
            }
        } else {
            self.entries = page.entries;
            self.sort_dedup();
            self.pill = 0;
        }
        self.loaded = true;
    }

    /// `ActivityNew`: new entries are added, a changed one (an end closes a running entry)
    /// replaces its old version. Returns how many were not there before.
    pub fn apply_new(&mut self, new: Vec<ActivityEntry>) -> usize {
        let mut added = 0;
        for e in new {
            match self.entries.binary_search_by_key(&e.seq, |x| x.seq) {
                Ok(i) => self.entries[i] = e,
                Err(i) => {
                    self.entries.insert(i, e);
                    added += 1;
                }
            }
        }
        if self.entries.len() > HELD_MAX {
            let drop = self.entries.len() - HELD_MAX;
            self.entries.drain(..drop);
            self.has_older = true;
        }
        if !self.at_bottom {
            self.pill += added;
        }
        added
    }

    fn sort_dedup(&mut self) {
        self.entries.sort_by_key(|e| e.seq);
        self.entries.dedup_by_key(|e| e.seq);
    }

    pub fn filtering(&self) -> bool {
        self.chips.iter().any(|c| !c) || self.failed_only || !self.search.trim().is_empty()
    }

    /// Does this entry pass the chips, "Failed only" and the search text?
    pub fn matches(&self, e: &ActivityEntry) -> bool {
        let chip_ok = match &e.detail {
            Detail::Turn { .. } => self.chip_on(Chip::Turns),
            Detail::Tool { .. } => {
                self.chip_on(Chip::Tools)
                    || (self.chip_on(Chip::Files) && !e.changed_files().is_empty())
            }
            Detail::MsgOut { .. } | Detail::MsgIn { .. } => self.chip_on(Chip::Messages),
            Detail::Delivery { .. } => self.chip_on(Chip::Queue),
            Detail::Guard { .. } => self.chip_on(Chip::Guardrails),
            Detail::Session { .. } | Detail::Gap { .. } | Detail::Unknown { .. } => {
                self.chip_on(Chip::Session)
            }
        };
        let failed_ok = !self.failed_only || e.is_failed();
        chip_ok && failed_ok && self.text_ok(e)
    }

    fn text_ok(&self, e: &ActivityEntry) -> bool {
        let q = self.search.trim().to_lowercase();
        q.is_empty() || e.search_text().to_lowercase().contains(&q)
    }

    /// The timeline: entries grouped by turn number. With a filter on, a turn row stays above
    /// its matching entries (F20.2a) and is open.
    pub fn blocks(&self) -> Vec<Block> {
        let mut heads: HashMap<u32, usize> = HashMap::new();
        for (i, e) in self.entries.iter().enumerate() {
            if let Detail::Turn { n, .. } = &e.detail {
                heads.insert(*n, i);
            }
        }
        let mut kids: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, e) in self.entries.iter().enumerate() {
            if e.is_turn() {
                continue;
            }
            if let Some(n) = e.turn.filter(|n| heads.contains_key(n)) {
                kids.entry(n).or_default().push(i);
            }
        }
        let filtering = self.filtering();
        let mut out = vec![];
        for (i, e) in self.entries.iter().enumerate() {
            match &e.detail {
                Detail::Turn { n, .. } => {
                    let all = kids.remove(n).unwrap_or_default();
                    let shown: Vec<usize> = if filtering {
                        all.into_iter()
                            .filter(|k| self.matches(&self.entries[*k]))
                            .collect()
                    } else {
                        all
                    };
                    if filtering && shown.is_empty() && !self.matches(e) {
                        continue;
                    }
                    let open = if filtering && !shown.is_empty() {
                        true
                    } else {
                        self.turn_open.get(n).copied().unwrap_or(e.running)
                    };
                    out.push(Block::Turn {
                        head: i,
                        kids: shown,
                        expanded: open,
                    });
                }
                _ => {
                    let in_turn = e.turn.is_some_and(|n| heads.contains_key(&n));
                    if !in_turn && self.matches(e) {
                        out.push(Block::Loose(i));
                    }
                }
            }
        }
        out
    }

    /// The filtered entries, flat, for Export.
    pub fn export_text(&self) -> String {
        let mut s = String::new();
        let list: Vec<&ActivityEntry> = match &self.found {
            Some(f) => f.entries.iter().collect(),
            None => self
                .entries
                .iter()
                .filter(|e| !self.filtering() || self.matches(e))
                .collect(),
        };
        for e in list {
            s.push_str(&e.to_json());
            s.push('\n');
        }
        s
    }

    /// The query "Search all history" sends.
    pub fn query(&self) -> ActivityQuery {
        ActivityQuery {
            text: self.search.trim().to_string(),
            chips: Chip::ALL.into_iter().filter(|c| self.chip_on(*c)).collect(),
            failed_only: self.failed_only,
            limit: PAGE,
        }
    }

    /// Turns the screen shows with the UI's cap applied to nothing; used by tests.
    #[cfg(test)]
    pub fn turn_count(&self) -> usize {
        self.entries.iter().filter(|e| e.is_turn()).count()
    }
}

/// `1.5 s`, `2 m 03 s` (the mockup's `dur`).
pub fn fmt_ms(ms: u64) -> String {
    if ms < 60_000 {
        return format!("{:.1} s", ms as f64 / 1000.0);
    }
    let s = ms / 1000;
    let (m, r) = (s / 60, s % 60);
    if m < 60 {
        format!("{m} m {r:02} s")
    } else {
        format!("{} h {} m", m / 60, m % 60)
    }
}

/// The first `SHORT` characters of an input on one line, with `⏎` for line breaks.
pub fn short(s: &str) -> String {
    let one: String = s.replace('\n', " ⏎ ");
    if one.chars().count() > SHORT {
        let mut t: String = one.chars().take(SHORT).collect();
        t.push('…');
        t
    } else {
        one
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn tool(
        seq: u64,
        turn: Option<u32>,
        name: &str,
        input: &str,
        ok: Option<bool>,
    ) -> ActivityEntry {
        ActivityEntry {
            seq,
            time: "10:00:00".into(),
            turn,
            src: Src::Hook,
            running: false,
            ms: Some(100),
            ok,
            detail: Detail::Tool {
                tool: name.into(),
                input: input.into(),
                files: if name == "Edit" {
                    vec![FileChange {
                        path: input.into(),
                        op: FileOp::Edit,
                    }]
                } else {
                    vec![]
                },
                error: (ok == Some(false)).then(|| "boom".to_string()),
                interrupt: false,
                cut: false,
            },
        }
    }

    pub(crate) fn turn(seq: u64, n: u32, running: bool) -> ActivityEntry {
        ActivityEntry {
            seq,
            time: "10:00:00".into(),
            turn: Some(n),
            src: Src::Hook,
            running,
            ms: (!running).then_some(5000),
            ok: None,
            detail: Detail::Turn {
                n,
                by: TurnBy::Typed,
                source: None,
                kind_text: "prompt".into(),
                steer: false,
                prompt: Some("do the thing".into()),
                end: (!running).then_some(TurnEnd::Stop),
                tools: 2,
                failed: 1,
                files: 1,
                tokens: None,
            },
        }
    }

    fn msg(seq: u64) -> ActivityEntry {
        ActivityEntry {
            seq,
            time: "10:01:00".into(),
            turn: None,
            src: Src::App,
            running: false,
            ms: None,
            ok: None,
            detail: Detail::MsgIn {
                msg: "m1".into(),
                from: "lead".into(),
                act: "request".into(),
                subject: "Pagination".into(),
                work: "INV-16".into(),
            },
        }
    }

    fn sample() -> AgentActivity {
        let mut a = AgentActivity::default();
        a.apply_page(ActivityPage {
            entries: vec![
                turn(1, 1, false),
                tool(2, Some(1), "Read", "a.rs", Some(true)),
                tool(3, Some(1), "Edit", "b.rs", Some(true)),
                msg(4),
                turn(5, 2, true),
                tool(6, Some(2), "Bash", "cargo test", Some(false)),
                tool(7, Some(2), "Edit", "c.rs", Some(false)),
            ],
            has_older: true,
            partial: false,
            on: true,
        });
        a
    }

    #[test]
    fn entries_group_under_their_turn_and_only_the_running_turn_is_open() {
        let a = sample();
        let b = a.blocks();
        assert_eq!(b.len(), 3, "turn 1, loose message, turn 2");
        assert_eq!(
            b[0],
            Block::Turn {
                head: 0,
                kids: vec![1, 2],
                expanded: false
            }
        );
        assert_eq!(b[1], Block::Loose(3));
        assert_eq!(
            b[2],
            Block::Turn {
                head: 4,
                kids: vec![5, 6],
                expanded: true
            }
        );
    }

    #[test]
    fn a_turn_stays_open_or_closed_as_the_user_left_it() {
        let mut a = sample();
        a.turn_open.insert(1, true);
        a.turn_open.insert(2, false);
        let b = a.blocks();
        assert!(matches!(b[0], Block::Turn { expanded: true, .. }));
        assert!(matches!(
            b[2],
            Block::Turn {
                expanded: false,
                ..
            }
        ));
    }

    #[test]
    fn a_filter_keeps_the_turn_row_above_its_matching_entries() {
        let mut a = sample();
        a.chips[Chip::Messages.idx()] = false;
        a.search = "edit".into();
        let b = a.blocks();
        // turn 1 holds Edit b.rs; turn 2 holds Edit c.rs; the loose message is off.
        assert_eq!(b.len(), 2);
        assert_eq!(
            b[0],
            Block::Turn {
                head: 0,
                kids: vec![2],
                expanded: true
            }
        );
        assert_eq!(
            b[1],
            Block::Turn {
                head: 4,
                kids: vec![6],
                expanded: true
            }
        );
    }

    #[test]
    fn failed_only_leaves_failed_calls_and_their_turn() {
        let mut a = sample();
        a.failed_only = true;
        let b = a.blocks();
        assert_eq!(
            b,
            vec![Block::Turn {
                head: 4,
                kids: vec![5, 6],
                expanded: true
            }]
        );
    }

    #[test]
    fn an_interrupted_call_is_not_failed() {
        let mut e = tool(9, None, "Bash", "x", Some(false));
        if let Detail::Tool { interrupt, .. } = &mut e.detail {
            *interrupt = true;
        }
        assert!(!e.is_failed());
    }

    #[test]
    fn files_changed_counts_only_calls_that_ended_ok() {
        let a = sample();
        let f = files_changed(&a.entries);
        assert_eq!(f.len(), 1, "c.rs failed, so only b.rs");
        assert_eq!(f[0].path, "b.rs");
        assert_eq!(f[0].last_turn, Some(1));
        let c = chip_counts(&a.entries);
        assert_eq!(c[Chip::Files.idx()], 1);
        assert_eq!(c[Chip::Tools.idx()], 4);
    }

    #[test]
    fn a_running_turn_counts_its_loaded_calls() {
        let a = sample();
        let head = &a.entries[4];
        let kids: Vec<&ActivityEntry> = vec![&a.entries[5], &a.entries[6]];
        assert_eq!(turn_counts(head, &kids), (2, 2, 0));
        let done = &a.entries[0];
        assert_eq!(
            turn_counts(done, &[]),
            (2, 1, 1),
            "an ended turn uses the engine's counts"
        );
    }

    #[test]
    fn new_entries_are_added_and_a_changed_one_replaces_its_old_version() {
        let mut a = sample();
        let mut run = tool(8, Some(2), "Bash", "sleep", None);
        run.running = true;
        assert_eq!(a.apply_new(vec![run.clone()]), 1);
        run.running = false;
        run.ok = Some(true);
        assert_eq!(
            a.apply_new(vec![run]),
            0,
            "the end changes the row, it is not new"
        );
        assert_eq!(a.entries.len(), 8);
        assert_eq!(a.entries.last().unwrap().ok, Some(true));
    }

    #[test]
    fn the_pill_counts_new_entries_only_while_scrolled_up() {
        let mut a = sample();
        a.at_bottom = true;
        a.apply_new(vec![tool(8, Some(2), "Read", "x", Some(true))]);
        assert_eq!(a.pill, 0);
        a.at_bottom = false;
        a.apply_new(vec![
            tool(9, Some(2), "Read", "y", Some(true)),
            tool(10, Some(2), "Read", "z", Some(true)),
        ]);
        assert_eq!(a.pill, 2);
    }

    #[test]
    fn older_pages_go_in_front_and_the_cap_drops_the_newest() {
        let mut a = AgentActivity::default();
        a.apply_page(ActivityPage {
            entries: (HELD_MAX as u64..HELD_MAX as u64 + 10).map(msg).collect(),
            has_older: true,
            partial: false,
            on: true,
        });
        a.loading_older = true;
        a.apply_page(ActivityPage {
            entries: (0..HELD_MAX as u64).map(msg).collect(),
            has_older: false,
            partial: false,
            on: true,
        });
        assert_eq!(a.entries.len(), HELD_MAX);
        assert_eq!(a.entries[0].seq, 0);
        assert_eq!(a.entries.last().unwrap().seq, HELD_MAX as u64 - 1);
        assert!(!a.has_older);
    }

    #[test]
    fn appending_past_the_cap_drops_the_oldest_and_says_there_is_more() {
        let mut a = AgentActivity::default();
        a.apply_page(ActivityPage {
            entries: (0..HELD_MAX as u64).map(msg).collect(),
            has_older: false,
            partial: false,
            on: true,
        });
        a.apply_new(vec![msg(HELD_MAX as u64 + 1)]);
        assert_eq!(a.entries.len(), HELD_MAX);
        assert_eq!(a.entries[0].seq, 1);
        assert!(a.has_older);
    }

    #[test]
    fn a_partial_agent_has_the_tool_chips_off_and_they_do_not_toggle() {
        let mut a = AgentActivity {
            partial: true,
            ..Default::default()
        };
        assert!(!a.chip_on(Chip::Tools) && !a.chip_on(Chip::Files));
        a.toggle_chip(Chip::Tools);
        assert!(a.chips[Chip::Tools.idx()], "the stored choice is untouched");
        assert!(a.chip_on(Chip::Turns));
        a.toggle_chip(Chip::Turns);
        assert!(!a.chip_on(Chip::Turns));
    }

    #[test]
    fn an_unknown_entry_shows_and_filters_with_the_session_chip() {
        let mut a = sample();
        a.apply_new(vec![ActivityEntry {
            seq: 20,
            time: "10:50:02".into(),
            turn: None,
            src: Src::App,
            running: false,
            ms: None,
            ok: None,
            detail: Detail::Unknown {
                raw: "{\"kind\":\"review-note\"}".into(),
            },
        }]);
        assert!(a.blocks().contains(&Block::Loose(7)));
        a.chips[Chip::Session.idx()] = false;
        assert!(!a.blocks().contains(&Block::Loose(7)));
    }

    #[test]
    fn export_writes_one_json_line_per_filtered_entry() {
        let mut a = sample();
        a.search = "cargo".into();
        let t = a.export_text();
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines.len(), 1);
        let v: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(v["tool"], "Bash");
        assert_eq!(v["ok"], false);
    }

    #[test]
    fn search_finds_input_tool_subject_agent_path_and_error() {
        let mut a = sample();
        for (q, n) in [
            ("pagination", 1),
            ("lead", 1),
            ("boom", 2),
            ("b.rs", 1),
            ("Read", 1),
        ] {
            a.search = q.into();
            let hits = a.entries.iter().filter(|e| a.matches(e)).count();
            assert!(hits >= n, "{q}: {hits}");
        }
    }

    #[test]
    fn durations_read_like_the_mockup() {
        assert_eq!(fmt_ms(90), "0.1 s");
        assert_eq!(fmt_ms(31_200), "31.2 s");
        assert_eq!(fmt_ms(1_571_000), "26 m 11 s");
        assert_eq!(fmt_ms(3_900_000), "1 h 5 m");
        assert_eq!(short(&"x".repeat(300)).chars().count(), SHORT + 1);
        assert_eq!(short("a\nb"), "a ⏎ b");
    }
}
