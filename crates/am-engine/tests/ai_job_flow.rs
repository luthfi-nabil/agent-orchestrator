//! M27-B1: the AI-job service with a fake temp (no CLI: `start_sessions` is off, the test plays the
//! temp by writing `out.md` and a `done` file into the temp's outbox).
//!
//! Criteria: A1.3 A1.4 A1.5 A1.6 A1.8 A1.10 A1.12 A1.14 (engine side) of docs/plan-m27.md section 9.
//! A1.7 (kill the process), A1.9 (login and limit refusal) run in `ai_job_cli_flow.rs`.

mod common;
use common::{cfg, project, Rig};

use am_core::workflow::WorkflowTarget;
use am_engine::{
    AiJobEvent, AiJobInput, AiJobKind, AiJobPhase, AiJobRequest, EngineCommand, EngineConfig,
    EngineEvent, WorkflowReviewDraft, WorkflowReviewTarget, WorkflowRevision,
};
use sha2::Digest;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn hex(b: &[u8]) -> String {
    format!("{:x}", sha2::Sha256::digest(b))
}

fn config() -> EngineConfig {
    EngineConfig {
        start_sessions: false,
        ..cfg()
    }
}

struct W {
    r: Rig,
    cursor: usize,
}

fn rig_with(settings: serde_json::Value, c: EngineConfig) -> W {
    let p = project();
    let f = p.join(".agentmonitor").join("settings.json");
    let mut s: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    std::fs::write(&f, s.to_string()).unwrap();
    std::fs::write(p.join("AGENTS.md"), "# Rules\nBe nice.\n").unwrap();
    W {
        r: Rig::open_with(&p, c),
        cursor: 0,
    }
}

fn rig() -> W {
    rig_with(serde_json::json!({}), config())
}

