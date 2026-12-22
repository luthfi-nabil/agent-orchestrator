//! Milestone 2 engine tests: several floors in one engine (F9, F14) and tab state in `app.json`.

mod common;
use common::{shell_cmd, tmp};

use am_core::appstate::AppState;
use am_core::registry::NewAgent;
use am_engine::{
    DeliveryStatus, Engine, EngineCommand, EngineConfig, EngineEvent, FloorEvent, OpenError,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

fn floor_cfg() -> EngineConfig {
    EngineConfig {
        tick: Duration::from_millis(30),
        scan_every: 2,
        quiet: Duration::from_millis(700),
        typing_guard: Duration::from_millis(0),
        ..EngineConfig::default()
    }
}

fn named_project(name: &str) -> PathBuf {
    let p = tmp(name);
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": shell_cmd() }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    p
}

struct Rig {
    e: Engine,
    rx: UnboundedReceiver<FloorEvent>,
    events: Vec<FloorEvent>,
}

impl Rig {
    fn new(app_json: &Path) -> Rig {
        let (e, rx) = Engine::start_with_state(floor_cfg(), app_json.to_path_buf()).unwrap();
        Rig {
            e,
            rx,
            events: vec![],
        }
    }
    fn drain(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            self.events.push(e);
        }
    }
    fn wait(&mut self, what: &str, f: impl Fn(&mut Rig) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(25) {
            if f(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("timed out waiting for: {what}");
    }
    fn running(&mut self, floor: &str, agent: &str) -> bool {
        self.drain();
        self.events
            .iter()
            .rev()
            .find_map(|fe| match &fe.event {
                EngineEvent::Floor(v) if fe.floor == floor => {
                    Some(v.agents.iter().any(|a| a.record.id == agent && a.running))
                }
                _ => None,
            })
            .unwrap_or(false)
    }
    fn has_view(&mut self, floor: &str) -> bool {
        self.drain();
        self.events
            .iter()
            .any(|fe| fe.floor == floor && matches!(fe.event, EngineEvent::Floor(_)))
    }
    fn create(&self, floor: &str, name: &str, cwd: &Path) {
        self.e.send(
            floor,
            EngineCommand::CreateAgent(NewAgent {
                name: name.into(),
                cwd: cwd.to_path_buf(),
                provider: "fake".into(),
                model: "m".into(),
                role: "t".into(),
                goal: "g".into(),
                ..Default::default()
            }),
        );
    }
}

#[test]
fn two_floors_run_side_by_side_and_nothing_crosses() {
    let app = tmp("app").join("app.json");
    let (pa, pb) = (named_project("a"), named_project("b"));
    let mut r = Rig::new(&app);
    let fa = r.e.open_folder(&pa).unwrap();
    let fb = r.e.open_folder(&pb).unwrap();
    assert_ne!(fa, fb);
    assert_eq!(r.e.floors().len(), 2);
    assert_eq!(
        r.e.active_floor().as_deref(),
        Some(fb.as_str()),
        "newest tab in front"
    );
    // Each floor has its own lead and folder.
    r.create(&fa, "Ann", &pa);
    r.create(&fb, "Ann", &pb); // same agent id on both floors: they must stay apart
    r.wait("both anns running", |r| {
        r.running(&fa, "ann") && r.running(&fb, "ann")
    });
    // A message sent on floor A reaches floor A's Ann only.
    let out = r.e.layout(&fa).unwrap().agent("lead").outbox();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join("m.json"),
        r#"{"to":"ann","act":"inform","subject":"only on A"}"#,
    )
    .unwrap();
    r.wait("delivered on A", |r| {
        r.e.messages(&fa, "ann")
            .iter()
            .any(|m| m.message.subject == "only on A")
    });
    assert!(
        r.e.messages(&fb, "ann").is_empty(),
        "nothing crosses floors"
    );
    let lb = r.e.layout(&fb).unwrap();
    assert!(am_core::message::list_inbox(&lb, "ann").unwrap().is_empty());
    assert!(am_core::message::list_inbox_done(&lb, "ann")
        .unwrap()
        .is_empty());
    // Events carry the floor id: B never saw A's message event.
    r.drain();
    assert!(!r.events.iter().any(|fe| fe.floor == fb
        && matches!(&fe.event, EngineEvent::Message(m) if m.subject == "only on A")));
    // Closing A stops A only.
    r.e.close_floor(&fa).unwrap();
    assert_eq!(r.e.floors().len(), 1);
    assert!(r.e.terminal(&fa, "ann").is_none());
    assert!(r.e.terminal(&fb, "ann").is_some(), "floor B keeps running");
    assert!(r.running(&fb, "ann"));
}

#[test]
fn the_same_folder_cannot_be_opened_twice_not_even_by_a_second_engine() {
    let app = tmp("app").join("app.json");
    let p = named_project("same");
    let r = Rig::new(&app);
    let f = r.e.open_folder(&p).unwrap();
    // second tab on the same folder (also spelled differently): refused, the first is returned
    let again = format!("{}{}", p.display(), if cfg!(windows) { "\\" } else { "/" });
    assert_eq!(
        r.e.open_folder(&again),
        Err(OpenError::AlreadyOpen(f.clone()))
    );
    assert_eq!(r.e.floors().len(), 1);
    // a second engine (a second app window) is refused by the lock file
    let app2 = tmp("app2").join("app.json");
    let r2 = Rig::new(&app2);
    assert!(matches!(r2.e.open_folder(&p), Err(OpenError::Locked(_))));
    // after the first window closes the tab, the second can open it
    r.e.close_floor(&f).unwrap();
    assert!(r2.e.open_folder(&p).is_ok());
}

#[test]
fn tab_limit_is_enforced() {
    let app = tmp("app").join("app.json");
    std::fs::create_dir_all(app.parent().unwrap()).unwrap();
    let st = AppState {
        max_tabs: 2,
        ..Default::default()
    };
    st.save(&app).unwrap();
    let r = Rig::new(&app);
    r.e.open_folder(named_project("l1")).unwrap();
    r.e.open_folder(named_project("l2")).unwrap();
    assert_eq!(
        r.e.open_folder(named_project("l3")),
        Err(OpenError::TooManyTabs(2))
    );
}

#[test]
fn tabs_order_and_active_tab_survive_a_restart_and_the_active_floor_starts_first() {
    let app = tmp("app").join("app.json");
    let (pa, pb, pc) = (
        named_project("ra"),
        named_project("rb"),
        named_project("rc"),
    );
    {
        let mut r = Rig::new(&app);
        let fa = r.e.open_folder(&pa).unwrap();
        let fb = r.e.open_folder(&pb).unwrap();
        let fc = r.e.open_folder(&pc).unwrap();
        r.e.move_floor(2, 0).unwrap(); // c, a, b
        r.e.activate(&fa);
        let names: Vec<String> = r.e.floors().into_iter().map(|t| t.name).collect();
        assert_eq!(names.len(), 3);
        r.wait("views", |r| {
            r.has_view(&fa) && r.has_view(&fb) && r.has_view(&fc)
        });
        r.e.shutdown();
    }
    // The file is on disk with the order and the active tab.
    let saved = AppState::load(&app).unwrap();
    assert_eq!(saved.tabs.len(), 3);
    assert!(am_core::appstate::same_folder(
        saved.tabs[0].as_str(),
        &std::fs::canonicalize(&pc).unwrap().to_string_lossy()
    ));
    assert!(am_core::appstate::same_folder(
        saved.active.as_deref().unwrap(),
        &std::fs::canonicalize(&pa).unwrap().to_string_lossy()
    ));

    // Opt out of sleep_background_tabs_on_start so this test verifies legacy eager background boot.
    {
        let mut st = AppState::load(&app).unwrap();
        st.sleep_background_tabs_on_start = false;
        st.save(&app).unwrap();
    }
    let mut r = Rig::new(&app);
    let back = r.e.restore_tabs();
    assert_eq!(back.len(), 3);
    assert!(back.iter().all(|b| b.floor.is_ok()));
    let tabs = r.e.floors();
    assert!(
        tabs[0].name.ends_with("-rc")
            && tabs[1].name.ends_with("-ra")
            && tabs[2].name.ends_with("-rb")
    );
    let active = r.e.active_floor().unwrap();
    assert_eq!(active, tabs[1].floor, "the same tab is in front");
    // The active floor's lead starts; the background floors start after it.
    r.wait("active lead running", |r| r.running(&active, "lead"));
    for t in &tabs {
        r.wait("every floor starts in the end", |r| {
            r.running(&t.floor, "lead")
        });
    }
}

#[test]
fn closed_tabs_are_remembered_and_can_be_reopened_with_their_agents() {
    let app = tmp("app").join("app.json");
    let p = named_project("reopen");
    let mut r = Rig::new(&app);
    let f = r.e.open_folder(&p).unwrap();
    r.create(&f, "Ann", &p);
    r.wait("ann running", |r| r.running(&f, "ann"));
    r.e.close_floor(&f).unwrap();
    assert!(r.e.floors().is_empty());
    assert_eq!(r.e.recently_closed().len(), 1);
    let f2 = r.e.reopen_closed().unwrap();
    assert_ne!(f, f2, "a reopened tab is a new floor id");
    assert!(r.e.recently_closed().is_empty());
    r.wait("ann is back", |r| r.running(&f2, "ann"));
    // the agent list survived
    let out = r.e.layout(&f2).unwrap().agent("lead").outbox();
    std::fs::write(
        out.join("hi.json"),
        r#"{"to":"ann","act":"inform","subject":"hello again"}"#,
    )
    .unwrap();
    r.wait("delivered", |r| {
        r.e.messages(&f2, "ann")
            .iter()
            .any(|m| m.message.subject == "hello again" && m.status != DeliveryStatus::Sent)
    });
}

#[test]
fn a_remembered_tab_whose_folder_is_gone_is_reported_and_dropped() {
    let app = tmp("app").join("app.json");
    let (pa, pb) = (named_project("ga"), named_project("gb"));
    {
        let r = Rig::new(&app);
        r.e.open_folder(&pa).unwrap();
        r.e.open_folder(&pb).unwrap();
        r.e.shutdown();
    }
    // Make b a file so it cannot be opened as a folder.
    std::fs::remove_dir_all(&pb).unwrap();
    std::fs::write(&pb, "not a folder").unwrap();
    let r = Rig::new(&app);
    let back = r.e.restore_tabs();
    assert_eq!(back.len(), 2);
    assert!(back[0].floor.is_ok());
    assert!(back[1].floor.is_err());
    assert_eq!(r.e.floors().len(), 1);
    assert_eq!(r.e.app_state().tabs.len(), 1);
}

#[test]
fn opening_a_git_repo_keeps_the_floor_out_of_git_add() {
    let app = tmp("app").join("app.json");
    let p = named_project("gitrepo");
    let init = std::process::Command::new("git")
        .arg("-C")
        .arg(&p)
        .args(["init", "-q"])
        .output();
    if init.map(|o| !o.status.success()).unwrap_or(true) {
        return; // no git on this machine
    }
    let r = Rig::new(&app);
    r.e.open_folder(&p).unwrap();
    let ex = std::fs::read_to_string(p.join(".git/info/exclude")).unwrap();
    assert!(ex.lines().any(|l| l.trim() == ".agentmonitor/"));
    let st = std::process::Command::new("git")
        .arg("-C")
        .arg(&p)
        .args(["status", "--porcelain", "--untracked-files=all"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&st.stdout);
    assert!(!out.contains(".agentmonitor"), "git sees the floor: {out}");
}

#[test]
fn other_owners_keys_in_app_json_survive_tab_changes() {
    let app = tmp("app").join("app.json");
    std::fs::create_dir_all(app.parent().unwrap()).unwrap();
    std::fs::write(
        &app,
        r#"{"providers":{"claude":{"command":"claude"}},"window":{"w":900}}"#,
    )
    .unwrap();
    let r = Rig::new(&app);
    let f = r.e.open_folder(named_project("keys")).unwrap();
    r.e.close_floor(&f).unwrap();
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&app).unwrap()).unwrap();
    assert_eq!(v["providers"]["claude"]["command"], "claude");
    assert_eq!(v["window"]["w"], 900);
}

