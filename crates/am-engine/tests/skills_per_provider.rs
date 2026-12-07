//! M9-B08: skills go to the folder of the agent's provider; install is off where the CLI was
//! found not to load them; skills of an earlier build move once.

mod common;

use am_engine::{EngineCommand, EngineEvent};
use common::*;

fn skill_src(base: &std::path::Path, name: &str) -> std::path::PathBuf {
    let d = base.join(format!("src-{name}"));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: probe\n---\nbody\n"),
    )
    .unwrap();
    d
}

#[test]
fn skills_follow_the_provider_folder_and_install_is_off_for_opencode() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    r.h.send(EngineCommand::CreateAgent(am_core::registry::NewAgent {
        name: "Gem".into(),
        cwd: p.clone(),
        provider: "antigravity".into(),
        model: "m".into(),
        role: "w".into(),
        goal: "g".into(),
        command: Some(shell_cmd().into()),
        ..Default::default()
    }));
    r.h.send(EngineCommand::CreateAgent(am_core::registry::NewAgent {
        name: "Oc".into(),
        cwd: p.clone(),
        provider: "opencode".into(),
        model: "m".into(),
        role: "w".into(),
        goal: "g".into(),
        command: Some(shell_cmd().into()),
        ..Default::default()
    }));
    r.wait("agents exist", |r| {
        let v = r.view();
        v.agents.iter().any(|a| a.record.id == "gem")
            && v.agents.iter().any(|a| a.record.id == "oc")
    });
    // an earlier build stored a skill in the canonical folder
    let l = r.h.layout().clone();
    let old = l.agent("gem").skills().join("legacy");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("SKILL.md"),
        "---\nname: legacy\ndescription: d\n---\n",
    )
    .unwrap();

    let s1 = skill_src(&p, "alpha");
    r.h.send(EngineCommand::InstallSkill {
        agent: "gem".into(),
        source: s1.clone(),
        replace: false,
    });
    r.wait("installed in .agents/skills", |_| {
        l.agent("gem")
            .dir()
            .join(".agents/skills/alpha/SKILL.md")
            .is_file()
    });
    assert!(
        l.agent("gem")
            .dir()
            .join(".agents/skills/legacy/SKILL.md")
            .is_file(),
        "moved once"
    );
    assert!(!old.exists());

    r.h.send(EngineCommand::ListSkills("gem".into()));
    r.wait("view for gem", |r| {
        r.drain();
        r.events.iter().any(|e| matches!(e, EngineEvent::Skills(v) if v.agent == "gem" && v.dir == ".agents/skills" && v.install_allowed && v.support == am_core::skills::SkillSupport::Verified))
    });

    r.h.send(EngineCommand::InstallSkill {
        agent: "oc".into(),
        source: s1,
        replace: false,
    });
    r.wait("refused for opencode", |r| {
        r.errors()
            .iter()
            .any(|e| e.contains("not installed for oc"))
    });
    assert!(!l.agent("oc").skills().join("alpha").exists());
    r.h.shutdown();
}
