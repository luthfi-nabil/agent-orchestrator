//! M1-B02 spike: run the real Claude Code CLI in a PTY, type a prompt, then /clear.
//! Usage: cargo run -p am-term --example spike_claude -- <settings.json> <workdir>
use am_term::{PtySession, SpawnConfig};
use std::time::Duration;

fn wait(s: &PtySession, secs: u64, needle: &str) -> bool {
    for _ in 0..secs * 4 {
        if s.text().contains(needle) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut cfg = SpawnConfig::new("cmd.exe");
    cfg.args = vec![
        "/c".into(),
        "claude".into(),
        "--model".into(),
        "haiku".into(),
        "--settings".into(),
        a[1].clone(),
    ];
    cfg.cwd = Some(a[2].clone().into());
    cfg.rows = 40;
    cfg.cols = 120;
    let s = PtySession::spawn(cfg).unwrap();
    std::thread::sleep(Duration::from_secs(8));
    println!("=== after start ===\n{}", s.text());
    // Handle first-run prompts conservatively: just show them.
    s.write_user(b"Reply with exactly: spike-ok").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    s.write_user(b"\r").unwrap();
    let ok = wait(&s, 60, "spike-ok");
    std::thread::sleep(Duration::from_secs(3));
    println!("=== after prompt (found={ok}) ===\n{}", s.text());
    s.inject_line("/clear").unwrap();
    std::thread::sleep(Duration::from_secs(4));
    println!("=== after /clear ===\n{}", s.text());
    s.kill();
}
