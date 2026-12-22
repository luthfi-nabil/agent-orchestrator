//! M25-B05 integration tests for PRDs, PRD Development Mode prompt injection,
//! Board/Plan card linkage, and PROTOCOL.md documentation.

mod common;
use common::{cfg, fault_with, project, tmp, Rig};

use am_core::attachment::AttachmentRef;
use am_core::board::{Board, CardPatch, Status};
use am_core::eventlog::{read_all, EventKind};
use am_core::prd::{ComposerPrdMode, PrdIndex, PrdStatus, SectionBody, MAX_PRD_BYTES};
use am_core::prompt_history::PromptHistory;
use am_core::queue::{Delivery, ItemState, QueueKind};
use am_core::registry::AgentState;
use am_core::FloorLayout;
use am_engine::provider::{LaunchCtx, LaunchSpec, Provider, ProviderError, Telemetry};
use am_engine::provider_screen::ScreenState;
use am_engine::{
    BoardView, ChatEvent, ComposerEvent, EngineCommand, EngineConfig, EngineEvent, PrdEvent,
    PrdOpenResult, PrdSaveRequest,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn fast_prd_cfg() -> EngineConfig {
    let mut c = cfg();
    c.prd_scan_every = Duration::from_millis(80);
    c
}

fn wait_prd_event<T>(
    rig: &mut Rig,
    cursor: &mut usize,
    what: &str,
    mut pick: impl FnMut(&PrdEvent) -> Option<T>,
) -> T {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        rig.drain();
        while *cursor < rig.events.len() {
            let ev = &rig.events[*cursor];
            *cursor += 1;
            if let EngineEvent::Prd(p) = ev {
                if let Some(val) = pick(p) {
                    return val;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for PRD event: {what}");
}

fn board_of(rig: &mut Rig) -> Option<BoardView> {
    rig.drain();
    rig.events.iter().rev().find_map(|e| match e {
        EngineEvent::Board(b) => Some((**b).clone()),
        _ => None,
    })
}

fn composer_events(rig: &mut Rig) -> Vec<ComposerEvent> {
    rig.drain();
    rig.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Composer(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn chat_events(rig: &mut Rig) -> Vec<ChatEvent> {
    rig.drain();
    rig.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Chat(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn prd_crud_template_blank_monotonic_ids_and_byte_exact_partial_edit() {
    let p = project();
    let mut c = fast_prd_cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    // Initially empty PRD list.
    assert!(rig.view().prds.items.is_empty());

    // Create PRD-1 from template.
    rig.h.send(EngineCommand::PrdCreate {
        title: "User Auth & SSO".into(),
        owner: "Alice".into(),
        target_milestone: "M26".into(),
        from_template: true,
    });
    let loaded1 = wait_prd_event(&mut rig, &mut cursor, "PRD-1 opened", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) if l.meta.id == "PRD-1" => Some((**l).clone()),
        _ => None,
    });
    assert_eq!(loaded1.meta.status, PrdStatus::Draft);
    assert_eq!(loaded1.meta.file, "PRD-1.md");
    assert!(loaded1.raw_text.contains("## Executive Summary / Overview"));
    assert!(loaded1.raw_text.contains("### In Scope (MVP)"));
    assert!(loaded1
        .raw_text
        .contains("### Out of Scope / Future Phases"));
    assert!(loaded1.raw_text.contains("## Open Questions"));
    rig.wait("PRD-1 in view", |r| r.view().prds.items.len() == 1);

    // Edit only section 2 (without metadata change) -> untouched sections stay byte-exact on disk.
    let raw_s1_before = loaded1.doc.sections[1].raw.clone();
    let mut doc1 = loaded1.doc.clone();
    doc1.sections[2].body = SectionBody::Description {
        text: "Custom edited background context.".into(),
        kept_verbatim: false,
    };
    doc1.sections[2].dirty = true;
    rig.h.send(EngineCommand::PrdSave(Box::new(PrdSaveRequest {
        id: "PRD-1".into(),
        title: loaded1.meta.title.clone(),
        status: loaded1.meta.status,
        owner: loaded1.meta.owner.clone(),
        target_milestone: loaded1.meta.target_milestone.clone(),
        doc: doc1,
        expect_hash: Some(loaded1.hash.clone()),
        metadata_changed: false,
    })));
    let saved1 = wait_prd_event(&mut rig, &mut cursor, "PRD-1 saved", |ev| match ev {
        PrdEvent::Saved(s) if s.meta.id == "PRD-1" => Some(s.clone()),
        _ => None,
    });
    let disk1 = std::fs::read_to_string(&saved1.path).unwrap();
    assert!(disk1.contains("Custom edited background context."));
    assert!(disk1.contains(&raw_s1_before));

    // Create PRD-2 blank.
    rig.h.send(EngineCommand::PrdCreate {
        title: "Billing".into(),
        owner: "Bob".into(),
        target_milestone: "M27".into(),
        from_template: false,
    });
    let loaded2 = wait_prd_event(&mut rig, &mut cursor, "PRD-2 opened", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) if l.meta.id == "PRD-2" => Some((**l).clone()),
        _ => None,
    });
    assert_eq!(loaded2.doc.sections.len(), 1);
    rig.wait("PRD-2 in view", |r| r.view().prds.items.len() == 2);

    // Delete PRD-2 and create another PRD -> monotonic PRD-3 (never reuses PRD-2).
    rig.h.send(EngineCommand::PrdDelete { id: "PRD-2".into() });
    wait_prd_event(&mut rig, &mut cursor, "PRD-2 deleted", |ev| match ev {
        PrdEvent::Deleted { id, .. } if id == "PRD-2" => Some(()),
        _ => None,
    });
    assert!(!FloorLayout::new(&p).prd_file("PRD-2").exists());

    rig.h.send(EngineCommand::PrdCreate {
        title: "Search".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    let loaded3 = wait_prd_event(&mut rig, &mut cursor, "PRD-3 opened", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) if l.meta.id == "PRD-3" => Some((**l).clone()),
        _ => None,
    });
    assert_eq!(loaded3.meta.id, "PRD-3");

    // Rename & status transitions keep PRD-1.md filename stable.
    rig.h.send(EngineCommand::PrdUpdateMeta {
        id: "PRD-1".into(),
        title: Some("Auth & Passkeys".into()),
        status: Some(PrdStatus::Active),
        owner: Some("Carol".into()),
        target_milestone: Some("M28".into()),
    });
    rig.wait("PRD-1 updated in FloorView", |r| {
        r.view().prds.items.iter().any(|x| {
            x.id == "PRD-1" && x.title == "Auth & Passkeys" && x.status == PrdStatus::Active
        })
    });
    let path1 = FloorLayout::new(&p).prd_file("PRD-1");
    assert!(path1.is_file());
    let disk_after_meta = std::fs::read_to_string(&path1).unwrap();
    assert!(disk_after_meta.contains("# PRD-1: Auth & Passkeys"));
    assert!(disk_after_meta.contains("- **Status:** Active"));

    rig.h.shutdown();
    let _ = std::fs::remove_dir_all(&p);
}

#[test]
fn prd_conflict_size_cap_utf8_and_delete_unlinks_cards_and_resets_prefs() {
    let p = project();
    let mut c = fast_prd_cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    rig.h.send(EngineCommand::PrdCreate {
        title: "Conflict Spec".into(),
        owner: "Dev".into(),
        target_milestone: "M26".into(),
        from_template: false,
    });
    let loaded1 = wait_prd_event(&mut rig, &mut cursor, "PRD-1 opened", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) => Some((**l).clone()),
        _ => None,
    });

    // External disk edit -> PrdSave with stale hash refuses and writes zero bytes.
    let external_text = "# PRD-1: External Edit\n\nEXTERNAL_KEEP\n";
    std::fs::write(&loaded1.path, external_text).unwrap();
    let mut doc_edit = loaded1.doc.clone();
    doc_edit.sections[0].title = "PRD-1: Stale UI Edit".into();
    doc_edit.sections[0].dirty = true;
    rig.h.send(EngineCommand::PrdSave(Box::new(PrdSaveRequest {
        id: "PRD-1".into(),
        title: "Stale UI Edit".into(),
        status: PrdStatus::Draft,
        owner: "Dev".into(),
        target_milestone: "M26".into(),
        doc: doc_edit,
        expect_hash: Some(loaded1.hash.clone()),
        metadata_changed: false,
    })));
    let conflict = wait_prd_event(&mut rig, &mut cursor, "save conflict", |ev| match ev {
        PrdEvent::SaveConflict(cf) => Some(cf.clone()),
        _ => None,
    });
    assert_eq!(conflict.id, "PRD-1");
    assert_eq!(conflict.disk_text.as_deref(), Some(external_text));
    assert_eq!(
        std::fs::read_to_string(&loaded1.path).unwrap(),
        external_text
    );

    // >1 MiB refusal.
    rig.h.send(EngineCommand::PrdCreate {
        title: "Huge Spec".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    let loaded2 = wait_prd_event(&mut rig, &mut cursor, "PRD-2 opened", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) if l.meta.id == "PRD-2" => Some((**l).clone()),
        _ => None,
    });
    std::fs::write(&loaded2.path, vec![b'a'; MAX_PRD_BYTES as usize + 10]).unwrap();
    rig.h.send(EngineCommand::PrdOpen { id: "PRD-2".into() });
    let refused_big = wait_prd_event(&mut rig, &mut cursor, "huge refused", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Refused { id, reason, .. }) if id == "PRD-2" => {
            Some(reason.clone())
        }
        _ => None,
    });
    assert!(refused_big.contains("too large"), "{refused_big}");
    let _ = fault_with(&mut rig, "prd.open");

    // Invalid UTF-8 refusal.
    std::fs::write(&loaded2.path, [0xff, 0xfe, 0x00, 0x80]).unwrap();
    rig.h.send(EngineCommand::PrdOpen { id: "PRD-2".into() });
    let refused_utf8 = wait_prd_event(&mut rig, &mut cursor, "utf8 refused", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Refused { id, reason, .. }) if id == "PRD-2" => {
            Some(reason.clone())
        }
        _ => None,
    });
    assert!(refused_utf8.contains("UTF-8"), "{refused_utf8}");

    // Create PRD-3, link cards to PRD-1 and PRD-3, set composer pref for PRD-1, then delete PRD-1.
    rig.h.send(EngineCommand::PrdCreate {
        title: "Keep Me".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    wait_prd_event(&mut rig, &mut cursor, "PRD-3 opened", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) if l.meta.id == "PRD-3" => Some(()),
        _ => None,
    });

    rig.h.send(EngineCommand::BoardCreate {
        title: "Card A".into(),
        status: Status::Todo,
        assignee: None,
        priority: None,
        deps: vec![],
        prd: Some("prd-1".into()),
    });
    rig.h.send(EngineCommand::BoardCreate {
        title: "Card B".into(),
        status: Status::Todo,
        assignee: None,
        priority: None,
        deps: vec![],
        prd: Some("PRD-3".into()),
    });
    rig.wait("both cards created", |r| {
        board_of(r).is_some_and(|b| b.cards.len() == 2)
    });

    rig.h.send(EngineCommand::PrdSetComposerPref {
        target: "lead".into(),
        mode: ComposerPrdMode::PrdDev,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("composer pref saved", |r| {
        r.view().prds.composer_prefs.get("lead").is_some_and(|p| {
            p.mode == ComposerPrdMode::PrdDev && p.prd_id.as_deref() == Some("PRD-1")
        })
    });

    rig.h.send(EngineCommand::PrdDelete { id: "PRD-1".into() });
    let unlinked = wait_prd_event(&mut rig, &mut cursor, "PRD-1 deleted", |ev| match ev {
        PrdEvent::Deleted { id, unlinked_cards } if id == "PRD-1" => Some(*unlinked_cards),
        _ => None,
    });
    assert_eq!(unlinked, 1);

    // Card A unlinked, Card B still linked to PRD-3, composer pref reset to Normal.
    rig.wait("Card A unlinked in board", |r| {
        board_of(r).is_some_and(|b| {
            b.cards
                .iter()
                .find(|c| c.title == "Card A")
                .is_some_and(|c| c.prd.is_none())
                && b.cards
                    .iter()
                    .find(|c| c.title == "Card B")
                    .is_some_and(|c| c.prd.as_deref() == Some("PRD-3"))
        })
    });
    rig.wait("composer pref reset to Normal", |r| {
        r.view()
            .prds
            .composer_prefs
            .get("lead")
            .is_some_and(|pref| pref.mode == ComposerPrdMode::Normal && pref.prd_id.is_none())
    });

    let log = read_all(&FloorLayout::new(&p)).unwrap();
    assert!(log.iter().any(|e| e.kind == EventKind::Prd));

    rig.h.shutdown();
    let _ = std::fs::remove_dir_all(&p);
}

#[test]
fn composer_normal_vs_prd_dev_delivery_history_edit_cancel_chat_and_back_to_back() {
    let p = project();
    let mut c = fast_prd_cfg();
    c.quiet = Duration::from_millis(500);
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    rig.create("Ann", "fake");
    rig.settle("ann");

    // Create PRD-1 (Draft -> Active).
    rig.h.send(EngineCommand::PrdCreate {
        title: "Payments Core".into(),
        owner: "Alice".into(),
        target_milestone: "M26".into(),
        from_template: true,
    });
    wait_prd_event(&mut rig, &mut cursor, "PRD-1 created", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) => Some((**l).clone()),
        _ => None,
    });
    rig.h.send(EngineCommand::PrdUpdateMeta {
        id: "PRD-1".into(),
        title: None,
        status: Some(PrdStatus::Active),
        owner: None,
        target_milestone: None,
    });
    rig.wait("PRD-1 active", |r| {
        r.view()
            .prds
            .items
            .iter()
            .any(|x| x.id == "PRD-1" && x.status == PrdStatus::Active)
    });

    // 1. Normal mode: zero boilerplate added.
    rig.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo NORMAL_PROMPT_ONLY".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: None,
    });
    rig.wait("normal prompt delivered", |r| {
        r.text("ann").contains("NORMAL_PROMPT_ONLY")
            && r.queue("ann")
                .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
    });
    assert!(!rig.text("ann").contains("[PRD-1 Development Mode]"));

    // 2. PRD dev mode (Send) with attachment -> wraps at delivery, keeps queue preview & prompt-history clean.
    let att_dir = tmp("prd-att");
    let att_file = att_dir.join("spec.txt");
    std::fs::write(&att_file, "hello attachment").unwrap();

    rig.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo PRD_SEND_ONE".into(),
        attachments: vec![AttachmentRef::new(att_file.to_string_lossy())],
        delivery: Delivery::Idle,
        top: false,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("first PRD prompt delivered", |r| {
        let t = r.text("ann");
        t.contains("[PRD-1 Development Mode]")
            && t.contains("PRD-1.md")
            && t.contains("PRD_SEND_ONE")
            && t.contains("Attachments (read them from these paths):")
            && r.queue("ann").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("echo PRD_SEND_ONE")
                        && i.item.state == ItemState::Delivered
                })
            })
    });
    let qv = rig.queue("ann").unwrap();
    let item1 = qv
        .items
        .iter()
        .find(|i| i.item.text.as_deref() == Some("echo PRD_SEND_ONE"))
        .unwrap();
    assert_eq!(item1.item.prd_id.as_deref(), Some("PRD-1"));
    assert_eq!(item1.preview, "echo PRD_SEND_ONE");
    assert!(!item1.preview.contains("[PRD-1 Development Mode]"));

    // Clean prompt-history.json (no boilerplate).
    let ph = PromptHistory::load(&FloorLayout::new(&p).agent("ann").prompt_history()).unwrap();
    assert!(ph.entries.iter().any(|e| e == "echo PRD_SEND_ONE"));
    assert!(!ph
        .entries
        .iter()
        .any(|e| e.contains("[PRD-1 Development Mode]")));

    // Wait idle, then send a SECOND back-to-back real PTY prompt targeting the same PRD-1.
    rig.wait("ann idle before second PRD prompt", |r| {
        r.state("ann") == Some(am_core::registry::AgentState::Idle)
    });
    rig.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo PRD_SEND_TWO".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("second back-to-back PRD prompt delivered", |r| {
        r.text("ann").contains("PRD_SEND_TWO")
            && r.queue("ann").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("echo PRD_SEND_TWO")
                        && i.item.state == ItemState::Delivered
                })
            })
    });

    // 3. QueueEdit while paused preserves prd_id and delivers clean edited text wrapped once.
    rig.wait("ann idle before pause+edit", |r| {
        r.state("ann") == Some(am_core::registry::AgentState::Idle)
    });
    rig.h.send(EngineCommand::QueuePause("ann".into()));
    rig.wait("ann paused", |r| r.queue("ann").is_some_and(|q| q.paused));

    rig.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo BEFORE_EDIT".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("queued before edit", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.text.as_deref() == Some("echo BEFORE_EDIT"))
        })
    });
    let edit_id = rig
        .queue("ann")
        .unwrap()
        .items
        .iter()
        .find(|i| i.item.text.as_deref() == Some("echo BEFORE_EDIT"))
        .unwrap()
        .item
        .id
        .clone();
    rig.h.send(EngineCommand::QueueEdit {
        agent: "ann".into(),
        item: edit_id.clone(),
        text: "echo AFTER_EDIT".into(),
        attachments: None,
    });
    rig.wait("edited keeps prd_id", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.id == edit_id
                    && i.item.text.as_deref() == Some("echo AFTER_EDIT")
                    && i.item.prd_id.as_deref() == Some("PRD-1")
            })
        })
    });
    rig.h.send(EngineCommand::QueueResume("ann".into()));
    rig.wait("edited PRD prompt delivered", |r| {
        r.text("ann").contains("AFTER_EDIT")
            && r.queue("ann").is_some_and(|q| {
                q.items
                    .iter()
                    .any(|i| i.item.id == edit_id && i.item.state == ItemState::Delivered)
            })
    });

    // 4. Steer (Delivery::Now) in PRD dev mode delivers wrapped prompt.
    rig.wait("ann idle before steer", |r| {
        r.state("ann") == Some(am_core::registry::AgentState::Idle)
    });
    rig.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo PRD_STEER_NOW".into(),
        attachments: vec![],
        delivery: Delivery::Now,
        top: false,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("steer PRD delivered", |r| {
        r.text("ann").contains("PRD_STEER_NOW")
            && r.queue("ann").is_some_and(|q| {
                q.items.iter().any(|i| {
                    i.item.text.as_deref() == Some("echo PRD_STEER_NOW")
                        && i.item.state == ItemState::Delivered
                })
            })
    });

    // 5. ChatPost with prd_id keeps Post.body & chat history clean while wrapping routed inbox message.
    rig.h.send(EngineCommand::ChatPost {
        to: vec!["ann".into()],
        text: "Build checkout flow".into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("chat post with prd_id recorded", |r| {
        chat_events(r).iter().any(|c| {
            matches!(
                c,
                ChatEvent::Post(pv)
                    if pv.post.body == "Build checkout flow"
                        && pv.post.prd_id.as_deref() == Some("PRD-1")
            )
        })
    });
    let chat_hist = PromptHistory::load(&FloorLayout::new(&p).chat_prompt_history()).unwrap();
    assert!(chat_hist.entries.iter().any(|e| e == "Build checkout flow"));
    assert!(!chat_hist
        .entries
        .iter()
        .any(|e| e.contains("[PRD-1 Development Mode]")));

    rig.wait("ann inbox/wake contains PRD wrapper from chat", |_r| {
        let dir = FloorLayout::new(&p).agent("ann").inbox();
        let done = FloorLayout::new(&p).agent("ann").inbox_done();
        let has_wrapped = |d: std::path::PathBuf| {
            std::fs::read_dir(d)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| {
                    std::fs::read_to_string(e.path()).is_ok_and(|s| {
                        s.contains("[PRD-1 Development Mode]") && s.contains("Build checkout flow")
                    })
                })
        };
        has_wrapped(dir) || has_wrapped(done)
    });

    // 6. Archiving PRD-1 refuses new QueueAdd & ChatPost targeting PRD-1.
    rig.h.send(EngineCommand::PrdUpdateMeta {
        id: "PRD-1".into(),
        title: None,
        status: Some(PrdStatus::Archived),
        owner: None,
        target_milestone: None,
    });
    rig.wait("PRD-1 archived", |r| {
        r.view()
            .prds
            .items
            .iter()
            .any(|x| x.id == "PRD-1" && x.status == PrdStatus::Archived)
    });
    rig.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "should refuse".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("archived PRD refused on QueueAdd", |r| {
        composer_events(r).iter().any(
            |c| matches!(c, ComposerEvent::Refused { reason, .. } if reason.contains("archived")),
        )
    });
    rig.h.send(EngineCommand::ChatPost {
        to: vec!["ann".into()],
        text: "should refuse chat".into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("archived PRD refused on ChatPost", |r| {
        chat_events(r)
            .iter()
            .any(|c| matches!(c, ChatEvent::Refused { reason } if reason.contains("archived")))
    });

    rig.h.shutdown();
    let _ = std::fs::remove_dir_all(&att_dir);
    let _ = std::fs::remove_dir_all(&p);
}

#[test]
fn composer_prefs_persist_across_restart_and_clean_on_remove_agent() {
    let p = project();
    let mut c = fast_prd_cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    rig.create("Bob", "fake");
    rig.wait("bob created", |r| {
        r.view().agents.iter().any(|a| a.record.id == "bob")
    });

    rig.h.send(EngineCommand::PrdCreate {
        title: "Persist Prefs".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    wait_prd_event(&mut rig, &mut cursor, "PRD-1 created", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) => Some((**l).clone()),
        _ => None,
    });

    rig.h.send(EngineCommand::PrdSetComposerPref {
        target: "bob".into(),
        mode: ComposerPrdMode::PrdDev,
        prd_id: Some("PRD-1".into()),
    });
    rig.h.send(EngineCommand::PrdSetComposerPref {
        target: "chat".into(),
        mode: ComposerPrdMode::PrdDev,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("prefs saved", |r| {
        let prefs = &r.view().prds.composer_prefs;
        prefs.contains_key("bob") && prefs.contains_key("chat")
    });
    rig.h.shutdown();

    // Reopen floor -> prefs restored in FloorView.
    let mut c2 = fast_prd_cfg();
    c2.start_sessions = false;
    let mut rig2 = Rig::open_with(&p, c2);
    let v2 = rig2.view();
    assert_eq!(
        v2.prds
            .composer_prefs
            .get("bob")
            .and_then(|x| x.prd_id.as_deref()),
        Some("PRD-1")
    );
    assert_eq!(
        v2.prds
            .composer_prefs
            .get("chat")
            .and_then(|x| x.prd_id.as_deref()),
        Some("PRD-1")
    );

    // Archive and remove Bob -> Bob's composer_prefs entry is removed; chat remains.
    rig2.h.send(EngineCommand::ArchiveAgent("bob".into()));
    rig2.wait("bob archived", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "bob" && a.record.archived)
    });
    rig2.h.send(EngineCommand::RemoveAgent("bob".into()));
    rig2.wait("bob removed and pref cleaned", |r| {
        let v = r.view();
        !v.agents.iter().any(|a| a.record.id == "bob")
            && !v.prds.composer_prefs.contains_key("bob")
            && v.prds.composer_prefs.contains_key("chat")
    });
    let idx = PrdIndex::load(&FloorLayout::new(&p)).unwrap();
    assert!(!idx.composer_prefs.contains_key("bob"));
    assert!(idx.composer_prefs.contains_key("chat"));

    rig2.h.shutdown();
    let _ = std::fs::remove_dir_all(&p);
}

#[test]
fn concurrent_tasks_json_card_prd_and_protocol_md_verification() {
    let p = project();
    let mut c = fast_prd_cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);

    // Verify PROTOCOL.md documents Card.prd and ## PRDs.
    let proto = std::fs::read_to_string(FloorLayout::new(&p).protocol_md()).unwrap();
    assert!(proto.contains("\"prd\": \"PRD-1\""), "{proto}");
    assert!(proto.contains("## PRDs (`.agentmonitor/prds/`)"), "{proto}");

    // Agent writes a card directly with lowercase "prd": "prd-1".
    let tasks_path = FloorLayout::new(&p).tasks();
    std::fs::write(
        &tasks_path,
        serde_json::json!({
            "tasks": [
                { "title": "Agent Card", "status": "doing", "assignee": "lead", "prd": "prd-1" }
            ]
        })
        .to_string(),
    )
    .unwrap();
    rig.wait("agent card normalized with PRD-1", |r| {
        board_of(r).is_some_and(|b| {
            b.cards.len() == 1
                && b.cards[0].id == "AMN-1"
                && b.cards[0].prd.as_deref() == Some("PRD-1")
        })
    });

    // User creates a card with PRD-2 via BoardCreate while agent card stays intact.
    rig.h.send(EngineCommand::BoardCreate {
        title: "User Card".into(),
        status: Status::Todo,
        assignee: None,
        priority: None,
        deps: vec![],
        prd: Some("prd-2".into()),
    });
    rig.wait("second card created", |r| {
        board_of(r).is_some_and(|b| b.cards.len() == 2)
    });

    // User edits AMN-2 prd via BoardEdit; AMN-1 remains intact.
    rig.h.send(EngineCommand::BoardEdit {
        card: "AMN-2".into(),
        patch: CardPatch {
            prd: Some(Some("PRD-3".into())),
            ..Default::default()
        },
    });
    rig.wait("AMN-2 prd updated", |r| {
        board_of(r).is_some_and(|b| {
            b.cards
                .iter()
                .any(|c| c.id == "AMN-1" && c.prd.as_deref() == Some("PRD-1"))
                && b.cards
                    .iter()
                    .any(|c| c.id == "AMN-2" && c.prd.as_deref() == Some("PRD-3"))
        })
    });
    let on_disk = Board::load(&FloorLayout::new(&p)).unwrap();
    assert_eq!(on_disk.card("AMN-1").unwrap().prd.as_deref(), Some("PRD-1"));
    assert_eq!(on_disk.card("AMN-2").unwrap().prd.as_deref(), Some("PRD-3"));

    rig.h.shutdown();
    let _ = std::fs::remove_dir_all(&p);
}

#[test]
fn cancel_turn_restores_clean_prompt_and_deleted_prd_fails_queued_item() {
    let p = project();
    let mut c = fast_prd_cfg();
    c.quiet = Duration::from_millis(500);
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    rig.create("Ann", "fake");
    rig.settle("ann");

    rig.h.send(EngineCommand::PrdCreate {
        title: "Cancel & Delete Guard".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    wait_prd_event(&mut rig, &mut cursor, "PRD-1 created", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) => Some((**l).clone()),
        _ => None,
    });

    // Queue a PRD prompt while paused, then delete PRD-1 before resuming -> queued item fails cleanly.
    rig.h.send(EngineCommand::QueuePause("ann".into()));
    rig.wait("paused", |r| r.queue("ann").is_some_and(|q| q.paused));
    rig.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "echo SHOULD_NOT_DELIVER".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("queued", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items
                .iter()
                .any(|i| i.item.text.as_deref() == Some("echo SHOULD_NOT_DELIVER"))
        })
    });
    rig.h.send(EngineCommand::PrdDelete { id: "PRD-1".into() });
    wait_prd_event(&mut rig, &mut cursor, "PRD-1 deleted", |ev| match ev {
        PrdEvent::Deleted { id, .. } if id == "PRD-1" => Some(()),
        _ => None,
    });
    rig.h.send(EngineCommand::QueueResume("ann".into()));
    rig.wait("deleted PRD fails queued item", |r| {
        r.queue("ann").is_some_and(|q| {
            q.items.iter().any(|i| {
                i.item.text.as_deref() == Some("echo SHOULD_NOT_DELIVER")
                    && i.item.state == ItemState::Failed
                    && i.item
                        .error
                        .as_deref()
                        .is_some_and(|e| e.contains("PRD-1 was deleted"))
            })
        })
    });
    assert!(!rig.text("ann").contains("SHOULD_NOT_DELIVER"));

    rig.h.shutdown();
    let _ = std::fs::remove_dir_all(&p);
}

