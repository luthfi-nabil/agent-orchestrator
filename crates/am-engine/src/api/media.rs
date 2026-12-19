//! Commands, events and views of the meeting recorder (milestone 10, plan-m10.md 2.13; tasks
//! M10-B06, M10-B07). Plain data: no handles, no paths to open except `MeetingDetail::dir`.
//!
//! `EngineCommand::Meeting*` and `Media*` variants live in `api.rs`; the shapes they carry are here.
//! `EngineEvent::Meeting` belongs to the floor that owns the meeting; `EngineEvent::Media` is app wide
//! (the machine has one microphone and one graphics card) and always arrives with an empty floor id.

pub use am_core::media::{MediaSettings, SourceRef};
pub use am_core::meeting::{
    Assist, FailedStep, MeetingFile, MeetingMode, MeetingRow, MeetingState, MeetingView,
    SegmentView,
};
use std::path::PathBuf;

/// What `MeetingDelete` removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeleteWhat {
    /// `audio.wav`, the video pieces and half files; `meeting.json`, transcript and notes stay.
    Recording,
    /// The whole meeting folder.
    All,
}

/// Lines of the transcript in one page of `MeetingDetail` (the UI's `PAGE_LINES`).
pub const DETAIL_PAGE: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayView {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowView {
    pub id: u64,
    pub title: String,
    /// Program file name, such as `chrome.exe`.
    pub program: String,
    pub width: i32,
    pub height: i32,
    pub minimized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    /// What the settings keep (`MediaSettings::microphone`, `output_device`).
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// The answer to `MediaSources`: the lists of the start dialog and the settings, and the room on the
/// drive of the folder the command came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSourcesView {
    pub displays: Vec<DisplayView>,
    pub windows: Vec<WindowView>,
    pub microphones: Vec<DeviceView>,
    pub outputs: Vec<DeviceView>,
    /// Free bytes on the drive of the project folder (`u64::MAX` when it cannot be read).
    pub free_bytes: u64,
    /// `D:` or the folder when there is no drive letter.
    pub drive: String,
    /// Bytes the speech model files take.
    pub models_bytes: u64,
    /// Why a list is empty, when it could not be made ("not supported on this system").
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ModelStateView {
    Missing,
    /// A download that broke off; it continues where it stopped.
    Partial {
        percent: u8,
    },
    Downloading {
        percent: u8,
    },
    Ready,
    /// The file is the wrong size or its checksum failed: it is not used.
    Bad {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRowView {
    pub name: String,
    pub bytes: u64,
    pub note: String,
    pub state: ModelStateView,
    /// A file the user pointed at (`ModelUseFile`).
    pub user_file: bool,
}

/// App wide recording and speech news (empty floor id).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MediaEvent {
    Sources(MediaSourcesView),
    Settings(Box<MediaSettings>),
    /// The whole model list (after a command, a finished download, a delete).
    Models(Vec<ModelRowView>),
    /// One model changed (download progress).
    Model {
        name: String,
        state: ModelStateView,
    },
    /// Where the speech model runs. `in_use`: it is loaded on the graphics card now; `reason` says why
    /// not (switched off, no card found, not loaded yet).
    Gpu {
        name: String,
        in_use: bool,
        memory_bytes: u64,
        reason: Option<String>,
    },
    /// The level test of the settings screen, 0 to 100.
    Levels {
        you: u8,
        others: u8,
    },
    /// A command was refused (`MediaTest`, `ModelUseFile`, `ModelDownload`).
    Refused {
        reason: String,
    },
}

/// Something worth a word on the recording bar (plan-m10.md 2.4, 2.5).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MeetingHint {
    /// No sound from the microphone for 30 seconds while the PC plays.
    NoMic,
    /// No sound from the PC for 30 seconds while the microphone hears speech.
    NoSystem,
    /// A device went away; the gap is silence and `now` names the device used next.
    DeviceLost { you: bool, now: String },
    /// A device could not be opened.
    OpenFailed { you: bool, reason: String },
    /// The video ended: the window was closed, gave no picture or the encoder failed. The sound goes
    /// on (F18.3c).
    VideoStopped { reason: String },
    /// Free space is under 2 GB; the recording stops at 300 MB.
    DiskLow { free_bytes: u64 },
    /// The longest recording time ends the recording in this many minutes.
    EndsIn { minutes: u32 },
}

/// A meeting page: `meeting.json`, the first page of the transcript, the notes text.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingDetail {
    pub file: MeetingFile,
    pub dir: PathBuf,
    /// A page of the transcript, in time order.
    pub segments: Vec<SegmentView>,
    /// Index of the first line of `segments` in the whole transcript.
    pub from: usize,
    pub total_lines: usize,
    pub words: usize,
    /// `notes.md` when it exists.
    pub notes_md: Option<String>,
    /// `audio.wav` is gone (the recording was deleted).
    pub recording_deleted: bool,
    /// Bytes of the recording files (sound and video).
    pub recording_bytes: u64,
    /// Why the step has not started yet.
    pub wait: Option<MeetingWait>,
    /// Percent and estimated seconds left of the running transcription.
    pub progress: Option<(u8, Option<u64>)>,
    /// Seconds the notes temp has run (or ran).
    pub notes_seconds: u64,
    /// Every suggestion of a Realtime meeting with its mark, in arrival order (milestone 11);
    /// empty when there is no `suggestions.jsonl`.
    #[serde(default)]
    pub suggestions: Vec<am_core::assist::SuggestionView>,
    /// The last topic line of a Realtime meeting.
    #[serde(default)]
    pub topic: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MeetingWait {
    /// The speech model is not on disk yet (still downloading, or not asked for).
    Model { name: String, percent: Option<u8> },
    /// The notes wait because the floor is paused by a budget, a usage limit or the breaker (F18.7a).
    Paused { reason: String },
}

/// News of the meetings of one floor.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MeetingEvent {
    /// The state of the running meeting changed, or it ended (`state` is then the last one).
    State(MeetingView),
    List(Vec<MeetingRow>),
    Detail(Box<MeetingDetail>),
    /// The two level meters, 0 to 100, four times a second while recording.
    Levels {
        you: u8,
        others: u8,
    },
    /// The running transcription.
    Progress {
        percent: u8,
        seconds_left: Option<u64>,
    },
    /// A segment was written (milestone 11 listens; the final pass sends none).
    Segment(SegmentView),
    Hint(MeetingHint),
    Refused {
        reason: String,
    },
}

/// Voice input news (plan-m10.md 2.13), sent with the id of the floor whose composer asked.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum VoiceEvent {
    /// Recording: the level 0 to 100 and whole seconds, four times a second. The first one, with
    /// `seconds` 0, says the microphone is open.
    Recording { level: u8, seconds: u32 },
    /// The speech model is being loaded (the first use after idle time); the text follows.
    Loading,
    /// The words. Put them in the draft `target` at the cursor. `audio` is the draft WAV file, kept as
    /// the `audio` chip (`size` bytes); the composer's attachment copy moves it into the floor.
    Text {
        target: String,
        text: String,
        audio: PathBuf,
        size: u64,
        seconds: u32,
        /// Languages heard, such as `id, en`.
        langs: String,
    },
    /// Too short, or no speech found: no text and no file.
    Nothing { seconds: u32 },
    /// Refused or failed; `reason` is a sentence for the line under the composer ("recording a
    /// meeting (tab)", "no speech model: download one in the settings", ...).
    Failed { reason: String },
}
