//! End-to-end check against the real Claude Code CLI (uses a little quota, model haiku).
//! `cargo run -p am-engine --example e2e_claude -- <empty project dir>`
//! The example binary doubles as the hook helper: `e2e_claude hook <event>`.

use am_engine::{EngineCommand, EngineConfig, EngineEvent, EngineHandle, FloorView};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).map(String::as_str) == Some("hook") {
        std::process::exit(am_engine::hook::run(
            a.get(2).map(String::as_str).unwrap_or(""),
        ));
    }
    let project = std::path::PathBuf::from(&a[1]);
    std::fs::create_dir_all(project.join(".agentmonitor")).unwrap();
    std::fs::write(
        project.join(".agentmonitor").join("settings.json"),
        r#"{"leadModel":"haiku-5.5"}"#,
    )
    .unwrap();
    let (h, mut rx) = EngineHandle::open(&project, EngineConfig::default()).unwrap();
    let mut view: Option<FloorView> = None;
    let mut pump = |view: &mut Option<FloorView>| {
        while let Ok(e) = rx.try_recv() {
            match e {
                EngineEvent::Floor(v) => *view = Some(*v),
                EngineEvent::Error(m) => println!("ERROR EVENT: {m}"),
                _ => {}
            }
        }
    };
    let lead = |v: &Option<FloorView>| {
        v.as_ref()
            .and_then(|v| v.agents.iter().find(|a| a.record.id == "lead").cloned())
    };
    let wait = |what: &str,
                secs: u64,
                view: &mut Option<FloorView>,
                pump: &mut dyn FnMut(&mut Option<FloorView>),
                f: &dyn Fn(&Option<FloorView>) -> bool| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            pump(view);
            if f(view) {
                println!("[{:>5.1}s] ok: {what}", t.elapsed().as_secs_f32());
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        println!(
            "TIMEOUT: {what}\n--- terminal ---\n{}",
            h.terminal("lead").map(|t| t.text()).unwrap_or_default()
        );
        false
    };

    // 1. start brief runs: lead becomes active then idle, with numbers from the status line
    wait("lead active", 90, &mut view, &mut pump, &|v| {
        lead(v).is_some_and(|l| l.state == am_core::AgentState::Active)
    });
    wait(
        "lead idle after start brief",
        120,
        &mut view,
        &mut pump,
        &|v| {
            lead(v)
                .is_some_and(|l| l.state == am_core::AgentState::Idle && l.tokens.unwrap_or(0) > 0)
        },
    );
    println!(
        "lead: {:?}",
        lead(&view).map(|l| (
            l.state,
            l.last_tool,
            l.tokens,
            l.cost_usd,
            l.context_pct,
            l.model_seen
        ))
    );

    // 2. a user message wakes it
    h.send(EngineCommand::ChatPost {
        to: vec![],
        text: "ping

Reply in chat with the single word pong. Do not use any tool."
            .into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: None,
    });
    wait("lead active on wake", 60, &mut view, &mut pump, &|v| {
        lead(v).is_some_and(|l| l.state == am_core::AgentState::Active)
    });
    wait("wake handled and idle", 120, &mut view, &mut pump, &|v| {
        lead(v).is_some_and(|l| l.state == am_core::AgentState::Idle && l.inbox_backlog == 0)
    });
    let done = project.join(".agentmonitor/agents/lead/inbox/.done");
    println!(
        "inbox/.done files: {:?}",
        std::fs::read_dir(&done).map(|d| d.count())
    );
    println!(
        "terminal tail:\n{}",
        h.terminal("lead").map(|t| t.text()).unwrap_or_default()
    );
    println!(
        "telemetry lines: {:?}",
        std::fs::read_to_string(project.join(".agentmonitor/agents/lead/.telemetry/events.jsonl"))
            .map(|s| s.lines().count())
    );

    // 3. restart survival: close the app, reopen the folder, the conversation continues
    h.shutdown();
    let (h, mut rx) = EngineHandle::open(&project, EngineConfig::default()).unwrap();
    let mut view: Option<FloorView> = None;
    let mut pump = |view: &mut Option<FloorView>| {
        while let Ok(e) = rx.try_recv() {
            if let EngineEvent::Floor(v) = e {
                *view = Some(*v);
            }
        }
    };
    let t = Instant::now();
    let mut resumed = false;
    while t.elapsed() < Duration::from_secs(60) {
        pump(&mut view);
        let txt = h
            .terminal("lead")
            .map(|t| t.full_text())
            .unwrap_or_default();
        if txt.contains("pong") {
            resumed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("RESUME shows earlier conversation: {resumed}");
    let spawn_line = std::fs::read_to_string(project.join(".agentmonitor/log.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("\"spawn\""))
        .next_back()
        .unwrap_or("")
        .to_owned();
    println!(
        "last spawn log: {}",
        &spawn_line[..spawn_line.len().min(600)]
    );
    h.shutdown();
}