impl W {
    fn project(&self) -> PathBuf {
        self.r.project.clone()
    }
    fn agents_rev(&self) -> Vec<WorkflowRevision> {
        let bytes = std::fs::read(self.project().join("AGENTS.md")).unwrap();
        vec![WorkflowRevision {
            target: WorkflowTarget::AgentsMd,
            hash: Some(hex(&bytes)),
            modified: None,
        }]
    }
    fn request(&self, job: &str) -> AiJobRequest {
        AiJobRequest {
            job: job.into(),
            kind: AiJobKind::WorkflowReview,
            provider: "fake".into(),
            model: "m".into(),
            input: AiJobInput::Workflow {
                target: WorkflowReviewTarget::File(WorkflowTarget::AgentsMd),
                expected: self.agents_rev(),
                draft: None,
            },
        }
    }
    fn start(&self, job: &str) {
        self.r
            .h
            .send(EngineCommand::AiJobStart(Box::new(self.request(job))));
    }
    /// The next AiJob event of `job` that `pick` accepts.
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
        panic!(
            "timed out waiting for {what}; events: {:?}",
            self.r
                .events
                .iter()
                .filter_map(|e| match e {
                    EngineEvent::AiJob(a) => Some((a.phase, a.reason.clone())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        );
    }
    fn running(&mut self, job: &str) -> AiJobEvent {
        self.wait_event(job, "Running with a temp", |a| {
            a.phase == AiJobPhase::Running && a.temp.is_some()
        })
    }
    fn job_dir(&self, job: &str) -> PathBuf {
        self.r.h.layout().ai_job(job)
    }
    /// The fake temp finishes: `out.md`, then a `done` file in its outbox.
    fn temp_done(&self, job: &str, temp: &str, out: Option<&str>) {
        if let Some(out) = out {
            std::fs::write(self.job_dir(job).join("out.md"), out).unwrap();
        }
        self.r.send_file(
            temp,
            "done.json",
            serde_json::json!({ "to": "user", "act": "done", "subject": "review ready", "body": "ok" }),
        );
    }
    fn temp_gone(&mut self, temp: &str) {
        let temp = temp.to_owned();
        self.r.wait("temp removed", |r| {
            !r.view().agents.iter().any(|a| a.record.id == temp)
        });
    }
}

#[test]
fn a_valid_report_completes_saves_the_last_report_and_leaves_no_temp() {
    let mut w = rig();
    w.start("j1");
    let run = w.running("j1");
    let temp = run.temp.clone().unwrap();
    // the temp is an ai-job duty temp that counts in the Agents list
    let rec =
        w.r.view()
            .agents
            .iter()
            .find(|a| a.record.id == temp)
            .unwrap()
            .record
            .clone();
    assert!(rec.is_ai_job() && rec.is_temp, "{rec:?}");
    assert_eq!(rec.cwd, w.r.h.layout().ai_jobs());
    assert!(w.job_dir("j1").join("input.md").is_file());
    assert_eq!(
        std::fs::read_to_string(w.job_dir("j1").join("input.md")).unwrap(),
        "# Rules\nBe nice.\n"
    );
    w.temp_done(
        "j1",
        &temp,
        Some("# Review\nLooks fine.\n```workflow-rewrite\n# Rules\nBe kind.\n```\n"),
    );
    let done = w.wait_event("j1", "Completed", |a| a.phase == AiJobPhase::Completed);
    let res = done.result.clone().unwrap();
    assert!(res.markdown.contains("Looks fine."));
    assert_eq!(res.rewrite.as_deref(), Some("# Rules\nBe kind."));
    assert!(!res.stale && done.warnings.is_empty(), "{done:?}");
    // the file on disk is untouched; the report is the last report; the folder is gone
    assert_eq!(
        std::fs::read_to_string(w.project().join("AGENTS.md")).unwrap(),
        "# Rules\nBe nice.\n"
    );
    let saved = std::fs::read_to_string(w.r.h.layout().workflow_review()).unwrap();
    assert!(saved.contains("Looks fine."), "{saved}");
    w.temp_gone(&temp);
    assert!(!w.job_dir("j1").exists());
    // the done reached nobody: no chat post
    let chat = w.r.h.layout().chat_posts();
    let posts = std::fs::read_to_string(chat).unwrap_or_default();
    assert!(!posts.contains("review ready"), "{posts}");
}

#[test]
fn cancel_tears_the_temp_down_and_leaves_none() {
    let mut w = rig();
    w.start("j2");
    let temp = w.running("j2").temp.unwrap();
    w.r.h.send(EngineCommand::AiJobCancel { job: "j2".into() });
    w.wait_event("j2", "Cancelled", |a| a.phase == AiJobPhase::Cancelled);
    w.temp_gone(&temp);
    assert!(!w.job_dir("j2").exists());
}

#[test]
fn a_temp_that_never_reports_times_out() {
    let mut w = rig_with(
        serde_json::json!({}),
        EngineConfig {
            ai_review_timeout: Duration::from_millis(400),
            ..config()
        },
    );
    w.start("j3");
    let temp = w.running("j3").temp.unwrap();
    let f = w.wait_event("j3", "Failed", |a| a.phase == AiJobPhase::Failed);
    assert!(
        f.reason.unwrap().starts_with("Timed out after"),
        "timeout text"
    );
    w.temp_gone(&temp);
}

#[test]
fn a_missing_or_blank_out_md_fails_and_keeps_the_folder_for_the_log() {
    let mut w = rig();
    w.start("j4");
    let temp = w.running("j4").temp.unwrap();
    w.temp_done("j4", &temp, Some("   \n"));
    let f = w.wait_event("j4", "Failed", |a| a.phase == AiJobPhase::Failed);
    assert_eq!(
        f.reason.as_deref(),
        Some("The AI agent ended without a valid report")
    );
    assert!(
        w.job_dir("j4").join("job.json").is_file(),
        "failed job kept 24 h"
    );
}

#[test]
fn a_changed_reviewed_file_warns_marks_the_report_stale_and_is_not_restored() {
    let mut w = rig();
    w.start("j5");
    let temp = w.running("j5").temp.unwrap();
    std::fs::write(w.project().join("AGENTS.md"), "# Rules\nChanged.\n").unwrap();
    w.temp_done(
        "j5",
        &temp,
        Some("# Review\nok\n```workflow-rewrite\nX\n```\n"),
    );
    let done = w.wait_event("j5", "Completed", |a| a.phase == AiJobPhase::Completed);
    let res = done.result.clone().unwrap();
    assert!(res.stale);
    assert!(
        res.rewrite.is_none(),
        "Apply rewrite is not offered on a stale report"
    );
    assert!(
        done.warnings
            .iter()
            .any(|x| x.contains("`AGENTS.md` changed while the job ran")),
        "{done:?}"
    );
    assert_eq!(
        std::fs::read_to_string(w.project().join("AGENTS.md")).unwrap(),
        "# Rules\nChanged.\n"
    );
    assert!(
        !w.r.h.layout().workflow_review().exists(),
        "a stale report is not the last report"
    );
}

#[test]
fn only_one_job_per_kind_and_temps_off_refuses_with_the_reason() {
    let mut w = rig();
    w.start("a");
    w.running("a");
    w.start("b");
    let r = w.wait_event("b", "Refused", |a| a.phase == AiJobPhase::Refused);
    assert_eq!(
        r.reason.as_deref(),
        Some("A workflow review is already running.")
    );
    w.r.h.send(EngineCommand::AiJobCancel { job: "a".into() });
    w.wait_event("a", "Cancelled", |a| a.phase == AiJobPhase::Cancelled);

    w.r.h.send(EngineCommand::SetTemps {
        enabled: false,
        max: 3,
    });
    std::thread::sleep(Duration::from_millis(200));
    w.start("c");
    let r = w.wait_event("c", "Refused", |a| a.phase == AiJobPhase::Refused);
    assert!(
        r.reason.unwrap().contains("Temps are switched off"),
        "reason"
    );
    assert!(
        w.r.view().agents.iter().all(|a| !a.record.is_ai_job()),
        "nothing started"
    );
}

#[test]
fn a_full_cap_waits_starts_by_itself_and_cancel_while_waiting_works() {
    let mut w = rig_with(serde_json::json!({ "maxTemps": 0 }), config());
    w.start("w1");
    let e = w.wait_event("w1", "Waiting", |a| {
        a.phase == AiJobPhase::Waiting && a.reason.is_some()
    });
    assert_eq!(
        e.reason.as_deref(),
        Some("Waiting for a temp slot (0 of 0 in use)")
    );
    assert!(w.r.view().agents.iter().all(|a| !a.record.is_ai_job()));
    // a slot frees up: it starts by itself
    w.r.h.send(EngineCommand::SetTemps {
        enabled: true,
        max: 2,
    });
    let run = w.running("w1");
    w.r.h.send(EngineCommand::AiJobCancel { job: "w1".into() });
    w.wait_event("w1", "Cancelled", |a| a.phase == AiJobPhase::Cancelled);
    w.temp_gone(&run.temp.unwrap());

    w.r.h.send(EngineCommand::SetTemps {
        enabled: true,
        max: 0,
    });
    std::thread::sleep(Duration::from_millis(200));
    w.start("w2");
    w.wait_event("w2", "Waiting", |a| {
        a.phase == AiJobPhase::Waiting && a.reason.is_some()
    });
    w.r.h.send(EngineCommand::AiJobCancel { job: "w2".into() });
    w.wait_event("w2", "Cancelled", |a| a.phase == AiJobPhase::Cancelled);
    assert!(!w.job_dir("w2").exists());
}

#[test]
fn a_draft_review_sends_exactly_the_editor_text() {
    let mut w = rig();
    let saved = w.project().join(".agentmonitor").join("savedconfig.md");
    std::fs::write(&saved, "base text").unwrap();
    let draft_text = "# Draft\nunsaved \u{e9}dits\r\n";
    let req = AiJobRequest {
        job: "d1".into(),
        kind: AiJobKind::WorkflowReview,
        provider: "fake".into(),
        model: "m".into(),
        input: AiJobInput::Workflow {
            target: WorkflowReviewTarget::Draft,
            expected: vec![WorkflowRevision {
                target: WorkflowTarget::SavedConfigMd,
                hash: Some(hex(b"base text")),
                modified: None,
            }],
            draft: Some(WorkflowReviewDraft {
                base: "base text".into(),
                text: draft_text.into(),
            }),
        },
    };
    w.r.h.send(EngineCommand::AiJobStart(Box::new(req)));
    w.running("d1");
    assert_eq!(
        std::fs::read(w.job_dir("d1").join("input.md")).unwrap(),
        draft_text.as_bytes()
    );
    assert_eq!(
        std::fs::read_to_string(w.job_dir("d1").join("context").join("base.md")).unwrap(),
        "base text"
    );
}

#[test]
fn a_changed_source_is_refused_before_anything_starts() {
    let mut w = rig();
    let mut req = w.request("s1");
    if let AiJobInput::Workflow { expected, .. } = &mut req.input {
        expected[0].hash = Some("deadbeef".into());
    }
    w.r.h.send(EngineCommand::AiJobStart(Box::new(req)));
    let r = w.wait_event("s1", "Refused", |a| a.phase == AiJobPhase::Refused);
    assert_eq!(
        r.reason.as_deref(),
        Some("Invalid or changed review source")
    );
    assert!(!w.job_dir("s1").exists());
}

#[test]
fn a_job_left_open_by_a_crash_is_interrupted_and_listed_after_the_restart() {
    let p = project();
    let jobs = am_core::FloorLayout::new(&p).ai_job("old");
    std::fs::create_dir_all(&jobs).unwrap();
    std::fs::write(
        jobs.join("job.json"),
        serde_json::json!({ "job": "old", "kind": "WorkflowReview", "provider": "fake", "model": "m", "phase": "Running" }).to_string(),
    )
    .unwrap();
    let mut r = Rig::open_with(&p, config());
    r.h.send(EngineCommand::AiJobList);
    r.wait("list with the interrupted job", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(e, EngineEvent::AiJobList(l)
            if l.iter().any(|j| j.job == "old" && j.phase == AiJobPhase::Interrupted))
        })
    });
}

