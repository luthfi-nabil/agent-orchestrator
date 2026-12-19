//! Demo data for the Recording and speech and Meetings screens (`AM_DEMO=1`; M10-F01, M10-F02).
//! No rules here beyond what a demo needs to move: a download that advances, levels that jump, a
//! recording that counts seconds. The sample meetings come from `design/mock-meetings.js`.

use crate::media::*;
use crate::model::FloorId;

/// Poll calls (66 ms each) per demo second and per download step.
const SECOND_TICKS: u32 = 15;
const DOWNLOAD_TICKS: u32 = 6;

pub struct DemoMedia {
    pub data: MediaData,
    meetings: Vec<MeetingRow>,
    floor_name: String,
    tick: u32,
    seed: u32,
    details: crate::fake_meeting::Details,
    /// The meeting whose page is open, and the floor that asked.
    opened: Option<(FloorId, String)>,
    last_floor: FloorId,
    voice: Option<DemoVoice>,
    pub assist: crate::fake_assist::DemoAssist,
}

/// One voice input in the demo: recording, then (optionally) loading the model, then transcribing.
struct DemoVoice {
    target: String,
    ticks: u32,
    phase: VoicePhase,
}

enum VoicePhase {
    Recording,
    Loading(u32),
    Busy(u32),
}

const SAID: &str =
    "Tolong cek kenapa export PDF timeout di staging, and add a retry, three times at most.";

fn row(name: &str, mb: u32, note: &str, state: ModelState) -> ModelRow {
    ModelRow {
        name: name.into(),
        mb,
        note: note.into(),
        state,
    }
}

fn sample_models() -> Vec<ModelRow> {
    vec![
        row(
            "large-v3-turbo",
            1549,
            "Fast and exact. The default: about 60 minutes of meeting in 10 minutes or less on this PC (target).",
            ModelState::Have,
        ),
        row("large-v3-turbo-q5_0", 547, "A smaller download, a little less exact.", ModelState::None),
        row(
            "large-v3",
            2950,
            "The most exact, several times slower. For a hard recording: a meeting can be transcribed again with it.",
            ModelState::None,
        ),
        row("medium", 1460, "Older model, between small and large.", ModelState::None),
        row("small", 466, "For a PC without a usable graphics card. Least exact.", ModelState::None),
    ]
}

