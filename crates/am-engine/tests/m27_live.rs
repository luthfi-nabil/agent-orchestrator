//! M27 tester (AMN-178): LIVE AI jobs against the real `claude` CLI and the user's own login.
//!
//! Ignored by default (they spend a little subscription quota on the cheap `haiku-5.5` model).
//! Run one at a time:
//!   `cargo test -p am-engine --test m27_live -- --ignored --test-threads=1 --nocapture`
//! The project folder and `APPDATA` are disposable, so the user's app settings and floors are not
//! touched. The only shared file is `~/.claude.json`, where the engine marks the disposable
//! `ai-jobs` folder as trusted (the normal start of any agent).
//!
//! Criteria: A1.3 A1.4 A1.5 (live), A2 (live), A3.1 A3.2 A3.3 A3.4 (live) of docs/plan-m27.md section 9.

mod common;
use common::{tmp, Rig};

use am_core::workflow::WorkflowTarget;
use am_engine::{
    AiJobEvent, AiJobInput, AiJobKind, AiJobPhase, AiJobRequest, EngineCommand, EngineConfig,
    EngineEvent, PrdAiEvent, PrdEvent, PrdOpenResult, TemplateRef, WorkflowReviewTarget,
    WorkflowRevision,
};
use sha2::Digest;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MODEL: &str = "haiku-5.5";

struct Live {
    r: Rig,
    cursor: usize,
}

fn live() -> Live {
    let appdata = tmp("live-appdata");
    std::env::set_var("APPDATA", &appdata);
    let p = tmp("live-proj");
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    // The lead and the other agents are plain shells; only the AI jobs use the real claude CLI.
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": common::shell_cmd() }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    std::fs::write(
        p.join("AGENTS.md"),
        "# Rules\n- Be nice.\n- Always run the tests before you say done.\n",
    )
    .unwrap();
    let c = EngineConfig {
        tick: Duration::from_millis(100),
        ..EngineConfig::default()
    };
    Live {
        r: Rig::open_with(&p, c),
        cursor: 0,
    }
}

impl Live {
    fn wait_event(
        &mut self,
        job: &str,
        what: &str,
        secs: u64,
        mut pick: impl FnMut(&AiJobEvent) -> bool,
    ) -> AiJobEvent {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            self.r.drain();
            while self.cursor < self.r.events.len() {
                let e = &self.r.events[self.cursor];
                self.cursor += 1;
                if let EngineEvent::AiJob(a) = e {
                    if a.job == job {
                        println!(
                            "[{:>5.1}s] {job}: {:?} step={:?} temp={:?} reason={:?}",
                            t.elapsed().as_secs_f32(),
                            a.phase,
                            a.step,
                            a.temp,
                            a.reason
                        );
                        if pick(a) {
                            return (**a).clone();
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("timed out waiting for {what}");
    }
    fn send(&self, req: AiJobRequest) {
        self.r.h.send(EngineCommand::AiJobStart(Box::new(req)));
    }
    fn wf_request(&self, job: &str) -> AiJobRequest {
        let bytes = std::fs::read(self.r.project.join("AGENTS.md")).unwrap();
        AiJobRequest {
            job: job.into(),
            kind: AiJobKind::WorkflowReview,
            provider: "claude".into(),
            model: MODEL.into(),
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
    fn no_temp_left(&mut self) -> bool {
        self.r
            .view()
            .agents
            .iter()
            .all(|a| !a.record.is_temp || a.record.id == "lead")
    }
}

#[test]
#[ignore = "live: real claude login"]
fn live_workflow_review_to_a_finished_report() {
    let mut l = live();
    l.send(l.wf_request("w1"));
    let done = l.wait_event("w1", "a final phase", 420, |a| {
        matches!(
            a.phase,
            AiJobPhase::Completed | AiJobPhase::Failed | AiJobPhase::Refused
        )
    });
    println!("FINAL {:?} {:?}", done.phase, done.reason);
    assert_eq!(done.phase, AiJobPhase::Completed, "{:?}", done.reason);
    let res = done.result.unwrap();
    println!(
        "REPORT {} bytes, stale={}, warnings={:?}",
        res.markdown.len(),
        res.stale,
        done.warnings
    );
    println!("{}", res.markdown.chars().take(600).collect::<String>());
    assert!(!res.markdown.trim().is_empty());
    assert!(l
        .r
        .project
        .join(".agentmonitor")
        .join("workflow-review.json")
        .is_file());
    std::thread::sleep(Duration::from_secs(6));
    assert!(l.no_temp_left(), "a temp is left");
    // the file stays as written
    assert!(std::fs::read_to_string(l.r.project.join("AGENTS.md"))
        .unwrap()
        .contains("Be nice."));
}

#[test]
#[ignore = "live: real claude login"]
fn live_cancel_a_running_review() {
    let mut l = live();
    l.send(l.wf_request("c1"));
    let run = l.wait_event("c1", "Running with a temp", 120, |a| {
        a.phase == AiJobPhase::Running && a.temp.is_some()
    });
    let temp = run.temp.unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let t = Instant::now();
    l.r.h.send(EngineCommand::AiJobCancel { job: "c1".into() });
    let c = l.wait_event("c1", "Cancelled", 30, |a| a.phase == AiJobPhase::Cancelled);
    println!("CANCELLED after {:?}", t.elapsed());
    assert_eq!(c.phase, AiJobPhase::Cancelled);
    l.r.wait("temp removed", |r| {
        !r.view().agents.iter().any(|a| a.record.id == temp)
    });
    println!("TEMP REMOVED after {:?}", t.elapsed());
    assert!(
        t.elapsed() < Duration::from_secs(5),
        "teardown took {:?}",
        t.elapsed()
    );
}

fn create_prd(l: &mut Live) -> (String, String) {
    l.r.h.send(EngineCommand::PrdCreate {
        title: "Dark mode".into(),
        owner: "me".into(),
        target_milestone: "M27".into(),
        from_template: false,
    });
    l.r.wait("PRD-1 opened", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(e, EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Loaded(x))) if x.meta.id == "PRD-1")
        })
    });
    let x =
        l.r.events
            .iter()
            .find_map(|e| match e {
                EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Loaded(x))) => Some((**x).clone()),
                _ => None,
            })
            .unwrap();
    (x.raw_text, x.hash)
}

