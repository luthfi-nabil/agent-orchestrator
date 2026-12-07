//! Spike M10-B01 (b): microphone + loopback together with cpal.
//! Usage: audio_spike [seconds=30] [out.wav]
//! Prints devices, callbacks per track, frames received vs wall clock (drift), longest gap between
//! callbacks (does loopback deliver nothing while the PC plays nothing?), peak per 5 s window.
//! If out.wav is given, writes a 2-channel 16 kHz 16-bit file (left = mic, right = loopback) by a
//! naive nearest-sample resample and a wall-clock timeline that fills gaps with silence.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Track {
    name: String,
    rate: u32,
    channels: u16,
    callbacks: u64,
    frames: u64,
    first: Option<Instant>,
    last: Option<Instant>,
    max_gap_ms: u128,
    peak_window: f32,
    peaks: Vec<f32>,
    mono16k: Vec<(f64, f32)>, // (seconds since start, sample)
    errors: Vec<String>,
}

fn main() {
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);
    let out = std::env::args().nth(2);
    let host = cpal::default_host();
    println!("host: {:?}", host.id());
    for d in host.devices().unwrap() {
        println!(
            "device: {:?} input={} output={}",
            d.id().map(|i| i.to_string()),
            d.supports_input(),
            d.supports_output()
        );
    }
    let mic = host.default_input_device();
    let spk = host.default_output_device();
    println!(
        "default input: {:?}",
        mic.as_ref().map(|d| d.id().map(|i| i.to_string()))
    );
    println!(
        "default output: {:?}",
        spk.as_ref().map(|d| d.id().map(|i| i.to_string()))
    );

    let t0 = Instant::now();
    let mut streams = Vec::new();
    let tracks: Vec<Arc<Mutex<Track>>> = (0..2)
        .map(|_| Arc::new(Mutex::new(Track::default())))
        .collect();
    for (i, (dev, label)) in [(mic, "mic"), (spk, "loopback")].into_iter().enumerate() {
        let Some(dev) = dev else {
            println!("{label}: no device");
            continue;
        };
        let cfg = if dev.supports_input() {
            dev.default_input_config()
        } else {
            dev.default_output_config()
        }
        .unwrap();
        println!("{label}: {:?}", cfg);
        {
            let mut t = tracks[i].lock().unwrap();
            t.name = label.into();
            t.rate = cfg.sample_rate();
            t.channels = cfg.channels();
        }
        let tr = tracks[i].clone();
        let tr2 = tracks[i].clone();
        let ch = cfg.channels() as usize;
        let rate = cfg.sample_rate() as f64;
        let sf = cfg.sample_format();
        let err_fn = move |e: cpal::Error| {
            tr2.lock()
                .unwrap()
                .errors
                .push(format!("{:.1}s {e}", t0.elapsed().as_secs_f64()))
        };
        macro_rules! build {
            ($t:ty, $conv:expr) => {
                dev.build_input_stream(
                    cfg.clone().into(),
                    move |data: &[$t], _: &_| {
                        let now = Instant::now();
                        let mut t = tr.lock().unwrap();
                        if let Some(l) = t.last {
                            t.max_gap_ms = t.max_gap_ms.max(now.duration_since(l).as_millis());
                        }
                        t.first.get_or_insert(now);
                        t.last = Some(now);
                        t.callbacks += 1;
                        let nf = data.len() / ch;
                        let base = t.frames as f64;
                        t.frames += nf as u64;
                        for f in 0..nf {
                            let v: f32 =
                                (0..ch).map(|c| $conv(data[f * ch + c])).sum::<f32>() / ch as f32;
                            t.peak_window = t.peak_window.max(v.abs());
                            let n = base + f as f64;
                            if (n as u64) % (rate as u64 / 16000).max(1) == 0 {
                                t.mono16k.push((n / rate, v));
                            }
                        }
                    },
                    err_fn,
                    None,
                )
            };
        }
        let s = match sf {
            cpal::SampleFormat::F32 => build!(f32, |x: f32| x),
            cpal::SampleFormat::I16 => build!(i16, |x: i16| x as f32 / 32768.0),
            cpal::SampleFormat::I32 => build!(i32, |x: i32| x as f32 / 2147483648.0),
            other => panic!("format {other:?}"),
        };
        match s {
            Ok(s) => {
                s.play().unwrap();
                streams.push(s);
            }
            Err(e) => println!("{label}: build failed: {e}"),
        }
    }
    let mut next = 5;
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(250));
        if t0.elapsed().as_secs() >= next {
            let mut line = format!("t={next:>3}s ");
            for t in &tracks {
                let mut t = t.lock().unwrap();
                let p = t.peak_window;
                t.peaks.push(p);
                t.peak_window = 0.0;
                line += &format!("| {} peak {:.3} cb {} ", t.name, p, t.callbacks);
            }
            println!("{line}");
            next += 5;
        }
    }
    let wall = t0.elapsed().as_secs_f64();
    drop(streams);
    for t in &tracks {
        let t = t.lock().unwrap();
        if t.callbacks == 0 {
            println!("{}: NO CALLBACKS; errors {:?}", t.name, t.errors);
            continue;
        }
        let span = t
            .last
            .unwrap()
            .duration_since(t.first.unwrap())
            .as_secs_f64();
        let audio = t.frames as f64 / t.rate as f64;
        println!(
            "{}: {} callbacks, {} frames @ {} Hz x{} = {:.2} s of audio in {:.2} s wall (ratio {:.4}); max gap between callbacks {} ms; errors {:?}",
            t.name, t.callbacks, t.frames, t.rate, t.channels, audio, span, audio / span, t.max_gap_ms, t.errors
        );
    }
    println!("wall {wall:.2} s");
    if let Some(path) = out {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 16000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        let total = (wall * 16000.0) as usize;
        let mut cursor = [0usize; 2];
        for n in 0..total {
            let tsec = n as f64 / 16000.0;
            let mut frame = [0i16; 2];
            for k in 0..2 {
                let t = tracks[k].lock().unwrap();
                while cursor[k] + 1 < t.mono16k.len() && t.mono16k[cursor[k] + 1].0 <= tsec {
                    cursor[k] += 1;
                }
                if let Some(&(ts, v)) = t.mono16k.get(cursor[k]) {
                    // silence fill: if the newest sample at or before tsec is older than 100 ms, write 0
                    if tsec - ts < 0.1 {
                        frame[k] = (v * 32767.0) as i16;
                    }
                }
            }
            w.write_sample(frame[0]).unwrap();
            w.write_sample(frame[1]).unwrap();
        }
        w.finalize().unwrap();
    }
}
