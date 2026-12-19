//! Meeting recorder formats (milestone 10, plan-m10.md 2.3, 2.6, 2.7): `meeting.json`, the
//! transcript segment line, folder names, the readable transcript, the split into parts, the
//! `notes.md` section check, the `proposed-cards` reader and size estimates.
//!
//! Pure and synchronous. Capturing, speech and the state machine are `am-media` and `am-engine`.
//! Every struct has `serde(default)` on every field so a file written by an older or a newer
//! version loads; a `schema` above [`SCHEMA`] is listed as "made by a newer version" and is never
//! changed by this version.

use crate::error::{Error, Result};
use crate::fsutil;
use crate::media::VideoQuality;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// Version of `meeting.json` this build writes.
pub const SCHEMA: u32 = 1;
/// Above this many words the transcript is also written as parts (F18.6c).
pub const PARTS_ABOVE_WORDS: usize = 12_000;
/// Words per part.
pub const PART_WORDS: usize = 6_000;
/// A new paragraph after this many seconds in the same speaker's turn.
pub const PARAGRAPH_SECONDS: f64 = 30.0;

// ---- enums ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeetingMode {
    Video,
    #[default]
    Audio,
}

/// The start dialog's choice (Feature 19); `realtime` is enabled by milestone 11.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Assist {
    #[default]
    After,
    Realtime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MeetingState {
    #[default]
    Recording,
    Finishing,
    Transcribing,
    WritingNotes,
    Done,
    Failed,
    Interrupted,
}

impl MeetingState {
    pub fn as_str(self) -> &'static str {
        match self {
            MeetingState::Recording => "recording",
            MeetingState::Finishing => "finishing",
            MeetingState::Transcribing => "transcribing",
            MeetingState::WritingNotes => "writing-notes",
            MeetingState::Done => "done",
            MeetingState::Failed => "failed",
            MeetingState::Interrupted => "interrupted",
        }
    }
    /// A recording or a step is running now (the recording bar, "another meeting cannot start").
    pub fn is_active(self) -> bool {
        matches!(
            self,
            MeetingState::Recording
                | MeetingState::Finishing
                | MeetingState::Transcribing
                | MeetingState::WritingNotes
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FailedStep {
    Record,
    Transcribe,
    Notes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotesState {
    #[default]
    None,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    /// The microphone track.
    You,
    /// The system audio track.
    Others,
}

impl Speaker {
    pub fn label(self) -> &'static str {
        match self {
            Speaker::You => "You",
            Speaker::Others => "Others",
        }
    }
}

/// Which pass wrote a line (`live` lines are milestone 11's, replaced by `final` after the stop).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pass {
    #[default]
    Final,
    Live,
}

// ---- meeting.json --------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceInfo {
    /// `screen`, `window` or `none` (audio only).
    pub kind: String,
    /// `Display 1` or the window title.
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DevicesInfo {
    pub microphone: String,
    pub output: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechInfo {
    pub model: String,
    pub language: String,
    pub gpu: bool,
    /// Seconds the final pass took.
    pub seconds: u64,
    /// Segments dropped by the clean-up rules (counted, never hidden silently).
    pub dropped: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NotesInfo {
    /// "Write notes with an agent" was ticked in the start dialog.
    pub wanted: bool,
    /// Agent id of the notes temp.
    pub temp: Option<String>,
    pub state: NotesState,
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Seconds the notes temp ran.
    pub seconds: u64,
}

/// A proposed card read from `notes.md` and, once created, its ticket key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Proposal {
    pub index: usize,
    pub title: String,
    /// Ticket key such as `AMN-31`; `None` until the user clicked "Create card".
    pub card: Option<String>,
}

/// A stretch where the microphone was muted, in seconds from the start of the recording.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MuteSpan {
    pub from: f64,
    pub to: f64,
}

/// `meeting.json`: written by the app only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MeetingFile {
    pub schema: u32,
    /// The folder name.
    pub id: String,
    pub title: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub seconds: u64,
    pub mode: MeetingMode,
    pub assist: Assist,
    /// Realtime only (milestone 11): the `live` block. A meeting made by milestone 10 has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<crate::assist::LiveInfo>,
    pub state: MeetingState,
    pub failed_step: Option<FailedStep>,
    pub error: Option<String>,
    pub source: SourceInfo,
    pub devices: DevicesInfo,
    pub video_pieces: u32,
    pub video_ended_early: Option<String>,
    /// Why the recording stopped by itself (disk almost full, longest recording time); `None` when
    /// the user stopped it.
    pub stop_reason: Option<String>,
    pub speech: SpeechInfo,
    pub notes: NotesInfo,
    pub proposals: Vec<Proposal>,
    /// Microphone mute stretches (shown in `transcript.md`).
    pub mutes: Vec<MuteSpan>,
    /// Stretches where a device was lost and the gap is silence (marked, not hidden).
    pub device_gaps: Vec<MuteSpan>,
}

impl Default for MeetingFile {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            id: String::new(),
            title: String::new(),
            started_at: String::new(),
            ended_at: None,
            seconds: 0,
            mode: MeetingMode::default(),
            assist: Assist::default(),
            live: None,
            state: MeetingState::default(),
            failed_step: None,
            error: None,
            source: SourceInfo::default(),
            devices: DevicesInfo::default(),
            video_pieces: 0,
            video_ended_early: None,
            stop_reason: None,
            speech: SpeechInfo::default(),
            notes: NotesInfo::default(),
            proposals: vec![],
            mutes: vec![],
            device_gaps: vec![],
        }
    }
}

