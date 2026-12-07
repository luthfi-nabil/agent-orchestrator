//! Spike: run a program in a PTY and print the screen after N seconds.
//! Usage: spike_screen <cwd> <secs> <program> [args...]
//! `@@` in an argument becomes the Windows verbatim prefix. `SPIKE_KEYS=down,enter,text` types keys.
use am_term::{PtySession, SpawnConfig};
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut cfg = SpawnConfig::new(a[3].clone());
    cfg.args = a[4..].iter().map(|x| x.replace("@@", r"\\?\")).collect();
    cfg.cwd = Some(a[1].clone().into());
    cfg.env_remove = std::env::vars()
        .map(|(k, _)| k)
        .filter(|k| k.starts_with("CLAUDE") || k.starts_with("ANTHROPIC"))
        .collect();
    cfg.rows = 40;
    cfg.cols = 120;
    let s = PtySession::spawn(cfg).unwrap();
    std::thread::sleep(Duration::from_secs(a[2].parse().unwrap()));
    if let Ok(keys) = std::env::var("SPIKE_KEYS") {
        println!("=== before keys ===\n{}", s.text());
        for k in keys.split(',') {
            let b: &[u8] = match k {
                "down" => b"\x1b[B",
                "up" => b"\x1b[A",
                "enter" => b"\r",
                other => other.as_bytes(),
            };
            s.write_user(b).unwrap();
            std::thread::sleep(Duration::from_millis(400));
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    println!("=== screen ===\n{}\n=== end ===", s.text());
    s.kill();
}