#[test]
fn a_done_from_a_temp_that_is_not_a_job_is_not_consumed() {
    let mut w = rig();
    w.r.h
        .send(EngineCommand::CreateAgent(am_core::registry::NewAgent {
            name: "other".into(),
            cwd: w.project(),
            provider: "fake".into(),
            model: "m".into(),
            role: "t".into(),
            goal: "g".into(),
            is_temp: true,
            parent: Some("lead".into()),
            ..Default::default()
        }));
    w.start("n1");
    w.running("n1");
    w.r.wait("other exists", |r| {
        r.view().agents.iter().any(|a| a.record.id == "other")
    });
    w.r.send_file(
        "other",
        "done.json",
        serde_json::json!({ "to": "lead", "act": "done", "subject": "x", "body": "y" }),
    );
    // the job is still running a moment later
    std::thread::sleep(Duration::from_millis(600));
    w.r.drain();
    assert!(!w
        .r
        .events
        .iter()
        .any(|e| matches!(e, EngineEvent::AiJob(a) if a.job == "n1" && a.phase.is_final())));
}

// ---- F-1 (m27-fix2): the app's own AGENTS.md -> CLAUDE.md replicate is not "changed while the job ran" ----

fn without_claude_md(w: &W) {
    for f in ["CLAUDE.md", ".claude/CLAUDE.md"] {
        let _ = std::fs::remove_file(w.project().join(f));
    }
}

