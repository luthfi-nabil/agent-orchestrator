//! Integration tests: a real engine thread, real PTYs, a plain shell standing in for a CLI
//! (the "generic" adapter), no Claude login needed.

mod common;
use common::{cfg, project, tmp};

use am_core::eventlog;
use am_core::message::{self, MessageDraft};
use am_core::registry::{NewAgent, Registry};
use am_engine::{EngineCommand, EngineEvent, EngineHandle, FloorView, HeldReason};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

/// Project folder whose settings use the shell as every provider.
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
            .find_map(|e| {
                if let EngineEvent::Floor(v) = e {
                    Some((**v).clone())
                } else {
                    None
                }
            })
            .expect("no floor view yet")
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
        // Rows wrap at the terminal width, so drop line breaks before matching.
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
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?} failed");
}

fn git_repo() -> PathBuf {
    let d = tmp("repo");
    git(&d, &["init", "-q"]);
    std::fs::write(d.join("a.txt"), "a").unwrap();
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-q", "-m", "init"]);
    d
}

// ---- tests ---------------------------------------------------------------------------------

#[test]
fn open_makes_lead_protocol_and_starts_it() {
    let p = project();
    let mut r = Rig::open(&p);
    let v = r.view();
    let lead = v
        .agents
        .iter()
        .find(|a| a.record.id == "lead")
        .expect("lead");
    assert_eq!(lead.record.role, "Orchestrator");
    assert!(p.join(".agentmonitor").join("PROTOCOL.md").exists());
    assert!(p.join(".agentmonitor").join("registry.json").exists());
    r.wait("lead running", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "lead" && a.running)
    });
    assert!(r.h.terminal("lead").is_some());
    let log = eventlog::read_all(r.h.layout()).unwrap();
    assert!(log.iter().any(|e| e.kind == eventlog::EventKind::AppStart));
    assert!(log
        .iter()
        .any(|e| e.kind == eventlog::EventKind::Spawn && e.agent.as_deref() == Some("lead")));
}

#[test]
fn agents_survive_restart_archive_and_restore() {
    let p = project();
    {
        let mut r = Rig::open(&p);
        r.create("Ann");
        r.create("Bob");
        r.wait("two agents", |r| r.view().agents.len() == 3);
        r.h.send(EngineCommand::ArchiveAgent("bob".into()));
        r.wait("bob archived", |r| {
            r.view().agents.iter().any(|a| {
                a.record.id == "bob" && a.state == am_core::AgentState::Archived && !a.running
            })
        });
        r.h.shutdown();
    }
    // App restart: same folder, new engine.
    let mut r = Rig::open(&p);
    let v = r.view();
    assert_eq!(v.agents.len(), 3);
    assert!(
        v.agents
            .iter()
            .find(|a| a.record.id == "bob")
            .unwrap()
            .record
            .archived
    );
    r.wait("ann restarted", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.running)
    });
    assert!(
        !r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "bob")
            .unwrap()
            .running,
        "archived must not start"
    );
    r.h.send(EngineCommand::RestoreAgent("bob".into()));
    r.wait("bob restored and running", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "bob" && !a.record.archived && a.running)
    });
    assert!(Registry::load(r.h.layout()).unwrap().get("bob").is_some());
}

