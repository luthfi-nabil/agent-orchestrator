//! Meeting assist, Realtime: the formats (milestone 11, plan-m11.md 2.5 to 2.10, 2.14; task M11-B02).
//!
//! Pure and synchronous, no processes: the four line types of `suggestions.jsonl`, the outbox
//! fields `topic` and `suggestions` of a message to `meeting` with their checks, the doubles rule,
//! the digest of the floor, the "what changed" text, the update text and its cut, the rule that
//! says when an update is sent (Fast and Calm), the `live` block of `meeting.json`, the
//! "Meeting assistant" settings group of `media.json`, the shapes the UI gets, and the log data of
//! the six event kinds. The assistant's life, the live pass and the router are `am-engine`'s.
//!
//! Every struct that is stored has `serde(default)` on every field, so a file written by an older
//! or a newer version loads. No struct here holds a token, a cost or a turn count for the
//! assistant (F19.6b, decision Q24).

use crate::board::Card;
use crate::chat::{Post, Tag};
use crate::error::Result;
use crate::fleet::FleetAgent;
use crate::fsutil::append_line;
use crate::meeting::{Assist, Speaker};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

// ---- limits (plan-m11.md 2.3 to 2.7; "numbers are defaults") --------------------------------

/// Value of the agent field `duty` for the meeting assistant.
pub const DUTY_ASSIST: &str = "assist";
/// The reserved address and agent name of the meeting (messages `to: "meeting"`).
pub const MEETING_ADDRESS: &str = "meeting";
/// Longest suggestion text, with the cut mark (F19.3g).
pub const TEXT_MAX: usize = 240;
/// Longest topic line.
pub const TOPIC_MAX: usize = 160;
/// Longest quote kept with a suggestion.
pub const QUOTE_MAX: usize = 200;
/// Suggestions taken from one answer; the rest is counted and dropped.
pub const MAX_PER_ANSWER: usize = 5;
/// A suggestion equal to one shown this many seconds ago is not shown again (F19.3h).
pub const DOUBLES_WINDOW_SECS: f64 = 300.0;

/// Digest: cards in all (open ones first).
pub const DIGEST_MAX_CARDS: usize = 200;
/// Digest: cards moved to done within this many days are listed.
pub const DIGEST_DONE_DAYS: i64 = 14;
/// Digest: characters of a card's result or description.
pub const DIGEST_DETAIL_CHARS: usize = 200;
/// Digest: characters of `board.md`.
pub const DIGEST_PLAN_CHARS: usize = 3_000;
/// Digest: posts of each chat box.
pub const DIGEST_POSTS: usize = 20;
/// Digest: characters of a post.
pub const DIGEST_POST_CHARS: usize = 300;
/// Most lines of "Floor changes" in one update.
pub const MAX_CHANGES: usize = 40;
/// Most characters of the "Floor changes" part of one update.
pub const CHANGES_CHARS: usize = 1_500;
/// One update is cut at this many characters.
pub const UPDATE_MAX_CHARS: usize = 6_000;

/// Send rule: at least this many new words.
pub const SEND_MIN_WORDS: u32 = 12;
/// Send rule: seconds since the assistant's last turn ended.
pub const SEND_MIN_GAP_SECS: f64 = 10.0;
/// Send rule: the speakers have paused for this many seconds.
pub const SEND_PAUSE_SECS: f64 = 3.0;
/// Send rule: or this many new words have gathered.
pub const SEND_BURST_WORDS: u32 = 80;
/// Send rule: or the oldest unsent word is this old (seconds).
pub const SEND_OLDEST_SECS: f64 = 30.0;
/// Send rule, pace Calm: at most one update per this many seconds.
pub const CALM_GAP_SECS: f64 = 60.0;

/// The assistant is cleared and briefed again when its context passes this percent.
pub const REFRESH_CONTEXT_PCT: f64 = 70.0;
/// Providers that report no context use: every this many updates.
pub const REFRESH_EVERY_UPDATES: u32 = 60;
/// "No answer" stall: seconds after an update was typed.
pub const NO_ANSWER_SECS: f64 = 180.0;

/// The live text is this many seconds behind: the panel says so (F19.2d).
pub const BEHIND_NOTE_SECS: f64 = 20.0;
/// More behind than this: the oldest waiting pieces are skipped.
pub const BEHIND_SKIP_SECS: f64 = 120.0;
/// Live pieces: the shortest, the longest, the pause that ends one (seconds).
pub const LIVE_MIN_PIECE_SECS: f64 = 2.0;
pub const LIVE_MAX_PIECE_SECS: f64 = 12.0;
pub const LIVE_PAUSE_SECS: f64 = 0.5;
/// The line that stands for a skipped stretch of the live text.
pub const SKIPPED_NOTE: &str = "[not transcribed live; it is in the final transcript]";

/// `to: "meeting"`, in any case.
pub fn is_meeting_address(to: &str) -> bool {
    to.trim().eq_ignore_ascii_case(MEETING_ADDRESS)
}

/// Cut `s` (trimmed) to at most `max` characters; a cut ends with "…" (which counts).
pub fn cut_chars(s: &str, max: usize) -> (String, bool) {
    let t = s.trim();
    if t.chars().count() <= max {
        return (t.to_owned(), false);
    }
    let mut o: String = t.chars().take(max.saturating_sub(1)).collect();
    while o.ends_with(char::is_whitespace) {
        o.pop();
    }
    o.push('…');
    (o, true)
}

/// `MM:SS`, or `H:MM:SS` from one hour on.
pub fn clock(secs: f64) -> String {
    let s = if secs.is_finite() && secs > 0.0 {
        secs as u64
    } else {
        0
    };
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn words(s: &str) -> u32 {
    s.split_whitespace().count() as u32
}

// ---- kinds and marks ------------------------------------------------------------------------

/// What a suggestion is (plan 2.7). An unknown kind in an answer is `info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SuggestionKind {
    /// A fact from the floor that answers what was said.
    #[default]
    Info,
    /// Something to say or ask in the meeting.
    Suggest,
    /// What was said does not match the floor.
    Warn,
    /// A follow-up to keep for the notes.
    Action,
    /// The reply to "Ask the assistant".
    Answer,
}

impl SuggestionKind {
    pub const ALL: [SuggestionKind; 5] = [
        SuggestionKind::Info,
        SuggestionKind::Suggest,
        SuggestionKind::Warn,
        SuggestionKind::Action,
        SuggestionKind::Answer,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SuggestionKind::Info => "info",
            SuggestionKind::Suggest => "suggest",
            SuggestionKind::Warn => "warn",
            SuggestionKind::Action => "action",
            SuggestionKind::Answer => "answer",
        }
    }

    /// `None` for a name that is not one of the five.
    pub fn parse_known(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str().eq_ignore_ascii_case(s.trim()))
    }
}

impl<'de> Deserialize<'de> for SuggestionKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(Self::parse_known(&s).unwrap_or_default())
    }
}

/// The user's Pin or Dismiss (a `mark` line).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkState {
    #[default]
    New,
    Pinned,
    Dismissed,
}

impl MarkState {
    pub fn as_str(self) -> &'static str {
        match self {
            MarkState::New => "new",
            MarkState::Pinned => "pinned",
            MarkState::Dismissed => "dismissed",
        }
    }
}

impl<'de> Deserialize<'de> for MarkState {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "pinned" => MarkState::Pinned,
            "dismissed" => MarkState::Dismissed,
            _ => MarkState::New,
        })
    }
}

// ---- suggestions.jsonl ----------------------------------------------------------------------

/// `{"type":"suggestion", ...}`: one suggestion that was accepted.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SuggestionLine {
    pub seq: u32,
    /// ISO 8601 time it arrived.
    pub time: String,
    /// Seconds from the start of the recording when it arrived.
    pub t: f64,
    pub turn: u32,
    pub kind: SuggestionKind,
    pub text: String,
    pub cards: Vec<String>,
    pub agents: Vec<String>,
    /// What the assistant says it reacted to.
    pub quote: String,
    /// The time range of the speech of the update it answers.
    pub t0: f64,
    pub t1: f64,
}

/// `{"type":"topic", ...}`: the line at the top of the panel.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TopicLine {
    pub time: String,
    pub t: f64,
    pub turn: u32,
    pub text: String,
}

/// `{"type":"mark", ...}`: the user's Pin, Dismiss or restore of suggestion `seq`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MarkLine {
    pub seq: u32,
    pub state: MarkState,
    pub time: String,
}

/// `{"type":"turn", ...}`: one update sent to the assistant. What the Tester measures the delay
/// with. Holds no tokens and no cost.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TurnLine {
    pub turn: u32,
    pub t0: f64,
    pub t1: f64,
    pub sent_at: String,
    pub answered_at: Option<String>,
    pub words: u32,
    pub changes: u32,
    pub dropped: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Line {
    Suggestion(SuggestionLine),
    Topic(TopicLine),
    Mark(MarkLine),
    Turn(TurnLine),
}

impl Line {
    /// The JSON text of the line, without the line break.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Parse `suggestions.jsonl`: blank lines, a half-written last line and lines of an unknown type
/// are skipped.
pub fn parse_lines(text: &str) -> Vec<Line> {
    text.lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty())
        .filter_map(|l| serde_json::from_str::<Line>(l).ok())
        .collect()
}

/// Read the file; a missing or unreadable file is an empty list (a past meeting made without
/// Realtime has none).
pub fn load_lines(path: &Path) -> Vec<Line> {
    std::fs::read_to_string(path)
        .map(|t| parse_lines(&t))
        .unwrap_or_default()
}

/// Append one line (the file is append-only; the app is its only writer).
pub fn append(path: &Path, line: &Line) -> Result<()> {
    append_line(path, &line.to_json())
}

/// A suggestion with its mark.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub line: SuggestionLine,
    pub state: MarkState,
}

/// The file folded: the suggestions with their latest mark, the last topic and the turns.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SuggestionsState {
    pub entries: Vec<Entry>,
    pub topic: Option<TopicLine>,
    pub turns: Vec<TurnLine>,
}

impl SuggestionsState {
    pub fn from_lines(lines: &[Line]) -> Self {
        let mut s = Self::default();
        for l in lines {
            s.apply(l);
        }
        s
    }

