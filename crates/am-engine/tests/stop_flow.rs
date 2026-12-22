//! Integration tests for M23b-B02 & B03: non-blocking ordinary agent stops,
//! `AfterStop::StartSession` ordering, `should_auto_start`, `AgentView.stop_reason`,
//! `fleet.json` lifecycle states, and bounded `Floor::close` drain.

mod common;
use common::{cfg, project, shell_cmd, tmp, Rig};

use am_core::board::Status;
use am_core::eventlog::{self, EventKind};
use am_core::fleet::FleetSnapshot;
use am_core::lifecycle::StopReason;
use am_core::queue::{PauseKind, Queue};
use am_core::registry::{AgentRecord, NewAgent, PermissionMode, Registry};
use am_core::FloorLayout;
use am_engine::{EngineCommand, EngineConfig, EngineEvent};
use std::time::{Duration, Instant};

#[test]
fn ordinary_stops_are_non_blocking_and_restart_and_remove_complete_cleanly() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    r.create("Ann", "fake");
    r.wait("ann running", |r| r.running("ann"));

    // Write a saved session-id for ann to verify StartFreshAgent clears it.
    let sid_file = r.h.layout().agent("ann").telemetry().join("session-id");
    std::fs::create_dir_all(sid_file.parent().unwrap()).unwrap();
    std::fs::write(&sid_file, "stale-session-123").unwrap();

    // RestartAgent + immediate BoardCreate must not block waiting for process kill.
    let t0 = Instant::now();
    r.h.send(EngineCommand::RestartAgent("ann".into()));
    r.h.send(EngineCommand::BoardCreate {
        title: "responsive during stop".into(),
        status: Status::Todo,
        assignee: Some("lead".into()),
        priority: Some(1),
        deps: vec![],
        prd: None,
    });
    r.wait("board event arrived promptly", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Board(b) if b.cards.iter().any(|c| c.title == "responsive during stop")))
    });
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "engine thread stalled for {:?}",
        t0.elapsed()
    );

    // Wait for AfterStop::StartSession to spawn the restarted ann.
    r.wait("ann restarted", |r| {
        let log = eventlog::read_all(r.h.layout()).unwrap_or_default();
        let exits = log
            .iter()
            .filter(|e| e.kind == EventKind::Exit && e.agent.as_deref() == Some("ann"))
            .count();
        let spawns = log
            .iter()
            .filter(|e| e.kind == EventKind::Spawn && e.agent.as_deref() == Some("ann"))
            .count();
        exits >= 1 && spawns >= 2 && r.running("ann")
    });
    assert!(
        !r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .unwrap()
            .stopping
    );

    // StartFreshAgent stops ann, removes session-id, and starts a fresh session.
    r.h.send(EngineCommand::StartFreshAgent("ann".into()));
    r.wait("fresh start logged and running", |r| {
        let log = eventlog::read_all(r.h.layout()).unwrap_or_default();
        log.iter().any(|e| {
            e.kind == EventKind::Spawn
                && e.agent.as_deref() == Some("ann")
                && e.data["event"] == "manual-fresh-start"
        }) && r.running("ann")
    });
    assert!(!sid_file.exists(), "StartFreshAgent must delete session-id");

    // ArchiveAgent + RemoveAgent stops and deletes record + folder cleanly.
    r.h.send(EngineCommand::ArchiveAgent("ann".into()));
    r.h.send(EngineCommand::RemoveAgent("ann".into()));
    r.wait("ann removed", |r| {
        !r.view().agents.iter().any(|a| a.record.id == "ann")
            && !r.h.layout().agent("ann").dir().exists()
    });
    let log = eventlog::read_all(r.h.layout()).unwrap();
    assert!(log
        .iter()
        .any(|e| e.kind == EventKind::Remove && e.agent.as_deref() == Some("ann")));

    r.h.shutdown();
}

