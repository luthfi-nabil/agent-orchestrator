//! M27 review fixes (AMN-187, docs/review-m27.md): S1, S3, S4, S5, S6, S8 and the job id check,
//! with fake temps (`start_sessions` off) except S3, which needs a real terminal.

mod common;
use common::{cfg, project, Rig};

use am_core::queue::ItemState;
use am_core::workflow::WorkflowTarget;
use am_engine::{
    AiJobEvent, AiJobInput, AiJobKind, AiJobPhase, AiJobRequest, EngineCommand, EngineConfig,
    EngineEvent, HandoffEvent, HandoffTarget, TemplateRef, WorkflowReviewTarget, WorkflowRevision,
};
use sha2::Digest;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn config() -> EngineConfig {
    EngineConfig {
        start_sessions: false,
        ..cfg()
    }
}

fn set_settings(p: &Path, settings: serde_json::Value) {
    let f = p.join(".agentmonitor").join("settings.json");
    let mut s: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    std::fs::write(&f, s.to_string()).unwrap();
}

struct W {
    r: Rig,
    cursor: usize,
}

fn open(p: &Path, c: EngineConfig) -> W {
    W {
        r: Rig::open_with(p, c),
        cursor: 0,
    }
}

fn rig_with(settings: serde_json::Value) -> W {
    let p = project();
    set_settings(&p, settings);
    std::fs::write(p.join("AGENTS.md"), "# Rules\nBe nice.\n").unwrap();
    open(&p, config())
}

fn rig() -> W {
    rig_with(serde_json::json!({}))
}

fn workflow_req(project: &Path, job: &str, provider: &str, model: &str) -> AiJobRequest {
    let bytes = std::fs::read(project.join("AGENTS.md")).unwrap();
    AiJobRequest {
        job: job.into(),
        kind: AiJobKind::WorkflowReview,
        provider: provider.into(),
        model: model.into(),
        input: AiJobInput::Workflow {
            target: WorkflowReviewTarget::File(WorkflowTarget::AgentsMd),
            expected: vec![WorkflowRevision {
                target: WorkflowTarget::AgentsMd,
                hash: Some(format!("{:x}", sha2::Sha256::digest(&bytes))),
                modified: None,
            }],
            draft: None,
        },
    }
}

fn gen_req(job: &str, reviewer: (&str, &str)) -> AiJobRequest {
    AiJobRequest {
        job: job.into(),
        kind: AiJobKind::PrdWrite,
        provider: "fake".into(),
        model: "writer".into(),
        input: AiJobInput::Generate {
            prompt: "A login screen".into(),
            template: TemplateRef::BuiltIn,
            reviewer: Some((reviewer.0.into(), reviewer.1.into())),
            regenerate_of: None,
        },
    }
}

