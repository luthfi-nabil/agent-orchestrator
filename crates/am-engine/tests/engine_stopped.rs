//! Milestone 9 (H2f): a panic on the engine thread reaches the UI as `EngineStopped` with the
//! first line of the message, within 2 seconds, and the handle does not hang when shut down.

mod common;

use am_engine::{EngineConfig, EngineEvent};
use common::*;
use std::time::{Duration, Instant};

#[test]
fn a_panic_on_the_engine_thread_sends_engine_stopped_within_two_seconds() {
    let p = project();
    let t = Instant::now();
    let mut r = Rig::open_with(
        &p,
        EngineConfig {
            test_panic: true,
            ..cfg()
        },
    );
    loop {
        r.drain();
        if let Some(line) = r.events.iter().find_map(|e| match e {
            EngineEvent::EngineStopped(l) => Some(l.clone()),
            _ => None,
        }) {
            assert_eq!(line, "test panic on the engine thread");
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(2),
            "no engine-stopped event in 2 s"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let t = Instant::now();
    r.h.shutdown();
    assert!(
        t.elapsed() < Duration::from_secs(5),
        "shutdown hung after the panic"
    );
}
