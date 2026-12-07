//! Picture: a screen or a window to MP4 pieces with the mixed sound (plan-m10 2.5, M10-B04).
//!
//! The parts that decide things are pure and tested without a screen: [`fit_size`], [`bitrate`],
//! [`PieceClock`], [`AudioRouter`] (which audio goes to which piece) and [`Watchdog`] (a window that
//! gives no picture). The capture itself is the Windows Graphics Capture (`windows-capture`), in
//! `cfg(windows)` code at the end of this file.
//!
//! Measured in the spike (spike-media.md 2.5): an encoder switch every piece stalled the picture for 0.4
//! to 0.9 s. The next encoder is therefore built ahead of the switch on its own thread and the old one is
//! finished on another, so the capture callback never waits for either. A window that is minimized gives
//! no frames: the watchdog reports it after a few seconds.

use crate::screen::CaptureTarget;
use crate::{MediaError, Result};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// "Same as the source", 1080p or 720p (a larger source is scaled down; a smaller one is not scaled up).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Source,
    P1080,
    P720,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Low,
    Normal,
    High,
}

fn even(v: u32) -> u32 {
    (v & !1).max(2)
}

/// Size of the written picture for a source size. Keeps the aspect ratio, both sides even (H.264).
pub fn fit_size(src_w: u32, src_h: u32, res: Resolution) -> (u32, u32) {
    let limit = match res {
        Resolution::Source => return (even(src_w), even(src_h)),
        Resolution::P1080 => 1080,
        Resolution::P720 => 720,
    };
    if src_h <= limit {
        return (even(src_w), even(src_h));
    }
    let w = (src_w as f64 * limit as f64 / src_h as f64).round() as u32;
    (even(w), even(limit))
}

/// Bits per second from the picture size, the rate and the quality setting.
pub fn bitrate(w: u32, h: u32, fps: u32, q: Quality) -> u32 {
    let bits_per_pixel = match q {
        Quality::Low => 0.05,
        Quality::Normal => 0.08,
        Quality::High => 0.14,
    };
    let b = w as f64 * h as f64 * fps.max(1) as f64 * bits_per_pixel;
    b.clamp(500_000.0, 40_000_000.0) as u32
}

