//! The audio recorder: two sources, one clock, one writer (plan-m10 2.4, M10-B03).
//!
//! `AudioRecorder::start` opens the sources and a mixer thread. The mixer thread owns the [`Mixer`] and the
//! WAV writer: it takes chunks from the sources, writes `audio.wav` (16 kHz, 2 channels: left is the
//! microphone, right is the system audio), flushes the file every 2 seconds, keeps the levels for the
//! meters, hands out the live tap and, in video mode, the 48 kHz sound for the MP4 pieces.

use crate::capture::{self, CaptureEvent, Chunk};
use crate::mix::{GapMark, Levels, Mixer, MixerConfig, TapPiece, Track};
use crate::wav::WavAppender;
use crate::{MediaError, Result, RATE_SPEECH};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub use crate::capture::{FileSource, Source};

#[derive(Debug, Clone)]
pub struct AudioConfig {
    /// `audio.wav`. `None` records nothing to disk: the sound test of the settings screen (meters only).
    pub wav_path: Option<PathBuf>,
    /// The microphone (`You`).
    pub mic: Source,
    /// The system audio (`Others`).
    pub loopback: Source,
    /// How often the file header is made right (2 s in the plan).
    pub flush_every: Duration,
    /// Also produce the 48 kHz stereo sound for the video pieces ([`AudioRecorder::take_video_audio`]).
    pub video_mix: bool,
    /// Also produce [`TapPiece`]s of 0.5 s ([`AudioRecorder::take_tap`]).
    pub tap: bool,
    pub mixer: MixerConfig,
}

impl Default for AudioConfig {
    fn default() -> Self {
        AudioConfig {
            wav_path: None,
            mic: Source::Device(None),
            loopback: Source::Device(None),
            flush_every: Duration::from_secs(2),
            video_mix: false,
            tap: false,
            mixer: MixerConfig::default(),
        }
    }
}

/// Things the engine shows or records in `meeting.json`.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioEvent {
    Opened {
        track: Track,
        name: String,
    },
    /// A device went away; the gap is silence and is noted in the summary.
    DeviceLost {
        track: Track,
    },
    OpenFailed {
        track: Track,
        reason: String,
    },
    SourceEnded {
        track: Track,
    },
    /// "No sound from the microphone": a track silent for 30 s while the other is not.
    SilentTrack {
        track: Track,
    },
    /// The file could not be written (disk full ...). The recording stops.
    WriteFailed {
        reason: String,
    },
}

/// A stretch the user had the microphone muted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MuteMark {
    pub start_secs: f64,
    pub end_secs: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioSummary {
    pub wav_path: Option<PathBuf>,
    pub seconds: f64,
    pub gaps: Vec<GapMark>,
    pub mutes: Vec<MuteMark>,
    /// Samples dropped because a device clock ran ahead (per track, 16 kHz).
    pub dropped: [u64; 2],
    /// The writer failed; the file holds what was flushed before.
    pub write_error: Option<String>,
}

#[derive(Default)]
struct Shared {
    levels: Mutex<Levels>,
    seconds: Mutex<f64>,
    muted: AtomicBool,
}

pub struct AudioRecorder {
    stop: Arc<AtomicBool>,
    shared: Arc<Shared>,
    events: Mutex<Receiver<AudioEvent>>,
    tap: Mutex<Option<Receiver<TapPiece>>>,
    video: Mutex<Option<Receiver<Vec<u8>>>>,
    started: Instant,
    join: Option<JoinHandle<AudioSummary>>,
    sources: Vec<JoinHandle<()>>,
}