impl MeetingFile {
    /// Parse a `meeting.json` text. A broken file is an error (the list shows it as unreadable);
    /// missing fields take their defaults.
    pub fn parse(text: &str) -> Result<Self> {
        serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| Error::Invalid(format!("bad meeting.json: {e}")))
    }

    /// Read `meeting.json` of a meeting folder.
    pub fn read(meeting_dir: &Path) -> Result<Self> {
        let p = meeting_dir.join("meeting.json");
        let text = std::fs::read_to_string(&p).map_err(|e| Error::io(&p, e))?;
        let mut m = Self::parse(&text)?;
        if m.id.is_empty() {
            // an older or hand-made file: the folder name is the id
            m.id = meeting_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
        Ok(m)
    }

    /// Write `meeting.json` atomically. Refuses a file made by a newer version.
    pub fn write(&self, meeting_dir: &Path) -> Result<()> {
        if self.is_newer() {
            return Err(Error::Invalid(
                "meeting.json was made by a newer version and is not changed".into(),
            ));
        }
        fsutil::atomic_write_json(&meeting_dir.join("meeting.json"), self)
    }

    /// Made by a version newer than this one.
    pub fn is_newer(&self) -> bool {
        self.schema > SCHEMA
    }

    /// The summary line list entry.
    pub fn row(&self) -> MeetingRow {
        let cards_created = self.proposals.iter().filter(|p| p.card.is_some()).count() as u32;
        let cards_proposed = self.proposals.len() as u32;
        MeetingRow {
            id: self.id.clone(),
            title: self.title.clone(),
            started_at: self.started_at.clone(),
            seconds: self.seconds,
            mode: self.mode,
            state: self.state,
            failed_step: self.failed_step,
            notes: self.notes.state,
            notes_wanted: self.notes.wanted,
            cards_created,
            cards_proposed,
            recording_bytes: 0,
            recording_deleted: false,
            newer_version: self.is_newer(),
        }
    }
}

/// One line of the Meetings list.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingRow {
    pub id: String,
    pub title: String,
    pub started_at: String,
    pub seconds: u64,
    pub mode: MeetingMode,
    pub state: MeetingState,
    pub failed_step: Option<FailedStep>,
    pub notes: NotesState,
    pub notes_wanted: bool,
    pub cards_created: u32,
    pub cards_proposed: u32,
    pub recording_bytes: u64,
    pub recording_deleted: bool,
    /// "made by a newer version": shown, not changed.
    pub newer_version: bool,
}

/// What `FloorView.meeting` carries: drives the recording bar and the tab mark (F18.9a).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingView {
    pub id: String,
    pub title: String,
    pub state: MeetingState,
    /// Seconds recorded so far.
    pub seconds: u64,
    pub mode: MeetingMode,
    /// The microphone is muted.
    pub muted: bool,
    /// The assistant of a Realtime meeting (milestone 11); `None` for After finished.
    #[serde(default)]
    pub assist: Option<crate::assist::AssistView>,
}

/// Read every meeting of a `meetings\` folder, newest first. A missing folder is an empty list;
/// a folder with no or a broken `meeting.json` is skipped (the second item lists them).
pub fn list_meetings(meetings_dir: &Path) -> (Vec<MeetingFile>, Vec<String>) {
    let mut ok = vec![];
    let mut broken = vec![];
    let Ok(rd) = std::fs::read_dir(meetings_dir) else {
        return (ok, broken);
    };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        match MeetingFile::read(&p) {
            Ok(m) => ok.push(m),
            Err(_) => broken.push(e.file_name().to_string_lossy().into_owned()),
        }
    }
    // folder names start with the start time, so the name order is the time order
    ok.sort_by(|a, b| b.id.cmp(&a.id));
    broken.sort();
    (ok, broken)
}

// ---- folder names --------------------------------------------------------------------------

/// Longest title part of a folder name.
pub const SLUG_MAX: usize = 40;

/// Lower case, anything that is not a letter or digit becomes one `-`, no `-` at the ends, cut at
/// [`SLUG_MAX`] characters. An empty result is `meeting`.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut dash = true; // swallows a leading dash
    for c in title.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    let cut: String = out.chars().take(SLUG_MAX).collect();
    let cut = cut.trim_matches('-').to_owned();
    if cut.is_empty() {
        "meeting".to_owned()
    } else {
        cut
    }
}

/// `YYYY-MM-DD_HH-mm_<slug>` from the local start time.
pub fn folder_name(local_start: chrono::NaiveDateTime, title: &str) -> String {
    format!("{}_{}", local_start.format("%Y-%m-%d_%H-%M"), slug(title))
}

/// `name`, or `name-2`, `name-3`, ... when a folder of that name exists in `meetings_dir`.
pub fn unique_folder_name(meetings_dir: &Path, name: &str) -> String {
    if !meetings_dir.join(name).exists() {
        return name.to_owned();
    }
    let mut n = 2;
    loop {
        let cand = format!("{name}-{n}");
        if !meetings_dir.join(&cand).exists() {
            return cand;
        }
        n += 1;
    }
}

// ---- transcript ----------------------------------------------------------------------------

/// One line of `transcript.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Segment {
    pub seq: u32,
    /// Seconds from the start of the recording.
    pub t0: f64,
    pub t1: f64,
    pub speaker: Speaker,
    /// Language code of the piece (`id`, `en`, ...); empty when unknown.
    pub lang: String,
    pub text: String,
    pub pass: Pass,
}

impl Default for Segment {
    fn default() -> Self {
        Self {
            seq: 0,
            t0: 0.0,
            t1: 0.0,
            speaker: Speaker::You,
            lang: String::new(),
            text: String::new(),
            pass: Pass::Final,
        }
    }
}

impl Segment {
    pub fn view(&self) -> SegmentView {
        SegmentView {
            seq: self.seq,
            t0: self.t0,
            t1: self.t1,
            speaker: self.speaker,
            lang: self.lang.clone(),
            text: self.text.clone(),
            pass: self.pass,
        }
    }
}

/// The segment as the UI gets it in `MeetingEvent::Segment`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentView {
    pub seq: u32,
    pub t0: f64,
    pub t1: f64,
    pub speaker: Speaker,
    pub lang: String,
    pub text: String,
    pub pass: Pass,
}

