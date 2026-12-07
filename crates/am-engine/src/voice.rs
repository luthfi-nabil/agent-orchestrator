//! Voice input in the composer (milestone 10, plan-m10.md 2.10; task M10-B09; criteria F16.8a to
//! F16.8h).
//!
//! A child module of `media.rs` (declared there with `#[path]`): it is part of the app wide
//! [`MediaService`] because there is one microphone and one speech worker per PC. The UI holds the
//! shortcut or the button; this side records the microphone to a draft WAV, and after the stop cuts it
//! at silences and gives the pieces to the speech worker as the first in line (priority `Voice`, ahead
//! of a running final pass). The text goes back to the composer; nothing is sent by itself.
//!
//! ```text
//! VoiceStart -> recording (Recording events, 4 a second) -> VoiceStop -> Loading? -> Text | Nothing | Failed
//!                    |                                    (2 minutes: stops by itself)
//!                    +-> VoiceCancel (Esc): nothing is kept
//! ```
//!
//! The draft is `%TEMP%\AgentMonitor\drafts\voice-<time>.wav`. It is kept for the chip on the message
//! (the composer's copy job moves it into the floor as an `audio` attachment, which the agent is not
//! told about); with no speech found it is deleted.

use super::*;
use crate::api::VoiceEvent;
use am_media::chunker::Chunker;
use am_media::speech::{build_hint, Job, Priority};

/// Shorter than this is a slip of the finger: nothing is transcribed (F16.8h).
pub(super) const MIN_SECONDS: f64 = 0.3;
/// A transcription with no answer from the worker for this long has failed.
const STALL: Duration = Duration::from_secs(120);
/// How often the level goes to the button.
const LEVEL_EVERY: Duration = Duration::from_millis(250);

/// The microphone is being recorded.
pub(super) struct VoiceRun {
    floor: String,
    target: String,
    rec: AudioRecorder,
    path: PathBuf,
    last_emit: Instant,
}

/// What the helper thread made of a stopped recording.
enum Prepared {
    /// Too short, or no speech in it.
    Nothing {
        seconds: u32,
    },
    Failed(String),
    Ready {
        mono: Vec<f32>,
        pieces: Vec<am_media::chunker::Piece>,
        seconds: f64,
    },
}

/// A stopped voice input being finished on a helper thread: the recorder is joined, the WAV read and
/// cut at the silences there (M10-6), so the engine thread never waits for it.
pub(super) struct VoicePrep {
    floor: String,
    target: String,
    path: PathBuf,
    rx: Receiver<Prepared>,
}

/// A stopped voice input whose pieces are with the speech worker.
pub(super) struct VoiceJob {
    floor: String,
    target: String,
    pass: u64,
    rx: Receiver<SpeechEvent>,
    path: PathBuf,
    seconds: f64,
    /// Text of each piece, `None` until it is back.
    texts: Vec<Option<String>>,
    langs: Vec<String>,
    started: Instant,
    last_news: Instant,
    failed: Option<String>,
}

/// `voice-<time>.wav` in the drafts folder; a second one in the same second gets a number.
fn draft_path(dir: &Path) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut p = core_media::voice_draft_path(dir, &stamp);
    let mut n = 2;
    while p.exists() {
        p = core_media::voice_draft_path(dir, &format!("{stamp}-{n}"));
        n += 1;
    }
    p
}

/// The slow half of a voice stop, on a helper thread.
fn prepare(rec: AudioRecorder, path: &Path, vad: crate::media::VadMaker) -> Prepared {
    let summary = rec.stop();
    let seconds = summary.seconds;
    if let Some(e) = summary.write_error {
        return Prepared::Failed(format!("cannot write the draft: {e}"));
    }
    let secs = seconds.round() as u32;
    if seconds < MIN_SECONDS {
        return Prepared::Nothing { seconds: secs };
    }
    let (data, channels, rate) = match am_media::wav::read_all(path) {
        Ok(r) => r,
        Err(e) => return Prepared::Failed(format!("cannot read the draft: {e}")),
    };
    let channels = channels.max(1) as usize;
    let mono: Vec<f32> = data.chunks(channels).map(|f| f[0]).collect();
    if rate != am_media::RATE_SPEECH {
        return Prepared::Failed("the draft has an unexpected sample rate".into());
    }
    let pieces = match Chunker::new(vad()).cut(&mono) {
        Ok(p) => p,
        Err(e) => return Prepared::Failed(format!("cannot cut the sound: {e}")),
    };
    if pieces.is_empty() {
        return Prepared::Nothing { seconds: secs };
    }
    Prepared::Ready {
        mono,
        pieces,
        seconds,
    }
}

impl MediaService {
    /// The voice events since the last call, with the floor each belongs to.
    pub fn take_voice_events(&mut self) -> Vec<(String, VoiceEvent)> {
        std::mem::take(&mut self.voice_out)
    }