impl AudioRecorder {
    pub fn start(cfg: AudioConfig) -> Result<AudioRecorder> {
        let writer = match &cfg.wav_path {
            Some(p) => Some(WavAppender::create(p, 2, RATE_SPEECH)?),
            None => None,
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stop_sources = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared::default());
        let (tx, rx) = mpsc::channel::<Chunk>();
        let (cev_tx, cev_rx) = mpsc::channel::<CaptureEvent>();
        let (ev_tx, ev_rx) = mpsc::channel::<AudioEvent>();
        let (tap_tx, tap_rx) = mpsc::channel::<TapPiece>();
        let (vid_tx, vid_rx) = mpsc::channel::<Vec<u8>>();
        let started = Instant::now();

        let mut sources = Vec::new();
        for (track, src) in [
            (Track::You, cfg.mic.clone()),
            (Track::Others, cfg.loopback.clone()),
        ] {
            if let Some(h) =
                capture::spawn(track, src, tx.clone(), cev_tx.clone(), stop_sources.clone())
            {
                sources.push(h);
            }
        }
        drop(tx);
        drop(cev_tx);

        let mixer_cfg = MixerConfig {
            video_lane: cfg.video_mix,
            ..cfg.mixer
        };
        let job = MixerJob {
            mixer: Mixer::new(mixer_cfg),
            writer,
            wav_path: cfg.wav_path.clone(),
            flush_every: cfg.flush_every,
            rx,
            cev_rx,
            ev_tx,
            tap_tx: cfg.tap.then_some(tap_tx),
            vid_tx: cfg.video_mix.then_some(vid_tx),
            stop: stop.clone(),
            stop_sources,
            shared: shared.clone(),
            started,
        };
        let join = thread::Builder::new()
            .name("am-media-mixer".into())
            .spawn(move || job.run())
            .map_err(|e| MediaError::Io(e.to_string()))?;
        Ok(AudioRecorder {
            stop,
            shared,
            events: Mutex::new(ev_rx),
            tap: Mutex::new(cfg.tap.then_some(tap_rx)),
            video: Mutex::new(cfg.video_mix.then_some(vid_rx)),
            started,
            join: Some(join),
            sources,
        })
    }

    /// Seconds since the clock started.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// The clock's start. The video thread uses it to line picture and sound up.
    pub fn started_at(&self) -> Instant {
        self.started
    }

    /// Levels since the last call (peak, 0.0 to 1.0); the mixer thread publishes them four times a second.
    pub fn take_levels(&self) -> Levels {
        std::mem::take(&mut *self.shared.levels.lock().unwrap())
    }

    /// Seconds of sound written to the file so far.
    pub fn written_seconds(&self) -> f64 {
        *self.shared.seconds.lock().unwrap()
    }

    pub fn set_mic_muted(&self, muted: bool) {
        self.shared.muted.store(muted, Ordering::Relaxed);
    }

    /// Events since the last call.
    pub fn poll_events(&self) -> Vec<AudioEvent> {
        self.events.lock().unwrap().try_iter().collect()
    }

    /// The live tap (once): both tracks in pieces of 0.5 s, 16 kHz mono. `None` when it was not asked for
    /// or was taken already.
    pub fn take_tap(&self) -> Option<Receiver<TapPiece>> {
        self.tap.lock().unwrap().take()
    }

    /// The mixed 48 kHz stereo 16-bit little-endian sound for the video pieces (once).
    pub fn take_video_audio(&self) -> Option<Receiver<Vec<u8>>> {
        self.video.lock().unwrap().take()
    }

    /// Ends the recording: drains what is due, finishes the file, returns the summary.
    pub fn stop(mut self) -> AudioSummary {
        self.stop.store(true, Ordering::Relaxed);
        let summary = self.join.take().map(|j| j.join()).and_then(|r| r.ok());
        for s in self.sources.drain(..) {
            let _ = s.join();
        }
        summary.unwrap_or(AudioSummary {
            wav_path: None,
            seconds: 0.0,
            gaps: vec![],
            mutes: vec![],
            dropped: [0, 0],
            write_error: Some("the sound thread stopped unexpectedly".into()),
        })
    }
}

impl Drop for AudioRecorder {
    fn drop(&mut self) {
        // a recorder dropped without `stop` still ends its threads and finishes the file
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        for s in self.sources.drain(..) {
            let _ = s.join();
        }
    }
}

