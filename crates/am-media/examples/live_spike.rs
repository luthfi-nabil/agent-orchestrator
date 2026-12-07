//! Spike M11-B01 (a, b): live pieces on the graphics card. Throw-away program.
//! Modes:
//!   live_spike stream <model> <vad> <wav> [--max 12] [--pause 0.5] [--min 2] [--out file.txt] [--lang en|idenauto]
//!       Feeds the clip in real time (0.5 s steps), cuts it as the plan's streaming Chunker would, sends the
//!       pieces to `Speech` with priority Live, prints per-piece and per-segment delay (end of speech -> text).
//!   live_spike sweep <model> <vad> <wav>
//!       Whole-file pass with longest piece 28 s (reference) against 6 s and 12 s; word error rate between them.
//!   live_spike lang <model> <vad> <wav>
//!       Language detection on slices of 1..12 s of speech; how often it is not English (clip is English).
//!   live_spike dual <model> <wav> <secs>
//!       One model, two states in two threads (final pass loop + live-sized pieces), time per live piece with and
//!       without the final pass running, video memory.
use am_media::chunker::{pieces_from_ranges, ChunkerConfig, VoiceDetector};
use am_media::speech::{Job, LanguagePolicy, Priority, Speech, SpeechConfig, SpeechEvent};
use am_media::whisper_backend::{gpu_devices, SileroVad, WhisperBackend};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn read_wav(path: &str) -> Vec<f32> {
    let (s, ch, rate) = am_media::wav::read_all(std::path::Path::new(path)).expect("wav");
    assert_eq!(rate, 16000);
    if ch == 1 {
        s
    } else {
        s.chunks(ch as usize)
            .map(|c| c.iter().sum::<f32>() / ch as f32)
            .collect()
    }
}

fn vram() -> String {
    whisper_rs::vulkan::list_devices()
        .iter()
        .map(|x| format!("{} used {} MiB", x.name, (x.vram.total - x.vram.free) >> 20))
        .collect::<Vec<_>>()
        .join("; ")
}

