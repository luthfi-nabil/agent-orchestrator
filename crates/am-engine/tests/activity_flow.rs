//! Milestone 12 (Feature 20) through the real engine thread: hooks and the file protocol in,
//! `Activity`, `ActivityNew` and `ActivityFound` out. Rules of each record are unit tested in
//! `am-core` and `am-engine::activity`.

mod common;

use am_core::activity::{Detail, Entry, EntryKind};
use am_engine::provider::{
    ClaudeProvider, LaunchCtx, LaunchSpec, MidTurnInput, ProviderError, Telemetry,
};
use am_engine::{EngineCommand, EngineConfig, EngineEvent};
use common::*;
use serde_json::json;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

struct FakeClaude;

impl am_engine::Provider for FakeClaude {
    fn name(&self) -> &str {
        "claude"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        am_engine::GenericProvider {
            name: "claude".into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        true
    }
    fn parse_telemetry(&self, line: &str) -> Option<Telemetry> {
        ClaudeProvider::default().parse_telemetry(line)
    }
    fn clear_text(&self) -> Option<&'static str> {
        Some("/clear")
    }
    fn mid_turn_input(&self) -> MidTurnInput {
        MidTurnInput::Join
    }
}

fn act_cfg(tag: &str) -> EngineConfig {
    let mut c = cfg();
    c.limits_path = Some(tmp(tag).join("limits.json"));
    c.poll_limits = false;
    c.trust_folders = false;
    c.providers = vec![Arc::new(FakeClaude)];
    c
}