    pub fn load(path: &Path) -> Self {
        Self::from_lines(&load_lines(path))
    }

    /// Fold one line in (also used while the meeting runs).
    pub fn apply(&mut self, l: &Line) {
        match l {
            Line::Suggestion(x) => self.entries.push(Entry {
                line: x.clone(),
                state: MarkState::New,
            }),
            Line::Topic(t) => self.topic = Some(t.clone()),
            Line::Mark(m) => {
                if let Some(e) = self.entries.iter_mut().rev().find(|e| e.line.seq == m.seq) {
                    e.state = m.state;
                }
            }
            Line::Turn(t) => self.turns.push(t.clone()),
        }
    }

    pub fn next_seq(&self) -> u32 {
        self.entries
            .iter()
            .map(|e| e.line.seq)
            .max()
            .map_or(1, |m| m + 1)
    }

    pub fn next_turn(&self) -> u32 {
        let a = self.turns.iter().map(|t| t.turn).max().unwrap_or(0);
        let b = self.entries.iter().map(|e| e.line.turn).max().unwrap_or(0);
        a.max(b) + 1
    }

    /// What the UI gets, in arrival order.
    pub fn views(&self) -> Vec<SuggestionView> {
        self.entries
            .iter()
            .map(SuggestionView::from_entry)
            .collect()
    }

    /// The pinned ones, for the summary ("Kept from the live suggestions").
    pub fn pinned(&self) -> Vec<SuggestionView> {
        self.entries
            .iter()
            .filter(|e| e.state == MarkState::Pinned)
            .map(SuggestionView::from_entry)
            .collect()
    }

    /// The suggestions shown now (not dismissed).
    pub fn shown(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|e| e.state != MarkState::Dismissed)
    }
}

/// One suggestion as the panel, the overlay and a past meeting's page get it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionView {
    pub seq: u32,
    pub time: String,
    pub t: f64,
    pub kind: SuggestionKind,
    pub text: String,
    pub cards: Vec<String>,
    pub agents: Vec<String>,
    pub quote: String,
    pub t0: f64,
    pub t1: f64,
    pub state: MarkState,
}

impl SuggestionView {
    pub fn from_entry(e: &Entry) -> Self {
        Self::from_line(&e.line, e.state)
    }

    pub fn from_line(l: &SuggestionLine, state: MarkState) -> Self {
        Self {
            seq: l.seq,
            time: l.time.clone(),
            t: l.t,
            kind: l.kind,
            text: l.text.clone(),
            cards: l.cards.clone(),
            agents: l.agents.clone(),
            quote: l.quote.clone(),
            t0: l.t0,
            t1: l.t1,
            state,
        }
    }
}

// ---- the answer of the assistant (outbox fields) --------------------------------------------

/// One suggestion as the assistant wrote it, before the checks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawSuggestion {
    pub kind: SuggestionKind,
    /// The kind was missing or not one of the five.
    pub kind_unknown: bool,
    pub text: String,
    pub cards: Vec<String>,
    pub agents: Vec<String>,
    pub quote: String,
}

/// The outbox fields of a message to `meeting`: `topic` and `suggestions` (only for that address).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reply {
    pub topic: Option<String>,
    pub suggestions: Vec<RawSuggestion>,
    /// `work`: the meeting id the assistant answers for.
    pub work: Option<String>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

impl Reply {
    /// Read the outbox file's JSON text. An error is the reason for `outbox\.failed\`.
    pub fn from_text(text: &str) -> std::result::Result<Self, String> {
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("bad message JSON: {e}"))?;
        Self::from_value(&v)
    }

    pub fn from_value(v: &Value) -> std::result::Result<Self, String> {
        let o = v.as_object().ok_or("the message is not a JSON object")?;
        let topic = match o.get("topic") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return Err("`topic` must be text".into()),
        };
        let items = match o.get("suggestions") {
            None | Some(Value::Null) => vec![],
            Some(Value::Array(a)) => a.clone(),
            Some(_) => return Err("`suggestions` must be a list".into()),
        };
        let suggestions = items
            .iter()
            .map(|x| match x {
                Value::String(s) => RawSuggestion {
                    kind_unknown: true,
                    text: s.clone(),
                    ..Default::default()
                },
                Value::Object(m) => {
                    let kind = m
                        .get("kind")
                        .and_then(Value::as_str)
                        .and_then(SuggestionKind::parse_known);
                    RawSuggestion {
                        kind: kind.unwrap_or_default(),
                        kind_unknown: kind.is_none(),
                        text: m
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        cards: strings(m.get("cards")),
                        agents: strings(m.get("agents")),
                        quote: m
                            .get("quote")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                    }
                }
                _ => RawSuggestion::default(),
            })
            .collect();
        Ok(Self {
            topic,
            suggestions,
            work: o.get("work").and_then(Value::as_str).map(str::to_owned),
        })
    }
}

/// What the app knows about the floor, to check the keys and ids in an answer.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// Card keys, upper case.
    pub cards: HashSet<String>,
    /// Agent ids, lower case.
    pub agents: HashSet<String>,
}

impl Known {
    pub fn new<C, A>(cards: C, agents: A) -> Self
    where
        C: IntoIterator,
        C::Item: AsRef<str>,
        A: IntoIterator,
        A::Item: AsRef<str>,
    {
        Self {
            cards: cards
                .into_iter()
                .map(|c| c.as_ref().trim().to_uppercase())
                .collect(),
            agents: agents
                .into_iter()
                .map(|a| a.as_ref().trim().to_lowercase())
                .collect(),
        }
    }
}

/// What the checks changed (the counts go to the panel's note and the tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CheckReport {
    /// Kind missing or unknown: taken as `info`.
    pub unknown_kind: usize,
    /// Texts cut at [`TEXT_MAX`].
    pub cut: usize,
    pub dropped_cards: usize,
    pub dropped_agents: usize,
    /// Suggestions with no text.
    pub empty: usize,
    /// Suggestions past the fifth.
    pub over_limit: usize,
    pub topic_cut: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Checked {
    pub topic: Option<String>,
    pub suggestions: Vec<RawSuggestion>,
    pub report: CheckReport,
}

/// The checks of the app on an answer (plan 2.7): the first 5 suggestions; unknown kind is `info`;
/// text cut at 240 characters; a card key not on the board or an agent id not on the floor is
/// removed from its list (the text stays); an empty text is dropped; the topic cut at 160.
pub fn check(reply: Reply, known: &Known) -> Checked {
    let mut rep = CheckReport::default();
    let topic = reply.topic.and_then(|t| {
        let (t, cut) = cut_chars(&t, TOPIC_MAX);
        rep.topic_cut = cut;
        (!t.is_empty()).then_some(t)
    });
    rep.over_limit = reply.suggestions.len().saturating_sub(MAX_PER_ANSWER);
    let mut out = vec![];
    for mut s in reply.suggestions.into_iter().take(MAX_PER_ANSWER) {
        let (text, cut) = cut_chars(&s.text, TEXT_MAX);
        if text.is_empty() {
            rep.empty += 1;
            continue;
        }
        if cut {
            rep.cut += 1;
        }
        if s.kind_unknown {
            rep.unknown_kind += 1;
        }
        let mut cards: Vec<String> = vec![];
        for c in &s.cards {
            let key = c.trim().to_uppercase();
            if !known.cards.contains(&key) {
                rep.dropped_cards += 1;
            } else if !cards.contains(&key) {
                cards.push(key);
            }
        }
        let mut agents: Vec<String> = vec![];
        for a in &s.agents {
            let id = a.trim().to_lowercase();
            if !known.agents.contains(&id) {
                rep.dropped_agents += 1;
            } else if !agents.contains(&id) {
                agents.push(id);
            }
        }
        s.text = text;
        s.cards = cards;
        s.agents = agents;
        s.quote = cut_chars(&s.quote, QUOTE_MAX).0;
        out.push(s);
    }
    Checked {
        topic,
        suggestions: out,
        report: rep,
    }
}

/// Lower case, white space joined, no closing punctuation: how two texts are compared.
fn norm(s: &str) -> String {
    let t = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    t.trim_end_matches(['.', '!', '?', '…', ' ']).to_owned()
}

/// The doubles rule (F19.3h): the same text, or the same kind with the same (non empty) cards, as
/// a suggestion that arrived in the 5 minutes before `t` (seconds from the start). A dismissed
/// one counts: the user does not want it back.
pub fn is_double(
    kind: SuggestionKind,
    text: &str,
    cards: &[String],
    t: f64,
    shown: &[SuggestionLine],
) -> bool {
    let n = norm(text);
    let set: BTreeSet<&String> = cards.iter().collect();
    shown.iter().any(|s| {
        if t - s.t > DOUBLES_WINDOW_SECS || s.t - t > DOUBLES_WINDOW_SECS {
            return false;
        }
        if norm(&s.text) == n {
            return true;
        }
        !set.is_empty() && s.kind == kind && s.cards.iter().collect::<BTreeSet<_>>() == set
    })
}

// ---- the digest of the floor ----------------------------------------------------------------

/// One card as the digest lists it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DigestCard {
    pub key: String,
    pub title: String,
    /// `todo`, `doing`, `blocked` or `done`.
    pub status: String,
    pub assignee: Option<String>,
    /// The result or description (cut by the digest).
    pub detail: String,
    /// The text of an open question on the card.
    pub question: Option<String>,
    /// When it moved to done (ISO). `None`: unknown, listed as recent.
    pub done_at: Option<String>,
}

impl DigestCard {
    pub fn from_card(c: &Card, done_at: Option<&str>) -> Self {
        let detail = ["result", "description", "summary", "notes"]
            .iter()
            .find_map(|k| c.extra.get(*k).and_then(Value::as_str))
            .unwrap_or("")
            .to_owned();
        Self {
            key: c.id.clone(),
            title: c.title.clone(),
            status: c.status.as_str().to_owned(),
            assignee: c.assignee.clone(),
            detail,
            question: c.human_qa.iter().find(|q| q.is_open()).map(|q| q.q.clone()),
            done_at: done_at.map(str::to_owned),
        }
    }

    fn is_done(&self) -> bool {
        self.status == "done"
    }
}

