//! The speech worker (plan-m10 2.6 "One job at a time", M10-B05).
//!
//! One [`Speech`] per app. It owns a thread that owns a [`Backend`] (Whisper through whisper.cpp in the
//! app, a fake one in tests). Jobs carry a priority: voice input first, then the live pass of milestone 11,
//! then the final pass. A voice input waits at most for the piece in work. The model is loaded on the
//! first job and unloaded after `idle_unload` without work. Nothing here blocks the engine thread: jobs go
//! in through a channel and results come back through another.
//!
//! No network, no key: the model is a local file (see `model` and `download`).

use crate::cleanup::{self, CleanStats};
use crate::{MediaError, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// One line of text with its time, seconds from the start of the track once the worker has added the
/// job's offset.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// Language code of the piece (`id`, `en` ...).
    pub lang: Option<String>,
    /// The model's own estimate that this is not speech (0.0 to 1.0).
    pub no_speech_prob: f32,
}

/// The language setting. Whisper picks one language per piece, so the choice is made per piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguagePolicy {
    /// Indonesian or English, whichever is more likely (default).
    AutoIdEn,
    Indonesian,
    English,
    /// Any language the model knows.
    Auto,
}

/// Malay (`ms`) is what Whisper often says for Indonesian speech; for this app it is Indonesian.
const MALAY: &str = "ms";

/// The language to give the model for a piece, from the language probabilities of that piece
/// (`(code, probability)`; unlisted languages count as 0). `None` leaves it to the model.
pub fn choose_language(policy: LanguagePolicy, probs: &[(String, f32)]) -> Option<String> {
    let p = |code: &str| {
        probs
            .iter()
            .filter(|(c, _)| c == code)
            .map(|(_, v)| *v)
            .fold(0.0f32, f32::max)
    };
    match policy {
        LanguagePolicy::Indonesian => Some("id".into()),
        LanguagePolicy::English => Some("en".into()),
        LanguagePolicy::AutoIdEn => {
            if probs.is_empty() {
                return None;
            }
            // the Malay share goes to Indonesian: that is the known mistake
            let id = p("id") + p(MALAY);
            Some(if id > p("en") { "id" } else { "en" }.into())
        }
        LanguagePolicy::Auto => {
            let best = probs
                .iter()
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))?;
            Some(if best.0 == MALAY {
                "id".to_string()
            } else {
                best.0.clone()
            })
        }
    }
}