impl W {
    fn send(&self, req: AiJobRequest) {
        self.r.h.send(EngineCommand::AiJobStart(Box::new(req)));
    }
    fn review(&self, job: &str, provider: &str, model: &str) {
        self.send(workflow_req(&self.r.project, job, provider, model));
    }
    fn wait_event(
        &mut self,
        job: &str,
        what: &str,
        pick: impl Fn(&AiJobEvent) -> bool,
    ) -> AiJobEvent {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            self.r.drain();
            while self.cursor < self.r.events.len() {
                let e = &self.r.events[self.cursor];
                self.cursor += 1;
                if let EngineEvent::AiJob(a) = e {
                    if a.job == job && pick(a) {
                        return (**a).clone();
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("timed out waiting for {what}");
    }
    /// The first event of `job` that is Running with a temp, or final.
    fn settled(&mut self, job: &str) -> AiJobEvent {
        self.wait_event(job, "running or final", |a| {
            a.phase.is_final() || (a.phase == AiJobPhase::Running && a.temp.is_some())
        })
    }
    fn job_dir(&self, job: &str) -> PathBuf {
        self.r.h.layout().ai_job(job)
    }
    fn temp_done(&self, job: &str, temp: &str, out: &str) {
        std::fs::write(self.job_dir(job).join("out.md"), out).unwrap();
        self.r.send_file(
            temp,
            "done.json",
            serde_json::json!({ "to": "user", "act": "done", "subject": "ready", "body": "ok" }),
        );
    }
}

/// Switches temps off and waits until the engine has done it (a command and the file scan of a
/// temp's `done` are not ordered).
fn temps_off(w: &mut W) {
    w.r.h.send(EngineCommand::SetTemps {
        enabled: false,
        max: 3,
    });
    w.r.wait("temps switched off", |r| !r.view().settings.temps_enabled);
}

// ---- S1: temps switched off ---------------------------------------------------------------

#[test]
fn a_waiting_job_is_refused_when_temps_are_switched_off() {
    let mut w = rig_with(serde_json::json!({ "maxTemps": 0 }));
    w.review("s1a", "fake", "m");
    w.wait_event("s1a", "Waiting", |a| a.phase == AiJobPhase::Waiting);
    temps_off(&mut w);
    let end = w.wait_event("s1a", "final", |a| a.phase.is_final());
    assert_eq!(end.phase, AiJobPhase::Refused);
    assert!(
        end.reason.unwrap().contains("Temps are switched off"),
        "the reason names the switch"
    );
}

#[test]
fn the_reviewer_step_is_refused_when_temps_were_switched_off_while_the_writer_ran() {
    let mut w = rig();
    w.send(gen_req("s1b", ("fake", "reviewer")));
    let temp = w.settled("s1b").temp.unwrap();
    temps_off(&mut w);
    w.temp_done("s1b", &temp, "# Login\n## Goals\nSign in.\n");
    let end = w.wait_event("s1b", "final", |a| a.phase.is_final());
    assert_eq!(end.phase, AiJobPhase::Refused, "{:?}", end.reason);
    assert!(end.reason.unwrap().contains("Temps are switched off"));
    // the writer's draft is kept
    assert!(w.r.h.layout().prd_draft("s1b").join("draft.md").is_file());
}

// ---- S4: AI temps are app duty ------------------------------------------------------------

#[test]
fn an_ai_temp_triggers_no_replicate_and_is_no_handoff_target_or_source() {
    let mut w = rig();
    let claude_md = w.r.project.join("CLAUDE.md");
    w.review("s4", "claude", "sonnet-5.6");
    let temp = w.settled("s4").temp.expect("running");
    w.r.create("Bob", "fake");
    w.r.wait("bob exists", |r| {
        r.view().agents.iter().any(|a| a.record.id == "bob")
    });
    std::thread::sleep(Duration::from_millis(600));
    assert!(!claude_md.exists(), "an AI temp replicated CLAUDE.md");

    w.r.h.send(EngineCommand::HandoffPreview("bob".into()));
    w.r.wait("preview", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Handoff(HandoffEvent::Preview(_))))
    });
    let preview =
        w.r.events
            .iter()
            .find_map(|e| match e {
                EngineEvent::Handoff(HandoffEvent::Preview(p)) => Some(p.clone()),
                _ => None,
            })
            .unwrap();
    assert!(
        preview.candidates.iter().all(|c| c.id != temp),
        "{:?}",
        preview.candidates
    );

    for (source, target) in [("bob", temp.as_str()), (temp.as_str(), "bob")] {
        let from = w.r.events.len();
        w.r.h.send(EngineCommand::HandoffWorker {
            source: source.into(),
            target: HandoffTarget::Existing(target.into()),
            carry_queue: true,
            carry_cards: true,
            summarize: false,
            note: String::new(),
        });
        w.r.wait("hand-off refused", |r| {
            r.drain();
            r.events[from..]
                .iter()
                .any(|e| matches!(e, EngineEvent::Handoff(HandoffEvent::Failed { .. })))
        });
    }
}

// ---- S5: the reviewer step watches the board ------------------------------------------------

#[test]
fn the_reviewer_step_watches_board_md_and_tasks_json() {
    let mut w = rig();
    std::fs::write(w.r.h.layout().board_md(), "# Plan\n").unwrap();
    w.send(gen_req("s5", ("fake", "reviewer")));
    let writer = w.settled("s5").temp.unwrap();
    w.temp_done("s5", &writer, "# Login\n## Goals\nSign in.\n");
    let review = w.wait_event("s5", "reviewer running", |a| {
        a.kind == AiJobKind::PrdGenerateReview && a.phase == AiJobPhase::Running
    });
    let job: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(w.job_dir("s5").join("job.json")).unwrap())
            .unwrap();
    for f in ["board.md", "tasks.json"] {
        assert!(job["inputHashes"].get(f).is_some(), "{f} unwatched: {job}");
    }
    std::fs::write(
        w.r.h.layout().tasks(),
        r#"{"tasks":[{"title":"new","status":"todo"}]}"#,
    )
    .unwrap();
    w.temp_done("s5", &review.temp.unwrap(), "# Review\nok\n");
    let done = w.wait_event("s5", "Completed", |a| a.phase == AiJobPhase::Completed);
    assert!(
        done.warnings.iter().any(|x| x.contains("tasks.json")),
        "{:?}",
        done.warnings
    );
}