#[test]
fn message_is_delivered_and_wakes_the_receiver() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann running", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.running)
    });
    r.send_file(
        "lead",
        "m1.json",
        serde_json::json!({"to":"ann","act":"request","subject":"wake-subject-xyz","body":"please do work-abc","work":"AMN-1"}),
    );
    r.wait("inbox file", |r| {
        let l = r.h.layout().clone();
        message::list_inbox(&l, "ann")
            .map(|m| !m.is_empty())
            .unwrap_or(false)
            || message::list_inbox_done(&l, "ann")
                .map(|m| !m.is_empty())
                .unwrap_or(false)
    });
    // woken: the wake prompt printed the message in the terminal
    r.wait("wake text in terminal", |r| {
        r.terminal_text("ann").contains("wake-subject-xyz")
    });
    assert!(
        r.terminal_text("ann").contains("from: lead"),
        "{}",
        r.terminal_text("ann")
    );
    // after the turn ends the message is filed as handled
    r.wait("filed to .done", |r| {
        message::list_inbox_done(r.h.layout(), "ann")
            .map(|m| m.len() == 1)
            .unwrap_or(false)
    });
    assert!(message::list_inbox(r.h.layout(), "ann").unwrap().is_empty());
    // schema: app added id, from, time; sender keeps a copy in .sent
    let done = message::list_inbox_done(r.h.layout(), "ann")
        .unwrap()
        .remove(0);
    assert_eq!(done.from, "lead");
    assert_eq!(done.work.as_deref(), Some("AMN-1"));
    assert!(!done.id.is_empty() && !done.time.is_empty());
    assert_eq!(message::list_sent(r.h.layout(), "lead").unwrap().len(), 1);
    assert!(message::pending_outbox(r.h.layout(), "lead").is_empty());
    r.drain();
    assert!(r
        .events
        .iter()
        .any(|e| matches!(e, EngineEvent::Message(m) if m.subject == "wake-subject-xyz")));
    let recs = r.h.messages("ann");
    assert_eq!(recs.len(), 1);
}

#[test]
fn note_does_not_wake() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann running", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.running)
    });
    r.send_file(
        "lead",
        "n.json",
        serde_json::json!({"to":"ann","act":"note","subject":"quiet-note-qqq","body":"fyi"}),
    );
    r.wait("note delivered", |r| {
        message::list_inbox(r.h.layout(), "ann")
            .map(|m| m.len() == 1)
            .unwrap_or(false)
    });
    std::thread::sleep(Duration::from_millis(2500));
    assert!(
        !r.terminal_text("ann").contains("quiet-note-qqq"),
        "a note must not wake"
    );
    assert_eq!(
        message::list_inbox(r.h.layout(), "ann").unwrap().len(),
        1,
        "note stays in the inbox"
    );
    // a request later wakes and the note rides along
    r.send_file(
        "lead",
        "q.json",
        serde_json::json!({"to":"ann","act":"request","subject":"real-request-rrr","body":"go"}),
    );
    r.wait("wake text", |r| {
        r.terminal_text("ann").contains("real-request-rrr")
    });
    assert!(
        r.terminal_text("ann").contains("quiet-note-qqq"),
        "note rides the next wake"
    );
}

#[test]
fn bad_files_and_unknown_recipients_go_to_failed_with_reason() {
    let p = project();
    let mut r = Rig::open(&p);
    let ob = r.agent_dir("lead").join("outbox");
    std::fs::write(ob.join("bad.json"), "not json at all").unwrap();
    r.send_file(
        "lead",
        "ghost.json",
        serde_json::json!({"to":"nobody","act":"inform","subject":"s","body":"b"}),
    );
    r.send_file(
        "lead",
        "badact.json",
        serde_json::json!({"to":"lead","act":"shout","subject":"s"}),
    );
    r.wait("all failed", |r| {
        let f = r.agent_dir("lead").join("outbox").join(".failed");
        ["bad.json", "ghost.json", "badact.json"]
            .iter()
            .all(|n| f.join(n).exists() && f.join(format!("{n}.reason.txt")).exists())
    });
    let reason = std::fs::read_to_string(
        r.agent_dir("lead")
            .join("outbox")
            .join(".failed")
            .join("ghost.json.reason.txt"),
    )
    .unwrap();
    assert!(reason.contains("unknown recipient"), "{reason}");
    assert!(message::pending_outbox(r.h.layout(), "lead").is_empty());
}

