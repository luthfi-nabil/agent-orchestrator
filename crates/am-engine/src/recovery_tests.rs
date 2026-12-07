//! Crash safety (milestone 9, H3a to H3g): the floor is opened again over the leftovers of a
//! killed run and each rule of plan-m9.md 2.3 is checked.
#![allow(clippy::all)]

use crate::floor::Floor;
use crate::{EngineConfig, EngineEvent, FloorEvent};
use am_core::eventlog::{self, EventKind};
use am_core::queue::{Delivery, ItemState, Queue, QueueItem, QueueSource};
use am_core::registry::NewAgent;
use am_core::FloorLayout;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

static N: AtomicU64 = AtomicU64::new(0);

fn tmp(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-rec-{}-{}-{label}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

struct Opened {
    f: Floor,
    seen: Arc<Mutex<Vec<String>>>,
}

fn project() -> PathBuf {
    let p = tmp("proj");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": "cmd.exe" }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    p
}

fn open(project: &Path) -> Opened {
    let cfg = EngineConfig {
        start_sessions: false,
        scan_every: 1,
        ..EngineConfig::default()
    };
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let s2 = seen.clone();
    let sink: crate::floor::EventSink = Arc::new(move |e: FloorEvent| match e.event {
        EngineEvent::Recovered(r) => s2
            .lock()
            .unwrap()
            .push(format!("recovered:{}", r.summary())),
        EngineEvent::Fault(f) => s2.lock().unwrap().push(format!("fault:{}", f.code)),
        _ => {}
    });
    let f = Floor::open(
        "f1".into(),
        project.to_path_buf(),
        cfg,
        sink,
        Arc::new(Mutex::new(HashMap::new())),
        Arc::default(),
        true,
    )
    .expect("open floor");
    Opened { f, seen }
}

fn add(o: &mut Opened, project: &Path, name: &str, temp: bool) -> String {
    let l = FloorLayout::new(project);
    let rec =
        o.f.registry
            .add(
                &l,
                NewAgent {
                    name: name.into(),
                    cwd: project.to_path_buf(),
                    provider: "fake".into(),
                    model: "m".into(),
                    role: "worker".into(),
                    goal: "work".into(),
                    is_temp: temp,
                    ..Default::default()
                },
            )
            .unwrap();
    rec.id
}

fn age(p: &Path, secs: u64) {
    let t = SystemTime::now() - Duration::from_secs(secs);
    let f = std::fs::OpenOptions::new().write(true).open(p);
    if let Ok(f) = f {
        f.set_modified(t).unwrap();
    } else {
        // a folder: set the time through a handle opened for reading
        std::fs::File::open(p).unwrap().set_modified(t).unwrap();
    }
}

/// H3a: killed between the inbox copy and the outbox move. The next start routes the same
/// outbox file again: the receiver still has one message.
#[test]
fn an_outbox_file_already_delivered_is_filed_without_a_second_delivery() {
    let p = project();
    let mut o = open(&p);
    let ann = add(&mut o, &p, "Ann", false);
    let l = FloorLayout::new(&p);
    let outbox = l.agent(&ann).outbox();
    std::fs::create_dir_all(&outbox).unwrap();
    let file = outbox.join("hello.json");
    std::fs::write(
        &file,
        r#"{"to":"lead","act":"inform","subject":"hi","body":"first"}"#,
    )
    .unwrap();
    // What the killed run did before it died: the inbox file with the derived id.
    let id = crate::router::derived_message_id(&ann, &file, "lead");
    let draft = am_core::MessageDraft {
        to: "lead".into(),
        act: am_core::Act::Inform,
        subject: "hi".into(),
        body: "first".into(),
        work: None,
        in_reply_to: None,
        attachments: vec![],
        delivery: Delivery::Idle,
    };
    let mut msg = am_core::message::stamp(&draft, &ann, "lead", 1);
    msg.id = id.clone();
    am_core::message::write_inbox(&l, &mut msg).unwrap();
    assert_eq!(msg.id, id);
    // The restart: the file is still in the outbox and is routed again.
    o.f.tick();
    o.f.tick();
    let inbox = am_core::message::list_inbox(&l, "lead").unwrap();
    assert_eq!(inbox.len(), 1, "one message, not two: {inbox:?}");
    assert!(!file.exists(), "the outbox file is filed");
    assert!(l
        .agent(&ann)
        .outbox_sent()
        .join(format!("{id}.json"))
        .is_file());
}

/// H3b: items that were being typed.
#[test]
fn an_item_being_typed_is_requeued_proven_is_delivered_and_a_steer_fails() {
    let p = project();
    let mut o = open(&p);
    let ann = add(&mut o, &p, "Ann", false);
    let l = FloorLayout::new(&p);
    let mut q = Queue::default();
    let a = q
        .add(QueueItem::prompt(QueueSource::User, "plain"))
        .unwrap();
    let b = q
        .add(QueueItem::prompt(QueueSource::User, "proven"))
        .unwrap();
    let mut steer = QueueItem::now_prompt(QueueSource::User, "steer");
    steer.delivery = Delivery::Now;
    let c = q.add_forced(steer, false);
    for it in &mut q.items {
        it.state = ItemState::Delivering;
        if it.id == b {
            it.proof = Some("hook".into());
        }
    }
    q.save(&l, &ann).unwrap();
    let back = Queue::load(&l, &ann).unwrap();
    let st = |id: &str| back.get(id).unwrap().state;
    assert_eq!(st(&a), ItemState::Queued);
    assert_eq!(st(&b), ItemState::Delivered);
    assert_eq!(st(&c), ItemState::Failed);
    assert_eq!(back.get(&c).unwrap().error.as_deref(), Some("app closed"));
}

/// H3b, the real case (M9-1): the queue file holds `delivering` with no `proof` (the engine
/// sets proof and `delivered` in one step, so it never saves the two apart); only the submit
/// hook line in telemetry shows the prompt went in. It is not typed again.
#[test]
fn a_delivering_item_with_a_submit_hook_line_after_the_save_is_delivered_not_typed_twice() {
    let p = project();
    let mut o = open(&p);
    let ann = add(&mut o, &p, "Ann", false);
    let bob = add(&mut o, &p, "Bob", false);
    let l = FloorLayout::new(&p);
    let make = |text: &str| {
        let mut q = Queue::default();
        let id = q.add(QueueItem::prompt(QueueSource::User, text)).unwrap();
        for it in &mut q.items {
            it.state = ItemState::Delivering;
        }
        (q, id)
    };
    let (qa, a) = make("typed and submitted");
    let (qb, b) = make("typed, app killed before the submit");
    qa.save(&l, &ann).unwrap();
    qb.save(&l, &bob).unwrap();
    let line = |t: chrono::DateTime<chrono::Utc>, ev: &str| {
        format!(
            "{}\n",
            serde_json::json!({
                "ev": ev, "t": t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                "payload": {"prompt": "x"}
            })
        )
    };
    let now = chrono::Utc::now();
    let tele = |agent: &str| {
        let f = l.agent(agent).telemetry_events();
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        f
    };
    // Ann: an old submit (before the save) and a new one (after it)
    std::fs::write(
        tele(&ann),
        line(now - chrono::Duration::seconds(60), "UserPromptSubmit")
            + &line(now + chrono::Duration::seconds(2), "UserPromptSubmit"),
    )
    .unwrap();
    // Bob: only an old submit and a later hook of another kind
    std::fs::write(
        tele(&bob),
        line(now - chrono::Duration::seconds(60), "UserPromptSubmit")
            + &line(now + chrono::Duration::seconds(2), "Stop"),
    )
    .unwrap();
    let r = crate::recovery::prove_interrupted(&l, &o.f.registry);
    assert_eq!(r.steps.len(), 1, "{r:?}");
    let qa = Queue::load(&l, &ann).unwrap();
    assert_eq!(qa.get(&a).unwrap().state, ItemState::Delivered);
    assert_eq!(qa.get(&a).unwrap().proof.as_deref(), Some("hook"));
    let qb = Queue::load(&l, &bob).unwrap();
    assert_eq!(qb.get(&b).unwrap().state, ItemState::Queued);
}

/// H3b: a brief whose one-time code is in the ack file is delivered.
#[test]
fn a_delivering_brief_whose_code_is_in_the_ack_file_is_delivered() {
    let p = project();
    let mut o = open(&p);
    let ann = add(&mut o, &p, "Ann", false);
    let l = FloorLayout::new(&p);
    let mut q = Queue::default();
    let mut item = QueueItem::prompt(QueueSource::User, "brief");
    item.code = Some("CODE-42".into());
    let id = q.add(item).unwrap();
    q.items[0].state = ItemState::Delivering;
    q.save(&l, &ann).unwrap();
    std::fs::write(l.agent(&ann).ack(), "I got it CODE-42\n").unwrap();
    crate::recovery::prove_interrupted(&l, &o.f.registry);
    let back = Queue::load(&l, &ann).unwrap();
    assert_eq!(back.get(&id).unwrap().state, ItemState::Delivered);
    assert_eq!(back.get(&id).unwrap().proof.as_deref(), Some("ack"));
}

/// H3c: a temp torn down halfway.
#[test]
fn a_temp_with_no_folder_or_no_entry_is_cleaned_and_nothing_else_is_touched() {
    let p = project();
    let l = FloorLayout::new(&p);
    let mut o = open(&p);
    let gone = add(&mut o, &p, "Gone Temp", true);
    let keeper = add(&mut o, &p, "Keeper", false);
    drop(o);
    // entry without a folder
    std::fs::remove_dir_all(l.agent(&gone).dir()).unwrap();
    // folder without an entry, known from the log
    let ghost = l.agent("ghost-temp");
    std::fs::create_dir_all(ghost.dir()).unwrap();
    let ev = eventlog::LogEvent::new(
        EventKind::TempStart,
        Some("ghost-temp"),
        serde_json::json!({}),
    );
    eventlog::append(&l, &ev).unwrap();
    // a folder that is not a temp of ours stays
    let stranger = l.agent("stranger");
    std::fs::create_dir_all(stranger.dir()).unwrap();
    let o = open(&p);
    assert!(o.f.registry.get(&gone).is_none(), "entry removed");
    assert!(!ghost.dir().exists(), "known temp folder removed");
    assert!(stranger.dir().exists(), "unknown folder kept");
    assert!(o.f.registry.get(&keeper).is_some());
    assert!(o
        .seen
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.starts_with("recovered:Recovered after the last close")));
}