/// One agent as the digest lists it (from the fleet status).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DigestAgent {
    pub id: String,
    pub name: String,
    pub role: String,
    /// `active`, `idle`, `paused`, `stopped`.
    pub state: String,
    pub last_tool: Option<String>,
    /// The card it is assigned to.
    pub card: Option<String>,
    pub pause_reason: Option<String>,
}

impl DigestAgent {
    pub fn from_fleet(a: &FleetAgent, card: Option<String>) -> Self {
        Self {
            id: a.id.clone(),
            name: a.name.clone(),
            role: a.role.clone(),
            state: a.state.clone(),
            last_tool: a.last_tool.clone(),
            card,
            pause_reason: a.pause_reasons.first().cloned(),
        }
    }
}

/// One chat post as the digest lists it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DigestPost {
    pub id: String,
    pub time: String,
    pub from: String,
    pub tag: String,
    pub text: String,
    /// A Done report (the second chat box); other posts are the You box.
    pub done: bool,
}

impl DigestPost {
    pub fn from_post(p: &Post) -> Self {
        let text = if p.body.trim().is_empty() {
            &p.subject
        } else {
            &p.body
        };
        Self {
            id: p.id.clone(),
            time: p.time.clone(),
            from: if p.from_name.is_empty() {
                p.from.clone()
            } else {
                p.from_name.clone()
            },
            tag: match p.tag {
                Tag::Post => "post",
                Tag::Report => "report",
                Tag::Question => "question",
                Tag::Done => "done",
            }
            .to_owned(),
            text: text.clone(),
            done: p.tag == Tag::Done,
        }
    }
}

/// A question waiting for the user.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DigestQuestion {
    pub id: String,
    pub card: Option<String>,
    pub from: String,
    pub text: String,
}

/// Everything the digest and "what changed" are made from: a snapshot of the floor.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DigestInput {
    pub title: String,
    pub started_at: String,
    /// ISO time of the snapshot (the 14 day window ends here).
    pub now: String,
    pub cards: Vec<DigestCard>,
    /// `board.md`.
    pub plan: String,
    pub agents: Vec<DigestAgent>,
    pub posts: Vec<DigestPost>,
    pub questions: Vec<DigestQuestion>,
}

/// The digest text and what was left out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Digest {
    pub text: String,
    pub cards_shown: usize,
    pub cards_left_out: usize,
    pub plan_cut: bool,
    pub you_posts: usize,
    pub done_posts: usize,
}

fn parse_time(s: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(s).ok()
}

fn one_line(s: &str, max: usize) -> String {
    cut_chars(&s.split_whitespace().collect::<Vec<_>>().join(" "), max).0
}

/// The digest (plan 2.5): every open card and the cards done in the last 14 days (200 at most),
/// the first 3,000 characters of `board.md`, every agent, the newest 20 posts of each chat box and
/// every open question.
pub fn build_digest(i: &DigestInput) -> Digest {
    let now = parse_time(&i.now);
    let (open, done): (Vec<&DigestCard>, Vec<&DigestCard>) =
        i.cards.iter().partition(|c| !c.is_done());
    let mut recent: Vec<&DigestCard> = vec![];
    let mut old = 0usize;
    for c in done {
        let fresh = match (c.done_at.as_deref().and_then(parse_time), now) {
            (Some(d), Some(n)) => (n - d).num_days() <= DIGEST_DONE_DAYS,
            _ => true,
        };
        if fresh {
            recent.push(c);
        } else {
            old += 1;
        }
    }
    // newest first
    recent.sort_by(|a, b| b.done_at.cmp(&a.done_at));
    let mut shown: Vec<&DigestCard> = open.iter().copied().take(DIGEST_MAX_CARDS).collect();
    let room = DIGEST_MAX_CARDS - shown.len();
    let open_left = open.len() - shown.len();
    let recent_shown = recent.len().min(room);
    shown.extend(recent.iter().take(room));
    let left_out = open_left + (recent.len() - recent_shown) + old;

    let mut t = String::new();
    t.push_str(&format!(
        "# Floor digest\nMeeting \"{}\", started {}. \"You\" is the user at the microphone, \"Others\" is the sound of the PC.\n\n",
        i.title.trim(),
        i.started_at
    ));
    t.push_str(&format!(
        "## Board ({} open, {} done in the last {} days)\n",
        open.len(),
        recent.len(),
        DIGEST_DONE_DAYS
    ));
    for c in &shown {
        t.push_str(&format!(
            "- {} [{}] {}",
            c.key,
            c.status,
            one_line(&c.title, 120)
        ));
        if let Some(a) = c.assignee.as_deref().filter(|a| !a.is_empty()) {
            t.push_str(&format!(" | assignee: {a}"));
        }
        if let Some(d) = c.done_at.as_deref().filter(|_| c.is_done()) {
            t.push_str(&format!(" | done: {d}"));
        }
        if !c.detail.trim().is_empty() {
            t.push_str(&format!(" | {}", one_line(&c.detail, DIGEST_DETAIL_CHARS)));
        }
        if let Some(q) = c.question.as_deref().filter(|q| !q.trim().is_empty()) {
            t.push_str(&format!(
                " | OPEN QUESTION: {}",
                one_line(q, DIGEST_DETAIL_CHARS)
            ));
        }
        t.push('\n');
    }
    if left_out > 0 {
        t.push_str(&format!("({left_out} older or further cards left out)\n"));
    }

    t.push_str("\n## Plan board (board.md)\n");
    let plan: String = i.plan.chars().take(DIGEST_PLAN_CHARS).collect();
    let plan_cut = i.plan.chars().count() > DIGEST_PLAN_CHARS;
    t.push_str(plan.trim_end());
    if plan_cut {
        t.push_str("\n[cut]");
    }
    t.push('\n');

    t.push_str("\n## Agents\n");
    if i.agents.is_empty() {
        t.push_str("(none)\n");
    }
    for a in &i.agents {
        t.push_str(&format!(
            "- {} ({}): {}",
            a.id,
            one_line(&a.role, 60),
            a.state
        ));
        if let Some(c) = a.card.as_deref().filter(|c| !c.is_empty()) {
            t.push_str(&format!(" | card {c}"));
        }
        if let Some(l) = a.last_tool.as_deref().filter(|l| !l.is_empty()) {
            t.push_str(&format!(" | last tool: {l}"));
        }
        if let Some(r) = a.pause_reason.as_deref().filter(|r| !r.is_empty()) {
            t.push_str(&format!(" | paused: {r}"));
        }
        t.push('\n');
    }

    let newest = |done: bool| -> Vec<&DigestPost> {
        let v: Vec<&DigestPost> = i.posts.iter().filter(|p| p.done == done).collect();
        let skip = v.len().saturating_sub(DIGEST_POSTS);
        v.into_iter().skip(skip).collect()
    };
    let you = newest(false);
    let dones = newest(true);
    for (title, list) in [
        ("Chat: the You box (newest last)", &you),
        ("Chat: Done reports (newest last)", &dones),
    ] {
        t.push_str(&format!("\n## {title}\n"));
        if list.is_empty() {
            t.push_str("(none)\n");
        }
        for p in list {
            t.push_str(&format!(
                "- {} {} [{}]: {}\n",
                p.time,
                p.from,
                p.tag,
                one_line(&p.text, DIGEST_POST_CHARS)
            ));
        }
    }

    t.push_str("\n## Questions waiting for the user\n");
    if i.questions.is_empty() {
        t.push_str("(none)\n");
    }
    for q in &i.questions {
        t.push_str(&format!(
            "- {}from {}: {}\n",
            q.card
                .as_deref()
                .map(|c| format!("{c} "))
                .unwrap_or_default(),
            q.from,
            one_line(&q.text, DIGEST_DETAIL_CHARS)
        ));
    }

    Digest {
        text: t,
        cards_shown: shown.len(),
        cards_left_out: left_out,
        plan_cut,
        you_posts: you.len(),
        done_posts: dones.len(),
    }
}

/// What changed on the floor between two snapshots, one short line each (plan 2.5, 2.6): a card
/// created, moved or reassigned; an agent that changed state; a new post in the You box or a new
/// Done report; a question asked or answered. At most [`MAX_CHANGES`] lines.
pub fn floor_changes(old: &DigestInput, new: &DigestInput) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let old_cards: BTreeMap<&str, &DigestCard> =
        old.cards.iter().map(|c| (c.key.as_str(), c)).collect();
    for c in &new.cards {
        match old_cards.get(c.key.as_str()) {
            None => out.push(format!(
                "Card {} created: {} ({}{})",
                c.key,
                one_line(&c.title, 100),
                c.status,
                c.assignee
                    .as_deref()
                    .map(|a| format!(", {a}"))
                    .unwrap_or_default()
            )),
            Some(o) => {
                if o.status != c.status {
                    out.push(format!(
                        "Card {} moved from {} to {}: {}",
                        c.key,
                        o.status,
                        c.status,
                        one_line(&c.title, 100)
                    ));
                }
                if o.assignee != c.assignee {
                    out.push(format!(
                        "Card {} reassigned from {} to {}",
                        c.key,
                        o.assignee.as_deref().unwrap_or("nobody"),
                        c.assignee.as_deref().unwrap_or("nobody")
                    ));
                }
            }
        }
    }
    let old_agents: BTreeMap<&str, &DigestAgent> =
        old.agents.iter().map(|a| (a.id.as_str(), a)).collect();
    for a in &new.agents {
        match old_agents.get(a.id.as_str()) {
            None => out.push(format!("Agent {} joined ({})", a.id, a.state)),
            Some(o) if o.state != a.state => out.push(format!(
                "Agent {} is now {} (was {})",
                a.id, a.state, o.state
            )),
            _ => {}
        }
    }
    let seen: HashSet<&str> = old.posts.iter().map(|p| p.id.as_str()).collect();
    for p in new.posts.iter().filter(|p| !seen.contains(p.id.as_str())) {
        out.push(if p.done {
            format!(
                "New Done report from {}: {}",
                p.from,
                one_line(&p.text, 120)
            )
        } else {
            format!(
                "New post in the You box from {}: {}",
                p.from,
                one_line(&p.text, 120)
            )
        });
    }
    let old_q: HashSet<&str> = old.questions.iter().map(|q| q.id.as_str()).collect();
    let new_q: HashSet<&str> = new.questions.iter().map(|q| q.id.as_str()).collect();
    for q in new
        .questions
        .iter()
        .filter(|q| !old_q.contains(q.id.as_str()))
    {
        out.push(format!(
            "Question waiting for the user{}, from {}: {}",
            q.card
                .as_deref()
                .map(|c| format!(" ({c})"))
                .unwrap_or_default(),
            q.from,
            one_line(&q.text, 120)
        ));
    }
    for q in old
        .questions
        .iter()
        .filter(|q| !new_q.contains(q.id.as_str()))
    {
        out.push(format!(
            "Question answered{}",
            q.card
                .as_deref()
                .map(|c| format!(" ({c})"))
                .unwrap_or_default()
        ));
    }
    if out.len() > MAX_CHANGES {
        let more = out.len() - MAX_CHANGES;
        out.truncate(MAX_CHANGES);
        out.push(format!("(and {more} more changes)"));
    }
    out
}