#[test]
fn broadcast_reaches_everyone_but_the_sender() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.create("Bob");
    r.wait("3 agents", |r| r.view().agents.len() == 3);
    r.send_file(
        "lead",
        "b.json",
        serde_json::json!({"to":"broadcast","act":"note","subject":"all-hands","body":"x"}),
    );
    r.wait("delivered to both", |r| {
        ["ann", "bob"].iter().all(|a| {
            message::list_inbox(r.h.layout(), a)
                .map(|m| m.len() == 1)
                .unwrap_or(false)
        })
    });
    assert!(message::list_inbox(r.h.layout(), "lead")
        .unwrap()
        .is_empty());
    let a = message::list_inbox(r.h.layout(), "ann").unwrap().remove(0);
    let b = message::list_inbox(r.h.layout(), "bob").unwrap().remove(0);
    assert_ne!(a.id, b.id, "each recipient gets its own stamped message");
}

#[test]
fn hop_limit_refuses_long_reply_chains() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann", |r| r.view().agents.len() == 2);
    // Ann holds a message that is already hop 8 and replies to it.
    let draft =
        MessageDraft::parse(r#"{"to":"ann","act":"request","subject":"deep","body":""}"#).unwrap();
    let mut deep = message::stamp(&draft, "lead", "ann", 8);
    deep.id = "2026-01-01T00-00-00-000Z-aaaaaa".into();
    am_core::fsutil::atomic_write_json(
        &r.agent_dir("ann")
            .join("inbox")
            .join(".done")
            .join("deep.json"),
        &deep,
    )
    .unwrap();
    r.send_file(
        "ann",
        "reply.json",
        serde_json::json!({"to":"lead","act":"inform","subject":"re","in_reply_to":deep.id}),
    );
    r.wait("refused", |r| {
        r.agent_dir("ann")
            .join("outbox")
            .join(".failed")
            .join("reply.json.reason.txt")
            .exists()
    });
    let reason = std::fs::read_to_string(
        r.agent_dir("ann")
            .join("outbox")
            .join(".failed")
            .join("reply.json.reason.txt"),
    )
    .unwrap();
    assert!(reason.contains("hop limit"), "{reason}");
    // a shallow reply is fine and counts one more hop
    let shallow = message::stamp(&draft, "lead", "ann", 2);
    am_core::fsutil::atomic_write_json(
        &r.agent_dir("ann")
            .join("inbox")
            .join(".done")
            .join("sh.json"),
        &shallow,
    )
    .unwrap();
    r.send_file(
        "ann",
        "ok.json",
        serde_json::json!({"to":"lead","act":"inform","subject":"ok","in_reply_to":shallow.id}),
    );
    r.wait("delivered", |r| {
        message::list_inbox(r.h.layout(), "lead")
            .map(|m| m.iter().any(|x| x.subject == "ok"))
            .unwrap_or(false)
            || message::list_inbox_done(r.h.layout(), "lead")
                .map(|m| m.iter().any(|x| x.subject == "ok"))
                .unwrap_or(false)
    });
    let got = message::list_inbox(r.h.layout(), "lead")
        .unwrap()
        .into_iter()
        .chain(message::list_inbox_done(r.h.layout(), "lead").unwrap())
        .find(|x| x.subject == "ok")
        .unwrap();
    assert_eq!(got.hops, 3);
}

#[test]
fn user_message_is_delivered_from_user() {
    let p = project();
    let mut r = Rig::open(&p);
    r.h.send(EngineCommand::ChatPost {
        to: vec![],
        text: "from-the-human

hi"
        .into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: None,
    });
    r.wait("terminal shows it", |r| {
        r.terminal_text("lead").contains("from-the-human")
    });
    let all = r.h.messages("lead");
    assert_eq!(all[0].message.from, "user");
}

fn write_request(dir: &Path, name: &str, cwd: &Path, objective: &str, isolate: bool) {
    std::fs::create_dir_all(dir).unwrap();
    let j = serde_json::json!({"objective": objective, "cwd": cwd, "name": name, "provider": "fake", "isolate": isolate});
    std::fs::write(dir.join(format!("{name}.json")), j.to_string()).unwrap();
}