#[test]
fn should_auto_start_skips_archived_sleeping_handed_off_and_breaker_stop_and_reports_fleet() {
    let p = project();
    let layout = FloorLayout::new(&p);
    let mut reg = Registry::load(&layout).unwrap();

    let mk = |id: &str, name: &str| AgentRecord {
        id: id.into(),
        name: name.into(),
        cwd: p.clone(),
        provider: "fake".into(),
        model: "m".into(),
        role: "dev".into(),
        goal: "work".into(),
        permission_mode: PermissionMode::Ask,
        created_at: "2026-12-20T00:00:00Z".into(),
        ..Default::default()
    };

    let mut arch = mk("arch", "Arch");
    arch.archived = true;
    am_core::registry::create_agent_files(&layout, &arch).unwrap();

    let mut sleeper = mk("sleeper", "Sleeper");
    sleeper.sleeping = true;
    sleeper.sleep_at = Some("2026-12-20T09:00:00Z".into());
    am_core::registry::create_agent_files(&layout, &sleeper).unwrap();

    let mut handed = mk("handed", "Handed");
    handed.handed_off_to = Some("normal".into());
    handed.handed_off_at = Some("2026-12-20T09:30:00Z".into());
    am_core::registry::create_agent_files(&layout, &handed).unwrap();

    let breaker = mk("breaker", "Breaker");
    am_core::registry::create_agent_files(&layout, &breaker).unwrap();
    let mut bq = Queue::default();
    bq.add_pause(PauseKind::BreakerStop, Some("looping".into()), None);
    bq.save(&layout, "breaker").unwrap();

    let normal = mk("normal", "Normal");
    am_core::registry::create_agent_files(&layout, &normal).unwrap();

    reg.agents.extend([arch, sleeper, handed, breaker, normal]);
    reg.save(&layout).unwrap();

    let mut c = cfg();
    c.fleet_every = Duration::from_millis(50);
    let mut r = Rig::open_with(&p, c);
    r.wait("eligible agents running", |r| {
        r.running("lead") && r.running("normal")
    });
    // Give ticks time to settle any accidental start + flush fleet.json.
    std::thread::sleep(Duration::from_millis(250));
    let v = r.view();

    for skip_id in ["arch", "sleeper", "handed", "breaker"] {
        let a = v
            .agents
            .iter()
            .find(|a| a.record.id == skip_id)
            .expect(skip_id);
        assert!(!a.running, "{skip_id} must not auto-start");
        assert!(
            r.h.terminal(skip_id).is_none(),
            "{skip_id} must have no terminal"
        );
    }
    assert_eq!(
        v.agents
            .iter()
            .find(|a| a.record.id == "arch")
            .unwrap()
            .stop_reason,
        None
    );
    assert_eq!(
        v.agents
            .iter()
            .find(|a| a.record.id == "sleeper")
            .unwrap()
            .stop_reason,
        Some(StopReason::Sleeping)
    );
    assert_eq!(
        v.agents
            .iter()
            .find(|a| a.record.id == "handed")
            .unwrap()
            .stop_reason,
        Some(StopReason::HandedOff)
    );
    assert_eq!(
        v.agents
            .iter()
            .find(|a| a.record.id == "breaker")
            .unwrap()
            .stop_reason,
        Some(StopReason::BreakerStop)
    );
    assert_eq!(
        v.agents
            .iter()
            .find(|a| a.record.id == "normal")
            .unwrap()
            .stop_reason,
        None
    );

    r.wait("fleet.json updated with lifecycle states", |r| {
        let Ok(raw) = std::fs::read_to_string(r.h.layout().fleet()) else {
            return false;
        };
        let Ok(snap) = serde_json::from_str::<FleetSnapshot>(&raw) else {
            return false;
        };
        snap.agents
            .iter()
            .any(|a| a.id == "sleeper" && a.state == "sleeping")
            && snap
                .agents
                .iter()
                .any(|a| a.id == "handed" && a.state == "handed-off")
    });
    let snap: FleetSnapshot = am_core::fsutil::read_json(&r.h.layout().fleet()).unwrap();
    let get = |id: &str| snap.agents.iter().find(|a| a.id == id).unwrap();
    assert_eq!(get("arch").state, "archived");
    assert_eq!(get("arch").stop_reason, None);
    assert_eq!(get("sleeper").state, "sleeping");
    assert_eq!(get("sleeper").stop_reason, Some(StopReason::Sleeping));
    assert_eq!(
        get("sleeper").sleep_at.as_deref(),
        Some("2026-12-20T09:00:00Z")
    );
    assert_eq!(get("handed").state, "handed-off");
    assert_eq!(get("handed").stop_reason, Some(StopReason::HandedOff));
    assert_eq!(get("handed").handed_off_to.as_deref(), Some("normal"));
    assert_eq!(get("breaker").state, "stopped");
    assert_eq!(get("breaker").stop_reason, Some(StopReason::BreakerStop));

    let log = eventlog::read_all(r.h.layout()).unwrap();
    for skip_id in ["arch", "sleeper", "handed", "breaker"] {
        assert!(
            !log.iter()
                .any(|e| e.kind == EventKind::Spawn && e.agent.as_deref() == Some(skip_id)),
            "{skip_id} must not be spawned"
        );
    }
    r.h.shutdown();
}

