//! `tasks.json`: the kanban of a floor (Feature 4) and its questions to the user (Feature 5).
//!
//! Several writers touch the file: agents edit it directly, the app assigns ticket keys and saves
//! the user's moves and answers. The app takes a file lock, re-reads, applies its change and
//! writes back ([`with_board`]). Fields the app does not know are kept as they are.

use crate::error::{Error, Result};
use crate::fsutil::{atomic_write_json, read_json};
use crate::layout::FloorLayout;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Todo,
    Doing,
    Blocked,
    Done,
}

impl Status {
    pub const ALL: [Status; 4] = [Status::Todo, Status::Doing, Status::Blocked, Status::Done];

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Todo => "todo",
            Status::Doing => "doing",
            Status::Blocked => "blocked",
            Status::Done => "done",
        }
    }

    /// Lenient parse: agents write `in_progress`, `In Progress`, `completed` and the like.
    pub fn parse(s: &str) -> Option<Status> {
        let k: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .collect();
        Some(match k.as_str() {
            "todo" | "open" | "backlog" | "new" | "pending" => Status::Todo,
            "doing" | "inprogress" | "wip" | "active" | "started" => Status::Doing,
            "blocked" | "waiting" | "onhold" => Status::Blocked,
            "done" | "complete" | "completed" | "closed" | "finished" => Status::Done,
            _ => return None,
        })
    }
}

fn status_lenient<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Status, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(v.as_str().and_then(Status::parse).unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// One entry of a card's `humanQA` array: a question for the user and, once given, the answer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HumanQa {
    /// The ask, in markdown.
    #[serde(default)]
    pub q: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<String>,
    /// Agent whose question it is; absent means floor wide (goes to the orchestrator).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<AskOption>,
    /// Index into `options` of the suggested choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<usize>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub multi: bool,
    /// The user's answer, as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<String>,
    /// Picked option indexes, from 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chosen: Vec<usize>,
    /// Id of the inbox message that carried the answer to the agent (app-written).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_message: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl HumanQa {
    pub fn is_open(&self) -> bool {
        self.a.as_deref().is_none_or(|a| a.trim().is_empty())
    }

    /// First non-empty line of the ask without markdown marks: a one-line label.
    pub fn headline(&self) -> String {
        let line = self
            .q
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        let t = line.trim_start_matches(['#', '>', '-', '*', ' ']);
        let t: String = t
            .chars()
            .filter(|c| !matches!(c, '`' | '*' | '_'))
            .collect();
        t.chars().take(120).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    /// Ticket key such as `AMN-12`. Agents leave it out; the app assigns it.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, deserialize_with = "status_lenient")]
    pub status: Status,
    /// Never cleared when the card is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deps: Vec<String>,
    #[serde(default, rename = "humanQA", skip_serializing_if = "Vec::is_empty")]
    pub human_qa: Vec<HumanQa>,
    /// Optional parent PRD key (e.g. `"PRD-1"`), M25.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prd: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Card {
    pub fn open_asks(&self) -> usize {
        if self.status == Status::Done {
            return 0;
        }
        self.human_qa.iter().filter(|q| q.is_open()).count()
    }
}

/// Where the cards sit in the file, so a save keeps the shape agents wrote.
#[derive(Debug, Clone, PartialEq)]
enum Shape {
    /// `[ {card}, ... ]`
    Array,
    /// `{ "<key>": [ {card}, ... ], ...other fields }`
    Object(String, Map<String, Value>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    pub cards: Vec<Card>,
    shape: Shape,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            cards: vec![],
            shape: Shape::Object("tasks".into(), Map::new()),
        }
    }
}

const CARD_KEYS: [&str; 3] = ["tasks", "cards", "items"];

impl Board {
    pub fn from_value(v: Value) -> std::result::Result<Self, String> {
        match v {
            Value::Array(a) => Ok(Self {
                cards: cards_from(a)?,
                shape: Shape::Array,
            }),
            Value::Object(mut m) => {
                let key = CARD_KEYS
                    .iter()
                    .find(|k| m.get(**k).is_some_and(Value::is_array))
                    .map(|k| (*k).to_owned());
                match key {
                    Some(k) => {
                        let Some(Value::Array(a)) = m.remove(&k) else {
                            unreachable!()
                        };
                        Ok(Self {
                            cards: cards_from(a)?,
                            shape: Shape::Object(k, m),
                        })
                    }
                    None => Ok(Self {
                        cards: vec![],
                        shape: Shape::Object("tasks".into(), m),
                    }),
                }
            }
            Value::Null => Ok(Self::default()),
            _ => Err("tasks.json must hold an array or an object".into()),
        }
    }

