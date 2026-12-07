//! Milestone 12 tester additions (F20.4g paging by 500, F20.2e on disk, M12-T02 speed).
//! The speed tests are `#[ignore]`: run them on the release build with
//! `cargo test --release -p am-core --test activity_m12 -- --ignored --nocapture`.

use am_core::activity::{append, kind, load_page, search, Query, Record};
use am_core::layout::{AgentLayout, FloorLayout};
use std::time::Instant;

fn tmp(label: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "am-m12-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn layout(label: &str) -> (std::path::PathBuf, AgentLayout) {
    let d = tmp(label);
    let a = FloorLayout::new(&d).agent("a");
    (d, a)
}

fn rec(seq: u64, kind: &str, turn: Option<u64>) -> Record {
    Record::new(
        seq,
        &format!("2026-11-17T10:00:{:02}.000Z", seq % 60),
        kind,
        turn,
        "hook",
    )
}

#[test]
fn the_tab_opens_with_500_and_load_older_adds_500_until_the_oldest() {
    let (d, a) = layout("page");
    for i in 1..=1300u64 {
        append(
            &a,
            &rec(i, kind::MSG_IN, None)
                .with("from", "x")
                .with("subject", format!("s{i}")),
            10 * 1024 * 1024,
        )
        .unwrap();
    }
    let p1 = load_page(&a, None, 500);
    assert_eq!(p1.entries.len(), 500);
    assert_eq!(p1.entries.last().unwrap().seq, 1300);
    assert!(p1.has_older);
    let p2 = load_page(&a, Some(p1.entries[0].seq), 500);
    assert_eq!(p2.entries.len(), 500);
    assert_eq!(p2.entries.last().unwrap().seq, p1.entries[0].seq - 1);
    assert!(p2.has_older);
    let p3 = load_page(&a, Some(p2.entries[0].seq), 500);
    assert_eq!(p3.entries.len(), 300);
    assert_eq!(p3.entries[0].seq, 1);
    assert!(!p3.has_older, "the oldest file is reached");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_masked_secret_is_in_no_activity_file_after_rotation() {
    let (d, a) = layout("secret");
    let secret = "hunter2-very-secret";
    am_core::eventlog::register_mask(secret);
    let s = am_core::activity::mask(&format!("deploy --token {secret}"));
    am_core::eventlog::unregister_mask(secret);
    assert!(!s.contains(secret) && s.contains("***"));
    for i in 1..=60u64 {
        append(
            &a,
            &rec(i, kind::TOOL_START, Some(1))
                .with("tool", "Bash")
                .with("input", s.clone()),
            2000,
        )
        .unwrap();
    }
    let dir = a.activity().parent().unwrap().to_path_buf();
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let t = std::fs::read_to_string(f.path()).unwrap_or_default();
        assert!(!t.contains(secret), "{:?}", f.path());
    }
    let _ = std::fs::remove_dir_all(d);
}

/// M12-T02: four full files (4 x 10 MB), the tab opens < 300 ms, a search of all history < 3 s.
#[test]
#[ignore]
fn speed_four_full_files_open_and_search() {
    let (d, a) = layout("speed");
    let cap = 10 * 1024 * 1024;
    let mut seq = 0u64;
    let pad = "p".repeat(400);
    // 3 rotated files + a current one, each close to 10 MB
    let mut oldest = 0;
    while !a.activity_old(3).exists()
        || std::fs::metadata(a.activity())
            .map(|m| m.len())
            .unwrap_or(0)
            < cap - 2000
    {
        seq += 1;
        let r = if seq % 2 == 0 {
            rec(seq, kind::TOOL_START, Some(seq / 20))
                .with("tool", "Bash")
                .with("input", format!("cmd {seq} {pad}"))
        } else {
            rec(seq, kind::TOOL_END, Some(seq / 20))
                .with("ref", seq - 1)
                .with("ok", true)
                .with("ms", 5)
        };
        append(&a, &r, cap).unwrap();
        if oldest == 0 && a.activity_old(1).exists() {
            oldest = seq;
        }
    }
    let total: u64 = [
        a.activity(),
        a.activity_old(1),
        a.activity_old(2),
        a.activity_old(3),
    ]
    .iter()
    .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
    .sum();
    println!("files total {} MB, {} records", total / 1_048_576, seq);
    let t = Instant::now();
    let p = load_page(&a, None, 500);
    let open = t.elapsed();
    println!("open tab: {} entries in {open:?}", p.entries.len());
    assert!(open.as_millis() < 300, "open {open:?}");
    // a needle only in the first record of the oldest kept file
    let (hits, _) = search(
        &a,
        &Query {
            text: "cmd 2 ".into(),
            ..Default::default()
        },
    );
    let t = Instant::now();
    let (hits2, _) = search(
        &a,
        &Query {
            text: "zzz-not-there".into(),
            ..Default::default()
        },
    );
    let miss = t.elapsed();
    println!(
        "search all history (miss, reads every file): {miss:?}; sample hits {}",
        hits.len() + hits2.len()
    );
    assert!(miss.as_secs() < 3, "search {miss:?}");
    let _ = std::fs::remove_dir_all(d);
}