#[test]
fn temp_runs_in_worktree_reports_done_and_is_torn_down() {
    let p = project();
    let repo = git_repo();
    let mut r = Rig::open(&p);
    r.wait("lead", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "lead" && a.running)
    });
    write_request(
        &p.join(".agentmonitor").join("spawn-requests"),
        "worker-x",
        &repo,
        "build obj-777",
        true,
    );
    r.wait("temp running", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "worker-x" && a.running && a.record.is_temp)
    });
    let v = r.view();
    let t = v.agents.iter().find(|a| a.record.id == "worker-x").unwrap();
    assert_eq!(t.record.branch.as_deref(), Some("temp/worker-x"));
    assert_eq!(t.record.parent.as_deref(), Some("lead"));
    assert!(
        t.record
            .cwd
            .starts_with(p.join(".agentmonitor").join("worktrees")),
        "{:?}",
        t.record.cwd
    );
    assert!(
        t.record.cwd.join("a.txt").exists(),
        "worktree has the repo files"
    );
    assert_eq!(v.running_temps, 1);
    assert!(
        p.join(".agentmonitor/spawn-requests/.done/worker-x.json")
            .exists(),
        "request filed to .done"
    );
    // brief on start: the temp's terminal shows its objective
    r.wait("brief injected", |r| {
        r.terminal_text("worker-x").contains("obj-777")
    });

    // the temp does some work and reports done
    std::fs::write(t.record.cwd.join("result.txt"), "work").unwrap();
    r.send_file(
        "worker-x",
        "done.json",
        serde_json::json!({"to":"lead","act":"done","subject":"finished","body":"all good"}),
    );
    r.wait("temp gone", |r| {
        r.view().agents.iter().all(|a| a.record.id != "worker-x")
    });
    assert!(!r.agent_dir("worker-x").exists(), "agent folder removed");
    assert!(
        !p.join(".agentmonitor/worktrees/worker-x").exists(),
        "worktree removed"
    );
    // the report reached the lead and names the branch
    let inbox: Vec<_> = message::list_inbox(r.h.layout(), "lead")
        .unwrap()
        .into_iter()
        .chain(message::list_inbox_done(r.h.layout(), "lead").unwrap())
        .collect();
    let report = inbox
        .iter()
        .find(|m| m.subject == "finished")
        .expect("report delivered");
    assert!(report.body.contains("all good"));
    assert!(report.body.contains("temp/worker-x"), "{}", report.body);
    // the branch with the leftover commit exists in the repo
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["branch", "--list", "temp/worker-x"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("temp/worker-x"));
    // log kinds
    let kinds: Vec<_> = eventlog::read_all(r.h.layout())
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    for k in [
        eventlog::EventKind::TempStart,
        eventlog::EventKind::TempDone,
        eventlog::EventKind::Message,
        eventlog::EventKind::Spawn,
    ] {
        assert!(kinds.contains(&k), "missing {k:?}");
    }
}

#[test]
fn temps_switch_off_holds_requests_and_on_releases_them() {
    let p = project();
    let mut r = Rig::open(&p);
    r.h.send(EngineCommand::SetTemps {
        enabled: false,
        max: 3,
    });
    r.wait("switch off", |r| !r.view().settings.temps_enabled);
    let reqs = p.join(".agentmonitor").join("spawn-requests");
    write_request(&reqs, "held-one", &p, "obj", false);
    r.wait("held", |r| r.view().held.len() == 1);
    assert_eq!(r.view().held[0].reason, HeldReason::TempsOff);
    std::thread::sleep(Duration::from_millis(600));
    assert!(
        reqs.join("held-one.json").exists(),
        "request stays where it is"
    );
    assert!(r.view().agents.iter().all(|a| !a.record.is_temp));
    // persisted
    let s = am_core::FloorSettings::load(r.h.layout()).unwrap();
    assert!(!s.temps_enabled);
    r.h.send(EngineCommand::SetTemps {
        enabled: true,
        max: 3,
    });
    r.wait("released", |r| {
        r.view().agents.iter().any(|a| a.record.id == "held-one")
    });
    assert!(r.view().held.is_empty());
}

