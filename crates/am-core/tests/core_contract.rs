//! M1-T01: black-box tests of the am-core public API against Features 1 (F1.1, F1.4) and 3 (F3.2).

use am_core::fsutil::{atomic_write, atomic_write_json, read_json};
use am_core::message::{self, Act, MessageDraft};
use am_core::registry::{AgentPatch, NewAgent, PermissionMode, Registry};
use am_core::{Error, FloorLayout};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

static N: AtomicU64 = AtomicU64::new(0);

fn tmp() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "am-core-contract-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn new_agent(cwd: &std::path::Path, name: &str) -> NewAgent {
    NewAgent {
        name: name.into(),
        cwd: cwd.to_path_buf(),
        provider: "claude".into(),
        model: "sonnet".into(),
        role: "Backend".into(),
        goal: "Build the core".into(),
        ..Default::default()
    }
}

// ---- F1.1 / F1.4: registry ----------------------------------------------------------------

#[test]
fn every_f1_1_field_round_trips_through_registry_json() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let mut r = Registry::default();
    let mut n = new_agent(&proj, "Full Agent");
    n.permission_mode = PermissionMode::AcceptEdits;
    n.command = Some("my-cli --flag".into());
    r.add(&l, n).unwrap();
    let back = Registry::load(&l).unwrap();
    let a = back.get("full-agent").unwrap();
    assert_eq!(a.name, "Full Agent");
    assert_eq!(a.cwd, proj);
    assert_eq!(a.provider, "claude");
    assert_eq!(a.model, "sonnet");
    assert_eq!(a.role, "Backend");
    assert_eq!(a.goal, "Build the core");
    assert_eq!(a.permission_mode, PermissionMode::AcceptEdits);
    assert_eq!(a.command.as_deref(), Some("my-cli --flag"));
    assert!(!a.archived && !a.is_temp);
    assert!(chrono::DateTime::parse_from_rfc3339(&a.created_at).is_ok());
}

#[test]
fn registry_file_uses_camel_case_keys() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let mut r = Registry::default();
    r.add(&l, new_agent(&proj, "Ann")).unwrap();
    let raw = fs::read_to_string(l.registry()).unwrap();
    assert!(raw.contains("\"isTemp\""), "{raw}");
    assert!(raw.contains("\"permissionMode\""), "{raw}");
    assert!(raw.contains("\"createdAt\""), "{raw}");
}

#[test]
fn missing_registry_is_empty_but_corrupt_registry_is_an_error() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    assert!(Registry::load(&l).unwrap().agents.is_empty());
    fs::create_dir_all(l.floor()).unwrap();
    fs::write(l.registry(), "{ not json").unwrap();
    // Silently returning an empty list would make the next save wipe every agent.
    assert!(Registry::load(&l).is_err());
}

#[test]
fn archive_state_and_order_survive_reload() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let mut r = Registry::default();
    for n in ["Ann", "Bob", "Cy"] {
        r.add(&l, new_agent(&proj, n)).unwrap();
    }
    r.archive(&l, "bob").unwrap();
    let back = Registry::load(&l).unwrap();
    let ids: Vec<_> = back.agents.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["ann", "bob", "cy"]);
    assert!(back.get("bob").unwrap().archived);
    assert!(!back.get("ann").unwrap().archived);
    // archiving keeps the folder and its files
    assert!(l.agent("bob").memory().exists());
    r.restore(&l, "bob").unwrap();
    assert!(!Registry::load(&l).unwrap().get("bob").unwrap().archived);
}

