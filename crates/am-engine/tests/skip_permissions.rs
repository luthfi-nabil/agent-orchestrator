//! Milestone 13 (F21): the skip-permissions setting resolved per agent, temps and requests.

mod common;
use common::{cfg, project, Rig};

use am_core::registry::{AgentPatch, NewAgent, Registry};
use am_core::skipperm::SkipPermissions;
use am_engine::{EngineCommand, EngineConfig};

fn config(off: &[(&str, &str)]) -> EngineConfig {
    let mut s = SkipPermissions::default();
    for (p, m) in off {
        s.set(p, m, false);
    }
    EngineConfig {
        start_sessions: false,
        skip_permissions: s,
        ..cfg()
    }
}

fn effective(r: &mut Rig, id: &str) -> (bool, Option<bool>) {
    let v = r.view();
    let a = v.agents.iter().find(|a| a.record.id == id).unwrap();
    (a.skip_effective, a.record.skip_permissions)
}

fn make(r: &Rig, name: &str, model: &str) {
    r.h.send(EngineCommand::CreateAgent(NewAgent {
        name: name.into(),
        cwd: r.project.clone(),
        provider: "fake".into(),
        model: model.into(),
        role: "t".into(),
        goal: "t".into(),
        ..Default::default()
    }));
}

fn has(r: &mut Rig, id: &str) -> bool {
    r.view().agents.iter().any(|a| a.record.id == id)
}

#[test]
fn f21_3a_new_agent_follows_the_model_setting() {
    let p = project();
    let mut r = Rig::open_with(&p, config(&[("fake", "off-model")]));
    make(&r, "Ann", "off-model");
    make(&r, "Bob", "on-model");
    r.wait("both", |r| has(r, "ann") && has(r, "bob"));
    assert_eq!(effective(&mut r, "ann"), (false, None));
    assert_eq!(effective(&mut r, "bob"), (true, None));
    // F21.4a: a model nobody saved resolves to skip
    make(&r, "Cy", "typed-by-hand");
    r.wait("cy", |r| has(r, "cy"));
    assert_eq!(effective(&mut r, "cy"), (true, None));
}

#[test]
fn f21_3b_override_wins_and_can_be_removed() {
    let p = project();
    let mut r = Rig::open_with(&p, config(&[("fake", "off-model")]));
    make(&r, "Ann", "off-model");
    r.wait("ann", |r| has(r, "ann"));
    let patch = |v: Option<Option<bool>>| EngineCommand::EditAgent {
        id: "ann".into(),
        patch: AgentPatch {
            skip_permissions: v,
            ..Default::default()
        },
    };
    r.h.send(patch(Some(Some(true))));
    r.wait("pinned on", |r| effective(r, "ann") == (true, Some(true)));
    r.h.send(patch(Some(None)));
    r.wait("back to setting", |r| effective(r, "ann") == (false, None));
    let t = std::fs::read_to_string(r.h.layout().registry()).unwrap();
    assert!(!t.contains("skipPermissions"), "{t}");
}

fn spawn(r: &Rig, name: &str, extra: serde_json::Value) {
    let dir = r.h.layout().spawn_requests();
    std::fs::create_dir_all(&dir).unwrap();
    let mut j = serde_json::json!({"objective": "x", "cwd": r.project, "name": name,
        "provider": "fake", "isolate": false});
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        j[k] = v;
    }
    std::fs::write(dir.join(format!("{name}.json")), j.to_string()).unwrap();
}

#[test]
fn f21_3c_3d_temps_follow_their_own_model_and_requests_only_tighten() {
    let p = project();
    // the lead runs model "m" (settings.json): off. Temps on "on-model" are on.
    let mut r = Rig::open_with(&p, config(&[("fake", "m"), ("fake", "off-model")]));
    spawn(&r, "t1", serde_json::json!({"model": "on-model"}));
    spawn(
        &r,
        "t2",
        serde_json::json!({"model": "off-model", "skipPermissions": true}),
    );
    spawn(
        &r,
        "t3",
        serde_json::json!({"model": "on-model", "skipPermissions": false}),
    );
    r.wait("temps", |r| has(r, "t1") && has(r, "t2") && has(r, "t3"));
    assert_eq!(effective(&mut r, "lead"), (false, None));
    assert_eq!(effective(&mut r, "t1"), (true, None));
    assert_eq!(effective(&mut r, "t2"), (false, None)); // `true` ignored
    assert_eq!(effective(&mut r, "t3"), (false, Some(false)));
    let log = std::fs::read_to_string(r.h.layout().log()).unwrap();
    assert!(log.contains("skip_request_ignored"), "{log}");
}

