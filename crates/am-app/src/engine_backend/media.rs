//! Milestone 10: the real engine behind the Recording and Meetings screens (M10-F wire; plan-m10.md
//! 2.13). Maps `media::MediaCmd` onto `am_engine::EngineCommand` and `am_engine::MediaEvent` /
//! `MeetingEvent` onto `media::MediaEvent`. Plain functions and one state struct: no engine handle
//! is needed, so every mapping is tested without a floor (`media_tests.rs`).
//!
//! What the UI keeps in one piece (one `MediaData`, one `RecInfo`, a detail page whose transcript
//! grows page by page) the engine sends in parts; `MediaBridge` joins the parts again.

use std::collections::HashMap;
use std::path::Path;

use am_core::media as cmedia;
use am_core::meeting as cm;
use am_engine::{
    Assist, DeleteWhat, EngineCommand as Cmd, MediaSourcesView, MeetingEvent, MeetingHint,
    MeetingMode, MeetingView, ModelStateView, SourceRef,
};

use crate::media::*;
use crate::model::FloorId;

/// What one call gives back: events for the UI and commands for the engine floor that asked.
#[derive(Default)]
pub(crate) struct Out {
    pub events: Vec<MediaEvent>,
    pub cmds: Vec<Cmd>,
}

/// The transcript lines already sent for the open meeting.
#[derive(Default)]
struct Page {
    /// Segments (not lines): the engine pages by segment, the UI's `from` counts mutes too.
    segments: usize,
    lines: Vec<TrLine>,
}

#[derive(Default)]
pub(crate) struct MediaBridge {
    core: cmedia::MediaSettings,
    sources: MediaSourcesView,
    models: Vec<ModelRow>,
    gpu: GpuState,
    have_settings: bool,
    have_sources: bool,
    have_models: bool,
    loaded: bool,
    testing: bool,
    /// The recording that runs now and the floor it runs on.
    rec: Option<(FloorId, RecInfo)>,
    /// Video source of the running recording as the start dialog named it.
    rec_source: String,
    /// The meeting page that is open.
    open: Option<(FloorId, String)>,
    page: Page,
    detail: Option<MeetingDetail>,
    /// Last state seen per floor, to ask for a fresh list when it changes.
    states: HashMap<FloorId, (String, cm::MeetingState)>,
}

// ------------------------------------------------------------------------------ small mappers

/// `2026-11-16`, `10:00` of an ISO start time, in local time; falls back to the text itself.
pub(crate) fn date_time(started_at: &str) -> (String, String) {
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(started_at) {
        let l = t.with_timezone(&chrono::Local);
        return (
            l.format("%Y-%m-%d").to_string(),
            l.format("%H:%M").to_string(),
        );
    }
    let d = started_at.get(..10).unwrap_or("").to_owned();
    let t = started_at.get(11..16).unwrap_or("").to_owned();
    (d, t)
}

pub(crate) fn mode_from(m: MeetingMode) -> RecMode {
    match m {
        MeetingMode::Video => RecMode::Video,
        MeetingMode::Audio => RecMode::Audio,
    }
}

pub(crate) fn mode_to(m: RecMode) -> MeetingMode {
    match m {
        RecMode::Video => MeetingMode::Video,
        RecMode::Audio => MeetingMode::Audio,
    }
}

pub(crate) fn state_from(s: cm::MeetingState, failed: Option<cm::FailedStep>) -> MeetingState {
    match s {
        cm::MeetingState::Recording => MeetingState::Recording,
        cm::MeetingState::Finishing => MeetingState::Finishing,
        cm::MeetingState::Transcribing => MeetingState::Transcribing,
        cm::MeetingState::WritingNotes => MeetingState::WritingNotes,
        cm::MeetingState::Done => MeetingState::Done,
        cm::MeetingState::Interrupted => MeetingState::Interrupted,
        cm::MeetingState::Failed => MeetingState::Failed(match failed {
            Some(cm::FailedStep::Transcribe) => FailedStep::Transcribe,
            Some(cm::FailedStep::Notes) => FailedStep::Notes,
            _ => FailedStep::Record,
        }),
    }
}

fn notes_mark(n: cm::NotesState, wanted: Option<bool>) -> NotesMark {
    match n {
        cm::NotesState::Done => NotesMark::Done,
        cm::NotesState::Failed => NotesMark::Failed,
        cm::NotesState::None | cm::NotesState::Running => {
            if wanted == Some(false) {
                NotesMark::Off
            } else {
                NotesMark::None
            }
        }
    }
}