#[test]
fn cap_is_respected_and_stop_temp_frees_a_slot() {
    let p = project();
    let mut r = Rig::open(&p);
    r.h.send(EngineCommand::SetTemps {
        enabled: true,
        max: 1,
    });
    r.wait("cap 1", |r| r.view().settings.max_temps == 1);
    let reqs = p.join(".agentmonitor").join("spawn-requests");
    write_request(&reqs, "t-one", &p, "obj1", false);
    r.wait("first running", |r| {
        r.view().agents.iter().any(|a| a.record.id == "t-one")
    });
    write_request(&reqs, "t-two", &p, "obj2", false);
    r.wait("second held for cap", |r| {
        r.view()
            .held
            .iter()
            .any(|h| h.reason == HeldReason::CapReached)
    });
    assert!(r.view().agents.iter().all(|a| a.record.id != "t-two"));
    assert_eq!(r.view().running_temps, 1);
    r.h.send(EngineCommand::StopTemp("t-one".into()));
    r.wait("second starts after first stops", |r| {
        r.view().agents.iter().any(|a| a.record.id == "t-two")
            && r.view().agents.iter().all(|a| a.record.id != "t-one")
    });
    // the parent was told
    r.wait("lead informed", |r| {
        r.h.messages("lead")
            .iter()
            .any(|m| m.message.subject.contains("stopped"))
    });
}

#[test]
fn isolate_without_git_falls_back_and_bad_request_fails_with_reason() {
    let p = project();
    let mut r = Rig::open(&p);
    let reqs = p.join(".agentmonitor").join("spawn-requests");
    let plain = tmp("plain");
    write_request(&reqs, "nogit", &plain, "o", true);
    r.wait("temp without worktree", |r| {
        r.view().agents.iter().any(|a| a.record.id == "nogit")
    });
    let v = r.view();
    let t = v.agents.iter().find(|a| a.record.id == "nogit").unwrap();
    assert_eq!(t.record.branch, None);
    assert_eq!(t.record.cwd, plain);
    // missing objective
    std::fs::write(reqs.join("bad.json"), r#"{"cwd":"."}"#).unwrap();
    r.wait("failed", |_| {
        reqs.join(".failed").join("bad.json.reason.txt").exists()
    });
    assert!(
        std::fs::read_to_string(reqs.join(".failed").join("bad.json.reason.txt"))
            .unwrap()
            .contains("objective")
    );
}

#[test]
fn clear_restarts_a_generic_agent_and_boots_again() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann");
    r.wait("ann running", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.running)
    });
    let first = r.h.terminal("ann").unwrap();
    r.h.send(EngineCommand::ClearAgent("ann".into()));
    r.wait("new session", |r| {
        r.h.terminal("ann")
            .map(|t| !std::sync::Arc::ptr_eq(&t, &first))
            .unwrap_or(false)
    });
    assert!(eventlog::read_all(r.h.layout())
        .unwrap()
        .iter()
        .any(|e| e.kind == eventlog::EventKind::Clear));
}

#[test]
fn held_request_can_be_started_or_discarded_by_the_user() {
    let p = project();
    let mut r = Rig::open(&p);
    r.h.send(EngineCommand::SetTemps {
        enabled: false,
        max: 3,
    });
    r.wait("switch off", |r| !r.view().settings.temps_enabled);
    let reqs = p.join(".agentmonitor").join("spawn-requests");
    write_request(&reqs, "keep-me", &p, "o1", false);
    write_request(&reqs, "drop-me", &p, "o2", false);
    r.wait("two held", |r| r.view().held.len() == 2);
    let keep = r
        .view()
        .held
        .iter()
        .find(|h| h.objective == "o1")
        .unwrap()
        .key
        .clone();
    let drop = r
        .view()
        .held
        .iter()
        .find(|h| h.objective == "o2")
        .unwrap()
        .key
        .clone();
    r.h.send(EngineCommand::StartHeld(keep));
    r.h.send(EngineCommand::DiscardHeld(drop));
    r.wait("one started, none held", |r| {
        let v = r.view();
        v.held.is_empty()
            && v.agents.iter().any(|a| a.record.id == "keep-me")
            && v.agents.iter().all(|a| a.record.id != "drop-me")
    });
    assert!(reqs
        .join(".failed")
        .join("drop-me.json.reason.txt")
        .exists());
    assert!(reqs.join(".done").join("keep-me.json").exists());
    assert!(
        !r.view().settings.temps_enabled,
        "the switch itself is unchanged"
    );
}