#[test]
fn limit_refusal_reports_limit_refused_and_retries_only_eligible_agents() {
    let p = project();
    let floor = p.join(".agentmonitor");
    let settings = serde_json::json!({
        "leadProvider": "fake",
        "leadModel": "m",
        "defaultProvider": "fake",
        "defaultTempModel": "m",
        "providerCommands": { "fake": shell_cmd(), "claude": shell_cmd() }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();

    let limits_path = tmp("limits").join("limits.json");
    let mut lf = am_core::limits::LimitsFile::default();
    let rec = lf.get_or_default("claude");
    rec.status = am_core::limits::LimitStatus::Ok;
    rec.checked_at = Some("2026-12-20T12:00:00Z".into());
    rec.windows = vec![am_core::limits::LimitWindowRecord {
        group: None,
        window: "5h".into(),
        used_pct: 99,
        resets_at: Some("2099-01-01T00:00:00Z".into()),
    }];
    lf.save(&limits_path).unwrap();

    let mut c = cfg();
    c.limits_path = Some(limits_path.clone());
    let mut r = Rig::open_with(&p, c);
    r.wait("lead running", |r| r.running("lead"));

    // Create two claude agents while claude is at 99% limit.
    r.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "Bob".into(),
        cwd: p.clone(),
        provider: "claude".into(),
        model: "sonnet".into(),
        role: "dev".into(),
        goal: "work".into(),
        ..Default::default()
    }));
    r.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "Carol".into(),
        cwd: p.clone(),
        provider: "claude".into(),
        model: "sonnet".into(),
        role: "dev".into(),
        goal: "work".into(),
        ..Default::default()
    }));

    r.wait("both refused by limit", |r| {
        let v = r.view();
        let bob_refused = v
            .agents
            .iter()
            .any(|a| a.record.id == "bob" && a.stop_reason == Some(StopReason::LimitRefused));
        let carol_refused = v
            .agents
            .iter()
            .any(|a| a.record.id == "carol" && a.stop_reason == Some(StopReason::LimitRefused));
        bob_refused && carol_refused
    });

    // Archive carol before the limit clears: retry_refused_starts must skip her.
    r.h.send(EngineCommand::ArchiveAgent("carol".into()));
    r.wait("carol archived", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "carol" && a.record.archived)
    });

    // Clear claude limit via limits.json update -> bob auto-starts, carol stays archived/stopped.
    let mut lf2 = am_core::limits::LimitsFile::default();
    let rec2 = lf2.get_or_default("claude");
    rec2.status = am_core::limits::LimitStatus::Ok;
    rec2.checked_at = Some("2026-12-20T12:01:00Z".into());
    rec2.windows = vec![am_core::limits::LimitWindowRecord {
        group: None,
        window: "5h".into(),
        used_pct: 10,
        resets_at: Some("2099-01-01T00:00:00Z".into()),
    }];
    lf2.save(&limits_path).unwrap();

    r.wait("bob started after limit cleared", |r| r.running("bob"));
    let v = r.view();
    let carol = v.agents.iter().find(|a| a.record.id == "carol").unwrap();
    assert!(!carol.running);
    assert!(carol.record.archived);

    r.h.shutdown();
}

#[test]
fn floor_close_drains_stops_and_releases_lock_promptly() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    r.wait("all running", |r| {
        r.running("lead") && r.running("ann") && r.running("bob")
    });

    let t0 = Instant::now();
    r.h.shutdown();
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "close/shutdown took {:?}",
        t0.elapsed()
    );

    // Lock is released and all three exits are logged.
    let log = eventlog::read_all(&FloorLayout::new(&p)).unwrap();
    assert!(log.iter().any(|e| e.kind == EventKind::FloorClose));
    for id in ["lead", "ann", "bob"] {
        assert!(
            log.iter()
                .any(|e| e.kind == EventKind::Exit && e.agent.as_deref() == Some(id)),
            "missing exit log for {id}"
        );
    }

    // Reopening immediately succeeds (no lingering floor lock).
    let (h2, _rx2) = am_engine::EngineHandle::open(&p, EngineConfig::default()).unwrap();
    h2.shutdown();
}
