//! M12-T02 (F20.5): engine load with hook providers. `#[ignore]`: run on the release build,
//! `AM_SPEED_SECS=300 cargo test --release -p am-engine --test activity_speed -- --ignored --nocapture`.
//! 8 agents each make 20 tool calls a second. The tick time is not readable from outside the
//! engine, so the proxy is the delay from writing a probe hook to the agent's state change
//! and to its `ActivityNew` event (F20.5b: under 2 s), checked every second.

mod common;

use am_core::activity::Detail;
use am_engine::provider::{
    ClaudeProvider, LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry,
};
use am_engine::{EngineCommand, EngineConfig, EngineEvent};
use common::*;
use serde_json::json;
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct FakeClaude;
impl am_engine::Provider for FakeClaude {
    fn name(&self) -> &str {
        "claude"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        am_engine::GenericProvider {
            name: "claude".into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        ClaudeProvider::default().parse_telemetry(line)
    }
    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }
    fn mid_turn_input(&self) -> MidTurnInput {
        MidTurnInput::Join
    }
}

#[test]
#[ignore]
fn eight_agents_twenty_calls_a_second() {
    let secs: u64 = std::env::var("AM_SPEED_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let mut c: EngineConfig = cfg();
    c.limits_path = Some(tmp("spd").join("limits.json"));
    c.poll_limits = false;
    c.trust_folders = false;
    c.providers = vec![Arc::new(FakeClaude)];
    let p = project();
    let f = p.join(".agentmonitor/settings.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["leadProvider"] = json!("claude");
    v["defaultProvider"] = json!("claude");
    v["providerCommands"]["claude"] = json!(shell_cmd());
    std::fs::write(&f, v.to_string()).unwrap();
    let mut r = Rig::open_with(&p, c);
    r.wait("lead", |r| r.running("lead"));
    let ids: Vec<String> = (0..8).map(|i| format!("sp{i}")).collect();
    for id in &ids {
        r.create(id, "claude");
    }
    for id in &ids {
        r.wait("running", |r| r.running(id));
    }
    let tele: Vec<std::path::PathBuf> = ids
        .iter()
        .map(|id| r.h.layout().agent(id).telemetry_events())
        .collect();
    for t in &tele {
        std::fs::create_dir_all(t.parent().unwrap()).unwrap();
    }
    let mut files: Vec<std::fs::File> = tele
        .iter()
        .map(|t| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(t)
                .unwrap()
        })
        .collect();
    for f in files.iter_mut() {
        writeln!(
            f,
            "{}",
            json!({"ev":"SessionStart","payload":{"source":"startup"}})
        )
        .unwrap();
        writeln!(
            f,
            "{}",
            json!({"ev":"UserPromptSubmit","payload":{"prompt":"load"}})
        )
        .unwrap();
    }
    for id in &ids {
        r.h.send(EngineCommand::ActivityLoad {
            agent: id.clone(),
            before: None,
            limit: 0,
        });
    }
    let start = Instant::now();
    let mut n = 0u64;
    let mut worst_lag = Duration::ZERO;
    let mut lags: Vec<(u64, u128)> = vec![];
    let mut seen_calls = 0u64;
    let mut next_probe = Instant::now();
    let mut probe_sent: Option<Instant> = None;
    while start.elapsed().as_secs() < secs {
        // one 100 ms slice: 2 calls per agent (20 a second)
        let slice = Instant::now();
        for (i, f) in files.iter_mut().enumerate() {
            for k in 0..2 {
                n += 1;
                let id = format!("c{n}");
                writeln!(f, "{}", json!({"ev":"PreToolUse","payload":{"tool_name":"Read","tool_use_id":id,"tool_input":{"file_path":format!("src/f{i}_{k}.rs")}}})).unwrap();
                writeln!(f, "{}", json!({"ev":"PostToolUse","payload":{"tool_name":"Read","tool_use_id":id,"tool_response":{}}})).unwrap();
            }
        }
        // drain, count new tool entries, measure lag of the probe (a marker tool name)
        r.drain();
        for e in r.events.drain(..) {
            if let EngineEvent::ActivityNew { entries, .. } = e {
                for en in entries {
                    if let Detail::Tool { tool, .. } = &en.detail {
                        seen_calls += 1;
                        if tool == "ProbeTool" {
                            if let Some(t0) = probe_sent.take() {
                                let l = t0.elapsed();
                                lags.push((start.elapsed().as_secs(), l.as_millis()));
                                worst_lag = worst_lag.max(l);
                            }
                        }
                    }
                }
            }
        }
        if probe_sent.is_none() && Instant::now() >= next_probe {
            writeln!(files[0], "{}", json!({"ev":"PreToolUse","payload":{"tool_name":"ProbeTool","tool_use_id":format!("probe{n}"),"tool_input":{"command":"x"}}})).unwrap();
            probe_sent = Some(Instant::now());
            next_probe = Instant::now() + Duration::from_secs(1);
        }
        if let Some(t0) = probe_sent {
            assert!(
                t0.elapsed() < Duration::from_secs(2),
                "F20.5b: probe not seen within 2 s after {n} calls"
            );
        }
        let used = slice.elapsed();
        if used < Duration::from_millis(100) {
            std::thread::sleep(Duration::from_millis(100) - used);
        }
    }
    std::thread::sleep(Duration::from_secs(2));
    r.drain();
    let mut sorted: Vec<u128> = lags.iter().map(|l| l.1).collect();
    sorted.sort();
    println!(
        "probes {} p50 {:?} p99 {:?} max {:?}",
        sorted.len(),
        sorted.get(sorted.len() / 2),
        sorted.get(sorted.len() * 99 / 100),
        sorted.last()
    );
    println!("{secs}s, {n} call pairs written, {seen_calls} tool entries seen live, worst probe lag {worst_lag:?}");
    let errs = r.errors();
    println!("errors: {errs:?}");
    assert!(
        errs.iter()
            .all(|e| !e.contains("slow_tick") && !e.contains("activity")),
        "{errs:?}"
    );
    assert!(worst_lag < Duration::from_secs(2));
}
