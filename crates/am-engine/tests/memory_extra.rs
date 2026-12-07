//! Milestone 4 tester additions (F6.1-F7.1): clear timeout and paused path, cap setting, compact,
//! verbatim archive, handoff order, restart survival, skills edge cases. A shell stands in for the CLI.

mod common;
use common::{shell_cmd, tmp};

use am_core::eventlog::{self, EventKind};
use am_core::registry::NewAgent;
use am_engine::{EngineCommand, EngineConfig, EngineEvent, EngineHandle};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

fn memory_cfg() -> EngineConfig {
    EngineConfig {
        tick: Duration::from_millis(30),
        scan_every: 2,
        quiet: Duration::from_millis(700),
        typing_guard: Duration::from_millis(0),
        note_wake_after: Duration::from_secs(3600),
        clear_summary_timeout: Duration::from_secs(10),
        memory_check_every: Duration::from_millis(300),
        ..EngineConfig::default()
    }
}

fn project_capped(memory_cap: u64) -> PathBuf {
    let p = tmp("proj");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": shell_cmd() }, "memoryCapBytes": memory_cap
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    p
}

struct Rig {
    h: EngineHandle,
    rx: UnboundedReceiver<EngineEvent>,
    events: Vec<EngineEvent>,
    project: PathBuf,
}

impl Rig {
    fn open(project: &Path) -> Rig {
        let (h, rx) = EngineHandle::open(project, memory_cfg()).unwrap();
        Rig {
            h,
            rx,
            events: vec![],
            project: project.to_path_buf(),
        }
    }
    fn drain(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            self.events.push(e);
        }
    }
    fn wait(&mut self, what: &str, f: impl Fn(&mut Rig) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(30) {
            self.drain();
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for: {what}");
    }
    fn agent_dir(&self, id: &str) -> PathBuf {
        self.project.join(".agentmonitor").join("agents").join(id)
    }
    fn create(&mut self, name: &str) {
        self.h.send(EngineCommand::CreateAgent(NewAgent {
            name: name.into(),
            cwd: self.project.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "tester".into(),
            goal: "test".into(),
            ..Default::default()
        }));
        let id = name.to_lowercase();
        self.wait("agent folder", |r| {
            r.agent_dir(&id).join("handoff.md").exists()
        });
    }
    fn memory_event(&self, agent: &str) -> Option<am_core::memory::MemoryView> {
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Memory(m) if m.agent == agent => Some(m.view.clone()),
            _ => None,
        })
    }
    fn skills_event(&self, agent: &str) -> Option<am_engine::SkillsView> {
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Skills(s) if s.agent == agent => Some(s.clone()),
            _ => None,
        })
    }
}