// ---- S6: an interrupted job is gone after Run again -----------------------------------------

#[test]
fn run_again_removes_the_interrupted_job_of_the_same_subject_for_good() {
    let p = project();
    std::fs::write(p.join("AGENTS.md"), "# Rules\n").unwrap();
    for (job, kind) in [("old-wf", "WorkflowReview"), ("old-gen", "PrdWrite")] {
        let dir = p.join(".agentmonitor").join("ai-jobs").join(job);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("job.json"),
            serde_json::json!({ "job": job, "kind": kind, "provider": "fake", "model": "m", "phase": "Running" })
                .to_string(),
        )
        .unwrap();
    }
    let mut w = open(&p, config());
    w.review("again", "fake", "m");
    let temp = w.settled("again").temp.unwrap();
    w.temp_done("again", &temp, "# Review\nok\n");
    w.wait_event("again", "Completed", |a| a.phase == AiJobPhase::Completed);
    w.r.h.send(EngineCommand::Shutdown);
    drop(w);

    let mut w = open(&p, config());
    w.r.h.send(EngineCommand::AiJobList);
    w.r.wait("list", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::AiJobList(_)))
    });
    let ids: Vec<String> =
        w.r.events
            .iter()
            .find_map(|e| match e {
                EngineEvent::AiJobList(l) => Some(l.iter().map(|j| j.job.clone()).collect()),
                _ => None,
            })
            .unwrap();
    assert_eq!(ids, ["old-gen"], "only the job that was not run again");
}

// ---- S7: the saved review knows which PRD text it was about ---------------------------------------

#[test]
fn a_saved_prd_review_keeps_the_hash_of_the_prd_it_reviewed() {
    let mut w = rig();
    w.r.h.send(EngineCommand::PrdCreate {
        title: "Reviewed".into(),
        owner: "me".into(),
        target_milestone: "M27".into(),
        from_template: false,
    });
    let file = w.r.h.layout().prd_file("PRD-1");
    let index = w.r.h.layout().prd_index();
    w.r.wait("PRD-1", |_| file.is_file() && index.is_file());
    let hash = format!("{:x}", sha2::Sha256::digest(std::fs::read(&file).unwrap()));
    w.send(AiJobRequest {
        job: "s7".into(),
        kind: AiJobKind::PrdReview,
        provider: "fake".into(),
        model: "m".into(),
        input: AiJobInput::Prd {
            id: "PRD-1".into(),
            expect_hash: hash.clone(),
            draft: None,
        },
    });
    let temp = w.settled("s7").temp.expect("running");
    w.temp_done("s7", &temp, "# Review\nok\n");
    w.wait_event("s7", "Completed", |a| a.phase == AiJobPhase::Completed);
    w.r.h
        .send(EngineCommand::PrdReviewHistory { id: "PRD-1".into() });
    let items = |r: &Rig| {
        r.events.iter().find_map(|e| match e {
            EngineEvent::PrdAi(a) => match &**a {
                am_engine::PrdAiEvent::ReviewHistory { items, .. } => Some(items.clone()),
                _ => None,
            },
            _ => None,
        })
    };
    w.r.wait("history", |r| {
        r.drain();
        items(r).is_some()
    });
    assert_eq!(items(&w.r).unwrap()[0].prd_hash, hash);
}

// ---- S8 and the job id -------------------------------------------------------------------------

#[test]
fn a_provider_or_model_outside_the_configured_list_is_refused() {
    let mut w = rig();
    for (job, provider, model, needle) in [
        ("p1", "nope", "m", "not a provider"),
        (
            "p2",
            "claude",
            "gemini-4-argon-low",
            "not a Claude Code model",
        ),
        ("p3", "gemini", "made-up-model", "not in the model list"),
    ] {
        w.review(job, provider, model);
        let e = w.settled(job);
        assert_eq!(e.phase, AiJobPhase::Refused, "{job}: {:?}", e.reason);
        assert!(
            e.reason.as_ref().unwrap().contains(needle),
            "{:?}",
            e.reason
        );
    }
    // the reviewer of a generation is checked before the writer starts
    w.send(gen_req("p4", ("gemini", "made-up-model")));
    let e = w.settled("p4");
    assert_eq!(e.phase, AiJobPhase::Refused, "{:?}", e.reason);
    // "default" stays valid
    w.review("p5", "claude", "default");
    assert_eq!(w.settled("p5").phase, AiJobPhase::Running);
}