// ---- the update ------------------------------------------------------------------------------

/// One line of live text.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveLine {
    pub t0: f64,
    pub t1: f64,
    pub speaker: Speaker,
    pub text: String,
}

/// One update, ready to be typed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdateText {
    /// Empty when there was no speech (nothing is sent).
    pub text: String,
    /// Words of the lines that are in the text.
    pub words: u32,
    pub lines_sent: usize,
    /// Older lines replaced by one line naming their time range.
    pub lines_left_out: usize,
    /// Lines of "Floor changes" in the text.
    pub changes: usize,
    /// Time range of all the speech given (also the left-out part).
    pub t0: f64,
    pub t1: f64,
}

/// The text of one update (plan 2.6): a header with the time range, the new lines as `You: ...`
/// and `Others: ...` in time order, then `Floor changes:`. At most [`UPDATE_MAX_CHARS`]
/// characters: when more has gathered the oldest lines are replaced by one line that names the
/// time range left out. No speech gives an empty text: a floor change alone sends nothing.
pub fn build_update(lines: &[LiveLine], changes: &[String]) -> UpdateText {
    let mut ls: Vec<&LiveLine> = lines.iter().filter(|l| !l.text.trim().is_empty()).collect();
    if ls.is_empty() {
        return UpdateText::default();
    }
    ls.sort_by(|a, b| a.t0.partial_cmp(&b.t0).unwrap_or(std::cmp::Ordering::Equal));
    let t0 = ls.first().map_or(0.0, |l| l.t0);
    let t1 = ls.iter().map(|l| l.t1).fold(0.0, f64::max);

    // the changes part, within its own limit
    let mut ch = String::new();
    let mut n_ch = 0usize;
    if !changes.is_empty() {
        ch.push_str("Floor changes:\n");
        for c in changes {
            let line = format!("- {}\n", one_line(c, 200));
            if ch.chars().count() + line.chars().count() > CHANGES_CHARS {
                ch.push_str(&format!("- (and {} more changes)\n", changes.len() - n_ch));
                break;
            }
            ch.push_str(&line);
            n_ch += 1;
        }
    }
    let header = format!("Meeting update {} to {}\n", clock(t0), clock(t1));
    let note_reserve = 120;
    let budget =
        UPDATE_MAX_CHARS.saturating_sub(header.chars().count() + ch.chars().count() + note_reserve);

    let rendered: Vec<String> = ls
        .iter()
        .map(|l| format!("{}: {}\n", l.speaker.label(), l.text.trim()))
        .collect();
    // keep the newest lines that fit
    let mut used = 0usize;
    let mut first = rendered.len();
    for (i, r) in rendered.iter().enumerate().rev() {
        let n = r.chars().count();
        if used + n > budget {
            break;
        }
        used += n;
        first = i;
    }
    let mut body = String::new();
    let left_out = first;
    if left_out > 0 {
        let from = ls.first().map_or(0.0, |l| l.t0);
        let to = ls[left_out - 1].t1;
        body.push_str(&format!(
            "[speech from {} to {} left out: too much at once]\n",
            clock(from),
            clock(to)
        ));
    }
    // a single line longer than the budget is cut
    if first == rendered.len() {
        let l = ls[ls.len() - 1];
        let (cut, _) = cut_chars(l.text.trim(), budget.saturating_sub(12).max(1));
        body.push_str(&format!("{}: {}\n", l.speaker.label(), cut));
        first = rendered.len() - 1;
    } else {
        for r in &rendered[first..] {
            body.push_str(r);
        }
    }
    let sent = &ls[first..];
    let mut text = format!("{header}{body}");
    if !ch.is_empty() {
        text.push_str(&ch);
    }
    UpdateText {
        words: sent.iter().map(|l| words(&l.text)).sum(),
        lines_sent: sent.len(),
        lines_left_out: left_out,
        changes: n_ch,
        text,
        t0,
        t1,
    }
}

// ---- when to send ----------------------------------------------------------------------------

/// How often the assistant reads along (setting "Pace").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssistPace {
    /// At every pause (default).
    #[default]
    Fast,
    /// At most once a minute.
    Calm,
}

/// What the send rule looks at, measured by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SendInput {
    /// The assistant is idle (not in a turn, nothing typed and waiting).
    pub idle: bool,
    /// "Pause suggestions" is on.
    pub paused: bool,
    /// Words of live text not sent yet.
    pub new_words: u32,
    /// Seconds since the assistant's last turn ended; `None` before the first turn.
    pub secs_since_turn_end: Option<f64>,
    /// Seconds since the last update was sent; `None` before the first.
    pub secs_since_last_send: Option<f64>,
    /// Seconds since either speaker was last heard.
    pub silence_secs: f64,
    /// Age in seconds of the oldest unsent word.
    pub oldest_word_secs: f64,
}

/// Why an update is not sent yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Paused,
    Busy,
    /// Under 10 seconds since the last turn ended.
    Cooling,
    /// Under 12 new words (also no speech at all).
    FewWords,
    /// Calm: under 60 seconds since the last update.
    CalmGap,
    /// Enough words but the talk goes on: no pause, no burst, not old enough.
    Talking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendDecision {
    Send,
    Hold(Hold),
}

/// The rule of plan 2.6. Send when the assistant is idle, 10 seconds have passed since its last
/// turn ended, there are at least 12 new words, and one of: the speakers have paused for 3
/// seconds; 80 new words have gathered; the oldest unsent word is 30 seconds old. Pace Calm also
/// needs 60 seconds since the last update. A pure function: the caller owns the clocks.
pub fn send_decision(pace: AssistPace, s: &SendInput) -> SendDecision {
    use SendDecision::{Hold as H, Send};
    if s.paused {
        return H(Hold::Paused);
    }
    if !s.idle {
        return H(Hold::Busy);
    }
    if s.secs_since_turn_end.is_some_and(|x| x < SEND_MIN_GAP_SECS) {
        return H(Hold::Cooling);
    }
    if s.new_words < SEND_MIN_WORDS {
        return H(Hold::FewWords);
    }
    if pace == AssistPace::Calm && s.secs_since_last_send.is_some_and(|x| x < CALM_GAP_SECS) {
        return H(Hold::CalmGap);
    }
    if s.silence_secs >= SEND_PAUSE_SECS
        || s.new_words >= SEND_BURST_WORDS
        || s.oldest_word_secs >= SEND_OLDEST_SECS
    {
        Send
    } else {
        H(Hold::Talking)
    }
}

/// The assistant's context is cleared and it is briefed again (plan 2.4): its context window
/// passes 70 %, or, for a provider that reports none, every 60 updates.
pub fn needs_refresh(context_pct: Option<f64>, updates_since_brief: u32) -> bool {
    match context_pct {
        Some(p) => p > REFRESH_CONTEXT_PCT,
        None => updates_since_brief >= REFRESH_EVERY_UPDATES,
    }
}

/// How far behind the live text is (plan 2.3 "Falling behind").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behind {
    /// Up to 20 seconds: nothing is said.
    No,
    /// More than 20 seconds: "the live text is N seconds behind".
    Note(u32),
    /// More than 120 seconds: the oldest waiting pieces are skipped.
    Skip(u32),
}

pub fn behind_level(waiting_secs: f64) -> Behind {
    let n = if waiting_secs.is_finite() && waiting_secs > 0.0 {
        waiting_secs.round() as u32
    } else {
        0
    };
    if waiting_secs > BEHIND_SKIP_SECS {
        Behind::Skip(n)
    } else if waiting_secs > BEHIND_NOTE_SECS {
        Behind::Note(n)
    } else {
        Behind::No
    }
}

// ---- the `live` block of meeting.json -------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveState {
    #[default]
    None,
    Running,
    Stalled,
    Ended,
}

/// `meeting.json` key `live` (a Realtime meeting only; a meeting made by milestone 10 has none).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveInfo {
    /// Agent id of the assistant; `None` for "Live transcript only".
    pub assistant: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub pace: AssistPace,
    pub state: LiveState,
    pub segments: u32,
    pub suggestions: u32,
    pub max_behind_seconds: u32,
    pub skipped_seconds: u32,
    pub hidden_from_capture: bool,
}

impl Default for LiveInfo {
    fn default() -> Self {
        Self {
            assistant: None,
            provider: None,
            model: None,
            pace: AssistPace::Fast,
            state: LiveState::None,
            segments: 0,
            suggestions: 0,
            max_behind_seconds: 0,
            skipped_seconds: 0,
            hidden_from_capture: false,
        }
    }
}

// ---- settings: media.json group `assist` ----------------------------------------------------

/// Which AI is the assistant (plan 2.10 "Assistant: provider and model, or None").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssistantMode {
    /// The provider and model of the floor's orchestrator (default).
    #[default]
    Floor,
    /// The provider and model in the settings.
    Pick,
    /// "None: live transcript only".
    None,
}