/// Parse `transcript.jsonl`: blank and broken lines are skipped; segments come back in time order
/// (by `t0`, then `seq`).
pub fn parse_segments(text: &str) -> Vec<Segment> {
    let mut v: Vec<Segment> = text
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty())
        .filter_map(|l| serde_json::from_str::<Segment>(l).ok())
        .collect();
    v.sort_by(|a, b| {
        a.t0.partial_cmp(&b.t0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.seq.cmp(&b.seq))
    });
    v
}

/// The text of `transcript.jsonl` for these segments (one JSON object per line).
pub fn segments_to_jsonl(segments: &[Segment]) -> String {
    let mut s = String::new();
    for g in segments {
        if let Ok(l) = serde_json::to_string(g) {
            s.push_str(&l);
            s.push('\n');
        }
    }
    s
}

/// `HH:MM:SS` (hours are not cut at 24).
pub fn hms(seconds: f64) -> String {
    let t = if seconds.is_finite() && seconds > 0.0 {
        seconds as u64
    } else {
        0
    };
    format!("{:02}:{:02}:{:02}", t / 3600, (t % 3600) / 60, t % 60)
}

pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Header of `transcript.md`.
pub fn transcript_header(m: &MeetingFile) -> String {
    let mut s = format!(
        "# {}\n\n",
        if m.title.trim().is_empty() {
            "Meeting"
        } else {
            m.title.trim()
        }
    );
    s.push_str(&format!("- Date: {}\n", m.started_at));
    s.push_str(&format!("- Length: {}\n", hms(m.seconds as f64)));
    if !m.speech.model.is_empty() {
        s.push_str(&format!("- Model: {}\n", m.speech.model));
    }
    if !m.speech.language.is_empty() {
        s.push_str(&format!("- Language: {}\n", m.speech.language));
    }
    s
}

/// The paragraphs of the readable transcript: `[00:01:01] You: ...`, a new paragraph when the
/// speaker changes or after [`PARAGRAPH_SECONDS`]; muted stretches (and lost-device gaps) are
/// lines of their own in time order. Empty segments are skipped.
pub fn transcript_paragraphs(
    segments: &[Segment],
    mutes: &[MuteSpan],
    gaps: &[MuteSpan],
) -> Vec<String> {
    enum Item<'a> {
        Seg(&'a Segment),
        Mark(f64, String),
    }
    let mut items: Vec<(f64, Item)> = vec![];
    for g in segments.iter().filter(|g| !g.text.trim().is_empty()) {
        items.push((g.t0, Item::Seg(g)));
    }
    for m in mutes {
        items.push((
            m.from,
            Item::Mark(
                m.from,
                format!("[microphone muted {} to {}]", hms(m.from), hms(m.to)),
            ),
        ));
    }
    for m in gaps {
        items.push((
            m.from,
            Item::Mark(
                m.from,
                format!("[sound lost {} to {}]", hms(m.from), hms(m.to)),
            ),
        ));
    }
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut out: Vec<String> = vec![];
    let mut cur: Option<(Speaker, f64, String)> = None;
    for (_, it) in items {
        match it {
            Item::Mark(at, line) => {
                if let Some((_, _, p)) = cur.take() {
                    out.push(p);
                }
                let _ = at;
                out.push(line);
            }
            Item::Seg(g) => {
                let text = g.text.trim();
                match cur.as_mut() {
                    Some((sp, start, p))
                        if *sp == g.speaker && g.t0 - *start < PARAGRAPH_SECONDS =>
                    {
                        p.push(' ');
                        p.push_str(text);
                    }
                    _ => {
                        if let Some((_, _, p)) = cur.take() {
                            out.push(p);
                        }
                        cur = Some((
                            g.speaker,
                            g.t0,
                            format!("[{}] {}: {}", hms(g.t0), g.speaker.label(), text),
                        ));
                    }
                }
            }
        }
    }
    if let Some((_, _, p)) = cur {
        out.push(p);
    }
    out
}

/// The whole `transcript.md`.
pub fn transcript_md(m: &MeetingFile, segments: &[Segment]) -> String {
    let paras = transcript_paragraphs(segments, &m.mutes, &m.device_gaps);
    let mut s = transcript_header(m);
    s.push('\n');
    s.push_str(&paras.join("\n\n"));
    s.push('\n');
    s
}

/// Split paragraphs into parts of at most `per_part` words, a paragraph never cut unless it is
/// longer than a part on its own. Returns no parts (empty) when the whole text is at most
/// `above` words: nothing to split.
pub fn split_parts(paragraphs: &[String], above: usize, per_part: usize) -> Vec<String> {
    let total: usize = paragraphs.iter().map(|p| word_count(p)).sum();
    if total <= above || per_part == 0 {
        return vec![];
    }
    let mut parts: Vec<Vec<String>> = vec![vec![]];
    let mut words = 0usize;
    for p in paragraphs {
        let n = word_count(p);
        if n > per_part {
            // a long paragraph is cut by words, starting a fresh part
            let all: Vec<&str> = p.split_whitespace().collect();
            for chunk in all.chunks(per_part) {
                if words > 0 {
                    parts.push(vec![]);
                }
                parts.last_mut().unwrap().push(chunk.join(" "));
                words = chunk.len();
            }
            continue;
        }
        if words + n > per_part && words > 0 {
            parts.push(vec![]);
            words = 0;
        }
        parts.last_mut().unwrap().push(p.clone());
        words += n;
    }
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|p| p.join("\n\n") + "\n")
        .collect()
}

/// The parts of the transcript with the plan's numbers (12,000 and 6,000 words).
pub fn transcript_parts(m: &MeetingFile, segments: &[Segment]) -> Vec<String> {
    let paras = transcript_paragraphs(segments, &m.mutes, &m.device_gaps);
    split_parts(&paras, PARTS_ABOVE_WORDS, PART_WORDS)
}