fn clear_stages(p: &Path, agent: &str) -> Vec<String> {
    let l = am_core::FloorLayout::new(p);
    eventlog::read_all(&l)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == EventKind::Clear && e.agent.as_deref() == Some(agent))
        .map(|e| {
            e.data
                .get("stage")
                .or_else(|| e.data.get("method"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

fn clear_results(p: &Path, agent: &str) -> Vec<String> {
    let l = am_core::FloorLayout::new(p);
    eventlog::read_all(&l)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == EventKind::Clear && e.agent.as_deref() == Some(agent))
        .filter_map(|e| {
            e.data
                .get("result")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
        .collect()
}

fn skill_src(name: &str, desc: &str) -> PathBuf {
    let src = tmp("skill").join(name);
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {desc}\n---\nbody\n"),
    )
    .unwrap();
    src
}

fn wait_reset(r: &mut Rig, first: &std::sync::Arc<am_term::PtySession>) {
    r.wait("reset", |r| {
        r.h.terminal("ann")
            .map(|t| !std::sync::Arc::ptr_eq(&t, first))
            .unwrap_or(false)
    });
}

#[test]
fn clear_with_a_paused_queue_skips_the_prompt_stamps_and_resets() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("running", |r| r.h.terminal("ann").is_some());
    let first = r.h.terminal("ann").unwrap();
    r.h.send(EngineCommand::QueuePause("ann".into()));
    std::thread::sleep(Duration::from_millis(300));
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    wait_reset(&mut r, &first);
    let stages = clear_stages(&p, "ann");
    assert!(!stages.iter().any(|s| s == "summary"), "{stages:?}");
    assert!(clear_results(&p, "ann")
        .iter()
        .any(|x| x.contains("paused")));
    let h = std::fs::read_to_string(r.agent_dir("ann").join("handoff.md")).unwrap();
    assert!(h.contains("## context-clear |"));
}

#[test]
fn clear_summary_timeout_gives_up_and_resets_without_leaving_the_prompt() {
    let p = project_capped(32 * 1024);
    let mut c = memory_cfg();
    c.clear_summary_timeout = Duration::from_millis(0);
    let (h, rx) = EngineHandle::open(&p, c).unwrap();
    let mut r = Rig {
        h,
        rx,
        events: vec![],
        project: p.clone(),
    };
    r.create("Ann");
    r.wait("running", |r| r.h.terminal("ann").is_some());
    let first = r.h.terminal("ann").unwrap();
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    wait_reset(&mut r, &first);
    let res = clear_results(&p, "ann");
    assert!(res.iter().any(|x| x.contains("timed out")), "{res:?}");
    let q = std::fs::read_to_string(r.agent_dir("ann").join("queue.json")).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&q).unwrap_or_default();
    let open_summary = v["items"].as_array().into_iter().flatten().any(|i| {
        i["text"]
            .as_str()
            .is_some_and(|t| t.contains("about to be cleared"))
            && matches!(i["state"].as_str(), Some("queued" | "delivering"))
    });
    assert!(!open_summary, "{q}");
}

#[test]
fn clear_of_an_unknown_agent_changes_nothing() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.h.send(EngineCommand::ClearAgent("ghost".into()));
    std::thread::sleep(Duration::from_millis(500));
    r.drain();
    assert!(clear_stages(&p, "ghost").is_empty());
}

#[test]
fn set_memory_cap_persists_enforces_minimum_and_trims_agents() {
    let p = project_capped(1024 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    let mem = r.agent_dir("ann").join("memory.md");
    let mut s = String::from("# Memory\n\n## Rules (never moved)\n- r1\n\n## Notes\n");
    for i in 0..80 {
        s.push_str(&format!("- n{i:02} {}\n", "q".repeat(40)));
    }
    std::fs::write(&mem, &s).unwrap();
    r.h.send(EngineCommand::SetMemoryCap(10)); // below the minimum: clamped to 2048
    r.wait("trimmed", |_| {
        std::fs::metadata(&mem)
            .map(|m| m.len() <= 2048)
            .unwrap_or(false)
    });
    let after = std::fs::read_to_string(&mem).unwrap();
    assert!(after.contains("- r1\n") && after.contains("n79") && !after.contains("n00 "));
    let settings = std::fs::read_to_string(p.join(".agentmonitor").join("settings.json")).unwrap();
    assert!(settings.contains("2048"), "{settings}");
    r.wait("view cap", |r| {
        r.memory_event("ann").is_some_and(|v| v.cap_bytes == 2048)
    });
}

#[test]
fn set_chat_confirm_floor_persists() {
    let p = project_capped(1024 * 1024);
    let mut r = Rig::open(&p);
    r.h.send(EngineCommand::SetChatConfirmFloor(false));
    r.wait("saved", |_| {
        std::fs::read_to_string(p.join(".agentmonitor").join("settings.json")).is_ok_and(|s| {
            s.contains("\"chatConfirmFloorPost\": false")
                || s.contains("\"chatConfirmFloorPost\":false")
        })
    });
}

#[test]
fn compact_now_always_reports_a_view() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.h.send(EngineCommand::CompactMemory("ann".into()));
    r.wait("view", |r| r.memory_event("ann").is_some());
    assert_eq!(r.memory_event("ann").unwrap().cap_bytes, 32 * 1024);
}

#[test]
fn rules_only_file_over_cap_is_never_cut_and_unicode_note_is_archived_verbatim() {
    let p = project_capped(2048);
    let mut r = Rig::open(&p);
    r.create("Ann");
    let mem = r.agent_dir("ann").join("memory.md");
    let rules: String = (0..80)
        .map(|i| format!("- rule {i} {}\n", "r".repeat(40)))
        .collect();
    let body = format!("# M\n\n## Rules (never moved)\n{rules}");
    std::fs::write(&mem, &body).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(std::fs::read_to_string(&mem).unwrap(), body);
    assert!(!r.agent_dir("ann").join("memory-archive-raw.md").exists());
    let note = "- caf\u{e9} \u{65e5}\u{672c}\u{8a9e}  two  spaces\ttab \u{1f600}\n";
    let mut s = body.clone();
    s.push_str("\n## Notes\n");
    s.push_str(note);
    for i in 0..30 {
        s.push_str(&format!("- later {i} {}\n", "w".repeat(40)));
    }
    std::fs::write(&mem, &s).unwrap();
    r.wait("archived", |r| {
        r.agent_dir("ann").join("memory-archive-raw.md").exists()
    });
    let raw = std::fs::read_to_string(r.agent_dir("ann").join("memory-archive-raw.md")).unwrap();
    assert!(raw.contains(note), "{raw}");
    let after = std::fs::read_to_string(&mem).unwrap();
    assert!(after.contains(&rules), "Rules part changed");
}

#[test]
fn handoff_keeps_newest_twelve_by_touched_not_by_file_order() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    let hp = r.agent_dir("ann").join("handoff.md");
    let mut s = String::from("# H\n");
    for i in (0..14).rev() {
        s.push_str(&format!(
            "\n## W-{i} | t\n_touched: 2026-11-{:02}T09:00:00Z_\nState: s\n",
            i + 1
        ));
    }
    std::fs::write(&hp, s).unwrap();
    r.wait("trimmed", |_| {
        std::fs::read_to_string(&hp)
            .map(|t| t.matches("\n## W-").count() == 12)
            .unwrap_or(false)
    });
    let after = std::fs::read_to_string(&hp).unwrap();
    assert!(
        after.contains("## W-13 |") && !after.contains("## W-0 |") && !after.contains("## W-1 |")
    );
    let raw = std::fs::read_to_string(r.agent_dir("ann").join("memory-archive-raw.md")).unwrap();
    assert!(raw.contains("## W-0 | t") && raw.contains("## W-1 | t"));
}