    /// Is the microphone busy with a voice input now (recording)?
    pub fn voice_recording(&self) -> bool {
        self.voice.is_some()
    }

    fn voice_say(&mut self, floor: &str, e: VoiceEvent) {
        self.voice_out.push((floor.to_owned(), e));
    }

    fn voice_fail(&mut self, floor: &str, reason: impl Into<String>) {
        self.voice_say(
            floor,
            VoiceEvent::Failed {
                reason: reason.into(),
            },
        );
    }

    /// `VoiceStart`: record the microphone into a draft file (F16.8a, F16.8b, F16.8g).
    pub fn voice_start(&mut self, floor: &str, target: String) {
        if self.voice.is_some() {
            return self.voice_fail(floor, "a voice input is already being recorded");
        }
        if let Some(c) = self
            .claim
            .as_ref()
            .filter(|c| matches!(c.phase, Phase::Recording | Phase::Finishing))
        {
            let why = format!("recording a meeting ({})", c.tab);
            return self.voice_fail(floor, why);
        }
        if !self.voice_prep.is_empty() {
            return self.voice_fail(floor, "the last voice input is still being finished");
        }
        let model = self.settings.speech_model.clone();
        if self.model_path(&model).is_none() {
            return self.voice_fail(floor, "no speech model: download one in the settings");
        }
        // the level test of the settings screen holds the microphone too
        self.test_off();
        let dir = crate::composer::drafts_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return self.voice_fail(floor, format!("cannot write the draft: {e}"));
        }
        let path = draft_path(&dir);
        let rec = AudioRecorder::start(AudioConfig {
            wav_path: Some(path.clone()),
            mic: self.mic_source(),
            loopback: Source::Off,
            ..Default::default()
        });
        match rec {
            Ok(rec) => {
                self.voice = Some(VoiceRun {
                    floor: floor.to_owned(),
                    target,
                    rec,
                    path,
                    last_emit: Instant::now(),
                });
                self.voice_say(
                    floor,
                    VoiceEvent::Recording {
                        level: 0,
                        seconds: 0,
                    },
                );
            }
            Err(e) => self.voice_fail(floor, format!("cannot open the microphone: {e}")),
        }
    }

    /// `VoiceCancel` (Esc): what was said is thrown away, no text and no file (F16.8f).
    pub fn voice_cancel(&mut self) {
        let Some(run) = self.voice.take() else { return };
        // the recorder's threads are joined off the engine thread
        std::thread::spawn(move || {
            let _ = run.rec.stop();
            let _ = std::fs::remove_file(&run.path);
        });
    }

    /// `VoiceStop`: the recording ends and is transcribed (F16.8a, F16.8c, F16.8h). The slow work
    /// (joining the recorder, reading the WAV, loading the voice detector, cutting) runs on a helper
    /// thread; `voice_tick` hands the pieces to the speech worker when it is done.
    pub fn voice_stop(&mut self) {
        let Some(run) = self.voice.take() else { return };
        let VoiceRun {
            floor,
            target,
            rec,
            path,
            ..
        } = run;
        let vad = self.vad_maker();
        let (tx, rx) = channel();
        let draft = path.clone();
        std::thread::Builder::new()
            .name("am-voice-prep".into())
            .spawn(move || {
                let _ = tx.send(prepare(rec, &draft, vad));
            })
            .map(|_| ())
            .unwrap_or_else(|e| {
                self.voice_fail(&floor, format!("cannot finish the recording: {e}"));
            });
        self.voice_prep.push(VoicePrep {
            floor,
            target,
            path,
            rx,
        });
    }

    /// The helper threads' answers: failures and silence are told, speech goes to the worker.
    fn voice_prep_step(&mut self) {
        let mut preps = std::mem::take(&mut self.voice_prep);
        preps.retain_mut(|p| match p.rx.try_recv() {
            Ok(r) => {
                self.voice_prepared(p, r);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => {
                self.voice_fail(&p.floor.clone(), "the voice input stopped unexpectedly");
                false
            }
        });
        preps.append(&mut self.voice_prep);
        self.voice_prep = preps;
    }

    fn voice_prepared(&mut self, p: &VoicePrep, r: Prepared) {
        let floor = p.floor.clone();
        let (mono, pieces, seconds) = match r {
            Prepared::Nothing { seconds } => {
                let _ = std::fs::remove_file(&p.path);
                return self.voice_say(&floor, VoiceEvent::Nothing { seconds });
            }
            Prepared::Failed(e) => return self.voice_fail(&floor, e),
            Prepared::Ready {
                mono,
                pieces,
                seconds,
            } => (mono, pieces, seconds),
        };
        let model = self.settings.speech_model.clone();
        let ticket = match self.start_pass(&model) {
            Ok(t) => t,
            Err(e) => return self.voice_fail(&floor, e),
        };
        if !ticket.speech.is_loaded() {
            self.voice_say(&floor, VoiceEvent::Loading);
        }
        let policy = crate::media::policy(self.settings.language);
        let hint = build_hint(&self.settings.hint_words, &[]);
        for (i, pc) in pieces.iter().enumerate() {
            ticket.speech.submit(Job {
                priority: Priority::Voice,
                audio: mono[pc.start..pc.end].to_vec(),
                offset_secs: pc.start_secs(),
                language: policy,
                hint: hint.clone(),
                tag: (ticket.id << 32) | i as u64,
            });
        }
        self.voice_jobs.push(VoiceJob {
            floor,
            target: p.target.clone(),
            pass: ticket.id,
            rx: ticket.events,
            path: p.path.clone(),
            seconds,
            texts: vec![None; pieces.len()],
            langs: vec![],
            started: Instant::now(),
            last_news: Instant::now(),
            failed: None,
        });
    }

    /// Called from `tick`: the level and the limit of a recording, the answers of the worker.
    pub(super) fn voice_tick(&mut self) {
        let max = u64::from(self.settings.voice_max_seconds.max(1));
        let mut stop = false;
        let mut news = None;
        if let Some(run) = &mut self.voice {
            let elapsed = run.rec.elapsed();
            if elapsed.as_secs() >= max {
                stop = true; // F16.8h: at the longest time it stops and is transcribed
            } else if run.last_emit.elapsed() >= LEVEL_EVERY {
                run.last_emit = Instant::now();
                news = Some((
                    run.floor.clone(),
                    VoiceEvent::Recording {
                        level: level(run.rec.take_levels().you),
                        seconds: elapsed.as_secs() as u32,
                    },
                ));
            }
        }
        if let Some((f, e)) = news {
            self.voice_say(&f, e);
        }
        if stop {
            self.voice_stop();
        }
        self.voice_prep_step();
        let mut jobs = std::mem::take(&mut self.voice_jobs);
        jobs.retain_mut(|j| !self.voice_job_step(j));
        // a job added while we worked (none today) is kept
        jobs.append(&mut self.voice_jobs);
        self.voice_jobs = jobs;
    }

    /// Reads the worker's answers for one job; true when the job is over.
    fn voice_job_step(&mut self, j: &mut VoiceJob) -> bool {
        while let Ok(ev) = j.rx.try_recv() {
            j.last_news = Instant::now();
            match ev {
                SpeechEvent::Done {
                    tag,
                    segments,
                    language,
                    ..
                } => {
                    let text: Vec<&str> = segments.iter().map(|s| s.text.trim()).collect();
                    let i = (tag & 0xffff_ffff) as usize;
                    if let Some(slot) = j.texts.get_mut(i) {
                        *slot = Some(text.join(" ").trim().to_owned());
                    }
                    if !language.is_empty() && !j.langs.contains(&language) {
                        j.langs.push(language);
                    }
                }
                SpeechEvent::Failed { error, .. } => j.failed = Some(error),
                SpeechEvent::Cancelled { tag, .. } => {
                    if let Some(slot) = j.texts.get_mut((tag & 0xffff_ffff) as usize) {
                        *slot = Some(String::new());
                    }
                }
                _ => {}
            }
        }
        if j.failed.is_none() && j.last_news.elapsed() >= STALL {
            j.failed = Some("the speech model gave no answer".into());
        }
        let all_back = j.texts.iter().all(|t| t.is_some());
        if j.failed.is_none() && !all_back {
            return false;
        }
        self.end_pass(j.pass);
        if let Some(e) = j.failed.take() {
            // the draft stays: the words may still be wanted from the file
            self.voice_fail(&j.floor.clone(), format!("could not transcribe: {e}"));
            return true;
        }
        let text = j
            .texts
            .iter()
            .flatten()
            .filter(|t| !t.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        let secs = j.seconds.round() as u32;
        if text.is_empty() {
            let _ = std::fs::remove_file(&j.path);
            self.voice_say(&j.floor.clone(), VoiceEvent::Nothing { seconds: secs });
            return true;
        }
        let langs = j.langs.join(", ");
        let ms = j.started.elapsed().as_millis() as u64;
        self.logs.push((
            Some(j.floor.clone()),
            EventKind::VoiceInput,
            // the words themselves are not logged (F18.10b)
            json!({ "seconds": secs, "chars": text.chars().count(), "language": langs, "ms": ms }),
        ));
        let size = std::fs::metadata(&j.path).map(|m| m.len()).unwrap_or(0);
        self.voice_say(
            &j.floor.clone(),
            VoiceEvent::Text {
                target: j.target.clone(),
                text,
                audio: j.path.clone(),
                size,
                seconds: secs,
                langs,
            },
        );
        true
    }

    /// The app is closing: a recording is dropped and its draft removed.
    pub(super) fn voice_shutdown(&mut self) {
        self.voice_cancel();
    }
}