// ---- notes.md ------------------------------------------------------------------------------

/// The sections `notes.md` must have, in order (F18.6d).
pub const NOTES_SECTIONS: [&str; 6] = [
    "Summary",
    "Decisions",
    "Action items",
    "Proposed cards",
    "Links to cards and work",
    "Open questions",
];

/// Heading of the section the app appends after a card is created.
pub const CARDS_CREATED_HEADING: &str = "## Cards created";

/// The `## ` headings of [`NOTES_SECTIONS`] that `notes` lacks (case-insensitive, trailing
/// spaces and colons ignored). Empty means the check passes.
pub fn missing_sections(notes: &str) -> Vec<&'static str> {
    let heads: Vec<String> = notes
        .lines()
        .filter_map(|l| l.trim_end().strip_prefix("## "))
        .map(|h| h.trim().trim_end_matches(':').trim().to_lowercase())
        .collect();
    NOTES_SECTIONS
        .iter()
        .copied()
        .filter(|s| !heads.iter().any(|h| *h == s.to_lowercase()))
        .collect()
}

/// A card the notes temp proposes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProposedCard {
    pub title: String,
    pub detail: String,
    /// Agent id, or empty for no assignee.
    pub assignee: String,
    /// `low`, `medium` or `high`; anything else reads as `medium`.
    pub priority: String,
    /// Time in the recording the idea came from, `HH:MM:SS`.
    pub at: String,
}

/// What [`read_proposed_cards`] found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProposedRead {
    pub cards: Vec<ProposedCard>,
    /// Why there are no or fewer proposals ("shown as a hint"); `None` when all is well.
    pub hint: Option<String>,
}

/// Read the fenced block marked `proposed-cards` of `notes.md`. Broken input never fails: no
/// block, bad JSON or a non-list give no proposals and a hint; an item without a title is
/// skipped and counted in the hint; priority is cleaned to `low | medium | high`.
pub fn read_proposed_cards(notes: &str) -> ProposedRead {
    let Some(body) = fenced_block(notes, "proposed-cards") else {
        return ProposedRead {
            cards: vec![],
            hint: Some("no proposed-cards block in the notes".into()),
        };
    };
    let value: Value = match serde_json::from_str(body.trim()) {
        Ok(v) => v,
        Err(e) => {
            return ProposedRead {
                cards: vec![],
                hint: Some(format!("the proposed-cards block is not valid JSON: {e}")),
            }
        }
    };
    let Value::Array(items) = value else {
        return ProposedRead {
            cards: vec![],
            hint: Some("the proposed-cards block is not a list".into()),
        };
    };
    let mut cards = vec![];
    let mut skipped = 0usize;
    for it in items {
        match serde_json::from_value::<ProposedCard>(it) {
            Ok(mut c) if !c.title.trim().is_empty() => {
                c.title = c.title.trim().to_owned();
                c.priority = match c.priority.trim().to_lowercase().as_str() {
                    "low" => "low",
                    "high" => "high",
                    _ => "medium",
                }
                .to_owned();
                cards.push(c);
            }
            _ => skipped += 1,
        }
    }
    let hint =
        (skipped > 0).then(|| format!("{skipped} proposal(s) had no title and were left out"));
    ProposedRead { cards, hint }
}

/// The text inside the first code fence whose info string is `tag` (``` or ~~~).
fn fenced_block<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let mut pos = 0usize;
    let mut start: Option<usize> = None;
    let mut fence = "";
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        match start {
            None => {
                for f in ["```", "~~~"] {
                    if let Some(info) = t.strip_prefix(f) {
                        if info.trim().eq_ignore_ascii_case(tag) {
                            start = Some(pos + line.len());
                            fence = f;
                        }
                        break;
                    }
                }
            }
            Some(s) => {
                if t.starts_with(fence)
                    && t.trim_start_matches(fence.chars().next().unwrap())
                        .is_empty()
                {
                    return Some(&text[s..pos]);
                }
            }
        }
        pos += line.len();
    }
    // an unclosed block: take what is left, so a cut-off note still yields its cards
    start.map(|s| &text[s..])
}

/// Text of a section: lines after `## <name>` up to the next `## ` heading.
pub fn section_text(notes: &str, name: &str) -> Option<String> {
    let mut found = false;
    let mut out = String::new();
    for l in notes.lines() {
        if let Some(h) = l.trim_end().strip_prefix("## ") {
            if found {
                break;
            }
            found = h
                .trim()
                .trim_end_matches(':')
                .trim()
                .eq_ignore_ascii_case(name);
            continue;
        }
        if found {
            out.push_str(l);
            out.push('\n');
        }
    }
    found.then(|| out.trim().to_owned())
}

/// `notes` with `- <key>: <title>` appended under `## Cards created` (made at the end when it is
/// not there yet).
pub fn append_card_created(notes: &str, key: &str, title: &str) -> String {
    let line = format!("- {key}: {}", title.trim().replace('\n', " "));
    let mut s = notes.trim_end().to_owned();
    if s.lines().any(|l| l.trim_end() == CARDS_CREATED_HEADING) {
        s.push('\n');
        s.push_str(&line);
    } else {
        s.push_str("\n\n");
        s.push_str(CARDS_CREATED_HEADING);
        s.push_str("\n\n");
        s.push_str(&line);
    }
    s.push('\n');
    s
}

// ---- sizes and free space ------------------------------------------------------------------

/// Bytes of `audio.wav` per hour: 16 kHz, 16 bit, 2 channels.
pub const AUDIO_BYTES_PER_HOUR: u64 = 16_000 * 2 * 2 * 3600;
/// Start is refused under this free space.
pub const REFUSE_BELOW_BYTES: u64 = 500 * 1024 * 1024;
/// A running recording stops by itself under this free space.
pub const STOP_BELOW_BYTES: u64 = 300 * 1024 * 1024;
/// A warning shows when there is room for fewer than this many hours.
pub const WARN_BELOW_HOURS: f64 = 2.0;