/// `video-001.mp4`, `video-002.mp4` ...
pub fn piece_path(dir: &Path, n: u32) -> PathBuf {
    dir.join(format!("video-{n:03}.mp4"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceAction {
    Continue,
    /// Start building the next encoder now.
    Prepare,
    /// Switch at the next picture.
    Switch,
}

/// When a piece ends (10 minutes in the plan) and when to start getting the next encoder ready.
#[derive(Debug, Clone, Copy)]
pub struct PieceClock {
    pub piece: Duration,
    pub prepare_ahead: Duration,
}

impl PieceClock {
    pub fn action(&self, elapsed_in_piece: Duration) -> PieceAction {
        if elapsed_in_piece >= self.piece {
            PieceAction::Switch
        } else if elapsed_in_piece + self.prepare_ahead >= self.piece {
            PieceAction::Prepare
        } else {
            PieceAction::Continue
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dest {
    /// The piece that is being closed (its last audio is still arriving).
    Closing,
    Current,
}

/// Decides which piece gets which audio. The mixer hands out the sound of the clock a little late (its
/// lag), so at a piece switch the end of the old piece's sound arrives after the switch. Positions are
/// counted in stereo frames of 48 kHz since the recording began; each frame is 4 bytes (16-bit stereo).
#[derive(Debug, Clone)]
pub struct AudioRouter {
    pos: u64,
    cur_from: u64,
    closing_until: Option<u64>,
}

impl AudioRouter {
    /// Audio before `first_from` (the position of the first picture) is thrown away.
    pub fn new(first_from: u64) -> Self {
        AudioRouter {
            pos: 0,
            cur_from: first_from,
            closing_until: None,
        }
    }

    /// Frames received so far.
    pub fn position(&self) -> u64 {
        self.pos
    }

    /// The current piece ends at `at` and the next starts there. Returns true when the old piece has all
    /// its audio already (it can be finished now).
    pub fn switch(&mut self, at: u64) -> bool {
        if at <= self.pos {
            self.closing_until = None;
            self.cur_from = at;
            true
        } else {
            self.closing_until = Some(at);
            self.cur_from = at;
            false
        }
    }

    /// True while the old piece still waits for its last audio.
    pub fn closing(&self) -> bool {
        self.closing_until.is_some()
    }

    /// A buffer of 16-bit stereo 48 kHz sound. Returns the parts and where each goes.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<(Dest, Vec<u8>)> {
        let frames = (bytes.len() / 4) as u64;
        let start = self.pos;
        let end = start + frames;
        self.pos = end;
        let mut out = Vec::new();
        let slice = |from: u64, to: u64| {
            bytes[((from - start) * 4) as usize..((to - start) * 4) as usize].to_vec()
        };
        if let Some(until) = self.closing_until {
            let close_end = end.min(until);
            if close_end > start {
                out.push((Dest::Closing, slice(start, close_end)));
            }
            if end >= until {
                self.closing_until = None;
            }
        }
        let cur_start = start.max(self.cur_from);
        if end > cur_start {
            out.push((Dest::Current, slice(cur_start, end)));
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchEvent {
    /// No picture at all since the start: the window is minimized or hidden.
    NoPicture,
    /// Pictures stopped for a while (a window minimized during the recording).
    Stalled,
    /// Pictures came back after a stall.
    Resumed,
}

/// Judges the gaps between pictures. Time is seconds since the capture started.
#[derive(Debug, Clone)]
pub struct Watchdog {
    pub first_timeout: f64,
    pub stall_timeout: f64,
    no_picture_sent: bool,
    stalled: bool,
}

impl Watchdog {
    pub fn new(first_timeout: Duration, stall_timeout: Duration) -> Self {
        Watchdog {
            first_timeout: first_timeout.as_secs_f64(),
            stall_timeout: stall_timeout.as_secs_f64(),
            no_picture_sent: false,
            stalled: false,
        }
    }

    /// `last_frame` is the time of the newest picture, if any.
    pub fn check(&mut self, now: f64, last_frame: Option<f64>) -> Option<WatchEvent> {
        match last_frame {
            None => {
                if now >= self.first_timeout && !self.no_picture_sent {
                    self.no_picture_sent = true;
                    return Some(WatchEvent::NoPicture);
                }
                None
            }
            Some(last) => {
                if now - last >= self.stall_timeout {
                    if !self.stalled {
                        self.stalled = true;
                        return Some(WatchEvent::Stalled);
                    }
                } else if self.stalled {
                    self.stalled = false;
                    return Some(WatchEvent::Resumed);
                }
                None
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoEvent {
    /// First picture arrived. `width` and `height` are the size written.
    Started {
        source_width: u32,
        source_height: u32,
        width: u32,
        height: u32,
    },
    PieceStarted {
        n: u32,
        path: PathBuf,
    },
    PieceFinished {
        n: u32,
        path: PathBuf,
    },
    /// No picture in the first seconds: "this window gives no picture". The caller stops the video.
    NoPicture,
    Stalled,
    Resumed,
    /// The window was closed or the display went away: "video stopped". The sound goes on.
    Closed,
    Error(String),
}

#[derive(Debug)]
pub struct VideoConfig {
    pub target: CaptureTarget,
    /// The meeting folder; pieces are `video-NNN.mp4` in it.
    pub dir: PathBuf,
    pub resolution: Resolution,
    /// 15 or 30.
    pub fps: u32,
    pub quality: Quality,
    pub piece: Duration,
    pub prepare_ahead: Duration,
    /// The 48 kHz 16-bit stereo sound from `AudioRecorder::take_video_audio`; `None` writes pieces with
    /// no sound track.
    pub audio: Option<Receiver<Vec<u8>>>,
    /// How long after the start `audio` position 0 lies before the clock of the recording: the clock time
    /// of the capture start minus the recorder's start. Pass `recorder.elapsed()` taken just before
    /// `VideoRecorder::start`.
    pub clock_offset: Duration,
    pub cursor: bool,
    pub no_picture_after: Duration,
    pub stall_after: Duration,
}

impl VideoConfig {
    pub fn new(target: CaptureTarget, dir: PathBuf) -> Self {
        VideoConfig {
            target,
            dir,
            resolution: Resolution::Source,
            fps: 15,
            quality: Quality::Normal,
            piece: Duration::from_secs(600),
            prepare_ahead: Duration::from_secs(15),
            audio: None,
            clock_offset: Duration::ZERO,
            cursor: true,
            no_picture_after: Duration::from_secs(5),
            stall_after: Duration::from_secs(15),
        }
    }
}

/// What a stopped recording wrote.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VideoSummary {
    pub pieces: Vec<PathBuf>,
    pub frames: u64,
    pub error: Option<String>,
}

pub use imp::VideoRecorder;

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub struct VideoRecorder;
    impl VideoRecorder {
        pub fn start(_cfg: VideoConfig) -> Result<VideoRecorder> {
            Err(MediaError::NotSupported)
        }
        pub fn poll_events(&self) -> Vec<VideoEvent> {
            Vec::new()
        }
        pub fn stop(self) -> VideoSummary {
            VideoSummary::default()
        }
    }
}

/// An encoder or picture error inside the capture callback: the library ends the session without
/// `on_closed`, so the error is sent to the engine here and the recorder is marked closed
/// (M10-R1).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn report_frame_failure(
    events: &std::sync::mpsc::Sender<VideoEvent>,
    closed: &std::sync::atomic::AtomicBool,
    error: &str,
) {
    closed.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = events.send(VideoEvent::Error(error.to_owned()));
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Instant;
    use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
    use windows_capture::encoder::{
        AudioSettingsBuilder, ContainerSettingsBuilder, VideoEncoder, VideoSettingsBuilder,
        VideoSettingsSubType,
    };
    use windows_capture::frame::Frame;
    use windows_capture::graphics_capture_api::InternalCaptureControl;
    use windows_capture::monitor::Monitor;
    use windows_capture::settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    };
    use windows_capture::window::Window;

    type BoxErr = Box<dyn std::error::Error + Send + Sync>;

    struct Shared {
        /// Milliseconds since `start` of the newest picture; `u64::MAX` before the first one.
        last_frame_ms: AtomicU64,
        frames: AtomicU64,
        closed: AtomicBool,
    }

    struct Flags {
        cfg: Params,
        events: Sender<VideoEvent>,
        shared: Arc<Shared>,
        audio: Option<Receiver<Vec<u8>>>,
        start: Instant,
        pieces: Arc<Mutex<Vec<PathBuf>>>,
    }

    #[derive(Clone)]
    struct Params {
        dir: PathBuf,
        resolution: Resolution,
        fps: u32,
        quality: Quality,
        clock: PieceClock,
        clock_offset: Duration,
        has_audio: bool,
    }

    fn make_encoder(
        p: &Params,
        w: u32,
        h: u32,
        n: u32,
    ) -> std::result::Result<VideoEncoder, BoxErr> {
        let path = piece_path(&p.dir, n);
        let audio = AudioSettingsBuilder::default().disabled(!p.has_audio);
        let enc = VideoEncoder::new(
            VideoSettingsBuilder::new(w, h)
                .sub_type(VideoSettingsSubType::H264)
                .bitrate(bitrate(w, h, p.fps, p.quality))
                .frame_rate(p.fps),
            audio,
            ContainerSettingsBuilder::default(),
            path,
        )?;
        Ok(enc)
    }

    struct Cap {
        p: Params,
        events: Sender<VideoEvent>,
        shared: Arc<Shared>,
        pieces: Arc<Mutex<Vec<PathBuf>>>,
        audio: Option<Receiver<Vec<u8>>>,
        router: Option<AudioRouter>,
        start: Instant,
        size: Option<(u32, u32)>,
        enc: Option<VideoEncoder>,
        closing: Option<(VideoEncoder, u32)>,
        pending: Option<JoinHandle<std::result::Result<VideoEncoder, String>>>,
        finishers: Vec<JoinHandle<()>>,
        n: u32,
        piece_start: Instant,
        done: bool,
    }

    impl Cap {
        fn finish_in_background(&mut self, enc: VideoEncoder, n: u32) {
            let events = self.events.clone();
            let path = piece_path(&self.p.dir, n);
            let h = thread::spawn(move || match enc.finish() {
                Ok(()) => {
                    let _ = events.send(VideoEvent::PieceFinished { n, path });
                }
                Err(e) => {
                    let _ = events.send(VideoEvent::Error(format!(
                        "could not finish video piece {n}: {e}"
                    )));
                }
            });
            self.finishers.push(h);
        }

        /// Sends the sound that has arrived to the right piece.
        fn pump_audio(&mut self) {
            let (Some(rx), Some(router)) = (self.audio.as_ref(), self.router.as_mut()) else {
                return;
            };
            let mut routed: Vec<(Dest, Vec<u8>)> = Vec::new();
            while let Ok(buf) = rx.try_recv() {
                routed.extend(router.feed(&buf));
            }
            let closing_now = router.closing();
            for (dest, bytes) in routed {
                let target = match dest {
                    Dest::Closing => self.closing.as_mut().map(|c| &mut c.0),
                    Dest::Current => self.enc.as_mut(),
                };
                if let Some(e) = target {
                    let _ = e.send_audio_buffer(&bytes, 0);
                }
            }
            if !closing_now {
                if let Some((old, n)) = self.closing.take() {
                    self.finish_in_background(old, n);
                }
            }
        }

        fn clock_frames(&self) -> u64 {
            let t = self.start.elapsed() + self.p.clock_offset;
            (t.as_secs_f64() * crate::RATE_VIDEO as f64) as u64
        }

        fn start_first(&mut self, frame: &Frame) -> std::result::Result<(), BoxErr> {
            let (sw, sh) = (frame.width(), frame.height());
            let (w, h) = fit_size(sw, sh, self.p.resolution);
            self.size = Some((w, h));
            self.n = 1;
            let enc = make_encoder(&self.p, w, h, 1)?;
            // audio before this moment is not part of the picture
            let from = self.clock_frames();
            self.router = self.p.has_audio.then(|| AudioRouter::new(from));
            self.enc = Some(enc);
            self.piece_start = Instant::now();
            self.pieces.lock().unwrap().push(piece_path(&self.p.dir, 1));
            let _ = self.events.send(VideoEvent::Started {
                source_width: sw,
                source_height: sh,
                width: w,
                height: h,
            });
            let _ = self.events.send(VideoEvent::PieceStarted {
                n: 1,
                path: piece_path(&self.p.dir, 1),
            });
            Ok(())
        }

        fn maybe_switch(&mut self) -> std::result::Result<(), BoxErr> {
            let (w, h) = self.size.unwrap();
            match self.p.clock.action(self.piece_start.elapsed()) {
                PieceAction::Continue => {}
                PieceAction::Prepare => {
                    if self.pending.is_none() {
                        let p = self.p.clone();
                        let n = self.n + 1;
                        self.pending = Some(thread::spawn(move || {
                            make_encoder(&p, w, h, n).map_err(|e| e.to_string())
                        }));
                    }
                }
                PieceAction::Switch => {
                    let next = match self.pending.take() {
                        Some(h) => h
                            .join()
                            .map_err(|_| "encoder thread panicked".to_string())??,
                        None => make_encoder(&self.p, w, h, self.n + 1)?,
                    };
                    let old = self.enc.replace(next).expect("encoder");
                    let old_n = self.n;
                    self.n += 1;
                    self.piece_start = Instant::now();
                    self.pieces
                        .lock()
                        .unwrap()
                        .push(piece_path(&self.p.dir, self.n));
                    let at = self.clock_frames();
                    let ready = self.router.as_mut().map(|r| r.switch(at)).unwrap_or(true);
                    if ready {
                        self.finish_in_background(old, old_n);
                    } else {
                        // the old piece waits for its last audio; at most one is closing at a time
                        if let Some((prev, pn)) = self.closing.take() {
                            self.finish_in_background(prev, pn);
                        }
                        self.closing = Some((old, old_n));
                    }
                    let _ = self.events.send(VideoEvent::PieceStarted {
                        n: self.n,
                        path: piece_path(&self.p.dir, self.n),
                    });
                }
            }
            Ok(())
        }

        /// One picture: the encoder starts or switches, the sound is pumped, the picture is sent.
        fn take_frame(&mut self, frame: &mut Frame) -> std::result::Result<(), BoxErr> {
            if self.enc.is_none() {
                self.start_first(frame)?;
            } else {
                self.maybe_switch()?;
            }
            self.pump_audio();
            if let Some(e) = self.enc.as_mut() {
                e.send_frame(frame)?;
            }
            self.shared.frames.fetch_add(1, Ordering::Relaxed);
            self.shared
                .last_frame_ms
                .store(self.start.elapsed().as_millis() as u64, Ordering::Relaxed);
            Ok(())
        }

        /// Drains the sound and finishes every encoder. Safe to call twice.
        fn finalize(&mut self) {
            if self.done {
                return;
            }
            self.done = true;
            self.pump_audio();
            if let Some(h) = self.pending.take() {
                // an encoder built ahead and never used: finish it and remove its empty file
                if let Ok(Ok(e)) = h.join() {
                    let _ = e.finish();
                    let _ = std::fs::remove_file(piece_path(&self.p.dir, self.n + 1));
                }
            }
            if let Some((old, n)) = self.closing.take() {
                self.finish_in_background(old, n);
            }
            if let Some(e) = self.enc.take() {
                let n = self.n;
                self.finish_in_background(e, n);
            }
            for h in self.finishers.drain(..) {
                let _ = h.join();
            }
        }
    }

    impl GraphicsCaptureApiHandler for Cap {
        type Flags = Flags;
        type Error = BoxErr;

        fn new(ctx: Context<Self::Flags>) -> std::result::Result<Self, Self::Error> {
            let f = ctx.flags;
            Ok(Cap {
                p: f.cfg,
                events: f.events,
                shared: f.shared,
                pieces: f.pieces,
                audio: f.audio,
                router: None,
                start: f.start,
                size: None,
                enc: None,
                closing: None,
                pending: None,
                finishers: Vec::new(),
                n: 0,
                piece_start: Instant::now(),
                done: false,
            })
        }

        fn on_frame_arrived(
            &mut self,
            frame: &mut Frame,
            control: InternalCaptureControl,
        ) -> std::result::Result<(), Self::Error> {
            if self.done {
                control.stop();
                return Ok(());
            }
            if let Err(e) = self.take_frame(frame) {
                // windows-capture ends the session on Err without calling on_closed: say so here
                report_frame_failure(&self.events, &self.shared.closed, &e.to_string());
                self.finalize();
                control.stop();
            }
            Ok(())
        }

        fn on_closed(&mut self) -> std::result::Result<(), Self::Error> {
            self.shared.closed.store(true, Ordering::Relaxed);
            let _ = self.events.send(VideoEvent::Closed);
            self.finalize();
            Ok(())
        }
    }

    pub struct VideoRecorder {
        control: Option<CaptureControl<Cap, BoxErr>>,
        events: Mutex<Receiver<VideoEvent>>,
        shared: Arc<Shared>,
        pieces: Arc<Mutex<Vec<PathBuf>>>,
        stop_watch: Arc<AtomicBool>,
        watch: Option<JoinHandle<()>>,
    }

    impl Drop for VideoRecorder {
        /// Dropped without `stop()` (a meeting that was torn down): the watchdog ends and the
        /// capture is stopped and finished, so nothing keeps running or filling a channel.
        fn drop(&mut self) {
            self.stop_watch.store(true, Ordering::Relaxed);
            if let Some(c) = self.control.take() {
                let cb = c.callback();
                let _ = c.stop();
                cb.lock().finalize();
            }
        }
    }

    fn start_with<T>(
        item: T,
        flags: Flags,
        cursor: bool,
        fps: u32,
    ) -> Result<CaptureControl<Cap, BoxErr>>
    where
        T: TryInto<windows_capture::settings::GraphicsCaptureItemType> + Send + 'static,
    {
        let min = MinimumUpdateIntervalSettings::Custom(Duration::from_micros(
            1_000_000 / fps.max(1) as u64,
        ));
        let settings = Settings::new(
            item,
            if cursor {
                CursorCaptureSettings::WithCursor
            } else {
                CursorCaptureSettings::WithoutCursor
            },
            DrawBorderSettings::WithoutBorder,
            SecondaryWindowSettings::Default,
            min,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            flags,
        );
        Cap::start_free_threaded(settings)
            .map_err(|e| MediaError::Device(format!("could not start the capture: {e}")))
    }

    impl VideoRecorder {
        pub fn start(cfg: VideoConfig) -> Result<VideoRecorder> {
            std::fs::create_dir_all(&cfg.dir)?;
            let (tx, rx) = mpsc::channel();
            let shared = Arc::new(Shared {
                last_frame_ms: AtomicU64::new(u64::MAX),
                frames: AtomicU64::new(0),
                closed: AtomicBool::new(false),
            });
            let pieces = Arc::new(Mutex::new(Vec::new()));
            let start = Instant::now();
            let params = Params {
                dir: cfg.dir.clone(),
                resolution: cfg.resolution,
                fps: cfg.fps.clamp(1, 60),
                quality: cfg.quality,
                clock: PieceClock {
                    piece: cfg.piece,
                    prepare_ahead: cfg.prepare_ahead,
                },
                clock_offset: cfg.clock_offset,
                has_audio: cfg.audio.is_some(),
            };
            let flags = Flags {
                cfg: params.clone(),
                events: tx.clone(),
                shared: shared.clone(),
                audio: cfg.audio,
                start,
                pieces: pieces.clone(),
            };
            let control = match cfg.target {
                CaptureTarget::Display(i) => {
                    let all =
                        Monitor::enumerate().map_err(|e| MediaError::Device(e.to_string()))?;
                    let m = *all.get(i).ok_or_else(|| {
                        MediaError::Device("that display is not there any more".into())
                    })?;
                    start_with(m, flags, cfg.cursor, params.fps)?
                }
                CaptureTarget::Window(id) => {
                    let w = Window::from_raw_hwnd(id as usize as *mut std::ffi::c_void);
                    if !w.is_valid() {
                        return Err(MediaError::Device(
                            "that window is not there any more".into(),
                        ));
                    }
                    start_with(w, flags, cfg.cursor, params.fps)?
                }
            };
            // the watchdog: a window with no picture never calls back, so it is judged from outside
            let stop_watch = Arc::new(AtomicBool::new(false));
            let watch = {
                let (stop, shared, tx) = (stop_watch.clone(), shared.clone(), tx);
                let mut dog = Watchdog::new(cfg.no_picture_after, cfg.stall_after);
                thread::Builder::new()
                    .name("am-media-watchdog".into())
                    .spawn(move || {
                        while !stop.load(Ordering::Relaxed)
                            && !shared.closed.load(Ordering::Relaxed)
                        {
                            thread::sleep(Duration::from_millis(250));
                            let last = shared.last_frame_ms.load(Ordering::Relaxed);
                            let last = (last != u64::MAX).then(|| last as f64 / 1000.0);
                            if let Some(ev) = dog.check(start.elapsed().as_secs_f64(), last) {
                                let _ = tx.send(match ev {
                                    WatchEvent::NoPicture => VideoEvent::NoPicture,
                                    WatchEvent::Stalled => VideoEvent::Stalled,
                                    WatchEvent::Resumed => VideoEvent::Resumed,
                                });
                            }
                        }
                    })
                    .ok()
            };
            Ok(VideoRecorder {
                control: Some(control),
                events: Mutex::new(rx),
                shared,
                pieces,
                stop_watch,
                watch,
            })
        }

        pub fn poll_events(&self) -> Vec<VideoEvent> {
            self.events.lock().unwrap().try_iter().collect()
        }

        /// Stops the capture, writes the last of the sound and finishes the pieces. Call it after the
        /// audio recorder has stopped, so the last sound is already in the channel.
        pub fn stop(mut self) -> VideoSummary {
            self.stop_watch.store(true, Ordering::Relaxed);
            if let Some(w) = self.watch.take() {
                let _ = w.join();
            }
            let mut error = None;
            if let Some(c) = self.control.take() {
                let cb = c.callback();
                if let Err(e) = c.stop() {
                    error = Some(e.to_string());
                }
                cb.lock().finalize();
            }
            VideoSummary {
                pieces: self.pieces.lock().unwrap().clone(),
                frames: self.shared.frames.load(Ordering::Relaxed),
                error,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_error_is_sent_and_marks_the_capture_closed() {
        let (tx, rx) = std::sync::mpsc::channel();
        let closed = std::sync::atomic::AtomicBool::new(false);
        report_frame_failure(&tx, &closed, "encoder full");
        assert!(closed.load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(rx.try_recv(), Ok(VideoEvent::Error("encoder full".into())));
    }

    #[test]
    fn sizes_scale_down_keep_the_ratio_and_stay_even() {
        assert_eq!(fit_size(2560, 1440, Resolution::P720), (1280, 720));
        assert_eq!(fit_size(2560, 1440, Resolution::P1080), (1920, 1080));
        assert_eq!(fit_size(1920, 1080, Resolution::Source), (1920, 1080));
        // a smaller source is not made bigger
        assert_eq!(fit_size(1600, 900, Resolution::P1080), (1600, 900));
        assert_eq!(fit_size(1280, 720, Resolution::P1080), (1280, 720));
        // odd sizes of a window become even; a rotated screen keeps its shape
        assert_eq!(fit_size(1441, 999, Resolution::Source), (1440, 998));
        assert_eq!(fit_size(1080, 1920, Resolution::P720), (404, 720));
        let (w, h) = fit_size(3440, 1440, Resolution::P720);
        assert_eq!(h, 720);
        assert!(w % 2 == 0 && (w as f64 / 1720.0 - 1.0).abs() < 0.01);
    }

    #[test]
    fn bitrate_follows_quality_size_and_rate() {
        let n = bitrate(1920, 1080, 15, Quality::Normal);
        assert!(bitrate(1920, 1080, 15, Quality::Low) < n);
        assert!(bitrate(1920, 1080, 15, Quality::High) > n);
        assert!(bitrate(1920, 1080, 30, Quality::Normal) > n);
        assert!(bitrate(1280, 720, 15, Quality::Normal) < n);
        // a tiny window still gets something usable
        assert_eq!(bitrate(100, 100, 15, Quality::Low), 500_000);
        // normal 1080p at 15 pictures per second is about 1 GB per hour
        let gb_per_hour = n as f64 / 8.0 * 3600.0 / 1e9;
        assert!(gb_per_hour > 0.7 && gb_per_hour < 1.3, "{gb_per_hour}");
    }

    #[test]
    fn piece_names_and_the_clock() {
        assert_eq!(
            piece_path(Path::new("m"), 3),
            Path::new("m").join("video-003.mp4")
        );
        let c = PieceClock {
            piece: Duration::from_secs(600),
            prepare_ahead: Duration::from_secs(15),
        };
        assert_eq!(c.action(Duration::from_secs(100)), PieceAction::Continue);
        assert_eq!(c.action(Duration::from_secs(585)), PieceAction::Prepare);
        assert_eq!(c.action(Duration::from_secs(599)), PieceAction::Prepare);
        assert_eq!(c.action(Duration::from_secs(600)), PieceAction::Switch);
        assert_eq!(c.action(Duration::from_secs(900)), PieceAction::Switch);
    }

    fn frames_bytes(from: u64, n: u64) -> Vec<u8> {
        // each frame carries its own number in the first two bytes, so a test can see which frames went where
        let mut v = Vec::new();
        for i in 0..n {
            v.extend_from_slice(&((from + i) as u16).to_le_bytes());
            v.extend_from_slice(&[0, 0]);
        }
        v
    }

    fn numbers(b: &[u8]) -> Vec<u16> {
        b.chunks(4)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect()
    }

    #[test]
    fn audio_before_the_first_picture_is_dropped() {
        let mut r = AudioRouter::new(100);
        let a = r.feed(&frames_bytes(0, 60));
        assert!(a.is_empty());
        let b = r.feed(&frames_bytes(60, 100));
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].0, Dest::Current);
        assert_eq!(numbers(&b[0].1), (100..160).collect::<Vec<u16>>());
        assert_eq!(r.position(), 160);
    }

    #[test]
    fn the_end_of_the_old_piece_arrives_after_the_switch_and_goes_to_the_old_piece() {
        let mut r = AudioRouter::new(0);
        let a = r.feed(&frames_bytes(0, 100));
        assert_eq!(a.len(), 1);
        // the switch is at frame 130 but only 100 frames have arrived (the mixer lag)
        assert!(!r.switch(130));
        assert!(r.closing());
        let b = r.feed(&frames_bytes(100, 50));
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].0, Dest::Closing);
        assert_eq!(numbers(&b[0].1), (100..130).collect::<Vec<u16>>());
        assert_eq!(b[1].0, Dest::Current);
        assert_eq!(numbers(&b[1].1), (130..150).collect::<Vec<u16>>());
        assert!(!r.closing());
        // and a switch that finds all its audio already there needs no waiting
        assert!(r.switch(100));
        assert!(!r.closing());
    }

    #[test]
    fn a_closing_piece_can_wait_for_several_buffers() {
        let mut r = AudioRouter::new(0);
        r.feed(&frames_bytes(0, 10));
        assert!(!r.switch(100));
        let b = r.feed(&frames_bytes(10, 40));
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].0, Dest::Closing);
        assert!(r.closing());
        let c = r.feed(&frames_bytes(50, 100));
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].0, c[0].1.len() / 4), (Dest::Closing, 50));
        assert_eq!((c[1].0, c[1].1.len() / 4), (Dest::Current, 50));
        // nothing is lost and nothing is sent twice
        assert_eq!(numbers(&c[1].1)[0], 100);
    }

    #[test]
    fn watchdog_reports_a_window_with_no_picture_once() {
        let mut d = Watchdog::new(Duration::from_secs(5), Duration::from_secs(15));
        assert_eq!(d.check(1.0, None), None);
        assert_eq!(d.check(4.9, None), None);
        assert_eq!(d.check(5.0, None), Some(WatchEvent::NoPicture));
        assert_eq!(d.check(6.0, None), None);
    }

    #[test]
    fn watchdog_notices_a_stall_and_the_return_of_pictures() {
        let mut d = Watchdog::new(Duration::from_secs(5), Duration::from_secs(15));
        assert_eq!(d.check(10.0, Some(9.8)), None);
        assert_eq!(d.check(30.0, Some(9.8)), Some(WatchEvent::Stalled));
        assert_eq!(d.check(31.0, Some(9.8)), None);
        assert_eq!(d.check(32.0, Some(31.9)), Some(WatchEvent::Resumed));
        assert_eq!(d.check(33.0, Some(32.9)), None);
        // no stall report just because the first picture came late
        let mut d = Watchdog::new(Duration::from_secs(5), Duration::from_secs(15));
        assert_eq!(d.check(5.0, None), Some(WatchEvent::NoPicture));
        assert_eq!(d.check(7.0, Some(6.9)), None);
    }

    #[test]
    fn config_defaults_follow_the_plan() {
        let c = VideoConfig::new(CaptureTarget::Display(0), PathBuf::from("x"));
        assert_eq!(c.fps, 15);
        assert_eq!(c.piece, Duration::from_secs(600));
        assert_eq!(c.resolution, Resolution::Source);
    }

    /// M10-R1 (retest): the capture is marked closed even when nobody listens any more.
    #[test]
    fn a_frame_error_with_no_listener_still_marks_the_capture_closed() {
        let (tx, rx) = std::sync::mpsc::channel();
        drop(rx);
        let closed = std::sync::atomic::AtomicBool::new(false);
        report_frame_failure(&tx, &closed, "gone");
        assert!(closed.load(std::sync::atomic::Ordering::Relaxed));
    }
}
