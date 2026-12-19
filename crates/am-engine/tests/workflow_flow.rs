//! M24a-B06 integration tests for project workflow files (`AGENTS.md` / `CLAUDE.md`)
//! and start-brief fallback lines with the L1 Claude no-double-load override.

mod common;
use common::{cfg, project, shell_cmd, tmp, Rig};

use am_core::appstate::{same_folder, AppState};
use am_core::eventlog::{self, EventKind};
use am_core::queue::{Delivery, Queue, QueueKind, QueueSource};
use am_core::registry::NewAgent;
use am_core::workflow::{
    parse, render, BridgeAction, ReachState, SectionBody, WorkflowTarget, MAX_FILE_BYTES,
};
use am_core::FloorLayout;
use am_engine::{
    Engine, EngineCommand, EngineConfig, EngineEvent, FloorEvent, Provider, WorkflowEvent,
    WorkflowOpenResult, WorkflowSaveRequest,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct NamedShellProvider(&'static str);

impl Provider for NamedShellProvider {
    fn name(&self) -> &str {
        self.0
    }

    fn launch(
        &self,
        ctx: &am_engine::provider::LaunchCtx,
    ) -> Result<am_engine::provider::LaunchSpec, am_engine::provider::ProviderError> {
        am_engine::GenericProvider {
            name: self.0.to_owned(),
        }
        .launch(ctx)
    }

    fn clear_text(&self) -> Option<&'static str> {
        None
    }

    fn uses_telemetry(&self) -> bool {
        false
    }

    fn parse_telemetry(&self, _line: &str) -> Option<am_engine::provider::Telemetry> {
        None
    }
}

fn fast_wf_cfg() -> EngineConfig {
    let mut c = cfg();
    c.workflow_scan_every = Duration::from_millis(80);
    c.app_json = Some(tmp("wf-app-json").join("app.json"));
    c
}

fn drain_wf_events(rig: &mut Rig) -> Vec<WorkflowEvent> {
    rig.drain();
    rig.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Workflow(w) => Some(w.clone()),
            _ => None,
        })
        .collect()
}

