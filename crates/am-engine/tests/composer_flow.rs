//! Milestone 6 (F16.1 to F16.7): the composer's Send and Steer, attachment copies, refusals, and
//! attachments and `delivery` in an agent's message. A plain shell stands in for the CLI.

mod common;
use am_core::attachment::{AttachmentKind, AttachmentRef};
use am_core::eventlog::{read_all, EventKind};
use am_core::queue::{Delivery, ItemState};
use am_engine::api::{ComposerEvent, EngineEvent};
use am_engine::EngineCommand;
use common::*;
use std::path::PathBuf;

fn file(name: &str, bytes: usize) -> PathBuf {
    let d = tmp("m6src");
    let p = d.join(name);
    std::fs::write(&p, vec![b'x'; bytes]).unwrap();
    p
}

fn send(r: &Rig, agent: &str, text: &str, atts: Vec<AttachmentRef>, delivery: Delivery) {
    r.h.send(EngineCommand::QueueAdd {
        top: false,
        agent: agent.into(),
        text: text.into(),
        attachments: atts,
        delivery,
        prd_id: None,
    });
}

fn composer_events(r: &mut Rig) -> Vec<ComposerEvent> {
    r.drain();
    r.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Composer(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn item_by_text(r: &mut Rig, agent: &str, text: &str) -> Option<am_core::queue::QueueItem> {
    r.queue(agent).and_then(|q| {
        q.items
            .iter()
            .find(|i| i.item.text.as_deref() == Some(text))
            .map(|i| i.item.clone())
    })
}

#[test]
fn send_copies_the_file_types_the_path_and_cancel_deletes_the_copy() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    let src = file("notes.txt", 30);
    send(
        &r,
        "ann",
        "echo M6_SEND_ONE",
        vec![AttachmentRef::new(src.to_string_lossy())],
        Delivery::Idle,
    );
    r.wait("typed with the attachment path", |r| {
        r.text("ann")
            .contains("Attachments (read them from these paths):")
            && r.text("ann").contains("notes.txt")
    });
    let it = item_by_text(&mut r, "ann", "echo M6_SEND_ONE").unwrap();
    assert_eq!(it.attachments.len(), 1);
    let a = &it.attachments[0];
    assert_eq!(a.kind, AttachmentKind::File);
    assert_eq!(a.size, Some(30));
    assert!(
        std::path::Path::new(&a.path).exists(),
        "the copy is in the floor"
    );
    assert!(a.path.contains("attachments"), "{}", a.path);
    assert!(src.exists(), "the original is untouched");
    assert_eq!(it.delivery, Delivery::Idle);
}

#[test]
fn a_queued_item_with_attachments_is_cancelled_and_its_copy_goes() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    r.h.send(EngineCommand::QueuePause("ann".into()));
    let src = file("a.bin", 10);
    send(
        &r,
        "ann",
        "hold me",
        vec![AttachmentRef::new(src.to_string_lossy())],
        Delivery::Idle,
    );
    r.wait("queued", |r| item_by_text(r, "ann", "hold me").is_some());
    let it = item_by_text(&mut r, "ann", "hold me").unwrap();
    let copy = PathBuf::from(&it.attachments[0].path);
    assert!(copy.exists());
    r.h.send(EngineCommand::QueueCancel {
        agent: "ann".into(),
        item: it.id.clone(),
    });
    r.wait("copy deleted", |_| !copy.exists());
    assert!(src.exists());
}

#[test]
fn a_refused_attachment_queues_nothing() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    let missing = tmp("m6none").join("nodir");
    send(
        &r,
        "ann",
        "never queued",
        vec![AttachmentRef::new(missing.to_string_lossy())],
        Delivery::Idle,
    );
    r.wait("refusal", |r| {
        composer_events(r).iter().any(
            |c| matches!(c, ComposerEvent::Refused { reason, .. } if reason.contains("not found")),
        )
    });
    assert!(item_by_text(&mut r, "ann", "never queued").is_none());
    // eleven attachments: over the count limit
    let many: Vec<AttachmentRef> = (0..11)
        .map(|i| AttachmentRef::new(file(&format!("f{i}.txt"), 1).to_string_lossy()))
        .collect();
    send(&r, "ann", "too many", many, Delivery::Idle);
    r.wait("count refusal", |r| {
        composer_events(r)
            .iter()
            .any(|c| matches!(c, ComposerEvent::Refused { reason, .. } if reason.contains("more than 10")))
    });
    assert!(item_by_text(&mut r, "ann", "too many").is_none());
    // empty text and no attachment
    send(&r, "ann", "  ", vec![], Delivery::Idle);
    r.wait("empty refusal", |r| {
        composer_events(r).iter().any(
            |c| matches!(c, ComposerEvent::Refused { reason, .. } if reason == "nothing to send"),
        )
    });
}

