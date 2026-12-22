//! M1-T02 (second file): more engine integration tests with a fake provider (a plain shell stands in for a CLI).
//! Covers wake order, restart with pending mail, per-agent spawn requests, cap of 2, switch persistence,
//! archived recipients, self messages, invalid commands, token cap, event log kinds.

mod common;
use common::{cfg, project, shell_cmd};

use am_core::eventlog::{self, EventKind};
use am_core::message;
use am_core::registry::{AgentPatch, NewAgent, Registry};
use am_core::Act;
use am_engine::{EngineCommand, EngineEvent, EngineHandle, FloorView, HeldReason};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

struct Rig {
    h: EngineHandle,
    rx: UnboundedReceiver<EngineEvent>,
    events: Vec<EngineEvent>,
    project: PathBuf,
}

impl Rig {
    fn open(project: &Path) -> Rig {
        let (h, rx) = EngineHandle::open(project, cfg()).unwrap();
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
    fn view(&mut self) -> FloorView {
        self.drain();
        self.events
            .iter()
            .rev()
            .find_map(|e| match e {
                EngineEvent::Floor(v) => Some((**v).clone()),
                _ => None,
            })
            .expect("no floor view yet")
    }
    fn queue(&mut self, agent: &str) -> Option<am_engine::QueueView> {
        self.drain();
        self.events.iter().rev().find_map(|e| match e {
            EngineEvent::Queue(q) if q.agent == agent => Some(q.clone()),
            _ => None,
        })
    }
    fn wait(&mut self, what: &str, f: impl Fn(&mut Rig) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(25) {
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
    fn terminal_text(&self, id: &str) -> String {
        self.h
            .terminal(id)
            .map(|t| t.full_text().replace(char::from(10), ""))
            .unwrap_or_default()
    }
    fn send_file(&self, from: &str, name: &str, json: serde_json::Value) {
        let dir = self.agent_dir(from).join("outbox");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), json.to_string()).unwrap();
    }
    fn create(&self, name: &str) {
        self.h.send(EngineCommand::CreateAgent(NewAgent {
            name: name.into(),
            cwd: self.project.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "tester".into(),
            goal: "test".into(),
            ..Default::default()
        }));
    }
    fn running(&mut self, id: &str) -> bool {
        self.view()
            .agents
            .iter()
            .any(|a| a.record.id == id && a.running)
    }
    fn all_mail(&self, id: &str) -> Vec<am_core::Message> {
        let l = self.h.layout();
        message::list_inbox(l, id)
            .unwrap()
            .into_iter()
            .chain(message::list_inbox_done(l, id).unwrap())
            .collect()
    }
}

fn write_request(dir: &Path, name: &str, cwd: &Path, objective: &str, extra: serde_json::Value) {
    std::fs::create_dir_all(dir).unwrap();
    let mut j = serde_json::json!({"objective": objective, "cwd": cwd, "name": name, "provider": "fake", "isolate": false});
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        j[k] = v;
    }
    std::fs::write(dir.join(format!("{name}.json")), j.to_string()).unwrap();
}

// ---- F2.1 ----------------------------------------------------------------------------------

#[test]
fn reopening_a_floor_keeps_exactly_one_lead_and_protocol_explains_the_rules() {
    let p = project();
    {
        let mut r = Rig::open(&p);
        r.wait("lead", |r| r.running("lead"));
        r.h.shutdown();
    }
    let mut r = Rig::open(&p);
    let v = r.view();
    assert_eq!(v.agents.iter().filter(|a| a.record.id == "lead").count(), 1);
    assert_eq!(v.agents.iter().filter(|a| a.record.is_lead()).count(), 1);
    let proto = std::fs::read_to_string(p.join(".agentmonitor/PROTOCOL.md")).unwrap();
    for needle in ["outbox", "spawn-requests", "act", "in_reply_to", "done"] {
        assert!(proto.contains(needle), "PROTOCOL.md lacks `{needle}`");
    }
    let reg = Registry::load(r.h.layout()).unwrap();
    assert_eq!(reg.agents.iter().filter(|a| a.id == "lead").count(), 1);
}

