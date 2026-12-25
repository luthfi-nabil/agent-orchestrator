//! Exercise the internal parser and page builder without starting a platform client.
use am_engine::bots::api;
use std::time::{Duration, Instant};

mod auth {
    pub(super) const OP: &str = "Operator access required.";
}
#[path = "../src/bots/commands.rs"]
mod commands;

#[test]
fn role_and_utf8_boundaries() {
    for line in ["/send lead hi", "/ask hi", "/summary", "/cancel item"] {
        assert_eq!(
            commands::parse(line, false).err().as_deref(),
            Some(auth::OP)
        );
    }
    assert!(!commands::help(false).contains("/summary"));
    assert!(commands::help(true).contains("/summary"));
    let input = format!("/SEND \"A B\" {}", "🌍".repeat(1000));
    let parsed = commands::parse(&input, true).unwrap();
    assert_eq!(parsed.arg, "A B");
    assert_eq!(parsed.body.len(), 4000);
    assert!(parsed.verb.submits_prompt());
    assert!(commands::parse(&(input + "x"), true).is_err());
    assert_eq!(commands::copied_name("../private.txt"), commands::HIDDEN);
    assert_eq!(commands::field("D:\\local\\private"), commands::HIDDEN);
}

#[test]
fn exact_page_boundary_has_no_empty_payload() {
    let body = "🌍 ".repeat(590);
    let pages = commands::pages(&commands::prose(&body));
    assert_eq!(pages, vec![body]);
}

#[test]
fn independent_slow_consumer() {
    let (tx, rx) = std::sync::mpsc::sync_channel(2);
    let peer = std::thread::spawn(move || {
        let status = rx.recv().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(status, commands::help(false));
        rx.recv().unwrap()
    });
    let start = Instant::now();
    tx.try_send(commands::help(false)).unwrap();
    let query = commands::parse("/usage", false).unwrap();
    assert!(!query.verb.submits_prompt());
    tx.try_send("/usage".to_string()).unwrap();
    assert_eq!(peer.join().unwrap(), "/usage");
    assert!(start.elapsed() < Duration::from_secs(5));
}
