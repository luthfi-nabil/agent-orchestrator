//! Milestone 10 UI model: what the "Recording and speech" and "Meetings" screens show and keep
//! (plan-m10.md sections 2.2, 2.9, 2.13; tasks M10-F01, M10-F02; criteria F18.1a, F18.1e, F18.2a to
//! F18.2e, F18.3a, F18.4a, F18.4b, F18.9b, F18.9d, F18.10c).
//!
//! These are the UI's own view types. The engine's shapes (`am-core::media`, `meeting`, `api.rs`)
//! are mapped onto them by `media_map` when the engine side lands; until then `fake_media.rs`
//! feeds the same types. Everything that formats a size, a state word or a start check is a pure
//! function here so it can be tested without a window.

use std::path::PathBuf;

pub use crate::meeting::*;

/// Folders of a user who has not set a size: the plan's estimates (section 2.3), used only for the
/// "per hour" line and labelled an estimate on screen.
pub const AUDIO_GB_PER_HOUR: f32 = 0.23;
/// Under this much free space a start is refused (F18.9d).
pub const REFUSE_BELOW_MB: u32 = 500;
/// Room for fewer than this many hours of the chosen mode gives a warning (F18.9d).
pub const WARN_BELOW_HOURS: f32 = 2.0;
/// The default push-to-talk shortcut (plan-m10.md 2.9).
pub const DEFAULT_PTT: &str = "Ctrl+Alt+Space";

// ------------------------------------------------------------------------------ settings

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    AutoIdEn,
    Indonesian,
    English,
    AutoAny,
}

impl Language {
    pub const ALL: [Language; 4] = [
        Self::AutoIdEn,
        Self::Indonesian,
        Self::English,
        Self::AutoAny,
    ];
}

impl std::fmt::Display for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::AutoIdEn => "Auto: Indonesian or English (default)",
            Self::Indonesian => "Indonesian",
            Self::English => "English",
            Self::AutoAny => "Auto: any language",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Resolution {
    #[default]
    Source,
    P1080,
    P720,
}

impl Resolution {
    pub const ALL: [Resolution; 3] = [Self::Source, Self::P1080, Self::P720];
}

impl std::fmt::Display for Resolution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Source => "Same as the source (default)",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    Low,
    #[default]
    Normal,
    High,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Self::Low, Self::Normal, Self::High];
    pub fn word(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Normal => "Normal",
            Self::High => "High",
        }
    }
}

/// `media.json`, as the screen edits it. Every row of plan-m10.md 2.9.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaSettings {
    pub model: String,
    pub language: Language,
    /// Words the user adds, separated by commas or new lines.
    pub hints: String,
    pub gpu: bool,
    pub resolution: Resolution,
    pub fps: u8,
    pub quality: Quality,
    /// `None`: the Windows default device.
    pub output: Option<String>,
    pub mic: Option<String>,
    pub notes: bool,
    /// `None`: the same provider and model as the folder's orchestrator.
    pub notes_agent: Option<String>,
    pub ptt: String,
    pub voice_max_min: u8,
    pub max_hours: u8,
    pub notice_seen: bool,
    pub last_source: Option<String>,
    /// The "Meeting assistant" group (milestone 11, plan-m11.md 2.10).
    pub assist: am_core::assist::AssistSettings,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            model: "large-v3-turbo".into(),
            language: Language::default(),
            hints: String::new(),
            gpu: true,
            resolution: Resolution::default(),
            fps: 15,
            quality: Quality::default(),
            output: None,
            mic: None,
            notes: true,
            notes_agent: None,
            ptt: DEFAULT_PTT.into(),
            voice_max_min: 2,
            max_hours: 4,
            notice_seen: false,
            last_source: None,
            assist: Default::default(),
        }
    }
}

// ------------------------------------------------------------------------------ models and gpu