#[test]
fn lead_message_reaches_a_named_agent_by_id_or_by_display_name() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Back End");
    r.wait("agent", |r| r.running("back-end"));
    r.send_file(
        "lead",
        "a.json",
        serde_json::json!({"to":"back-end","act":"inform","subject":"by-id","body":""}),
    );
    r.send_file(
        "lead",
        "b.json",
        serde_json::json!({"to":"Back End","act":"inform","subject":"by-name","body":""}),
    );
    r.wait("both delivered", |r| r.all_mail("back-end").len() == 2);
}

// ---- F3.1 / F3.2 ---------------------------------------------------------------------------

#[test]
fn two_messages_are_printed_in_one_wake_oldest_first() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.running("ann"));
    // let the start brief finish so the agent is idle
    std::thread::sleep(Duration::from_millis(1500));
    r.send_file(
        "lead",
        "1.json",
        serde_json::json!({"to":"ann","act":"request","subject":"first-msg-aaa","body":"x"}),
    );
    std::thread::sleep(Duration::from_millis(5));
    r.send_file(
        "lead",
        "2.json",
        serde_json::json!({"to":"ann","act":"request","subject":"second-msg-bbb","body":"y"}),
    );
    r.wait("both printed", |r| {
        let t = r.terminal_text("ann");
        t.contains("first-msg-aaa") && t.contains("second-msg-bbb")
    });
    let t = r.terminal_text("ann");
    // the typed command is echoed, so look at the first occurrence of each: order must hold
    assert!(
        t.find("first-msg-aaa").unwrap() < t.find("second-msg-bbb").unwrap(),
        "oldest message must be printed first"
    );
    r.wait("both filed done", |r| {
        message::list_inbox_done(r.h.layout(), "ann").unwrap().len() == 2
    });
    assert!(message::list_inbox(r.h.layout(), "ann").unwrap().is_empty());
}

#[test]
fn work_id_and_reply_to_arrive_unchanged_and_sender_keeps_a_copy() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.running("ann"));
    r.send_file(
        "lead",
        "m.json",
        serde_json::json!({"to":"ann","act":"query","subject":"Q","body":"b","work":"AMN-9","in_reply_to":"some-earlier-id"}),
    );
    r.wait("delivered", |r| !r.all_mail("ann").is_empty());
    let m = r.all_mail("ann").remove(0);
    assert_eq!(m.work.as_deref(), Some("AMN-9"));
    assert_eq!(m.in_reply_to.as_deref(), Some("some-earlier-id"));
    assert_eq!(m.from, "lead");
    assert_eq!(m.act, Act::Query);
    assert!(chrono::DateTime::parse_from_rfc3339(&m.time).is_ok());
    r.wait("sender copy filed", |r| {
        message::list_sent(r.h.layout(), "lead").unwrap().len() == 1
    });
    let sent = message::list_sent(r.h.layout(), "lead").unwrap();
    assert_eq!(sent[0].id, m.id, "sender copy has the same id");
}

#[test]
fn message_to_an_archived_agent_is_refused_with_a_reason() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.running("ann"));
    r.h.send(EngineCommand::ArchiveAgent("ann".into()));
    r.wait("archived", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.record.archived)
    });
    r.send_file(
        "lead",
        "x.json",
        serde_json::json!({"to":"ann","act":"request","subject":"s"}),
    );
    let reason = r.agent_dir("lead").join("outbox/.failed/x.json.reason.txt");
    r.wait("refused", |_| reason.exists());
    assert!(std::fs::read_to_string(reason)
        .unwrap()
        .contains("archived"));
    assert!(r.all_mail("ann").is_empty());
}

#[test]
fn message_to_self_is_refused_and_broadcast_skips_archived() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.create("Bob");
    r.wait("3", |r| r.view().agents.len() == 3);
    r.h.send(EngineCommand::ArchiveAgent("bob".into()));
    r.wait("bob archived", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "bob" && a.record.archived)
    });
    r.send_file(
        "ann",
        "self.json",
        serde_json::json!({"to":"ann","act":"inform","subject":"s"}),
    );
    r.send_file(
        "lead",
        "bc.json",
        serde_json::json!({"to":"broadcast","act":"note","subject":"bc","body":""}),
    );
    r.wait("self refused", |r| {
        r.agent_dir("ann")
            .join("outbox/.failed/self.json.reason.txt")
            .exists()
    });
    r.wait("broadcast delivered to ann", |r| {
        // ann also gets the app's bounce for the refused `self.json` (M19)
        let m = r.all_mail("ann");
        m.iter().filter(|x| x.subject == "bc").count() == 1
            && m.iter()
                .any(|x| x.subject.starts_with("Outbox message failed: self.json"))
    });
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        r.all_mail("bob").is_empty(),
        "archived agents get no broadcast"
    );
}