#[test]
fn a_folder_is_passed_as_a_path_and_not_copied() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    let dir = tmp("m6folder");
    send(
        &r,
        "ann",
        "echo M6_FOLDER",
        vec![AttachmentRef::new(dir.to_string_lossy())],
        Delivery::Idle,
    );
    r.wait("queued", |r| {
        item_by_text(r, "ann", "echo M6_FOLDER").is_some()
    });
    let it = item_by_text(&mut r, "ann", "echo M6_FOLDER").unwrap();
    assert_eq!(it.attachments[0].kind, AttachmentKind::Folder);
    assert_eq!(it.attachments[0].path, dir.to_string_lossy());
    assert_eq!(it.attachments[0].size, None);
}

#[test]
fn steer_is_refused_when_the_agent_is_not_started_or_the_queue_is_paused() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.settle("ann");
    r.h.send(EngineCommand::QueuePause("ann".into()));
    r.wait("paused", |r| r.queue("ann").is_some_and(|q| q.paused));
    send(&r, "ann", "echo NOPE", vec![], Delivery::Now);
    r.wait("steer refused", |r| {
        composer_events(r).iter().any(|c| {
            matches!(c, ComposerEvent::Refused { steer: true, reason, .. } if reason.contains("paused"))
        })
    });
    assert!(item_by_text(&mut r, "ann", "echo NOPE").is_none());
    let log = read_all(r.h.layout()).unwrap();
    assert!(log
        .iter()
        .any(|e| e.kind == EventKind::Steer && e.data["outcome"] == "refused"));
}

#[test]
fn an_agent_message_carries_attachments_and_a_bad_path_goes_to_failed() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    r.settle("ann");
    r.settle("bob");
    let src = file("report.pdf", 12);
    r.send_file(
        "ann",
        "m1.json",
        serde_json::json!({ "to": "bob", "act": "inform", "subject": "files",
            "attachments": [{ "path": src.to_string_lossy() }] }),
    );
    r.wait("bob gets it", |r| r.text("bob").contains("report.pdf"));
    let inbox = am_core::message::list_inbox(r.h.layout(), "bob")
        .unwrap()
        .into_iter()
        .chain(am_core::message::list_inbox_done(r.h.layout(), "bob").unwrap())
        .find(|m| m.subject == "files")
        .expect("message in bob's folder");
    assert_eq!(inbox.attachments.len(), 1);
    assert_eq!(inbox.attachments[0].size, Some(12));
    assert!(std::path::Path::new(&inbox.attachments[0].path).exists());
    assert!(inbox.attachments[0].path.contains("bob"));

    let gone = tmp("m6gone").join("x.txt");
    r.send_file(
        "ann",
        "m2.json",
        serde_json::json!({ "to": "bob", "act": "inform", "subject": "bad",
            "attachments": [{ "path": gone.to_string_lossy() }] }),
    );
    let failed = r.h.layout().agent("ann").outbox().join(".failed");
    r.wait("failed", |_| {
        std::fs::read_dir(&failed)
            .map(|d| {
                d.flatten()
                    .any(|e| e.file_name().to_string_lossy().starts_with("m2"))
            })
            .unwrap_or(false)
    });
}

#[test]
fn only_the_orchestrator_may_steer_through_a_message() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    r.settle("ann");
    r.settle("bob");
    r.send_file(
        "ann",
        "n1.json",
        serde_json::json!({ "to": "bob", "act": "request", "subject": "urgent", "delivery": "now" }),
    );
    r.wait("steer-denied logged", |r| {
        read_all(r.h.layout())
            .unwrap()
            .iter()
            .any(|e| e.kind == EventKind::SteerDenied)
    });
    // The message was still delivered, as a normal queued one.
    r.wait("delivered", |r| r.text("bob").contains("urgent"));
    let q = r.queue("bob").unwrap();
    assert!(q.items.iter().all(|i| i.item.delivery == Delivery::Idle));
    assert!(!q.items.is_empty());

    r.send_file(
        "lead",
        "n2.json",
        serde_json::json!({ "to": "bob", "act": "request", "subject": "from-lead", "delivery": "now" }),
    );
    r.wait("lead's message typed", |r| {
        r.text("bob").contains("from-lead")
    });
    let q = r.queue("bob").unwrap();
    assert!(
        q.items.iter().any(|i| i.item.delivery == Delivery::Now),
        "the orchestrator's message became a forced item"
    );
}

// ---- Fixes for review-m6.md M6-1..M6-3 --------------------------------------------------------