#[test]
fn edit_validates_and_rewrites_identity() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let mut r = Registry::default();
    r.add(&l, new_agent(&proj, "Ann")).unwrap();
    let bad = |p: AgentPatch| r.clone().update(&l, "ann", p);
    assert!(bad(AgentPatch {
        name: Some("  ".into()),
        ..Default::default()
    })
    .is_err());
    assert!(bad(AgentPatch {
        cwd: Some(proj.join("does-not-exist")),
        ..Default::default()
    })
    .is_err());
    assert!(bad(AgentPatch {
        provider: Some("".into()),
        ..Default::default()
    })
    .is_err());
    assert!(matches!(
        r.update(&l, "ghost", AgentPatch::default()),
        Err(Error::NotFound(_))
    ));
    r.update(
        &l,
        "ann",
        AgentPatch {
            role: Some("Reviewer".into()),
            model: Some("opus".into()),
            permission_mode: Some(PermissionMode::AcceptEdits),
            ..Default::default()
        },
    )
    .unwrap();
    let id = fs::read_to_string(l.agent("ann").identity()).unwrap();
    assert!(id.contains("Reviewer") && id.contains("opus"), "{id}");
    let back = Registry::load(&l).unwrap();
    assert_eq!(
        back.get("ann").unwrap().permission_mode,
        PermissionMode::AcceptEdits
    );
    // a failed edit left the saved record untouched
    assert_eq!(back.get("ann").unwrap().name, "Ann");
}

#[test]
fn remove_drops_record_and_active_temps_ignore_archived() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let mut r = Registry::default();
    let mut t1 = new_agent(&proj, "T1");
    t1.is_temp = true;
    let mut t2 = new_agent(&proj, "T2");
    t2.is_temp = true;
    r.add(&l, t1).unwrap();
    r.add(&l, t2).unwrap();
    r.add(&l, new_agent(&proj, "Ann")).unwrap();
    assert_eq!(r.active_temps().count(), 2);
    r.archive(&l, "t2").unwrap();
    assert_eq!(r.active_temps().count(), 1);
    r.remove(&l, "t1").unwrap();
    assert!(Registry::load(&l).unwrap().get("t1").is_none());
    assert!(r.remove(&l, "t1").is_err());
}

#[test]
fn new_agent_folder_has_all_seed_files_and_message_dirs() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let mut r = Registry::default();
    r.add(&l, new_agent(&proj, "Ann")).unwrap();
    let a = l.agent("ann");
    for d in [
        a.inbox(),
        a.inbox_done(),
        a.outbox(),
        a.outbox_sent(),
        a.outbox_failed(),
    ] {
        assert!(d.is_dir(), "{d:?}");
    }
    let mem = fs::read_to_string(a.memory()).unwrap();
    assert!(mem.contains("## Rules (never moved)"));
    let hand = fs::read_to_string(a.handoff()).unwrap();
    assert!(hand.contains("newest 12"));
    let id = fs::read_to_string(a.identity()).unwrap();
    assert!(id.contains("Ann") && id.contains("Backend") && id.contains("Build the core"));
}

#[test]
fn registry_with_unknown_future_fields_still_loads() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    fs::create_dir_all(l.floor()).unwrap();
    fs::write(
        l.registry(),
        r#"{"agents":[{"id":"a","name":"A","cwd":"C:/x","provider":"p","model":"m","role":"r","goal":"g","createdAt":"2026-01-01T00:00:00Z","somethingNew":1}]}"#,
    )
    .unwrap();
    let r = Registry::load(&l).unwrap();
    assert_eq!(r.agents.len(), 1);
    assert!(!r.agents[0].archived);
    assert_eq!(r.agents[0].permission_mode, PermissionMode::Ask);
}

// ---- atomic write ---------------------------------------------------------------------------

#[test]
fn readers_never_see_a_half_written_file() {
    let dir = tmp();
    let path = Arc::new(dir.join("shared.json"));
    atomic_write_json(
        &path,
        &serde_json::json!({"n": 0, "pad": "x".repeat(50_000)}),
    )
    .unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let w = {
        let (p, s) = (path.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut i = 1;
            while !s.load(Ordering::Relaxed) {
                atomic_write_json(&p, &serde_json::json!({"n": i, "pad": "y".repeat(50_000)}))
                    .unwrap();
                i += 1;
            }
            i
        })
    };
    let t = std::time::Instant::now();
    let mut reads = 0;
    while t.elapsed() < Duration::from_millis(800) {
        // read_json fails on truncated JSON, so a partial file would be caught here
        if let Ok(s) = fs::read_to_string(&*path) {
            let v: serde_json::Value =
                serde_json::from_str(&s).unwrap_or_else(|e| panic!("saw a half-written file: {e}"));
            assert!(v["pad"].as_str().unwrap().len() == 50_000);
            reads += 1;
        }
    }
    stop.store(true, Ordering::Relaxed);
    let writes = w.join().unwrap();
    assert!(reads > 0 && writes > 1);
    // no stray temp files
    let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn atomic_write_creates_missing_parents_and_handles_empty_and_unicode() {
    let dir = tmp();
    let p = dir.join("a").join("b").join("c.txt");
    atomic_write(&p, "héllo → 世界".as_bytes()).unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), "héllo → 世界");
    atomic_write(&p, b"").unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), "");
    let v: Result<serde_json::Value, _> = read_json(&p);
    assert!(v.is_err());
}