/// One line of live text (milestone 11) as the panel keeps it.
pub(crate) fn live_line(s: &cm::SegmentView) -> MediaEvent {
    MediaEvent::LiveLine {
        line: SegLine {
            t: s.t0.max(0.0) as u32,
            speaker: match s.speaker {
                cm::Speaker::You => Speaker::You,
                cm::Speaker::Others => Speaker::Others,
            },
            lang: s.lang.clone(),
            text: s.text.clone(),
        },
        t1: s.t1.max(0.0) as u32,
    }
}

/// A line of the meetings list.
pub(crate) fn row_from(r: &cm::MeetingRow) -> MeetingRow {
    let (date, time) = date_time(&r.started_at);
    MeetingRow {
        id: r.id.clone(),
        date,
        time,
        title: r.title.clone(),
        seconds: r.seconds.min(u32::MAX as u64) as u32,
        mode: mode_from(r.mode),
        state: state_from(r.state, r.failed_step),
        notes: notes_mark(r.notes, Some(r.notes_wanted)),
        cards: (r.cards_proposed > 0).then(|| {
            (
                r.cards_created.min(255) as u8,
                r.cards_proposed.min(255) as u8,
            )
        }),
        gb: r.recording_bytes as f32 / (1024.0 * 1024.0 * 1024.0),
        deleted: r.recording_deleted,
    }
}

fn mb(bytes: u64) -> u32 {
    (bytes / (1024 * 1024)).min(u32::MAX as u64) as u32
}

pub(crate) fn model_state(s: &ModelStateView) -> ModelState {
    match s {
        ModelStateView::Missing => ModelState::None,
        ModelStateView::Partial { percent } => ModelState::Stopped(*percent),
        ModelStateView::Downloading { percent } => ModelState::Loading(*percent),
        ModelStateView::Ready => ModelState::Have,
        ModelStateView::Bad { .. } => ModelState::Bad,
    }
}

pub(crate) fn model_row(m: &am_engine::ModelRowView) -> ModelRow {
    ModelRow {
        name: m.name.clone(),
        mb: mb(m.bytes),
        note: match &m.state {
            ModelStateView::Bad { reason } if m.note.is_empty() => reason.clone(),
            _ => m.note.clone(),
        },
        state: model_state(&m.state),
    }
}

fn gpu_from(name: &str, in_use: bool, memory_bytes: u64, reason: &Option<String>) -> GpuState {
    if in_use {
        let memory_gb = (memory_bytes as f64 / (1024.0 * 1024.0 * 1024.0))
            .round()
            .clamp(0.0, 255.0) as u8;
        GpuState::InUse {
            name: name.to_owned(),
            memory_gb,
        }
    } else if name.is_empty() {
        GpuState::None
    } else {
        GpuState::NotUsable {
            name: name.to_owned(),
            reason: reason.clone().unwrap_or_default(),
        }
    }
}

fn default_name(v: &[am_engine::DeviceView]) -> String {
    v.iter()
        .find(|d| d.is_default)
        .map(|d| d.name.clone())
        .unwrap_or_default()
}

pub(crate) fn sources_from(v: &MediaSourcesView) -> MediaSources {
    MediaSources {
        displays: v
            .displays
            .iter()
            .map(|d| DisplayRef {
                name: d.name.clone(),
                detail: format!(
                    "{}×{} · {} Hz{}",
                    d.width,
                    d.height,
                    d.refresh_hz,
                    if d.primary { " · main" } else { "" }
                ),
            })
            .collect(),
        windows: v
            .windows
            .iter()
            .map(|w| WindowRef {
                title: w.title.clone(),
                program: w.program.clone(),
            })
            .collect(),
        mics: v.microphones.iter().map(|d| d.name.clone()).collect(),
        outputs: v.outputs.iter().map(|d| d.name.clone()).collect(),
        default_mic: default_name(&v.microphones),
        default_output: default_name(&v.outputs),
    }
}

/// Device id from the name the picker shows (an unknown name is kept as it is).
fn device_id(list: &[am_engine::DeviceView], name: &Option<String>) -> Option<String> {
    name.as_ref().map(|n| {
        list.iter()
            .find(|d| &d.name == n)
            .map_or_else(|| n.clone(), |d| d.id.clone())
    })
}

fn device_name(list: &[am_engine::DeviceView], id: &Option<String>) -> Option<String> {
    id.as_ref().map(|i| {
        list.iter()
            .find(|d| &d.id == i)
            .map_or_else(|| i.clone(), |d| d.name.clone())
    })
}

fn source_text(s: &SourceRef) -> String {
    if s.kind == "window" {
        format!("Window: {}", s.name)
    } else {
        s.name.clone()
    }
}