fn wait_wf_event<T>(
    rig: &mut Rig,
    cursor: &mut usize,
    what: &str,
    mut pick: impl FnMut(&WorkflowEvent) -> Option<T>,
) -> T {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        rig.drain();
        while *cursor < rig.events.len() {
            let ev = &rig.events[*cursor];
            *cursor += 1;
            if let EngineEvent::Workflow(w) = ev {
                if let Some(val) = pick(w) {
                    return val;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for workflow event: {what}");
}

#[test]
fn root_scan_matches_case_insensitive_names_and_ignores_non_root_files() {
    let p = project();
    let mut c = fast_wf_cfg();
    c.start_sessions = true;
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    // Initially missing -> flagged = true.
    let v0 = rig.view();
    assert!(v0.workflow.flagged);
    assert!(!v0.workflow.has_any_file);
    assert_eq!(v0.workflow.primary_target, None);

    // Non-root / non-silencing files must NOT silence the flag.
    std::fs::write(p.join("GEMINI.md"), "# Gemini\n").unwrap();
    std::fs::write(p.join("CLAUDE.local.md"), "# Local\n").unwrap();
    std::fs::write(p.join(".agentmonitor").join("CLAUDE.md"), "# Ignored\n").unwrap();
    rig.h.send(EngineCommand::WorkflowStatus);
    let st = wait_wf_event(
        &mut rig,
        &mut cursor,
        "status after non-root files",
        |w| match w {
            WorkflowEvent::Status(s) if !s.summary.has_any_file => Some(s.clone()),
            _ => None,
        },
    );
    assert!(st.summary.flagged);

    // Lowercase `agents.md` added externally -> periodic scan clears flag and preserves casing.
    std::fs::write(p.join("agents.md"), "# Rules\n\n- Be careful.\n").unwrap();
    rig.wait("periodic scan detects agents.md", |r| {
        let wf = &r.view().workflow;
        !wf.flagged && wf.has_any_file && wf.primary_name.as_deref() == Some("agents.md")
    });
    assert_eq!(
        rig.view().workflow.primary_target,
        Some(WorkflowTarget::AgentsMd)
    );

    // Removing `agents.md` externally -> periodic scan re-flags.
    std::fs::remove_file(p.join("agents.md")).unwrap();
    rig.wait("periodic scan re-flags after delete", |r| {
        r.view().workflow.flagged
    });

    // `.claude/claude.md` (case-insensitive) silences the flag.
    std::fs::create_dir_all(p.join(".claude")).unwrap();
    std::fs::write(p.join(".claude").join("claude.md"), "# Dot Claude\n").unwrap();
    rig.wait("periodic scan detects .claude/claude.md", |r| {
        let wf = &r.view().workflow;
        !wf.flagged && wf.primary_target == Some(WorkflowTarget::DotClaudeMd)
    });
}

#[test]
fn parent_folder_detected_and_local_bridge_never_modifies_parent() {
    let parent = tmp("wf-parent");
    let parent_claude = parent.join("CLAUDE.md");
    std::fs::write(&parent_claude, "# Parent rules\r\nPARENT_KEEP\r\n").unwrap();

    let child = parent.join("subproj");
    std::fs::create_dir_all(child.join(".agentmonitor")).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "claude",
        "leadModel": "m",
        "defaultProvider": "fake",
        "defaultTempModel": "m",
        "providerCommands": { "claude": shell_cmd(), "fake": shell_cmd() }
    });
    std::fs::write(
        child.join(".agentmonitor").join("settings.json"),
        settings.to_string(),
    )
    .unwrap();

    let mut c = fast_wf_cfg();
    c.start_sessions = false;
    c.providers = vec![Arc::new(NamedShellProvider("claude"))];
    let mut rig = Rig::open_with(&child, c);
    let mut cursor = 0usize;

    // Child has no root file -> flagged, and parent_file points to parent CLAUDE.md.
    let v0 = rig.view();
    assert!(v0.workflow.flagged);
    assert_eq!(
        v0.workflow
            .parent_file
            .as_ref()
            .map(|p| p.to_string_lossy().to_ascii_lowercase()),
        Some(parent_claude.to_string_lossy().to_ascii_lowercase())
    );

    // Save AGENTS.md with bridge OFF -> Claude reach is NotRead because parent CLAUDE.md overrides AGENTS.md!
    let mut doc = parse("# Child\n\n- Rule 1\n");
    doc.sections[0].dirty = true;
    rig.h
        .send(EngineCommand::WorkflowSave(Box::new(WorkflowSaveRequest {
            target: WorkflowTarget::AgentsMd,
            doc: doc.clone(),
            expect_hash: None,
            write_claude_bridge: false,
            write_gemini_bridge: false,
            notify_running: false,
        })));
    let saved_no_bridge =
        wait_wf_event(&mut rig, &mut cursor, "saved without bridge", |w| match w {
            WorkflowEvent::Saved(r) => Some(r.clone()),
            _ => None,
        });
    assert_eq!(saved_no_bridge.claude_bridge, None);
    assert!(!child.join("CLAUDE.md").exists());
    rig.wait("half_covered with parent CLAUDE.md trap", |r| {
        let wf = &r.view().workflow;
        wf.half_covered
            && wf
                .reach
                .iter()
                .any(|p| p.provider == "claude" && p.state == ReachState::NotRead)
    });

    // Save AGENTS.md with bridge ON -> creates local <child>/CLAUDE.md, leaves <parent>/CLAUDE.md untouched!
    rig.h
        .send(EngineCommand::WorkflowSave(Box::new(WorkflowSaveRequest {
            target: WorkflowTarget::AgentsMd,
            doc,
            expect_hash: Some(saved_no_bridge.hash),
            write_claude_bridge: true,
            write_gemini_bridge: false,
            notify_running: false,
        })));
    let saved_bridged = wait_wf_event(&mut rig, &mut cursor, "saved with bridge", |w| match w {
        WorkflowEvent::Saved(r) if r.claude_bridge == Some(BridgeAction::Create) => Some(r.clone()),
        _ => None,
    });
    assert_eq!(saved_bridged.claude_bridge, Some(BridgeAction::Create));
    assert_eq!(
        std::fs::read_to_string(child.join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\n"
    );
    assert_eq!(
        std::fs::read_to_string(&parent_claude).unwrap(),
        "# Parent rules\r\nPARENT_KEEP\r\n",
        "parent CLAUDE.md must never be modified"
    );
    rig.wait("claude now reads via local bridge", |r| {
        let wf = &r.view().workflow;
        !wf.half_covered
            && wf
                .reach
                .iter()
                .any(|p| p.provider == "claude" && p.state == ReachState::Reads)
    });
}

#[test]
fn dismiss_flag_persists_across_restart_and_tabstore_save() {
    let dir = tmp("wf-dismiss");
    let app_json = dir.join("app.json");
    let proj_a = dir.join("proj-a");
    let proj_b = dir.join("proj-b");
    for p in [&proj_a, &proj_b] {
        std::fs::create_dir_all(p.join(".agentmonitor")).unwrap();
        let settings = serde_json::json!({
            "leadProvider": "fake",
            "leadModel": "m",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "providerCommands": { "fake": shell_cmd() }
        });
        std::fs::write(
            p.join(".agentmonitor").join("settings.json"),
            settings.to_string(),
        )
        .unwrap();
    }

    let mut cfg1 = fast_wf_cfg();
    cfg1.start_sessions = false;
    cfg1.app_json = Some(app_json.clone());

    let (eng, mut rx) = Engine::start_with_state(cfg1, app_json.clone()).unwrap();
    let fid_a = eng.open_folder(&proj_a).unwrap();

    // Wait for initial FloorView with flagged = true.
    let wait_floor = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<FloorEvent>,
                      target_fid: &str,
                      pred: &dyn Fn(&am_engine::WorkflowSummary) -> bool| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            while let Ok(fe) = rx.try_recv() {
                if fe.floor == target_fid {
                    if let EngineEvent::Floor(v) = fe.event {
                        if pred(&v.workflow) {
                            return v.workflow;
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for floor {target_fid}");
    };

    let s0 = wait_floor(&mut rx, &fid_a, &|w| w.flagged);
    assert!(!s0.dismissed);

    // Dismiss flag on proj-a.
    eng.send(
        &fid_a,
        EngineCommand::WorkflowDismissFlag { dismissed: true },
    );
    let s1 = wait_floor(&mut rx, &fid_a, &|w| w.dismissed && !w.flagged);
    assert!(s1.dismissed);

    // Trigger TabStore::save by opening a second floor!
    let _fid_b = eng.open_folder(&proj_b).unwrap();

    let on_disk = AppState::load(&app_json).unwrap();
    assert!(
        on_disk.is_workflow_flag_dismissed(&proj_a.to_string_lossy()),
        "TabStore::save must not overwrite workflowFlagDismissed"
    );

    // EventKind::Workflow must be logged in log.jsonl.
    let logs = eventlog::read_all(&FloorLayout::new(&proj_a)).unwrap();
    assert!(logs.iter().any(|e| e.kind == EventKind::Workflow));

    eng.shutdown();

    // Restart engine from app.json -> dismissed flag survives!
    let mut cfg2 = fast_wf_cfg();
    cfg2.start_sessions = false;
    cfg2.app_json = Some(app_json.clone());
    let (eng2, mut rx2) = Engine::start_with_state(cfg2, app_json).unwrap();
    let restored = eng2.restore_tabs();
    let fid_a2 = restored
        .iter()
        .find(|t| same_folder(&t.path, &proj_a.to_string_lossy()))
        .unwrap()
        .floor
        .as_ref()
        .unwrap()
        .clone();
    let s2 = wait_floor(&mut rx2, &fid_a2, &|w| w.dismissed && !w.flagged);
    assert!(s2.dismissed);

    // Re-enable flag.
    eng2.send(
        &fid_a2,
        EngineCommand::WorkflowDismissFlag { dismissed: false },
    );
    let s3 = wait_floor(&mut rx2, &fid_a2, &|w| !w.dismissed && w.flagged);
    assert!(!s3.dismissed);
    eng2.shutdown();
}

#[test]
fn open_refuses_oversized_and_non_utf8_and_roundtrips_example_file() {
    let p = project();
    let mut c = fast_wf_cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    // 0. Missing file returns WorkflowOpenResult::Missing
    rig.h.send(EngineCommand::WorkflowOpen {
        target: WorkflowTarget::AgentsMd,
    });
    let missing_res = wait_wf_event(&mut rig, &mut cursor, "missing AGENTS.md", |w| match w {
        WorkflowEvent::Opened(WorkflowOpenResult::Missing {
            target,
            claude_bridge,
            ..
        }) => Some((*target, claude_bridge.clone())),
        _ => None,
    });
    assert_eq!(missing_res.0, WorkflowTarget::AgentsMd);
    assert_eq!(
        missing_res.1.as_ref().map(|b| &b.action),
        Some(&BridgeAction::Create)
    );

    // 1. > 1 MiB file refused
    let big = vec![b'a'; (MAX_FILE_BYTES as usize) + 1];
    std::fs::write(p.join("AGENTS.md"), &big).unwrap();
    rig.h.send(EngineCommand::WorkflowOpen {
        target: WorkflowTarget::AgentsMd,
    });
    let res_big = wait_wf_event(&mut rig, &mut cursor, "refused >1MB", |w| match w {
        WorkflowEvent::Opened(WorkflowOpenResult::Refused { reason, .. }) => Some(reason.clone()),
        _ => None,
    });
    assert!(res_big.contains("too large"), "{res_big}");
    assert_eq!(std::fs::read(p.join("AGENTS.md")).unwrap().len(), big.len());

    // 2. Non-UTF-8 file refused
    std::fs::write(p.join("AGENTS.md"), [0xff, 0xfe, 0x80, 0x00]).unwrap();
    rig.h.send(EngineCommand::WorkflowOpen {
        target: WorkflowTarget::AgentsMd,
    });
    let res_utf8 = wait_wf_event(&mut rig, &mut cursor, "refused non-utf8", |w| match w {
        WorkflowEvent::Opened(WorkflowOpenResult::Refused { reason, .. }) => Some(reason.clone()),
        _ => None,
    });
    assert!(res_utf8.contains("UTF-8"), "{res_utf8}");

    // 3. Exact example CLAUDE.md opens & saves with identical bytes / hash when unedited
    let example_bytes = include_bytes!("../../am-core/tests/fixtures/example_claude.md");
    std::fs::write(p.join("CLAUDE.md"), example_bytes).unwrap();
    rig.h.send(EngineCommand::WorkflowOpen {
        target: WorkflowTarget::ClaudeMd,
    });
    let loaded = wait_wf_event(
        &mut rig,
        &mut cursor,
        "loaded example CLAUDE.md",
        |w| match w {
            WorkflowEvent::Opened(WorkflowOpenResult::Loaded(l)) => Some((**l).clone()),
            _ => None,
        },
    );
    assert_eq!(loaded.raw_text.as_bytes(), example_bytes);
    assert_eq!(render(&loaded.doc).as_bytes(), example_bytes);

    rig.h
        .send(EngineCommand::WorkflowSave(Box::new(WorkflowSaveRequest {
            target: WorkflowTarget::ClaudeMd,
            doc: loaded.doc,
            expect_hash: Some(loaded.hash.clone()),
            write_claude_bridge: false,
            write_gemini_bridge: false,
            notify_running: false,
        })));
    let saved = wait_wf_event(
        &mut rig,
        &mut cursor,
        "saved example CLAUDE.md",
        |w| match w {
            WorkflowEvent::Saved(s) => Some(s.clone()),
            _ => None,
        },
    );
    assert_eq!(saved.hash, loaded.hash);
    assert_eq!(std::fs::read(p.join("CLAUDE.md")).unwrap(), example_bytes);
}

#[test]
fn save_detects_conflicts_before_writing_and_notifies_only_running_non_assist_agents() {
    let p = project();
    let mut c = fast_wf_cfg();
    c.start_sessions = true;
    let mut rig = Rig::open_with(&p, c);
    let mut cursor = 0usize;

    // Wait for lead to be running.
    rig.wait("lead running", |r| r.running("lead"));

    let layout = FloorLayout::new(&p);
    // Add an archived agent and a stopped (exited) agent so we verify only running agents get the note.
    rig.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "ArchivedOne".into(),
        cwd: p.clone(),
        provider: "fake".into(),
        model: "m".into(),
        role: "Dev".into(),
        goal: "wait".into(),
        permission_mode: am_core::registry::PermissionMode::Bypass,
        fixed_id: Some("archived-dev".into()),
        ..Default::default()
    }));
    rig.wait("archived-dev created", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "archived-dev")
    });
    rig.h
        .send(EngineCommand::ArchiveAgent("archived-dev".into()));
    rig.wait("archived-dev archived", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "archived-dev" && a.record.archived)
    });

    rig.h.send(EngineCommand::CreateAgent(NewAgent {
        name: "StoppedOne".into(),
        cwd: p.clone(),
        provider: "fake".into(),
        model: "m".into(),
        role: "Dev".into(),
        goal: "exit".into(),
        permission_mode: am_core::registry::PermissionMode::Bypass,
        command: Some(if cfg!(windows) {
            "cmd.exe /c exit 0".into()
        } else {
            "sh -c exit 0".into()
        }),
        fixed_id: Some("stopped-dev".into()),
        ..Default::default()
    }));
    rig.wait("stopped-dev exited", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "stopped-dev" && !a.running)
    });

    // Conflict 1: expect_hash: None when file already exists on disk -> SaveConflict, zero overwrite!
    std::fs::write(p.join("AGENTS.md"), "# Existing\n\nOriginal\n").unwrap();
    let new_doc = parse("# Overwrite Attempt\n\nNope\n");
    rig.h
        .send(EngineCommand::WorkflowSave(Box::new(WorkflowSaveRequest {
            target: WorkflowTarget::AgentsMd,
            doc: new_doc,
            expect_hash: None,
            write_claude_bridge: false,
            write_gemini_bridge: false,
            notify_running: false,
        })));
    let c1 = wait_wf_event(
        &mut rig,
        &mut cursor,
        "conflict on existing file with None hash",
        |w| match w {
            WorkflowEvent::SaveConflict(cf) => Some(cf.clone()),
            _ => None,
        },
    );
    assert_eq!(c1.disk_text.as_deref(), Some("# Existing\n\nOriginal\n"));
    assert_eq!(
        std::fs::read_to_string(p.join("AGENTS.md")).unwrap(),
        "# Existing\n\nOriginal\n"
    );

    // Open existing file -> get hash -> external edit -> SaveConflict!
    rig.h.send(EngineCommand::WorkflowOpen {
        target: WorkflowTarget::AgentsMd,
    });
    let opened = wait_wf_event(
        &mut rig,
        &mut cursor,
        "opened existing AGENTS.md",
        |w| match w {
            WorkflowEvent::Opened(WorkflowOpenResult::Loaded(l)) => Some((**l).clone()),
            _ => None,
        },
    );
    std::fs::write(p.join("AGENTS.md"), "# External Change\n").unwrap();
    let mut edited_doc = opened.doc.clone();
    edited_doc.sections[0].title = "Local Edit".into();
    edited_doc.sections[0].title_dirty = true;
    rig.h
        .send(EngineCommand::WorkflowSave(Box::new(WorkflowSaveRequest {
            target: WorkflowTarget::AgentsMd,
            doc: edited_doc,
            expect_hash: Some(opened.hash),
            write_claude_bridge: false,
            write_gemini_bridge: false,
            notify_running: false,
        })));
    let c2 = wait_wf_event(
        &mut rig,
        &mut cursor,
        "conflict on hash mismatch",
        |w| match w {
            WorkflowEvent::SaveConflict(cf) => Some(cf.clone()),
            _ => None,
        },
    );
    assert_eq!(c2.disk_text.as_deref(), Some("# External Change\n"));
    assert_eq!(
        std::fs::read_to_string(p.join("AGENTS.md")).unwrap(),
        "# External Change\n"
    );

    // Pause lead's queue so we can inspect the queued re-read item cleanly, then save with valid hash + notify_running=true.
    rig.h.send(EngineCommand::QueuePause("lead".into()));
    rig.wait("lead queue paused", |r| {
        r.queue("lead").is_some_and(|q| q.paused)
    });

    rig.h.send(EngineCommand::WorkflowOpen {
        target: WorkflowTarget::AgentsMd,
    });
    let opened2 = wait_wf_event(&mut rig, &mut cursor, "re-opened AGENTS.md", |w| match w {
        WorkflowEvent::Opened(WorkflowOpenResult::Loaded(l))
            if l.raw_text == "# External Change\n" =>
        {
            Some((**l).clone())
        }
        _ => None,
    });
    let mut doc2 = opened2.doc;
    doc2.sections[0].body = SectionBody::Description {
        text: "Updated rule".into(),
        kept_verbatim: false,
    };
    doc2.sections[0].dirty = true;
    rig.h
        .send(EngineCommand::WorkflowSave(Box::new(WorkflowSaveRequest {
            target: WorkflowTarget::AgentsMd,
            doc: doc2,
            expect_hash: Some(opened2.hash),
            write_claude_bridge: true,
            write_gemini_bridge: false,
            notify_running: true,
        })));
    let saved = wait_wf_event(
        &mut rig,
        &mut cursor,
        "saved and notified lead",
        |w| match w {
            WorkflowEvent::Saved(s) if s.notified_agents == 1 => Some(s.clone()),
            _ => None,
        },
    );
    assert_eq!(saved.notified_agents, 1);

    let lead_q = Queue::load(&layout, "lead").unwrap();
    let note = lead_q
        .items
        .iter()
        .find(|i| {
            i.source == QueueSource::App
                && i.kind == QueueKind::Prompt
                && i.delivery == Delivery::Idle
                && i.text
                    .as_deref()
                    .is_some_and(|t| t.contains("Re-read it before your next step."))
        })
        .expect("lead should have queued re-read note");
    assert!(note.text.as_deref().unwrap().contains("AGENTS.md"));
    assert!(
        !Queue::load(&layout, "archived-dev")
            .unwrap()
            .items
            .iter()
            .any(|i| i
                .text
                .as_deref()
                .is_some_and(|t| t.contains("Re-read it before your next step."))),
        "archived agent must not receive re-read note"
    );
    assert!(
        !Queue::load(&layout, "stopped-dev")
            .unwrap()
            .items
            .iter()
            .any(|i| i
                .text
                .as_deref()
                .is_some_and(|t| t.contains("Re-read it before your next step."))),
        "stopped agent must not receive re-read note"
    );
    // Avoid unused helper warning.
    let _ = drain_wf_events(&mut rig);
}