#[test]
fn unicode_subject_and_body_survive_delivery() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.running("ann"));
    r.send_file(
        "lead",
        "u.json",
        serde_json::json!({"to":"ann","act":"note","subject":"héllo ✓ 世界","body":"line1\nline2 → ok"}),
    );
    r.wait("delivered", |r| !r.all_mail("ann").is_empty());
    let m = r.all_mail("ann").remove(0);
    assert_eq!(m.subject, "héllo ✓ 世界");
    assert_eq!(m.body, "line1\nline2 → ok");
}

#[test]
fn mail_waiting_while_the_app_was_closed_is_delivered_after_restart() {
    let p = project();
    {
        let mut r = Rig::open(&p);
        r.create("Ann");
        r.wait("ann", |r| r.running("ann"));
        r.h.shutdown();
    }
    // the app is closed; an inbox file and an outbox file are left behind
    let l = am_core::FloorLayout::new(&p);
    let d = message::MessageDraft::parse(
        r#"{"to":"ann","act":"request","subject":"left-in-inbox-kkk","body":"b"}"#,
    )
    .unwrap();
    message::write_inbox(&l, &mut message::stamp(&d, "lead", "ann", 1)).unwrap();
    std::fs::write(
        p.join(".agentmonitor/agents/lead/outbox/late.json"),
        r#"{"to":"ann","act":"inform","subject":"left-in-outbox-lll","body":""}"#,
    )
    .unwrap();
    let mut r = Rig::open(&p);
    r.wait("ann running", |r| r.running("ann"));
    r.wait("inbox mail printed after restart", |r| {
        r.terminal_text("ann").contains("left-in-inbox-kkk")
    });
    r.wait("outbox file routed", |r| {
        r.all_mail("ann")
            .iter()
            .any(|m| m.subject == "left-in-outbox-lll")
    });
    r.wait("filed", |r| {
        message::list_inbox_done(r.h.layout(), "ann")
            .unwrap()
            .iter()
            .any(|m| m.subject == "left-in-inbox-kkk")
    });
}

// ---- F2.2 ----------------------------------------------------------------------------------

#[test]
fn an_agents_own_spawn_request_makes_it_the_parent_and_receives_the_report() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.running("ann"));
    write_request(
        &p.join(".agentmonitor/agents/ann/spawn-requests"),
        "helper",
        &p,
        "help-obj-1",
        serde_json::json!({}),
    );
    r.wait("temp up", |r| r.running("helper"));
    let v = r.view();
    let t = v.agents.iter().find(|a| a.record.id == "helper").unwrap();
    assert_eq!(t.record.parent.as_deref(), Some("ann"));
    assert!(t.record.is_temp);
    r.send_file(
        "helper",
        "d.json",
        serde_json::json!({"to":"ann","act":"done","subject":"fin","body":"result-xyz"}),
    );
    r.wait("temp gone", |r| {
        r.view().agents.iter().all(|a| a.record.id != "helper")
    });
    assert!(r.all_mail("ann").iter().any(|m| m.subject == "fin"));
    assert!(
        r.all_mail("lead").iter().all(|m| m.subject != "fin"),
        "report goes to the parent only"
    );
}

