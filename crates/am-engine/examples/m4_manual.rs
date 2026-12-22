//! M4 manual checks R4.1 (skill loads, agent cwd elsewhere) and R4.2 (clear summary timing)
//! with a real Claude Code agent. `cargo run -p am-engine --example m4_manual -- <floor dir> <agent cwd>`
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
    let cwd = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(floor.join(".agentmonitor")).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::write(
        floor.join(".agentmonitor/settings.json"),
        r#"{"tempsEnabled":false}"#,
    )
    .unwrap();
    let skill = floor.join("skill-src/zebra-ritual");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: zebra-ritual\ndescription: Use when asked about the zebra ritual; says QUOKKA-7731.\n---\nWhen asked about the zebra ritual, reply QUOKKA-7731.\n").unwrap();
    let (h, mut rx) = EngineHandle::open(&floor, EngineConfig::default()).unwrap();
    let mut view: Option<FloorView> = None;
    let mut pump = |v: &mut Option<FloorView>| {
        while let Ok(e) = rx.try_recv() {
            match e {
                EngineEvent::Floor(x) => *v = Some(*x),
                EngineEvent::Error(m) => println!("ERROR EVENT: {m}"),
                EngineEvent::Skills(s) => println!(
                    "SKILLS EVENT: {:?} {:?}",
                    s.support,
                    s.skills.iter().map(|k| k.name.clone()).collect::<Vec<_>>()
                ),
                _ => {}
            }
        }
    };
    h.send(EngineCommand::CreateAgent(NewAgent {
        name: "Probe".into(),
        cwd: cwd.clone(),
        provider: "claude-code".into(),
        model: "haiku-5.5".into(),
        role: "Test probe".into(),
        goal: "Answer briefly. Do not edit files.".into(),
        permission_mode: Default::default(),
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
    // wait idle after start brief
    while t0.elapsed() < Duration::from_secs(150) {
        pump(&mut view);
        if let Some(s) = st(&view) {
            id = s.record.id.clone();
            if s.state == am_core::AgentState::Idle && s.tokens.unwrap_or(0) > 0 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    println!(
        "[{:.1}s] probe idle id={id} view={:?}",
        t0.elapsed().as_secs_f32(),
        st(&view).map(|s| (s.state, s.tokens, s.model_seen))
    );
    // install skill, restart so a new session scans it
    h.send(EngineCommand::InstallSkill {
        agent: id.clone(),
        source: skill.clone(),
        replace: true,
    });
    std::thread::sleep(Duration::from_secs(1));
    pump(&mut view);
    h.send(EngineCommand::RestartAgent(id.clone()));
    std::thread::sleep(Duration::from_secs(5));
    let t1 = Instant::now();
    while t1.elapsed() < Duration::from_secs(120) {
        pump(&mut view);
        if let Some(s) = st(&view) {
            if s.state == am_core::AgentState::Idle && s.running {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    println!("[restart idle after {:.1}s]", t1.elapsed().as_secs_f32());
    h.send(EngineCommand::ChatPost { to: vec![id.clone()], attachments: vec![], in_reply_to: None, chosen: vec![], prd_id: None,
        text: "skills

List the names of every skill available to you in this session (the Skill tool list). Also say what the skill zebra-ritual replies with, if you have it. Answer in one short chat message; no file edits.".into() });
    let t2 = Instant::now();
    let mut seen_active = false;
    while t2.elapsed() < Duration::from_secs(150) {
        pump(&mut view);
        if let Some(s) = st(&view) {
            if s.state == am_core::AgentState::Active {
                seen_active = true;
            }
            if seen_active && s.state == am_core::AgentState::Idle && s.inbox_backlog == 0 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let term = h.terminal(&id).map(|t| t.text()).unwrap_or_default();
    println!(
        "[R4.1 answered after {:.1}s] terminal contains zebra-ritual: {}  QUOKKA-7731: {}",
        t2.elapsed().as_secs_f32(),
        term.contains("zebra-ritual"),
        term.contains("QUOKKA-7731")
    );
    println!("--- R4.1 terminal ---\n{term}\n--- end ---");
    // R4.2
    let t3 = Instant::now();
    h.send(EngineCommand::ClearAgent(id.clone()));
    let log = floor.join(".agentmonitor/log.jsonl");
    loop {
        pump(&mut view);
        let l = std::fs::read_to_string(&log).unwrap_or_default();
        if l.contains("summary-done") || t3.elapsed() > Duration::from_secs(240) {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    println!(
        "[R4.2 summary-done after {:.1}s]",
        t3.elapsed().as_secs_f32()
    );
    std::thread::sleep(Duration::from_secs(8));
    pump(&mut view);
    for l in std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .filter(|l| {
            l.contains("summary")
                || l.contains("clear")
                || l.contains("restart")
                || l.contains("inject")
        })
    {
        println!("LOG {l}");
    }
    let ho = floor.join(format!(".agentmonitor/agents/{id}/handoff.md"));
    println!(
        "--- handoff.md ---\n{}",
        std::fs::read_to_string(ho).unwrap_or_default()
    );
    h.shutdown();
}