#[test]
fn f14_2_three_floors_no_queue_item_or_temp_crosses_and_closing_one_leaves_the_others() {
    let app = tmp("app3").join("app.json");
    let (pa, pb, pc) = (
        named_project("a3"),
        named_project("b3"),
        named_project("c3"),
    );
    let mut r = Rig::new(&app);
    let fa = r.e.open_folder(&pa).unwrap();
    let fb = r.e.open_folder(&pb).unwrap();
    let fc = r.e.open_folder(&pc).unwrap();
    assert_eq!(r.e.floors().len(), 3);
    r.create(&fa, "Ann", &pa);
    r.create(&fb, "Ann", &pb);
    r.create(&fc, "Ann", &pc);
    r.wait("three anns running", |r| {
        r.running(&fa, "ann") && r.running(&fb, "ann") && r.running(&fc, "ann")
    });
    // A queue item and a temp request on floor A only.
    r.e.send(
        &fa,
        EngineCommand::QueueAdd {
            top: false,
            attachments: vec![],
            delivery: am_core::queue::Delivery::Idle,
            agent: "ann".into(),
            text: "echo ONLY_ON_A_QUEUE".into(),
            prd_id: None,
        },
    );
    let reqs = pa.join(".agentmonitor").join("spawn-requests");
    std::fs::create_dir_all(&reqs).unwrap();
    let j = serde_json::json!({"objective": "obj-a-only", "cwd": pa, "name": "worker-a", "provider": "fake", "isolate": false});
    std::fs::write(reqs.join("worker-a.json"), j.to_string()).unwrap();
    r.wait("typed on A", |r| {
        r.e.terminal(&fa, "ann")
            .is_some_and(|t| t.full_text().matches("ONLY_ON_A_QUEUE").count() >= 2)
    });
    r.wait("temp running on A", |r| r.running(&fa, "worker-a"));
    std::thread::sleep(Duration::from_millis(600));
    r.drain();
    for other in [&fb, &fc] {
        let t = r.e.terminal(other, "ann").unwrap().full_text();
        assert!(
            !t.contains("ONLY_ON_A_QUEUE"),
            "queue text crossed to {other}"
        );
        assert!(
            !r.running(other, "worker-a"),
            "temp from A appeared on {other}"
        );
        assert!(
            !r.events.iter().any(|fe| fe.floor == *other
                && matches!(&fe.event, EngineEvent::Queue(q)
                    if q.items.iter().any(|i| i.preview.contains("ONLY_ON_A_QUEUE")))),
            "queue event crossed to {other}"
        );
    }
    // Close B: A (with its temp) and C keep running.
    r.e.close_floor(&fb).unwrap();
    assert_eq!(r.e.floors().len(), 2);
    assert!(r.e.terminal(&fb, "ann").is_none());
    assert!(r.running(&fa, "ann") && r.running(&fa, "worker-a"));
    assert!(r.running(&fc, "ann"));
}

