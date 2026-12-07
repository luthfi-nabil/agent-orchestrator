//! M2-B08 spike helper: start any CLI in a PTY, dump the screen at steps, optionally type text.
//! Usage: spike_provider <workdir> <wait_secs> <type_text|-> <program> [args...]
//! Prints the screen after the start wait and again after typing (plain typing, then Enter).
use am_term::{PtySession, SpawnConfig};
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let wait: u64 = a[2].parse().unwrap_or(10);
    let mut cfg = SpawnConfig::new(a[4].clone());
    cfg.args = a[5..].to_vec();
    cfg.cwd = Some(a[1].clone().into());
    cfg.rows = 40;
    cfg.cols = 120;
    cfg.env_remove = vec!["ANTHROPIC_API_KEY".into()];
    let s = PtySession::spawn(cfg).unwrap();
    std::thread::sleep(Duration::from_secs(wait));
    println!(
        "=== after start ({}s, {} bytes) ===\n{}",
        wait,
        s.output_bytes(),
        s.text()
    );
    if a[3] == "ENTER" {
        // Answer a first-run dialog with Enter, then watch.
        s.write_user(&[13u8]).unwrap();
        std::thread::sleep(Duration::from_secs(wait));
        println!(
            "=== after Enter on dialog ({}s) ===
{}",
            wait,
            s.text()
        );
    } else if a[3] != "-" {
        s.write_user(a[3].as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        println!("=== after typing, before Enter ===\n{}", s.text());
        s.write_user(b"\r").unwrap();
        std::thread::sleep(Duration::from_secs(wait));
        println!("=== after Enter ({}s) ===\n{}", wait, s.text());
    }
    s.kill();
}