#[test]
fn start_brief_fallback_line_respects_l1_claude_no_double_load_and_all_providers() {
    let all_providers: Vec<Arc<dyn Provider>> = vec![
        Arc::new(NamedShellProvider("claude")),
        Arc::new(NamedShellProvider("antigravity")),
        Arc::new(NamedShellProvider("codex")),
        Arc::new(NamedShellProvider("opencode")),
        Arc::new(NamedShellProvider("opencode-go")),
        Arc::new(NamedShellProvider("gemini")),
        Arc::new(NamedShellProvider("cursor")),
        Arc::new(NamedShellProvider("custom")),
    ];

    let brief_text_of = |p: &PathBuf, agent_id: &str| -> String {
        let q = Queue::load(&FloorLayout::new(p), agent_id).unwrap();
        q.items
            .iter()
            .find(|i| i.kind == QueueKind::Brief)
            .and_then(|i| i.text.clone())
            .unwrap_or_default()
    };

    // Case 1: AGENTS.md + CLAUDE.md with @AGENTS.md bridge ->
    // Non-Claude providers get `Project rules: .../AGENTS.md. Read it first.`; Claude does NOT (L1)!
    {
        let p = project();
        std::fs::write(p.join("AGENTS.md"), "# Project\n\n- Rule\n").unwrap();
        std::fs::write(p.join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
        let settings = serde_json::json!({
            "leadProvider": "claude",
            "leadModel": "m",
            "defaultProvider": "antigravity",
            "defaultTempModel": "m",
            "providerCommands": {
                "claude": shell_cmd(),
                "antigravity": shell_cmd(),
                "codex": shell_cmd(),
                "opencode": shell_cmd(),
                "opencode-go": shell_cmd(),
                "gemini": shell_cmd(),
                "cursor": shell_cmd(),
                "custom": shell_cmd()
            }
        });
        std::fs::write(
            p.join(".agentmonitor").join("settings.json"),
            settings.to_string(),
        )
        .unwrap();

        let mut c = fast_wf_cfg();
        c.providers = all_providers.clone();
        c.start_sessions = true;
        let mut rig = Rig::open_with(&p, c);
        rig.wait("lead queued brief", |r| {
            !Queue::load(&FloorLayout::new(&r.project), "lead")
                .unwrap()
                .items
                .is_empty()
        });
        let claude_brief = brief_text_of(&p, "lead");
        assert!(
            !claude_brief.contains("Project rules:"),
            "L1: Claude with @AGENTS.md bridge must not double-load: {claude_brief}"
        );

        for prov in [
            "antigravity",
            "codex",
            "opencode",
            "opencode-go",
            "gemini",
            "cursor",
            "custom",
        ] {
            let aid = format!("agent-{prov}");
            rig.h.send(EngineCommand::CreateAgent(NewAgent {
                name: aid.clone(),
                cwd: p.clone(),
                provider: prov.into(),
                model: "m".into(),
                role: "Dev".into(),
                goal: "Check".into(),
                permission_mode: am_core::registry::PermissionMode::Bypass,
                fixed_id: Some(aid.clone()),
                ..Default::default()
            }));
            rig.wait("non-claude brief queued", |r| {
                Queue::load(&FloorLayout::new(&r.project), &aid)
                    .map(|q| q.items.iter().any(|i| i.kind == QueueKind::Brief))
                    .unwrap_or(false)
            });
            let txt = brief_text_of(&p, &aid);
            assert!(
                txt.contains("Project rules:") && txt.contains("AGENTS.md. Read it first."),
                "{prov} brief missing Project rules line: {txt}"
            );
        }
    }

    // Case 2: AGENTS.md WITHOUT @AGENTS.md in local CLAUDE.md (bridge off) -> Claude gets Project rules line!
    {
        let p = project();
        std::fs::write(p.join("AGENTS.md"), "# Project\n\n- Rule\n").unwrap();
        std::fs::write(p.join("CLAUDE.md"), "# Local without import\n").unwrap();
        let settings = serde_json::json!({
            "leadProvider": "claude",
            "leadModel": "m",
            "defaultProvider": "claude",
            "defaultTempModel": "m",
            "providerCommands": { "claude": shell_cmd() }
        });
        std::fs::write(
            p.join(".agentmonitor").join("settings.json"),
            settings.to_string(),
        )
        .unwrap();
        let mut c = fast_wf_cfg();
        c.providers = vec![Arc::new(NamedShellProvider("claude"))];
        c.start_sessions = true;
        let mut rig = Rig::open_with(&p, c);
        rig.wait("claude bridge-off brief", |r| {
            Queue::load(&FloorLayout::new(&r.project), "lead")
                .map(|q| q.items.iter().any(|i| i.kind == QueueKind::Brief))
                .unwrap_or(false)
        });
        let txt = brief_text_of(&p, "lead");
        assert!(
            txt.contains("Project rules:") && txt.contains("AGENTS.md. Read it first."),
            "L1: Claude without @AGENTS.md bridge must get AGENTS.md line: {txt}"
        );
    }

    // Case 3: CLAUDE.md only (no AGENTS.md) -> Claude does NOT get Project rules line, non-Claude DOES!
    {
        let p = project();
        std::fs::write(p.join("CLAUDE.md"), "# Only Claude\n").unwrap();
        let settings = serde_json::json!({
            "leadProvider": "claude",
            "leadModel": "m",
            "defaultProvider": "antigravity",
            "defaultTempModel": "m",
            "providerCommands": { "claude": shell_cmd(), "antigravity": shell_cmd() }
        });
        std::fs::write(
            p.join(".agentmonitor").join("settings.json"),
            settings.to_string(),
        )
        .unwrap();
        let mut c = fast_wf_cfg();
        c.providers = vec![
            Arc::new(NamedShellProvider("claude")),
            Arc::new(NamedShellProvider("antigravity")),
        ];
        c.start_sessions = true;
        let mut rig = Rig::open_with(&p, c);
        rig.wait("claude-only lead brief", |r| {
            Queue::load(&FloorLayout::new(&r.project), "lead")
                .map(|q| q.items.iter().any(|i| i.kind == QueueKind::Brief))
                .unwrap_or(false)
        });
        let claude_txt = brief_text_of(&p, "lead");
        assert!(
            !claude_txt.contains("Project rules:"),
            "L1: Claude with CLAUDE.md only must not double-load: {claude_txt}"
        );

        // Spawn a non-Claude temp in a spawn request -> gets CLAUDE.md fallback line!
        let req_dir = FloorLayout::new(&p).spawn_requests();
        std::fs::create_dir_all(&req_dir).unwrap();
        std::fs::write(
            req_dir.join("t1.json"),
            serde_json::json!({
                "objective": "Check rules",
                "cwd": p,
                "name": "agy-temp",
                "provider": "antigravity",
                "model": "m",
                "isolate": false
            })
            .to_string(),
        )
        .unwrap();
        rig.wait("temp brief queued", |r| {
            let v = r.view();
            v.agents.iter().find(|a| a.record.is_temp).is_some_and(|a| {
                Queue::load(&FloorLayout::new(&r.project), &a.record.id)
                    .map(|q| q.items.iter().any(|i| i.kind == QueueKind::Brief))
                    .unwrap_or(false)
            })
        });
        let temp_id = rig
            .view()
            .agents
            .into_iter()
            .find(|a| a.record.is_temp)
            .unwrap()
            .record
            .id;
        let temp_txt = brief_text_of(&p, &temp_id);
        assert!(
            temp_txt.contains("Project rules:") && temp_txt.contains("CLAUDE.md. Read it first."),
            "temp brief should include CLAUDE.md fallback line: {temp_txt}"
        );
    }
}