#[test]
fn plain_folder_temp_is_torn_down_on_done_without_a_branch() {
    let p = project();
    let mut r = Rig::open(&p);
    write_request(
        &p.join(".agentmonitor/spawn-requests"),
        "plain-t",
        &p,
        "o",
        serde_json::json!({}),
    );
    r.wait("up", |r| r.running("plain-t"));
    let before = std::fs::read_dir(&p).unwrap().count();
    r.send_file(
        "plain-t",
        "d.json",
        serde_json::json!({"to":"lead","act":"done","subject":"fin-plain","body":"ok"}),
    );
    r.wait("gone", |r| {
        r.view().agents.iter().all(|a| a.record.id != "plain-t")
    });
    assert!(!r.agent_dir("plain-t").exists());
    assert!(Registry::load(r.h.layout())
        .unwrap()
        .get("plain-t")
        .is_none());
    assert!(p.is_dir() && std::fs::read_dir(&p).unwrap().count() == before);
    let rep = r
        .all_mail("lead")
        .into_iter()
        .find(|m| m.subject == "fin-plain")
        .expect("report");
    assert_eq!(rep.from, "plain-t");
    assert_eq!(rep.act, Act::Done);
    let kinds: Vec<_> = eventlog::read_all(r.h.layout())
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert!(kinds.contains(&EventKind::TempDone));
}

/// B2 (fixed): archive, stop and temp teardown kill the process through `stop_session`, which
/// now logs one `exit` event.
#[test]
fn app_initiated_stops_are_logged_as_exit() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.running("ann"));
    r.h.send(EngineCommand::ArchiveAgent("ann".into()));
    r.wait("stopped", |r| !r.running("ann"));
    std::thread::sleep(Duration::from_millis(500));
    let exits = eventlog::read_all(r.h.layout())
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == EventKind::Exit && e.agent.as_deref() == Some("ann"))
        .count();
    assert_eq!(exits, 1, "archiving ann should log one exit event");
}

#[test]
fn cap_of_two_allows_two_and_holds_the_third() {
    let p = project();
    let mut r = Rig::open(&p);
    r.h.send(EngineCommand::SetTemps {
        enabled: true,
        max: 2,
    });
    r.wait("cap 2", |r| r.view().settings.max_temps == 2);
    let reqs = p.join(".agentmonitor/spawn-requests");
    for n in ["a1", "a2", "a3"] {
        write_request(&reqs, n, &p, "o", serde_json::json!({}));
        std::thread::sleep(Duration::from_millis(150));
    }
    r.wait("two running and one held", |r| {
        let v = r.view();
        v.running_temps == 2 && v.held.len() == 1
    });
    assert_eq!(r.view().held[0].reason, HeldReason::CapReached);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(r.view().running_temps, 2, "never more than the cap");
}

#[test]
fn temps_switch_and_cap_are_saved_and_a_held_request_survives_restart() {
    let p = project();
    {
        let mut r = Rig::open(&p);
        r.h.send(EngineCommand::SetTemps {
            enabled: false,
            max: 4,
        });
        r.wait("off", |r| !r.view().settings.temps_enabled);
        write_request(
            &p.join(".agentmonitor/spawn-requests"),
            "wait-t",
            &p,
            "o",
            serde_json::json!({}),
        );
        r.wait("held", |r| r.view().held.len() == 1);
        r.h.shutdown();
    }
    let mut r = Rig::open(&p);
    let v = r.view();
    assert!(!v.settings.temps_enabled);
    assert_eq!(v.settings.max_temps, 4);
    r.wait("still held", |r| r.view().held.len() == 1);
    assert!(r.view().agents.iter().all(|a| !a.record.is_temp));
}

#[test]
fn token_cap_and_name_from_a_request_are_stored_on_the_temp() {
    let p = project();
    let mut r = Rig::open(&p);
    write_request(
        &p.join(".agentmonitor/spawn-requests"),
        "capped",
        &p,
        "o",
        serde_json::json!({"tokenCap": 12345}),
    );
    r.wait("up", |r| r.running("capped"));
    let v = r.view();
    let t = v.agents.iter().find(|a| a.record.id == "capped").unwrap();
    assert_eq!(t.record.token_cap, Some(12345));
    assert_eq!(t.record.name, "capped");
}

// ---- F1 ------------------------------------------------------------------------------------

