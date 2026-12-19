//! One meeting's page: the UI's view types and the pure rules behind them (milestone 10, M10-F04;
//! plan-m10.md 2.7, 2.8, 2.13; criteria F18.6a, F18.7c to F18.7e, F18.8a, F18.8b). The engine's
//! shapes (`am-core::meeting`: `MeetingFile`, `Segment`, `Proposal`, `ProposedCard`) are mapped onto
//! these by `engine_backend`; `fake_media.rs` feeds the same types for the demo.

use crate::media::{FailedStep, MeetingRow, MeetingState, NotesMark, RecMode};

/// Lines asked for per page of the transcript (plan-m10.md 2.7).
pub const PAGE_LINES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    /// The microphone track.
    You,
    /// The sound of this PC.
    Others,
}

impl Speaker {
    pub fn word(self) -> &'static str {
        match self {
            Self::You => "You",
            Self::Others => "Others",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SegLine {
    /// Seconds from the start of the recording.
    pub t: u32,
    pub speaker: Speaker,
    pub lang: String,
    pub text: String,
}

/// A line of the transcript page: speech, or a stretch where the microphone was muted.
#[derive(Debug, Clone, PartialEq)]
pub enum TrLine {
    Seg(SegLine),
    Muted { from: u32, to: u32 },
}

impl TrLine {
    /// Where the line sits on the time line.
    pub fn at(&self) -> u32 {
        match self {
            Self::Seg(s) => s.t,
            Self::Muted { from, .. } => *from,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prio {
    High,
    Medium,
    Low,
}

impl Prio {
    pub fn word(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }
}

/// A card the notes agent proposed; `card` is the ticket key once the user clicked "Create card".
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub index: usize,
    pub title: String,
    pub detail: String,
    /// Agent id, empty for none.
    pub assignee: String,
    pub priority: Prio,
    /// `00:01:02`
    pub at: String,
    pub card: Option<String>,
}

/// Why a step has not started yet.
#[derive(Debug, Clone, PartialEq)]
pub enum Wait {
    /// The speech model is still downloading: percent and the progress line.
    Model { pct: u8, text: String },
    /// The floor is paused by its token budget, so the notes agent has not started.
    Paused,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepProgress {
    pub pct: u8,
    pub left: String,
}

/// Everything one meeting's page shows (`MeetingDetail` of plan-m10.md 2.13).
#[derive(Debug, Clone, PartialEq)]
pub struct MeetingDetail {
    pub row: MeetingRow,
    /// Video source, empty for audio only.
    pub source: String,
    pub model: String,
    pub language: String,
    pub gpu: bool,
    /// How long the transcript took.
    pub took_s: Option<u32>,
    pub dir: std::path::PathBuf,
    pub files: u32,
    pub video_pieces: u32,
    /// Why the recording stopped early, or why a step failed.
    pub reason: Option<String>,
    /// "audio.wav (47 min), 4 video pieces".
    pub kept: String,
    /// Time the recording was cut off (`16:29`), for an interrupted meeting.
    pub cut_at: String,
    pub wait: Option<Wait>,
    pub progress: Option<StepProgress>,
    pub words: u32,
    /// Seconds the notes temp has been running.
    pub notes_secs: u32,
    pub summary: Vec<String>,
    pub decisions: Vec<String>,
    /// "You: Check the rounding case (today)".
    pub actions: Vec<String>,
    pub proposals: Vec<Proposal>,
    /// Why there are no or fewer proposals (shown as a hint).
    pub proposal_hint: Option<String>,
    /// `notes.md`.
    pub notes_md: String,
    pub lines: Vec<TrLine>,
    pub total_lines: u32,
    pub dropped: u32,
    /// The meeting was a Realtime one (it has a `live` block); its page has the Suggestions tab
    /// even when the assistant had nothing to say.
    pub realtime: bool,
    /// The last topic line of the assistant.
    pub topic: Option<String>,
    /// Every suggestion of the meeting in arrival order, dismissed ones too (F19.5b).
    pub suggestions: Vec<PastSug>,
}

/// One suggestion on the page of a past meeting (plan-m11.md 2.7, 2.11).
#[derive(Debug, Clone, PartialEq)]
pub struct PastSug {
    pub seq: u32,
    /// Seconds from the start of the recording when it arrived.
    pub t: u32,
    /// Where "Show in the transcript" jumps: the start of the speech it reacted to.
    pub jump: u32,
    pub kind: crate::assist::SuggestionKind,
    pub text: String,
    pub cards: Vec<String>,
    pub quote: String,
    pub pinned: bool,
    pub dismissed: bool,
}

impl MeetingDetail {
    /// The suggestions the user pinned, for "Kept from the live suggestions".
    pub fn pinned(&self) -> Vec<&PastSug> {
        self.suggestions.iter().filter(|s| s.pinned).collect()
    }

    /// The Suggestions tab exists for a Realtime meeting (or any meeting that has suggestions)
    /// once the recording is over.
    pub fn has_suggestions_tab(&self) -> bool {
        (self.realtime || !self.suggestions.is_empty())
            && !matches!(
                self.row.state,
                MeetingState::Recording | MeetingState::Finishing
            )
    }

    pub fn has_notes(&self) -> bool {
        self.row.state == MeetingState::Done && self.row.notes == NotesMark::Done
    }

    /// The transcript exists (done, notes running, or a failed notes step).
    pub fn has_transcript(&self) -> bool {
        matches!(
            self.row.state,
            MeetingState::Done | MeetingState::WritingNotes
        ) || self.row.state == MeetingState::Failed(FailedStep::Notes)
    }

    /// The tabs of the page, in order (mockup `meetingHtml`).
    pub fn tabs(&self) -> Vec<MTab> {
        let mut v = Vec::new();
        if self.row.state == MeetingState::Done {
            v.push(MTab::Summary);
        }
        if self.has_transcript() {
            v.push(MTab::Transcript);
        }
        if self.has_notes() {
            v.push(MTab::Notes);
        }
        if self.has_suggestions_tab() {
            v.push(MTab::Suggestions);
        }
        v
    }

    /// The tab to show: the asked one when it exists, otherwise the first.
    pub fn tab_or_first(&self, asked: MTab) -> Option<MTab> {
        let t = self.tabs();
        if t.contains(&asked) {
            Some(asked)
        } else {
            t.first().copied()
        }
    }

    pub fn cards_made(&self) -> usize {
        self.proposals.iter().filter(|p| p.card.is_some()).count()
    }

    pub fn more_lines(&self) -> bool {
        (self.lines.len() as u32) < self.total_lines
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MTab {
    #[default]
    Summary,
    Transcript,
    Notes,
    /// Realtime meetings only (milestone 11).
    Suggestions,
}

impl MTab {
    pub fn word(self) -> &'static str {
        match self {
            Self::Summary => "Summary",
            Self::Transcript => "Transcript",
            Self::Notes => "Notes",
            Self::Suggestions => "Suggestions",
        }
    }
}

/// What gets deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelWhat {
    /// The sound and the video; transcript and notes stay.
    Recording,
    /// The whole meeting folder.
    All,
}

/// Delete asks twice: what, then "are you sure".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelStep {
    Choose(DelWhat),
    Sure(DelWhat),
}

/// Screen state of the page that is not data.
#[derive(Debug, Default)]
pub struct MeetingUi {
    /// The meeting that is open; `None` shows the list.
    pub open: Option<String>,
    pub tab: MTab,
    pub delete: Option<DelStep>,
    /// Model for "Transcribe again"; empty means the one in the settings.
    pub redo_model: String,
    /// Proposals whose "Create card" was clicked and not answered yet (a second click is not possible).
    pub creating: std::collections::HashSet<usize>,
    /// The line the "said at" link jumped to (highlighted).
    pub hit: Option<usize>,
}

// ------------------------------------------------------------------------------ steps

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepMark {
    Todo,
    Ok,
    Run,
    Fail,
    Warn,
    Skip,
}

pub const STEP_NAMES: [&str; 4] = ["Record", "Save", "Transcribe", "Write notes"];

/// The four step marks of a meeting (mockup `steps`).
pub fn steps(state: MeetingState, notes: NotesMark) -> [StepMark; 4] {
    let at = match state {
        MeetingState::Recording => 0,
        MeetingState::Finishing => 1,
        MeetingState::Transcribing => 2,
        MeetingState::WritingNotes => 3,
        MeetingState::Done => 4,
        MeetingState::Failed(FailedStep::Record) => 0,
        MeetingState::Failed(FailedStep::Transcribe) => 2,
        MeetingState::Failed(FailedStep::Notes) => 3,
        MeetingState::Interrupted => 0,
    };
    let mut out = [StepMark::Todo; 4];
    for (i, o) in out.iter_mut().enumerate() {
        *o = if i < at {
            StepMark::Ok
        } else if i == at {
            match state {
                MeetingState::Failed(_) => StepMark::Fail,
                MeetingState::Interrupted => StepMark::Warn,
                MeetingState::Done => StepMark::Ok,
                _ => StepMark::Run,
            }
        } else {
            StepMark::Todo
        };
    }
    if notes == NotesMark::Off {
        out[3] = StepMark::Skip;
    }
    out
}

/// The folder line of the facts list: `meetings\2026-11-16_10-00_weekly-sync\`.
pub fn folder_line(r: &MeetingRow) -> String {
    crate::media::folder_preview(&r.date, &r.time, &r.title)
}

/// Parse `HH:MM:SS` of a proposal's "said at" into seconds (0 when it does not read).
pub fn parse_hms(s: &str) -> u32 {
    let p: Vec<u32> = s.split(':').filter_map(|x| x.trim().parse().ok()).collect();
    match p.as_slice() {
        [h, m, s] => h * 3600 + m * 60 + s,
        [m, s] => m * 60 + s,
        _ => 0,
    }
}

/// The notes read as markdown for the Summary tab: summary, decisions and action items.
pub fn summary_markdown(d: &MeetingDetail) -> String {
    let mut s = String::new();
    for x in &d.summary {
        s.push_str(&format!("- {x}\n"));
    }
    if !d.decisions.is_empty() {
        s.push_str("\n### Decisions\n\n");
        for x in &d.decisions {
            s.push_str(&format!("- {x}\n"));
        }
    }
    if !d.actions.is_empty() {
        s.push_str("\n### Action items\n\n");
        for x in &d.actions {
            s.push_str(&format!("- {x}\n"));
        }
    }
    s
}

/// The "Recorded" line of the facts list.
pub fn recorded_text(d: &MeetingDetail) -> String {
    if d.row.deleted {
        "recording deleted · notes kept".into()
    } else if d.row.mode == RecMode::Video {
        format!("video + audio · {}", d.source)
    } else {
        "audio only".into()
    }
}

/// The line a "said at" jump lands on: the last one starting at or before `t`.
pub fn line_at(lines: &[TrLine], t: u32) -> Option<usize> {
    lines.iter().rposition(|l| l.at() <= t)
}

impl MeetingDetail {
    /// The file "Play recording" opens: the first video piece, or `audio.wav` for an audio
    /// recording or a video one that never wrote a piece (M10-4).
    pub fn play_file(&self) -> &'static str {
        if self.row.mode == RecMode::Video && self.video_pieces > 0 {
            "video-001.mp4"
        } else {
            "audio.wav"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_follow_the_state() {
        use StepMark::*;
        assert_eq!(
            steps(MeetingState::Transcribing, NotesMark::None),
            [Ok, Ok, Run, Todo]
        );
        assert_eq!(steps(MeetingState::Done, NotesMark::Done), [Ok, Ok, Ok, Ok]);
        assert_eq!(
            steps(MeetingState::Failed(FailedStep::Notes), NotesMark::Failed),
            [Ok, Ok, Ok, Fail]
        );
        assert_eq!(
            steps(MeetingState::Interrupted, NotesMark::None),
            [Warn, Todo, Todo, Todo]
        );
        assert_eq!(steps(MeetingState::Done, NotesMark::Off)[3], Skip);
    }

    #[test]
    fn hms_text_reads_back() {
        assert_eq!(parse_hms("00:14:21"), 861);
        assert_eq!(parse_hms("nonsense"), 0);
    }

    #[test]
    fn a_jump_lands_on_the_last_line_before_the_time() {
        let l = |t| {
            TrLine::Seg(SegLine {
                t,
                speaker: Speaker::You,
                lang: "id".into(),
                text: String::new(),
            })
        };
        let lines = vec![l(4), l(15), TrLine::Muted { from: 730, to: 842 }, l(848)];
        assert_eq!(line_at(&lines, 100), Some(1));
        assert_eq!(line_at(&lines, 800), Some(2));
        assert_eq!(line_at(&lines, 1), None);
    }
}