/// The hint for the model: words it should expect. The user's words come first, then the automatic ones
/// (project folder, agent names, card titles), no duplicates (ignoring case), cut at 200 words.
pub fn build_hint(user: &[String], auto: &[String]) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<&str> = Vec::new();
    let mut count = 0usize;
    for item in user.iter().chain(auto.iter()) {
        let item = item.trim();
        if item.is_empty() || !seen.insert(item.to_lowercase()) {
            continue;
        }
        let n = item.split_whitespace().count();
        if count + n > 200 {
            break;
        }
        count += n;
        out.push(item);
    }
    out.join(", ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadRequest {
    pub model: PathBuf,
    /// The voice model; the backend uses it for its own voice detection when it has one.
    pub vad: Option<PathBuf>,
    pub use_gpu: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoadInfo {
    /// True when the model runs on the graphics card.
    pub gpu: bool,
    /// "NVIDIA GeForce RTX 4060 (Vulkan)" or "processor": the line of the settings screen.
    pub device: String,
    /// Total video memory of the graphics card in bytes (0 when on the processor or not reported).
    pub memory_bytes: u64,
}

/// What the worker needs from the engine that really runs the model.
pub trait Backend {
    fn load(&mut self, req: &LoadRequest) -> Result<LoadInfo>;
    /// Probabilities of the languages of this piece (at least `id`, `en`, `ms` and the most likely one).
    fn lang_probs(&mut self, audio: &[f32]) -> Result<Vec<(String, f32)>>;
    /// Transcribes one piece (16 kHz mono, at most 30 s). Times are from the start of the piece.
    fn transcribe(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        prompt: &str,
    ) -> Result<Vec<Segment>>;
    fn unload(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// Voice input in the composer.
    Voice = 0,
    /// The live pass of milestone 11.
    Live = 1,
    /// The final pass of a meeting.
    Final = 2,
}

pub type JobId = u64;

#[derive(Debug, Clone)]
pub struct Job {
    pub priority: Priority,
    /// 16 kHz mono samples of one piece.
    pub audio: Vec<f32>,
    /// Seconds from the start of the track to the start of this piece; added to the segment times.
    pub offset_secs: f64,
    pub language: LanguagePolicy,
    /// [`build_hint`] text.
    pub hint: String,
    /// The caller's own number (track, piece index ...); comes back in the result.
    pub tag: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SpeechEvent {
    /// The model is being loaded.
    Loading,
    Loaded(LoadInfo),
    LoadFailed(String),
    Started {
        id: JobId,
    },
    Done {
        id: JobId,
        tag: u64,
        priority: Priority,
        segments: Vec<Segment>,
        language: String,
        dropped: CleanStats,
    },
    Failed {
        id: JobId,
        tag: u64,
        error: String,
    },
    /// A queued job was cancelled before it ran.
    Cancelled {
        id: JobId,
        tag: u64,
    },
    Unloaded,
}

#[derive(Debug, Clone)]
pub struct SpeechConfig {
    pub model: Option<PathBuf>,
    pub vad: Option<PathBuf>,
    pub use_gpu: bool,
    /// The model is unloaded this long after its last job (10 minutes in the plan).
    pub idle_unload: Duration,
    /// Segments with a higher no-speech probability are dropped.
    pub no_speech_threshold: f32,
}

impl Default for SpeechConfig {
    fn default() -> Self {
        SpeechConfig {
            model: None,
            vad: None,
            use_gpu: true,
            idle_unload: Duration::from_secs(600),
            no_speech_threshold: 0.6,
        }
    }
}

enum Cmd {
    Submit(JobId, Job),
    Cancel(JobId),
    CancelPriority(Priority),
    Configure(SpeechConfig),
    /// Load the model now, without a job (the start of a Realtime recording).
    Preload,
    Shutdown,
}

/// Samples of sound in the queued jobs of each priority (jobs in work are not counted).
type Waiting = Arc<[std::sync::atomic::AtomicU64; 3]>;

pub struct Speech {
    tx: Sender<Cmd>,
    events: Mutex<Receiver<SpeechEvent>>,
    next_id: Mutex<JobId>,
    loaded: Arc<AtomicBool>,
    info: Arc<Mutex<Option<LoadInfo>>>,
    waiting: Waiting,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl Speech {
    /// Starts the worker thread. The backend is made on that thread (a model context need not be `Send`).
    pub fn spawn<B, F>(make_backend: F, cfg: SpeechConfig) -> Speech
    where
        B: Backend + 'static,
        F: FnOnce() -> B + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        let loaded = Arc::new(AtomicBool::new(false));
        let info = Arc::new(Mutex::new(None));
        let waiting: Waiting = Arc::default();
        let (l2, i2, w2) = (loaded.clone(), info.clone(), waiting.clone());
        let join = thread::Builder::new()
            .name("am-media-speech".into())
            .spawn(move || {
                Worker {
                    backend: make_backend(),
                    cfg,
                    rx,
                    ev: ev_tx,
                    loaded: l2,
                    info: i2,
                    waiting: w2,
                    queue: Vec::new(),
                    seq: 0,
                    tags: HashMap::new(),
                    last_use: Instant::now(),
                    is_loaded: false,
                    loaded_for: None,
                }
                .run()
            })
            .expect("speech thread");
        Speech {
            tx,
            events: Mutex::new(ev_rx),
            next_id: Mutex::new(1),
            loaded,
            info,
            waiting,
            join: Mutex::new(Some(join)),
        }
    }

    pub fn submit(&self, job: Job) -> JobId {
        let mut n = self.next_id.lock().unwrap();
        let id = *n;
        *n += 1;
        self.waiting[job.priority as usize].fetch_add(job.audio.len() as u64, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Submit(id, job));
        id
    }

    /// Seconds of sound in the jobs of this priority that wait for the model (a job in work is not
    /// counted). The live pass reads it for its "behind" note (plan-m11 2.13, change C2).
    pub fn waiting_secs(&self, p: Priority) -> f64 {
        self.waiting[p as usize].load(Ordering::Relaxed) as f64 / crate::RATE_SPEECH as f64
    }

    /// Loads the model now, so the first piece does not wait for it (10 s after a fresh build).
    pub fn preload(&self) {
        let _ = self.tx.send(Cmd::Preload);
    }

    /// Cancels one queued job (a job in work finishes).
    pub fn cancel(&self, id: JobId) {
        let _ = self.tx.send(Cmd::Cancel(id));
    }

    /// Cancels every queued job of this priority ("Stop transcribing" cancels `Final`).
    pub fn cancel_priority(&self, p: Priority) {
        let _ = self.tx.send(Cmd::CancelPriority(p));
    }

    /// A new model, graphics-card switch or idle time. A change of model or card unloads the model.
    pub fn configure(&self, cfg: SpeechConfig) {
        let _ = self.tx.send(Cmd::Configure(cfg));
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.load(Ordering::Relaxed)
    }

    /// Where the model runs, once it is loaded (F18.4d, F18.4e: the screen names it).
    pub fn load_info(&self) -> Option<LoadInfo> {
        self.info.lock().unwrap().clone()
    }

    /// Events since the last call.
    pub fn poll(&self) -> Vec<SpeechEvent> {
        self.events.lock().unwrap().try_iter().collect()
    }

    /// Waits for the next event.
    pub fn recv_timeout(&self, d: Duration) -> Option<SpeechEvent> {
        self.events.lock().unwrap().recv_timeout(d).ok()
    }

    /// Ends the worker (after the job in work) and waits for it.
    pub fn shutdown(&self) {
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(j) = self.join.lock().unwrap().take() {
            let _ = j.join();
        }
    }
}

impl Drop for Speech {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Worker<B: Backend> {
    backend: B,
    cfg: SpeechConfig,
    rx: Receiver<Cmd>,
    ev: Sender<SpeechEvent>,
    loaded: Arc<AtomicBool>,
    info: Arc<Mutex<Option<LoadInfo>>>,
    waiting: Waiting,
    queue: Vec<(Priority, u64, JobId, Job)>,
    seq: u64,
    tags: HashMap<JobId, u64>,
    last_use: Instant,
    is_loaded: bool,
    /// The (model, card) the loaded model was made for.
    loaded_for: Option<(Option<PathBuf>, bool)>,
}

impl<B: Backend> Worker<B> {
    fn run(mut self) {
        loop {
            if self.queue.is_empty() {
                let wait = if self.is_loaded {
                    self.cfg.idle_unload.saturating_sub(self.last_use.elapsed())
                } else {
                    Duration::from_secs(3600)
                };
                match self.rx.recv_timeout(wait) {
                    Ok(c) => {
                        if self.handle(c) {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if self.is_loaded && self.last_use.elapsed() >= self.cfg.idle_unload {
                            self.unload();
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            let mut stop = false;
            while let Ok(c) = self.rx.try_recv() {
                if self.handle(c) {
                    stop = true;
                    break;
                }
            }
            if stop {
                break;
            }
            let Some(pos) = self
                .queue
                .iter()
                .enumerate()
                .min_by_key(|(_, (p, s, _, _))| (*p, *s))
                .map(|(i, _)| i)
            else {
                continue;
            };
            let (_, _, id, job) = self.queue.remove(pos);
            self.left_queue(&job);
            self.run_job(id, job);
        }
        if self.is_loaded {
            self.backend.unload();
            self.loaded.store(false, Ordering::Relaxed);
        }
    }

    /// True when the worker must end.
    fn handle(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::Submit(id, job) => {
                self.seq += 1;
                self.tags.insert(id, job.tag);
                self.queue.push((job.priority, self.seq, id, job));
            }
            Cmd::Cancel(id) => {
                if let Some(i) = self.queue.iter().position(|(_, _, j, _)| *j == id) {
                    let (_, _, id, job) = self.queue.remove(i);
                    self.left_queue(&job);
                    let _ = self.ev.send(SpeechEvent::Cancelled { id, tag: job.tag });
                }
            }
            Cmd::CancelPriority(p) => {
                let (gone, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.queue)
                    .into_iter()
                    .partition(|(q, _, _, _)| *q == p);
                self.queue = keep;
                for (_, _, id, job) in gone {
                    self.left_queue(&job);
                    let _ = self.ev.send(SpeechEvent::Cancelled { id, tag: job.tag });
                }
            }
            Cmd::Configure(cfg) => {
                let changed = self
                    .loaded_for
                    .as_ref()
                    .is_some_and(|(m, g)| *m != cfg.model || *g != cfg.use_gpu);
                self.cfg = cfg;
                if changed && self.is_loaded {
                    self.unload();
                }
            }
            Cmd::Preload => {
                // a failed load is reported with `LoadFailed`; the next job tries again
                let _ = self.ensure_loaded();
                self.last_use = Instant::now();
            }
            Cmd::Shutdown => return true,
        }
        false
    }

    fn left_queue(&self, job: &Job) {
        // never below zero: a job that was queued before the counter existed cannot occur, but a
        // wrap would make the live pass think it is hours behind
        let n = job.audio.len() as u64;
        let _ = self.waiting[job.priority as usize].fetch_update(
            Ordering::Relaxed,
            Ordering::Relaxed,
            |v| Some(v.saturating_sub(n)),
        );
    }

    fn unload(&mut self) {
        self.backend.unload();
        self.is_loaded = false;
        self.loaded_for = None;
        self.loaded.store(false, Ordering::Relaxed);
        *self.info.lock().unwrap() = None;
        let _ = self.ev.send(SpeechEvent::Unloaded);
    }

    fn ensure_loaded(&mut self) -> std::result::Result<(), String> {
        if self.is_loaded {
            return Ok(());
        }
        let Some(model) = self.cfg.model.clone() else {
            return Err("no speech model is set".into());
        };
        let _ = self.ev.send(SpeechEvent::Loading);
        let req = LoadRequest {
            model: model.clone(),
            vad: self.cfg.vad.clone(),
            use_gpu: self.cfg.use_gpu,
        };
        match self.backend.load(&req) {
            Ok(info) => {
                self.is_loaded = true;
                self.loaded_for = Some((Some(model), self.cfg.use_gpu));
                self.loaded.store(true, Ordering::Relaxed);
                *self.info.lock().unwrap() = Some(info.clone());
                let _ = self.ev.send(SpeechEvent::Loaded(info));
                Ok(())
            }
            Err(e) => {
                let text = e.to_string();
                let _ = self.ev.send(SpeechEvent::LoadFailed(text.clone()));
                Err(text)
            }
        }
    }

    fn run_job(&mut self, id: JobId, job: Job) {
        let tag = job.tag;
        self.tags.remove(&id);
        if let Err(error) = self.ensure_loaded() {
            let _ = self.ev.send(SpeechEvent::Failed { id, tag, error });
            return;
        }
        let _ = self.ev.send(SpeechEvent::Started { id });
        let result = self.transcribe(&job);
        self.last_use = Instant::now();
        let _ = self.ev.send(match result {
            Ok((segments, language, dropped)) => SpeechEvent::Done {
                id,
                tag,
                priority: job.priority,
                segments,
                language,
                dropped,
            },
            Err(e) => SpeechEvent::Failed {
                id,
                tag,
                error: e.to_string(),
            },
        });
    }

    fn transcribe(&mut self, job: &Job) -> Result<(Vec<Segment>, String, CleanStats)> {
        let language = match job.language {
            LanguagePolicy::Indonesian | LanguagePolicy::English => {
                choose_language(job.language, &[])
            }
            policy => {
                let probs = self.backend.lang_probs(&job.audio)?;
                choose_language(policy, &probs)
            }
        };
        let mut segs = self
            .backend
            .transcribe(&job.audio, language.as_deref(), &job.hint)?;
        if segs.iter().any(|s| s.end < s.start) {
            return Err(MediaError::Speech(
                "the model gave a line that ends before it starts".into(),
            ));
        }
        let (kept, stats) =
            cleanup::drop_no_speech(std::mem::take(&mut segs), self.cfg.no_speech_threshold);
        let lang = language.unwrap_or_else(|| "auto".into());
        let out = kept
            .into_iter()
            .map(|mut s| {
                s.start += job.offset_secs;
                s.end += job.offset_secs;
                s.lang.get_or_insert_with(|| lang.clone());
                s
            })
            .collect();
        Ok((out, lang, stats))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn probs(v: &[(&str, f32)]) -> Vec<(String, f32)> {
        v.iter().map(|(c, p)| (c.to_string(), *p)).collect()
    }

    /// F18.4f: Indonesian or English per piece, and Malay counts as Indonesian.
    #[test]
    fn language_choice_per_piece() {
        use LanguagePolicy::*;
        assert_eq!(
            choose_language(AutoIdEn, &probs(&[("id", 0.7), ("en", 0.2)])).as_deref(),
            Some("id")
        );
        assert_eq!(
            choose_language(AutoIdEn, &probs(&[("id", 0.1), ("en", 0.8)])).as_deref(),
            Some("en")
        );
        // Whisper says Malay for Indonesian speech: written as Indonesian
        assert_eq!(
            choose_language(AutoIdEn, &probs(&[("ms", 0.6), ("id", 0.1), ("en", 0.2)])).as_deref(),
            Some("id")
        );
        // another language never wins in this setting
        assert_eq!(
            choose_language(AutoIdEn, &probs(&[("de", 0.9), ("id", 0.04), ("en", 0.05)]))
                .as_deref(),
            Some("en")
        );
        assert_eq!(choose_language(AutoIdEn, &[]), None);
        assert_eq!(
            choose_language(Indonesian, &probs(&[("en", 1.0)])).as_deref(),
            Some("id")
        );
        assert_eq!(choose_language(English, &[]).as_deref(), Some("en"));
        assert_eq!(
            choose_language(Auto, &probs(&[("de", 0.9), ("en", 0.05)])).as_deref(),
            Some("de")
        );
        assert_eq!(
            choose_language(Auto, &probs(&[("ms", 0.9), ("en", 0.05)])).as_deref(),
            Some("id")
        );
    }

    #[test]
    fn hint_has_no_duplicates_user_words_first_and_stops_at_200_words() {
        let user = vec![
            "Kubernetes".to_string(),
            "  ".to_string(),
            "Agent Monitor".to_string(),
        ];
        let auto = vec![
            "agent monitor".to_string(),
            "Worker One".to_string(),
            "kubernetes".to_string(),
        ];
        assert_eq!(
            build_hint(&user, &auto),
            "Kubernetes, Agent Monitor, Worker One"
        );
        let many: Vec<String> = (0..300).map(|i| format!("word{i}")).collect();
        let h = build_hint(&many, &[]);
        assert_eq!(h.split(", ").count(), 200);
        assert_eq!(build_hint(&[], &[]), "");
    }

    #[derive(Default)]
    struct Calls {
        loads: AtomicUsize,
        unloads: AtomicUsize,
        order: Mutex<Vec<u64>>,
    }

    struct Fake {
        calls: Arc<Calls>,
        delay: Duration,
        fail_load: bool,
        probs: Vec<(String, f32)>,
        seen_language: Arc<Mutex<Vec<Option<String>>>>,
        seen_prompt: Arc<Mutex<Vec<String>>>,
    }

    impl Fake {
        fn new(calls: Arc<Calls>) -> Fake {
            Fake {
                calls,
                delay: Duration::ZERO,
                fail_load: false,
                probs: probs(&[("id", 0.9), ("en", 0.05)]),
                seen_language: Arc::default(),
                seen_prompt: Arc::default(),
            }
        }
    }

    impl Backend for Fake {
        fn load(&mut self, req: &LoadRequest) -> Result<LoadInfo> {
            if self.fail_load {
                return Err(MediaError::Speech("no memory on the card".into()));
            }
            self.calls.loads.fetch_add(1, Ordering::SeqCst);
            Ok(LoadInfo {
                gpu: req.use_gpu,
                device: if req.use_gpu {
                    "Fake GPU (Vulkan)".into()
                } else {
                    "processor".into()
                },
                memory_bytes: if req.use_gpu {
                    8 * 1024 * 1024 * 1024
                } else {
                    0
                },
            })
        }
        fn lang_probs(&mut self, _a: &[f32]) -> Result<Vec<(String, f32)>> {
            Ok(self.probs.clone())
        }
        fn transcribe(
            &mut self,
            audio: &[f32],
            language: Option<&str>,
            prompt: &str,
        ) -> Result<Vec<Segment>> {
            thread::sleep(self.delay);
            self.seen_language
                .lock()
                .unwrap()
                .push(language.map(str::to_string));
            self.seen_prompt.lock().unwrap().push(prompt.to_string());
            // the first sample carries the job's tag
            self.calls.order.lock().unwrap().push(audio[0] as u64);
            Ok(vec![
                Segment {
                    start: 0.0,
                    end: 1.0,
                    text: format!("piece {}", audio[0]),
                    lang: None,
                    no_speech_prob: 0.05,
                },
                Segment {
                    start: 1.0,
                    end: 2.0,
                    text: "[BLANK_AUDIO]".into(),
                    lang: None,
                    no_speech_prob: 0.0,
                },
            ])
        }
        fn unload(&mut self) {
            self.calls.unloads.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn cfg() -> SpeechConfig {
        SpeechConfig {
            model: Some(PathBuf::from("m.bin")),
            vad: None,
            use_gpu: true,
            idle_unload: Duration::from_secs(600),
            no_speech_threshold: 0.6,
        }
    }

    fn job(p: Priority, tag: u64, offset: f64, policy: LanguagePolicy) -> Job {
        Job {
            priority: p,
            audio: vec![tag as f32; 1600],
            offset_secs: offset,
            language: policy,
            hint: "Kubernetes".into(),
            tag,
        }
    }

    fn wait_done(s: &Speech, n: usize) -> Vec<SpeechEvent> {
        let mut out = Vec::new();
        let t0 = Instant::now();
        let mut done = 0;
        while done < n && t0.elapsed() < Duration::from_secs(10) {
            if let Some(e) = s.recv_timeout(Duration::from_millis(100)) {
                if matches!(e, SpeechEvent::Done { .. } | SpeechEvent::Failed { .. }) {
                    done += 1;
                }
                out.push(e);
            }
        }
        out
    }

    #[test]
    fn a_job_is_loaded_once_cleaned_offset_and_tagged() {
        let calls = Arc::new(Calls::default());
        let f = Fake::new(calls.clone());
        let (langs, prompts) = (f.seen_language.clone(), f.seen_prompt.clone());
        let s = Speech::spawn(move || f, cfg());
        assert!(!s.is_loaded());
        s.submit(job(Priority::Final, 7, 30.0, LanguagePolicy::AutoIdEn));
        s.submit(job(Priority::Final, 8, 60.0, LanguagePolicy::AutoIdEn));
        let ev = wait_done(&s, 2);
        assert_eq!(
            calls.loads.load(Ordering::SeqCst),
            1,
            "the model is loaded once"
        );
        assert!(ev
            .iter()
            .any(|e| matches!(e, SpeechEvent::Loaded(i) if i.gpu && i.device.contains("Vulkan"))));
        let done: Vec<_> = ev
            .iter()
            .filter_map(|e| {
                if let SpeechEvent::Done {
                    tag,
                    segments,
                    language,
                    dropped,
                    ..
                } = e
                {
                    Some((*tag, segments.clone(), language.clone(), *dropped))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(done.len(), 2);
        let (tag, segs, lang, dropped) = &done[0];
        assert_eq!(*tag, 7);
        assert_eq!(lang, "id");
        assert_eq!(segs.len(), 1, "the blank marker was dropped");
        assert_eq!(dropped.no_speech, 1);
        assert_eq!((segs[0].start, segs[0].end), (30.0, 31.0));
        assert_eq!(segs[0].lang.as_deref(), Some("id"));
        assert_eq!(
            langs.lock().unwrap().clone(),
            vec![Some("id".to_string()), Some("id".to_string())]
        );
        assert_eq!(prompts.lock().unwrap()[0], "Kubernetes");
        assert!(s.is_loaded());
        assert!(s.load_info().unwrap().gpu);
        s.shutdown();
        assert_eq!(calls.unloads.load(Ordering::SeqCst), 1);
    }

    /// A voice input goes first; it waits only for the piece in work.
    #[test]
    fn voice_goes_before_live_before_final_but_never_interrupts_the_piece_in_work() {
        let calls = Arc::new(Calls::default());
        let mut f = Fake::new(calls.clone());
        f.delay = Duration::from_millis(150);
        let s = Speech::spawn(move || f, cfg());
        s.submit(job(Priority::Final, 1, 0.0, LanguagePolicy::English));
        // wait until job 1 is in work
        let t0 = Instant::now();
        loop {
            if let Some(SpeechEvent::Started { .. }) = s.recv_timeout(Duration::from_millis(50)) {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(5));
        }
        s.submit(job(Priority::Final, 2, 0.0, LanguagePolicy::English));
        s.submit(job(Priority::Live, 3, 0.0, LanguagePolicy::English));
        s.submit(job(Priority::Voice, 4, 0.0, LanguagePolicy::English));
        wait_done(&s, 4);
        assert_eq!(calls.order.lock().unwrap().clone(), vec![1, 4, 3, 2]);
        s.shutdown();
    }

    #[test]
    fn stop_transcribing_cancels_the_queued_final_jobs_only() {
        let calls = Arc::new(Calls::default());
        let mut f = Fake::new(calls.clone());
        f.delay = Duration::from_millis(200);
        let s = Speech::spawn(move || f, cfg());
        let first = s.submit(job(Priority::Final, 1, 0.0, LanguagePolicy::English));
        let t0 = Instant::now();
        loop {
            if let Some(SpeechEvent::Started { id }) = s.recv_timeout(Duration::from_millis(50)) {
                assert_eq!(id, first);
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(5));
        }
        s.submit(job(Priority::Final, 2, 0.0, LanguagePolicy::English));
        s.submit(job(Priority::Final, 3, 0.0, LanguagePolicy::English));
        s.submit(job(Priority::Voice, 4, 0.0, LanguagePolicy::English));
        s.cancel_priority(Priority::Final);
        let ev = wait_done(&s, 2);
        let cancelled = ev
            .iter()
            .filter(|e| matches!(e, SpeechEvent::Cancelled { .. }))
            .count();
        assert_eq!(cancelled, 2);
        assert_eq!(calls.order.lock().unwrap().clone(), vec![1, 4]);
        s.shutdown();
    }

    #[test]
    fn a_single_job_can_be_cancelled() {
        let calls = Arc::new(Calls::default());
        let mut f = Fake::new(calls.clone());
        f.delay = Duration::from_millis(200);
        let s = Speech::spawn(move || f, cfg());
        s.submit(job(Priority::Final, 1, 0.0, LanguagePolicy::English));
        let b = s.submit(job(Priority::Final, 2, 0.0, LanguagePolicy::English));
        s.cancel(b);
        let ev = wait_done(&s, 1);
        std::thread::sleep(Duration::from_millis(300));
        let more = s.poll();
        let all: Vec<_> = ev.into_iter().chain(more).collect();
        assert!(all
            .iter()
            .any(|e| matches!(e, SpeechEvent::Cancelled { id, .. } if *id == b)));
        assert_eq!(calls.order.lock().unwrap().clone(), vec![1]);
        s.shutdown();
    }

    #[test]
    fn the_model_is_unloaded_after_the_idle_time_and_loaded_again_for_the_next_job() {
        let calls = Arc::new(Calls::default());
        let f = Fake::new(calls.clone());
        let s = Speech::spawn(
            move || f,
            SpeechConfig {
                idle_unload: Duration::from_millis(250),
                ..cfg()
            },
        );
        s.submit(job(Priority::Final, 1, 0.0, LanguagePolicy::English));
        wait_done(&s, 1);
        assert!(s.is_loaded());
        std::thread::sleep(Duration::from_millis(700));
        assert!(!s.is_loaded());
        assert!(s.load_info().is_none());
        assert_eq!(calls.unloads.load(Ordering::SeqCst), 1);
        assert!(s.poll().iter().any(|e| matches!(e, SpeechEvent::Unloaded)));
        s.submit(job(Priority::Final, 2, 0.0, LanguagePolicy::English));
        wait_done(&s, 1);
        assert_eq!(calls.loads.load(Ordering::SeqCst), 2);
        s.shutdown();
    }

    /// F18.4e: with the graphics card off the model is made for the processor and says so.
    #[test]
    fn switching_the_card_off_reloads_on_the_processor() {
        let calls = Arc::new(Calls::default());
        let f = Fake::new(calls.clone());
        let s = Speech::spawn(move || f, cfg());
        s.submit(job(Priority::Final, 1, 0.0, LanguagePolicy::English));
        wait_done(&s, 1);
        assert!(s.load_info().unwrap().gpu);
        s.configure(SpeechConfig {
            use_gpu: false,
            ..cfg()
        });
        s.submit(job(Priority::Final, 2, 0.0, LanguagePolicy::English));
        wait_done(&s, 1);
        let info = s.load_info().unwrap();
        assert!(!info.gpu);
        assert_eq!(info.device, "processor");
        assert_eq!(calls.loads.load(Ordering::SeqCst), 2);
        s.shutdown();
    }

    #[test]
    fn a_failed_load_fails_the_job_with_the_reason_and_the_worker_goes_on() {
        let calls = Arc::new(Calls::default());
        let mut f = Fake::new(calls.clone());
        f.fail_load = true;
        let s = Speech::spawn(move || f, cfg());
        s.submit(job(Priority::Voice, 1, 0.0, LanguagePolicy::English));
        let ev = wait_done(&s, 1);
        assert!(ev
            .iter()
            .any(|e| matches!(e, SpeechEvent::LoadFailed(m) if m.contains("no memory"))));
        assert!(ev.iter().any(
            |e| matches!(e, SpeechEvent::Failed { error, .. } if error.contains("no memory"))
        ));
        assert!(!s.is_loaded());
        s.shutdown();
    }

    #[test]
    fn no_model_set_is_a_clear_failure() {
        let s = Speech::spawn(
            || Fake::new(Arc::new(Calls::default())),
            SpeechConfig {
                model: None,
                ..cfg()
            },
        );
        s.submit(job(Priority::Voice, 1, 0.0, LanguagePolicy::English));
        let ev = wait_done(&s, 1);
        assert!(ev.iter().any(
            |e| matches!(e, SpeechEvent::Failed { error, .. } if error.contains("no speech model"))
        ));
        s.shutdown();
    }

    #[test]
    fn language_is_detected_per_piece() {
        let calls = Arc::new(Calls::default());
        let f = Fake::new(calls);
        let langs = f.seen_language.clone();
        // the fake says "id" for every piece; a second worker with English probabilities says "en"
        let s = Speech::spawn(move || f, cfg());
        s.submit(job(Priority::Final, 1, 0.0, LanguagePolicy::Auto));
        wait_done(&s, 1);
        assert_eq!(langs.lock().unwrap().clone(), vec![Some("id".to_string())]);
        s.shutdown();
        let calls = Arc::new(Calls::default());
        let mut f = Fake::new(calls);
        f.probs = probs(&[("en", 0.9), ("id", 0.01)]);
        let langs = f.seen_language.clone();
        let s = Speech::spawn(move || f, cfg());
        s.submit(job(Priority::Final, 1, 0.0, LanguagePolicy::AutoIdEn));
        wait_done(&s, 1);
        assert_eq!(langs.lock().unwrap().clone(), vec![Some("en".to_string())]);
        s.shutdown();
    }
    /// Plan-m11 C2: the sound waiting for the model can be read per priority, a job in work is not
    /// counted, and the waiting jobs of one priority can be dropped without touching the others.
    #[test]
    fn waiting_seconds_are_counted_per_priority_and_cancel_drops_them() {
        let calls = Arc::new(Calls::default());
        let mut f = Fake::new(calls);
        f.delay = Duration::from_millis(300);
        let s = Speech::spawn(move || f, cfg());
        // one job keeps the worker busy; the others wait
        s.submit(job(Priority::Final, 1, 0.0, LanguagePolicy::English));
        assert!(wait_for(|| s
            .poll()
            .iter()
            .any(|e| matches!(e, SpeechEvent::Started { .. }))));
        let big = |p, tag| Job {
            audio: vec![tag as f32; 16_000 * 4],
            ..job(p, tag, 0.0, LanguagePolicy::English)
        };
        s.submit(big(Priority::Live, 2));
        s.submit(big(Priority::Live, 3));
        s.submit(big(Priority::Final, 4));
        assert!((s.waiting_secs(Priority::Live) - 8.0).abs() < 1e-6);
        assert!((s.waiting_secs(Priority::Final) - 4.0).abs() < 1e-6);
        assert_eq!(s.waiting_secs(Priority::Voice), 0.0);
        s.cancel_priority(Priority::Live);
        assert!(wait_for(|| s.waiting_secs(Priority::Live) == 0.0));
        let ev = wait_done(&s, 2);
        let cancelled = ev
            .iter()
            .filter(|e| matches!(e, SpeechEvent::Cancelled { .. }))
            .count();
        assert!(cancelled <= 2);
        assert!(wait_for(|| s.waiting_secs(Priority::Final) == 0.0));
        s.shutdown();
    }

    fn wait_for(mut f: impl FnMut() -> bool) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(5) {
            if f() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn preload_loads_the_model_without_a_job() {
        let calls = Arc::new(Calls::default());
        let f = Fake::new(calls.clone());
        let s = Speech::spawn(move || f, cfg());
        assert!(!s.is_loaded());
        s.preload();
        assert!(wait_for(|| s.is_loaded()));
        assert_eq!(calls.loads.load(Ordering::SeqCst), 1);
        s.submit(job(Priority::Live, 1, 0.0, LanguagePolicy::English));
        wait_done(&s, 1);
        assert_eq!(calls.loads.load(Ordering::SeqCst), 1, "loaded once");
        s.shutdown();
    }
}
