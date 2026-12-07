//! Spike M10-B01 (a): screen / window capture to MP4 pieces with windows-capture.
//! Usage: capture_spike <out_dir> <seconds> <piece_seconds> <width> <height> <fps> [window title substring]
//! No title: primary monitor. Silence is fed as audio from the wall clock (like the mixer would).
//! Prints: frames delivered, frames per second, longest gap between frames, time stalled at each piece switch.
use std::time::{Duration, Instant};
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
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

#[derive(Clone)]
struct Cfg {
    dir: String,
    secs: u64,
    piece: u64,
    w: u32,
    h: u32,
    fps: u32,
}

struct Cap {
    cfg: Cfg,
    enc: Option<VideoEncoder>,
    piece_no: u32,
    piece_start: Instant,
    start: Instant,
    last_frame: Option<Instant>,
    frames: u64,
    max_gap: Duration,
    switches: Vec<(f64, f64)>, // (at second, stall ms)
    audio_sent: u64,
    src_size: Option<(u32, u32)>,
}

fn make_enc(c: &Cfg, n: u32) -> VideoEncoder {
    let path = format!("{}/video-{:03}.mp4", c.dir, n);
    VideoEncoder::new(
        VideoSettingsBuilder::new(c.w, c.h)
            .sub_type(VideoSettingsSubType::H264)
            .bitrate(4_000_000)
            .frame_rate(c.fps),
        AudioSettingsBuilder::default(),
        ContainerSettingsBuilder::default(),
        path,
    )
    .expect("encoder")
}

impl Drop for Cap {
    fn drop(&mut self) {
        let el = self.start.elapsed().as_secs_f64();
        println!(
            "STATS frames {} in {:.1}s = {:.1} fps; longest gap {:.0} ms; piece switches (at s, stall ms) {:?}",
            self.frames,
            el,
            self.frames as f64 / el,
            self.max_gap.as_secs_f64() * 1000.0,
            self.switches
        );
    }
}

impl GraphicsCaptureApiHandler for Cap {
    type Flags = Cfg;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let cfg = ctx.flags;
        let enc = make_enc(&cfg, 1);
        let now = Instant::now();
        Ok(Self {
            cfg,
            enc: Some(enc),
            piece_no: 1,
            piece_start: now,
            start: now,
            last_frame: None,
            frames: 0,
            max_gap: Duration::ZERO,
            switches: vec![],
            audio_sent: 0,
            src_size: None,
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let now = Instant::now();
        if self.src_size.is_none() {
            self.src_size = Some((frame.width(), frame.height()));
            println!("source frame {}x{}", frame.width(), frame.height());
        }
        if let Some(l) = self.last_frame {
            self.max_gap = self.max_gap.max(now.duration_since(l));
        }
        self.last_frame = Some(now);
        self.frames += 1;
        // piece switch
        if now.duration_since(self.piece_start).as_secs() >= self.cfg.piece {
            let t = Instant::now();
            self.enc.take().unwrap().finish()?;
            self.piece_no += 1;
            self.enc = Some(make_enc(&self.cfg, self.piece_no));
            self.piece_start = Instant::now();
            self.audio_sent = 0;
            self.switches.push((
                self.start.elapsed().as_secs_f64(),
                t.elapsed().as_secs_f64() * 1000.0,
            ));
        }
        let enc = self.enc.as_mut().unwrap();
        // audio owed by the wall clock since the piece began (48 kHz stereo i16 silence)
        let owed = (self.piece_start.elapsed().as_secs_f64() * 48000.0) as u64;
        if owed > self.audio_sent {
            let n = (owed - self.audio_sent) as usize;
            enc.send_audio_buffer(&vec![0u8; n * 4], 0)?;
            self.audio_sent = owed;
        }
        enc.send_frame(frame)?;
        if self.start.elapsed().as_secs() >= self.cfg.secs {
            self.enc.take().unwrap().finish()?;
            control.stop();
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        println!(
            "capture item closed at {:.1}s",
            self.start.elapsed().as_secs_f64()
        );
        if let Some(e) = self.enc.take() {
            e.finish()?;
        }
        Ok(())
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cfg = Cfg {
        dir: a[1].clone(),
        secs: a[2].parse().unwrap(),
        piece: a[3].parse().unwrap(),
        w: a[4].parse().unwrap(),
        h: a[5].parse().unwrap(),
        fps: a[6].parse().unwrap(),
    };
    std::fs::create_dir_all(&cfg.dir).unwrap();
    println!("monitors:");
    for (i, m) in Monitor::enumerate().unwrap().iter().enumerate() {
        println!(
            "  {i}: {} {}x{} @ {} Hz",
            m.name().unwrap_or_default(),
            m.width().unwrap_or(0),
            m.height().unwrap_or(0),
            m.refresh_rate().unwrap_or(0)
        );
    }
    let n_win = Window::enumerate().map(|w| w.len()).unwrap_or(0);
    println!("windows enumerated: {n_win}");
    let min =
        MinimumUpdateIntervalSettings::Custom(Duration::from_micros(1_000_000 / cfg.fps as u64));
    let t0 = Instant::now();
    macro_rules! go {
        ($item:expr) => {{
            let s = Settings::new(
                $item,
                CursorCaptureSettings::WithCursor,
                DrawBorderSettings::WithoutBorder,
                SecondaryWindowSettings::Default,
                min,
                DirtyRegionSettings::Default,
                ColorFormat::Bgra8,
                cfg.clone(),
            );
            Cap::start(s)
        }};
    }
    let r = if let Some(title) = a.get(7) {
        let w = Window::from_contains_name(title).expect("window");
        println!("window: {:?} {:?}", w.title(), w.process_name());
        go!(w)
    } else {
        go!(Monitor::primary().unwrap())
    };
    println!(
        "capture ended after {:.1} s: {:?}",
        t0.elapsed().as_secs_f64(),
        r.err().map(|e| e.to_string())
    );
}