/// The engine's reference for a source name the UI uses.
pub(crate) fn source_ref(name: &str, v: &MediaSourcesView) -> SourceRef {
    if let Some(title) = name.strip_prefix("Window: ") {
        let program = v
            .windows
            .iter()
            .find(|w| w.title == title)
            .map(|w| w.program.clone());
        SourceRef {
            kind: "window".into(),
            name: title.to_owned(),
            program,
        }
    } else {
        SourceRef {
            kind: "screen".into(),
            name: name.to_owned(),
            program: None,
        }
    }
}

fn language_from(l: cmedia::SpeechLanguage) -> Language {
    match l {
        cmedia::SpeechLanguage::AutoIdEn => Language::AutoIdEn,
        cmedia::SpeechLanguage::Indonesian => Language::Indonesian,
        cmedia::SpeechLanguage::English => Language::English,
        cmedia::SpeechLanguage::AutoAny => Language::AutoAny,
    }
}

fn language_to(l: Language) -> cmedia::SpeechLanguage {
    match l {
        Language::AutoIdEn => cmedia::SpeechLanguage::AutoIdEn,
        Language::Indonesian => cmedia::SpeechLanguage::Indonesian,
        Language::English => cmedia::SpeechLanguage::English,
        Language::AutoAny => cmedia::SpeechLanguage::AutoAny,
    }
}

/// The pick-list labels of `NOTES_AGENTS` and the provider and model the engine launches.
const NOTES_PAIRS: [(&str, &str, &str); 3] = [
    ("Claude Code · Sonnet 5.5", "claude", "claude-sonnet-5-5"),
    ("Claude Code · Opus 5.5", "claude", "claude-opus-5-5"),
    (
        "Antigravity · Claude Sonnet 4.6",
        "antigravity",
        "Claude Sonnet 4.6 (Thinking)",
    ),
];

/// The settings pick-list label of the saved agent (`provider/model` text for one the list does
/// not know), or `None` for the orchestrator's own.
fn notes_agent_from(s: &cmedia::MediaSettings) -> Option<String> {
    let known = NOTES_PAIRS.iter().find(|(_, p, m)| {
        s.notes_provider.as_deref() == Some(*p) && s.notes_model.as_deref() == Some(*m)
    });
    if let Some((label, _, _)) = known {
        return Some((*label).to_owned());
    }
    match (&s.notes_provider, &s.notes_model) {
        (Some(p), Some(m)) => Some(format!("{p}/{m}")),
        (Some(p), None) => Some(p.clone()),
        _ => None,
    }
}

pub(crate) fn settings_from(s: &cmedia::MediaSettings, v: &MediaSourcesView) -> MediaSettings {
    MediaSettings {
        model: s.speech_model.clone(),
        language: language_from(s.language),
        hints: s.hint_words.join(", "),
        gpu: s.use_gpu,
        resolution: match s.resolution {
            cmedia::VideoResolution::Source => Resolution::Source,
            cmedia::VideoResolution::P1080 => Resolution::P1080,
            cmedia::VideoResolution::P720 => Resolution::P720,
        },
        fps: s.fps.min(255) as u8,
        quality: match s.quality {
            cmedia::VideoQuality::Low => Quality::Low,
            cmedia::VideoQuality::Normal => Quality::Normal,
            cmedia::VideoQuality::High => Quality::High,
        },
        output: device_name(&v.outputs, &s.output_device),
        mic: device_name(&v.microphones, &s.microphone),
        notes: s.notes,
        notes_agent: notes_agent_from(s),
        ptt: s.push_to_talk.clone(),
        voice_max_min: (s.voice_max_seconds / 60).clamp(1, 255) as u8,
        max_hours: (s.longest_recording_seconds / 3600).clamp(1, 255) as u8,
        notice_seen: s.notice_shown,
        last_source: s.last_source.as_ref().map(source_text),
        assist: s.assist.clone(),
    }
}