#[test]
fn memory_archive_survives_an_engine_restart() {
    let p = project_capped(2048);
    let dir;
    {
        let mut r = Rig::open(&p);
        r.create("Ann");
        let mem = r.agent_dir("ann").join("memory.md");
        let mut s = String::from("# M\n\n## Rules (never moved)\n- keep\n\n## Notes\n");
        for i in 0..60 {
            s.push_str(&format!("- f{i:02} {}\n", "z".repeat(40)));
        }
        std::fs::write(&mem, s).unwrap();
        r.wait("archived", |r| {
            r.agent_dir("ann").join("memory-archive.md").exists()
        });
        dir = r.agent_dir("ann");
    }
    std::thread::sleep(Duration::from_millis(500));
    let mut r2 = Rig::open(&p);
    r2.h.send(EngineCommand::ReadMemory("ann".into()));
    r2.wait("view", |r| {
        r.memory_event("ann")
            .is_some_and(|v| !v.archive_index.is_empty() && v.rules.contains("keep"))
    });
    assert!(dir.join("memory-archive-raw.md").exists());
}

#[test]
fn skills_edge_cases_through_the_engine() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.create("Bob");
    let errs = |r: &Rig| {
        r.events
            .iter()
            .filter(|e| matches!(e, EngineEvent::Error(_)))
            .count()
    };
    r.h.send(EngineCommand::InstallSkill {
        agent: "ann".into(),
        source: p.join("nope"),
        replace: false,
    });
    r.wait("err1", |r| errs(r) >= 1);
    r.h.send(EngineCommand::InstallSkill {
        agent: "ann".into(),
        source: tmp("emptyskill"),
        replace: false,
    });
    r.wait("err2", |r| errs(r) >= 2);
    let bad = tmp("badname").join("x");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(
        bad.join("SKILL.md"),
        "---\nname: ../../evil\ndescription: d\n---\n",
    )
    .unwrap();
    r.h.send(EngineCommand::InstallSkill {
        agent: "ann".into(),
        source: bad,
        replace: false,
    });
    r.wait("err3", |r| errs(r) >= 3);
    assert!(!r.agent_dir("ann").join("evil").exists());
    let s1 = skill_src("one", "first");
    for a in ["ann", "bob"] {
        r.h.send(EngineCommand::InstallSkill {
            agent: a.into(),
            source: s1.clone(),
            replace: false,
        });
    }
    r.wait("both", |r| {
        r.skills_event("ann").is_some_and(|v| v.skills.len() == 1)
            && r.skills_event("bob").is_some_and(|v| v.skills.len() == 1)
    });
    r.h.send(EngineCommand::InstallSkill {
        agent: "ann".into(),
        source: skill_src("one", "second"),
        replace: true,
    });
    r.wait("replaced", |r| {
        r.skills_event("ann")
            .is_some_and(|v| v.skills.len() == 1 && v.skills[0].description == "second")
    });
    r.h.send(EngineCommand::RemoveSkill {
        agent: "ann".into(),
        name: "../../memory.md".into(),
    });
    r.wait("err4", |r| errs(r) >= 4);
    assert!(r.agent_dir("ann").join("memory.md").exists());
    r.h.send(EngineCommand::RemoveSkill {
        agent: "ann".into(),
        name: "one".into(),
    });
    r.wait("ann empty", |r| {
        r.skills_event("ann").is_some_and(|v| v.skills.is_empty())
    });
    assert!(r
        .agent_dir("bob")
        .join(".claude/skills/one/SKILL.md")
        .is_file());
    r.h.send(EngineCommand::RemoveSkill {
        agent: "ann".into(),
        name: "one".into(),
    });
    r.wait("err5", |r| errs(r) >= 5);
}