// ---- F3.2: message fields -------------------------------------------------------------------

#[test]
fn all_eight_acts_parse_and_only_note_does_not_wake() {
    for (s, wakes) in [
        ("request", true),
        ("inform", true),
        ("note", false),
        ("propose", true),
        ("query", true),
        ("agree", true),
        ("refuse", true),
        ("done", true),
    ] {
        let d = MessageDraft::parse(&format!(r#"{{"to":"a","act":"{s}","subject":"s"}}"#)).unwrap();
        assert_eq!(d.act.as_str(), s);
        assert_eq!(d.act.wakes(), wakes, "{s}");
    }
}

#[test]
fn act_is_case_sensitive_lowercase() {
    assert!(MessageDraft::parse(r#"{"to":"a","act":"Request","subject":"s"}"#).is_err());
    assert!(MessageDraft::parse(r#"{"to":"a","subject":"s"}"#).is_err());
}

#[test]
fn draft_fields_work_and_reply_to_survive_stamping_and_json() {
    let d = MessageDraft::parse(
        r#"{"to":"ann","act":"query","subject":"Q?","body":"line1\nline2 ✓","work":"AMN-7","in_reply_to":"2026-01-01T00-00-00-000Z-abcdef"}"#,
    )
    .unwrap();
    let m = message::stamp(&d, "bob", "ann", 3);
    let json = serde_json::to_value(&m).unwrap();
    for k in [
        "id",
        "from",
        "time",
        "to",
        "act",
        "subject",
        "body",
        "work",
        "in_reply_to",
    ] {
        assert!(json.get(k).is_some(), "missing {k}: {json}");
    }
    assert_eq!(json["from"], "bob");
    assert_eq!(json["work"], "AMN-7");
    assert_eq!(json["in_reply_to"], "2026-01-01T00-00-00-000Z-abcdef");
    assert_eq!(json["body"], "line1\nline2 ✓");
    let back: message::Message = serde_json::from_value(json).unwrap();
    assert_eq!(back, m);
}

#[test]
fn optional_fields_are_omitted_when_absent() {
    let d = MessageDraft::parse(r#"{"to":"a","act":"note","subject":"s"}"#).unwrap();
    let json = serde_json::to_value(message::stamp(&d, "x", "a", 1)).unwrap();
    assert!(json.get("work").is_none());
    assert!(json.get("in_reply_to").is_none());
}

#[test]
fn app_stamped_fields_in_the_draft_cannot_spoof_the_sender() {
    // An agent that writes its own `from`/`id`/`time` must not control them.
    let d = MessageDraft::parse(
        r#"{"to":"a","act":"inform","subject":"s","from":"lead","id":"fake","time":"1999-01-01T00:00:00Z"}"#,
    )
    .unwrap();
    let m = message::stamp(&d, "bob", "a", 1);
    assert_eq!(m.from, "bob");
    assert_ne!(m.id, "fake");
    assert_ne!(m.time, "1999-01-01T00:00:00Z");
}

#[test]
fn whitespace_only_subject_and_to_are_refused_but_empty_body_is_fine() {
    assert!(MessageDraft::parse(r#"{"to":"a","act":"note","subject":"   "}"#).is_err());
    assert!(MessageDraft::parse(r#"{"to":"\t","act":"note","subject":"s"}"#).is_err());
    assert!(MessageDraft::parse(r#"{"to":"a","act":"note","subject":"s","body":""}"#).is_ok());
}

#[test]
fn ids_are_unique_under_burst_and_sort_by_time() {
    let d = MessageDraft::parse(r#"{"to":"a","act":"note","subject":"s"}"#).unwrap();
    let mut ids: Vec<String> = (0..40).map(|_| message::new_id()).collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n, "ids must be unique");
    let a = message::stamp(&d, "x", "a", 1);
    std::thread::sleep(Duration::from_millis(5));
    let b = message::stamp(&d, "x", "a", 1);
    assert!(a.id < b.id, "later id sorts after earlier id");
}

#[test]
fn inbox_listing_is_oldest_first_and_skips_junk() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let d = MessageDraft::parse(r#"{"to":"ann","act":"inform","subject":"s"}"#).unwrap();
    let mut a = message::stamp(&d, "bob", "ann", 1);
    a.id = "2026-01-01T00-00-00-000Z-aaaaaa".into();
    let mut b = message::stamp(&d, "bob", "ann", 1);
    b.id = "2026-01-01T00-00-01-000Z-bbbbbb".into();
    message::write_inbox(&l, &mut b).unwrap();
    message::write_inbox(&l, &mut a).unwrap();
    let inbox = l.agent("ann").inbox();
    fs::write(inbox.join("junk.json"), "garbage").unwrap();
    fs::write(inbox.join("readme.txt"), "x").unwrap();
    let got = message::list_inbox(&l, "ann").unwrap();
    assert_eq!(
        got.iter().map(|m| &m.id).collect::<Vec<_>>(),
        [&a.id, &b.id]
    );
    // an agent with no folder has an empty inbox, not an error
    assert!(message::list_inbox(&l, "nobody").unwrap().is_empty());
}

#[test]
fn outbox_scan_ignores_dot_files_folders_and_other_extensions() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let ob = l.agent("bob").outbox();
    fs::create_dir_all(ob.join(".sent")).unwrap();
    fs::write(ob.join("b.json"), "{}").unwrap();
    fs::write(ob.join("a.json"), "{}").unwrap();
    fs::write(ob.join(".hidden.json"), "{}").unwrap();
    fs::write(ob.join("note.md"), "x").unwrap();
    fs::write(ob.join(".sent").join("old.json"), "{}").unwrap();
    let names: Vec<_> = message::pending_outbox(&l, "bob")
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["a.json", "b.json"]);
}

#[test]
fn failed_move_overwrites_an_older_file_of_the_same_name() {
    let proj = tmp();
    let l = FloorLayout::new(&proj);
    let ob = l.agent("bob").outbox();
    fs::create_dir_all(&ob).unwrap();
    let f = ob.join("x.json");
    fs::write(&f, "first").unwrap();
    message::mark_failed(&l, "bob", &f, "reason one").unwrap();
    fs::write(&f, "second").unwrap();
    message::mark_failed(&l, "bob", &f, "reason two").unwrap();
    let failed = l.agent("bob").outbox_failed();
    assert_eq!(fs::read_to_string(failed.join("x.json")).unwrap(), "second");
    assert_eq!(
        fs::read_to_string(failed.join("x.json.reason.txt")).unwrap(),
        "reason two"
    );
}

#[test]
fn wake_text_prints_optional_fields_only_when_present() {
    let d = MessageDraft::parse(r#"{"to":"a","act":"request","subject":"S","body":"B"}"#).unwrap();
    let plain = message::render_for_wake(&[message::stamp(&d, "bob", "a", 1)]);
    assert!(!plain.contains("work:") && !plain.contains("in_reply_to:"));
    assert!(plain.contains("type: request") && plain.contains("subject: S"));
    let d2 = MessageDraft::parse(
        r#"{"to":"a","act":"done","subject":"S","work":"AMN-2","in_reply_to":"abc"}"#,
    )
    .unwrap();
    let rich = message::render_for_wake(&[message::stamp(&d2, "bob", "a", 1)]);
    assert!(rich.contains("work: AMN-2") && rich.contains("in_reply_to: abc"));
}

#[test]
fn act_enum_matches_plan_list() {
    let _ = [
        Act::Request,
        Act::Inform,
        Act::Note,
        Act::Propose,
        Act::Query,
        Act::Agree,
        Act::Refuse,
        Act::Done,
    ];
}
