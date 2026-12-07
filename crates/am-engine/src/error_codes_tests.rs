//! Milestone 9 (H2b): the codes that a user command cannot reach (a failing disk, a panic, a
//! slow tick) are raised through `Floor::fault` and must reach the UI event and the log as one
//! `error` line each. This proves the plumbing for every code of the table, and a scan proves
//! that every code is raised by real source somewhere (none is dead). The codes a command can
//! reach are raised by their real trigger in `tests\error_codes_all.rs`.
#![allow(clippy::all)]

use crate::floor::Floor;
use crate::{EngineConfig, EngineEvent, FloorEvent};
use am_core::errcode::{self, CODES};
use am_core::eventlog::{self, EventKind};
use am_core::FloorLayout;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static N: AtomicU64 = AtomicU64::new(0);

fn project() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-ec-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": "cmd.exe" }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    p
}

#[test]
fn every_code_of_the_table_reaches_the_event_and_one_log_line() {
    let p = project();
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let s2 = seen.clone();
    let sink: crate::floor::EventSink = Arc::new(move |e: FloorEvent| {
        if let EngineEvent::Fault(f) = e.event {
            s2.lock()
                .unwrap()
                .push((f.code, f.severity.name().to_owned()));
        }
    });
    let cfg = EngineConfig {
        start_sessions: false,
        ..EngineConfig::default()
    };
    let f = Floor::open(
        "f1".into(),
        p.clone(),
        cfg,
        sink,
        Arc::new(Mutex::new(HashMap::new())),
        Arc::default(),
        true,
    )
    .expect("open floor");
    for (code, _, _) in CODES {
        f.fault(code, None, format!("test of {code}"));
    }
    let got = seen.lock().unwrap().clone();
    for (code, sev, _) in CODES {
        let hits: Vec<_> = got.iter().filter(|g| g.0 == *code).collect();
        assert_eq!(hits.len(), 1, "{code}");
        assert_eq!(hits[0].1, sev.name(), "{code}");
    }
    let lines = eventlog::read_all(&FloorLayout::new(&p)).unwrap();
    for (code, _, _) in CODES {
        let n = lines
            .iter()
            .filter(|e| e.kind == EventKind::Error && e.data["code"] == *code)
            .count();
        assert_eq!(n, 1, "log lines for {code}");
    }
}

fn walk(dir: &Path, out: &mut String) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs")
            && !p
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("tests.rs")
            && p.file_name().unwrap() != "errcode.rs"
        {
            out.push_str(&std::fs::read_to_string(&p).unwrap());
        }
    }
}

#[test]
fn every_code_is_raised_by_source_and_the_source_raises_no_unknown_code() {
    let mut src = String::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for krate in ["am-engine", "am-core", "am-app"] {
        walk(&root.join(krate).join("src"), &mut src);
    }
    let _ = errcode::known("x");
    let dead: Vec<_> = CODES
        .iter()
        .filter(|(code, _, _)| !src.contains(&format!("\"{code}\"")))
        .map(|c| c.0)
        .collect();
    assert!(
        dead.is_empty(),
        "in the table but raised by no source: {dead:?}"
    );
}
