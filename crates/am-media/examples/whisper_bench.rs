//! Spike M10-B01 (c): whisper-rs speed, video memory, voice detection, language choice.
//! Throw-away program. Usage:
//!   whisper_bench <model.bin> <audio.wav 16k mono> [--vad <vad.bin>] [--cpu] [--lang auto|id|en|idenauto] [--text]
//! Cuts the audio at silences (voice detection) into pieces of at most 30 s, transcribes each piece on its own
//! (the plan's "Chunker" shape), and prints load time, total time, real-time factor and video memory.
use std::time::Instant;
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperVadContext,
    WhisperVadContextParams, WhisperVadParams,
};

fn read_wav(path: &str) -> Vec<f32> {
    let mut r = hound::WavReader::open(path).expect("open wav");
    let spec = r.spec();
    assert_eq!(spec.sample_rate, 16000, "need 16 kHz");
    let ch = spec.channels as usize;
    let all: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => r
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.0)
            .collect(),
        hound::SampleFormat::Float => r.samples::<f32>().map(|s| s.unwrap()).collect(),
    };
    if ch == 1 {
        all
    } else {
        all.chunks(ch)
            .map(|c| c.iter().sum::<f32>() / ch as f32)
            .collect()
    }
}

fn vram() -> String {
    #[cfg(feature = "vulkan")]
    {
        let d = whisper_rs::vulkan::list_devices();
        return d
            .iter()
            .map(|x| {
                format!(
                    "{}: used {} MiB of {} MiB",
                    x.name,
                    (x.vram.total - x.vram.free) >> 20,
                    x.vram.total >> 20
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
    }
    #[allow(unreachable_code)]
    "n/a (no vulkan feature)".into()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let model = &a[1];
    let wav = &a[2];
    let opt = |k: &str| {
        a.iter()
            .position(|x| x == k)
            .and_then(|i| a.get(i + 1))
            .cloned()
    };
    let vad_path = opt("--vad");
    let cpu = a.iter().any(|x| x == "--cpu");
    let lang = opt("--lang").unwrap_or_else(|| "idenauto".into());
    let show_text = a.iter().any(|x| x == "--text");

    let samples = read_wav(wav);
    let audio_s = samples.len() as f64 / 16000.0;
    println!("audio {:.1} s; vram before load: {}", audio_s, vram());

    let t = Instant::now();
    let mut cp = WhisperContextParameters::default();
    cp.use_gpu(!cpu);
    let ctx = WhisperContext::new_with_params(model, cp).expect("load model");
    let mut state = ctx.create_state().expect("state");
    println!(
        "load model: {:.2} s; vram after load: {}",
        t.elapsed().as_secs_f64(),
        vram()
    );

    // voice detection -> pieces of <= 30 s
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    let tv = Instant::now();
    if let Some(vp) = &vad_path {
        let mut vc = WhisperVadContextParams::default();
        vc.set_n_threads(2);
        vc.set_use_gpu(false);
        let mut vad = WhisperVadContext::new(vp, vc).expect("vad");
        let mut p = WhisperVadParams::new();
        p.set_max_speech_duration(28.0);
        let segs = vad.segments_from_samples(p, &samples).expect("vad run");
        let mut cur: Option<(usize, usize)> = None;
        for i in 0..segs.num_segments() {
            let s = segs.get_segment(i).unwrap();
            let (s0, s1) = (
                (s.start / 100.0 * 16000.0) as usize,
                (s.end / 100.0 * 16000.0) as usize,
            );
            let s1 = s1.min(samples.len());
            match cur {
                Some((c0, c1))
                    if (s1 - c0) as f64 / 16000.0 <= 28.0 && (s0 - c1) as f64 / 16000.0 < 1.0 =>
                {
                    cur = Some((c0, s1))
                }
                Some(c) => {
                    pieces.push(c);
                    cur = Some((s0, s1));
                }
                None => cur = Some((s0, s1)),
            }
        }
        if let Some(c) = cur {
            pieces.push(c);
        }
        let speech: f64 = pieces.iter().map(|(x, y)| (y - x) as f64 / 16000.0).sum();
        println!(
            "vad: {:.2} s, {} pieces, {:.1} s of speech ({:.0} % of audio)",
            tv.elapsed().as_secs_f64(),
            pieces.len(),
            speech,
            100.0 * speech / audio_s
        );
    } else {
        let mut o = 0;
        while o < samples.len() {
            let e = (o + 28 * 16000).min(samples.len());
            pieces.push((o, e));
            o = e;
        }
        println!("no vad: {} fixed pieces", pieces.len());
    }

    let id_i = whisper_rs::get_lang_id("id").unwrap() as usize;
    let en_i = whisper_rs::get_lang_id("en").unwrap() as usize;
    let t = Instant::now();
    let mut words = 0usize;
    let mut langs = std::collections::BTreeMap::<String, usize>::new();
    for (n, (s0, s1)) in pieces.iter().enumerate() {
        let chunk = &samples[*s0..*s1];
        let chosen: Option<String> = match lang.as_str() {
            "auto" => None,
            "idenauto" => {
                state.pcm_to_mel(chunk, 4).expect("mel");
                let (_, probs) = state.lang_detect(0, 4).expect("lang");
                Some(
                    if probs[id_i] > probs[en_i] {
                        "id"
                    } else {
                        "en"
                    }
                    .to_string(),
                )
            }
            l => Some(l.to_string()),
        };
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(chosen.as_deref());
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        p.set_n_threads(4);
        p.set_no_context(true);
        state.full(p, chunk).expect("full");
        let l = whisper_rs::get_lang_str(state.full_lang_id_from_state())
            .unwrap_or("?")
            .to_string();
        *langs.entry(l).or_default() += 1;
        for seg in state.as_iter() {
            let txt = seg.to_string();
            words += txt.split_whitespace().count();
            if show_text {
                println!(
                    "[{:7.1}] {}",
                    (*s0 as f64 / 16000.0) + seg.start_timestamp() as f64 / 100.0,
                    txt.trim()
                );
            }
        }
        let _ = n;
    }
    let el = t.elapsed().as_secs_f64();
    println!(
        "transcribe: {:.2} s for {:.1} s of audio (x{:.1} faster than real time); {} words; languages {:?}; vram after: {}",
        el, audio_s, audio_s / el, words, langs, vram()
    );
}