/// Estimated bytes per hour of a meeting (*unverified, measured in M10-B01*): the audio file,
/// plus for video about 0.8 GB at 720p and 1.4 GB at 1080p, scaled by quality (low 0.6, normal 1,
/// high 1.6). `height` is the recorded picture height; `None` is taken as 1080.
pub fn estimate_bytes_per_hour(
    mode: MeetingMode,
    height: Option<u32>,
    quality: VideoQuality,
) -> u64 {
    const GB: f64 = 1_000_000_000.0;
    match mode {
        MeetingMode::Audio => AUDIO_BYTES_PER_HOUR,
        MeetingMode::Video => {
            let base = if height.unwrap_or(1080) <= 720 {
                0.8
            } else {
                1.4
            };
            let q = match quality {
                VideoQuality::Low => 0.6,
                VideoQuality::Normal => 1.0,
                VideoQuality::High => 1.6,
            };
            AUDIO_BYTES_PER_HOUR + (base * q * GB) as u64
        }
    }
}

/// What the start dialog does with the free space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpaceCheck {
    Ok,
    /// Room for this many hours only.
    Warn {
        hours: f64,
    },
    Refuse,
}

pub fn check_free_space(free_bytes: u64, per_hour: u64) -> SpaceCheck {
    if free_bytes < REFUSE_BELOW_BYTES {
        return SpaceCheck::Refuse;
    }
    let hours = free_bytes as f64 / per_hour.max(1) as f64;
    if hours < WARN_BELOW_HOURS {
        SpaceCheck::Warn { hours }
    } else {
        SpaceCheck::Ok
    }
}

/// The running recording must stop now (free space or the longest time).
pub fn must_stop(free_bytes: u64, seconds: u64, longest_seconds: u64) -> Option<&'static str> {
    if free_bytes < STOP_BELOW_BYTES {
        Some("the disk is almost full")
    } else if seconds >= longest_seconds {
        Some("the longest recording time was reached")
    } else {
        None
    }
}

// ---- tests ---------------------------------------------------------------------------------

#[cfg(test)]
#[allow(clippy::field_reassign_with_default, clippy::cloned_ref_to_slice_refs)]
mod tests {
    use super::*;

    fn seg(seq: u32, t0: f64, t1: f64, sp: Speaker, text: &str) -> Segment {
        Segment {
            seq,
            t0,
            t1,
            speaker: sp,
            lang: "en".into(),
            text: text.into(),
            pass: Pass::Final,
        }
    }

    #[test]
    fn meeting_json_with_missing_fields_loads_with_defaults() {
        let m = MeetingFile::parse(r#"{"title":"Weekly sync","state":"transcribing"}"#).unwrap();
        assert_eq!(m.title, "Weekly sync");
        assert_eq!(m.state, MeetingState::Transcribing);
        assert_eq!(m.schema, SCHEMA);
        assert_eq!(m.mode, MeetingMode::Audio);
        assert_eq!(m.assist, Assist::After);
        assert!(m.proposals.is_empty() && m.ended_at.is_none());
        let m = MeetingFile::parse("{}").unwrap();
        assert_eq!(m, MeetingFile::default());
        assert!(MeetingFile::parse("{ nope").is_err());
    }

    #[test]
    fn meeting_json_of_the_plan_loads() {
        let text = r#"{ "schema": 1, "id": "2026-11-15_14-30_weekly-sync", "title": "Weekly sync",
          "startedAt": "2026-11-15T14:30:00+07:00", "endedAt": null, "seconds": 3611,
          "mode": "video", "assist": "realtime", "state": "writing-notes",
          "failedStep": "notes", "error": "x",
          "source": { "kind": "window", "name": "Zoom", "width": 1920, "height": 1080, "fps": 15 },
          "devices": { "microphone": "Mic", "output": "Speakers" },
          "videoPieces": 7, "videoEndedEarly": "the window was closed",
          "speech": { "model": "large-v3-turbo", "language": "auto-id-en", "gpu": true, "seconds": 212 },
          "notes": { "wanted": true, "temp": "worker-x", "state": "running", "provider": "claude", "model": "m" },
          "proposals": [ { "index": 0, "title": "T", "card": "AMN-31" }, { "index": 1, "title": "U", "card": null } ] }"#;
        let m = MeetingFile::parse(text).unwrap();
        assert_eq!(m.mode, MeetingMode::Video);
        assert_eq!(m.assist, Assist::Realtime);
        assert_eq!(m.state, MeetingState::WritingNotes);
        assert_eq!(m.failed_step, Some(FailedStep::Notes));
        assert_eq!(m.source.kind, "window");
        assert_eq!(m.video_pieces, 7);
        assert_eq!(m.notes.state, NotesState::Running);
        assert!(m.notes.wanted);
        assert_eq!(m.proposals[0].card.as_deref(), Some("AMN-31"));
        assert_eq!(m.proposals[1].card, None);
        let row = m.row();
        assert!(row.notes_wanted);
        assert_eq!((row.cards_created, row.cards_proposed), (1, 2));
        assert_eq!(m.speech.dropped, 0, "a field added later defaults");
    }

    #[test]
    fn unknown_fields_are_ignored_and_a_newer_schema_is_not_rewritten() {
        let d = crate::testutil::tempdir();
        std::fs::write(
            d.join("meeting.json"),
            r#"{"schema": 2, "title":"Future", "newThing": [1,2]}"#,
        )
        .unwrap();
        let m = MeetingFile::read(&d).unwrap();
        assert!(m.is_newer());
        assert!(m.row().newer_version);
        let before = std::fs::read_to_string(d.join("meeting.json")).unwrap();
        assert!(m.write(&d).is_err());
        assert_eq!(
            std::fs::read_to_string(d.join("meeting.json")).unwrap(),
            before
        );
    }