#[test]
fn invalid_create_reports_an_error_and_adds_nothing_and_duplicate_names_get_a_suffix() {
    let p = project();
    let mut r = Rig::open(&p);
    r.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "".into(),
        cwd: p.clone(),
        provider: "fake".into(),
        ..Default::default()
    }));
    r.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "Ghost".into(),
        cwd: p.join("missing-dir"),
        provider: "fake".into(),
        ..Default::default()
    }));
    r.wait("two errors", |r| {
        r.drain();
        r.events
            .iter()
            .filter(|e| matches!(e, EngineEvent::Error(_)))
            .count()
            >= 2
    });
    assert_eq!(r.view().agents.len(), 1, "only the lead");
    r.create("Dup");
    r.create("Dup");
    r.wait("dup suffix", |r| {
        let v = r.view();
        v.agents.iter().any(|a| a.record.id == "dup")
            && v.agents.iter().any(|a| a.record.id == "dup-2")
    });
}

#[test]
fn edit_agent_through_the_engine_is_saved_and_survives_restart() {
    let p = project();
    {
        let mut r = Rig::open(&p);
        r.create("Ann");
        r.wait("ann", |r| r.running("ann"));
        r.h.send(EngineCommand::EditAgent {
            id: "ann".into(),
            patch: AgentPatch {
                role: Some("Reviewer".into()),
                goal: Some("Review all the things".into()),
                ..Default::default()
            },
        });
        r.wait("edited", |r| {
            r.view()
                .agents
                .iter()
                .any(|a| a.record.id == "ann" && a.record.role == "Reviewer")
        });
        r.h.shutdown();
    }
    let r = Rig::open(&p);
    let reg = Registry::load(r.h.layout()).unwrap();
    assert_eq!(reg.get("ann").unwrap().goal, "Review all the things");
}

#[test]
fn every_agent_has_its_own_terminal_with_distinct_sessions() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.create("Bob");
    r.wait("both running", |r| r.running("ann") && r.running("bob"));
    let a = r.h.terminal("ann").unwrap();
    let b = r.h.terminal("bob").unwrap();
    assert!(!std::sync::Arc::ptr_eq(&a, &b));
    assert!(r.h.terminal("ghost").is_none());
}

#[test]
fn log_records_app_start_spawn_message_in_order_of_time() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.running("ann"));
    r.send_file(
        "lead",
        "m.json",
        serde_json::json!({"to":"ann","act":"inform","subject":"log-me"}),
    );
    r.wait("delivered", |r| !r.all_mail("ann").is_empty());
    let log = eventlog::read_all(r.h.layout()).unwrap();
    let kinds: Vec<_> = log.iter().map(|e| e.kind).collect();
    assert_eq!(kinds[0], EventKind::AppStart, "first event is app-start");
    assert!(kinds.contains(&EventKind::Spawn) && kinds.contains(&EventKind::Message));
    let times: Vec<_> = log.iter().map(|e| e.time.clone()).collect();
    let mut sorted = times.clone();
    sorted.sort();
    assert_eq!(times, sorted, "log is chronological");
}

// ---- B3: orchestrator agent requests -------------------------------------------------------

fn write_agent_request(dir: &Path, name: &str, json: serde_json::Value) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{name}.json")), json.to_string()).unwrap();
}