/// The "Meeting assistant" group of `media.json`. No cap, no budget and no cost setting exists,
/// by decision (Q24).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistSettings {
    /// What the start dialog proposes (the last choice is remembered).
    pub propose: Assist,
    pub assistant: AssistantMode,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub backup_provider: Option<String>,
    pub backup_model: Option<String>,
    pub pace: AssistPace,
    /// Kinds shown (`answer` is always shown).
    pub kinds: Vec<SuggestionKind>,
    /// Hide the suggestions window from screen sharing and recordings (default off, 2026-11-16).
    pub hide_overlay_from_capture: bool,
    /// Hide the whole app window while a Realtime meeting runs.
    pub hide_app_from_capture: bool,
    /// See-through level of the overlay, 40 to 100 percent.
    pub overlay_opacity: u32,
    /// Suggestions the overlay shows, 1 to 8.
    pub overlay_rows: u32,
    pub overlay_live_line: bool,
    /// Open the overlay by itself when a Realtime recording starts.
    pub overlay_auto_open: bool,
}

impl Default for AssistSettings {
    fn default() -> Self {
        Self {
            propose: Assist::After,
            assistant: AssistantMode::Floor,
            provider: None,
            model: None,
            backup_provider: None,
            backup_model: None,
            pace: AssistPace::Fast,
            kinds: vec![
                SuggestionKind::Info,
                SuggestionKind::Suggest,
                SuggestionKind::Warn,
                SuggestionKind::Action,
            ],
            hide_overlay_from_capture: false,
            hide_app_from_capture: false,
            overlay_opacity: 85,
            overlay_rows: 4,
            overlay_live_line: false,
            overlay_auto_open: false,
        }
    }
}

impl AssistSettings {
    /// Put values out of range back into range.
    pub fn sanitize(&mut self) {
        self.overlay_opacity = self.overlay_opacity.clamp(40, 100);
        self.overlay_rows = self.overlay_rows.clamp(1, 8);
        for p in [
            &mut self.provider,
            &mut self.model,
            &mut self.backup_provider,
            &mut self.backup_model,
        ] {
            if p.as_deref().is_some_and(|s| s.trim().is_empty()) {
                *p = None;
            }
        }
        let mut seen = vec![];
        self.kinds.retain(|k| {
            let keep = *k != SuggestionKind::Answer && !seen.contains(k);
            seen.push(*k);
            keep
        });
    }

    /// Whether a suggestion of this kind is shown (`answer` always is).
    pub fn shows(&self, k: SuggestionKind) -> bool {
        k == SuggestionKind::Answer || self.kinds.contains(&k)
    }

    /// Provider and model of the assistant, given the floor's orchestrator's; `None` for "Live
    /// transcript only".
    pub fn resolve(&self, orchestrator: (&str, &str)) -> Option<(String, String)> {
        let floor = || (orchestrator.0.to_owned(), orchestrator.1.to_owned());
        match self.assistant {
            AssistantMode::None => None,
            AssistantMode::Floor => Some(floor()),
            AssistantMode::Pick => match (&self.provider, &self.model) {
                (Some(p), Some(m)) => Some((p.clone(), m.clone())),
                (Some(p), None) => Some((p.clone(), orchestrator.1.to_owned())),
                _ => Some(floor()),
            },
        }
    }

    /// The backup provider and model, when one is set.
    pub fn backup(&self) -> Option<(String, String)> {
        let p = self.backup_provider.clone()?;
        Some((p, self.backup_model.clone().unwrap_or_default()))
    }
}

// ---- what the UI gets -----------------------------------------------------------------------

/// State of the assistant for the panel (plan 2.9). No tokens, no cost, no count of turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AssistState {
    /// After finished, or "Live transcript only".
    #[default]
    Off,
    Starting,
    Listening,
    Reading,
    CatchingUp,
    Paused,
    Stalled,
}

/// Why the assistant is stalled (F19.8a, F19.6d).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StallReason {
    NotLoggedIn,
    BriefUnconfirmed,
    /// The process ended.
    Exited,
    PermissionPrompt,
    /// No answer for 3 minutes.
    NoAnswer,
    /// Many errors in a row (the breaker's `storm` rule).
    Storm,
    /// The provider's usage limit; the reset time is in `AssistView::resets_at`.
    UsageLimit,
    Other,
}

impl StallReason {
    pub fn as_str(self) -> &'static str {
        match self {
            StallReason::NotLoggedIn => "not-logged-in",
            StallReason::BriefUnconfirmed => "brief-unconfirmed",
            StallReason::Exited => "exited",
            StallReason::PermissionPrompt => "permission-prompt",
            StallReason::NoAnswer => "no-answer",
            StallReason::Storm => "storm",
            StallReason::UsageLimit => "usage-limit",
            StallReason::Other => "other",
        }
    }
}

/// `MeetingView.assist` and `AssistEvent::State`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistView {
    pub state: AssistState,
    pub reason: Option<StallReason>,
    /// A sentence for the state line, when there is one.
    pub reason_text: Option<String>,
    /// For a usage limit: when it resets (ISO).
    pub resets_at: Option<String>,
    /// Agent id of the assistant.
    pub agent: Option<String>,
    /// Suggestions the user has not looked at.
    pub new_count: u32,
    /// How far the live text is behind, in seconds.
    pub behind_seconds: u32,
    pub hidden_from_capture: bool,
    /// The backup provider has taken over.
    pub backup_active: bool,
    /// "Live transcript only": no assistant by choice.
    pub live_only: bool,
}

// ---- the overlay's place (app.json key `overlay`) -------------------------------------------

/// Where the suggestions window was and whether it is open (plan 2.8). Kept in `app.json` under
/// `overlay`; read and written through [`OverlayState::from_extra`] and [`OverlayState::put_into`]
/// so `AppState` keeps the key without a change of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlayState {
    pub detached: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub locked: bool,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            detached: false,
            x: 0,
            y: 0,
            width: 380,
            height: 260,
            locked: false,
        }
    }
}

impl OverlayState {
    /// A missing or broken key gives the defaults.
    pub fn from_extra(extra: &Map<String, Value>) -> Self {
        extra
            .get("overlay")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn put_into(&self, extra: &mut Map<String, Value>) {
        if let Ok(v) = serde_json::to_value(self) {
            extra.insert("overlay".to_owned(), v);
        }
    }
}

// ---- event log data (group "meeting"): never a transcript text and never a suggestion text ---

/// The `data` of the six event kinds (F19.8d).
pub mod logdata {
    use super::*;

    pub fn start(meeting: &str, agent: &str, provider: &str, model: &str) -> Value {
        json!({ "meeting": meeting, "agent": agent, "provider": provider, "model": model })
    }

    pub fn stop(meeting: &str, agent: &str, reason: &str) -> Value {
        json!({ "meeting": meeting, "agent": agent, "reason": reason })
    }

    pub fn suggestion(meeting: &str, seq: u32, kind: SuggestionKind, cards: &[String]) -> Value {
        json!({ "meeting": meeting, "seq": seq, "kind": kind.as_str(), "cards": cards })
    }

    pub fn stalled(meeting: &str, reason: StallReason) -> Value {
        json!({ "meeting": meeting, "reason": reason.as_str() })
    }

    pub fn refresh(meeting: &str, agent: &str) -> Value {
        json!({ "meeting": meeting, "agent": agent })
    }