/// M6-1: engine start removes draft files older than a day and keeps newer ones.
#[test]
fn engine_start_purges_old_drafts_only() {
    let dir = am_engine::composer::drafts_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("m6fix-old.png");
    let fresh = dir.join("m6fix-fresh.png");
    std::fs::write(&old, b"x").unwrap();
    std::fs::write(&fresh, b"x").unwrap();
    let two_days = std::time::SystemTime::now() - std::time::Duration::from_secs(48 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(two_days)
        .unwrap();
    let p = project();
    let _r = Rig::open(&p);
    let t = std::time::Instant::now();
    while old.exists() && t.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(!old.exists(), "the old draft is removed at engine start");
    assert!(fresh.exists(), "a recent draft stays");
    let _ = std::fs::remove_file(&fresh);
}

/// M6-2: cancelling an agent's queued message deletes the copies kept under its message id.
#[test]
fn cancelling_an_agent_message_deletes_its_attachment_copies() {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.create("Bob", "fake");
    r.settle("ann");
    r.settle("bob");
    r.h.send(EngineCommand::QueuePause("bob".into()));
    r.wait("bob paused", |r| r.queue("bob").is_some_and(|q| q.paused));
    let src = file("keep.txt", 9);
    r.send_file(
        "ann",
        "c1.json",
        serde_json::json!({ "to": "bob", "act": "inform", "subject": "cancel-me",
            "attachments": [{ "path": src.to_string_lossy() }] }),
    );
    r.wait("a messages item is queued", |r| {
        r.queue("bob").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.kind == am_core::queue::QueueKind::Messages
                    && i.item.state == ItemState::Queued
            })
        })
    });
    let item = r
        .queue("bob")
        .unwrap()
        .items
        .iter()
        .find(|i| i.item.kind == am_core::queue::QueueKind::Messages)
        .unwrap()
        .item
        .clone();
    let mid = item.message_ids[0].clone();
    let folder = r.h.layout().agent("bob").attachments_of(&mid);
    assert!(folder.exists(), "the copy folder exists before cancel");
    r.h.send(EngineCommand::QueueCancel {
        agent: "bob".into(),
        item: item.id.clone(),
    });
    r.wait("copy folder removed", |_| !folder.exists());
}

fn seed_expired_forced(p: &std::path::Path, source: &str, kind: &str) {
    let agents = p.join(".agentmonitor/agents/ann");
    std::fs::create_dir_all(&agents).unwrap();
    let old = (chrono::Utc::now() - chrono::Duration::seconds(120))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    std::fs::write(
        agents.join("queue.json"),
        serde_json::json!({ "items": [ {
            "id": "q-old", "source": source, "kind": kind, "text": "too late", "state": "queued",
            "added_at": old, "delivery": "now" } ] })
        .to_string(),
    )
    .unwrap();
}

fn expire_with(source: &str, kind: &str) -> (Vec<ComposerEvent>, Vec<am_core::eventlog::LogEvent>) {
    let p = project();
    let mut r = Rig::open(&p);
    r.create("Ann", "fake");
    r.wait("agent exists", |r| {
        r.view().agents.iter().any(|a| a.record.id == "ann")
    });
    r.h.send(EngineCommand::Shutdown);
    drop(r);
    seed_expired_forced(&p, source, kind);
    let mut r = Rig::open(&p);
    r.wait("cancelled", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.id == "q-old" && i.item.state == ItemState::Cancelled)
        })
    });
    r.wait("steer logged", |r| {
        read_all(r.h.layout())
            .unwrap()
            .iter()
            .any(|e| e.kind == EventKind::Steer)
    });
    let ev = composer_events(&mut r);
    (ev, read_all(r.h.layout()).unwrap())
}

/// M6-3: an expired forced item from the app is logged with its own source and tells the user's
/// composer nothing.
#[test]
fn an_expired_app_steer_does_not_reach_the_users_composer() {
    let (ev, log) = expire_with("app", "prompt");
    assert!(
        !ev.iter()
            .any(|e| matches!(e, ComposerEvent::SteerFailed { .. })),
        "{ev:?}"
    );
    let s = log.iter().find(|e| e.kind == EventKind::Steer).unwrap();
    assert_eq!(s.data["source"], "app");
    assert!(log.iter().any(|e| e.kind == EventKind::QueueFail));
}

/// M6-3: the user's own expired Steer still returns its text to the composer.
#[test]
fn an_expired_user_steer_still_returns_its_text() {
    let (ev, log) = expire_with("user", "prompt");
    assert!(ev
        .iter()
        .any(|e| matches!(e, ComposerEvent::SteerFailed { text, .. } if text == "too late")));
    let s = log.iter().find(|e| e.kind == EventKind::Steer).unwrap();
    assert_eq!(s.data["source"], "user");
}