    pub fn to_value(&self) -> Value {
        let cards = Value::Array(
            self.cards
                .iter()
                .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
                .collect(),
        );
        match &self.shape {
            Shape::Array => cards,
            Shape::Object(key, rest) => {
                let mut m = Map::new();
                m.insert(key.clone(), cards);
                for (k, v) in rest {
                    m.insert(k.clone(), v.clone());
                }
                Value::Object(m)
            }
        }
    }

    /// Read `tasks.json`; a missing or empty file is an empty board.
    pub fn load(layout: &FloorLayout) -> Result<Self> {
        let p = layout.tasks();
        if !p.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(&p).map_err(|e| Error::io(&p, e))?;
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let v: Value = read_json_text(&p, &text)?;
        Self::from_value(v).map_err(Error::Invalid)
    }

    pub fn save(&self, layout: &FloorLayout) -> Result<()> {
        atomic_write_json(&layout.tasks(), &self.to_value())
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id.eq_ignore_ascii_case(id))
    }

    pub fn card_mut(&mut self, id: &str) -> Option<&mut Card> {
        self.cards
            .iter_mut()
            .find(|c| c.id.eq_ignore_ascii_case(id))
    }

    pub fn open_ask_count(&self) -> usize {
        self.cards.iter().map(Card::open_asks).sum()
    }

    /// Give every card without a key the next key, re-key later duplicates, fill missing
    /// `askedAt`. `next` is the floor's counter; it only ever grows. Returns what changed.
    pub fn normalize(&mut self, prefix: &str, next: &mut u64, now: &str) -> Normalized {
        let mut out = Normalized::default();
        // The counter must pass every existing number with this prefix.
        let head = format!("{}-", prefix.to_ascii_uppercase());
        for c in &self.cards {
            if let Some(n) =
                c.id.to_ascii_uppercase()
                    .strip_prefix(&head)
                    .and_then(|n| n.parse::<u64>().ok())
            {
                if *next <= n {
                    *next = n + 1;
                }
            }
        }
        let mut seen: HashSet<String> = HashSet::new();
        for c in &mut self.cards {
            let trimmed = c.id.trim().to_owned();
            if trimmed != c.id {
                c.id = trimmed;
            }
            let dup = !c.id.is_empty() && !seen.insert(c.id.to_ascii_uppercase());
            if c.id.is_empty() || dup {
                let old = std::mem::take(&mut c.id);
                loop {
                    c.id = format!("{prefix}-{next}");
                    *next += 1;
                    if seen.insert(c.id.to_ascii_uppercase()) {
                        break;
                    }
                }
                if dup {
                    out.rekeyed.push((old, c.id.clone()));
                } else {
                    out.assigned.push(c.id.clone());
                }
            }
            for q in &mut c.human_qa {
                if q.asked_at.is_none() {
                    q.asked_at = Some(now.to_owned());
                    out.stamped += 1;
                }
            }
            if let Some(raw_prd) = c.prd.clone() {
                let normalized = if raw_prd.trim().is_empty() {
                    None
                } else if let Some(canon) = crate::prd::normalize_prd_id(&raw_prd) {
                    Some(canon)
                } else {
                    Some(raw_prd.clone())
                };
                if normalized != c.prd {
                    c.prd = normalized;
                    out.prd_normalized += 1;
                }
            }
        }
        out
    }

    /// A card that is done keeps the assignee it had: when a writer dropped it, put it back.
    /// `last` maps card key to the assignee seen on the previous read. Returns the cards fixed.
    pub fn keep_assignees(&mut self, last: &HashMap<String, String>) -> Vec<String> {
        let mut fixed = vec![];
        for c in &mut self.cards {
            if c.status == Status::Done && c.assignee.as_deref().is_none_or(|a| a.trim().is_empty())
            {
                if let Some(a) = last.get(&c.id) {
                    c.assignee = Some(a.clone());
                    fixed.push(c.id.clone());
                }
            }
        }
        fixed
    }

    /// Every saved answer, keyed by card key and the question (`askedAt` plus text).
    pub fn answers_map(&self) -> HashMap<(String, String, String), SavedAnswer> {
        let mut m = HashMap::new();
        for c in &self.cards {
            for q in c.human_qa.iter().filter(|q| !q.is_open()) {
                if let Some(at) = &q.asked_at {
                    m.insert(
                        (c.id.clone(), at.clone(), q.q.clone()),
                        SavedAnswer {
                            a: q.a.clone(),
                            answered_at: q.answered_at.clone(),
                            chosen: q.chosen.clone(),
                            answer_message: q.answer_message.clone(),
                        },
                    );
                }
            }
        }
        m
    }

    /// What identifies each keyed card across a stale write: key to (title, first question).
    pub fn card_sigs(&self) -> HashMap<String, CardSig> {
        self.cards
            .iter()
            .filter(|c| !c.id.trim().is_empty())
            .map(|c| {
                (
                    c.id.clone(),
                    CardSig {
                        title: c.title.trim().to_owned(),
                        first_q: c.human_qa.first().map(|q| q.q.clone()),
                    },
                )
            })
            .collect()
    }

    /// A writer saved the file from an old copy that has no key on a card the app had keyed:
    /// give the card its old key back when exactly one earlier card matches by title (and by
    /// first question when it has one). Run before `normalize`. Returns (old key) per card fixed.
    pub fn reuse_keys(&mut self, known: &HashMap<String, CardSig>) -> Vec<String> {
        let mut fixed = vec![];
        let present: HashSet<String> = self
            .cards
            .iter()
            .filter(|c| !c.id.trim().is_empty())
            .map(|c| c.id.trim().to_ascii_uppercase())
            .collect();
        let mut used: HashSet<String> = present;
        for c in &mut self.cards {
            if !c.id.trim().is_empty() {
                continue;
            }
            let title = c.title.trim();
            if title.is_empty() {
                continue;
            }
            let fq = c.human_qa.first().map(|q| q.q.as_str());
            let cands: Vec<&String> = known
                .iter()
                .filter(|(k, s)| {
                    !used.contains(&k.to_ascii_uppercase())
                        && s.title.eq_ignore_ascii_case(title)
                        && (fq.is_none() || s.first_q.as_deref() == fq)
                })
                .map(|(k, _)| k)
                .collect();
            if let [only] = cands.as_slice() {
                used.insert(only.to_ascii_uppercase());
                c.id = (*only).clone();
                fixed.push(c.id.clone());
            }
        }
        fixed
    }

    /// A writer saved the file from an old copy and the user's answer is gone: put it back on
    /// every question that is open again and matches a saved one. A question with no `askedAt`
    /// (the writer left it out) matches by card key and text, and gets the saved `askedAt`
    /// back. Run before `normalize`, which would stamp a new time. Returns the cards fixed.
    pub fn restore_answers(
        &mut self,
        saved: &HashMap<(String, String, String), SavedAnswer>,
    ) -> Vec<String> {
        let mut fixed = vec![];
        for c in &mut self.cards {
            for q in c.human_qa.iter_mut().filter(|q| q.is_open()) {
                let hit = match &q.asked_at {
                    Some(at) => saved
                        .get(&(c.id.clone(), at.clone(), q.q.clone()))
                        .map(|s| (at.clone(), s)),
                    None => {
                        // Newest saved answer for this card and text wins.
                        saved
                            .iter()
                            .filter(|((k, _, t), _)| k == &c.id && t == &q.q)
                            .max_by(|a, b| a.0 .1.cmp(&b.0 .1))
                            .map(|((_, at, _), s)| (at.clone(), s))
                    }
                };
                if let Some((at, s)) = hit {
                    q.asked_at = Some(at);
                    q.a = s.a.clone();
                    q.answered_at = s.answered_at.clone();
                    q.chosen = s.chosen.clone();
                    q.answer_message = s.answer_message.clone();
                    fixed.push(c.id.clone());
                }
            }
        }
        fixed
    }

    /// Key to assignee for every card that has one.
    pub fn assignee_map(&self) -> HashMap<String, String> {
        self.cards
            .iter()
            .filter_map(|c| {
                c.assignee
                    .as_ref()
                    .filter(|a| !a.trim().is_empty())
                    .map(|a| (c.id.clone(), a.clone()))
            })
            .collect()
    }

    /// Add a card made by the user. The key comes from `next`.
    pub fn create(&mut self, prefix: &str, next: &mut u64, new: NewCard) -> Result<String> {
        let title = new.title.trim();
        if title.is_empty() {
            return Err(Error::Invalid("a card needs a title".into()));
        }
        self.cards.push(Card {
            title: title.to_owned(),
            status: new.status,
            assignee: new.assignee.filter(|a| !a.trim().is_empty()),
            priority: new.priority.map(Value::from),
            deps: new.deps,
            prd: new.prd.and_then(|p| crate::prd::normalize_prd_id(&p)),
            ..Card::default()
        });
        // Reuse `normalize` for the numbering so the rules live in one place.
        self.normalize(prefix, next, &crate::fsutil::now_iso())
            .assigned
            .pop()
            .ok_or_else(|| Error::Invalid("no key assigned".into()))
    }

    /// Add a blocked card with one open question from `app`. Returns the ticket key.
    pub fn add_app_question(
        &mut self,
        prefix: &str,
        next: &mut u64,
        now: &str,
        qn: AppQuestion,
    ) -> String {
        self.normalize(prefix, next, now);
        let id = format!("{prefix}-{next}");
        *next += 1;
        self.cards.push(Card {
            id: id.clone(),
            title: qn.title,
            status: Status::Blocked,
            assignee: qn.assignee,
            priority: qn.priority.map(Value::from),
            deps: vec![],
            human_qa: vec![HumanQa {
                q: qn.q,
                asked_at: Some(now.to_owned()),
                from: Some("app".into()),
                options: qn
                    .options
                    .into_iter()
                    .map(|label| AskOption {
                        label,
                        detail: None,
                    })
                    .collect(),
                recommended: qn.recommended,
                ..HumanQa::default()
            }],
            prd: None,
            extra: qn.extra,
        });
        id
    }

    /// Move a card to another column. The assignee stays as it is, also on `done`.
    pub fn move_to(&mut self, id: &str, to: Status) -> Result<Status> {
        let c = self
            .card_mut(id)
            .ok_or_else(|| Error::NotFound(format!("card {id}")))?;
        let from = c.status;
        c.status = to;
        Ok(from)
    }

    /// Move a card only when it is still in `from` (a board drag and drop, M27.5). A card that is
    /// gone or was moved elsewhere in the meantime is refused and left as it is.
    pub fn move_from(&mut self, id: &str, from: Status, to: Status) -> Result<()> {
        let c = self
            .card_mut(id)
            .ok_or_else(|| Error::NotFound(format!("{id} no longer exists")))?;
        if c.status != from {
            return Err(Error::Invalid(format!(
                "{} moved to {} elsewhere. Not moved.",
                c.id,
                c.status.as_str()
            )));
        }
        c.status = to;
        Ok(())
    }

    pub fn edit(&mut self, id: &str, patch: CardPatch) -> Result<()> {
        let c = self
            .card_mut(id)
            .ok_or_else(|| Error::NotFound(format!("card {id}")))?;
        if let Some(t) = patch.title {
            if t.trim().is_empty() {
                return Err(Error::Invalid("a card needs a title".into()));
            }
            c.title = t.trim().to_owned();
        }
        if let Some(a) = patch.assignee {
            c.assignee = a.filter(|a| !a.trim().is_empty());
        }
        if let Some(p) = patch.priority {
            c.priority = p.map(Value::from);
        }
        if let Some(d) = patch.deps {
            c.deps = d;
        }
        if let Some(prd) = patch.prd {
            c.prd = prd.and_then(|s| crate::prd::normalize_prd_id(&s));
        }
        Ok(())
    }

    /// Save the user's answer on a question. `text` may be empty when `chosen` names options.
    /// Returns the answer text as stored.
    pub fn answer(
        &mut self,
        id: &str,
        index: usize,
        text: &str,
        chosen: &[usize],
        now: &str,
    ) -> Result<String> {
        let c = self
            .card_mut(id)
            .ok_or_else(|| Error::NotFound(format!("card {id}")))?;
        let n = c.human_qa.len();
        let q = c
            .human_qa
            .get_mut(index)
            .ok_or_else(|| Error::NotFound(format!("question {index} on {id} (has {n})")))?;
        if !q.is_open() {
            return Err(Error::Exists(format!(
                "question {index} on {id} is already answered"
            )));
        }
        if let Some(bad) = chosen.iter().find(|i| **i >= q.options.len()) {
            return Err(Error::Invalid(format!("option {bad} does not exist")));
        }
        if chosen.len() > 1 && !q.multi {
            return Err(Error::Invalid("this question takes one option".into()));
        }
        let mut answer = text.trim().to_owned();
        if answer.is_empty() && !chosen.is_empty() {
            answer = chosen
                .iter()
                .map(|i| q.options[*i].label.clone())
                .collect::<Vec<_>>()
                .join("; ");
        }
        if answer.is_empty() {
            return Err(Error::Invalid("the answer is empty".into()));
        }
        q.a = Some(answer.clone());
        q.answered_at = Some(now.to_owned());
        q.chosen = chosen.to_vec();
        Ok(answer)
    }
}