fn act_project() -> std::path::PathBuf {
    let p = project();
    let f = p.join(".agentmonitor/settings.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["leadProvider"] = json!("claude");
    v["defaultProvider"] = json!("claude");
    v["providerCommands"]["claude"] = json!(shell_cmd());
    std::fs::write(&f, v.to_string()).unwrap();
    p
}

fn hook(r: &Rig, agent: &str, ev: &str, payload: serde_json::Value) {
    let tele = r.h.layout().agent(agent).telemetry_events();
    std::fs::create_dir_all(tele.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(tele)
        .unwrap();
    writeln!(f, "{}", json!({ "ev": ev, "payload": payload })).unwrap();
}

fn start_claude(r: &mut Rig, name: &str) -> String {
    let id = name.to_ascii_lowercase();
    r.create(name, "claude");
    r.wait("agent running", |r| r.running(&id));
    hook(
        r,
        &id,
        "SessionStart",
        json!({"source": "startup", "model": "m"}),
    );
    hook(r, &id, "UserPromptSubmit", json!({"prompt": "brief"}));
    hook(r, &id, "Stop", json!({}));
    r.wait("agent idle", |r| {
        r.state(&id) == Some(am_core::AgentState::Idle)
    });
    id
}

fn load(r: &mut Rig, agent: &str) -> am_engine::ActivityPage {
    let before = r
        .events
        .iter()
        .filter(|e| matches!(e, EngineEvent::Activity { .. }))
        .count();
    r.h.send(EngineCommand::ActivityLoad {
        agent: agent.into(),
        before: None,
        limit: 0,
    });
    r.wait("activity page", |r| {
        r.drain();
        r.events
            .iter()
            .filter(|e| matches!(e, EngineEvent::Activity { .. }))
            .count()
            > before
    });
    r.events
        .iter()
        .rev()
        .find_map(|e| match e {
            EngineEvent::Activity { agent: a, page } if a == agent => Some(page.clone()),
            _ => None,
        })
        .unwrap()
}

fn new_entries(r: &mut Rig, agent: &str) -> Vec<Entry> {
    r.drain();
    r.events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::ActivityNew { agent: a, entries } if a == agent => Some(entries.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn a_hook_turn_reaches_the_tab_the_page_and_stays_masked() {
    let p = act_project();
    let mut r = Rig::open_with(&p, act_cfg("act1"));
    r.wait("lead", |r| r.running("lead"));
    let ann = start_claude(&mut r, "Ann");
    let first = load(&mut r, &ann);
    assert!(first.on && !first.partial, "a hook provider is full");
    let had = first.entries.len();

    hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(
        &r,
        &ann,
        "PreToolUse",
        json!({"tool_name":"Edit","tool_use_id":"e1","tool_input":{"file_path":"src/x.rs","old_string":"A","new_string":"B"}}),
    );
    hook(
        &r,
        &ann,
        "PostToolUse",
        json!({"tool_name":"Edit","tool_use_id":"e1","tool_response":{}}),
    );
    hook(
        &r,
        &ann,
        "PreToolUse",
        json!({"tool_name":"Bash","tool_use_id":"b1","tool_input":{"command":"deploy --password hunter2"}}),
    );
    hook(
        &r,
        &ann,
        "PostToolUseFailure",
        json!({"tool_name":"Bash","tool_use_id":"b1","error":"exit 2"}),
    );
    hook(&r, &ann, "Stop", json!({}));
    r.wait("closed turn reaches the open tab", |r| {
        new_entries(r, &ann).iter().any(|e| {
            matches!(
                &e.detail,
                Detail::Turn {
                    end: Some(_),
                    tools: 2,
                    failed: 1,
                    files: 1,
                    ..
                }
            )
        })
    });
    let got = new_entries(&mut r, &ann);
    assert!(
        got.iter().any(|e| e.kind == EntryKind::Tool && e.running),
        "a start was sent while running"
    );

    let page = load(&mut r, &ann);
    let _ = had;
    assert_eq!(
        page.entries
            .iter()
            .filter(|e| e.kind == EntryKind::Tool)
            .count(),
        2,
        "{:?}",
        page.entries
    );
    assert!(page
        .entries
        .iter()
        .any(|e| matches!(&e.detail, Detail::Turn { prompt: Some(p), .. } if p == "go")));
    let raw = std::fs::read_to_string(r.h.layout().agent(&ann).activity()).unwrap();
    assert!(!raw.contains("hunter2") && !raw.contains("\"A\""), "{raw}");
    assert!(raw.contains("src/x.rs"));

    // closed tab: nothing more is sent
    r.h.send(EngineCommand::ActivityUnwatch(ann.clone()));
    std::thread::sleep(Duration::from_millis(300));
    let seen = new_entries(&mut r, &ann).len();
    hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "again"}));
    hook(&r, &ann, "Stop", json!({}));
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(
        new_entries(&mut r, &ann).len(),
        seen,
        "no event for an agent nobody watches"
    );
    // but the turn is on disk
    let page = load(&mut r, &ann);
    assert!(page
        .entries
        .iter()
        .any(|e| matches!(&e.detail, Detail::Turn { prompt: Some(p), .. } if p == "again")));
}

#[test]
fn a_provider_without_hooks_is_partial_and_shows_messages() {
    let p = act_project();
    let mut r = Rig::open_with(&p, act_cfg("act2"));
    r.wait("lead", |r| r.running("lead"));
    r.create("Ben", "fake");
    r.settle("ben");
    let page = load(&mut r, "ben");
    assert!(page.partial);
    r.send_file(
        "ben",
        "m.json",
        json!({"to":"lead","act":"inform","subject":"status report","body":"ok","work":"AMN-3"}),
    );
    r.wait("a message entry", |r| {
        load(r, "ben").entries.iter().any(|e| {
            e.kind == EntryKind::MsgOut
                && matches!(&e.detail, Detail::Message { peer: Some(p), subject: Some(s), work: Some(w), .. } if p == "lead" && s == "status report" && w == "AMN-3")
        })
    });
    r.wait("the receiver has it too", |r| {
        load(r, "lead").entries.iter().any(|e| {
            e.kind == EntryKind::MsgIn
                && matches!(&e.detail, Detail::Message { peer: Some(p), .. } if p == "ben")
        })
    });
    // a refused message shows on the sender with the reason
    r.send_file(
        "ben",
        "bad.json",
        json!({"to":"nobody-here","act":"inform","subject":"x","body":"y"}),
    );
    r.wait("refused message", |r| {
        load(r, "ben").entries.iter().any(|e| {
            matches!(
                &e.detail,
                Detail::Message {
                    failed: Some(_),
                    ..
                }
            )
        })
    });
}

#[test]
fn the_switch_stops_writing_and_turning_it_on_marks_a_gap() {
    let p = act_project();
    let mut r = Rig::open_with(&p, act_cfg("act3"));
    r.wait("lead", |r| r.running("lead"));
    let ann = start_claude(&mut r, "Ann");
    r.h.send(EngineCommand::SetActivity(false));
    std::thread::sleep(Duration::from_millis(200));
    let before = load(&mut r, &ann);
    assert!(!before.on);
    hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "while off"}));
    hook(&r, &ann, "Stop", json!({}));
    r.wait("idle", |r| r.state(&ann) == Some(am_core::AgentState::Idle));
    std::thread::sleep(Duration::from_millis(400));
    let off = load(&mut r, &ann);
    assert_eq!(
        off.entries.len(),
        before.entries.len(),
        "nothing written while off"
    );
    let saved = std::fs::read_to_string(p.join(".agentmonitor/settings.json")).unwrap();
    assert!(saved.contains("\"activityOn\": false"), "{saved}");

    r.h.send(EngineCommand::SetActivity(true));
    std::thread::sleep(Duration::from_millis(100));
    hook(&r, &ann, "UserPromptSubmit", json!({"prompt": "back on"}));
    hook(&r, &ann, "Stop", json!({}));
    r.wait("gap and turn", |r| {
        let e = load(r, &ann).entries;
        e.iter()
            .any(|x| matches!(&x.detail, Detail::Gap { why: Some(w), .. } if w == "off"))
            && e.iter().any(
                |x| matches!(&x.detail, Detail::Turn { prompt: Some(p), .. } if p == "back on"),
            )
    });
    assert!(!load(&mut r, &ann)
        .entries
        .iter()
        .any(|x| matches!(&x.detail, Detail::Turn { prompt: Some(p), .. } if p == "while off")));
}

