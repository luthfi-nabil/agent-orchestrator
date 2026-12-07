//! Milestone 4 backend tests: clear with a summary step, memory cap and handoff trim through the
//! engine, skills install / list / remove. A plain shell stands in for the CLI.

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

#[test]
fn clear_asks_for_the_summary_first_then_resets_and_stamps_when_untouched() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann running", |r| r.h.terminal("ann").is_some());
    let first = r.h.terminal("ann").unwrap();
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    r.wait("new session after clear", |r| {
        r.h.terminal("ann")
            .map(|t| !std::sync::Arc::ptr_eq(&t, &first))
            .unwrap_or(false)
    });
    // Order in the log: summary asked, summary done, then the reset.
    let stages = clear_stages(&p, "ann");
    let pos = |s: &str| stages.iter().position(|x| x == s);
    assert!(pos("summary").is_some(), "{stages:?}");
    assert!(pos("summary-done") > pos("summary"), "{stages:?}");
    assert!(
        pos("restart").or(pos("inject")) > pos("summary-done"),
        "{stages:?}"
    );
    // The shell never wrote handoff.md, so the app stamped a section before the reset.
    let h = std::fs::read_to_string(r.agent_dir("ann").join("handoff.md")).unwrap();
    assert!(h.contains("## context-clear |"), "{h}");
    // The summary prompt did not stay behind in the queue.
    let q: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(r.agent_dir("ann").join("queue.json")).unwrap_or_default(),
    )
    .unwrap_or_default();
    let open_summary = q["items"].as_array().into_iter().flatten().any(|i| {
        i["text"]
            .as_str()
            .is_some_and(|t| t.contains("about to be cleared"))
            && matches!(
                i["state"].as_str(),
                Some("queued" | "delivering" | "failed")
            )
    });
    assert!(!open_summary, "{q}");
}

#[test]
fn clear_of_an_agent_that_saved_its_handoff_is_not_stamped() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann running", |r| r.h.terminal("ann").is_some());
    let first = r.h.terminal("ann").unwrap();
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    // The agent "obeys" the summary prompt as soon as the app has asked for it.
    r.wait("summary asked", |p2| {
        clear_stages(&p2.project, "ann")
            .iter()
            .any(|s| s == "summary")
    });
    let hp = r.agent_dir("ann").join("handoff.md");
    let mut text = std::fs::read_to_string(&hp).unwrap();
    text.push_str("\n## W-1 | work\n_touched: 2026-11-14T10:00:00Z_\nState: saved by the agent\n");
    std::fs::write(&hp, &text).unwrap();
    r.wait("new session after clear", |r| {
        r.h.terminal("ann")
            .map(|t| !std::sync::Arc::ptr_eq(&t, &first))
            .unwrap_or(false)
    });
    let after = std::fs::read_to_string(&hp).unwrap();
    assert!(after.contains("saved by the agent"));
    assert!(!after.contains("context-clear"), "{after}");
}

#[test]
fn lead_clear_request_goes_through_the_summary_step() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann running", |r| r.h.terminal("ann").is_some());
    let reqs = r.agent_dir("lead").join("agent-requests");
    std::fs::create_dir_all(&reqs).unwrap();
    std::fs::write(reqs.join("c1.json"), r#"{"action":"clear","agent":"Ann"}"#).unwrap();
    r.wait("clear done", |_| reqs.join(".done/c1.json").exists());
    r.wait("summary-done logged", |r| {
        clear_stages(&r.project, "ann")
            .iter()
            .any(|s| s == "summary-done")
    });
}