struct MixerJob {
    mixer: Mixer,
    writer: Option<WavAppender>,
    wav_path: Option<PathBuf>,
    flush_every: Duration,
    rx: Receiver<Chunk>,
    cev_rx: Receiver<CaptureEvent>,
    ev_tx: Sender<AudioEvent>,
    tap_tx: Option<Sender<TapPiece>>,
    vid_tx: Option<Sender<Vec<u8>>>,
    stop: Arc<AtomicBool>,
    stop_sources: Arc<AtomicBool>,
    shared: Arc<Shared>,
    started: Instant,
}

impl MixerJob {
    fn run(mut self) -> AudioSummary {
        let mut last_flush = Instant::now();
        let mut last_levels = Instant::now();
        let mut hinted: [bool; 2] = [false, false];
        let mut write_error: Option<String> = None;
        let mut muted_now = false;
        let mut mute_start = 0.0;
        let mut mutes: Vec<MuteMark> = Vec::new();
        loop {
            let stopping = self.stop.load(Ordering::Relaxed);
            if stopping {
                self.stop_sources.store(true, Ordering::Relaxed);
            }
            match self.rx.recv_timeout(Duration::from_millis(20)) {
                Ok(c) => self.mixer.push(c.track, c.rate, c.channels, &c.data),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    // no sources at all (or all ended): the clock still runs
                    if !stopping {
                        thread::sleep(Duration::from_millis(20));
                    }
                }
            }
            while let Ok(c) = self.rx.try_recv() {
                self.mixer.push(c.track, c.rate, c.channels, &c.data);
            }
            for e in self.cev_rx.try_iter() {
                let _ = self.ev_tx.send(match e {
                    CaptureEvent::Opened { track, name } => AudioEvent::Opened { track, name },
                    CaptureEvent::Lost { track } => AudioEvent::DeviceLost { track },
                    CaptureEvent::OpenFailed { track, reason } => {
                        AudioEvent::OpenFailed { track, reason }
                    }
                    CaptureEvent::Ended { track } => AudioEvent::SourceEnded { track },
                });
            }
            let want_mute = self.shared.muted.load(Ordering::Relaxed);
            if want_mute != muted_now {
                let at = self.started.elapsed().as_secs_f64();
                if want_mute {
                    mute_start = at;
                } else {
                    mutes.push(MuteMark {
                        start_secs: mute_start,
                        end_secs: at,
                    });
                }
                muted_now = want_mute;
                self.mixer.set_muted(want_mute);
            }
            let now = self.started.elapsed();
            let adv = self.mixer.advance(now, stopping);
            if write_error.is_none() {
                if let Some(w) = self.writer.as_mut() {
                    if let Err(e) = w.write_f32(&adv.speech) {
                        write_error = Some(e.to_string());
                    } else if last_flush.elapsed() >= self.flush_every {
                        if let Err(e) = w.flush() {
                            write_error = Some(e.to_string());
                        }
                        last_flush = Instant::now();
                    }
                    if let Some(e) = &write_error {
                        let _ = self
                            .ev_tx
                            .send(AudioEvent::WriteFailed { reason: e.clone() });
                        self.stop.store(true, Ordering::Relaxed);
                    }
                }
            }
            if let Some(tx) = &self.vid_tx {
                if !adv.video.is_empty() {
                    let mut bytes = Vec::with_capacity(adv.video.len() * 2);
                    for s in &adv.video {
                        bytes.extend_from_slice(
                            &((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes(),
                        );
                    }
                    let _ = tx.send(bytes);
                }
            }
            let pieces = self.mixer.take_tap();
            if let Some(tx) = &self.tap_tx {
                for p in pieces {
                    let _ = tx.send(p);
                }
            }
            if last_levels.elapsed() >= Duration::from_millis(250) || stopping {
                let l = self.mixer.take_levels();
                let mut g = self.shared.levels.lock().unwrap();
                g.you = g.you.max(l.you);
                g.others = g.others.max(l.others);
                *self.shared.seconds.lock().unwrap() = self.mixer.seconds();
                last_levels = Instant::now();
                for (i, t) in Track::BOTH.iter().enumerate() {
                    let silent = self.mixer.silent_hint() == Some(*t);
                    if silent && !hinted[i] {
                        let _ = self.ev_tx.send(AudioEvent::SilentTrack { track: *t });
                    }
                    hinted[i] = silent;
                }
            }
            if stopping {
                break;
            }
        }
        if muted_now {
            mutes.push(MuteMark {
                start_secs: mute_start,
                end_secs: self.started.elapsed().as_secs_f64(),
            });
        }
        let seconds = self.mixer.seconds();
        if let Some(w) = self.writer.take() {
            if let Err(e) = w.finish() {
                write_error.get_or_insert(e.to_string());
            }
        }
        AudioSummary {
            wav_path: self.wav_path.clone(),
            seconds,
            gaps: self.mixer.gaps().to_vec(),
            mutes,
            dropped: [
                self.mixer.dropped(Track::You),
                self.mixer.dropped(Track::Others),
            ],
            write_error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav;
    use std::path::Path;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-media-audio-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&d);
        d
    }

    fn write_tone(path: &Path, rate: u32, channels: u16, secs: f64, amp: f32) {
        let mut w = WavAppender::create(path, channels, rate).unwrap();
        let n = (rate as f64 * secs) as usize;
        let mut s = Vec::new();
        for i in 0..n {
            let v = (i as f32 * 0.25).sin() * amp;
            for _ in 0..channels {
                s.push(v);
            }
        }
        w.write_f32(&s).unwrap();
        w.finish().unwrap();
    }

    /// F18.1b, F18.1c on files: mic file on the left, "system" file on the right, the full length.
    #[test]
    fn two_file_sources_become_left_and_right_of_audio_wav() {
        let mic = tmp("mic.wav");
        let sys = tmp("sys.wav");
        let out = tmp("audio.wav");
        write_tone(&mic, 48_000, 1, 1.0, 0.6);
        write_tone(&sys, 44_100, 2, 0.5, 0.3); // shorter: the rest of the track must be silence
        let rec = AudioRecorder::start(AudioConfig {
            wav_path: Some(out.clone()),
            mic: Source::File(FileSource {
                path: mic.clone(),
                realtime: true,
            }),
            loopback: Source::File(FileSource {
                path: sys.clone(),
                realtime: true,
            }),
            tap: true,
            ..Default::default()
        })
        .unwrap();
        let tap = rec.take_tap().unwrap();
        assert!(rec.take_tap().is_none());
        std::thread::sleep(Duration::from_millis(2300));
        let levels = rec.take_levels();
        assert!(levels.you > 0.3, "{levels:?}");
        let events = rec.poll_events();
        assert!(
            events.iter().any(|e| matches!(
                e,
                AudioEvent::Opened {
                    track: Track::You,
                    ..
                }
            )),
            "{events:?}"
        );
        assert!(
            events.iter().any(|e| matches!(
                e,
                AudioEvent::SourceEnded {
                    track: Track::Others
                }
            )),
            "{events:?}"
        );
        let sum = rec.stop();
        assert!(sum.write_error.is_none());
        assert!(sum.seconds >= 2.2 && sum.seconds < 2.6, "{}", sum.seconds);
        let (data, ch, rate) = wav::read_all(&out).unwrap();
        assert_eq!((ch, rate), (2, 16_000));
        let frames = data.len() / 2;
        assert!((frames as f64 / 16_000.0 - sum.seconds).abs() < 0.01);
        let at = |s: f64| (s * 16_000.0) as usize * 2;
        // 0.2 to 0.4 s: both tracks have sound
        let a = &data[at(0.2)..at(0.4)];
        assert!(a.chunks(2).any(|f| f[0].abs() > 0.3) && a.chunks(2).any(|f| f[1].abs() > 0.1));
        // 1.4 to 2.0 s: the mic file ended at 1.0, the system file at 0.5: silence on both
        let b = &data[at(1.4)..at(2.0)];
        assert!(b.iter().all(|s| s.abs() < 1e-4));
        // 0.7 to 0.9 s: mic only
        let c = &data[at(0.7)..at(0.9)];
        assert!(c.chunks(2).any(|f| f[0].abs() > 0.3));
        assert!(c.chunks(2).all(|f| f[1].abs() < 1e-4));
        // the tap got pieces of 0.5 s for both tracks
        let pieces: Vec<TapPiece> = tap.try_iter().collect();
        assert!(pieces
            .iter()
            .any(|p| p.track == Track::You && p.samples.len() == 8000));
        assert!(pieces.iter().any(|p| p.track == Track::Others));
        for p in [mic, sys, out] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn video_mix_gives_48k_stereo_bytes() {
        let mic = tmp("vmic.wav");
        write_tone(&mic, 16_000, 1, 1.0, 0.5);
        let rec = AudioRecorder::start(AudioConfig {
            wav_path: None,
            mic: Source::File(FileSource {
                path: mic.clone(),
                realtime: true,
            }),
            loopback: Source::Off,
            video_mix: true,
            ..Default::default()
        })
        .unwrap();
        let rx = rec.take_video_audio().unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let sum = rec.stop();
        let bytes: usize = rx.try_iter().map(|b| b.len()).sum();
        // 4 bytes per stereo frame at 48 kHz
        let frames = bytes / 4;
        assert!(
            (frames as f64 / 48_000.0 - sum.seconds).abs() < 0.02,
            "{frames} {}",
            sum.seconds
        );
        let _ = std::fs::remove_file(&mic);
    }

    #[test]
    fn mute_is_marked_and_writes_silence() {
        let mic = tmp("mmic.wav");
        let out = tmp("maudio.wav");
        write_tone(&mic, 16_000, 1, 2.5, 0.5);
        let rec = AudioRecorder::start(AudioConfig {
            wav_path: Some(out.clone()),
            mic: Source::File(FileSource {
                path: mic.clone(),
                realtime: true,
            }),
            loopback: Source::Off,
            ..Default::default()
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(700));
        rec.set_mic_muted(true);
        std::thread::sleep(Duration::from_millis(900));
        rec.set_mic_muted(false);
        std::thread::sleep(Duration::from_millis(700));
        let sum = rec.stop();
        assert_eq!(sum.mutes.len(), 1);
        let m = sum.mutes[0];
        assert!(
            m.start_secs > 0.6 && m.end_secs - m.start_secs > 0.8,
            "{m:?}"
        );
        let (data, _, _) = wav::read_all(&out).unwrap();
        let at = |s: f64| (s * 16_000.0) as usize * 2;
        let mid = &data[at(m.start_secs + 0.5)..at(m.end_secs - 0.1)];
        assert!(mid.chunks(2).all(|f| f[0].abs() < 1e-4));
        let _ = std::fs::remove_file(&mic);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_reported_and_the_clock_goes_on() {
        let out = tmp("ok.wav");
        let rec = AudioRecorder::start(AudioConfig {
            wav_path: Some(out.clone()),
            mic: Source::File(FileSource {
                path: tmp("missing.wav"),
                realtime: false,
            }),
            loopback: Source::Off,
            ..Default::default()
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        let events = rec.poll_events();
        assert!(
            events.iter().any(|e| matches!(
                e,
                AudioEvent::OpenFailed {
                    track: Track::You,
                    ..
                }
            )),
            "{events:?}"
        );
        let sum = rec.stop();
        assert!(sum.seconds > 0.9);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn dropped_recorder_still_finishes_the_file() {
        let out = tmp("drop.wav");
        {
            let _rec = AudioRecorder::start(AudioConfig {
                wav_path: Some(out.clone()),
                mic: Source::Off,
                loopback: Source::Off,
                ..Default::default()
            })
            .unwrap();
            std::thread::sleep(Duration::from_millis(900));
        }
        let r = hound::WavReader::open(&out).unwrap();
        assert!(r.duration() > 8_000);
        let _ = std::fs::remove_file(&out);
    }
}