/// M8-1: keys the floor writes to `app.json` (`secretNames`, `automationApproval`) survive a tab
/// change, because the engine's save merges onto the file instead of writing its old copy.
#[test]
fn a_tab_change_keeps_secret_names_and_approval_written_by_the_floor() {
    use am_core::appstate::ApprovalSetting;
    let app = tmp("m8-1").join("app.json");
    let (pa, pb) = (named_project("m81a"), named_project("m81b"));
    let r = Rig::new(&app);
    let fa = r.e.open_folder(&pa).unwrap();
    let _fb = r.e.open_folder(&pb).unwrap();
    // the floor's own writes: load, change, save
    let mut st = AppState::load(&app).unwrap();
    st.secret_names = vec!["GH_TOKEN".into()];
    st.set_approval(&pa.to_string_lossy(), ApprovalSetting::None);
    st.save(&app).unwrap();
    r.e.activate(&fa); // tab change: the engine saves app.json
    r.e.move_floor(1, 0).unwrap();
    let after = AppState::load(&app).unwrap();
    assert_eq!(after.secret_names, vec!["GH_TOKEN".to_string()]);
    assert_eq!(
        after.approval_for(&pa.to_string_lossy()),
        ApprovalSetting::None
    );
    assert_eq!(
        after.tabs.len(),
        2,
        "the engine's own keys are still written"
    );
}