#[test]
fn f21_3d_create_request_false_pins_true_is_ignored() {
    let p = project();
    let mut r = Rig::open_with(&p, config(&[("fake", "off-model")]));
    let dir = r.h.layout().agent("lead").agent_requests();
    std::fs::create_dir_all(&dir).unwrap();
    for (n, v) in [("ca", false), ("cb", true)] {
        std::fs::write(
            dir.join(format!("{n}.json")),
            serde_json::json!({"action":"create","name":n,"cwd":p,"provider":"fake",
                "model":"off-model","skipPermissions":v})
            .to_string(),
        )
        .unwrap();
    }
    r.wait("created", |r| {
        let reg = Registry::load(r.h.layout()).unwrap();
        reg.get("ca").is_some() && reg.get("cb").is_some()
    });
    let reg = Registry::load(r.h.layout()).unwrap();
    assert_eq!(reg.get("ca").unwrap().skip_permissions, Some(false));
    assert_eq!(reg.get("cb").unwrap().skip_permissions, None);
    let _ = r.view();
}

#[test]
fn f21_2d_old_registry_is_migrated_and_logged() {
    let p = project();
    let floor = p.join(".agentmonitor");
    let mk = |id: &str, mode: &str| {
        serde_json::json!({"id": id, "name": id, "cwd": p, "provider": "fake", "model": "m",
            "role": "", "goal": "", "permissionMode": mode, "createdAt": "2026-01-01T00:00:00Z"})
    };
    let old = serde_json::json!({"agents": [mk("lead", "ask"), mk("a", "bypass"), mk("b", "ask")]});
    std::fs::write(floor.join("registry.json"), old.to_string()).unwrap();
    let mut r = Rig::open_with(&p, config(&[("fake", "m")]));
    // the setting says off for "m", but the migrated override rules
    assert_eq!(effective(&mut r, "a"), (true, Some(true)));
    assert_eq!(effective(&mut r, "b"), (false, Some(false)));
    let log = std::fs::read_to_string(r.h.layout().log()).unwrap();
    assert!(log.contains("skip_migrated"), "{log}");
}

#[test]
fn f21_5c_fleet_json_carries_the_effective_skip_value() {
    let p = project();
    let mut r = Rig::open_with(&p, config(&[("fake", "off-model")]));
    make(&r, "Ann", "off-model");
    make(&r, "Bob", "on-model");
    r.wait("both", |r| has(r, "ann") && has(r, "bob"));
    let path = r.h.layout().fleet();
    r.wait("fleet.json lists both", |_| {
        std::fs::read_to_string(&path)
            .map(|t| t.contains("\"ann\"") && t.contains("\"bob\""))
            .unwrap_or(false)
    });
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let get = |id: &str| {
        v["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == id)
            .unwrap()["skipPermissions"]
            .clone()
    };
    assert_eq!(get("ann"), serde_json::json!(false));
    assert_eq!(get("bob"), serde_json::json!(true));
}

#[test]
fn m13_2_request_command_cannot_add_a_skip_flag() {
    let p = project();
    let mut r = Rig::open_with(&p, config(&[("fake", "off-model")]));
    spawn(
        &r,
        "t9",
        serde_json::json!({"model": "off-model",
            "command": "fake --dangerously-skip-permissions --x"}),
    );
    let dir = r.h.layout().agent("lead").agent_requests();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("c9.json"),
        serde_json::json!({"action":"create","name":"c9","cwd":p,"provider":"fake",
            "model":"off-model","command":"fake --yolo --permission-mode bypassPermissions"})
        .to_string(),
    )
    .unwrap();
    r.wait("both", |r| has(r, "t9") && has(r, "c9"));
    let reg = Registry::load(r.h.layout()).unwrap();
    assert_eq!(reg.get("t9").unwrap().command.as_deref(), Some("fake --x"));
    assert_eq!(reg.get("c9").unwrap().command.as_deref(), Some("fake"));
    let log = std::fs::read_to_string(r.h.layout().log()).unwrap();
    assert!(log.contains("stripped"), "{log}");
}