    pub fn behind(meeting: &str, seconds: u32) -> Value {
        json!({ "meeting": meeting, "seconds": seconds })
    }
}

// ---- tests ----------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sug(seq: u32, t: f64, text: &str, kind: SuggestionKind, cards: &[&str]) -> SuggestionLine {
        SuggestionLine {
            seq,
            t,
            kind,
            text: text.into(),
            cards: cards.iter().map(|c| c.to_string()).collect(),
            ..Default::default()
        }
    }

    // ---- lines ----

    #[test]
    fn every_line_loads_with_missing_fields() {
        let l: Vec<Line> = parse_lines(
            "{\"type\":\"suggestion\"}\n{\"type\":\"topic\"}\n{\"type\":\"mark\"}\n{\"type\":\"turn\"}\n",
        );
        assert_eq!(l.len(), 4);
        assert_eq!(l[0], Line::Suggestion(SuggestionLine::default()));
        assert_eq!(l[2], Line::Mark(MarkLine::default()));
        assert_eq!(l[3], Line::Turn(TurnLine::default()));
    }

    #[test]
    fn lines_round_trip_and_use_the_plan_names() {
        let t = Line::Turn(TurnLine {
            turn: 12,
            t0: 741.0,
            t1: 752.8,
            sent_at: "2026-12-16T10:00:00Z".into(),
            answered_at: None,
            words: 64,
            changes: 1,
            dropped: 0,
        });
        let j = t.to_json();
        assert!(
            j.contains("\"type\":\"turn\"")
                && j.contains("\"sentAt\"")
                && j.contains("\"answeredAt\":null")
        );
        assert_eq!(parse_lines(&j), vec![t]);
        let m = Line::Mark(MarkLine {
            seq: 7,
            state: MarkState::Pinned,
            time: "x".into(),
        });
        assert!(m.to_json().contains("\"state\":\"pinned\""));
        assert_eq!(parse_lines(&m.to_json()), vec![m]);
    }

    #[test]
    fn a_half_last_line_unknown_types_and_garbage_are_skipped() {
        let text = "{\"type\":\"topic\",\"text\":\"a\"}\nnot json\n{\"type\":\"future\",\"x\":1}\n\n{\"type\":\"suggestion\",\"seq\":1,\"te";
        let l = parse_lines(text);
        assert_eq!(l.len(), 1);
        assert!(matches!(&l[0], Line::Topic(t) if t.text == "a"));
        assert!(load_lines(Path::new("Z:/no/such/suggestions.jsonl")).is_empty());
    }

    #[test]
    fn fold_applies_marks_and_counts() {
        let lines = vec![
            Line::Suggestion(sug(1, 10.0, "a", SuggestionKind::Info, &[])),
            Line::Suggestion(sug(2, 20.0, "b", SuggestionKind::Warn, &[])),
            Line::Topic(TopicLine {
                text: "t1".into(),
                ..Default::default()
            }),
            Line::Mark(MarkLine {
                seq: 1,
                state: MarkState::Pinned,
                time: String::new(),
            }),
            Line::Mark(MarkLine {
                seq: 2,
                state: MarkState::Dismissed,
                time: String::new(),
            }),
            Line::Mark(MarkLine {
                seq: 99,
                state: MarkState::Pinned,
                time: String::new(),
            }),
            Line::Turn(TurnLine {
                turn: 5,
                ..Default::default()
            }),
            Line::Topic(TopicLine {
                text: "t2".into(),
                ..Default::default()
            }),
        ];
        let s = SuggestionsState::from_lines(&lines);
        assert_eq!(s.topic.as_ref().unwrap().text, "t2");
        assert_eq!(s.pinned().len(), 1);
        assert_eq!(s.shown().count(), 1);
        assert_eq!(s.next_seq(), 3);
        assert_eq!(s.next_turn(), 6);
        // a restore
        let mut s2 = s.clone();
        s2.apply(&Line::Mark(MarkLine {
            seq: 2,
            state: MarkState::New,
            time: String::new(),
        }));
        assert_eq!(s2.shown().count(), 2);
        assert_eq!(SuggestionsState::default().next_seq(), 1);
    }

    #[test]
    fn the_file_round_trips_through_disk() {
        let dir = crate::testutil::tempdir();
        let p = dir.join("suggestions.jsonl");
        append(
            &p,
            &Line::Suggestion(sug(1, 5.0, "x", SuggestionKind::Action, &["AMN-1"])),
        )
        .unwrap();
        append(
            &p,
            &Line::Topic(TopicLine {
                text: "topic".into(),
                ..Default::default()
            }),
        )
        .unwrap();
        std::fs::write(
            &p,
            format!("{}{{\"type\":\"sugg", std::fs::read_to_string(&p).unwrap()),
        )
        .unwrap();
        let s = SuggestionsState::load(&p);
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.entries[0].line.cards, vec!["AMN-1".to_owned()]);
        assert_eq!(s.topic.unwrap().text, "topic");
    }

    #[test]
    fn unknown_kind_and_mark_text_load_as_info_and_new() {
        let l = parse_lines(
            "{\"type\":\"suggestion\",\"kind\":\"banana\"}\n{\"type\":\"mark\",\"state\":\"zzz\"}",
        );
        assert!(matches!(&l[0], Line::Suggestion(s) if s.kind == SuggestionKind::Info));
        assert!(matches!(&l[1], Line::Mark(m) if m.state == MarkState::New));
    }

    // ---- the answer and its checks ----

    fn known() -> Known {
        Known::new(["AMN-12", "AMN-3"], ["backend", "tester"])
    }

    #[test]
    fn the_plan_example_parses() {
        let r = Reply::from_text(
            r#"{ "to": "meeting", "act": "inform", "work": "m1",
                 "topic": "Planning next week's release.",
                 "suggestions": [ { "kind": "info", "text": "AMN-12 is already done.",
                   "cards": ["AMN-12"], "agents": ["backend"], "quote": "we still have to check" } ] }"#,
        )
        .unwrap();
        assert_eq!(r.work.as_deref(), Some("m1"));
        assert_eq!(r.topic.as_deref(), Some("Planning next week's release."));
        let c = check(r, &known());
        assert_eq!(c.suggestions.len(), 1);
        assert_eq!(c.suggestions[0].cards, vec!["AMN-12"]);
        assert_eq!(c.suggestions[0].agents, vec!["backend"]);
        assert_eq!(c.report, CheckReport::default());
    }

    #[test]
    fn broken_input_is_refused_or_repaired() {
        assert!(Reply::from_text("{not json").is_err());
        assert!(Reply::from_text("[1,2]").is_err());
        assert!(Reply::from_text(r#"{"suggestions": "oops"}"#).is_err());
        assert!(Reply::from_text(r#"{"topic": 5}"#).is_err());
        // nothing at all is fine: a topic-less, suggestion-less answer
        let r = Reply::from_text(r#"{"to":"meeting"}"#).unwrap();
        assert_eq!(check(r, &known()), Checked::default());
        // odd elements: a bare string is a suggestion, numbers and null are empty
        let r =
            Reply::from_text(r#"{"suggestions": ["plain text", 5, null, {"text": 7}]}"#).unwrap();
        let c = check(r, &known());
        assert_eq!(c.suggestions.len(), 1);
        assert_eq!(c.suggestions[0].text, "plain text");
        assert_eq!(c.suggestions[0].kind, SuggestionKind::Info);
        assert_eq!(c.report.empty, 3);
        assert_eq!(c.report.unknown_kind, 1);
    }

    #[test]
    fn unknown_kind_is_info_text_is_cut_and_empty_is_dropped() {
        let long = "x".repeat(300);
        let r = Reply::from_value(&json!({
            "suggestions": [
                {"kind": "weird", "text": "a"},
                {"kind": "warn", "text": long},
                {"kind": "warn", "text": "   "},
                {"kind": "ACTION", "text": "keep"},
            ]
        }))
        .unwrap();
        let c = check(r, &known());
        assert_eq!(c.suggestions.len(), 3);
        assert_eq!(c.suggestions[0].kind, SuggestionKind::Info);
        assert_eq!(c.suggestions[2].kind, SuggestionKind::Action);
        assert_eq!(c.suggestions[1].text.chars().count(), TEXT_MAX);
        assert!(c.suggestions[1].text.ends_with('…'));
        assert_eq!(
            (c.report.unknown_kind, c.report.cut, c.report.empty),
            (1, 1, 1)
        );
    }

    #[test]
    fn at_most_five_suggestions_are_taken() {
        let items: Vec<Value> = (0..8).map(|i| json!({"text": format!("s{i}")})).collect();
        let c = check(
            Reply::from_value(&json!({ "suggestions": items })).unwrap(),
            &known(),
        );
        assert_eq!(c.suggestions.len(), 5);
        assert_eq!(c.suggestions[4].text, "s4");
        assert_eq!(c.report.over_limit, 3);
    }

    #[test]
    fn unknown_cards_and_agents_are_removed_but_the_text_stays() {
        let r = Reply::from_value(&json!({
            "suggestions": [{
                "text": "AMN-99 is done",
                "cards": ["amn-12", "AMN-99", "AMN-12", " AMN-3 "],
                "agents": ["Backend", "ghost"]
            }]
        }))
        .unwrap();
        let c = check(r, &known());
        let s = &c.suggestions[0];
        assert_eq!(s.text, "AMN-99 is done");
        assert_eq!(s.cards, vec!["AMN-12", "AMN-3"]);
        assert_eq!(s.agents, vec!["backend"]);
        assert_eq!((c.report.dropped_cards, c.report.dropped_agents), (1, 1));
    }

    #[test]
    fn topic_is_cut_and_a_blank_topic_is_none() {
        let c = check(
            Reply::from_value(&json!({"topic": "t".repeat(400)})).unwrap(),
            &known(),
        );
        assert_eq!(c.topic.unwrap().chars().count(), TOPIC_MAX);
        assert!(c.report.topic_cut);
        let c = check(
            Reply::from_value(&json!({"topic": "  "})).unwrap(),
            &known(),
        );
        assert_eq!(c.topic, None);
    }

    #[test]
    fn cut_chars_counts_characters_not_bytes() {
        let s = "é".repeat(300);
        let (c, cut) = cut_chars(&s, 240);
        assert!(cut && c.chars().count() == 240);
        assert_eq!(cut_chars("  short  ", 240), ("short".to_owned(), false));
    }

    #[test]
    fn the_address_meeting_is_recognised() {
        assert!(is_meeting_address("meeting") && is_meeting_address(" Meeting "));
        assert!(!is_meeting_address("lead") && !is_meeting_address("meetings"));
    }

    // ---- doubles ----

    #[test]
    fn doubles_in_five_minutes_are_found() {
        let shown = vec![sug(
            1,
            100.0,
            "AMN-12 is already done.",
            SuggestionKind::Info,
            &["AMN-12"],
        )];
        // same text (case, spaces and closing dot do not matter)
        assert!(is_double(
            SuggestionKind::Warn,
            "amn-12  is already DONE",
            &[],
            150.0,
            &shown
        ));
        // different text, same kind and cards
        assert!(is_double(
            SuggestionKind::Info,
            "Finished by Backend",
            &["AMN-12".into()],
            200.0,
            &shown
        ));
        // same cards, other kind: not a double
        assert!(!is_double(
            SuggestionKind::Warn,
            "Finished by Backend",
            &["AMN-12".into()],
            200.0,
            &shown
        ));
        // no cards: kind alone is never enough
        assert!(!is_double(
            SuggestionKind::Info,
            "Something else",
            &[],
            200.0,
            &shown
        ));
        // more than 5 minutes later
        assert!(!is_double(
            SuggestionKind::Info,
            "AMN-12 is already done.",
            &["AMN-12".into()],
            401.0,
            &shown
        ));
        assert!(is_double(
            SuggestionKind::Info,
            "AMN-12 is already done.",
            &[],
            400.0,
            &shown
        ));
    }

    // ---- digest ----

    fn card(key: &str, status: &str, done_at: Option<&str>) -> DigestCard {
        DigestCard {
            key: key.into(),
            title: format!("title {key}"),
            status: status.into(),
            detail: "d".repeat(500),
            done_at: done_at.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn digest_limits_cards_plan_and_chat() {
        let mut i = DigestInput {
            title: "Sync".into(),
            started_at: "2026-12-16T10:00:00Z".into(),
            now: "2026-12-16T10:30:00Z".into(),
            plan: "p".repeat(5_000),
            ..Default::default()
        };
        for n in 0..150 {
            i.cards.push(card(&format!("AMN-{n}"), "todo", None));
        }
        for n in 150..300 {
            i.cards.push(card(
                &format!("AMN-{n}"),
                "done",
                Some("2026-12-15T10:00:00Z"),
            ));
        }
        i.cards
            .push(card("AMN-OLD", "done", Some("2026-11-01T10:00:00Z")));
        for n in 0..30 {
            i.posts.push(DigestPost {
                id: format!("p{n}"),
                time: format!("t{n:02}"),
                from: "user".into(),
                tag: "post".into(),
                text: "w ".repeat(400),
                done: false,
            });
            i.posts.push(DigestPost {
                id: format!("d{n}"),
                time: format!("t{n:02}"),
                from: "backend".into(),
                tag: "done".into(),
                text: format!("report {n}"),
                done: true,
            });
        }
        let d = build_digest(&i);
        assert_eq!(d.cards_shown, DIGEST_MAX_CARDS, "200 cards at most");
        // 150 open + 50 of the 150 recent done; 100 recent cut + 1 old
        assert_eq!(d.cards_left_out, 101);
        assert!(d.text.contains("101 older or further cards left out"));
        assert!(d.text.contains("AMN-0 [todo]") && !d.text.contains("AMN-OLD"));
        assert!(d.plan_cut && d.text.contains("[cut]"));
        assert!(!d.text.contains(&"p".repeat(DIGEST_PLAN_CHARS + 1)));
        assert_eq!((d.you_posts, d.done_posts), (20, 20));
        assert!(d.text.contains("report 29") && !d.text.contains("report 9\n"));
        // a card detail is cut at 200 characters
        assert!(!d.text.contains(&"d".repeat(DIGEST_DETAIL_CHARS + 1)));
    }

    #[test]
    fn digest_lists_open_done_agents_and_questions() {
        let i = DigestInput {
            title: "Sync".into(),
            now: "2026-12-16T10:30:00Z".into(),
            cards: vec![
                DigestCard {
                    key: "AMN-9".into(),
                    title: "ship".into(),
                    status: "blocked".into(),
                    assignee: Some("tester".into()),
                    question: Some("which db?".into()),
                    ..Default::default()
                },
                DigestCard {
                    key: "AMN-12".into(),
                    title: "login page".into(),
                    status: "done".into(),
                    assignee: Some("backend".into()),
                    done_at: Some("2026-12-14T09:00:00Z".into()),
                    ..Default::default()
                },
                DigestCard {
                    key: "AMN-1".into(),
                    title: "ancient".into(),
                    status: "done".into(),
                    done_at: Some("2026-01-01T00:00:00Z".into()),
                    ..Default::default()
                },
            ],
            agents: vec![DigestAgent {
                id: "backend".into(),
                role: "Backend Developer".into(),
                state: "idle".into(),
                last_tool: Some("Edit".into()),
                card: Some("AMN-12".into()),
                ..Default::default()
            }],
            questions: vec![DigestQuestion {
                id: "q1".into(),
                card: Some("AMN-9".into()),
                from: "tester".into(),
                text: "which db?".into(),
            }],
            ..Default::default()
        };
        let d = build_digest(&i);
        assert!(d
            .text
            .contains("AMN-9 [blocked] ship | assignee: tester | OPEN QUESTION: which db?"));
        assert!(d
            .text
            .contains("AMN-12 [done] login page | assignee: backend"));
        assert!(!d.text.contains("AMN-1 ") && d.cards_left_out == 1);
        assert!(d
            .text
            .contains("- backend (Backend Developer): idle | card AMN-12 | last tool: Edit"));
        assert!(d.text.contains("AMN-9 from tester: which db?"));
    }

    #[test]
    fn digest_cards_come_from_board_cards() {
        let c: Card = serde_json::from_value(json!({
            "id": "AMN-5", "title": "t", "status": "doing", "assignee": "ann",
            "description": "do the thing",
            "humanQA": [{"q": "ok?"}]
        }))
        .unwrap();
        let d = DigestCard::from_card(&c, None);
        assert_eq!(
            (d.key.as_str(), d.status.as_str(), d.detail.as_str()),
            ("AMN-5", "doing", "do the thing")
        );
        assert_eq!(d.question.as_deref(), Some("ok?"));
    }

    // ---- changes ----

    fn snap() -> DigestInput {
        DigestInput {
            cards: vec![
                DigestCard {
                    key: "AMN-1".into(),
                    title: "one".into(),
                    status: "doing".into(),
                    assignee: Some("a".into()),
                    ..Default::default()
                },
                DigestCard {
                    key: "AMN-2".into(),
                    title: "two".into(),
                    status: "todo".into(),
                    ..Default::default()
                },
            ],
            agents: vec![DigestAgent {
                id: "a".into(),
                state: "active".into(),
                ..Default::default()
            }],
            posts: vec![DigestPost {
                id: "p1".into(),
                from: "user".into(),
                text: "old".into(),
                ..Default::default()
            }],
            questions: vec![DigestQuestion {
                id: "q1".into(),
                card: Some("AMN-2".into()),
                from: "a".into(),
                text: "which?".into(),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn no_change_gives_no_lines() {
        assert!(floor_changes(&snap(), &snap()).is_empty());
    }

    #[test]
    fn floor_changes_name_each_kind() {
        let old = snap();
        let mut new = snap();
        new.cards[0].status = "done".into();
        new.cards[1].assignee = Some("b".into());
        new.cards.push(DigestCard {
            key: "AMN-3".into(),
            title: "three".into(),
            status: "todo".into(),
            ..Default::default()
        });
        new.agents[0].state = "idle".into();
        new.agents.push(DigestAgent {
            id: "b".into(),
            state: "active".into(),
            ..Default::default()
        });
        new.posts.push(DigestPost {
            id: "p2".into(),
            from: "backend".into(),
            text: "finished".into(),
            done: true,
            ..Default::default()
        });
        new.posts.push(DigestPost {
            id: "p3".into(),
            from: "user".into(),
            text: "hello".into(),
            ..Default::default()
        });
        new.questions.clear();
        new.questions.push(DigestQuestion {
            id: "q2".into(),
            card: None,
            from: "b".into(),
            text: "again?".into(),
        });
        let c = floor_changes(&old, &new);
        let j = c.join("\n");
        assert!(
            j.contains("Card AMN-1 moved from doing to done: one"),
            "{j}"
        );
        assert!(j.contains("Card AMN-2 reassigned from nobody to b"));
        assert!(j.contains("Card AMN-3 created: three (todo)"));
        assert!(
            j.contains("Agent a is now idle (was active)") && j.contains("Agent b joined (active)")
        );
        assert!(j.contains("New Done report from backend: finished"));
        assert!(j.contains("New post in the You box from user: hello"));
        assert!(j.contains("Question waiting for the user, from b: again?"));
        assert!(j.contains("Question answered (AMN-2)"));
    }

    #[test]
    fn floor_changes_are_capped() {
        let old = DigestInput::default();
        let mut new = DigestInput::default();
        for n in 0..60 {
            new.cards.push(DigestCard {
                key: format!("AMN-{n}"),
                title: "t".into(),
                status: "todo".into(),
                ..Default::default()
            });
        }
        let c = floor_changes(&old, &new);
        assert_eq!(c.len(), MAX_CHANGES + 1);
        assert_eq!(c.last().unwrap(), "(and 20 more changes)");
    }

    // ---- the update and its cut ----

    fn ll(t0: f64, who: Speaker, text: &str) -> LiveLine {
        LiveLine {
            t0,
            t1: t0 + 4.0,
            speaker: who,
            text: text.into(),
        }
    }

    #[test]
    fn an_update_has_header_lines_in_time_order_and_changes() {
        let u = build_update(
            &[
                ll(70.0, Speaker::Others, "second thing"),
                ll(65.0, Speaker::You, "first thing"),
            ],
            &["Card AMN-1 moved from doing to done: one".into()],
        );
        assert_eq!(
            u.text,
            "Meeting update 01:05 to 01:14\nYou: first thing\nOthers: second thing\nFloor changes:\n- Card AMN-1 moved from doing to done: one\n"
        );
        assert_eq!(
            (u.words, u.lines_sent, u.lines_left_out, u.changes),
            (4, 2, 0, 1)
        );
        assert_eq!((u.t0, u.t1), (65.0, 74.0));
    }

    #[test]
    fn no_speech_gives_no_update_whatever_the_floor_did() {
        let u = build_update(&[], &["Card AMN-1 created".into()]);
        assert!(u.text.is_empty());
        let u = build_update(&[ll(1.0, Speaker::You, "   ")], &["x".into()]);
        assert!(u.text.is_empty());
    }

    #[test]
    fn a_long_update_loses_its_oldest_lines_and_names_the_range() {
        let lines: Vec<LiveLine> = (0..400)
            .map(|i| {
                ll(
                    i as f64 * 5.0,
                    if i % 2 == 0 {
                        Speaker::You
                    } else {
                        Speaker::Others
                    },
                    &format!("line number {i} {}", "word ".repeat(10)),
                )
            })
            .collect();
        let changes: Vec<String> = (0..10).map(|i| format!("Card AMN-{i} created")).collect();
        let u = build_update(&lines, &changes);
        assert!(
            u.text.chars().count() <= UPDATE_MAX_CHARS,
            "{}",
            u.text.chars().count()
        );
        assert!(u.lines_left_out > 0 && u.lines_sent + u.lines_left_out == 400);
        assert!(u.text.contains("[speech from 00:00 to "));
        assert!(u.text.contains("left out: too much at once]"));
        assert!(u.text.contains("line number 399") && !u.text.contains("line number 0 "));
        assert!(u.text.contains("Floor changes:"));
        assert_eq!(u.t0, 0.0);
    }

    #[test]
    fn one_enormous_line_is_cut_to_fit() {
        let u = build_update(&[ll(0.0, Speaker::You, &"a ".repeat(10_000))], &[]);
        assert!(u.text.chars().count() <= UPDATE_MAX_CHARS);
        assert_eq!(u.lines_sent, 1);
    }

    #[test]
    fn many_changes_are_cut_in_the_update() {
        let changes: Vec<String> = (0..60)
            .map(|i| format!("Card AMN-{i} created: {}", "x".repeat(150)))
            .collect();
        let u = build_update(&[ll(0.0, Speaker::You, "hello there")], &changes);
        assert!(u.text.chars().count() <= UPDATE_MAX_CHARS);
        assert!(u.text.contains("more changes)"));
        assert!(u.changes < 60);
    }

    #[test]
    fn clock_formats() {
        assert_eq!(clock(0.0), "00:00");
        assert_eq!(clock(754.2), "12:34");
        assert_eq!(clock(3_725.0), "1:02:05");
        assert_eq!(clock(f64::NAN), "00:00");
    }

    // ---- the send rule: a table ----

    fn base() -> SendInput {
        SendInput {
            idle: true,
            paused: false,
            new_words: 20,
            secs_since_turn_end: Some(30.0),
            secs_since_last_send: Some(40.0),
            silence_secs: 3.5,
            oldest_word_secs: 10.0,
        }
    }

    #[test]
    fn send_rule_table() {
        use AssistPace::{Calm, Fast};
        use Hold::*;
        use SendDecision::{Hold as H, Send};
        type Case = (&'static str, AssistPace, fn(&mut SendInput), SendDecision);
        let cases: Vec<Case> = vec![
            ("a pause after 20 words", Fast, |_| {}, Send),
            (
                "first update ever",
                Fast,
                |s| {
                    s.secs_since_turn_end = None;
                    s.secs_since_last_send = None;
                },
                Send,
            ),
            ("paused by the user", Fast, |s| s.paused = true, H(Paused)),
            (
                "paused wins over busy",
                Fast,
                |s| {
                    s.paused = true;
                    s.idle = false;
                },
                H(Paused),
            ),
            ("assistant is busy", Fast, |s| s.idle = false, H(Busy)),
            (
                "turn ended 9.9 s ago",
                Fast,
                |s| s.secs_since_turn_end = Some(9.9),
                H(Cooling),
            ),
            (
                "turn ended 10 s ago",
                Fast,
                |s| s.secs_since_turn_end = Some(10.0),
                Send,
            ),
            ("11 new words", Fast, |s| s.new_words = 11, H(FewWords)),
            ("12 new words", Fast, |s| s.new_words = 12, Send),
            ("no speech at all", Fast, |s| s.new_words = 0, H(FewWords)),
            (
                "still talking, 20 words",
                Fast,
                |s| {
                    s.silence_secs = 1.0;
                },
                H(Talking),
            ),
            ("pause of 2.9 s", Fast, |s| s.silence_secs = 2.9, H(Talking)),
            ("pause of exactly 3 s", Fast, |s| s.silence_secs = 3.0, Send),
            (
                "79 words, talking",
                Fast,
                |s| {
                    s.silence_secs = 0.0;
                    s.new_words = 79;
                },
                H(Talking),
            ),
            (
                "80 words, talking",
                Fast,
                |s| {
                    s.silence_secs = 0.0;
                    s.new_words = 80;
                },
                Send,
            ),
            (
                "oldest word 29 s",
                Fast,
                |s| {
                    s.silence_secs = 0.0;
                    s.oldest_word_secs = 29.0;
                },
                H(Talking),
            ),
            (
                "oldest word 30 s",
                Fast,
                |s| {
                    s.silence_secs = 0.0;
                    s.oldest_word_secs = 30.0;
                },
                Send,
            ),
            (
                "calm, last update 59 s ago",
                Calm,
                |s| s.secs_since_last_send = Some(59.0),
                H(CalmGap),
            ),
            (
                "calm, last update 60 s ago",
                Calm,
                |s| s.secs_since_last_send = Some(60.0),
                Send,
            ),
            (
                "fast ignores the minute",
                Fast,
                |s| s.secs_since_last_send = Some(11.0),
                Send,
            ),
            (
                "calm, first update",
                Calm,
                |s| s.secs_since_last_send = None,
                Send,
            ),
            (
                "calm, too few words first",
                Calm,
                |s| {
                    s.new_words = 3;
                    s.secs_since_last_send = Some(1.0);
                },
                H(FewWords),
            ),
        ];
        for (name, pace, tweak, want) in cases {
            let mut s = base();
            tweak(&mut s);
            assert_eq!(send_decision(pace, &s), want, "{name}");
        }
    }

    #[test]
    fn refresh_rule() {
        assert!(!needs_refresh(Some(70.0), 0));
        assert!(needs_refresh(Some(70.1), 0));
        assert!(
            !needs_refresh(Some(10.0), 500),
            "a reported percent wins over the count"
        );
        assert!(!needs_refresh(None, 59));
        assert!(needs_refresh(None, 60));
    }

    #[test]
    fn behind_levels() {
        assert_eq!(behind_level(0.0), Behind::No);
        assert_eq!(behind_level(20.0), Behind::No);
        assert_eq!(behind_level(25.4), Behind::Note(25));
        assert_eq!(behind_level(120.0), Behind::Note(120));
        assert_eq!(behind_level(120.5), Behind::Skip(121));
        assert_eq!(behind_level(f64::NAN), Behind::No);
    }

    // ---- settings, live block, views ----

    #[test]
    fn assist_settings_defaults_match_the_plan() {
        let s = AssistSettings::default();
        assert_eq!(s.propose, Assist::After);
        assert_eq!(s.assistant, AssistantMode::Floor);
        assert_eq!(s.pace, AssistPace::Fast);
        assert_eq!(s.kinds.len(), 4);
        assert!(!s.hide_overlay_from_capture && !s.hide_app_from_capture);
        assert_eq!((s.overlay_opacity, s.overlay_rows), (85, 4));
        assert!(!s.overlay_live_line && !s.overlay_auto_open);
        assert_eq!(s.backup(), None);
    }

    #[test]
    fn assist_settings_load_with_missing_fields_and_sanitize() {
        let s: AssistSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, AssistSettings::default());
        let mut s: AssistSettings = serde_json::from_str(
            r#"{"overlayOpacity": 5, "overlayRows": 99, "provider": " ", "kinds": ["info","info","answer","warn"], "assistant":"pick"}"#,
        )
        .unwrap();
        s.sanitize();
        assert_eq!((s.overlay_opacity, s.overlay_rows), (40, 8));
        assert_eq!(s.provider, None);
        assert_eq!(s.kinds, vec![SuggestionKind::Info, SuggestionKind::Warn]);
        assert!(
            s.shows(SuggestionKind::Answer)
                && s.shows(SuggestionKind::Warn)
                && !s.shows(SuggestionKind::Action)
        );
        s.overlay_opacity = 500;
        s.sanitize();
        assert_eq!(s.overlay_opacity, 100);
    }

    #[test]
    fn the_assistant_is_resolved_from_the_settings() {
        let orch = ("claude", "claude-opus-5-5");
        let mut s = AssistSettings::default();
        assert_eq!(
            s.resolve(orch),
            Some(("claude".into(), "claude-opus-5-5".into()))
        );
        s.assistant = AssistantMode::Pick;
        assert_eq!(
            s.resolve(orch),
            Some(("claude".into(), "claude-opus-5-5".into())),
            "pick with nothing set"
        );
        s.provider = Some("antigravity".into());
        assert_eq!(
            s.resolve(orch),
            Some(("antigravity".into(), "claude-opus-5-5".into()))
        );
        s.model = Some("m".into());
        assert_eq!(s.resolve(orch), Some(("antigravity".into(), "m".into())));
        s.backup_provider = Some("codex".into());
        assert_eq!(s.backup(), Some(("codex".into(), String::new())));
        s.assistant = AssistantMode::None;
        assert_eq!(s.resolve(orch), None);
    }

    #[test]
    fn live_info_loads_empty_and_round_trips() {
        let l: LiveInfo = serde_json::from_str("{}").unwrap();
        assert_eq!(l, LiveInfo::default());
        let l = LiveInfo {
            assistant: Some("meeting-assistant".into()),
            provider: Some("claude".into()),
            model: Some("m".into()),
            pace: AssistPace::Calm,
            state: LiveState::Stalled,
            segments: 412,
            suggestions: 23,
            max_behind_seconds: 9,
            skipped_seconds: 0,
            hidden_from_capture: true,
        };
        let j = serde_json::to_value(&l).unwrap();
        assert_eq!(j["maxBehindSeconds"], 9);
        assert_eq!(j["state"], "stalled");
        assert_eq!(j["pace"], "calm");
        assert_eq!(serde_json::from_value::<LiveInfo>(j).unwrap(), l);
    }

    #[test]
    fn overlay_state_lives_in_the_extra_keys_of_app_json() {
        let mut extra = Map::new();
        assert_eq!(OverlayState::from_extra(&extra), OverlayState::default());
        let o = OverlayState {
            detached: true,
            x: -20,
            y: 40,
            width: 400,
            height: 300,
            locked: true,
        };
        o.put_into(&mut extra);
        assert_eq!(extra["overlay"]["width"], 400);
        assert_eq!(OverlayState::from_extra(&extra), o);
        extra.insert("overlay".into(), json!("garbage"));
        assert_eq!(OverlayState::from_extra(&extra), OverlayState::default());
        extra.insert("overlay".into(), json!({"detached": true}));
        assert_eq!(OverlayState::from_extra(&extra).width, 380);
    }

    #[test]
    fn no_view_holds_tokens_cost_or_turn_counts() {
        let v = serde_json::to_string(&AssistView::default())
            .unwrap()
            .to_lowercase();
        let s = serde_json::to_string(&LiveInfo::default())
            .unwrap()
            .to_lowercase();
        let a = serde_json::to_string(&AssistSettings::default())
            .unwrap()
            .to_lowercase();
        for text in [v, s, a] {
            for bad in ["token", "cost", "turn", "budget", "cap\""] {
                assert!(!text.contains(bad), "{bad} in {text}");
            }
        }
    }

    #[test]
    fn assist_view_loads_from_nothing_and_names_states_in_kebab_case() {
        let v: AssistView = serde_json::from_str("{}").unwrap();
        assert_eq!(v.state, AssistState::Off);
        let j = serde_json::to_value(AssistView {
            state: AssistState::CatchingUp,
            reason: Some(StallReason::UsageLimit),
            resets_at: Some("2026-12-16T15:00:00Z".into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(j["state"], "catching-up");
        assert_eq!(j["reason"], "usage-limit");
        assert_eq!(j["resetsAt"], "2026-12-16T15:00:00Z");
    }

    #[test]
    fn log_data_has_the_fields_and_no_text() {
        let cards = vec!["AMN-1".to_owned()];
        let v = logdata::suggestion("m", 3, SuggestionKind::Warn, &cards);
        assert_eq!(v["seq"], 3);
        assert_eq!(v["kind"], "warn");
        assert_eq!(v["cards"][0], "AMN-1");
        assert!(v.get("text").is_none() && v.get("quote").is_none());
        assert_eq!(
            logdata::start("m", "a", "claude", "x")["provider"],
            "claude"
        );
        assert_eq!(
            logdata::stalled("m", StallReason::NoAnswer)["reason"],
            "no-answer"
        );
        assert_eq!(logdata::behind("m", 31)["seconds"], 31);
        assert_eq!(
            logdata::stop("m", "a", "meeting ended")["reason"],
            "meeting ended"
        );
        assert_eq!(logdata::refresh("m", "a")["agent"], "a");
    }
}