#[test]
fn start_floor_starts_background_floor_without_changing_saved_active_tab() {
    let app = tmp("m24b-start").join("app.json");
    let (pa, pb, pc, pd) = (
        named_project("sfa"),
        named_project("sfb"),
        named_project("sfc"),
        named_project("sfd"),
    );
    {
        let mut r = Rig::new(&app);
        let fa = r.e.open_folder(&pa).unwrap();
        let fb = r.e.open_folder(&pb).unwrap();
        let fc = r.e.open_folder(&pc).unwrap();
        let fd = r.e.open_folder(&pd).unwrap();
        r.e.activate(&fa);
        r.wait("all initial views", |r| {
            r.has_view(&fa) && r.has_view(&fb) && r.has_view(&fc) && r.has_view(&fd)
        });
        r.e.shutdown();
    }

    let mut cfg = floor_cfg();
    cfg.tick = Duration::from_secs(2);
    let (e, rx) = Engine::start_with_state(cfg, app.clone()).unwrap();
    let mut r = Rig {
        e,
        rx,
        events: vec![],
    };
    let back = r.e.restore_tabs();
    assert_eq!(back.len(), 4);
    assert!(back.iter().all(|b| b.floor.is_ok()));

    let tabs = r.e.floors();
    let fa = tabs[0].floor.clone();
    let fd = tabs[3].floor.clone();
    assert_eq!(r.e.active_floor().as_deref(), Some(fa.as_str()));

    // Start the 4th (background-restored) floor as if moved to its own window, plus idempotent
    // repeat and unknown floor id checks.
    r.e.start_floor(&fd);
    r.e.start_floor(&fd);
    r.e.start_floor("unknown-floor");

    r.wait("active and started background floor running", |r| {
        r.running(&fa, "lead") && r.running(&fd, "lead")
    });

    assert_eq!(r.e.active_floor().as_deref(), Some(fa.as_str()));
    let saved = AppState::load(&app).unwrap();
    assert!(am_core::appstate::same_folder(
        saved.active.as_deref().unwrap(),
        &std::fs::canonicalize(&pa).unwrap().to_string_lossy()
    ));
    r.e.shutdown();
}

