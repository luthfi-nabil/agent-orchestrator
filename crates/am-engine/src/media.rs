//! The app wide media service (milestone 10, plan-m10.md 2.12, 2.14; task M10-B06): the one recording
//! slot of the whole app, the settings file, the speech worker, the model store and the level test.
//!
//! There is one microphone and one graphics card per PC, so there is one [`MediaService`], shared by
//! every floor through a [`MediaHandle`] in `EngineConfig::media`. Floors keep their own meetings in
//! `meeting.rs`; they ask this service for the recording slot ([`MediaService::claim`]), for the
//! speech worker and for the settings. Everything here runs on the engine thread or on a helper
//! thread of its own; nothing blocks `Floor::handle` or `Floor::tick`.
//!
//! News for the UI goes into an outbox ([`MediaService::take_events`]) that the engine loop sends
//! with an empty floor id. Log lines go into [`MediaService::take_logs`] and the loop writes them to
//! the floor that asked.

use crate::api::{
    DeviceView, DisplayView, EngineEvent, FloorEvent, MediaEvent, MediaSourcesView, ModelRowView,
    ModelStateView, VoiceEvent, WindowView,
};
use crate::floor::{EventSink, Floor};
use am_core::eventlog::EventKind;
use am_core::media::{self as core_media, MediaSettings, ModelFile, SpeechLanguage};
use am_media::chunker::{EnergyVad, VoiceDetector};
use am_media::speech::{
    Backend, LanguagePolicy, LoadInfo, LoadRequest, Segment as SpeechSegment, Speech, SpeechConfig,
    SpeechEvent,
};
use am_media::{model, AudioConfig, AudioRecorder, MediaError, Source};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Makes the speech backend on the speech thread (Whisper in the app, a fake one in tests).
pub type BackendFactory = Arc<dyn Fn() -> Box<dyn Backend> + Send + Sync>;
/// Makes a voice detector; the argument is the voice model file when it is on disk.
pub type VadFactory = Arc<dyn Fn(Option<&Path>) -> Box<dyn VoiceDetector> + Send + Sync>;
/// A voice detector to be built on the thread that uses it.
pub type VadMaker = Box<dyn FnOnce() -> Box<dyn VoiceDetector> + Send>;
/// Free bytes on the drive of a path (tests pass a number).
pub type FreeBytes = Arc<dyn Fn(&Path) -> u64 + Send + Sync>;

/// Everything a test may replace. `Default` is production.
#[derive(Clone)]
pub struct MediaConfig {
    /// `media.json` (`None`: `%APPDATA%\AgentMonitor\media.json`; settings are kept in memory only when
    /// that cannot be found).
    pub settings_path: Option<PathBuf>,
    /// Speech model folder (`None`: `%LOCALAPPDATA%\AgentMonitor\models`).
    pub models_dir: Option<PathBuf>,
    pub backend: Option<BackendFactory>,
    pub vad: Option<VadFactory>,
    /// A WAV file or silence in place of the microphone (tests, and the milestone 11 test rig).
    pub mic: Option<Source>,
    /// The same for the system audio.
    pub loopback: Option<Source>,
    pub free_bytes: Option<FreeBytes>,
    /// Free space and longest-recording check while recording (30 s in the plan).
    pub check_every: Duration,
    /// The speech model is unloaded this long after its last job (10 minutes).
    pub idle_unload: Duration,
    /// Make the device and window lists from the real devices (false in tests).
    pub real_lists: bool,
    /// A notes temp that has not reported `done` after this long is torn down (20 minutes).
    pub notes_limit: Duration,
}

impl Default for MediaConfig {
    fn default() -> Self {
        MediaConfig {
            settings_path: core_media::settings_path(),
            models_dir: core_media::models_dir(),
            backend: None,
            vad: None,
            mic: None,
            loopback: None,
            free_bytes: None,
            check_every: Duration::from_secs(30),
            idle_unload: Duration::from_secs(600),
            real_lists: true,
            notes_limit: Duration::from_secs(20 * 60),
        }
    }
}

/// The handle every floor holds. Lock it for as short a time as a method call.
#[derive(Clone)]
pub struct MediaHandle(Arc<Mutex<MediaService>>);