#[test]
fn lead_can_clear_restart_start_and_create_agents_by_file() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann running", |r| r.running("ann"));
    let reqs = r.agent_dir("lead").join("agent-requests");

    // clear (generic provider: restarts the session) by display name
    let first = r.h.terminal("ann").unwrap();
    write_agent_request(
        &reqs,
        "c1",
        serde_json::json!({"action":"clear","agent":"Ann"}),
    );
    r.wait("clear done", |_| reqs.join(".done/c1.json").exists());
    r.wait("new session after clear", |r| {
        r.h.terminal("ann")
            .map(|t| !std::sync::Arc::ptr_eq(&t, &first))
            .unwrap_or(false)
    });
    assert!(eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .any(|e| e.kind == EventKind::Clear && e.agent.as_deref() == Some("ann")));

    // restart from the lead's own folder
    let second = r.h.terminal("ann").unwrap();
    write_agent_request(
        &r.agent_dir("lead").join("agent-requests"),
        "r1",
        serde_json::json!({"action":"restart","agent":"ann"}),
    );
    r.wait("restart", |r| {
        r.h.terminal("ann")
            .map(|t| !std::sync::Arc::ptr_eq(&t, &second))
            .unwrap_or(false)
    });

    // start an archived agent restores it
    r.h.send(EngineCommand::ArchiveAgent("ann".into()));
    r.wait("ann stopped", |r| !r.running("ann"));
    write_agent_request(
        &reqs,
        "s1",
        serde_json::json!({"action":"start","agent":"ann"}),
    );
    r.wait("ann running again", |r| r.running("ann"));

    // starting a running agent fails with a reason
    write_agent_request(
        &reqs,
        "s2",
        serde_json::json!({"action":"start","agent":"ann"}),
    );
    r.wait("s2 failed", |_| {
        reqs.join(".failed/s2.json.note.txt").exists()
    });
    assert!(
        std::fs::read_to_string(reqs.join(".failed/s2.json.note.txt"))
            .unwrap()
            .contains("already running")
    );

    // create a permanent agent
    write_agent_request(
        &reqs,
        "n1",
        serde_json::json!({"action":"create","name":"Bob","cwd":p,"provider":"fake","model":"m","role":"dev","goal":"g"}),
    );
    r.wait("bob running", |r| r.running("bob"));
    assert!(!r
        .view()
        .agents
        .iter()
        .any(|a| a.record.id == "bob" && a.record.is_temp));
}

#[test]
fn agent_request_for_unknown_or_lead_or_bad_json_is_failed_with_reason() {
    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead running", |r| r.running("lead"));
    let reqs = r.agent_dir("lead").join("agent-requests");
    write_agent_request(
        &reqs,
        "u1",
        serde_json::json!({"action":"clear","agent":"nobody"}),
    );
    write_agent_request(
        &reqs,
        "u2",
        serde_json::json!({"action":"clear","agent":"lead"}),
    );
    std::fs::write(reqs.join("bad.json"), "{ nope").unwrap();
    r.wait("all failed", |_| {
        ["u1", "u2", "bad"]
            .iter()
            .all(|n| reqs.join(format!(".failed/{n}.json.note.txt")).exists())
    });
    assert!(r.running("lead"), "lead keeps running");
}

#[test]
fn agent_requests_in_floor_root_folder_are_ignored() {
    // M5: only the lead's own folder is honoured; any agent can write to the floor root.
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann running", |r| r.running("ann"));
    let root = p.join(".agentmonitor/agent-requests");
    write_agent_request(
        &root,
        "x1",
        serde_json::json!({"action":"create","name":"Eve","cwd":p,"provider":"fake","model":"m"}),
    );
    // A request in the lead's folder written afterwards is handled; by then the root one would
    // have been too, had it been scanned.
    let reqs = r.agent_dir("lead").join("agent-requests");
    write_agent_request(
        &reqs,
        "ok",
        serde_json::json!({"action":"restart","agent":"ann"}),
    );
    r.wait("lead request done", |_| reqs.join(".done/ok.json").exists());
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert!(
        root.join("x1.json").exists(),
        "root request must stay untouched"
    );
    assert!(!root.join(".done/x1.json").exists());
    assert!(!r.view().agents.iter().any(|a| a.record.id == "eve"));
}

#[test]
fn protocol_md_documents_agent_requests() {
    let p = project();
    let r = Rig::open(&p);
    let text = std::fs::read_to_string(r.h.layout().protocol_md()).unwrap();
    assert!(text.contains("agent-requests"));
    assert!(text.contains("\"action\": \"clear\""));
}

// ---- review M3: interrupted turn without a Stop hook ----------------------------------------

struct TeleFake;

