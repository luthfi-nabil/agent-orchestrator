//! M5-B00 spike: one real Claude Code agent (haiku). Records which hook marks a failed tool, what
//! happens to text typed during a turn, and the status-line token fields.
//! `cargo run -p am-engine --example m5_spike -- <floor dir>`; output: `<floor>/spike-out.txt`.
use am_core::registry::NewAgent;
use am_engine::{EngineCommand, EngineConfig, EngineEvent, EngineHandle, FloorView};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).map(String::as_str) == Some("hook") {
        std::process::exit(am_engine::hook::run(
            a.get(2).map(String::as_str).unwrap_or(""),
        ));
    }
    let floor = std::path::PathBuf::from(&a[1]);
    std::fs::create_dir_all(floor.join(".agentmonitor")).unwrap();
    std::fs::write(
        floor.join(".agentmonitor/settings.json"),
        r#"{"tempsEnabled":false}"#,
    )
    .unwrap();
    let (h, mut rx) = EngineHandle::open(&floor, EngineConfig::default()).unwrap();
    let mut view: Option<FloorView> = None;
    let pump = |v: &mut Option<FloorView>,
                rx: &mut tokio::sync::mpsc::UnboundedReceiver<EngineEvent>| {
        while let Ok(e) = rx.try_recv() {
            match e {
                EngineEvent::Floor(x) => *v = Some(*x),
                EngineEvent::Error(m) => println!("ERROR EVENT: {m}"),
                _ => {}
            }
        }
    };
    h.send(EngineCommand::CreateAgent(NewAgent {
        name: "Probe".into(),
        cwd: floor.clone(),
        provider: "claude-code".into(),
        model: "haiku-5.5".into(),
        role: "Test probe".into(),
        goal: "Answer briefly. Do exactly what you are asked.".into(),
        permission_mode: am_core::PermissionMode::Bypass,
        is_temp: false,
        parent: None,
        branch: None,
        token_cap: None,
        command: None,
        allow_api_keys: false,
        skip_permissions: Some(true),
        duty: String::new(),
        fixed_id: None,
    }));
    let st = |v: &Option<FloorView>| {
        v.as_ref()
            .and_then(|v| v.agents.iter().find(|x| x.record.name == "Probe").cloned())
    };
    let t0 = Instant::now();
    let mut id = String::new();
    while t0.elapsed() < Duration::from_secs(150) {
        pump(&mut view, &mut rx);
        if let Some(s) = st(&view) {
            id = s.record.id.clone();
            if s.state == am_core::AgentState::Idle && s.tokens.unwrap_or(0) > 0 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    println!(
        "[{:.1}s] idle after brief id={id}",
        t0.elapsed().as_secs_f32()
    );
    h.send(EngineCommand::QueueAdd { top: false, attachments: vec![], delivery: am_core::queue::Delivery::Idle, agent: id.clone(), text: "Use the Bash tool to run: ls /no-such-dir-zz . Then use the Bash tool to run: python -c \"import time; time.sleep(30)\" . Then answer with the single word FINISHED.".into(), prd_id: None });
    let t1 = Instant::now();
    let mut typed = false;
    let mut seen_active = false;
    while t1.elapsed() < Duration::from_secs(150) {
        pump(&mut view, &mut rx);
        if let Some(s) = st(&view) {
            if s.state == am_core::AgentState::Active {
                seen_active = true;
            }
            if seen_active && !typed && t1.elapsed() > Duration::from_secs(14) {
                if let Some(t) = h.terminal(&id) {
                    println!(
                        "[{:.1}s] typing MIDTURN-ZEBRA into the busy agent",
                        t1.elapsed().as_secs_f32()
                    );
                    let _ = t.write_raw(b"Also say the word MIDTURN-ZEBRA in your final answer.");
                    std::thread::sleep(Duration::from_millis(400));
                    let _ = t.write_raw(b"\r");
                    typed = true;
                }
            }
            if typed
                && seen_active
                && s.state == am_core::AgentState::Idle
                && t1.elapsed() > Duration::from_secs(45)
            {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_secs(3));
    let term = h.terminal(&id).map(|t| t.text()).unwrap_or_default();
    println!("--- terminal ---\n{term}\n--- end ---");
    let tele = floor.join(format!(".agentmonitor/agents/{id}/.telemetry/events.jsonl"));
    std::fs::copy(&tele, floor.join("spike-telemetry.jsonl")).ok();
    println!(
        "telemetry copied; done in {:.1}s",
        t0.elapsed().as_secs_f32()
    );
    h.shutdown();
}