fn claude_warning(done: &AiJobEvent) -> bool {
    done.warnings.iter().any(|x| x.contains("CLAUDE.md"))
}

#[test]
fn the_apps_own_replicate_during_a_run_never_warns() {
    let mut w = rig();
    without_claude_md(&w);
    w.start("f1a");
    let temp = w.running("f1a").temp.unwrap();
    // A claude agent joins the floor: the app copies AGENTS.md to the missing CLAUDE.md.
    w.r.create("Bob", "claude");
    let claude_md = w.project().join("CLAUDE.md");
    w.r.wait("the app replicated CLAUDE.md", |_| claude_md.is_file());
    w.temp_done("f1a", &temp, Some("# Review\nok\n"));
    let done = w.wait_event("f1a", "Completed", |a| a.phase == AiJobPhase::Completed);
    assert!(!claude_warning(&done), "{:?}", done.warnings);
    assert!(!done.result.unwrap().stale);
}

#[test]
fn a_real_change_to_the_replicated_file_still_warns() {
    let mut w = rig();
    without_claude_md(&w);
    w.start("f1b");
    let temp = w.running("f1b").temp.unwrap();
    w.r.create("Bob", "claude");
    let claude_md = w.project().join("CLAUDE.md");
    w.r.wait("the app replicated CLAUDE.md", |_| claude_md.is_file());
    std::fs::write(&claude_md, "# Rules\nEdited by the agent.\n").unwrap();
    w.temp_done("f1b", &temp, Some("# Review\nok\n"));
    let done = w.wait_event("f1b", "Completed", |a| a.phase == AiJobPhase::Completed);
    assert!(claude_warning(&done), "{:?}", done.warnings);
}