fn norm_words(t: &str) -> Vec<String> {
    t.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn wer(reference: &[String], hyp: &[String]) -> (usize, f64) {
    let (n, m) = (reference.len(), hyp.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for i in 0..=n {
        d[i][0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let c = if reference[i - 1] == hyp[j - 1] { 0 } else { 1 };
            d[i][j] = (d[i - 1][j - 1] + c)
                .min(d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1);
        }
    }
    (d[n][m], d[n][m] as f64 / n.max(1) as f64)
}

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter()
        .position(|x| x == k)
        .and_then(|i| a.get(i + 1))
        .cloned()
}

fn pct(v: &mut Vec<f64>, p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        return 0.0;
    }
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

fn spawn_speech(model: &str) -> Speech {
    let cfg = SpeechConfig {
        model: Some(PathBuf::from(model)),
        vad: None,
        use_gpu: true,
        ..Default::default()
    };
    Speech::spawn(WhisperBackend::new, cfg)
}

fn warm(sp: &Speech, samples: &[f32]) {
    let n = samples.len().min(16000 * 6);
    let t = Instant::now();
    sp.submit(Job {
        priority: Priority::Live,
        audio: samples[..n].to_vec(),
        offset_secs: 0.0,
        language: LanguagePolicy::English,
        hint: String::new(),
        tag: 0,
    });
    loop {
        match sp.recv_timeout(Duration::from_secs(120)) {
            Some(SpeechEvent::Done { .. }) => break,
            Some(SpeechEvent::LoadFailed(e)) | Some(SpeechEvent::Failed { error: e, .. }) => {
                panic!("{e}")
            }
            None => panic!("timeout in warm-up"),
            _ => {}
        }
    }
    println!(
        "warm-up (load + shader compile + first piece): {:.2} s",
        t.elapsed().as_secs_f64()
    );
}

fn stream(a: &[String]) {
    let (model, vadp, wav) = (&a[2], &a[3], &a[4]);
    let max: f64 = opt(a, "--max").map(|x| x.parse().unwrap()).unwrap_or(12.0);
    let pause: f64 = opt(a, "--pause").map(|x| x.parse().unwrap()).unwrap_or(0.5);
    let min: f64 = opt(a, "--min").map(|x| x.parse().unwrap()).unwrap_or(2.0);
    let policy = match opt(a, "--lang").as_deref() {
        Some("idenauto") => LanguagePolicy::AutoIdEn,
        _ => LanguagePolicy::English,
    };
    let samples = read_wav(wav);
    let total = samples.len() as f64 / 16000.0;
    println!(
        "clip {total:.1} s; max {max}, pause {pause}, min {min}; devices {:?}",
        gpu_devices()
    );
    let sp = spawn_speech(model);
    warm(&sp, &samples);
    println!("vram after load: {}", vram());
    let mut vad = SileroVad::new(std::path::Path::new(vadp)).expect("vad");

    let t0 = Instant::now();
    let tick = 0.5f64;
    let mut fed = 0usize; // samples "heard" so far
    let mut ps = 0usize; // start of unsent audio
    let mut submitted: HashMap<u64, (f64, f64, f64, Instant)> = HashMap::new(); // tag -> (piece start s, piece end s, speech end s, release)
    let mut results: Vec<(u64, f64, Vec<am_media::speech::Segment>, f64, f64)> = Vec::new(); // tag, piece_start, segs, wall_done, run secs
    let mut started: HashMap<u64, Instant> = HashMap::new();
    let mut id2tag: HashMap<u64, u64> = HashMap::new();
    let mut vad_ms: Vec<f64> = Vec::new();
    let mut tag = 1u64;
    let pad = 0.25f64;
    let mut step = 0u64;
    loop {
        step += 1;
        let target_t = (step as f64 * tick).min(total);
        let target = (target_t * 16000.0) as usize;
        let wake = t0 + Duration::from_secs_f64(target_t);
        // collect events while waiting
        loop {
            let now = Instant::now();
            if now >= wake {
                break;
            }
            if let Some(ev) = sp.recv_timeout((wake - now).min(Duration::from_millis(50))) {
                handle(ev, &mut started, &mut id2tag, &mut results, &submitted, t0);
            }
        }
        fed = target.max(fed);
        let at_end = fed >= samples.len();
        // silence at the start of the pending region: drop (keep the pad)
        let tail = &samples[ps..fed];
        let tv = Instant::now();
        let ranges = if tail.len() > 8000 {
            vad.speech_ranges(tail).unwrap()
        } else {
            vec![]
        };
        vad_ms.push(tv.elapsed().as_secs_f64() * 1000.0);
        let tail_secs = tail.len() as f64 / 16000.0;
        if ranges.is_empty() {
            let keep = (pad * 16000.0) as usize;
            if tail.len() > keep * 2 {
                ps = fed - keep;
            }
        } else {
            let ls = ranges[0].0;
            let le = ranges.last().unwrap().1;
            let quiet = tail_secs - le;
            let speech_len = le - ls;
            // cut position inside the tail (seconds)
            let mut cut: Option<(f64, f64)> = None; // (end of piece incl. pad, end of speech)
            if speech_len >= max {
                // find the last gap before max, else hard cut at max
                let mut e = ls + max;
                for w in ranges.windows(2) {
                    if w[0].1 - ls <= max && w[1].0 - w[0].1 >= 0.1 {
                        e = w[0].1;
                    }
                }
                cut = Some((e + pad, e));
            } else if (quiet >= pause || at_end)
                && speech_len >= min.min(speech_len.max(0.0))
                && (speech_len >= min || at_end)
            {
                cut = Some(((le + pad).min(tail_secs), le));
            }
            if let Some((ce, se)) = cut {
                let a0 = ((ls - pad).max(0.0) * 16000.0) as usize;
                let a1 = (ce * 16000.0) as usize;
                let piece = tail[a0..a1.min(tail.len())].to_vec();
                let piece_start = (ps + a0) as f64 / 16000.0;
                let speech_end_abs = ps as f64 / 16000.0 + se;
                let id = sp.submit(Job {
                    priority: Priority::Live,
                    audio: piece,
                    offset_secs: piece_start,
                    language: policy,
                    hint: String::new(),
                    tag,
                });
                submitted.insert(
                    tag,
                    (
                        piece_start,
                        ps as f64 / 16000.0 + ce,
                        speech_end_abs,
                        Instant::now(),
                    ),
                );
                id2tag.insert(id, tag);
                tag += 1;
                ps += a1.min(tail.len());
            }
        }
        if at_end && ps >= fed.saturating_sub(8000) {
            break;
        }
        if at_end && step as f64 * tick > total + 3.0 {
            break;
        }
    }
    // wait for all results
    let deadline = Instant::now() + Duration::from_secs(60);
    while results.len() < submitted.len() && Instant::now() < deadline {
        if let Some(ev) = sp.recv_timeout(Duration::from_millis(100)) {
            handle(ev, &mut started, &mut id2tag, &mut results, &submitted, t0);
        }
    }
    println!("vram after run: {}", vram());
    results.sort_by_key(|r| r.0);
    let mut piece_delays = Vec::new();
    let mut seg_delays = Vec::new();
    let mut runs = Vec::new();
    let mut text_all = String::new();
    println!("\n piece | start..end (s) | len | speech end | text at (s) | delay after speech end | model run | text");
    for (tg, pstart, segs, done_wall, run) in &results {
        let (_, pend, se, _) = submitted[tg];
        let delay = done_wall - se;
        piece_delays.push(delay);
        runs.push(*run);
        let txt: String = segs
            .iter()
            .map(|s| s.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        println!(
            " {:3} | {:6.1}..{:6.1} | {:4.1} | {:6.1} | {:6.1} | {:5.1} | {:4.2} | {}",
            tg,
            pstart,
            pend,
            pend - pstart,
            se,
            done_wall,
            delay,
            run,
            txt.chars().take(70).collect::<String>()
        );
        for s in segs {
            // per segment: when speech of that segment ended (clip time) -> text time
            let seg_end = pstart + s.end;
            seg_delays.push(done_wall - seg_end.min(se));
        }
        text_all.push_str(&txt);
        text_all.push(' ');
    }
    println!(
        "\npieces {}; model run time per piece: median {:.2} s, max {:.2} s; delay speech-end->text per piece: median {:.2}, p90 {:.2}, max {:.2}",
        results.len(), pct(&mut runs.clone(), 0.5), pct(&mut runs.clone(), 1.0),
        pct(&mut piece_delays.clone(), 0.5), pct(&mut piece_delays.clone(), 0.9), pct(&mut piece_delays.clone(), 1.0)
    );
    let over15 = seg_delays.iter().filter(|d| **d > 15.0).count();
    println!(
        "per segment (sentence-like, {} segments): median {:.2} s, p90 {:.2} s, max {:.2} s; over 15 s: {}",
        seg_delays.len(), pct(&mut seg_delays.clone(), 0.5), pct(&mut seg_delays.clone(), 0.9), pct(&mut seg_delays.clone(), 1.0), over15
    );
    println!(
        "silero on the growing tail: {} calls, median {:.1} ms, max {:.1} ms",
        vad_ms.len(),
        pct(&mut vad_ms.clone(), 0.5),
        pct(&mut vad_ms.clone(), 1.0)
    );
    if let Some(o) = opt(a, "--out") {
        std::fs::write(o, text_all.trim()).unwrap();
    }
    sp.shutdown();
}

fn handle(
    ev: SpeechEvent,
    started: &mut HashMap<u64, Instant>,
    id2tag: &mut HashMap<u64, u64>,
    results: &mut Vec<(u64, f64, Vec<am_media::speech::Segment>, f64, f64)>,
    submitted: &HashMap<u64, (f64, f64, f64, Instant)>,
    t0: Instant,
) {
    match ev {
        SpeechEvent::Started { id } => {
            started.insert(id, Instant::now());
        }
        SpeechEvent::Done {
            id, tag, segments, ..
        } => {
            let _ = id2tag;
            let run = started
                .get(&id)
                .map(|s| s.elapsed().as_secs_f64())
                .unwrap_or(0.0);
            if let Some((ps, _, _, _)) = submitted.get(&tag) {
                results.push((tag, *ps, segments, t0.elapsed().as_secs_f64(), run));
            }
        }
        SpeechEvent::Failed { error, .. } => println!("FAILED {error}"),
        _ => {}
    }
}

fn run_pass(sp: &Speech, samples: &[f32], vad: &mut SileroVad, maxs: f64) -> (String, f64) {
    let cfg = ChunkerConfig {
        max_secs: maxs,
        ..Default::default()
    };
    let ranges = vad.speech_ranges(samples).unwrap();
    let pieces = pieces_from_ranges(&ranges, samples.len(), &cfg);
    let t = Instant::now();
    let mut ids = HashMap::new();
    for (i, p) in pieces.iter().enumerate() {
        let id = sp.submit(Job {
            priority: Priority::Final,
            audio: samples[p.start..p.end].to_vec(),
            offset_secs: p.start_secs(),
            language: LanguagePolicy::English,
            hint: String::new(),
            tag: i as u64,
        });
        ids.insert(id, i);
    }
    let mut out: Vec<(u64, String)> = Vec::new();
    while out.len() < pieces.len() {
        match sp.recv_timeout(Duration::from_secs(120)) {
            Some(SpeechEvent::Done { tag, segments, .. }) => out.push((
                tag,
                segments
                    .iter()
                    .map(|s| s.text.trim().to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
            )),
            Some(_) => {}
            None => panic!("timeout"),
        }
    }
    out.sort_by_key(|x| x.0);
    let text = out.into_iter().map(|x| x.1).collect::<Vec<_>>().join(" ");
    println!(
        "  max {maxs:>4} s: {} pieces, {:.2} s total, {} words",
        pieces.len(),
        t.elapsed().as_secs_f64(),
        norm_words(&text).len()
    );
    (text, t.elapsed().as_secs_f64())
}

fn sweep(a: &[String]) {
    let (model, vadp, wav) = (&a[2], &a[3], &a[4]);
    let samples = read_wav(wav);
    let sp = spawn_speech(model);
    warm(&sp, &samples);
    let mut vad = SileroVad::new(std::path::Path::new(vadp)).unwrap();
    let (reference, _) = run_pass(&sp, &samples, &mut vad, 28.0);
    let rw = norm_words(&reference);
    println!(
        "reference (28 s pieces): {} words\n{}\n",
        rw.len(),
        reference
    );
    for m in [3.0, 6.0, 12.0, 20.0] {
        let (t, _) = run_pass(&sp, &samples, &mut vad, m);
        let (e, w) = wer(&rw, &norm_words(&t));
        println!(
            "    -> differs from reference: {e} word edits, {:.1} %",
            w * 100.0
        );
        if e > 0 && e < 25 {
            println!("       {t}");
        }
    }
    if let Some(f) = a.get(5) {
        // streamed text file from `stream --out`
        let t = std::fs::read_to_string(f).unwrap();
        let (e, w) = wer(&rw, &norm_words(&t));
        println!("stream text vs reference: {e} edits, {:.1} %", w * 100.0);
    }
    sp.shutdown();
}

fn lang(a: &[String]) {
    let (model, vadp, wav) = (&a[2], &a[3], &a[4]);
    let samples = read_wav(wav);
    let mut vad = SileroVad::new(std::path::Path::new(vadp)).unwrap();
    let ranges = vad.speech_ranges(&samples).unwrap();
    let mut be = WhisperBackend::new();
    use am_media::speech::{Backend, LoadRequest};
    be.load(&LoadRequest {
        model: PathBuf::from(model),
        vad: None,
        use_gpu: true,
    })
    .unwrap();
    // warm
    let _ = be.lang_probs(&samples[..16000 * 5]);
    println!("slice length | slices | not en (top language) | en prob min/median");
    for len in [0.5f64, 1.0, 2.0, 3.0, 5.0, 8.0, 12.0] {
        let mut n = 0;
        let mut wrong = 0;
        let mut wrong_langs: Vec<String> = vec![];
        let mut ens = vec![];
        for (s, e) in &ranges {
            let mut a0 = *s;
            while a0 + len <= *e + 1e-6 {
                let sl = &samples[(a0 * 16000.0) as usize..((a0 + len) * 16000.0) as usize];
                let p = be.lang_probs(sl).unwrap();
                let en = p.iter().find(|x| x.0 == "en").map(|x| x.1).unwrap_or(0.0);
                let best = p.iter().cloned().fold(("".to_string(), -1.0f32), |b, x| {
                    if x.1 > b.1 {
                        x
                    } else {
                        b
                    }
                });
                n += 1;
                ens.push(en as f64);
                if best.0 != "en" {
                    wrong += 1;
                    wrong_langs.push(format!("{}({:.2})", best.0, best.1));
                }
                a0 += len;
            }
        }
        println!(
            "{len:>5} s | {n:>4} | {wrong:>3} {:?} | {:.2}/{:.2}",
            wrong_langs,
            ens.iter().cloned().fold(1.0, f64::min),
            pct(&mut ens.clone(), 0.5)
        );
    }
}

fn dual(a: &[String]) {
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
    let (model, wav) = (&a[2], &a[3]);
    let secs: f64 = a[4].parse().unwrap();
    let samples = std::sync::Arc::new(read_wav(wav));
    let mut cp = WhisperContextParameters::default();
    cp.use_gpu(true);
    println!("vram before: {}", vram());
    let ctx = std::sync::Arc::new(WhisperContext::new_with_params(model, cp).unwrap());
    println!("vram after model: {}", vram());
    let mut live_state = ctx.create_state().unwrap();
    println!("vram after state 1: {}", vram());
    let mut final_state = ctx.create_state().unwrap();
    println!("vram after state 2: {}", vram());
    let piece: Vec<f32> = samples[16000 * 2..16000 * 2 + 16000 * 8].to_vec();
    let run = |st: &mut whisper_rs::WhisperState, audio: &[f32]| -> f64 {
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(Some("en"));
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        p.set_n_threads(4);
        p.set_no_context(true);
        let t = Instant::now();
        st.full(p, audio).unwrap();
        t.elapsed().as_secs_f64()
    };
    run(&mut live_state, &piece); // warm shaders
    let mut alone = vec![];
    for _ in 0..8 {
        alone.push(run(&mut live_state, &piece));
    }
    println!(
        "8 s piece alone: median {:.3} s, max {:.3} s",
        pct(&mut alone.clone(), 0.5),
        pct(&mut alone.clone(), 1.0)
    );
    // final pass in the background: whole clip, over and over (28 s pieces)
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    let samples2 = samples.clone();
    let h = std::thread::spawn(move || {
        let mut passes = 0;
        let mut times = vec![];
        while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
            let t = Instant::now();
            for c in samples2.chunks(16000 * 28) {
                let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
                p.set_language(Some("en"));
                p.set_print_special(false);
                p.set_print_progress(false);
                p.set_print_realtime(false);
                p.set_print_timestamps(false);
                p.set_n_threads(4);
                p.set_no_context(true);
                final_state.full(p, c).unwrap();
            }
            times.push(t.elapsed().as_secs_f64());
            passes += 1;
        }
        (passes, times, final_state)
    });
    std::thread::sleep(Duration::from_millis(500));
    println!("vram during final pass: {}", vram());
    let mut together = vec![];
    let t0 = Instant::now();
    while t0.elapsed().as_secs_f64() < secs {
        together.push(run(&mut live_state, &piece));
        std::thread::sleep(Duration::from_millis(200));
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let (passes, times, _fs) = h.join().unwrap();
    println!(
        "8 s piece while final pass runs: n {}, median {:.3} s, p90 {:.3} s, max {:.3} s",
        together.len(),
        pct(&mut together.clone(), 0.5),
        pct(&mut together.clone(), 0.9),
        pct(&mut together.clone(), 1.0)
    );
    println!(
        "final pass of the 41 s clip (alone it takes ~1.4 s): {passes} passes, times {:?}",
        times
            .iter()
            .map(|x| (x * 100.0).round() / 100.0)
            .collect::<Vec<_>>()
    );
    println!("vram end: {}", vram());
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("stream") => stream(&a),
        Some("sweep") => sweep(&a),
        Some("lang") => lang(&a),
        Some("dual") => dual(&a),
        _ => eprintln!("modes: stream | sweep | lang | dual (see the file header)"),
    }
}