#[test]
fn a_model_the_user_added_in_the_provider_settings_is_valid() {
    let p = project();
    std::fs::write(p.join("AGENTS.md"), "# Rules\n").unwrap();
    let mut c = config();
    c.provider_settings.insert(
        "gemini".into(),
        am_engine::provider_registry::ProviderSetting {
            models: vec!["my-own-model".into()],
            ..Default::default()
        },
    );
    let mut w = open(&p, c);
    w.review("u1", "gemini", "my-own-model");
    let e = w.settled("u1");
    assert_eq!(e.phase, AiJobPhase::Running, "{:?}", e.reason);
    w.send(gen_req("u2", ("gemini", "gemini-3-pro")));
    let e = w.settled("u2");
    assert_eq!(e.phase, AiJobPhase::Refused, "{:?}", e.reason);
}

#[test]
fn a_job_id_that_is_not_a_safe_name_is_refused() {
    let mut w = rig();
    for id in ["", "..", "../x", "a/b", "a\\b"] {
        w.review(id, "fake", "m");
        let e = w.wait_event(id, "final", |a| a.phase.is_final() || a.temp.is_some());
        assert_eq!(e.phase, AiJobPhase::Refused, "{id:?}");
    }
    assert!(!w.r.h.layout().ai_jobs().join("input.md").exists());
}

// ---- S3: a restored item and a terminal that stays blank ----------------------------------------

/// A floor with agent `ann` on `provider`, whose CLI prints nothing, and one prompt that waited
/// through a restart.
#[cfg(windows)]
fn restored_blank(provider: &str, release: Duration) -> Rig {
    let p = project();
    let script = p.join("silent.cmd");
    std::fs::write(&script, "@echo off\r\nping -n 300 127.0.0.1 >nul\r\n").unwrap();
    let command = format!("cmd.exe /q /c {}", script.display());
    set_settings(
        &p,
        serde_json::json!({ "providerCommands": { "fake": common::shell_cmd(), "custom": command, "silent": command } }),
    );
    let mut r = Rig::open_with(&p, config());
    r.create("ann", provider);
    r.wait("ann exists", |r| {
        r.view().agents.iter().any(|a| a.record.id == "ann")
    });
    r.h.send(EngineCommand::Shutdown);
    drop(r);
    std::fs::write(
        p.join(".agentmonitor/agents/ann/queue.json"),
        serde_json::json!({ "items": [{
            "id": "q-blank", "source": "user", "kind": "prompt", "text": "AFTER_RESTART",
            "state": "queued", "added_at": "2026-12-24T00:00:00.000Z", "delivery": "idle"
        }] })
        .to_string(),
    )
    .unwrap();
    let mut r = Rig::open_with(
        &p,
        EngineConfig {
            blank_release: release,
            ..cfg()
        },
    );
    // The new session's brief goes in first. The silent CLI proves it by `.ack`, painting nothing.
    let code = |r: &mut Rig| {
        r.queue("ann")?
            .items
            .iter()
            .find(|i| i.item.state == ItemState::Delivering)?
            .item
            .code
            .clone()
    };
    r.wait("brief typed", |r| code(r).is_some());
    let ack = code(&mut r).unwrap();
    std::fs::write(p.join(".agentmonitor/agents/ann/.ack"), ack).unwrap();
    r
}

#[cfg(windows)]
fn item(r: &mut Rig) -> Option<am_core::queue::QueueItem> {
    r.queue("ann")?
        .items
        .iter()
        .find(|i| i.item.id == "q-blank")
        .map(|i| i.item.clone())
}

#[cfg(windows)]
fn held_with_reason(r: &mut Rig) -> bool {
    item(r).is_some_and(|i| {
        i.state == ItemState::Queued && i.error.as_deref().is_some_and(|e| e.contains("blank"))
    })
}

#[cfg(windows)]
#[test]
fn a_custom_agents_held_item_says_why_and_goes_in_after_the_blank_time() {
    let mut r = restored_blank("custom", Duration::from_secs(4));
    r.wait("held with a reason", held_with_reason);
    let held_at = Instant::now();
    r.wait("released", |r| {
        item(r).is_some_and(|i| i.state != ItemState::Queued)
    });
    assert!(
        held_at.elapsed() >= Duration::from_secs(3),
        "released early: {:?}",
        held_at.elapsed()
    );
    assert_eq!(item(&mut r).unwrap().error, None);
}

#[cfg(windows)]
#[test]
fn another_providers_item_stays_held_on_a_blank_screen_with_the_reason() {
    let mut r = restored_blank("silent", Duration::from_secs(1));
    r.wait("held with a reason", held_with_reason);
    std::thread::sleep(Duration::from_secs(4));
    assert!(held_with_reason(&mut r), "{:?}", item(&mut r));
}