#[test]
fn a_search_is_answered_on_a_helper_thread() {
    let p = act_project();
    let mut r = Rig::open_with(&p, act_cfg("act4"));
    r.wait("lead", |r| r.running("lead"));
    let ann = start_claude(&mut r, "Ann");
    hook(
        &r,
        &ann,
        "UserPromptSubmit",
        json!({"prompt": "find the needle-xyz"}),
    );
    hook(
        &r,
        &ann,
        "PreToolUse",
        json!({"tool_name":"Grep","tool_use_id":"g","tool_input":{"pattern":"needle-xyz"}}),
    );
    hook(
        &r,
        &ann,
        "PostToolUse",
        json!({"tool_name":"Grep","tool_use_id":"g","tool_response":{}}),
    );
    hook(&r, &ann, "Stop", json!({}));
    r.wait("written", |r| {
        load(r, &ann)
            .entries
            .iter()
            .any(|e| e.kind == EntryKind::Tool && !e.running)
    });
    r.h.send(EngineCommand::ActivitySearch {
        agent: ann.clone(),
        text: "NEEDLE-xyz".into(),
        kinds: vec![],
        failed_only: false,
        limit: 0,
    });
    r.wait("found", |r| {
        r.drain();
        r.events.iter().any(|e| matches!(e, EngineEvent::ActivityFound { query, entries, more: false, .. } if query == "NEEDLE-xyz" && entries.len() == 2))
    });
    // a kind filter and a miss
    r.h.send(EngineCommand::ActivitySearch {
        agent: ann.clone(),
        text: "needle".into(),
        kinds: vec![EntryKind::Tool],
        failed_only: false,
        limit: 0,
    });
    r.wait("tool only", |r| {
        r.drain();
        r.events.iter().any(|e| matches!(e, EngineEvent::ActivityFound { query, entries, .. } if query == "needle" && entries.len() == 1))
    });
}

#[test]
fn a_telemetry_file_over_20_mb_is_renamed_at_the_next_start_and_the_agent_works_as_before() {
    let p = act_project();
    let mut r = Rig::open_with(&p, act_cfg("act5"));
    r.wait("lead", |r| r.running("lead"));
    let ann = start_claude(&mut r, "Ann");
    let layout = r.h.layout().agent(&ann);
    // pad the raw file past the cap with valid lines (a status line each)
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(layout.telemetry_events())
            .unwrap();
        let line = format!(
            "{}\n",
            json!({"ev":"Other","payload":{"pad":"x".repeat(1000)}})
        );
        for _ in 0..21_000 {
            f.write_all(line.as_bytes()).unwrap();
        }
    }
    assert!(std::fs::metadata(layout.telemetry_events()).unwrap().len() > 20 * 1024 * 1024);
    r.h.send(EngineCommand::RestartAgent(ann.clone()));
    r.wait("renamed", |_| layout.telemetry_events_old().exists());
    assert!(
        std::fs::metadata(layout.telemetry_events_old())
            .unwrap()
            .len()
            > 20 * 1024 * 1024
    );
    // the new session has started (its spawn is in the timeline) before hooks are fed to it
    r.wait("restarted", |r| {
        load(r, &ann)
            .entries
            .iter()
            .filter(|e| matches!(&e.detail, Detail::Session { what: Some(w), .. } if w == "start" || w == "resume"))
            .count()
            >= 2
    });
    // state still follows the hooks, the breaker and board scan read the new file
    hook(
        &r,
        &ann,
        "SessionStart",
        json!({"source": "startup", "model": "m"}),
    );
    hook(
        &r,
        &ann,
        "UserPromptSubmit",
        json!({"prompt": "after the cap"}),
    );
    r.wait("active", |r| {
        r.state(&ann) == Some(am_core::AgentState::Active)
    });
    hook(&r, &ann, "Stop", json!({}));
    r.wait("idle", |r| r.state(&ann) == Some(am_core::AgentState::Idle));
    std::thread::sleep(Duration::from_millis(500));
    let page = load(&mut r, &ann);
    assert!(
        page.entries.iter().any(
            |e| matches!(&e.detail, Detail::Turn { prompt: Some(p), .. } if p == "after the cap")
        ),
        "{:#?}",
        page.entries
    );
    // (the restart brief of this fake CLI may time out: that is not what is under test)
    let errs = r.errors();
    assert!(
        errs.iter()
            .all(|e| !e.contains("activity") && !e.contains("telemetry")),
        "{errs:?}"
    );
}