    #[test]
    fn write_then_read_round_trips_and_an_empty_id_is_the_folder_name() {
        let d = crate::testutil::tempdir().join("2026-11-15_14-30_x");
        let mut m = MeetingFile::default();
        m.title = "X".into();
        m.mutes.push(MuteSpan { from: 1.0, to: 2.0 });
        m.write(&d).unwrap();
        let back = MeetingFile::read(&d).unwrap();
        assert_eq!(back.id, "2026-11-15_14-30_x");
        assert_eq!(back.mutes, m.mutes);
        assert_eq!(back.title, "X");
    }

    #[test]
    fn state_strings_and_activity() {
        assert_eq!(MeetingState::WritingNotes.as_str(), "writing-notes");
        assert_eq!(
            serde_json::to_string(&MeetingState::WritingNotes).unwrap(),
            "\"writing-notes\""
        );
        assert!(MeetingState::Recording.is_active() && MeetingState::Transcribing.is_active());
        assert!(!MeetingState::Done.is_active() && !MeetingState::Interrupted.is_active());
        assert!(!MeetingState::Failed.is_active());
    }

    #[test]
    fn list_of_a_missing_folder_is_empty_and_broken_ones_are_named() {
        let d = crate::testutil::tempdir();
        let (ok, broken) = list_meetings(&d.join("meetings"));
        assert!(ok.is_empty() && broken.is_empty());
        let md = d.join("meetings");
        for (name, body) in [
            ("2026-11-15_09-00_a", Some(r#"{"title":"A"}"#)),
            ("2026-11-16_09-00_b", Some(r#"{"title":"B"}"#)),
            ("2026-11-14_09-00_bad", Some("{ broken")),
            ("2026-11-13_09-00_none", None),
        ] {
            let p = md.join(name);
            std::fs::create_dir_all(&p).unwrap();
            if let Some(b) = body {
                std::fs::write(p.join("meeting.json"), b).unwrap();
            }
        }
        std::fs::write(md.join("stray.txt"), "x").unwrap();
        let (ok, broken) = list_meetings(&md);
        assert_eq!(
            ok.iter().map(|m| m.title.as_str()).collect::<Vec<_>>(),
            ["B", "A"]
        );
        assert_eq!(broken.len(), 2);
    }

    #[test]
    fn folder_names() {
        let t = chrono::NaiveDate::from_ymd_opt(2026, 11, 15)
            .unwrap()
            .and_hms_opt(14, 30, 59)
            .unwrap();
        assert_eq!(
            folder_name(t, "Weekly sync"),
            "2026-11-15_14-30_weekly-sync"
        );
        assert_eq!(folder_name(t, ""), "2026-11-15_14-30_meeting");
        assert_eq!(folder_name(t, "  !!  "), "2026-11-15_14-30_meeting");
        assert_eq!(slug("  A  --  B/C: D "), "a-b-c-d");
        let long = "word ".repeat(30);
        let s = slug(&long);
        assert!(s.chars().count() <= SLUG_MAX && !s.ends_with('-'), "{s}");
        assert_eq!(slug("Rapat Mingguan Tim"), "rapat-mingguan-tim");
    }

    #[test]
    fn a_taken_folder_name_gets_a_number() {
        let d = crate::testutil::tempdir();
        assert_eq!(unique_folder_name(&d, "m"), "m");
        std::fs::create_dir(d.join("m")).unwrap();
        assert_eq!(unique_folder_name(&d, "m"), "m-2");
        std::fs::create_dir(d.join("m-2")).unwrap();
        assert_eq!(unique_folder_name(&d, "m"), "m-3");
    }

    #[test]
    fn segments_parse_in_time_order_and_skip_broken_lines() {
        let text = "\u{feff}{\"seq\":2,\"t0\":5.0,\"t1\":6.0,\"speaker\":\"others\",\"text\":\"b\"}\n\nnot json\n{\"seq\":1,\"t0\":1.5,\"t1\":3,\"speaker\":\"you\",\"lang\":\"id\",\"text\":\"a\",\"pass\":\"live\"}\n{\"t0\":2}\n";
        let v = parse_segments(text);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].t0, 1.5);
        assert_eq!(v[0].pass, Pass::Live);
        assert_eq!(v[0].speaker, Speaker::You);
        assert_eq!(v[1].text, "", "missing fields default");
        assert_eq!(v[2].pass, Pass::Final);
        let back = parse_segments(&segments_to_jsonl(&v));
        assert_eq!(back, v);
        assert!(segments_to_jsonl(&v).lines().count() == 3);
    }

    #[test]
    fn hms_formats() {
        assert_eq!(hms(61.9), "00:01:01");
        assert_eq!(hms(3661.0), "01:01:01");
        assert_eq!(hms(-3.0), "00:00:00");
        assert_eq!(hms(f64::NAN), "00:00:00");
        assert_eq!(hms(100.0 * 3600.0), "100:00:00");
    }

    #[test]
    fn transcript_text_has_speakers_times_paragraphs_and_mute_lines() {
        let segs = vec![
            seg(2, 65.0, 70.0, Speaker::Others, "Hello there."),
            seg(1, 61.2, 64.0, Speaker::You, "Hi."),
            seg(3, 70.0, 75.0, Speaker::Others, "How are you?"),
            seg(
                4,
                120.0,
                125.0,
                Speaker::Others,
                "Later, a new paragraph after thirty seconds.",
            ),
            seg(5, 130.0, 131.0, Speaker::You, "  "),
            seg(6, 800.0, 805.0, Speaker::You, "After the mute."),
        ];
        let mut m = MeetingFile::default();
        m.title = "Weekly sync".into();
        m.seconds = 900;
        m.started_at = "2026-11-15 14:30".into();
        m.speech.model = "large-v3-turbo".into();
        m.speech.language = "auto-id-en".into();
        m.mutes.push(MuteSpan {
            from: 730.0,
            to: 842.0,
        });
        let md = transcript_md(&m, &parse_segments(&segments_to_jsonl(&segs)));
        assert!(md.starts_with("# Weekly sync\n"));
        assert!(md.contains("- Length: 00:15:00"));
        assert!(md.contains("- Model: large-v3-turbo"));
        let paras = transcript_paragraphs(&segs, &m.mutes, &[]);
        assert_eq!(
            paras,
            vec![
                "[00:01:01] You: Hi.",
                "[00:01:05] Others: Hello there. How are you?",
                "[00:02:00] Others: Later, a new paragraph after thirty seconds.",
                "[microphone muted 00:12:10 to 00:14:02]",
                "[00:13:20] You: After the mute.",
            ]
        );
        // a speaker's turn longer than 30 seconds starts a new paragraph
        let long = vec![
            seg(1, 0.0, 5.0, Speaker::You, "one"),
            seg(2, 20.0, 25.0, Speaker::You, "two"),
            seg(3, 31.0, 35.0, Speaker::You, "three"),
        ];
        assert_eq!(
            transcript_paragraphs(&long, &[], &[]),
            vec!["[00:00:00] You: one two", "[00:00:31] You: three"]
        );
        assert!(transcript_paragraphs(&[], &[], &[]).is_empty());
    }

    #[test]
    fn device_gaps_are_marked() {
        let p = transcript_paragraphs(
            &[seg(1, 0.0, 1.0, Speaker::You, "a")],
            &[],
            &[MuteSpan {
                from: 10.0,
                to: 14.0,
            }],
        );
        assert_eq!(p[1], "[sound lost 00:00:10 to 00:00:14]");
    }

    fn para(words: usize) -> String {
        vec!["w"; words].join(" ")
    }

    #[test]
    fn short_transcripts_are_not_split() {
        let paras = vec![para(5_000), para(7_000)];
        assert!(split_parts(&paras, PARTS_ABOVE_WORDS, PART_WORDS).is_empty());
        assert!(split_parts(&[], PARTS_ABOVE_WORDS, PART_WORDS).is_empty());
    }

    #[test]
    fn long_transcripts_split_into_parts_of_at_most_6000_words() {
        let paras: Vec<String> = (0..30).map(|_| para(500)).collect(); // 15,000 words
        let parts = split_parts(&paras, PARTS_ABOVE_WORDS, PART_WORDS);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| word_count(p) <= PART_WORDS));
        assert_eq!(parts.iter().map(|p| word_count(p)).sum::<usize>(), 15_000);
        // paragraph boundaries stay whole
        assert!(parts[0].contains("\n\n"));
    }

