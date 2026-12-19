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