#[test]
fn tab_store_save_preserves_moved_windows() {
    use am_core::appstate::MovedWinPlace;
    let app = tmp("m24b-mw").join("app.json");
    let (pa, pb) = (named_project("mwa"), named_project("mwb"));
    let r = Rig::new(&app);
    let fa = r.e.open_folder(&pa).unwrap();
    let fb = r.e.open_folder(&pb).unwrap();

    let expected = MovedWinPlace {
        w: 980.0,
        h: 720.0,
        x: Some(40.0),
        y: Some(50.0),
        maximized: false,
    };
    {
        let _g = am_core::appstate::lock_app_json();
        let mut st = AppState::load(&app).unwrap();
        st.set_moved_window(&pa.to_string_lossy(), expected);
        st.save(&app).unwrap();
    }

    r.e.activate(&fa);
    r.e.move_floor(1, 0).unwrap();
    r.e.close_floor(&fb).unwrap();

    let after = AppState::load(&app).unwrap();
    assert_eq!(
        after.moved_window_for(&pa.to_string_lossy()),
        Some(expected)
    );
    assert_eq!(after.tabs.len(), 1);
}

#[test]
fn background_floor_ticks_continuously_before_sessions_boot() {
    use am_core::automation::Schedule;
    use am_core::fleet::FleetSnapshot;
    use am_core::lifecycle::StopReason;
    use am_core::message;
    use am_core::registry::{AgentRecord, PermissionMode, Registry};
    use am_core::FloorLayout;
    use am_engine::automations::MissionSave;
    use am_engine::floor::Floor;
    use chrono::{DateTime, Duration as CDuration, Utc};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    let p = named_project("bg-tick");
    let layout = FloorLayout::new(&p);
    let mut reg = Registry::load(&layout).unwrap();
    let ann = AgentRecord {
        id: "ann".into(),
        name: "Ann".into(),
        cwd: p.clone(),
        provider: "fake".into(),
        model: "m".into(),
        role: "dev".into(),
        goal: "work".into(),
        permission_mode: PermissionMode::Ask,
        created_at: "2026-12-20T00:00:00Z".into(),
        ..Default::default()
    };
    am_core::registry::create_agent_files(&layout, &ann).unwrap();
    reg.agents.push(ann);
    reg.save(&layout).unwrap();

    let t0: DateTime<Utc> = "2026-12-20T10:00:00Z".parse().unwrap();
    let now = Arc::new(Mutex::new(t0));
    let clock_now = now.clone();
    let app_json = tmp("bg-app").join("app.json");
    let auto_dir = tmp("bg-auto");

    let mut cfg = floor_cfg();
    cfg.sleep_background_tabs_on_start = false;
    cfg.scan_every = 1;
    cfg.fleet_every = Duration::from_millis(0);
    cfg.app_json = Some(app_json);
    cfg.automations_dir = Some(auto_dir);
    cfg.clock = Some(Arc::new(move || *clock_now.lock().unwrap()));
    let events: Arc<Mutex<Vec<am_engine::FloorEvent>>> = Arc::default();
    let ev2 = events.clone();
    let sink: am_engine::floor::EventSink = Arc::new(move |e| ev2.lock().unwrap().push(e));
    let terminals = Arc::new(Mutex::new(HashMap::new()));
    let index = Arc::default();

    let mut f = Floor::open(
        "bg-1".into(),
        p.clone(),
        cfg,
        sink,
        terminals.clone(),
        index,
        false,
    )
    .unwrap();

    // Before start_all(): background floor reports BackgroundDeferred / sleeping, no PTYs.
    let v0 = f.view();
    assert!(v0.agents.iter().all(|a| !a.running));
    assert!(v0
        .agents
        .iter()
        .all(|a| a.stop_reason == Some(StopReason::BackgroundDeferred)));
    let snap: FleetSnapshot = am_core::fsutil::read_json(&layout.fleet()).unwrap();
    assert!(snap.agents.iter().all(|a| a.state == "sleeping"));
    assert!(snap
        .agents
        .iter()
        .all(|a| a.stop_reason == Some(StopReason::BackgroundDeferred)));

    // Schedule a 15-minute mission targeting ann while the floor stays in the background, then
    // advance the clock past its due time and write an outbox message.
    f.handle(EngineCommand::MissionSave(MissionSave {
        id: None,
        label: "Hourly check".into(),
        to: "ann".into(),
        body: "check bg floor".into(),
        schedule: Schedule::Interval { every_minutes: 15 },
        enabled: true,
    }));
    *now.lock().unwrap() = t0 + CDuration::minutes(16);

    std::fs::write(
        layout.agent("lead").outbox().join("bg-msg.json"),
        r#"{"to":"ann","act":"inform","subject":"bg work"}"#,
    )
    .unwrap();

    for _ in 0..4 {
        f.tick();
    }

    // Outbox was routed to inbox, mission fired, and both queued in ann's queue — with ZERO spawns.
    assert!(
        message::list_inbox(&layout, "ann")
            .unwrap()
            .iter()
            .any(|m| m.subject == "bg work"),
        "background Floor::tick must route outboxes"
    );
    let q = am_core::queue::Queue::load(&layout, "ann").unwrap();
    assert!(
        q.items
            .iter()
            .any(|i| i.kind == am_core::queue::QueueKind::Messages),
        "background Floor::tick must reconcile inboxes into queue.json"
    );
    assert!(
        q.items
            .iter()
            .any(|i| i.source == am_core::queue::QueueSource::Automation),
        "background Floor::tick must run scheduled missions"
    );
    assert!(
        terminals.lock().unwrap().is_empty(),
        "background tick must not spawn sessions prematurely"
    );

    f.close();
}