    #[test]
    fn one_huge_paragraph_is_cut_by_words() {
        let paras = vec![para(100), para(13_000)];
        let parts = split_parts(&paras, PARTS_ABOVE_WORDS, PART_WORDS);
        assert!(
            parts.iter().all(|p| word_count(p) <= PART_WORDS),
            "{:?}",
            parts.iter().map(|p| word_count(p)).collect::<Vec<_>>()
        );
        assert_eq!(parts.iter().map(|p| word_count(p)).sum::<usize>(), 13_100);
    }

    #[test]
    fn transcript_parts_use_the_plan_numbers() {
        let segs: Vec<Segment> = (0..40)
            .map(|i| {
                seg(
                    i,
                    i as f64 * 100.0,
                    i as f64 * 100.0 + 50.0,
                    Speaker::You,
                    &para(400),
                )
            })
            .collect();
        // 16,000 words in 40 paragraphs (a new one every 100 s)
        let parts = transcript_parts(&MeetingFile::default(), &segs);
        assert!(parts.len() >= 3 && parts.iter().all(|p| word_count(p) <= 6_000));
        let short = transcript_parts(&MeetingFile::default(), &segs[..5]);
        assert!(short.is_empty());
    }

    const GOOD_NOTES: &str = "# Weekly sync\n\n## Summary\nx\n\n## Decisions\nNone\n\n## Action items\nNone\n\n## Proposed cards\n\n```proposed-cards\n[]\n```\n\n## Links to cards and work\nNone\n\n## Open questions\nNone\n";

    #[test]
    fn section_check() {
        assert!(missing_sections(GOOD_NOTES).is_empty());
        let bad = GOOD_NOTES.replace("## Decisions\nNone\n\n", "");
        assert_eq!(missing_sections(&bad), vec!["Decisions"]);
        assert_eq!(missing_sections("").len(), 6);
        // case, trailing colon and spaces are tolerated; a deeper heading is not a section
        let loose = GOOD_NOTES.replace("## Summary", "##  summary:  ");
        assert!(missing_sections(&loose).is_empty());
        let deep = GOOD_NOTES.replace("## Open questions", "### Open questions");
        assert_eq!(missing_sections(&deep), vec!["Open questions"]);
    }