struct PrdCancelFake(Arc<Mutex<ScreenState>>);

impl Provider for PrdCancelFake {
    fn name(&self) -> &str {
        "prd-cancel-fake"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        let c = LaunchCtx {
            layout: ctx.layout,
            agent: ctx.agent,
            resume: ctx.resume,
            command: Some(common::shell_cmd().into()),
            hook_exe: ctx.hook_exe,
            session_id: ctx.session_id.clone(),
        };
        am_engine::GenericProvider {
            name: "prd-cancel-fake".into(),
        }
        .launch(&c)
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
    fn uses_telemetry(&self) -> bool {
        false
    }
    fn parse_telemetry(&self, _line: &str) -> Option<Telemetry> {
        None
    }
    fn cancel_supported(&self) -> bool {
        true
    }
    fn cancel_key(&self) -> Vec<u8> {
        vec![0x1b]
    }
    fn screen_state(&self, _screen: &str) -> ScreenState {
        *self.0.lock().unwrap()
    }
}

#[test]
fn cancel_turn_and_resend_cancelled_restore_clean_user_prompt_without_prd_wrapper() {
    let p = project();
    let state = Arc::new(Mutex::new(ScreenState::Ready));
    let mut c = fast_prd_cfg();
    c.cancel_settle = Duration::from_millis(60);
    c.cancel_quiet = Duration::from_millis(100);
    c.cancel_timeout = Duration::from_millis(1500);
    c.screen_quiet = Duration::from_millis(150);
    c.submit_timeout = Duration::from_secs(3);
    c.providers = vec![Arc::new(PrdCancelFake(state.clone()))];

    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    rig.create("Ann", "prd-cancel-fake");
    rig.wait("ann running", |r| r.running("ann"));
    std::thread::sleep(Duration::from_millis(250));
    *state.lock().unwrap() = ScreenState::Ready;
    rig.wait("ann idle after brief", |r| {
        r.state("ann") == Some(AgentState::Idle)
            && r.queue("ann")
                .is_some_and(|q| q.items.iter().all(|i| !i.item.state.is_open()))
    });

    rig.h.send(EngineCommand::PrdCreate {
        title: "Clean Restore".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    wait_prd_event(&mut rig, &mut cursor, "PRD-1 created", |ev| match ev {
        PrdEvent::Opened(PrdOpenResult::Loaded(l)) => Some((**l).clone()),
        _ => None,
    });

    rig.h.send(EngineCommand::QueueAdd {
        agent: "ann".into(),
        text: "clean user prompt".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("prd prompt active", |r| {
        r.state("ann") == Some(AgentState::Active)
            && r.queue("ann").is_some_and(|q| {
                q.items
                    .iter()
                    .any(|i| i.item.kind == QueueKind::Prompt && i.item.state != ItemState::Queued)
            })
    });
    std::thread::sleep(Duration::from_millis(320));
    *state.lock().unwrap() = ScreenState::Busy;

    rig.h.send(EngineCommand::CancelTurn("ann".into()));
    rig.wait("cancelling", |r| {
        r.view()
            .agents
            .iter()
            .find(|a| a.record.id == "ann")
            .is_some_and(|a| a.cancelling)
    });
    std::thread::sleep(Duration::from_millis(80));
    *state.lock().unwrap() = ScreenState::Ready;

    rig.wait("TurnCancelled emitted", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::TurnCancelled {
                    agent,
                    can_resend: true,
                    ..
                } if agent == "ann"
            )
        })
    });
    let (item_id, cancelled_text) = composer_events(&mut rig)
        .into_iter()
        .find_map(|e| match e {
            ComposerEvent::TurnCancelled {
                agent, item, text, ..
            } if agent == "ann" => Some((item?, text?)),
            _ => None,
        })
        .unwrap();
    assert_eq!(cancelled_text, "clean user prompt");
    assert!(!cancelled_text.contains("[PRD-1 Development Mode]"));

    rig.h.send(EngineCommand::ResendCancelled {
        agent: "ann".into(),
        item: item_id.clone(),
    });
    rig.wait("PromptRestored emitted", |r| {
        composer_events(r).iter().any(|e| {
            matches!(
                e,
                ComposerEvent::PromptRestored {
                    agent,
                    item,
                    text,
                    ..
                } if agent == "ann" && item == &item_id && text == "clean user prompt"
            )
        })
    });

    rig.h.shutdown();
    let _ = std::fs::remove_dir_all(&p);
}
#[test]
fn m26a_asset_import_and_duplicate_are_independent() {
    let p = project();
    let mut c = fast_prd_cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0;
    rig.h.send(EngineCommand::PrdCreate {
        title: "Images".into(),
        owner: "Owner".into(),
        target_milestone: "M26".into(),
        from_template: false,
    });
    let loaded = wait_prd_event(&mut rig, &mut cursor, "created", |event| match event {
        PrdEvent::Opened(PrdOpenResult::Loaded(loaded)) => Some(loaded.clone()),
        _ => None,
    });
    let path = p.join("reference.png");
    image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]))
        .save(&path)
        .unwrap();
    let invalid = p.join("bad.jpg");
    std::fs::write(&invalid, b"invalid image").unwrap();
    rig.h.send(EngineCommand::PrdAssetImport {
        request_id: 1,
        id: loaded.meta.id.clone(),
        sources: vec![path, invalid],
    });
    let inv = wait_prd_event(&mut rig, &mut cursor, "asset import", |event| match event {
        PrdEvent::Assets {
            request_id: 1,
            inventory,
            errors,
        } => {
            assert_eq!(errors.len(), 1, "{errors:?}");
            Some(inventory.clone())
        }
        PrdEvent::Refused {
            request_id: 1,
            reason,
            ..
        } => panic!("{reason}"),
        _ => None,
    });
    assert_eq!(inv.assets.len(), 1);
    rig.h.send(EngineCommand::PrdAssetRead {
        request_id: 3,
        id: loaded.meta.id.clone(),
        key: "../bad.png".into(),
        size: am_engine::PrdAssetSize::Thumbnail,
    });
    wait_prd_event(
        &mut rig,
        &mut cursor,
        "escape refused",
        |event| match event {
            PrdEvent::Refused { request_id: 3, .. } => Some(()),
            _ => None,
        },
    );
    rig.h.send(EngineCommand::PrdAssetRead {
        request_id: 4,
        id: loaded.meta.id.clone(),
        key: inv.assets[0].key.clone(),
        size: am_engine::PrdAssetSize::Thumbnail,
    });
    wait_prd_event(&mut rig, &mut cursor, "thumbnail", |event| match event {
        PrdEvent::AssetPixels {
            request_id: 4,
            width,
            height,
            rgba,
            ..
        } => {
            assert_eq!((*width, *height), (2, 2));
            assert_eq!(rgba.len(), 16);
            Some(())
        }
        _ => None,
    });
    rig.h.send(EngineCommand::PrdDuplicate {
        request_id: 5,
        id: loaded.meta.id.clone(),
        expect_hash: loaded.hash.clone(),
        expected_revision: "stale".into(),
    });
    wait_prd_event(
        &mut rig,
        &mut cursor,
        "stale duplicate refused",
        |event| match event {
            PrdEvent::Refused {
                request_id: 5,
                conflict: true,
                ..
            } => Some(()),
            _ => None,
        },
    );

    rig.h.send(EngineCommand::PrdDuplicate {
        request_id: 2,
        id: loaded.meta.id.clone(),
        expect_hash: loaded.hash.clone(),
        expected_revision: inv.prd_revision,
    });
    let duplicate = wait_prd_event(&mut rig, &mut cursor, "duplicate", |event| match event {
        PrdEvent::Duplicated {
            request_id: 2,
            new_id,
            ..
        } => Some(new_id.clone()),
        PrdEvent::Refused {
            request_id: 2,
            reason,
            ..
        } => panic!("{reason}"),
        _ => None,
    });
    let layout = FloorLayout::new(&p);
    let key = &inv.assets[0].key;
    let copied = layout.prd_asset_dir(&duplicate).join(key);
    assert_eq!(
        std::fs::read(&copied).unwrap(),
        std::fs::read(layout.prd_asset_dir(&loaded.meta.id).join(key)).unwrap()
    );
    rig.h.send(EngineCommand::PrdDelete {
        id: loaded.meta.id.clone(),
    });
    wait_prd_event(&mut rig, &mut cursor, "deleted", |event| match event {
        PrdEvent::Deleted { id, .. } if id == &loaded.meta.id => Some(()),
        _ => None,
    });
    assert!(!layout.prd_asset_dir(&loaded.meta.id).exists());
    assert!(copied.is_file());
    rig.h.shutdown();
    std::fs::remove_dir_all(&p).unwrap();
}