/// The settings the UI edited, laid over the engine's last ones (so `model_files` and the like that
/// the screen does not show are kept).
pub(crate) fn settings_to(
    ui: &MediaSettings,
    base: &cmedia::MediaSettings,
    v: &MediaSourcesView,
) -> cmedia::MediaSettings {
    let mut s = base.clone();
    s.speech_model = ui.model.clone();
    s.language = language_to(ui.language);
    s.hint_words = hint_words(&ui.hints);
    s.use_gpu = ui.gpu;
    s.resolution = match ui.resolution {
        Resolution::Source => cmedia::VideoResolution::Source,
        Resolution::P1080 => cmedia::VideoResolution::P1080,
        Resolution::P720 => cmedia::VideoResolution::P720,
    };
    s.fps = ui.fps as u32;
    s.quality = match ui.quality {
        Quality::Low => cmedia::VideoQuality::Low,
        Quality::Normal => cmedia::VideoQuality::Normal,
        Quality::High => cmedia::VideoQuality::High,
    };
    s.output_device = device_id(&v.outputs, &ui.output);
    s.microphone = device_id(&v.microphones, &ui.mic);
    s.notes = ui.notes;
    match ui.notes_agent.as_deref() {
        None => {
            s.notes_provider = None;
            s.notes_model = None;
        }
        Some(a) if NOTES_PAIRS.iter().any(|(l, _, _)| *l == a) => {
            let (_, p, m) = NOTES_PAIRS.iter().find(|(l, _, _)| *l == a).unwrap();
            s.notes_provider = Some((*p).to_owned());
            s.notes_model = Some((*m).to_owned());
        }
        Some(a) => match a.split_once('/') {
            Some((p, m)) => {
                s.notes_provider = Some(p.to_owned());
                s.notes_model = Some(m.to_owned());
            }
            None => {
                s.notes_provider = Some(a.to_owned());
                s.notes_model = None;
            }
        },
    }
    s.push_to_talk = ui.ptt.clone();
    s.voice_max_seconds = ui.voice_max_min as u32 * 60;
    s.longest_recording_seconds = ui.max_hours as u64 * 3600;
    s.notice_shown = ui.notice_seen;
    s.last_source = ui.last_source.as_deref().map(|n| source_ref(n, v));
    s.assist = ui.assist.clone();
    s.assist.sanitize();
    s
}

fn hint_from(h: &MeetingHint) -> Option<RecHint> {
    Some(match h {
        MeetingHint::NoMic => RecHint::NoMic,
        MeetingHint::NoSystem => RecHint::NoSystem,
        MeetingHint::DeviceLost { now, .. } => RecHint::Device {
            now: if now.trim().is_empty() {
                "the Windows default".into()
            } else {
                now.clone()
            },
        },
        MeetingHint::VideoStopped { .. } => RecHint::VideoStopped,
        MeetingHint::DiskLow { free_bytes } => RecHint::Disk {
            free_mb: mb(*free_bytes),
        },
        MeetingHint::EndsIn { minutes } => RecHint::Max { minutes: *minutes },
        // Shown as the refusal text instead: there is no sound source to name.
        MeetingHint::OpenFailed { .. } => return None,
    })
}

// ------------------------------------------------------------------------------ the detail page

fn step_left(s: Option<u64>) -> String {
    match s {
        None => String::new(),
        Some(s) if s < 60 => "under 1 min left".into(),
        Some(s) => format!("about {} min left", s.div_ceil(60)),
    }
}

fn lines_of(d: &am_engine::MeetingDetail) -> Vec<TrLine> {
    let mut v: Vec<TrLine> = d
        .segments
        .iter()
        .map(|s| {
            TrLine::Seg(SegLine {
                t: s.t0.max(0.0) as u32,
                speaker: match s.speaker {
                    cm::Speaker::You => Speaker::You,
                    cm::Speaker::Others => Speaker::Others,
                },
                lang: s.lang.clone(),
                text: s.text.clone(),
            })
        })
        .collect();
    // Mute stretches go in at their time, within the span this page covers.
    let end = d.from + d.segments.len() >= d.total_lines;
    let lo = if d.from == 0 {
        0.0
    } else {
        d.segments.first().map_or(0.0, |s| s.t0)
    };
    let hi = if end {
        f64::MAX
    } else {
        d.segments.last().map_or(0.0, |s| s.t0)
    };
    for m in &d.file.mutes {
        if m.from >= lo && m.from <= hi {
            v.push(TrLine::Muted {
                from: m.from as u32,
                to: m.to as u32,
            });
        }
    }
    v.sort_by_key(|l| l.at());
    v
}