#[test]
#[ignore = "live: real claude login"]
fn live_prd_review_to_a_finished_report() {
    let mut l = live();
    let (raw, hash) = create_prd(&mut l);
    let req = AiJobRequest {
        job: "p1".into(),
        kind: AiJobKind::PrdReview,
        provider: "claude".into(),
        model: MODEL.into(),
        input: AiJobInput::Prd {
            id: "PRD-1".into(),
            expect_hash: hash,
            draft: None,
        },
    };
    l.send(req);
    let done = l.wait_event("p1", "a final phase", 420, |a| {
        matches!(
            a.phase,
            AiJobPhase::Completed | AiJobPhase::Failed | AiJobPhase::Refused
        )
    });
    println!("FINAL {:?} {:?}", done.phase, done.reason);
    assert_eq!(done.phase, AiJobPhase::Completed, "{:?}", done.reason);
    let res = done.result.unwrap();
    println!(
        "SAVED AS {:?}; {} bytes; warnings={:?}",
        res.saved_as,
        res.markdown.len(),
        done.warnings
    );
    println!("{}", res.markdown.chars().take(600).collect::<String>());
    let reviews: PathBuf = l.r.h.layout().prd_reviews();
    let n = std::fs::read_dir(&reviews).unwrap().count();
    assert_eq!(n, 1, "one saved review file");
    assert_eq!(
        std::fs::read_to_string(l.r.h.layout().prd_file("PRD-1")).unwrap(),
        raw,
        "the PRD file is unchanged"
    );
}

#[test]
#[ignore = "live: real claude login"]
fn live_prd_generation_writer_then_reviewer_then_accept() {
    let mut l = live();
    let req = AiJobRequest {
        job: "g1".into(),
        kind: AiJobKind::PrdWrite,
        provider: "claude".into(),
        model: MODEL.into(),
        input: AiJobInput::Generate {
            prompt: "A tiny PRD: a dark mode switch in settings. Keep it under 25 lines.".into(),
            template: TemplateRef::BuiltIn,
            reviewer: Some(("claude".into(), MODEL.into())),
            regenerate_of: None,
        },
    };
    l.send(req);
    let mut steps = vec![];
    let done = l.wait_event("g1", "a final phase", 900, |a| {
        if a.phase == AiJobPhase::Running {
            if let Some(s) = &a.step {
                if steps.last() != Some(s) {
                    steps.push(s.clone());
                }
            }
        }
        matches!(
            a.phase,
            AiJobPhase::Completed | AiJobPhase::Failed | AiJobPhase::Refused
        )
    });
    println!("STEPS {steps:?}");
    println!("FINAL {:?} {:?}", done.phase, done.reason);
    assert_eq!(done.phase, AiJobPhase::Completed, "{:?}", done.reason);
    assert_eq!(steps, vec!["writing".to_owned(), "reviewing".to_owned()]);
    let idx = l.r.h.layout().prd_index();
    assert!(
        !idx.exists() || !std::fs::read_to_string(&idx).unwrap().contains("PRD-"),
        "no PRD before Accept"
    );
    let res = done.result.unwrap();
    println!("DRAFT {:?} title={:?}", res.saved_as, res.suggested_title);
    let before = l.r.events.len();
    l.r.h.send(EngineCommand::PrdDraftList);
    let t = Instant::now();
    let draft = loop {
        l.r.drain();
        if let Some(d) = l.r.events[before..].iter().find_map(|e| match e {
            EngineEvent::PrdAi(a) => match &**a {
                PrdAiEvent::Drafts(d) => d.first().cloned(),
                _ => None,
            },
            _ => None,
        }) {
            break d;
        }
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(50));
    };
    println!(
        "DRAFT TEXT:\n{}\nREVIEW: {:?}",
        draft.text,
        draft
            .review
            .as_deref()
            .map(|r| r.chars().take(300).collect::<String>())
    );
    assert!(draft.text.contains("##"));
    let from = l.r.events.len();
    l.r.h.send(EngineCommand::PrdDraftAccept {
        draft: "g1".into(),
        title: draft.suggested_title.clone().unwrap_or("Dark mode".into()),
        owner: "me".into(),
        milestone: "M27".into(),
        text: draft.text.clone(),
    });
    let t = Instant::now();
    loop {
        l.r.drain();
        if l.r.events[from..].iter().any(|e| {
            matches!(e, EngineEvent::PrdAi(a) if matches!(&**a, PrdAiEvent::DraftAccepted { .. }))
        }) {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "no accept");
        std::thread::sleep(Duration::from_millis(50));
    }
    let file = std::fs::read_to_string(l.r.h.layout().prd_file("PRD-1")).unwrap();
    println!("PRD-1 now has {} bytes", file.len());
    for line in draft.text.lines().filter(|x| x.starts_with("##")) {
        assert!(file.contains(line), "heading {line:?} missing in PRD-1");
    }
    assert!(!l.r.h.layout().prd_draft("g1").exists());
}