impl am_engine::Provider for TeleFake {
    fn name(&self) -> &str {
        "tele"
    }
    fn launch(
        &self,
        ctx: &am_engine::provider::LaunchCtx,
    ) -> Result<am_engine::provider::LaunchSpec, am_engine::provider::ProviderError> {
        am_engine::GenericProvider {
            name: "tele".into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<am_engine::provider::Telemetry> {
        use am_engine::provider::Telemetry;
        match line.trim() {
            "session" => Some(Telemetry::Session {
                source: "startup".into(),
                model: None,
                session_id: None,
            }),
            "prompt" => Some(Telemetry::Prompt { text: None }),
            "stop" => Some(Telemetry::Stop {
                bg_work: am_core::sleep::BgWorkState::None,
            }),
            _ => None,
        }
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
}

#[test]
fn interrupted_turn_without_stop_hook_returns_to_idle_and_is_woken_again() {
    use am_core::registry::AgentState;
    let p = project();
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": shell_cmd(), "tele": shell_cmd() }
    });
    std::fs::write(p.join(".agentmonitor/settings.json"), settings.to_string()).unwrap();
    let mut c = cfg();
    c.interrupt_idle = Duration::from_millis(1500);
    c.queue_continue_on_failure = true;
    c.providers = vec![std::sync::Arc::new(TeleFake)];
    let (h, rx) = EngineHandle::open(&p, c).unwrap();
    let mut r = Rig {
        h,
        rx,
        events: vec![],
        project: p.clone(),
    };
    r.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "Ann".into(),
        cwd: p.clone(),
        provider: "tele".into(),
        model: "m".into(),
        role: "t".into(),
        goal: "g".into(),
        ..Default::default()
    }));
    r.wait("ann running", |r| r.running("ann"));
    let tele = r.h.layout().agent("ann").telemetry_events();
    std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
    let append = |line: &str| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&tele)
            .unwrap();
        writeln!(f, "{line}").unwrap();
    };
    let state = |r: &mut Rig| {
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .map(|a| a.state)
    };
    let wakes = |r: &Rig| {
        eventlog::read_all(r.h.layout())
            .unwrap()
            .iter()
            .filter(|e| e.kind == EventKind::Wake && e.agent.as_deref() == Some("ann"))
            .count()
    };
    append("session");
    // The start brief goes in first (boot injection); let that turn finish normally.
    r.wait("boot injected", |r| state(r) == Some(AgentState::Active));
    append("prompt");
    append("stop");
    r.wait("idle after boot", |r| state(r) == Some(AgentState::Idle));
    let before = wakes(&r);

    // A message wakes Ann; the turn starts (prompt) but never ends (no stop: stuck at limit / manual Esc).
    r.send_file(
        "lead",
        "m1.json",
        serde_json::json!({"to":"ann","act":"request","subject":"one"}),
    );
    r.wait("first wake", |r| wakes(r) == before + 1);
    append("prompt");
    r.wait("active", |r| state(r) == Some(AgentState::Active));
    r.wait("recovers to idle with no stop", |r| {
        state(r) == Some(AgentState::Idle)
    });

    // Plan section 10 L1: re-delivered at most once. Second wake also gets stuck without Stop hook.
    r.wait("second wake (single retry)", |r| wakes(r) == before + 2);
    append("prompt");
    r.wait("active on retry", |r| state(r) == Some(AgentState::Active));
    r.wait("recovers to idle after second interrupt", |r| {
        state(r) == Some(AgentState::Idle)
    });

    // Wait past another interrupt_idle window: must NEVER wake a third time; item is Failed and
    // message stays in inbox/.
    std::thread::sleep(Duration::from_millis(1800));
    assert_eq!(wakes(&r), before + 2, "must not re-wake a third time");
    let failed = r.queue("ann").unwrap();
    assert!(
        failed.items.iter().any(|i| {
            i.item.state == am_core::queue::ItemState::Failed
                && i.item
                    .error
                    .as_deref()
                    .is_some_and(|e| e.contains("turn ended twice without an answer"))
        }),
        "expected Failed item after two interrupted turns: {:?}",
        failed.items
    );
    assert!(
        !message::list_inbox(r.h.layout(), "ann").unwrap().is_empty(),
        "messages must stay in inbox/ after L1 failure"
    );
    assert!(
        std::fs::read_dir(r.h.layout().agent("ann").inbox_cancelled())
            .map(|mut d| d.next().is_none())
            .unwrap_or(true),
        "L1 must NOT file unrequested interrupted messages as cancelled"
    );

    // A later message (m2) still wakes the agent normally under M16 continue-on-failure.
    r.send_file(
        "lead",
        "m2.json",
        serde_json::json!({"to":"ann","act":"request","subject":"two"}),
    );
    r.wait("new message wakes agent", |r| wakes(r) == before + 3);
}
