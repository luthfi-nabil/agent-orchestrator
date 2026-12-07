//! Hand check of sound and picture together on this PC (M10-B03/B04; needs a desktop and sound devices).
//! Usage: record_smoke <out_dir> [seconds=12] [piece_seconds=5] [window title substring]
//!
//! Records the default microphone and the default output (loopback) to `audio.wav`, the primary display (or
//! the named window) to `video-NNN.mp4` pieces with the mixed sound, then prints what was written. It is
//! not part of the automatic tests: nothing is asserted, the numbers are read by a person.
#[cfg(windows)]
fn main() {
    use am_media::screen::{self, CaptureTarget};
    use am_media::video::{Quality, Resolution, VideoConfig, VideoRecorder};
    use am_media::{AudioConfig, AudioRecorder, Source};
    use std::time::Duration;

    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(a.get(1).expect("out_dir"));
    let secs: u64 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(12);
    let piece: u64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(5);
    std::fs::create_dir_all(&dir).unwrap();

    let target = match a.get(4) {
        Some(t) => {
            let w = screen::list_windows()
                .unwrap()
                .into_iter()
                .find(|w| w.title.contains(t.as_str()))
                .expect("window");
            println!("window: {} (minimized: {})", w.label(), w.minimized);
            CaptureTarget::Window(w.id)
        }
        None => {
            let d = screen::list_displays().unwrap();
            let p = d.iter().find(|d| d.primary).unwrap_or(&d[0]);
            println!("display {}: {} {}x{}", p.index, p.name, p.width, p.height);
            CaptureTarget::Display(p.index)
        }
    };

    let audio = AudioRecorder::start(AudioConfig {
        wav_path: Some(dir.join("audio.wav")),
        mic: Source::Device(None),
        loopback: Source::Device(None),
        video_mix: true,
        ..Default::default()
    })
    .expect("audio");
    let mut vc = VideoConfig::new(target, dir.clone());
    vc.resolution = Resolution::P720;
    vc.quality = Quality::Normal;
    vc.piece = Duration::from_secs(piece);
    vc.prepare_ahead = Duration::from_secs(2);
    vc.audio = audio.take_video_audio();
    vc.clock_offset = audio.elapsed();
    let video = VideoRecorder::start(vc).expect("video");

    let t0 = std::time::Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(500));
        for e in audio.poll_events() {
            println!("{:5.1}s audio: {e:?}", t0.elapsed().as_secs_f64());
        }
        for e in video.poll_events() {
            println!("{:5.1}s video: {e:?}", t0.elapsed().as_secs_f64());
        }
        let l = audio.take_levels();
        println!(
            "{:5.1}s levels you {:.3} others {:.3}",
            t0.elapsed().as_secs_f64(),
            l.you,
            l.others
        );
    }
    // sound first, so the last of it is in the channel when the video ends
    let sum = audio.stop();
    let vsum = video.stop();
    println!(
        "audio: {:.2} s, gaps {:?}, mutes {:?}, dropped {:?}, error {:?}",
        sum.seconds, sum.gaps, sum.mutes, sum.dropped, sum.write_error
    );
    println!("video: {} frames, error {:?}", vsum.frames, vsum.error);
    for p in &vsum.pieces {
        println!(
            "  {} {} bytes",
            p.display(),
            std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
        );
    }
}

#[cfg(not(windows))]
fn main() {
    println!("{}", am_media::NOT_SUPPORTED);
}