/// H3e: leftovers older than ten minutes go; younger ones and the user's files stay.
#[test]
fn old_leftovers_are_swept_and_young_ones_and_user_files_stay() {
    let p = project();
    let l = FloorLayout::new(&p);
    drop(open(&p));
    let dir = l.floor();
    let old = dir.join("registry.json.am-tmp-1-abc");
    let young = dir.join("settings.json.am-tmp-2-def");
    let user = dir.join("my-notes.txt");
    for f in [&old, &young, &user] {
        std::fs::write(f, "x").unwrap();
    }
    age(&old, 3600);
    age(&user, 3600);
    let _o = open(&p);
    assert!(!old.exists());
    assert!(young.exists());
    assert!(user.exists());
}

/// H3f: a file that does not parse is kept as `.corrupt-<time>` and the floor opens with a default.
#[test]
fn a_corrupt_queue_file_is_kept_and_the_floor_opens() {
    let p = project();
    let l = FloorLayout::new(&p);
    let mut o = open(&p);
    let ann = add(&mut o, &p, "Ann", false);
    drop(o);
    std::fs::write(l.agent(&ann).queue(), "{ not json").unwrap();
    std::fs::write(l.usage(), "[[[").unwrap();
    let o = open(&p);
    let kept: Vec<_> = std::fs::read_dir(l.agent(&ann).dir())
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("queue.json.corrupt-")
        })
        .collect();
    assert_eq!(kept.len(), 1);
    // the floor went on with a default queue: whatever is there now parses
    assert!(Queue::load(&l, &ann).is_ok());
    assert!(o
        .seen
        .lock()
        .unwrap()
        .iter()
        .any(|s| s == "fault:floor.file_corrupt"));
    // H3g: one recovery line per step
    let n = eventlog::read_all(&l)
        .unwrap()
        .iter()
        .filter(|e| e.kind == EventKind::Recovery)
        .count();
    assert!(n >= 2, "{n}");
}