fn sample_sources() -> MediaSources {
    let d = |n: &str, t: &str| DisplayRef {
        name: n.into(),
        detail: t.into(),
    };
    let w = |t: &str, p: &str| WindowRef {
        title: t.into(),
        program: p.into(),
    };
    MediaSources {
        displays: vec![
            d("Display 1", "2560 × 1440 · main"),
            d("Display 2", "1920 × 1080"),
        ],
        windows: vec![
            w("Meet · Weekly sync", "chrome.exe"),
            w("Zoom Meeting", "Zoom.exe"),
            w("invoice-service · Visual Studio Code", "Code.exe"),
        ],
        mics: vec![
            "Headset Microphone (Jabra Evolve2 65)".into(),
            "Microphone Array (Realtek Audio)".into(),
        ],
        outputs: vec![
            "Headset Earphone (Jabra Evolve2 65)".into(),
            "Speakers (Realtek Audio)".into(),
            "LG ULTRAGEAR (NVIDIA High Definition Audio)".into(),
        ],
        default_mic: "Headset Microphone (Jabra Evolve2 65)".into(),
        default_output: "Headset Earphone (Jabra Evolve2 65)".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn meeting(
    id: &str,
    date: &str,
    time: &str,
    title: &str,
    seconds: u32,
    mode: RecMode,
    state: MeetingState,
    notes: NotesMark,
    cards: Option<(u8, u8)>,
    gb: f32,
    deleted: bool,
) -> MeetingRow {
    MeetingRow {
        id: id.into(),
        date: date.into(),
        time: time.into(),
        title: title.into(),
        seconds,
        mode,
        state,
        notes,
        cards,
        gb,
        deleted,
    }
}

fn sample_meetings() -> Vec<MeetingRow> {
    use MeetingState::*;
    use NotesMark as N;
    use RecMode::*;
    vec![
        meeting(
            "weekly",
            "2026-11-16",
            "10:00",
            "Weekly sync",
            3611,
            Video,
            Done,
            N::Done,
            Some((1, 3)),
            1.6,
            false,
        ),
        meeting(
            "vendor",
            "2026-11-14",
            "14:30",
            "Vendor call: payment gateway",
            2527,
            Audio,
            Done,
            N::Off,
            None,
            0.16,
            false,
        ),
        meeting(
            "sprint",
            "2026-11-13",
            "09:15",
            "Sprint planning",
            5500,
            Video,
            Failed(FailedStep::Notes),
            N::Failed,
            None,
            2.3,
            false,
        ),
        meeting(
            "design",
            "2026-11-12",
            "16:02",
            "Design review",
            1635,
            Video,
            Interrupted,
            N::None,
            None,
            0.7,
            false,
        ),
        meeting(
            "standup",
            "2026-11-11",
            "09:00",
            "Standup",
            723,
            Audio,
            Done,
            N::Done,
            Some((0, 0)),
            0.0,
            true,
        ),
    ]
}

/// `AM_DEMO_REC_HINT=nomic|nosys|video|disk|device|max` shows a hint on the red bar.
fn demo_hint() -> Option<RecHint> {
    Some(match std::env::var("AM_DEMO_REC_HINT").ok()?.as_str() {
        "nomic" => RecHint::NoMic,
        "nosys" => RecHint::NoSystem,
        "video" => RecHint::VideoStopped,
        "disk" => RecHint::Disk { free_mb: 640 },
        "device" => RecHint::Device {
            now: "Microphone Array".into(),
        },
        "max" => RecHint::Max { minutes: 10 },
        _ => return None,
    })
}

impl DemoMedia {
    pub fn seed(folder: &str) -> Self {
        let data = MediaData {
            loaded: true,
            available: true,
            settings: MediaSettings {
                last_source: Some("Display 1".into()),
                ..Default::default()
            },
            models: sample_models(),
            gpu: GpuState::InUse {
                name: "NVIDIA GeForce RTX 4060".into(),
                memory_gb: 8,
            },
            sources: sample_sources(),
            free_mb: 217_000,
            drive: "D:".into(),
            model_dir_mb: 1549,
            ..Default::default()
        };
        let mut me = Self {
            data,
            meetings: sample_meetings(),
            floor_name: folder.to_owned(),
            tick: 0,
            seed: 7,
            details: Default::default(),
            opened: None,
            last_floor: 1,
            voice: None,
            assist: Default::default(),
        };
        me.scenario(
            &std::env::var("AM_DEMO_MEDIA").unwrap_or_default(),
            &std::env::var("AM_DEMO_GPU").unwrap_or_default(),
        );
        me
    }

    /// `AM_DEMO_MEDIA=first` (nothing downloaded) or `mixed` (every model and meeting state) and
    /// `AM_DEMO_GPU=bad|none`, to look at the other states of the screens.
    pub(crate) fn scenario(&mut self, media: &str, gpu: &str) {
        match media {
            "first" => self.data.models[0].state = ModelState::None,
            "mixed" => {
                let m = &mut self.data.models;
                m[1].state = ModelState::Have;
                m[2].state = ModelState::Loading(41);
                m[3].state = ModelState::Stopped(62);
                m[4].state = ModelState::Bad;
                use MeetingState::*;
                let row = |id: &str, t: &str, s: MeetingState| {
                    meeting(
                        id,
                        "2026-11-10",
                        "11:00",
                        t,
                        900,
                        RecMode::Video,
                        s,
                        NotesMark::None,
                        None,
                        0.4,
                        false,
                    )
                };
                self.meetings.extend([
                    row("a", "Saving", Finishing),
                    row("b", "Transcribing", Transcribing),
                    row("c", "Writing notes", WritingNotes),
                    row("d", "Failed: recording", Failed(FailedStep::Record)),
                    row("e", "Failed: transcript", Failed(FailedStep::Transcribe)),
                ]);
            }
            _ => {}
        }
        self.data.gpu = match gpu {
            "bad" => GpuState::NotUsable {
                name: "NVIDIA GeForce RTX 4060".into(),
                reason:
                    "Found, but the Vulkan driver could not be loaded. Update the graphics driver."
                        .into(),
            },
            "none" => GpuState::None,
            _ => self.data.gpu.clone(),
        };
        self.data.model_dir_mb = self.model_dir_mb();
    }

    fn level(&mut self, base: u32) -> u8 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (10 + (self.seed >> 16) % 70 + base % 10) as u8
    }

    fn model_dir_mb(&self) -> u32 {
        self.data
            .models
            .iter()
            .map(|m| match m.state {
                ModelState::Have => m.mb,
                ModelState::Loading(p) | ModelState::Stopped(p) => m.mb * p as u32 / 100,
                _ => 0,
            })
            .sum()
    }

    fn models_event(&mut self) -> MediaEvent {
        self.data.model_dir_mb = self.model_dir_mb();
        MediaEvent::Models(self.data.models.clone())
    }

    fn set_state(&mut self, name: &str, state: ModelState) {
        if let Some(m) = self.data.models.iter_mut().find(|m| m.name == name) {
            m.state = state;
        }
    }

    /// Answer one command with the events the engine would send.
    pub fn handle(&mut self, floor: FloorId, cmd: &MediaCmd) -> Vec<MediaEvent> {
        self.last_floor = floor;
        if let Some(evs) = self.handle_voice(cmd) {
            return evs;
        }
        if let Some(evs) = self.assist.handle(cmd) {
            return evs;
        }
        if let Some(evs) = self.handle_meeting(floor, cmd) {
            return evs;
        }
        match cmd {
            MediaCmd::Read => vec![
                MediaEvent::Data(Box::new(self.data.clone())),
                MediaEvent::Gpu(self.data.gpu.clone()),
            ],
            MediaCmd::Set(s) => {
                self.data.settings = (**s).clone();
                vec![MediaEvent::Settings(s.clone())]
            }
            MediaCmd::ModelGet(n) => {
                let from = match self.data.model(n).map(|m| m.state.clone()) {
                    Some(ModelState::Stopped(p)) => p,
                    _ => 0,
                };
                self.set_state(n, ModelState::Loading(from));
                vec![self.models_event()]
            }
            MediaCmd::ModelCancel(n) => {
                let p = match self.data.model(n).map(|m| m.state.clone()) {
                    Some(ModelState::Loading(p)) => p,
                    _ => 0,
                };
                self.set_state(n, ModelState::Stopped(p));
                vec![self.models_event()]
            }
            MediaCmd::ModelDelete(n) => {
                self.set_state(n, ModelState::None);
                vec![self.models_event()]
            }
            MediaCmd::ModelUseFile(p) => {
                let name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.trim_start_matches("ggml-").to_owned())
                    .unwrap_or_default();
                if self.data.model(&name).is_some() {
                    self.set_state(&name, ModelState::Have);
                }
                vec![self.models_event()]
            }
            MediaCmd::Test(on) => {
                self.data.testing = *on;
                self.data.levels = (0, 0);
                vec![MediaEvent::Levels { you: 0, others: 0 }]
            }
            MediaCmd::RefreshSources => vec![MediaEvent::Sources(self.data.sources.clone())],
            MediaCmd::MeetingList => vec![MediaEvent::Meetings {
                floor,
                rows: self.meetings.clone(),
            }],
            MediaCmd::MeetingStart {
                title,
                mode,
                source,
                notes,
                assist,
                assistant,
            } => {
                self.assist.start(*assist, assistant);
                let mut out = self.start(floor, title, *mode, source.clone(), *notes);
                out.extend(self.assist.begin());
                out
            }
            MediaCmd::MeetingStop => self.stop(floor),
            MediaCmd::MeetingMute(on) => match &mut self.data.recording {
                Some(r) => {
                    r.muted = *on;
                    vec![MediaEvent::Recording(Some(r.clone()))]
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn start(
        &mut self,
        floor: FloorId,
        title: &str,
        mode: RecMode,
        source: Option<String>,
        notes: bool,
    ) -> Vec<MediaEvent> {
        if let Some(r) = &self.data.recording {
            return vec![MediaEvent::Refused(format!(
                "Another recording is running in the tab {}.",
                r.tab
            ))];
        }
        let now = chrono::Local::now();
        let title = if title.trim().is_empty() {
            "meeting".to_owned()
        } else {
            title.trim().to_owned()
        };
        let id = format!("m{}", self.meetings.len() + 1);
        self.meetings.insert(
            0,
            MeetingRow {
                id,
                date: now.format("%Y-%m-%d").to_string(),
                time: now.format("%H:%M").to_string(),
                title: title.clone(),
                seconds: 0,
                mode,
                state: MeetingState::Recording,
                notes: if notes {
                    NotesMark::None
                } else {
                    NotesMark::Off
                },
                cards: None,
                gb: 0.0,
                deleted: false,
            },
        );
        let rec = RecInfo {
            floor: Some(floor),
            mode,
            source: source.unwrap_or_default(),
            hint: demo_hint(),
            ..RecInfo::new(&self.floor_name, &title, 0)
        };
        self.data.recording = Some(rec.clone());
        vec![
            MediaEvent::Meetings {
                floor,
                rows: self.meetings.clone(),
            },
            MediaEvent::Recording(Some(rec)),
        ]
    }

    /// A tab closed while its recording ran: the red bar goes (M10-R4).
    pub fn floor_closed(&mut self, floor: FloorId) -> Vec<MediaEvent> {
        if self.data.recording.as_ref().and_then(|r| r.floor) == Some(floor) {
            self.data.recording = None;
            self.assist.stop();
            return vec![MediaEvent::Recording(None)];
        }
        Vec::new()
    }

    fn stop(&mut self, floor: FloorId) -> Vec<MediaEvent> {
        let Some(r) = self.data.recording.take() else {
            return Vec::new();
        };
        self.assist.stop();
        if let Some(m) = self.meetings.first_mut() {
            m.seconds = r.seconds;
            m.state = MeetingState::Done;
        }
        vec![
            MediaEvent::Recording(None),
            MediaEvent::Meetings {
                floor,
                rows: self.meetings.clone(),
            },
        ]
    }

    /// Called every 66 ms: advance downloads, levels and the recording clock.
    pub fn poll(&mut self) -> Vec<MediaEvent> {
        self.tick += 1;
        let mut out = Vec::new();
        if self.tick % DOWNLOAD_TICKS == 0 {
            let mut changed = false;
            for m in &mut self.data.models {
                if let ModelState::Loading(p) = m.state {
                    changed = true;
                    m.state = if p + 3 >= 100 {
                        ModelState::Have
                    } else {
                        ModelState::Loading(p + 3)
                    };
                }
            }
            if changed {
                out.push(self.models_event());
            }
        }
        let live = self.data.testing || self.data.recording.is_some();
        if live && self.tick % 4 == 0 {
            let (you, others) = (self.level(self.tick), self.level(self.tick / 2));
            let you = if self.data.recording.as_ref().is_some_and(|r| r.muted) {
                0
            } else {
                you
            };
            self.data.levels = (you, others);
            out.push(MediaEvent::Levels { you, others });
        }
        out.extend(self.voice_poll());
        if self.tick % SECOND_TICKS == 0 {
            out.extend(self.step_second());
            if self.data.recording.is_some() {
                out.extend(self.assist.second());
            }
            if let Some(r) = &mut self.data.recording {
                r.seconds += 1;
                let rec = r.clone();
                if let Some(m) = self.meetings.first_mut() {
                    m.seconds = rec.seconds;
                }
                out.push(MediaEvent::Recording(Some(rec)));
            }
        }
        out
    }
}

// ------------------------------------------------------------------------------ voice input

impl DemoMedia {
    fn handle_voice(&mut self, cmd: &MediaCmd) -> Option<Vec<MediaEvent>> {
        use crate::voice::VoiceEvent;
        Some(match cmd {
            MediaCmd::VoiceStart { target } => {
                if self.data.recording.is_some() {
                    return Some(vec![MediaEvent::Voice(VoiceEvent::Failed {
                        reason: "a meeting is recording: the microphone is in use".into(),
                    })]);
                }
                self.voice = Some(DemoVoice {
                    target: target.clone(),
                    ticks: 0,
                    phase: VoicePhase::Recording,
                });
                Vec::new()
            }
            MediaCmd::VoiceCancel => {
                self.voice = None;
                Vec::new()
            }
            MediaCmd::VoiceStop => {
                let loading = std::env::var("AM_DEMO_VOICE").is_ok_and(|v| v == "loading");
                let Some(v) = &mut self.voice else {
                    return Some(Vec::new());
                };
                if matches!(v.phase, VoicePhase::Recording) {
                    v.phase = if loading {
                        VoicePhase::Loading(0)
                    } else {
                        VoicePhase::Busy(0)
                    };
                }
                if loading {
                    vec![MediaEvent::Voice(VoiceEvent::Loading)]
                } else {
                    Vec::new()
                }
            }
            _ => return None,
        })
    }

    fn voice_poll(&mut self) -> Vec<MediaEvent> {
        use crate::voice::VoiceEvent;
        let Some(mut v) = self.voice.take() else {
            return Vec::new();
        };
        v.ticks += 1;
        let seconds = v.ticks / SECOND_TICKS;
        let mut out = Vec::new();
        match &mut v.phase {
            VoicePhase::Recording => {
                if v.ticks % 4 == 0 {
                    let level = self.level(v.ticks);
                    out.push(MediaEvent::Voice(VoiceEvent::Recording { level, seconds }));
                }
            }
            VoicePhase::Loading(n) => {
                *n += 1;
                if *n >= 30 {
                    v.phase = VoicePhase::Busy(0);
                }
            }
            VoicePhase::Busy(n) => {
                *n += 1;
                if *n >= 20 {
                    let ev = match std::env::var("AM_DEMO_VOICE").unwrap_or_default().as_str() {
                        "nothing" => VoiceEvent::Nothing { seconds },
                        "failed" => VoiceEvent::Failed {
                            reason: "the microphone \"Headset Microphone (Jabra Evolve2 65)\" could not be opened.".into(),
                        },
                        _ => VoiceEvent::Text {
                            target: v.target.clone(),
                            text: SAID.into(),
                            audio: std::env::temp_dir().join("voice-demo.wav"),
                            size: 220_000,
                            seconds,
                            langs: "Indonesian, English".into(),
                        },
                    };
                    out.push(MediaEvent::Voice(ev));
                    return out;
                }
            }
        }
        self.voice = Some(v);
        out
    }
}

// ------------------------------------------------------------------------------ one meeting

impl DemoMedia {
    fn row_mut(&mut self, id: &str) -> Option<&mut MeetingRow> {
        self.meetings.iter_mut().find(|m| m.id == id)
    }

    /// The list and the open meeting's page, after a change.
    fn changed(&mut self, floor: FloorId) -> Vec<MediaEvent> {
        let mut out = vec![MediaEvent::Meetings {
            floor,
            rows: self.meetings.clone(),
        }];
        out.extend(self.detail_event());
        out
    }

    fn detail_event(&mut self) -> Option<MediaEvent> {
        let (_, id) = self.opened.clone()?;
        let row = self.meetings.iter().find(|m| m.id == id)?.clone();
        let wait = match row.state {
            MeetingState::Transcribing if !self.data.model_ready() => {
                let pct = match self
                    .data
                    .model(&self.data.settings.model)
                    .map(|m| m.state.clone())
                {
                    Some(ModelState::Loading(p) | ModelState::Stopped(p)) => p,
                    _ => 0,
                };
                Some(Wait::Model {
                    pct,
                    text: format!(
                        "downloading {} · {pct} % of the model",
                        self.data.settings.model
                    ),
                })
            }
            MeetingState::WritingNotes if std::env::var_os("AM_DEMO_NOTES_PAUSED").is_some() => {
                Some(Wait::Paused)
            }
            _ => None,
        };
        let detail = self.details.detail(
            &row,
            std::path::Path::new("D:\\demo"),
            &self.data.settings.model,
            wait,
        );
        Some(MediaEvent::Detail(Box::new(detail)))
    }

    /// Commands of the meeting page; `None` for the rest.
    fn handle_meeting(&mut self, floor: FloorId, cmd: &MediaCmd) -> Option<Vec<MediaEvent>> {
        Some(match cmd {
            MediaCmd::MeetingOpen(id) => {
                self.opened = Some((floor, id.clone()));
                self.detail_event().into_iter().collect()
            }
            MediaCmd::MeetingMore { id, from } => {
                let row = self.meetings.iter().find(|m| &m.id == id)?.clone();
                self.details.more(&row, *from);
                self.detail_event().into_iter().collect()
            }
            MediaCmd::MeetingTranscribe { id, model } => {
                if let Some(m) = model {
                    self.data.settings.model = m.clone();
                }
                self.begin(id, MeetingState::Transcribing);
                self.changed(floor)
            }
            MediaCmd::MeetingRepair(id) => {
                self.begin(id, MeetingState::Transcribing);
                self.changed(floor)
            }
            MediaCmd::MeetingNotes(id) => {
                if let Some(r) = self.row_mut(id) {
                    r.notes = NotesMark::None;
                }
                self.begin(id, MeetingState::WritingNotes);
                self.changed(floor)
            }
            MediaCmd::MeetingStopStep(id) => {
                let row = self.meetings.iter().find(|m| &m.id == id)?.clone();
                let next = if row.state == MeetingState::WritingNotes {
                    MeetingState::Failed(FailedStep::Notes)
                } else {
                    MeetingState::Failed(FailedStep::Transcribe)
                };
                if let Some(r) = self.row_mut(id) {
                    r.state = next;
                }
                self.changed(floor)
            }
            MediaCmd::MeetingCreateCard { id, index } => {
                let row = self.meetings.iter().find(|m| &m.id == id)?.clone();
                let n = self
                    .meetings
                    .iter()
                    .filter_map(|m| m.cards)
                    .map(|c| c.0 as usize)
                    .sum::<usize>();
                let e = self.details.extra(&row);
                if let Some(p) = e.proposals.iter_mut().find(|p| p.index == *index) {
                    if p.card.is_none() {
                        p.card = Some(format!("INV-{}", 30 + n));
                    }
                }
                let (made, all) = (
                    e.proposals.iter().filter(|p| p.card.is_some()).count(),
                    e.proposals.len(),
                );
                if let Some(r) = self.row_mut(id) {
                    r.cards = Some((made as u8, all as u8));
                }
                self.changed(floor)
            }
            MediaCmd::MeetingDelete { id, all } => {
                if *all {
                    self.meetings.retain(|m| &m.id != id);
                    self.details.remove(id);
                    self.opened = None;
                } else if let Some(r) = self.row_mut(id) {
                    r.deleted = true;
                    r.gb = 0.0;
                }
                self.changed(floor)
            }
            _ => return None,
        })
    }

    fn begin(&mut self, id: &str, state: MeetingState) {
        let row = self.meetings.iter().find(|m| m.id == id).cloned();
        if let Some(row) = row {
            self.details.extra(&row).step_s = 0;
        }
        if let Some(r) = self.row_mut(id) {
            r.state = state;
        }
    }

    /// Once a second: move a running step on (transcribing about 12 s, notes about 4 s).
    fn step_second(&mut self) -> Vec<MediaEvent> {
        let floor = self.last_floor;
        let running: Vec<MeetingRow> = self
            .meetings
            .iter()
            .filter(|m| {
                matches!(
                    m.state,
                    MeetingState::Transcribing | MeetingState::WritingNotes
                )
            })
            .cloned()
            .collect();
        if running.is_empty() {
            return Vec::new();
        }
        for r in running {
            // The transcript waits for the speech model; notes wait for a paused floor.
            let waits = match r.state {
                MeetingState::Transcribing => !self.data.model_ready(),
                _ => std::env::var_os("AM_DEMO_NOTES_PAUSED").is_some(),
            };
            if waits {
                continue;
            }
            let s = {
                let e = self.details.extra(&r);
                e.step_s += 1;
                e.step_s
            };
            match r.state {
                MeetingState::Transcribing if s >= 12 => {
                    let notes_off = r.notes == NotesMark::Off;
                    self.begin(
                        &r.id,
                        if notes_off {
                            MeetingState::Done
                        } else {
                            MeetingState::WritingNotes
                        },
                    );
                }
                MeetingState::WritingNotes if s >= 4 => {
                    let all = {
                        let e = self.details.extra(&r);
                        e.proposals = crate::fake_meeting::sample_proposals(0);
                        e.proposals.len()
                    };
                    if let Some(m) = self.row_mut(&r.id) {
                        m.state = MeetingState::Done;
                        m.notes = NotesMark::Done;
                        m.cards = Some((0, all as u8));
                    }
                }
                _ => {}
            }
        }
        self.changed(floor)
    }
}