impl MediaHandle {
    pub fn new(cfg: MediaConfig) -> Self {
        MediaHandle(Arc::new(Mutex::new(MediaService::new(cfg))))
    }
    /// One engine turn: the service works, its news goes out with an empty floor id and its log lines
    /// go to the floor that asked (the first floor when that one is gone).
    pub(crate) fn pump(&self, floors: &mut [(String, Floor)], sink: &EventSink) {
        let (events, logs, voice) = {
            let mut g = self.lock();
            g.tick();
            (g.take_events(), g.take_logs(), g.take_voice_events())
        };
        for (floor, e) in voice {
            sink(FloorEvent {
                floor,
                event: EngineEvent::Voice(e),
            });
        }
        for e in events {
            sink(FloorEvent {
                floor: String::new(),
                event: EngineEvent::Media(e),
            });
        }
        for (floor, kind, data) in logs {
            let at = floor
                .as_ref()
                .and_then(|id| floors.iter().position(|(f, _)| f == id))
                .or(if floors.is_empty() { None } else { Some(0) });
            if let Some(i) = at {
                floors[i].1.log(kind, None, data);
            }
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, MediaService> {
        // a panic while the lock was held cannot leave the service half changed in a way that matters
        // more than the panic itself: take the data
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// What the recording slot is used for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Recording,
    Finishing,
    Transcribing,
}

/// Who holds the recording slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub floor: String,
    /// The tab's name (the folder name): the refusal names it (F18.1e).
    pub tab: String,
    pub id: String,
    pub title: String,
    pub phase: Phase,
}

/// What a final pass needs from the service.
pub struct PassTicket {
    pub id: u64,
    pub speech: Arc<Speech>,
    /// Results of this pass's jobs, in the order the worker finished them.
    pub events: Receiver<SpeechEvent>,
    /// Builds the voice detector. It loads a file, so it runs on the thread that cuts the sound,
    /// never under the service's lock.
    pub vad: VadMaker,
    pub model: String,
}

struct DownloadRun {
    name: String,
    floor: String,
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<(u64, u64)>>,
    done: Receiver<Result<PathBuf, MediaError>>,
    last_emit: Instant,
}

/// Wraps a boxed backend so [`Speech::spawn`] can take it.
struct DynBackend(Box<dyn Backend>);

impl Backend for DynBackend {
    fn load(&mut self, req: &LoadRequest) -> am_media::Result<LoadInfo> {
        self.0.load(req)
    }
    fn lang_probs(&mut self, audio: &[f32]) -> am_media::Result<Vec<(String, f32)>> {
        self.0.lang_probs(audio)
    }
    fn transcribe(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        prompt: &str,
    ) -> am_media::Result<Vec<SpeechSegment>> {
        self.0.transcribe(audio, language, prompt)
    }
    fn unload(&mut self) {
        self.0.unload()
    }
}

/// The backend of a build without a speech engine: every load says so. Only built without the
/// `whisper` feature (with it, `default_backend` makes the real one and this is never used).
#[cfg(not(feature = "whisper"))]
struct NoEngine;

#[cfg(not(feature = "whisper"))]
impl Backend for NoEngine {
    fn load(&mut self, _req: &LoadRequest) -> am_media::Result<LoadInfo> {
        Err(MediaError::Speech(
            "this build has no speech engine (built without the `whisper` feature)".into(),
        ))
    }
    fn lang_probs(&mut self, _audio: &[f32]) -> am_media::Result<Vec<(String, f32)>> {
        Err(MediaError::NotSupported)
    }
    fn transcribe(
        &mut self,
        _audio: &[f32],
        _language: Option<&str>,
        _prompt: &str,
    ) -> am_media::Result<Vec<SpeechSegment>> {
        Err(MediaError::NotSupported)
    }
    fn unload(&mut self) {}
}

fn default_backend() -> Box<dyn Backend> {
    #[cfg(feature = "whisper")]
    {
        Box::new(am_media::whisper_backend::WhisperBackend::new())
    }
    #[cfg(not(feature = "whisper"))]
    {
        Box::new(NoEngine)
    }
}

fn default_vad(model: Option<&Path>) -> Box<dyn VoiceDetector> {
    #[cfg(feature = "whisper")]
    if let Some(p) = model {
        if let Ok(v) = am_media::whisper_backend::SileroVad::new(p) {
            return Box::new(v);
        }
    }
    let _ = model;
    Box::new(EnergyVad::default())
}

/// The language setting as the speech worker takes it.
pub fn policy(l: SpeechLanguage) -> LanguagePolicy {
    match l {
        SpeechLanguage::AutoIdEn => LanguagePolicy::AutoIdEn,
        SpeechLanguage::Indonesian => LanguagePolicy::Indonesian,
        SpeechLanguage::English => LanguagePolicy::English,
        SpeechLanguage::AutoAny => LanguagePolicy::Auto,
    }
}

#[path = "voice.rs"]
mod voice;

pub struct MediaService {
    cfg: MediaConfig,
    settings: MediaSettings,
    speech: Option<Arc<Speech>>,
    /// What the speech worker was last configured with, to configure only on a change.
    speech_key: Option<(Option<PathBuf>, bool)>,
    claim: Option<Claim>,
    download: Option<DownloadRun>,
    passes: HashMap<u64, Sender<SpeechEvent>>,
    next_pass: u64,
    gpu: Option<LoadInfo>,
    test: Option<AudioRecorder>,
    last_test_levels: Instant,
    outbox: Vec<MediaEvent>,
    logs: Vec<(Option<String>, EventKind, Value)>,
    /// Voice input (M10-B09, `voice.rs`): the recording, the stopped ones with the worker, the news.
    voice: Option<voice::VoiceRun>,
    voice_jobs: Vec<voice::VoiceJob>,
    voice_out: Vec<(String, VoiceEvent)>,
    /// Stopped voice inputs being finished off the engine thread (recorder stop, WAV read, cut).
    voice_prep: Vec<voice::VoicePrep>,
    /// Source lists being enumerated off the engine thread (M10-6).
    sources_jobs: Vec<Receiver<MediaSourcesView>>,
}

impl MediaService {
    pub fn new(cfg: MediaConfig) -> Self {
        let settings = match &cfg.settings_path {
            Some(p) => MediaSettings::load(p),
            None => MediaSettings::default(),
        };
        MediaService {
            cfg,
            settings,
            speech: None,
            speech_key: None,
            claim: None,
            download: None,
            passes: HashMap::new(),
            next_pass: 1,
            gpu: None,
            test: None,
            last_test_levels: Instant::now(),
            outbox: vec![],
            logs: vec![],
            voice: None,
            voice_jobs: vec![],
            voice_out: vec![],
            voice_prep: vec![],
            sources_jobs: vec![],
        }
    }

    pub fn settings(&self) -> &MediaSettings {
        &self.settings
    }

    pub fn config(&self) -> &MediaConfig {
        &self.cfg
    }

    // ---- the recording slot ------------------------------------------------------------------

    /// Takes the one recording slot of the app. The error is the refusal text for the user and names
    /// the tab that holds it (F18.1e).
    pub fn claim(&mut self, c: Claim) -> Result<(), String> {
        if self.test.is_some() {
            // the settings level test ends when a meeting starts
            self.test_off();
        }
        if let Some(h) = &self.claim {
            return Err(match h.phase {
                Phase::Recording => format!(
                    "a meeting is already recording in the tab \"{}\" (\"{}\")",
                    h.tab, h.title
                ),
                Phase::Finishing | Phase::Transcribing => format!(
                    "the tab \"{}\" is still saving or transcribing \"{}\"; wait until it is done",
                    h.tab, h.title
                ),
            });
        }
        self.claim = Some(c);
        Ok(())
    }

    pub fn set_phase(&mut self, floor: &str, id: &str, phase: Phase) {
        if let Some(c) = self
            .claim
            .as_mut()
            .filter(|c| c.floor == floor && c.id == id)
        {
            c.phase = phase;
        }
    }

    pub fn release(&mut self, floor: &str, id: &str) {
        if self
            .claim
            .as_ref()
            .is_some_and(|c| c.floor == floor && c.id == id)
        {
            self.claim = None;
        }
    }

    pub fn claimed(&self) -> Option<&Claim> {
        self.claim.as_ref()
    }

    // ---- settings ----------------------------------------------------------------------------

    /// New settings from the user: kept, saved, applied to the speech worker.
    pub fn set_settings(&mut self, mut s: MediaSettings) {
        s.sanitize();
        // the list of user model files is owned by `use_file` and `delete_model`
        s.model_files = self.settings.model_files.clone();
        self.settings = s;
        self.save_settings();
        self.sync_speech();
        self.outbox
            .push(MediaEvent::Settings(Box::new(self.settings.clone())));
    }

    /// The notice of the first recording was shown (F18.9b): remembered for good.
    pub fn mark_notice_shown(&mut self) {
        if !self.settings.notice_shown {
            self.settings.notice_shown = true;
            self.save_settings();
            self.outbox
                .push(MediaEvent::Settings(Box::new(self.settings.clone())));
        }
    }

    /// The source of the last recording is remembered first in the start dialog (F18.2c).
    pub fn remember_source(&mut self, src: Option<core_media::SourceRef>) {
        if src.is_some() && self.settings.last_source != src {
            self.settings.last_source = src;
            self.save_settings();
            self.outbox
                .push(MediaEvent::Settings(Box::new(self.settings.clone())));
        }
    }

    fn save_settings(&mut self) {
        if let Some(p) = &self.cfg.settings_path {
            if let Err(e) = self.settings.save(p) {
                self.outbox.push(MediaEvent::Refused {
                    reason: format!("cannot save the recording settings: {e}"),
                });
            }
        }
    }

    // ---- devices -----------------------------------------------------------------------------

    pub fn mic_source(&self) -> Source {
        self.cfg
            .mic
            .clone()
            .unwrap_or_else(|| Source::Device(self.settings.microphone.clone()))
    }

    pub fn loopback_source(&self) -> Source {
        self.cfg
            .loopback
            .clone()
            .unwrap_or_else(|| Source::Device(self.settings.output_device.clone()))
    }

    pub fn free_bytes(&self, path: &Path) -> u64 {
        match &self.cfg.free_bytes {
            Some(f) => f(path),
            None => free_bytes_of(path),
        }
    }

    /// The lists of the start dialog and the settings, and the room on the drive of `project`.
    /// Blocks while the devices are listed: the engine uses [`MediaService::refresh`], which does
    /// this on a helper thread.
    pub fn sources(&self, project: &Path) -> MediaSourcesView {
        self.sources_job(project).run()
    }

    fn sources_job(&self, project: &Path) -> SourcesJob {
        SourcesJob {
            real_lists: self.cfg.real_lists,
            free: self.cfg.free_bytes.clone(),
            models_dir: self.cfg.models_dir.clone(),
            project: project.to_path_buf(),
        }
    }

    /// Tell the UI everything the settings screen shows: sources, settings, models, graphics card.
    pub fn refresh(&mut self, project: &Path) {
        let job = self.sources_job(project);
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new()
            .name("am-sources".into())
            .spawn(move || {
                let _ = tx.send(job.run());
            });
        match spawned {
            Ok(_) => self.sources_jobs.push(rx),
            Err(_) => {
                let s = self.sources(project);
                self.outbox.push(MediaEvent::Sources(s));
            }
        }
        self.outbox
            .push(MediaEvent::Settings(Box::new(self.settings.clone())));
        self.outbox.push(MediaEvent::Models(self.model_rows()));
        let g = self.gpu_event();
        self.outbox.push(g);
    }

    fn gpu_event(&self) -> MediaEvent {
        if let Some(i) = &self.gpu {
            let reason = (!i.gpu).then(|| {
                if self.settings.use_gpu {
                    "no graphics card could be used; the model runs on the processor".to_owned()
                } else {
                    "switched off in the settings; the model runs on the processor".to_owned()
                }
            });
            return MediaEvent::Gpu {
                name: i.device.clone(),
                in_use: i.gpu,
                memory_bytes: i.memory_bytes,
                reason,
            };
        }
        #[cfg(feature = "vulkan")]
        let found = am_media::whisper_backend::gpu_devices_with_memory()
            .into_iter()
            .next();
        #[cfg(not(feature = "vulkan"))]
        let found: Option<(String, u64)> = None;
        let (name, memory_bytes) = found.clone().unwrap_or_default();
        MediaEvent::Gpu {
            name,
            in_use: false,
            memory_bytes,
            reason: Some(match (found.is_some(), self.settings.use_gpu) {
                (_, false) => "switched off in the settings".to_owned(),
                (true, true) => "found; used when the model is loaded".to_owned(),
                (false, true) => "no graphics card found (or built without Vulkan)".to_owned(),
            }),
        }
    }

    // ---- models ------------------------------------------------------------------------------

    pub fn models_dir(&self) -> Option<PathBuf> {
        self.cfg.models_dir.clone()
    }

    /// The file of a speech model: a file the user pointed at, or the downloaded one when whole.
    pub fn model_path(&self, name: &str) -> Option<PathBuf> {
        if let Some(f) = self.settings.model_files.iter().find(|f| f.name == name) {
            let p = PathBuf::from(&f.path);
            return p.is_file().then_some(p);
        }
        model::path_if_ready(self.cfg.models_dir.as_deref()?, name)
    }

    fn vad_path(&self) -> Option<PathBuf> {
        let d = self.cfg.models_dir.as_deref()?;
        (model::status(d, &model::VAD_MODEL) == model::Status::Ready)
            .then(|| model::VAD_MODEL.path_in(d))
    }

    /// Percent of a running download of `name`, when one runs.
    pub fn downloading(&self, name: &str) -> Option<u8> {
        let d = self.download.as_ref().filter(|d| d.name == name)?;
        let (done, total) = *d.progress.lock().ok()?;
        Some(percent(done, total))
    }

    pub fn model_rows(&self) -> Vec<ModelRowView> {
        let dir = self.cfg.models_dir.clone();
        let mut rows: Vec<ModelRowView> = model::MODELS
            .iter()
            .map(|spec| {
                let state = if let Some(p) = self.downloading(spec.name) {
                    ModelStateView::Downloading { percent: p }
                } else {
                    match dir.as_deref().map(|d| model::status(d, spec)) {
                        Some(model::Status::Ready) => ModelStateView::Ready,
                        Some(model::Status::Partial { bytes }) => ModelStateView::Partial {
                            percent: percent(bytes, spec.bytes),
                        },
                        Some(model::Status::WrongSize { bytes }) => ModelStateView::Bad {
                            reason: format!("the file has {bytes} bytes, expected {}", spec.bytes),
                        },
                        _ => ModelStateView::Missing,
                    }
                };
                ModelRowView {
                    name: spec.name.to_owned(),
                    bytes: spec.bytes,
                    note: spec.note.to_owned(),
                    state,
                    user_file: false,
                }
            })
            .collect();
        for f in &self.settings.model_files {
            let len = std::fs::metadata(&f.path).map(|m| m.len()).ok();
            rows.push(ModelRowView {
                name: f.name.clone(),
                bytes: len.unwrap_or(0),
                note: "a file you chose".into(),
                state: if len.is_some() {
                    ModelStateView::Ready
                } else {
                    ModelStateView::Missing
                },
                user_file: true,
            });
        }
        rows
    }

    /// Starts downloading a model (and the voice model) on a helper thread; `floor` gets the log line.
    pub fn model_download(&mut self, floor: &str, name: &str) {
        let Some(spec) = model::ModelSpec::find(name).copied() else {
            self.refuse(format!("\"{name}\" is not a model this app offers"));
            return;
        };
        let Some(dir) = self.cfg.models_dir.clone() else {
            self.refuse("the model folder could not be found on this PC".into());
            return;
        };
        if self.download.is_some() {
            self.refuse("a model is downloading already; cancel it first".into());
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new((0u64, spec.bytes)));
        let (tx, rx) = channel();
        let (c2, p2) = (cancel.clone(), progress.clone());
        let spawned = std::thread::Builder::new()
            .name("am-model-download".into())
            .spawn(move || {
                let mut cb = |p: &am_media::download::Progress| {
                    if let Ok(mut g) = p2.lock() {
                        *g = (p.done, p.total);
                    }
                };
                let r = model::download(&dir, &spec, true, &mut cb, &c2);
                // the receiver is gone only when the app is closing
                let _ = tx.send(r);
            });
        if let Err(e) = spawned {
            self.refuse(format!("cannot start the download: {e}"));
            return;
        }
        self.download = Some(DownloadRun {
            name: name.to_owned(),
            floor: floor.to_owned(),
            cancel,
            progress,
            done: rx,
            last_emit: Instant::now() - Duration::from_secs(1),
        });
        self.logs.push((
            Some(floor.to_owned()),
            EventKind::ModelDownload,
            json!({ "model": name, "state": "started", "bytes": spec.bytes }),
        ));
        self.outbox.push(MediaEvent::Model {
            name: name.to_owned(),
            state: ModelStateView::Downloading { percent: 0 },
        });
    }

    pub fn model_cancel(&mut self) {
        if let Some(d) = &self.download {
            d.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn model_delete(&mut self, floor: &str, name: &str) {
        if self
            .claim
            .as_ref()
            .is_some_and(|c| c.phase == Phase::Transcribing)
        {
            self.refuse("a transcription is running; delete the model after it ends".into());
            return;
        }
        if self.download.as_ref().is_some_and(|d| d.name == name) {
            self.refuse("this model is downloading; cancel the download first".into());
            return;
        }
        if let Some(i) = self
            .settings
            .model_files
            .iter()
            .position(|f| f.name == name)
        {
            // a file the user chose is forgotten, never deleted
            self.settings.model_files.remove(i);
            self.save_settings();
        } else if let (Some(spec), Some(dir)) =
            (model::ModelSpec::find(name), self.cfg.models_dir.clone())
        {
            if let Err(e) = model::delete(&dir, spec) {
                self.refuse(format!("cannot delete {name}: {e}"));
                return;
            }
        } else {
            self.refuse(format!("\"{name}\" is not a model this app knows"));
            return;
        }
        self.logs.push((
            Some(floor.to_owned()),
            EventKind::ModelDownload,
            json!({ "model": name, "state": "deleted" }),
        ));
        self.sync_speech();
        self.outbox.push(MediaEvent::Models(self.model_rows()));
        self.outbox
            .push(MediaEvent::Settings(Box::new(self.settings.clone())));
    }

    /// "Use a file I already have" (F18.4a, PCs with no internet).
    pub fn model_use_file(&mut self, floor: &str, path: &Path) {
        match model::check_user_file(path) {
            Ok(bytes) => {
                let name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "my-model".into());
                self.settings.model_files.retain(|f| f.name != name);
                self.settings.model_files.push(ModelFile {
                    name: name.clone(),
                    path: path.to_string_lossy().into_owned(),
                });
                self.settings.speech_model = name.clone();
                self.save_settings();
                self.sync_speech();
                self.logs.push((
                    Some(floor.to_owned()),
                    EventKind::ModelDownload,
                    json!({ "model": name, "state": "file", "bytes": bytes }),
                ));
                self.outbox.push(MediaEvent::Models(self.model_rows()));
                self.outbox
                    .push(MediaEvent::Settings(Box::new(self.settings.clone())));
            }
            Err(e) => self.refuse(e.to_string()),
        }
    }

    // ---- the level test of the settings screen -----------------------------------------------

    pub fn test_set(&mut self, on: bool) {
        if !on {
            self.test_off();
            return;
        }
        if self.test.is_some() {
            return;
        }
        if self.claim.is_some() {
            self.refuse("a meeting is recording or being saved; the level test waits".into());
            return;
        }
        let cfg = AudioConfig {
            wav_path: None,
            mic: self.mic_source(),
            loopback: self.loopback_source(),
            ..Default::default()
        };
        match AudioRecorder::start(cfg) {
            Ok(r) => self.test = Some(r),
            Err(e) => self.refuse(format!("cannot open the devices: {e}")),
        }
    }

    fn test_off(&mut self) {
        if let Some(r) = self.test.take() {
            // nothing is written by the test; the threads are joined off the engine thread
            std::thread::spawn(move || {
                let _ = r.stop();
            });
            self.outbox.push(MediaEvent::Levels { you: 0, others: 0 });
        }
    }

    // ---- speech ------------------------------------------------------------------------------

    fn speech_config(&self, model: Option<PathBuf>) -> SpeechConfig {
        SpeechConfig {
            model,
            vad: self.vad_path(),
            use_gpu: self.settings.use_gpu,
            idle_unload: self.cfg.idle_unload,
            ..Default::default()
        }
    }

    /// The speech worker is made on first use. `model` is the file of the model for this job.
    fn speech_for(&mut self, model: Option<PathBuf>) -> Arc<Speech> {
        if self.speech.is_none() {
            let make = self.cfg.backend.clone();
            let sp = Speech::spawn(
                move || {
                    DynBackend(match make {
                        Some(f) => f(),
                        None => default_backend(),
                    })
                },
                self.speech_config(model.clone()),
            );
            self.speech = Some(Arc::new(sp));
            self.speech_key = Some((model.clone(), self.settings.use_gpu));
        }
        let key = (model.clone(), self.settings.use_gpu);
        let sp = self.speech.clone().expect("speech worker");
        if self.speech_key.as_ref() != Some(&key) {
            sp.configure(self.speech_config(model));
            self.speech_key = Some(key);
        }
        sp
    }

    /// Re-applies the model and graphics-card settings to a running worker (a change unloads it).
    fn sync_speech(&mut self) {
        if self.speech.is_some() {
            let m = self.model_path(&self.settings.speech_model.clone());
            let _ = self.speech_for(m);
        }
    }

    /// A final pass: the worker configured for `model_name`, a number for its jobs' tags and the
    /// channel its results come back on. `Err` is the reason it cannot start.
    pub fn start_pass(&mut self, model_name: &str) -> Result<PassTicket, String> {
        let Some(path) = self.model_path(model_name) else {
            return Err(format!(
                "the speech model \"{model_name}\" is not on this PC"
            ));
        };
        let speech = self.speech_for(Some(path));
        let id = self.next_pass;
        self.next_pass += 1;
        let (tx, rx) = channel();
        self.passes.insert(id, tx);
        let vad = self.vad_maker();
        Ok(PassTicket {
            id,
            speech,
            events: rx,
            vad,
            model: model_name.to_owned(),
        })
    }

    /// A closure that builds the voice detector (the model file is read when it runs).
    pub(crate) fn vad_maker(&self) -> VadMaker {
        let factory = self.cfg.vad.clone();
        let path = self.vad_path();
        Box::new(move || match &factory {
            Some(f) => f(path.as_deref()),
            None => default_vad(path.as_deref()),
        })
    }

    pub fn end_pass(&mut self, id: u64) {
        self.passes.remove(&id);
    }

    /// Where the model runs now (after a job), for `meeting.json`.
    pub fn gpu_in_use(&self) -> Option<bool> {
        self.speech
            .as_ref()
            .and_then(|s| s.load_info())
            .map(|i| i.gpu)
    }

    // ---- the loop ----------------------------------------------------------------------------

    /// Called once per engine turn.
    pub fn tick(&mut self) {
        if let Some(sp) = self.speech.clone() {
            for ev in sp.poll() {
                match &ev {
                    SpeechEvent::Loaded(info) => {
                        self.gpu = Some(info.clone());
                        let g = self.gpu_event();
                        self.outbox.push(g);
                    }
                    SpeechEvent::Done { tag, .. }
                    | SpeechEvent::Failed { tag, .. }
                    | SpeechEvent::Cancelled { tag, .. } => {
                        let pass = tag >> 32;
                        if let Some(tx) = self.passes.get(&pass) {
                            if tx.send(ev.clone()).is_err() {
                                self.passes.remove(&pass);
                            }
                        }
                    }
                    SpeechEvent::Unloaded => {
                        self.gpu = None;
                        let g = self.gpu_event();
                        self.outbox.push(g);
                    }
                    SpeechEvent::Loading
                    | SpeechEvent::LoadFailed(_)
                    | SpeechEvent::Started { .. } => {}
                }
            }
        }
        self.tick_download();
        let mut jobs = std::mem::take(&mut self.sources_jobs);
        jobs.retain(|rx| match rx.try_recv() {
            Ok(s) => {
                self.outbox.push(MediaEvent::Sources(s));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        jobs.append(&mut self.sources_jobs);
        self.sources_jobs = jobs;
        self.voice_tick();
        if let Some(r) = &self.test {
            if self.last_test_levels.elapsed() >= Duration::from_millis(250) {
                self.last_test_levels = Instant::now();
                let l = r.take_levels();
                self.outbox.push(MediaEvent::Levels {
                    you: level(l.you),
                    others: level(l.others),
                });
            }
        }
    }

    fn tick_download(&mut self) {
        let Some(d) = &mut self.download else { return };
        match d.done.try_recv() {
            Ok(result) => {
                let name = d.name.clone();
                let floor = d.floor.clone();
                self.download = None;
                match result {
                    Ok(_) => {
                        self.logs.push((
                            Some(floor),
                            EventKind::ModelDownload,
                            json!({ "model": name, "state": "ready" }),
                        ));
                    }
                    Err(MediaError::Cancelled) => {
                        self.logs.push((
                            Some(floor),
                            EventKind::ModelDownload,
                            json!({ "model": name, "state": "cancelled" }),
                        ));
                    }
                    Err(e) => {
                        self.logs.push((
                            Some(floor),
                            EventKind::ModelDownload,
                            json!({ "model": name, "state": "failed", "error": e.to_string() }),
                        ));
                        self.refuse(format!("the download of {name} failed: {e}"));
                    }
                }
                self.outbox.push(MediaEvent::Models(self.model_rows()));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if d.last_emit.elapsed() >= Duration::from_millis(500) {
                    d.last_emit = Instant::now();
                    let (done, total) = d.progress.lock().map(|g| *g).unwrap_or((0, 1));
                    let (name, p) = (d.name.clone(), percent(done, total));
                    self.outbox.push(MediaEvent::Model {
                        name,
                        state: ModelStateView::Downloading { percent: p },
                    });
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.download = None;
                self.outbox.push(MediaEvent::Models(self.model_rows()));
            }
        }
    }

    fn refuse(&mut self, reason: String) {
        self.outbox.push(MediaEvent::Refused { reason });
    }

    /// The news for the UI since the last call.
    pub fn take_events(&mut self) -> Vec<MediaEvent> {
        std::mem::take(&mut self.outbox)
    }

    /// Log lines for the floors since the last call: floor, kind, data.
    pub fn take_logs(&mut self) -> Vec<(Option<String>, EventKind, Value)> {
        std::mem::take(&mut self.logs)
    }

    /// The app is closing: end the speech worker and the test.
    pub fn shutdown(&mut self) {
        self.voice_shutdown();
        self.test_off();
        if let Some(d) = &self.download {
            d.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(s) = self.speech.take() {
            s.shutdown();
        }
    }
}

fn level(peak: f32) -> u8 {
    (peak.clamp(0.0, 1.0) * 100.0).round() as u8
}

fn percent(done: u64, total: u64) -> u8 {
    if total == 0 {
        0
    } else {
        ((done.min(total) as u128 * 100) / total as u128) as u8
    }
}

/// `D:` for `D:\Koding\x`, otherwise the folder itself.
/// The device and window lists (the slow part of [`MediaService::sources`]).
struct SourcesJob {
    real_lists: bool,
    free: Option<FreeBytes>,
    models_dir: Option<PathBuf>,
    project: PathBuf,
}

impl SourcesJob {
    fn run(self) -> MediaSourcesView {
        let free_bytes = match &self.free {
            Some(f) => f(&self.project),
            None => free_bytes_of(&self.project),
        };
        let mut v = MediaSourcesView {
            free_bytes,
            drive: drive_of(&self.project),
            models_bytes: dir_bytes(self.models_dir.as_deref()),
            ..Default::default()
        };
        if !self.real_lists {
            return v;
        }
        let mut notes: Vec<String> = vec![];
        match am_media::screen::list_displays() {
            Ok(d) => {
                v.displays = d
                    .into_iter()
                    .map(|d| DisplayView {
                        index: d.index,
                        name: d.name,
                        width: d.width,
                        height: d.height,
                        refresh_hz: d.refresh_hz,
                        primary: d.primary,
                    })
                    .collect()
            }
            Err(e) => notes.push(e.to_string()),
        }
        if let Ok(w) = am_media::screen::list_windows() {
            v.windows = w
                .into_iter()
                .map(|w| WindowView {
                    id: w.id,
                    title: w.title,
                    program: w.process,
                    width: w.width,
                    height: w.height,
                    minimized: w.minimized,
                })
                .collect();
        }
        let dev = |l: am_media::Result<Vec<am_media::devices::DeviceInfo>>,
                   notes: &mut Vec<String>| {
            match l {
                Ok(l) => l
                    .into_iter()
                    .map(|d| DeviceView {
                        id: d.id,
                        name: d.name,
                        is_default: d.is_default,
                    })
                    .collect(),
                Err(e) => {
                    notes.push(e.to_string());
                    vec![]
                }
            }
        };
        v.microphones = dev(am_media::devices::list_inputs(), &mut notes);
        v.outputs = dev(am_media::devices::list_outputs(), &mut notes);
        v.note = notes.into_iter().next();
        v
    }
}

/// Bytes of the files directly in a folder.
fn dir_bytes(d: Option<&Path>) -> u64 {
    let Some(d) = d else { return 0 };
    std::fs::read_dir(d)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.metadata().ok())
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

fn drive_of(p: &Path) -> String {
    use std::path::Component;
    match p.components().next() {
        Some(Component::Prefix(x)) => x.as_os_str().to_string_lossy().into_owned(),
        _ => p.display().to_string(),
    }
}

/// Free bytes for the user on the drive of `path` (the nearest folder that exists). `u64::MAX` when
/// it cannot be read, so a failed query never blocks a recording.
pub fn free_bytes_of(path: &Path) -> u64 {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let mut p = path.to_path_buf();
        while !p.exists() {
            if !p.pop() {
                return u64::MAX;
            }
        }
        let wide: Vec<u16> = p
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free: u64 = 0;
        // SAFETY: `wide` is a NUL terminated path that lives through the call; the two out pointers
        // that are not needed are null, which the function allows.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            u64::MAX
        } else {
            free
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        u64::MAX
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M10-1: a GPU build must also turn on the engine's own `whisper` feature, or the backend
    /// and the VAD silently fall back to `NoEngine` / `EnergyVad`.
    #[cfg(any(feature = "vulkan", feature = "cuda"))]
    #[test]
    fn gpu_features_enable_the_whisper_backend() {
        assert!(cfg!(feature = "whisper"));
    }

    fn svc() -> MediaService {
        MediaService::new(MediaConfig {
            settings_path: None,
            models_dir: None,
            real_lists: false,
            ..Default::default()
        })
    }

    /// M10-6: starting a pass does not load the voice detector under the service's lock; the
    /// ticket carries a maker that the cutting thread runs.
    #[test]
    fn start_pass_leaves_the_voice_detector_to_the_cutting_thread() {
        let built = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let b = built.clone();
        let mut s = MediaService::new(MediaConfig {
            vad: Some(Arc::new(move |_| {
                b.fetch_add(1, Ordering::SeqCst);
                Box::new(EnergyVad::default())
            })),
            real_lists: false,
            ..Default::default()
        });
        let f = std::env::temp_dir().join(format!("am-m10-6-{}.bin", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        s.settings.model_files.push(am_core::media::ModelFile {
            name: "fake".into(),
            path: f.display().to_string(),
        });
        let t = s.start_pass("fake").unwrap();
        assert_eq!(built.load(Ordering::SeqCst), 0, "not built by start_pass");
        let _ = (t.vad)();
        assert_eq!(built.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_file(&f);
    }

    /// M10-6: listing the devices happens on a helper thread; the answer arrives with a later tick.
    #[test]
    fn refresh_lists_the_sources_off_the_calling_thread() {
        let mut s = MediaService::new(MediaConfig {
            free_bytes: Some(Arc::new(|_| {
                std::thread::sleep(Duration::from_millis(400));
                1
            })),
            real_lists: false,
            ..Default::default()
        });
        let t = Instant::now();
        s.refresh(Path::new("."));
        assert!(t.elapsed() < Duration::from_millis(200), "refresh blocked");
        let sources = |s: &mut MediaService| {
            s.take_events()
                .into_iter()
                .filter(|e| matches!(e, MediaEvent::Sources(_)))
                .count()
        };
        assert_eq!(sources(&mut s), 0, "not ready yet");
        let mut got = 0;
        let end = Instant::now() + Duration::from_secs(5);
        while got == 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
            s.tick();
            got += sources(&mut s);
        }
        assert_eq!(got, 1);
    }

    fn claim(floor: &str, phase: Phase) -> Claim {
        Claim {
            floor: floor.into(),
            tab: "mobile-app".into(),
            id: "m1".into(),
            title: "Release check".into(),
            phase,
        }
    }

    #[test]
    fn a_second_claim_is_refused_and_names_the_tab() {
        let mut s = svc();
        s.claim(claim("floor-1", Phase::Recording)).unwrap();
        let e = s.claim(claim("floor-2", Phase::Recording)).unwrap_err();
        assert!(
            e.contains("mobile-app") && e.contains("Release check"),
            "{e}"
        );
        s.release("floor-2", "m1"); // not the holder: nothing changes
        assert!(s.claimed().is_some());
        s.release("floor-1", "m1");
        assert!(s.claim(claim("floor-2", Phase::Recording)).is_ok());
    }

    #[test]
    fn a_meeting_that_is_saving_or_transcribing_also_holds_the_slot() {
        let mut s = svc();
        s.claim(claim("floor-1", Phase::Recording)).unwrap();
        s.set_phase("floor-1", "m1", Phase::Transcribing);
        let e = s.claim(claim("floor-2", Phase::Recording)).unwrap_err();
        assert!(e.contains("transcribing"), "{e}");
    }

    #[test]
    fn percent_and_level_stay_in_range() {
        assert_eq!(percent(50, 100), 50);
        assert_eq!(percent(200, 100), 100);
        assert_eq!(percent(1, 0), 0);
        assert_eq!(level(1.7), 100);
        assert_eq!(level(-1.0), 0);
        assert_eq!(level(0.5), 50);
    }

    #[test]
    fn the_drive_is_the_prefix() {
        if cfg!(windows) {
            assert_eq!(drive_of(Path::new(r"D:\Koding\x")), "D:");
        }
    }

    #[test]
    fn a_model_the_app_does_not_offer_is_refused() {
        let mut s = svc();
        s.model_download("floor-1", "nonsense");
        let ev = s.take_events();
        assert!(matches!(&ev[0], MediaEvent::Refused { reason } if reason.contains("nonsense")));
    }

    #[test]
    fn a_user_model_file_is_listed_chosen_and_forgotten_not_deleted() {
        let dir = std::env::temp_dir().join(format!("am-media-svc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("my-ggml.bin");
        let mut bytes = b"lmgg".to_vec();
        bytes.resize(11_000_000, 0);
        std::fs::write(&f, &bytes).unwrap();
        let mut s = MediaService::new(MediaConfig {
            settings_path: Some(dir.join("media.json")),
            models_dir: Some(dir.join("models")),
            real_lists: false,
            ..Default::default()
        });
        s.model_use_file("floor-1", &f);
        assert_eq!(s.settings().speech_model, "my-ggml");
        assert_eq!(s.model_path("my-ggml"), Some(f.clone()));
        assert!(s
            .model_rows()
            .iter()
            .any(|r| r.user_file && r.state == ModelStateView::Ready));
        // the settings file was written and keeps the choice
        let again = MediaSettings::load(&dir.join("media.json"));
        assert_eq!(again.speech_model, "my-ggml");
        s.model_delete("floor-1", "my-ggml");
        assert!(f.exists(), "the user's own file is never deleted");
        assert_eq!(s.model_path("my-ggml"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_model_file_is_refused() {
        let dir = std::env::temp_dir().join(format!("am-media-svc2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x.bin");
        std::fs::write(&f, b"not a model").unwrap();
        let mut s = svc();
        s.model_use_file("floor-1", &f);
        assert!(matches!(
            s.take_events().first(),
            Some(MediaEvent::Refused { .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pass_needs_a_model_on_disk() {
        let mut s = svc();
        let e = s.start_pass("large-v3-turbo").err().unwrap();
        assert!(e.contains("not on this PC"), "{e}");
    }

    #[test]
    fn gpu_event_carries_video_memory() {
        let mut s = svc();
        s.gpu = Some(LoadInfo {
            gpu: true,
            device: "NVIDIA GeForce RTX 4060 (Vulkan)".into(),
            memory_bytes: 8 * 1024 * 1024 * 1024,
        });
        assert_eq!(
            s.gpu_event(),
            MediaEvent::Gpu {
                name: "NVIDIA GeForce RTX 4060 (Vulkan)".into(),
                in_use: true,
                memory_bytes: 8 * 1024 * 1024 * 1024,
                reason: None,
            }
        );
    }
}