#[test]
fn a_file_created_by_someone_else_during_the_run_still_warns() {
    let mut w = rig();
    without_claude_md(&w);
    w.start("f1c");
    let temp = w.running("f1c").temp.unwrap();
    std::fs::write(w.project().join("CLAUDE.md"), "# Mine\n").unwrap();
    w.temp_done("f1c", &temp, Some("# Review\nok\n"));
    let done = w.wait_event("f1c", "Completed", |a| a.phase == AiJobPhase::Completed);
    assert!(claude_warning(&done), "{:?}", done.warnings);
}

/// Re-review note: the interrupted job ("Run again") goes only when the new job's own temp has
/// started, so it survives a new job that waits for a slot and is given up, and a restart.
#[test]
fn an_interrupted_job_is_kept_until_the_new_jobs_temp_has_started() {
    let mut w = rig_with(serde_json::json!({ "maxTemps": 0 }), config());
    let old = w.job_dir("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("job.json"),
        serde_json::json!({ "job": "old", "kind": "WorkflowReview", "provider": "fake", "model": "m", "phase": "Interrupted" }).to_string(),
    )
    .unwrap();
    w.start("n1");
    w.wait_event("n1", "Waiting", |a| {
        a.phase == AiJobPhase::Waiting && a.reason.is_some()
    });
    assert!(old.join("job.json").is_file(), "no temp has started yet");
    w.r.h.send(EngineCommand::AiJobCancel { job: "n1".into() });
    w.wait_event("n1", "Cancelled", |a| a.phase == AiJobPhase::Cancelled);
    assert!(old.join("job.json").is_file(), "the new job never started");
    w.r.h.send(EngineCommand::SetTemps {
        enabled: true,
        max: 2,
    });
    w.start("n2");
    let run = w.running("n2");
    assert!(!old.exists(), "replaced by the job that runs");
    w.r.h.send(EngineCommand::AiJobCancel { job: "n2".into() });
    w.wait_event("n2", "Cancelled", |a| a.phase == AiJobPhase::Cancelled);
    w.temp_gone(&run.temp.unwrap());
}