fn list_items(notes: &str, name: &str) -> Vec<String> {
    cm::section_text(notes, name)
        .map(|t| {
            t.lines()
                .map(|l| l.trim().trim_start_matches(['-', '*']).trim())
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn prio(p: &str) -> Prio {
    match p {
        "high" => Prio::High,
        "low" => Prio::Low,
        _ => Prio::Medium,
    }
}

/// The detail page of the UI from the engine's page and the lines already gathered.
pub(crate) fn detail_from(d: &am_engine::MeetingDetail, lines: Vec<TrLine>) -> MeetingDetail {
    let f = &d.file;
    let mut row = row_from(&f.row());
    row.notes = notes_mark(f.notes.state, Some(f.notes.wanted));
    row.gb = d.recording_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
    row.deleted = d.recording_deleted;
    let notes = d.notes_md.clone().unwrap_or_default();
    let read = cm::read_proposed_cards(&notes);
    let proposals: Vec<Proposal> = read
        .cards
        .iter()
        .enumerate()
        .map(|(i, c)| Proposal {
            index: i,
            title: c.title.clone(),
            detail: c.detail.clone(),
            assignee: c.assignee.clone(),
            priority: prio(&c.priority),
            at: c.at.clone(),
            card: f
                .proposals
                .iter()
                .find(|p| p.index == i)
                .and_then(|p| p.card.clone()),
        })
        .collect();
    if !proposals.is_empty() {
        let made = proposals.iter().filter(|p| p.card.is_some()).count();
        row.cards = Some((made.min(255) as u8, proposals.len().min(255) as u8));
    }
    let source = if f.source.kind == "none" {
        String::new()
    } else {
        f.source.name.clone()
    };
    let kept = if d.recording_deleted {
        String::new()
    } else {
        let mut k = format!("audio.wav ({})", dur(row.seconds));
        if f.video_pieces > 0 {
            k.push_str(&format!(", {} video pieces", f.video_pieces));
        }
        k
    };
    let cut_at = if f.state == cm::MeetingState::Interrupted {
        let (_, t) = date_time(&f.started_at);
        let secs: u32 = t
            .split(':')
            .filter_map(|x| x.parse::<u32>().ok())
            .fold(0, |a, x| a * 60 + x);
        let end = (secs + f.seconds as u32 / 60 * 60) % 86_400;
        format!("{:02}:{:02}", end / 3600, (end / 60) % 60)
    } else {
        String::new()
    };
    let reason = f
        .error
        .clone()
        .or_else(|| f.stop_reason.clone())
        .or_else(|| f.video_ended_early.clone());
    MeetingDetail {
        row,
        source,
        model: f.speech.model.clone(),
        language: f.speech.language.clone(),
        gpu: f.speech.gpu,
        took_s: (f.speech.seconds > 0).then_some(f.speech.seconds.min(u32::MAX as u64) as u32),
        dir: d.dir.clone(),
        files: count_files(&d.dir),
        video_pieces: f.video_pieces,
        reason,
        kept,
        cut_at,
        wait: d.wait.as_ref().map(|w| match w {
            am_engine::MeetingWait::Paused { .. } => Wait::Paused,
            am_engine::MeetingWait::Model { name, percent } => Wait::Model {
                pct: percent.unwrap_or(0),
                text: match percent {
                    Some(p) => format!("downloading {name} · {p} % of the model"),
                    None => format!("{name} is not downloaded yet"),
                },
            },
        }),
        progress: d.progress.map(|(pct, left)| StepProgress {
            pct,
            left: step_left(left),
        }),
        words: d.words.min(u32::MAX as usize) as u32,
        notes_secs: d.notes_seconds.max(f.notes.seconds).min(u32::MAX as u64) as u32,
        summary: list_items(&notes, "Summary"),
        decisions: list_items(&notes, "Decisions"),
        actions: list_items(&notes, "Action items"),
        proposals,
        proposal_hint: read.hint.filter(|_| !notes.is_empty()),
        notes_md: notes,
        lines,
        total_lines: d.total_lines.min(u32::MAX as usize) as u32,
        dropped: f.speech.dropped,
        realtime: f.live.is_some(),
        topic: d.topic.clone().filter(|t| !t.trim().is_empty()),
        suggestions: d.suggestions.iter().map(past_sug).collect(),
    }
}

/// One suggestion of the engine's page (F19.5b).
fn past_sug(s: &am_core::assist::SuggestionView) -> PastSug {
    let secs = |x: f64| x.max(0.0).round().min(u32::MAX as f64) as u32;
    PastSug {
        seq: s.seq,
        t: secs(s.t),
        jump: secs(if s.t0 > 0.0 { s.t0 } else { s.t }),
        kind: s.kind,
        text: s.text.clone(),
        cards: s.cards.clone(),
        quote: s.quote.clone(),
        pinned: s.state == am_core::assist::MarkState::Pinned,
        dismissed: s.state == am_core::assist::MarkState::Dismissed,
    }
}

fn count_files(dir: &Path) -> u32 {
    std::fs::read_dir(dir).map_or(0, |r| r.flatten().count() as u32)
}

// ------------------------------------------------------------------------------ the bridge

impl MediaBridge {
    /// The recording that runs, from a floor's `FloorView.meeting` (or a `State` event): drives the
    /// red bar and the tab mark (plan-m10.md 2.2, F18.9a: visible while a recording runs and gone
    /// within 2 seconds of the stop, right after `Finishing`; `Transcribing` and `WritingNotes` show
    /// on the Meetings list and the meeting's state panel, not on the red bar).
    pub(crate) fn view(
        &mut self,
        floor: FloorId,
        tab: &str,
        v: Option<&MeetingView>,
    ) -> Option<MediaEvent> {
        let active = v.filter(|m| {
            matches!(
                m.state,
                cm::MeetingState::Recording | cm::MeetingState::Finishing
            )
        });
        match active {
            Some(m) => {
                let hint = self
                    .rec
                    .as_ref()
                    .filter(|(f, i)| *f == floor && i.title == m.title)
                    .and_then(|(_, i)| i.hint.clone());
                let info = RecInfo {
                    tab: tab.to_owned(),
                    floor: Some(floor),
                    title: m.title.clone(),
                    mode: mode_from(m.mode),
                    source: self.rec_source.clone(),
                    seconds: m.seconds.min(u32::MAX as u64) as u32,
                    muted: m.muted,
                    hint,
                };
                if self
                    .rec
                    .as_ref()
                    .is_some_and(|(f, i)| *f == floor && *i == info)
                {
                    return None;
                }
                self.rec = Some((floor, info.clone()));
                Some(MediaEvent::Recording(Some(info)))
            }
            None if self.rec.as_ref().is_some_and(|(f, _)| *f == floor) => {
                self.rec = None;
                self.rec_source.clear();
                Some(MediaEvent::Recording(None))
            }
            None => None,
        }
    }

    /// A tab closed: when the recording ran on that floor the engine took the floor away before
    /// `Finishing` could be polled, so drop the red bar here (M10-R4).
    pub(crate) fn floor_closed(&mut self, floor: FloorId) -> Option<MediaEvent> {
        if self.rec.as_ref().is_some_and(|(f, _)| *f == floor) {
            self.rec = None;
            self.rec_source.clear();
            return Some(MediaEvent::Recording(None));
        }
        None
    }

    /// The full `Data` the first time everything is known, and again after new sources (those carry
    /// the free space). The UI keeps its own `testing` flag, so the bridge tracks it too.
    fn data(&mut self) -> Option<MediaEvent> {
        if !(self.have_settings && self.have_sources && self.have_models) {
            return None;
        }
        self.loaded = true;
        let s = &self.sources;
        let d = MediaData {
            loaded: true,
            available: true,
            settings: settings_from(&self.core, s),
            models: self.models.clone(),
            gpu: self.gpu.clone(),
            sources: sources_from(s),
            levels: (0, 0),
            testing: self.testing,
            free_mb: if s.free_bytes == u64::MAX {
                u32::MAX
            } else {
                mb(s.free_bytes)
            },
            drive: s.drive.clone(),
            model_dir_mb: mb(s.models_bytes),
            recording: self.rec.as_ref().map(|(_, i)| i.clone()),
            refusal: None,
        };
        Some(MediaEvent::Data(Box::new(d)))
    }

    /// App wide news (arrives with an empty floor id).
    pub(crate) fn on_media(&mut self, e: am_engine::MediaEvent) -> Vec<MediaEvent> {
        use am_engine::MediaEvent as E;
        let mut out = vec![];
        match e {
            E::Sources(v) => {
                self.sources = v;
                self.have_sources = true;
                // The device names in the settings depend on the lists.
                if self.have_settings {
                    out.push(MediaEvent::Settings(Box::new(settings_from(
                        &self.core,
                        &self.sources,
                    ))));
                }
                out.push(MediaEvent::Sources(sources_from(&self.sources)));
                out.extend(self.data());
            }
            E::Settings(s) => {
                self.core = *s;
                self.have_settings = true;
                out.push(MediaEvent::Settings(Box::new(settings_from(
                    &self.core,
                    &self.sources,
                ))));
                if !self.loaded {
                    out.extend(self.data());
                }
            }
            E::Models(v) => {
                self.models = v.iter().map(model_row).collect();
                self.have_models = true;
                out.push(MediaEvent::Models(self.models.clone()));
                if !self.loaded {
                    out.extend(self.data());
                }
            }
            E::Model { name, state } => {
                if let Some(r) = self.models.iter_mut().find(|r| r.name == name) {
                    r.state = model_state(&state);
                    out.push(MediaEvent::Models(self.models.clone()));
                }
            }
            E::Gpu {
                name,
                in_use,
                memory_bytes,
                reason,
            } => {
                self.gpu = gpu_from(&name, in_use, memory_bytes, &reason);
                out.push(MediaEvent::Gpu(self.gpu.clone()));
            }
            E::Levels { you, others } => out.push(MediaEvent::Levels { you, others }),
            E::Refused { reason } => out.push(MediaEvent::Refused(reason)),
        }
        out
    }

    /// Voice input news of one composer (the floor says which).
    pub(crate) fn on_voice(e: am_engine::VoiceEvent) -> MediaEvent {
        use crate::voice::VoiceEvent as V;
        use am_engine::VoiceEvent as E;
        MediaEvent::Voice(match e {
            E::Recording { level, seconds } => V::Recording { level, seconds },
            E::Loading => V::Loading,
            E::Text {
                target,
                text,
                audio,
                size,
                seconds,
                langs,
            } => V::Text {
                target,
                text,
                audio,
                size,
                seconds,
                langs,
            },
            E::Nothing { seconds } => V::Nothing { seconds },
            E::Failed { reason } => V::Failed { reason },
        })
    }

    /// News of the meeting assistant (M11-F04): the panel draws from these.
    pub(crate) fn on_assist(e: am_engine::AssistEvent) -> MediaEvent {
        use crate::assist::AssistEv as U;
        use am_engine::AssistEvent as E;
        MediaEvent::Assist(match e {
            E::State(v) => U::State(v),
            E::Suggestion(s) => U::Suggestion(s),
            E::Topic { text, t } => U::Topic { text, t },
            E::Marked { seq, state } => U::Marked { seq, state },
            E::Behind { seconds } => U::Behind(seconds),
            E::Refused { reason } => U::Refused(reason),
        })
    }

    /// News of one floor's meetings.
    pub(crate) fn on_meeting(&mut self, floor: FloorId, tab: &str, e: MeetingEvent) -> Out {
        let mut out = Out::default();
        match e {
            MeetingEvent::State(v) => {
                out.events.extend(self.view(floor, tab, Some(&v)));
                let key = (v.id.clone(), v.state);
                if self.states.get(&floor) != Some(&key) {
                    self.states.insert(floor, key);
                    // A step ended or began: the list and an open page are out of date.
                    out.cmds.push(Cmd::MeetingList);
                    if self.open.as_ref() == Some(&(floor, v.id.clone())) {
                        self.page = Page::default();
                        out.cmds.push(Cmd::MeetingOpen { id: v.id });
                    }
                }
            }
            MeetingEvent::List(rows) => out.events.push(MediaEvent::Meetings {
                floor,
                rows: rows.iter().map(row_from).collect(),
            }),
            MeetingEvent::Detail(d) => {
                if self.open.as_ref() != Some(&(floor, d.file.id.clone())) {
                    return out;
                }
                if d.from == 0 {
                    self.page = Page::default();
                }
                if d.from == self.page.segments {
                    self.page.segments += d.segments.len();
                    self.page.lines.extend(lines_of(&d));
                    self.page.lines.sort_by_key(|l| l.at());
                }
                let ui = detail_from(&d, self.page.lines.clone());
                self.detail = Some(ui.clone());
                out.events.push(MediaEvent::Detail(Box::new(ui)));
            }
            MeetingEvent::Levels { you, others } => {
                out.events.push(MediaEvent::Levels { you, others })
            }
            MeetingEvent::Progress {
                percent,
                seconds_left,
            } => {
                if let Some(d) = self.detail.as_mut() {
                    if d.row.state == MeetingState::Transcribing {
                        d.progress = Some(StepProgress {
                            pct: percent,
                            left: step_left(seconds_left),
                        });
                        out.events.push(MediaEvent::Detail(Box::new(d.clone())));
                    }
                }
            }
            MeetingEvent::Hint(h) => {
                if let (Some(hint), Some((f, info))) = (hint_from(&h), self.rec.as_mut()) {
                    if *f == floor {
                        info.hint = Some(hint);
                        out.events.push(MediaEvent::Recording(Some(info.clone())));
                    }
                } else if let MeetingHint::OpenFailed { reason, .. } = h {
                    out.events.push(MediaEvent::Refused(reason));
                }
            }
            // The live pass sends segments; the final pass sends none (milestone 11).
            MeetingEvent::Segment(s) => out.events.push(live_line(&s)),
            MeetingEvent::Refused { reason } => out.events.push(MediaEvent::Refused(reason)),
        }
        out
    }

    /// The meeting of this floor that records (its id comes with the engine's state events).
    fn meeting_of(&self, floor: FloorId) -> Option<String> {
        self.states
            .get(&floor)
            .filter(|(_, s)| *s == cm::MeetingState::Recording)
            .map(|(id, _)| id.clone())
    }

    /// One command of the screens as the engine's commands, plus events the UI gets at once.
    pub(crate) fn command(&mut self, floor: FloorId, cmd: MediaCmd) -> Out {
        let mut out = Out::default();
        let c = match cmd {
            MediaCmd::Read | MediaCmd::RefreshSources => Cmd::MediaSources,
            MediaCmd::Set(s) => {
                // Kept at once, so a start that follows sees the new "last choice".
                let n = settings_to(&s, &self.core, &self.sources);
                self.core = n.clone();
                Cmd::MediaSet(Box::new(n))
            }
            MediaCmd::ModelGet(name) => Cmd::ModelDownload { name },
            MediaCmd::ModelCancel(_) => Cmd::ModelCancel,
            MediaCmd::ModelDelete(name) => Cmd::ModelDelete { name },
            MediaCmd::ModelUseFile(path) => Cmd::ModelUseFile { path },
            MediaCmd::Test(on) => {
                self.testing = on;
                Cmd::MediaTest { on }
            }
            MediaCmd::MeetingList => Cmd::MeetingList,
            MediaCmd::MeetingStop => Cmd::MeetingStop,
            MediaCmd::MeetingMute(on) => Cmd::MeetingMute { on },
            MediaCmd::MeetingStart {
                title,
                mode,
                source,
                notes,
                assist,
                assistant,
            } => {
                self.rec_source = source.clone().unwrap_or_default();
                // A pick made for this meeting goes with the command; the saved default stays as it
                // is. `None` lets the engine take the saved settings.
                let over = assist == Assist::Realtime
                    && crate::assist::differs_core(&self.core.assist, &assistant);
                let chosen = over.then(|| {
                    let mut a = self.core.assist.clone();
                    a.assistant = assistant.mode;
                    if let (am_core::assist::AssistantMode::Pick, Some((p, m))) =
                        (assistant.mode, assistant.pick.clone())
                    {
                        a.provider = Some(p);
                        a.model = (!m.is_empty()).then_some(m);
                    }
                    a
                });
                out.cmds.push(Cmd::MeetingStart {
                    title,
                    mode: mode_to(mode),
                    assist,
                    source: source.map(|n| source_ref(&n, &self.sources)),
                    notes,
                    assistant: chosen,
                });
                return out;
            }
            MediaCmd::MeetingOpen(id) => {
                self.open = Some((floor, id.clone()));
                self.page = Page::default();
                self.detail = None;
                Cmd::MeetingOpen { id }
            }
            MediaCmd::MeetingMore { id, .. } => Cmd::MeetingMore {
                id,
                // The screen counts lines (mutes too); the engine counts segments.
                from: self.page.segments,
            },
            MediaCmd::MeetingTranscribe { id, model } => Cmd::MeetingTranscribe { id, model },
            MediaCmd::MeetingStopStep(id) => Cmd::MeetingStopStep { id },
            MediaCmd::MeetingRepair(id) => Cmd::MeetingRepair { id },
            MediaCmd::MeetingDelete { id, all } => Cmd::MeetingDelete {
                id,
                what: if all {
                    DeleteWhat::All
                } else {
                    DeleteWhat::Recording
                },
            },
            MediaCmd::MeetingNotes(id) => Cmd::MeetingNotes { id },
            MediaCmd::MeetingCreateCard { id, index } => Cmd::MeetingCreateCard { id, index },
            MediaCmd::AssistMark { seq, state } => match self.meeting_of(floor) {
                Some(meeting) => Cmd::AssistMark {
                    meeting,
                    seq,
                    state,
                },
                None => return out,
            },
            MediaCmd::AssistClear => match self.meeting_of(floor) {
                Some(meeting) => Cmd::AssistClear { meeting },
                None => return out,
            },
            MediaCmd::AssistAsk(text) => match self.meeting_of(floor) {
                Some(meeting) => Cmd::AssistAsk { meeting, text },
                None => return out,
            },
            MediaCmd::AssistPause(on) => Cmd::AssistPause { on },
            MediaCmd::AssistRestart => Cmd::AssistRestart,
            MediaCmd::VoiceStart { target } => Cmd::VoiceStart { target },
            MediaCmd::VoiceStop => Cmd::VoiceStop,
            MediaCmd::VoiceCancel => Cmd::VoiceCancel,
        };
        out.cmds.push(c);
        out
    }
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod media_tests;