#[derive(Debug, Clone, PartialEq)]
pub enum ModelState {
    None,
    Have,
    /// Percent done.
    Loading(u8),
    /// A download that broke off; it continues where it stopped.
    Stopped(u8),
    /// The checksum failed: the file is not used.
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelRow {
    pub name: String,
    pub mb: u32,
    pub note: String,
    pub state: ModelState,
}

impl ModelRow {
    pub fn size_text(&self) -> String {
        size_mb(self.mb as f32)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum GpuState {
    /// Not asked yet.
    #[default]
    Unknown,
    InUse {
        name: String,
        memory_gb: u8,
    },
    NotUsable {
        name: String,
        reason: String,
    },
    None,
}

// ------------------------------------------------------------------------------ sources

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayRef {
    pub name: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowRef {
    pub title: String,
    pub program: String,
}

/// The lists the start dialog and the settings build their pickers from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaSources {
    pub displays: Vec<DisplayRef>,
    pub windows: Vec<WindowRef>,
    pub mics: Vec<String>,
    pub outputs: Vec<String>,
    /// Names of the Windows defaults, shown on the "Windows default" row.
    pub default_mic: String,
    pub default_output: String,
}

impl MediaSources {
    /// A choice in the source list: displays first, then windows (the dialog's index).
    pub fn source_name(&self, i: usize) -> Option<String> {
        if i < self.displays.len() {
            Some(self.displays[i].name.clone())
        } else {
            self.windows
                .get(i - self.displays.len())
                .map(|w| format!("Window: {}", w.title))
        }
    }

    pub fn source_count(&self) -> usize {
        self.displays.len() + self.windows.len()
    }
}

// ------------------------------------------------------------------------------ meetings

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecMode {
    Video,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedStep {
    Record,
    Transcribe,
    Notes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetingState {
    Recording,
    Finishing,
    Transcribing,
    WritingNotes,
    Done,
    Failed(FailedStep),
    Interrupted,
}

impl MeetingState {
    /// The word on the state chip (mockup `mt-st`).
    pub fn word(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Finishing => "saving",
            Self::Transcribing => "transcribing",
            Self::WritingNotes => "writing notes",
            Self::Done => "done",
            Self::Failed(FailedStep::Record) => "failed · recording",
            Self::Failed(FailedStep::Transcribe) => "failed · transcript",
            Self::Failed(FailedStep::Notes) => "failed · notes",
            Self::Interrupted => "interrupted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotesMark {
    /// Not written yet (no notes step has run).
    None,
    Done,
    /// The tick box was off.
    Off,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeetingRow {
    pub id: String,
    /// `2026-11-16`
    pub date: String,
    /// `10:00`
    pub time: String,
    pub title: String,
    pub seconds: u32,
    pub mode: RecMode,
    pub state: MeetingState,
    pub notes: NotesMark,
    /// Cards made, cards proposed.
    pub cards: Option<(u8, u8)>,
    pub gb: f32,
    /// The sound and video were deleted; the notes stay.
    pub deleted: bool,
}

/// A word on the red bar about something that went wrong while recording (plan-m10.md 2.8; mockup
/// `HINTS` in `mock-meetings.js`).
#[derive(Debug, Clone, PartialEq)]
pub enum RecHint {
    /// No sound from the microphone for 30 seconds.
    NoMic,
    NoSystem,
    /// The recorded window was closed: the video ended, the sound goes on (F18.3c).
    VideoStopped,
    /// Free space under the warning line; the recording stops at 300 MB.
    Disk {
        free_mb: u32,
    },
    /// The microphone was unplugged: the name now used.
    Device {
        now: String,
    },
    /// Minutes until the longest recording ends it.
    Max {
        minutes: u32,
    },
}

impl RecHint {
    /// Red (`true`) or warning colour, and the sentence.
    pub fn text(&self) -> (bool, String) {
        match self {
            Self::NoMic => (false, "no sound from the microphone for 30 s".into()),
            Self::NoSystem => (false, "no sound from the PC for 30 s".into()),
            Self::VideoStopped => (
                false,
                "video stopped: the window was closed · sound still recording".into(),
            ),
            Self::Disk { free_mb } => (
                true,
                format!("disk almost full: {free_mb} MB left · stops at 300 MB"),
            ),
            Self::Device { now } => (false, format!("headset unplugged · now using {now}")),
            Self::Max { minutes } => (
                false,
                format!("stops by itself in {minutes} min (the longest recording)"),
            ),
        }
    }
}

/// The recording that runs now, wherever it was started (one at a time for the whole app).
#[derive(Debug, Clone, PartialEq)]
pub struct RecInfo {
    /// Name of the tab that records.
    pub tab: String,
    /// Its floor, when the engine says (the demo and the engine both do).
    pub floor: Option<crate::model::FloorId>,
    pub title: String,
    pub mode: RecMode,
    /// What is recorded in video mode ("Display 1", "Window: Zoom Meeting").
    pub source: String,
    pub seconds: u32,
    pub muted: bool,
    pub hint: Option<RecHint>,
}

impl RecInfo {
    pub fn new(tab: &str, title: &str, seconds: u32) -> Self {
        Self {
            tab: tab.into(),
            floor: None,
            title: title.into(),
            mode: RecMode::Audio,
            source: String::new(),
            seconds,
            muted: false,
            hint: None,
        }
    }

    /// The mark on the recording tab (mockup `.tb.rec`).
    pub fn tab_mark(&self) -> String {
        let s = self.seconds;
        if s >= 3600 {
            format!("● REC {}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
        } else {
            format!("● REC {:02}:{:02}", s / 60, s % 60)
        }
    }

    /// The line next to the title: what is recorded.
    pub fn what(&self) -> String {
        match self.mode {
            RecMode::Video => format!(
                "video + audio · {}",
                if self.source.is_empty() {
                    "Display 1"
                } else {
                    &self.source
                }
            ),
            RecMode::Audio => "audio only".into(),
        }
    }
}

/// Everything machine wide that the two screens read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaData {
    /// The first event has arrived.
    pub loaded: bool,
    /// `false`: built without the `media` feature (F18.10c).
    pub available: bool,
    pub settings: MediaSettings,
    pub models: Vec<ModelRow>,
    pub gpu: GpuState,
    pub sources: MediaSources,
    /// Level of the two tracks, 0 to 100, while a test or a recording runs.
    pub levels: (u8, u8),
    pub testing: bool,
    /// Free space on the drive of the front folder, in MB.
    pub free_mb: u32,
    pub drive: String,
    pub model_dir_mb: u32,
    pub recording: Option<RecInfo>,
    /// The last refusal the engine gave (shown once on the dialog).
    pub refusal: Option<String>,
}

impl MediaData {
    pub fn model(&self, name: &str) -> Option<&ModelRow> {
        self.models.iter().find(|m| m.name == name)
    }

    /// The chosen speech model is on disk.
    pub fn model_ready(&self) -> bool {
        self.model(&self.settings.model)
            .is_some_and(|m| m.state == ModelState::Have)
    }

    pub fn no_model_at_all(&self) -> bool {
        self.models.iter().all(|m| m.state != ModelState::Have)
    }
}

// ------------------------------------------------------------------------------ pure helpers

/// `1.5 GB`, `547 MB`.
pub fn size_mb(mb: f32) -> String {
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{} MB", mb.round() as u32)
    }
}

/// `00:12:40`.
pub fn clock(s: u32) -> String {
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// `1 h 05 min`, `42 min`.
pub fn dur(s: u32) -> String {
    let (h, m) = (s / 3600, (s / 60) % 60);
    if h > 0 {
        format!("{h} h {m:02} min")
    } else {
        format!("{m} min")
    }
}

/// Estimated size of one hour of recording (plan-m10.md 2.3; measured in the spike, so the screen
/// calls it an estimate). Video: 720p about 0.8 GB, 1080p about 1.4 GB, a larger source about 2 GB;
/// 30 pictures a second and the quality setting scale it.
pub fn gb_per_hour(mode: RecMode, s: &MediaSettings, source_height: u32) -> f32 {
    if mode == RecMode::Audio {
        return AUDIO_GB_PER_HOUR;
    }
    let base = match s.resolution {
        Resolution::P720 => 0.8,
        Resolution::P1080 => 1.4,
        Resolution::Source if source_height > 1080 => 2.0,
        Resolution::Source => 1.4,
    };
    let fps = if s.fps >= 30 { 1.5 } else { 1.0 };
    let q = match s.quality {
        Quality::Low => 0.6,
        Quality::Normal => 1.0,
        Quality::High => 1.6,
    };
    base * fps * q + AUDIO_GB_PER_HOUR
}

/// The folder a meeting will be saved in, as the dialog previews it (plan-m10.md 2.3: local time
/// of the start, then the title in lower case with spaces as `-`, cut at 40 characters).
pub fn folder_preview(date: &str, time: &str, title: &str) -> String {
    let mut slug = String::new();
    let mut gap = false;
    for c in title.trim().chars() {
        if c.is_alphanumeric() {
            if gap && !slug.is_empty() {
                slug.push('-');
            }
            gap = false;
            slug.extend(c.to_lowercase());
        } else {
            gap = true;
        }
    }
    let slug: String = slug.chars().take(40).collect();
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "meeting" } else { slug };
    format!("meetings\\{date}_{}_{slug}\\", time.replace(':', "-"))
}

/// Parse the hint box into words: commas or new lines, trimmed, no empties, 200 at most.
pub fn hint_words(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .take(200)
        .map(str::to_owned)
        .collect()
}

/// A shortcut from a key press, or why it is not allowed. A single key would start recording while
/// the user types, so one of Ctrl, Alt or Shift is required (mockup `media-settings.html`).
pub fn shortcut_text(
    ctrl: bool,
    alt: bool,
    shift: bool,
    key: &str,
) -> Result<String, &'static str> {
    if !(ctrl || alt || shift) {
        return Err("Use Ctrl, Alt or Shift with another key: a single key would start recording while you type.");
    }
    let mut parts: Vec<&str> = Vec::new();
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    parts.push(key);
    Ok(parts.join("+"))
}

// ------------------------------------------------------------------------------ start dialog

#[derive(Debug, Clone, PartialEq)]
pub struct StartForm {
    pub title: String,
    pub mode: RecMode,
    /// Index into the source list (displays, then windows); video mode only.
    pub source: Option<usize>,
    pub notes: bool,
    /// After finished or Realtime (F19.1a); proposed from the last choice.
    pub assist: crate::assist::Assist,
    /// Which AI gets the meeting's text in a Realtime meeting; proposed from the settings.
    pub assistant: crate::assist::AssistantMode,
    /// Provider id and model, with `AssistantMode::Pick`.
    pub pick: Option<(String, String)>,
    /// Date and time shown in the folder preview, set when the dialog opens.
    pub date: String,
    pub time: String,
}

impl StartForm {
    pub fn new(s: &MediaSettings, sources: &MediaSources, date: String, time: String) -> Self {
        // The last choice first (F18.2c).
        let source = s
            .last_source
            .as_ref()
            .and_then(|n| {
                (0..sources.source_count()).find(|&i| sources.source_name(i).as_deref() == Some(n))
            })
            .or(if sources.source_count() > 0 {
                Some(0)
            } else {
                None
            });
        Self {
            title: String::new(),
            mode: RecMode::Video,
            source,
            notes: s.notes,
            assist: s.assist.propose,
            assistant: s.assist.assistant,
            pick: crate::assist::saved_pick(&s.assist),
            date,
            time,
        }
    }
}

/// Why a start is not possible (shown as a red box; the Start button is off).
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// Another recording runs: its tab, title and seconds (F18.1e).
    Busy {
        tab: String,
        title: String,
        seconds: u32,
    },
    NoSpace {
        free_mb: u32,
        drive: String,
    },
    NoMic,
    NoSource,
}

/// A start that is allowed but worth a word.
#[derive(Debug, Clone, PartialEq)]
pub enum Warning {
    LowSpace {
        gb_per_hour: f32,
        free_mb: u32,
        hours: f32,
        drive: String,
    },
    /// The recording works; the transcript waits for the model.
    NoModel,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct StartGate {
    pub refusal: Option<Refusal>,
    pub warnings: Vec<Warning>,
}

impl StartGate {
    pub fn can_start(&self) -> bool {
        self.refusal.is_none()
    }
}

/// What the dialog shows before a start (the engine checks again and may refuse). F18.1e, F18.9d.
pub fn start_gate(d: &MediaData, f: &StartForm) -> StartGate {
    let mut g = StartGate::default();
    if let Some(r) = &d.recording {
        g.refusal = Some(Refusal::Busy {
            tab: r.tab.clone(),
            title: r.title.clone(),
            seconds: r.seconds,
        });
        return g;
    }
    if d.sources.mics.is_empty() {
        g.refusal = Some(Refusal::NoMic);
    } else if d.free_mb < REFUSE_BELOW_MB {
        g.refusal = Some(Refusal::NoSpace {
            free_mb: d.free_mb,
            drive: d.drive.clone(),
        });
    } else if f.mode == RecMode::Video && f.source.is_none() {
        g.refusal = Some(Refusal::NoSource);
    }
    if g.refusal.is_none() {
        let gbh = gb_per_hour(f.mode, &d.settings, 1440);
        let hours = d.free_mb as f32 / 1024.0 / gbh;
        if hours < WARN_BELOW_HOURS {
            g.warnings.push(Warning::LowSpace {
                gb_per_hour: gbh,
                free_mb: d.free_mb,
                hours,
                drive: d.drive.clone(),
            });
        }
        if !d.model_ready() {
            g.warnings.push(Warning::NoModel);
        }
    }
    g
}

// ------------------------------------------------------------------------------ commands

/// What the screens ask for. `engine_backend` maps these onto the engine's commands (plan-m10.md
/// 2.13); `fake_media` answers them with demo data.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaCmd {
    /// Ask for sources, settings, models, the graphics card and free space.
    Read,
    Set(Box<MediaSettings>),
    ModelGet(String),
    ModelCancel(String),
    ModelDelete(String),
    ModelUseFile(PathBuf),
    /// The level test on both devices.
    Test(bool),
    RefreshSources,
    MeetingList,
    /// Stop and save the running recording.
    MeetingStop,
    /// Write silence on the user's track (marked in the transcript).
    MeetingMute(bool),
    MeetingStart {
        title: String,
        mode: RecMode,
        source: Option<String>,
        notes: bool,
        /// After finished or Realtime (milestone 11).
        assist: crate::assist::Assist,
        /// The assistant picked for this meeting; only used with Realtime.
        assistant: crate::assist::AssistPick,
    },
    /// One meeting with its first page of transcript and its notes.
    MeetingOpen(String),
    /// Ask for the next page of the transcript, starting at this line.
    MeetingMore {
        id: String,
        from: usize,
    },
    /// Run the transcript again; `None` is the model of the settings.
    MeetingTranscribe {
        id: String,
        model: Option<String>,
    },
    MeetingNotes(String),
    /// Stop the step that runs (transcribing or notes).
    MeetingStopStep(String),
    MeetingCreateCard {
        id: String,
        index: usize,
    },
    MeetingRepair(String),
    /// `all`: the whole folder; otherwise only the sound and the video.
    MeetingDelete {
        id: String,
        all: bool,
    },
    /// Voice input (M10-F05): `target` is the composer's draft key.
    VoiceStart {
        target: String,
    },
    VoiceStop,
    VoiceCancel,
    // Meeting assist panel (milestone 11, M11-F04): the running meeting is the one meant.
    /// Pin, dismiss or restore one suggestion.
    AssistMark {
        seq: u32,
        state: crate::assist::MarkState,
    },
    /// "Clear all".
    AssistClear,
    /// The "Ask the assistant" box.
    AssistAsk(String),
    /// "Pause suggestions" (`true`) and "Resume" (`false`).
    AssistPause(bool),
    /// "Start again" after a stall.
    AssistRestart,
}

/// What the engine tells the screens.
#[derive(Debug, Clone)]
pub enum MediaEvent {
    Data(Box<MediaData>),
    Models(Vec<ModelRow>),
    Gpu(GpuState),
    Sources(MediaSources),
    Levels {
        you: u8,
        others: u8,
    },
    Settings(Box<MediaSettings>),
    Meetings {
        floor: crate::model::FloorId,
        rows: Vec<MeetingRow>,
    },
    Recording(Option<RecInfo>),
    Refused(String),
    /// One meeting's page (an answer to `MeetingOpen`, `MeetingMore`, or a change to the open one).
    Detail(Box<MeetingDetail>),
    /// Voice input.
    Voice(crate::voice::VoiceEvent),
    /// A line of live text of a Realtime meeting (`t0` and `t1` in seconds from the start).
    LiveLine {
        line: SegLine,
        /// End of the line, for a skipped stretch.
        t1: u32,
    },
    /// News of the meeting assistant.
    Assist(crate::assist::AssistEv),
}

// ------------------------------------------------------------------------------ messages and state

#[derive(Debug, Clone)]
pub enum MediaMsg {
    // settings
    ModelUse(String),
    ModelGet(String),
    ModelCancel(String),
    ModelDelete(String),
    UseFile,
    FilePicked(Option<PathBuf>),
    GpuSwitch(bool),
    Language(Language),
    HintsEdit(String),
    HintsSave,
    Resolution(Resolution),
    Fps(u8),
    Quality(Quality),
    /// A label of the output list; the first entry is the Windows default.
    Output(String),
    Mic(String),
    TestToggle,
    NotesSwitch(bool),
    NotesAgent(String),
    KeyListen,
    KeyReset,
    /// A key pressed while no text box took it (only used while the shortcut box listens).
    RawKey {
        win: Option<iced::window::Id>,
        key: iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    },
    VoiceMax(i8),
    MaxHours(i8),
    OpenModelDir,
    // "Meeting assistant" group (milestone 11, plan-m11.md 2.10)
    AssistPropose(crate::assist::Assist),
    /// A label of the assistant list.
    AssistAssistant(String),
    /// A label of the backup list.
    AssistBackup(String),
    AssistPace(crate::assist::AssistPace),
    AssistKind(crate::assist::SuggestionKind, bool),
    AssistHideOverlay(bool),
    AssistHideApp(bool),
    /// Steps of 5 percent, 40 to 100.
    AssistOpacity(i8),
    AssistRows(i8),
    AssistLiveLine(bool),
    AssistAutoOpen(bool),
    // meetings
    StartOpen,
    StartClose,
    DTitle(String),
    DMode(RecMode),
    DSource(usize),
    DNotes(bool),
    /// After finished or Realtime (F19.1a).
    DAssist(crate::assist::Assist),
    /// A label of the assistant list in the dialog.
    DAssistant(String),
    DRefresh,
    DStart,
    /// "Change devices" on the dialog: opens the settings.
    GoSettings,
    /// "Stop recording" on the Meetings page and the red bar (M10-F03).
    StopRecording,
    /// The bar's mute button.
    Mute,
    /// "Go to the meeting" on the bar of a recording that runs in another tab.
    GoToRecording,
    /// The question on closing a tab that records: stop and save, then close.
    CloseTabStop(crate::app::TabKey),
    // one meeting (M10-F04)
    OpenMeeting(String),
    BackToList,
    Tab(MTab),
    RedoModel(String),
    Transcribe,
    WriteNotes,
    StopStep,
    CreateCard(usize),
    Repair,
    OpenFolder,
    /// A file of the meeting folder: `notes.md`, `transcript.md`, `audio.wav`.
    OpenFile(&'static str),
    DeleteOpen,
    DeleteWhat(DelWhat),
    DeleteNext,
    DeleteCancel,
    DeleteGo,
    MoreLines,
    /// A "said at" link: show the transcript at this time.
    JumpTo(u32),
    // Live panel of a Realtime meeting (milestone 11, M11-F04)
    /// The "Ask the assistant" box was edited.
    AssistAskEdit(String),
    /// "Ask": send the box.
    AssistAskSend,
    AssistPin(u32),
    AssistDismiss(u32),
    AssistCopy(u32),
    AssistClear,
    /// "Pause suggestions".
    AssistPause,
    /// "Resume".
    AssistResume,
    /// "Start again".
    AssistRestart,
    /// "Pick another AI…": the provider settings.
    AssistPickOther,
    /// A card key in a suggestion: opens the card.
    AssistCard(String),
    /// "Detach": a request for the suggestions window (M11-F05 opens it).
    AssistDetach,
    /// The chip on the recording bar: the page of the meeting that records.
    AssistOpenPanel,
    /// The live text was scrolled; `true` when it is at the end.
    AssistScrolled(bool),
    /// "Latest": jump to the end of the live text.
    AssistLatest,
    /// The window's close button.
    QuitRequested,
    /// "Stop and save, then quit".
    QuitStop,
}

/// Screen state that is not data.
#[derive(Debug, Default)]
pub struct MediaUi {
    pub dialog: Option<StartForm>,
    pub hints_draft: Option<String>,
    pub listening_key: bool,
    pub key_note: Option<String>,
    /// The app closes as soon as the running recording has been saved.
    pub quit_after_stop: bool,
    /// Commands the screens asked for (tests have no floor to send to).
    #[cfg(test)]
    pub sent: Vec<MediaCmd>,
    /// "Changes are saved at once" line; set to what just happened.
    pub say: Option<String>,
}

#[derive(Debug, Default)]
pub struct MediaState {
    pub data: MediaData,
    pub ui: MediaUi,
    /// Meetings per floor (index = floor id as used by the app).
    pub meetings: std::collections::HashMap<crate::model::FloorId, Vec<MeetingRow>>,
    pub requested: bool,
    /// Floors whose meeting list was asked for.
    pub listed: std::collections::HashSet<crate::model::FloorId>,
    /// The open meeting's page data and state.
    pub detail: Option<MeetingDetail>,
    pub page: MeetingUi,
    /// The live panel of a Realtime meeting (milestone 11).
    pub assist: crate::assist::AssistPanel,
}

/// Agents that can write the notes, as the settings list shows them.
pub const NOTES_DEFAULT: &str = "Same as the folder's orchestrator (default)";
pub const NOTES_AGENTS: [&str; 4] = [
    NOTES_DEFAULT,
    "Claude Code · Sonnet 5.5",
    "Claude Code · Opus 5.5",
    "Antigravity · Claude Sonnet 4.6",
];

pub const WINDOWS_DEFAULT: &str = "Windows default";

/// Labels of a device picker: the default first (with the device's name), then every device.
pub fn device_options(default_name: &str, devices: &[String]) -> Vec<String> {
    let mut v = vec![if default_name.is_empty() {
        WINDOWS_DEFAULT.to_owned()
    } else {
        format!("{WINDOWS_DEFAULT} · {default_name}")
    }];
    v.extend(devices.iter().cloned());
    v
}

/// The device a label stands for: `None` is the Windows default.
pub fn device_from_label(label: &str) -> Option<String> {
    if label.starts_with(WINDOWS_DEFAULT) {
        None
    } else {
        Some(label.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> MediaData {
        MediaData {
            loaded: true,
            available: true,
            settings: MediaSettings::default(),
            models: vec![ModelRow {
                name: "large-v3-turbo".into(),
                mb: 1549,
                note: String::new(),
                state: ModelState::Have,
            }],
            sources: MediaSources {
                displays: vec![DisplayRef {
                    name: "Display 1".into(),
                    detail: "2560 × 1440".into(),
                }],
                mics: vec!["Mic".into()],
                ..Default::default()
            },
            free_mb: 200_000,
            drive: "D:".into(),
            ..Default::default()
        }
    }

    fn form(d: &MediaData) -> StartForm {
        StartForm::new(&d.settings, &d.sources, "2026-11-16".into(), "10:00".into())
    }

    #[test]
    fn a_roomy_start_has_no_refusal_and_no_warning() {
        let d = data();
        let g = start_gate(&d, &form(&d));
        assert!(g.can_start());
        assert!(g.warnings.is_empty());
    }

    #[test]
    fn under_500_mb_the_start_is_refused() {
        let mut d = data();
        d.free_mb = 410;
        let g = start_gate(&d, &form(&d));
        assert_eq!(
            g.refusal,
            Some(Refusal::NoSpace {
                free_mb: 410,
                drive: "D:".into()
            })
        );
    }

    #[test]
    fn under_two_hours_of_room_warns_but_allows() {
        let mut d = data();
        d.free_mb = 2150; // about 2.1 GB: ~1.3 h of video
        let g = start_gate(&d, &form(&d));
        assert!(g.can_start());
        assert!(matches!(g.warnings[0], Warning::LowSpace { .. }));
        // audio only needs far less per hour: the same room is enough
        let mut f = form(&d);
        f.mode = RecMode::Audio;
        assert!(start_gate(&d, &f).warnings.is_empty());
    }

    #[test]
    fn a_second_recording_is_refused_and_names_the_tab() {
        let mut d = data();
        d.recording = Some(RecInfo::new("mobile-app", "Release check", 1267));
        let g = start_gate(&d, &form(&d));
        assert!(matches!(g.refusal, Some(Refusal::Busy { ref tab, .. }) if tab == "mobile-app"));
    }

    #[test]
    fn no_microphone_refuses_and_a_missing_model_only_warns() {
        let mut d = data();
        d.sources.mics.clear();
        assert_eq!(start_gate(&d, &form(&d)).refusal, Some(Refusal::NoMic));
        let mut d = data();
        d.models[0].state = ModelState::None;
        let g = start_gate(&d, &form(&d));
        assert!(g.can_start());
        assert_eq!(g.warnings, vec![Warning::NoModel]);
    }

    #[test]
    fn the_last_source_is_first_in_the_dialog() {
        let mut d = data();
        d.sources.windows.push(WindowRef {
            title: "Zoom Meeting".into(),
            program: "Zoom.exe".into(),
        });
        d.settings.last_source = Some("Window: Zoom Meeting".into());
        assert_eq!(form(&d).source, Some(1));
        d.settings.last_source = None;
        assert_eq!(form(&d).source, Some(0));
    }

    #[test]
    fn folder_preview_follows_the_naming_rule() {
        assert_eq!(
            folder_preview("2026-11-16", "10:00", "Weekly Sync!"),
            "meetings\\2026-11-16_10-00_weekly-sync\\"
        );
        assert_eq!(
            folder_preview("2026-11-16", "10:00", "  "),
            "meetings\\2026-11-16_10-00_meeting\\"
        );
        let long = folder_preview("2026-11-16", "10:00", &"a".repeat(60));
        assert!(long.ends_with(&format!("{}\\", "a".repeat(40))));
    }

    #[test]
    fn sizes_and_times_read_plainly() {
        assert_eq!(size_mb(1549.0), "1.5 GB");
        assert_eq!(size_mb(547.0), "547 MB");
        assert_eq!(clock(3611), "01:00:11");
        assert_eq!(dur(3611), "1 h 00 min");
        assert_eq!(dur(2527), "42 min");
    }

    #[test]
    fn video_costs_more_per_hour_than_audio_and_settings_scale_it() {
        let mut s = MediaSettings::default();
        let audio = gb_per_hour(RecMode::Audio, &s, 1440);
        let normal = gb_per_hour(RecMode::Video, &s, 1080);
        assert!(normal > audio);
        s.resolution = Resolution::P720;
        assert!(gb_per_hour(RecMode::Video, &s, 1440) < normal);
        s.fps = 30;
        s.resolution = Resolution::Source;
        assert!(gb_per_hour(RecMode::Video, &s, 1080) > normal);
    }

    #[test]
    fn hint_words_split_on_commas_and_lines_and_stop_at_200() {
        assert_eq!(
            hint_words("Luthfi, Midtrans\nPPN,, "),
            vec!["Luthfi", "Midtrans", "PPN"]
        );
        let many = (0..300)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(hint_words(&many).len(), 200);
    }

    #[test]
    fn a_shortcut_needs_a_modifier() {
        assert_eq!(
            shortcut_text(true, true, false, "Space").unwrap(),
            "Ctrl+Alt+Space"
        );
        assert!(shortcut_text(false, false, false, "A").is_err());
    }

    #[test]
    fn device_labels_round_trip() {
        let o = device_options("Jabra", &["Speakers".into()]);
        assert_eq!(o[0], "Windows default · Jabra");
        assert_eq!(device_from_label(&o[0]), None);
        assert_eq!(device_from_label(&o[1]), Some("Speakers".into()));
    }
}