#[test]
fn oversized_memory_is_trimmed_by_the_engine_rules_kept_archive_verbatim() {
    let p = project_capped(2048);
    let mut r = Rig::open(&p);
    r.create("Ann");
    let mem = r.agent_dir("ann").join("memory.md");
    let mut s =
        String::from("# Memory: Ann\n\n## Rules (never moved)\n- keep this rule\n\n## Notes\n");
    for i in 0..60 {
        s.push_str(&format!("- fact {i:02} {}\n", "z".repeat(40)));
    }
    std::fs::write(&mem, &s).unwrap();
    r.wait("memory trimmed", |r| {
        std::fs::metadata(&mem)
            .map(|m| m.len() <= 2048)
            .unwrap_or(false)
            && r.agent_dir("ann").join("memory-archive-raw.md").exists()
    });
    let after = std::fs::read_to_string(&mem).unwrap();
    assert!(after.contains("- keep this rule\n"));
    assert!(after.contains("fact 59"));
    assert!(!after.contains("fact 00"));
    let raw = std::fs::read_to_string(r.agent_dir("ann").join("memory-archive-raw.md")).unwrap();
    assert!(raw.contains(&format!("- fact 00 {}\n", "z".repeat(40))));
    assert!(
        std::fs::read_to_string(r.agent_dir("ann").join("memory-archive.md"))
            .unwrap()
            .contains("fact 00")
    );
    // The UI was told, and ReadMemory returns the same view.
    r.wait("memory event", |r| r.memory_event("ann").is_some());
    r.h.send(EngineCommand::ReadMemory("ann".into()));
    r.wait("read memory", |r| {
        r.memory_event("ann")
            .is_some_and(|v| v.rules.contains("keep this rule") && !v.archive_index.is_empty())
    });
    assert!(eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .any(|e| e.kind == EventKind::MemoryArchive));
    // The archive file can be read through the engine.
    r.h.send(EngineCommand::ReadArchive {
        agent: "ann".into(),
        file: "memory-archive-raw.md".into(),
    });
    r.wait("archive text", |r| {
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::ArchiveText(t) if t.text.contains("fact 00")))
    });
    r.h.send(EngineCommand::ReadArchive {
        agent: "ann".into(),
        file: "../registry.json".into(),
    });
    r.wait("refused", |r| {
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Error(m) if m.contains("archive")))
    });
}

#[test]
fn thirteenth_handoff_section_is_moved_out_by_the_engine() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    let hp = r.agent_dir("ann").join("handoff.md");
    let mut s = String::from("# Handoff: Ann\n");
    for i in 0..13 {
        s.push_str(&format!(
            "\n## W-{i} | work\n_touched: 2026-11-{:02}T09:00:00Z_\nState: s\n",
            i + 1
        ));
    }
    std::fs::write(&hp, s).unwrap();
    r.wait("handoff trimmed", |_| {
        std::fs::read_to_string(&hp)
            .map(|t| t.matches("\n## W-").count() == 12)
            .unwrap_or(false)
    });
    let after = std::fs::read_to_string(&hp).unwrap();
    assert!(!after.contains("## W-0 |"));
    assert!(
        std::fs::read_to_string(r.agent_dir("ann").join("memory-archive-raw.md"))
            .unwrap()
            .contains("## W-0 | work")
    );
}

#[test]
fn skills_install_list_remove_per_agent_through_the_engine() {
    let p = project_capped(32 * 1024);
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.create("Bob");
    let src = tmp("skill").join("pdf-tools");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("SKILL.md"),
        "---\nname: pdf-tools\ndescription: Read PDFs\n---\nbody\n",
    )
    .unwrap();
    r.h.send(EngineCommand::InstallSkill {
        agent: "ann".into(),
        source: src.clone(),
        replace: false,
    });
    r.wait("skill listed", |r| {
        r.skills_event("ann").is_some_and(|v| v.skills.len() == 1)
    });
    let v = r.skills_event("ann").unwrap();
    assert_eq!(v.skills[0].name, "pdf-tools");
    assert_eq!(v.skills[0].description, "Read PDFs");
    assert_eq!(v.support, am_core::skills::SkillSupport::Unverified); // "fake" provider
    assert!(r
        .agent_dir("ann")
        .join(".claude/skills/pdf-tools/SKILL.md")
        .is_file());
    // per agent: Bob has none
    r.h.send(EngineCommand::ListSkills("bob".into()));
    r.wait("bob list", |r| r.skills_event("bob").is_some());
    assert!(r.skills_event("bob").unwrap().skills.is_empty());
    // duplicate is refused, replace works
    r.h.send(EngineCommand::InstallSkill {
        agent: "ann".into(),
        source: src.clone(),
        replace: false,
    });
    r.wait("dup refused", |r| {
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Error(m) if m.contains("already exists")))
    });
    // remove
    r.h.send(EngineCommand::RemoveSkill {
        agent: "ann".into(),
        name: "pdf-tools".into(),
    });
    r.wait("removed", |r| {
        r.skills_event("ann").is_some_and(|v| v.skills.is_empty())
    });
    assert!(!r.agent_dir("ann").join(".claude/skills/pdf-tools").exists());
    assert!(eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .any(|e| e.kind == EventKind::Skill));
}