#[test]
fn nonblocking_temp_teardown_does_not_stall_other_agents_and_completes_worktree() {
    let repo = tmp("repo-nonblock");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "base").unwrap();
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );

    let p = project();
    let mut r = Rig::open(&p);
    r.wait("lead", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "lead" && a.running)
    });

    // 1. StopTemp on a running PTY temp with a worktree must not stall the engine thread from
    //    processing a subsequent BoardCreate command.
    write_request(
        &p.join(".agentmonitor").join("spawn-requests"),
        "wt-stop",
        &repo,
        "stop obj",
        true,
    );
    r.wait("wt-stop running", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "wt-stop" && a.running)
    });
    r.events.clear();
    r.h.send(EngineCommand::StopTemp("wt-stop".into()));
    let cmd_sent = Instant::now();
    r.h.send(EngineCommand::BoardCreate {
        title: "responsive during stop".into(),
        status: am_core::board::Status::Todo,
        assignee: Some("lead".into()),
        priority: Some(1),
        deps: vec![],
        prd: None,
    });
    r.wait("board card created quickly while wt-stop tears down", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(
                e,
                EngineEvent::Board(b) if b.cards.iter().any(|c| c.title == "responsive during stop")
            )
        })
    });
    let round_trip = cmd_sent.elapsed();
    assert!(
        round_trip < Duration::from_millis(200),
        "StopTemp blocked engine thread: BoardCreate round-trip took {round_trip:?}"
    );
    r.wait("wt-stop torn down", |r| {
        r.view().agents.iter().all(|a| a.record.id != "wt-stop")
    });
    assert!(!r.agent_dir("wt-stop").exists());
    assert!(!p.join(".agentmonitor/worktrees/wt-stop").exists());
    r.wait("lead received stopped note", |r| {
        r.h.messages("lead").iter().any(|m| {
            m.message
                .subject
                .contains("wt-stop was stopped by the user")
        })
    });

    // 2. Temp act='done' with a worktree change completes cleanly and appends branch note.
    write_request(
        &p.join(".agentmonitor").join("spawn-requests"),
        "wt-done",
        &repo,
        "done obj",
        true,
    );
    r.wait("wt-done running", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "wt-done" && a.running)
    });
    let wt_cwd = r
        .view()
        .agents
        .iter()
        .find(|a| a.record.id == "wt-done")
        .unwrap()
        .record
        .cwd
        .clone();
    std::fs::write(wt_cwd.join("out.txt"), "finished").unwrap();
    r.send_file(
        "wt-done",
        "done.json",
        serde_json::json!({"to":"lead","act":"done","subject":"wt-done-report","body":"completed"}),
    );
    r.wait("wt-done torn down", |r| {
        r.view().agents.iter().all(|a| a.record.id != "wt-done")
    });
    assert!(!r.agent_dir("wt-done").exists());
    assert!(!p.join(".agentmonitor/worktrees/wt-done").exists());
    let inbox: Vec<_> = message::list_inbox(r.h.layout(), "lead")
        .unwrap()
        .into_iter()
        .chain(message::list_inbox_done(r.h.layout(), "lead").unwrap())
        .collect();
    let rep = inbox
        .iter()
        .find(|m| m.subject == "wt-done-report")
        .expect("done report delivered");
    assert!(rep.body.contains("completed"));
    assert!(rep.body.contains("temp/wt-done"), "{}", rep.body);
}
