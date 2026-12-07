//! M6 spike (plan 3.10, F16.3): what a CLI does with text typed while a turn runs.
//! Starts the CLI with a slow first prompt, waits for the busy marker, types a sentence and
//! Enter, then prints the screen 3 s later, every 10 s, and at the end.
//! Usage: cargo run -p am-term --example spike_midturn -- <workdir> <busy marker> <secs> <cli args...>
use am_term::{PtySession, SpawnConfig};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (cwd, marker, secs) = (&a[1], &a[2], a[3].parse::<u64>().unwrap());
    let mut cfg = SpawnConfig::new("cmd.exe");
    cfg.args = std::iter::once("/c".to_string())
        .chain(a[4..].iter().cloned())
        .collect();
    cfg.cwd = Some(cwd.clone().into());
    cfg.rows = 45;
    cfg.cols = 130;
    let s = PtySession::spawn(cfg).unwrap();
    let t0 = Instant::now();
    let at = |t: &Instant| t.elapsed().as_secs_f32();
    let mut trusted = false;
    let mut busy_at: Option<Instant> = None;
    let mut typed_at: Option<Instant> = None;
    let mut dumps = 0u64;
    while t0.elapsed() < Duration::from_secs(secs) && !s.is_exited() {
        let text = s.text();
        if !trusted && text.to_lowercase().contains("trust") {
            println!(
                "=== [{:.1}s] trust dialog, sending Enter ===\n{text}",
                at(&t0)
            );
            let _ = s.write_raw(b"\r");
            trusted = true;
        }
        if busy_at.is_none() && text.contains(marker.as_str()) {
            println!("=== [{:.1}s] busy marker seen ===\n{text}", at(&t0));
            busy_at = Some(Instant::now());
        }
        if let (Some(b), None) = (busy_at, typed_at) {
            if b.elapsed() > Duration::from_secs(6) {
                println!(
                    "=== [{:.1}s] typing mid-turn (busy marker on screen: {}) ===",
                    at(&t0),
                    text.contains(marker.as_str())
                );
                let _ = s.write_raw(b"Also say the word MIDTURN-ZEBRA in your final answer.");
                std::thread::sleep(Duration::from_millis(500));
                let _ = s.write_raw(b"\r");
                // SPIKE_ALTM=1: also press Alt+M (agy: "send immediately") one second later.
                if std::env::var("SPIKE_ALTM").is_ok() {
                    std::thread::sleep(Duration::from_secs(1));
                    println!("=== [{:.1}s] before Alt+M ===\n{}", at(&t0), s.text());
                    let _ = s.write_raw(b"\x1bm");
                }
                typed_at = Some(Instant::now());
                std::thread::sleep(Duration::from_secs(3));
                println!("=== [{:.1}s] 3 s after typing ===\n{}", at(&t0), s.text());
            }
        }
        if let Some(t) = typed_at {
            if t.elapsed().as_secs() / 10 > dumps {
                dumps = t.elapsed().as_secs() / 10;
                println!(
                    "=== [{:.1}s] busy marker on screen: {} ===\n{}",
                    at(&t0),
                    text.contains(marker.as_str()),
                    text
                );
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    println!(
        "=== [{:.1}s] full scrollback ===\n{}",
        at(&t0),
        s.full_text()
    );
    s.kill();
}