#[test]
fn activate_and_start_floor_honor_should_auto_start() {
    use am_core::queue::{PauseKind, Queue};
    use am_core::registry::{AgentRecord, PermissionMode, Registry};
    use am_core::FloorLayout;

    let app = tmp("m23b-autostart").join("app.json");
    let (pa, pb, pc) = (
        named_project("as-a"),
        named_project("as-b"),
        named_project("as-c"),
    );

    // Seed pb (for start_floor) and pc (for activate) with sleeping, handed-off, archived, and
    // BreakerStop agents alongside lead.
    let seed = |p: &Path| {
        let layout = FloorLayout::new(p);
        let mut reg = Registry::load(&layout).unwrap();
        let mk = |id: &str| AgentRecord {
            id: id.into(),
            name: id.into(),
            cwd: p.to_path_buf(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "work".into(),
            permission_mode: PermissionMode::Ask,
            created_at: "2026-12-20T00:00:00Z".into(),
            ..Default::default()
        };
        let mut arch = mk("arch");
        arch.archived = true;
        am_core::registry::create_agent_files(&layout, &arch).unwrap();

        let mut sleeper = mk("sleeper");
        sleeper.sleeping = true;
        sleeper.sleep_at = Some("2026-12-20T10:00:00Z".into());
        am_core::registry::create_agent_files(&layout, &sleeper).unwrap();

        let mut handed = mk("handed");
        handed.handed_off_to = Some("lead".into());
        am_core::registry::create_agent_files(&layout, &handed).unwrap();

        let breaker = mk("breaker");
        am_core::registry::create_agent_files(&layout, &breaker).unwrap();
        let mut q = Queue::default();
        q.add_pause(PauseKind::BreakerStop, Some("loop".into()), None);
        q.save(&layout, "breaker").unwrap();

        reg.agents.extend([arch, sleeper, handed, breaker]);
        reg.save(&layout).unwrap();
    };
    seed(&pb);
    seed(&pc);

    // Record tabs pa (active), pb, pc in app.json.
    {
        let r = Rig::new(&app);
        let fa = r.e.open_folder(&pa).unwrap();
        r.e.open_folder(&pb).unwrap();
        r.e.open_folder(&pc).unwrap();
        r.e.activate(&fa);
        r.e.shutdown();
    }

    let mut cfg = floor_cfg();
    cfg.tick = Duration::from_secs(2);
    let (e, rx) = Engine::start_with_state(cfg, app).unwrap();
    let mut r = Rig {
        e,
        rx,
        events: vec![],
    };
    let back = r.e.restore_tabs();
    assert!(back.iter().all(|b| b.floor.is_ok()));
    let tabs = r.e.floors();
    let fb = tabs[1].floor.clone();
    let fc = tabs[2].floor.clone();

    r.e.start_floor(&fb);
    r.e.activate(&fc);

    r.wait("lead booted on start_floor and activate", |r| {
        r.running(&fb, "lead") && r.running(&fc, "lead")
    });
    std::thread::sleep(Duration::from_millis(200));

    for floor in [&fb, &fc] {
        for skip in ["arch", "sleeper", "handed", "breaker"] {
            assert!(
                !r.running(floor, skip),
                "{skip} on {floor} must be skipped by should_auto_start"
            );
            assert!(r.e.terminal(floor, skip).is_none());
        }
    }
    r.e.shutdown();
}

#[test]
fn background_tabs_stay_asleep_on_restore_and_selective_work_or_activate_or_start_floor_wakes() {
    use am_core::lifecycle::StopReason;
    use am_core::registry::{AgentRecord, PermissionMode, Registry};
    use am_core::FloorLayout;

    let app = tmp("m23c-bg-tabs").join("app.json");
    let (pa, pb, pc) = (
        named_project("bgs-a"),
        named_project("bgs-b"),
        named_project("bgs-c"),
    );

    // Seed B (ann, bob, sleeper, handed) and C (sleeper, handed).
    let seed = |p: &Path, with_workers: bool| {
        let layout = FloorLayout::new(p);
        let mut reg = Registry::load(&layout).unwrap();
        let mk = |id: &str| AgentRecord {
            id: id.into(),
            name: id.into(),
            cwd: p.to_path_buf(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "work".into(),
            permission_mode: PermissionMode::Ask,
            created_at: "2026-12-20T00:00:00Z".into(),
            ..Default::default()
        };
        if with_workers {
            let ann = mk("ann");
            am_core::registry::create_agent_files(&layout, &ann).unwrap();
            let bob = mk("bob");
            am_core::registry::create_agent_files(&layout, &bob).unwrap();
            reg.agents.extend([ann, bob]);
        }
        let mut sleeper = mk("sleeper");
        sleeper.sleeping = true;
        sleeper.sleep_at = Some("2026-12-20T10:00:00Z".into());
        am_core::registry::create_agent_files(&layout, &sleeper).unwrap();

        let mut handed = mk("handed");
        handed.handed_off_to = Some("lead".into());
        am_core::registry::create_agent_files(&layout, &handed).unwrap();

        reg.agents.extend([sleeper, handed]);
        reg.save(&layout).unwrap();
    };
    seed(&pb, true);
    seed(&pc, false);

    {
        let r = Rig::new(&app);
        let fa = r.e.open_folder(&pa).unwrap();
        r.e.open_folder(&pb).unwrap();
        r.e.open_folder(&pc).unwrap();
        r.e.activate(&fa);
        r.e.shutdown();
    }

    // Default sleep_background_tabs_on_start == true: only active tab A boots; B and C stay asleep.
    let mut r = Rig::new(&app);
    assert!(r.e.sleep_background_tabs_on_start());
    let back = r.e.restore_tabs();
    assert!(back.iter().all(|b| b.floor.is_ok()));
    let tabs = r.e.floors();
    let (fa, fb, fc) = (
        tabs[0].floor.clone(),
        tabs[1].floor.clone(),
        tabs[2].floor.clone(),
    );

    r.wait("active tab A lead running", |r| r.running(&fa, "lead"));
    std::thread::sleep(Duration::from_millis(350));

    for bg in [&fb, &fc] {
        assert!(!r.running(bg, "lead"), "bg tab {bg} lead must stay asleep");
        assert!(r.e.terminal(bg, "lead").is_none());
    }
    assert!(!r.running(&fb, "ann") && !r.running(&fb, "bob"));

    // Incoming message on background tab B wakes ONLY target `ann`, leaving `lead` & `bob` asleep.
    let out_b = r.e.layout(&fb).unwrap().agent("lead").outbox();
    std::fs::create_dir_all(&out_b).unwrap();
    std::fs::write(
        out_b.join("wake-ann.json"),
        r#"{"to":"ann","act":"inform","subject":"BG_SELECTIVE_WAKE"}"#,
    )
    .unwrap();
    r.wait("only ann woke on background tab B", |r| {
        r.running(&fb, "ann")
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(!r.running(&fb, "lead"));
    assert!(!r.running(&fb, "bob"));

    // M24b Engine::start_floor(&fc) wakes BackgroundDeferred lead on C while skipping sleeper & handed,
    // and preserves active_floor / saved.active on A.
    r.e.start_floor(&fc);
    r.wait("start_floor woke C lead", |r| r.running(&fc, "lead"));
    assert!(!r.running(&fc, "sleeper"));
    assert!(!r.running(&fc, "handed"));
    assert_eq!(r.e.active_floor().as_deref(), Some(fa.as_str()));
    let saved = AppState::load(&app).unwrap();
    assert!(am_core::appstate::same_folder(
        saved.active.as_deref().unwrap(),
        &std::fs::canonicalize(&pa).unwrap().to_string_lossy()
    ));

    // Activating B wakes remaining BackgroundDeferred agents (lead, bob) while skipping sleeper & handed.
    r.e.activate(&fb);
    r.wait("activate B woke lead and bob", |r| {
        r.running(&fb, "lead") && r.running(&fb, "bob") && r.running(&fb, "ann")
    });
    assert!(!r.running(&fb, "sleeper"));
    assert!(!r.running(&fb, "handed"));
    let _ = StopReason::BackgroundDeferred;
    r.e.shutdown();
}