    #[test]
    fn proposed_cards_are_read() {
        let notes = GOOD_NOTES.replace(
            "[]",
            r#"[ { "title": " Fix the login ", "detail": "d", "assignee": "worker-1", "priority": "HIGH", "at": "00:12:40" },
                 { "title": "Second" , "priority": "urgent" }, { "detail": "no title" }, 7 ]"#,
        );
        let r = read_proposed_cards(&notes);
        assert_eq!(r.cards.len(), 2);
        assert_eq!(r.cards[0].title, "Fix the login");
        assert_eq!(r.cards[0].priority, "high");
        assert_eq!(r.cards[0].assignee, "worker-1");
        assert_eq!(r.cards[1].priority, "medium");
        assert_eq!(r.cards[1].detail, "");
        assert!(r.hint.unwrap().contains("2 proposal"));
    }

    #[test]
    fn broken_proposed_cards_input_never_fails() {
        let none = read_proposed_cards("# x\n## Proposed cards\nnone\n");
        assert!(none.cards.is_empty() && none.hint.is_some());
        let bad = read_proposed_cards("```proposed-cards\n[ {oops\n```\n");
        assert!(bad.cards.is_empty() && bad.hint.unwrap().contains("not valid JSON"));
        let obj = read_proposed_cards("```proposed-cards\n{\"title\":\"x\"}\n```\n");
        assert!(obj.cards.is_empty() && obj.hint.unwrap().contains("not a list"));
        let empty = read_proposed_cards(GOOD_NOTES);
        assert!(empty.cards.is_empty() && empty.hint.is_none());
        // a block of another language is not the block
        let other = read_proposed_cards("```json\n[{\"title\":\"x\"}]\n```\n");
        assert!(other.cards.is_empty());
        // an unclosed fence still yields the cards
        let open = read_proposed_cards("```proposed-cards\n[{\"title\":\"Cut off\"}]\n");
        assert_eq!(open.cards.len(), 1);
        // tilde fences work, and a CRLF file too
        let tilde = read_proposed_cards("~~~proposed-cards\r\n[{\"title\":\"T\"}]\r\n~~~\r\n");
        assert_eq!(tilde.cards.len(), 1);
    }

    #[test]
    fn sections_can_be_read_and_cards_created_appended() {
        assert_eq!(section_text(GOOD_NOTES, "Summary").unwrap(), "x");
        assert_eq!(section_text(GOOD_NOTES, "decisions").unwrap(), "None");
        assert!(section_text(GOOD_NOTES, "Nope").is_none());
        let a = append_card_created(GOOD_NOTES, "AMN-31", "Fix it");
        assert!(a.ends_with("## Cards created\n\n- AMN-31: Fix it\n"));
        let b = append_card_created(&a, "AMN-32", "Second\nline");
        assert!(b.ends_with("- AMN-31: Fix it\n- AMN-32: Second line\n"));
        assert_eq!(b.matches(CARDS_CREATED_HEADING).count(), 1);
        assert!(missing_sections(&b).is_empty());
    }

    #[test]
    fn estimates_and_free_space_rules() {
        assert_eq!(AUDIO_BYTES_PER_HOUR, 230_400_000);
        assert_eq!(
            estimate_bytes_per_hour(MeetingMode::Audio, None, VideoQuality::High),
            AUDIO_BYTES_PER_HOUR
        );
        let v720 = estimate_bytes_per_hour(MeetingMode::Video, Some(720), VideoQuality::Normal);
        let v1080 = estimate_bytes_per_hour(MeetingMode::Video, Some(1080), VideoQuality::Normal);
        assert!(v720 < v1080 && v720 > 1_000_000_000);
        assert!(
            estimate_bytes_per_hour(MeetingMode::Video, None, VideoQuality::Low)
                < estimate_bytes_per_hour(MeetingMode::Video, None, VideoQuality::High)
        );
        let gb = 1_000_000_000u64;
        assert_eq!(
            check_free_space(400 * 1024 * 1024, v1080),
            SpaceCheck::Refuse
        );
        assert!(matches!(
            check_free_space(2 * gb, v1080),
            SpaceCheck::Warn { .. }
        ));
        assert_eq!(check_free_space(50 * gb, v1080), SpaceCheck::Ok);
        assert_eq!(
            check_free_space(10 * gb, AUDIO_BYTES_PER_HOUR),
            SpaceCheck::Ok
        );
        assert!(must_stop(299 * 1024 * 1024, 10, 14_400).is_some());
        assert!(must_stop(gb, 14_400, 14_400).unwrap().contains("longest"));
        assert!(must_stop(gb, 10, 14_400).is_none());
    }

    #[test]
    fn layout_paths_and_audio_attachments() {
        use crate::attachment::{prompt_block, Attachment, AttachmentKind};
        let l = crate::FloorLayout::new("D:\\proj");
        assert!(l.meetings_dir().ends_with("meetings"));
        let m = l.meeting("2026-11-15_14-30_x");
        assert!(m.dir().ends_with("2026-11-15_14-30_x"));
        assert!(m.audio_wav().ends_with("audio.wav"));
        assert!(m.video(7).ends_with("video-007.mp4"));
        assert!(m.transcript_part(2).ends_with("transcript-part-02.md"));
        assert!(m.meeting_json().ends_with("meeting.json"));
        assert!(m.suggestions_jsonl().ends_with("suggestions.jsonl"));
        let voice = Attachment {
            kind: AttachmentKind::Audio,
            name: "voice-1.wav".into(),
            path: "C:\\x\\voice-1.wav".into(),
            size: Some(10),
            source: None,
        };
        let file = Attachment {
            kind: AttachmentKind::File,
            name: "a.txt".into(),
            path: "C:\\x\\a.txt".into(),
            size: Some(10),
            source: None,
        };
        assert_eq!(prompt_block(&[voice.clone()]), "");
        let b = prompt_block(&[voice, file]);
        assert!(b.contains("a.txt") && !b.contains("voice-1"), "{b}");
        assert_eq!(
            serde_json::to_string(&AttachmentKind::Audio).unwrap(),
            "\"audio\""
        );
    }

    #[test]
    fn meeting_event_kinds_are_kebab_and_grouped() {
        use crate::eventlog::EventKind;
        for (k, s) in [
            (EventKind::MeetingStart, "meeting-start"),
            (EventKind::MeetingStop, "meeting-stop"),
            (EventKind::MeetingTranscribed, "meeting-transcribed"),
            (EventKind::MeetingNotes, "meeting-notes"),
            (EventKind::MeetingCard, "meeting-card"),
            (EventKind::MeetingFailed, "meeting-failed"),
            (EventKind::ModelDownload, "model-download"),
            (EventKind::VoiceInput, "voice-input"),
        ] {
            assert_eq!(serde_json::to_string(&k).unwrap(), format!("\"{s}\""));
            assert!(k.is_meeting_group());
        }
        assert!(!EventKind::Spawn.is_meeting_group());
    }
}