fn read_json_text(p: &std::path::Path, text: &str) -> Result<Value> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| Error::json(p, e))
}

fn cards_from(a: Vec<Value>) -> std::result::Result<Vec<Card>, String> {
    a.into_iter()
        .enumerate()
        .map(|(i, v)| {
            // An unknown status word shows as `todo`; the agent's own word is kept in `statusWord`
            // so a save does not lose it (M3-R10).
            let word = v
                .get("status")
                .and_then(Value::as_str)
                .filter(|w| Status::parse(w).is_none())
                .map(str::to_owned);
            let mut c = serde_json::from_value::<Card>(v).map_err(|e| format!("card {i}: {e}"))?;
            if let Some(w) = word {
                c.extra.entry("statusWord").or_insert(Value::String(w));
            }
            Ok(c)
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Normalized {
    /// Keys given to cards that had none.
    pub assigned: Vec<String>,
    /// (old key, new key) of later duplicates.
    pub rekeyed: Vec<(String, String)>,
    /// Questions that got an `askedAt`.
    pub stamped: usize,
    /// Cards whose `prd` field was normalized or cleared (whitespace-only).
    pub prd_normalized: usize,
}

impl Normalized {
    pub fn changed(&self) -> bool {
        !self.assigned.is_empty()
            || !self.rekeyed.is_empty()
            || self.stamped > 0
            || self.prd_normalized > 0
    }
}

/// What identifies a card when its key was lost to a stale write.
#[derive(Debug, Clone, PartialEq)]
pub struct CardSig {
    pub title: String,
    pub first_q: Option<String>,
}

/// The answer fields of one question, remembered so a stale write cannot erase them.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedAnswer {
    pub a: Option<String>,
    pub answered_at: Option<String>,
    pub chosen: Vec<usize>,
    pub answer_message: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewCard {
    pub title: String,
    pub status: Status,
    pub assignee: Option<String>,
    pub priority: Option<i64>,
    pub deps: Vec<String>,
    pub prd: Option<String>,
}

/// A card the app makes by itself with one question for the user (approval of an automation, a
/// held webhook request, a guardrail pause). Blocked, with the question from `app`.
#[derive(Debug, Clone, Default)]
pub struct AppQuestion {
    pub title: String,
    pub assignee: Option<String>,
    /// The question, in markdown.
    pub q: String,
    /// Labels of the answer buttons.
    pub options: Vec<String>,
    pub recommended: Option<usize>,
    pub priority: Option<i64>,
    /// Extra card fields (for example `source`).
    pub extra: Map<String, Value>,
}

/// Fields to change; `None` leaves a field alone, `Some(None)` clears assignee or priority.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardPatch {
    pub title: Option<String>,
    pub assignee: Option<Option<String>>,
    pub priority: Option<Option<i64>>,
    pub deps: Option<Vec<String>>,
    pub prd: Option<Option<String>>,
}

/// File lock on `tasks.json.lock`: serialises app writers (several floors, several threads).
pub struct TasksLock {
    _file: std::fs::File,
}

impl TasksLock {
    pub fn acquire(layout: &FloorLayout, wait: Duration) -> Result<Self> {
        let path = layout.tasks_lock();
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| Error::io(p, e))?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| Error::io(&path, e))?;
        let t0 = Instant::now();
        loop {
            match fs4::FileExt::try_lock(&file) {
                Ok(()) => return Ok(Self { _file: file }),
                Err(fs4::TryLockError::WouldBlock) => {
                    if t0.elapsed() >= wait {
                        return Err(Error::Exists(
                            "tasks.json is locked by another writer".into(),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(fs4::TryLockError::Error(e)) => return Err(Error::io(&path, e)),
            }
        }
    }
}

/// Lock, re-read, let `f` change the board, write it back when `f` returned `Ok(true)`.
/// The file is read again under the lock, so a change an agent made a moment ago is kept.
pub fn with_board<T>(
    layout: &FloorLayout,
    f: impl FnOnce(&mut Board) -> Result<(T, bool)>,
) -> Result<T> {
    let _lock = TasksLock::acquire(layout, Duration::from_secs(3))?;
    let mut board = Board::load(layout)?;
    let (value, changed) = f(&mut board)?;
    if changed {
        board.save(layout)?;
    }
    Ok(value)
}

/// Strict reader used by tests and tools that want an error for a bad file.
pub fn read_board_json(layout: &FloorLayout) -> Result<Value> {
    read_json(&layout.tasks())
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
