//! Capture of one track: a microphone, the loopback of an output device, or a WAV file standing in for a
//! device (`FileSource`, so tests of both milestones need no sound hardware; plan-m10 2.4).
//!
//! Each source runs on its own thread and sends [`Chunk`]s to the mixer. A device that goes away is
//! retried every 2 seconds (the explicit device first, then the Windows default); the mixer fills the
//! silence by the clock, so a lost headset never stops the recording.

use crate::mix::Track;
use crate::wav;
use cpal::traits::{DeviceTrait, StreamTrait};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Samples from a source, in the source's own format.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub track: Track,
    pub rate: u32,
    pub channels: u16,
    pub data: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureEvent {
    /// A device opened (also after a retry). `name` is the device or file name.
    Opened { track: Track, name: String },
    /// The stream broke (headset unplugged, device removed). A retry follows every 2 seconds.
    Lost { track: Track },
    /// Opening failed; sent once per distinct reason.
    OpenFailed { track: Track, reason: String },
    /// A `FileSource` reached its end (the clock goes on and fills silence).
    Ended { track: Track },
}

/// A WAV file in place of a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSource {
    pub path: PathBuf,
    /// Deliver at the speed of the clock (true) or all at once (false).
    pub realtime: bool,
}

/// Where a track comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A device by id; `None` is the Windows default. A microphone for `You`, the loopback of an output
    /// device for `Others`.
    Device(Option<String>),
    File(FileSource),
    /// The track stays silent.
    Off,
}

const RETRY: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);

fn sleep_unless_stopped(total: Duration, stop: &AtomicBool) {
    let t0 = Instant::now();
    while t0.elapsed() < total && !stop.load(Ordering::Relaxed) {
        thread::sleep(POLL);
    }
}

pub(crate) fn spawn(
    track: Track,
    source: Source,
    tx: Sender<Chunk>,
    ev: Sender<CaptureEvent>,
    stop: Arc<AtomicBool>,
) -> Option<JoinHandle<()>> {
    match source {
        Source::Off => None,
        Source::Device(id) => Some(
            thread::Builder::new()
                .name(format!("am-media-{}", track.speaker()))
                .spawn(move || device_loop(track, id, tx, ev, stop))
                .ok()?,
        ),
        Source::File(f) => Some(
            thread::Builder::new()
                .name(format!("am-media-file-{}", track.speaker()))
                .spawn(move || file_loop(track, f, tx, ev, stop))
                .ok()?,
        ),
    }
}

fn device_loop(
    track: Track,
    id: Option<String>,
    tx: Sender<Chunk>,
    ev: Sender<CaptureEvent>,
    stop: Arc<AtomicBool>,
) {
    let loopback = track == Track::Others;
    let mut last_fail: Option<String> = None;
    while !stop.load(Ordering::Relaxed) {
        let lost = Arc::new(AtomicBool::new(false));
        match open(track, loopback, id.as_deref(), tx.clone(), lost.clone()) {
            Ok((stream, name)) => {
                last_fail = None;
                let _ = ev.send(CaptureEvent::Opened { track, name });
                while !stop.load(Ordering::Relaxed) && !lost.load(Ordering::Relaxed) {
                    thread::sleep(POLL);
                }
                drop(stream);
                if lost.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
                    let _ = ev.send(CaptureEvent::Lost { track });
                }
            }
            Err(reason) => {
                if last_fail.as_ref() != Some(&reason) {
                    let _ = ev.send(CaptureEvent::OpenFailed {
                        track,
                        reason: reason.clone(),
                    });
                    last_fail = Some(reason);
                }
            }
        }
        sleep_unless_stopped(RETRY, &stop);
    }
}

fn open(
    track: Track,
    loopback: bool,
    id: Option<&str>,
    tx: Sender<Chunk>,
    lost: Arc<AtomicBool>,
) -> Result<(cpal::Stream, String), String> {
    let dev =
        crate::devices::find(!loopback, id).ok_or_else(|| "no sound device found".to_string())?;
    let name = dev
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_default();
    // Loopback is an input stream opened on an output device (WASAPI); spike-media.md 2.4.
    let cfg = if dev.supports_input() {
        dev.default_input_config()
    } else {
        dev.default_output_config()
    }
    .map_err(|e| e.to_string())?;
    let rate = cfg.sample_rate();
    let channels = cfg.channels();
    let sf = cfg.sample_format();
    let lost_cb = lost.clone();
    // only a stream that cannot go on is "lost"; a buffer under- or overrun (Xrun) or a route change
    // leaves it running (a Bluetooth headset reports an Xrun right after it opens)
    let err = move |e: cpal::Error| {
        use cpal::ErrorKind::*;
        if matches!(
            e.kind(),
            DeviceNotAvailable | HostUnavailable | StreamInvalidated | BackendError
        ) {
            lost_cb.store(true, Ordering::Relaxed);
        }
    };
    macro_rules! build {
        ($t:ty, $conv:expr) => {{
            let tx = tx.clone();
            dev.build_input_stream(
                cfg.clone().into(),
                move |data: &[$t], _: &_| {
                    let conv = $conv;
                    let _ = tx.send(Chunk {
                        track,
                        rate,
                        channels,
                        data: data.iter().map(|s| conv(*s)).collect(),
                    });
                },
                err,
                None,
            )
        }};
    }
    let stream = match sf {
        cpal::SampleFormat::F32 => build!(f32, |x: f32| x),
        cpal::SampleFormat::I16 => build!(i16, |x: i16| x as f32 / 32768.0),
        cpal::SampleFormat::I32 => build!(i32, |x: i32| x as f32 / 2_147_483_648.0),
        other => return Err(format!("sample format {other:?} is not supported")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

fn file_loop(
    track: Track,
    f: FileSource,
    tx: Sender<Chunk>,
    ev: Sender<CaptureEvent>,
    stop: Arc<AtomicBool>,
) {
    let (data, channels, rate) = match wav::read_all(&f.path) {
        Ok(x) => x,
        Err(e) => {
            let _ = ev.send(CaptureEvent::OpenFailed {
                track,
                reason: e.to_string(),
            });
            return;
        }
    };
    let name = f
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let _ = ev.send(CaptureEvent::Opened { track, name });
    let ch = channels.max(1) as usize;
    // 10 ms pieces, like a device callback
    let piece = (rate as usize / 100).max(1) * ch;
    let t0 = Instant::now();
    for (i, c) in data.chunks(piece).enumerate() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if f.realtime {
            let due = Duration::from_millis(10 * i as u64);
            while t0.elapsed() < due && !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(2));
            }
        }
        if tx
            .send(Chunk {
                track,
                rate,
                channels,
                data: c.to_vec(),
            })
            .is_err()
        {
            return;
        }
    }
    let _ = ev.send(CaptureEvent::Ended { track });
}
