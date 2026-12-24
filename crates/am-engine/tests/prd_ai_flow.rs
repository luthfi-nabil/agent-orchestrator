//! M27-B3: PRD review and AI-assisted PRD generation (engine side) with a fake temp.
//!
//! Criteria: A2.2 A2.3 A2.4 A2.5 (the file stays unchanged) A3.2 A3.3 A3.4 A3.5 (discard) A3.6
//! A3.7 A3.8 of docs/plan-m27.md section 9. `TemplateRef::Custom` (machine-wide template store)
//! runs in `prd_ai_custom_template.rs`.

mod common;
use common::{cfg, project, Rig};

use am_engine::{
    AiJobEvent, AiJobInput, AiJobKind, AiJobPhase, AiJobRequest, EngineCommand, EngineConfig,
    EngineEvent, PrdAiEvent, PrdDraftView, PrdEvent, PrdOpenResult, TemplateRef,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct W {
    r: Rig,
    cursor: usize,
}

fn rig() -> W {
    let p = project();
    W {
        r: Rig::open_with(
            &p,
            EngineConfig {
                start_sessions: false,
                prd_scan_every: Duration::from_millis(80),
                ..cfg()
            },
        ),
        cursor: 0,
    }
}

impl W {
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
    fn running(&mut self, job: &str, step: Option<&str>) -> AiJobEvent {
        let step = step.map(str::to_owned);
        self.wait_event(job, "Running with a temp", move |a| {
            a.phase == AiJobPhase::Running && a.temp.is_some() && (step.is_none() || a.step == step)
        })
    }
    fn dir(&self, job: &str) -> PathBuf {
        self.r.h.layout().ai_job(job)
    }
    fn temp_done(&self, job: &str, temp: &str, out: Option<&str>) {
        if let Some(out) = out {
            std::fs::write(self.dir(job).join("out.md"), out).unwrap();
        }
        self.r.send_file(
            temp,
            "done.json",
            serde_json::json!({ "to": "user", "act": "done", "subject": "ready", "body": "ok" }),
        );
    }
    /// Creates PRD-1 and returns its raw text and hash.
    fn create_prd(&mut self) -> (String, String) {
        self.r.h.send(EngineCommand::PrdCreate {
            title: "Reviewed".into(),
            owner: "me".into(),
            target_milestone: "M27".into(),
            from_template: false,
        });
        self.r.wait("PRD-1 opened", |r| {
            r.drain();
            r.events.iter().any(|e| {
                matches!(e, EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Loaded(l))) if l.meta.id == "PRD-1")
            })
        });
        let l = self
            .r
            .events
            .iter()
            .find_map(|e| match e {
                EngineEvent::Prd(PrdEvent::Opened(PrdOpenResult::Loaded(l))) => Some((**l).clone()),
                _ => None,
            })
            .unwrap();
        (l.raw_text, l.hash)
    }
    fn review_req(&self, job: &str, hash: &str, draft: Option<&str>) -> AiJobRequest {
        AiJobRequest {
            job: job.into(),
            kind: AiJobKind::PrdReview,
            provider: "fake".into(),
            model: "m".into(),
            input: AiJobInput::Prd {
                id: "PRD-1".into(),
                expect_hash: hash.into(),
                draft: draft.map(str::to_owned),
            },
        }
    }
    fn gen_req(&self, job: &str, reviewer: bool, regenerate_of: Option<&str>) -> AiJobRequest {
        AiJobRequest {
            job: job.into(),
            kind: AiJobKind::PrdWrite,
            provider: "fake".into(),
            model: "writer".into(),
            input: AiJobInput::Generate {
                prompt: "A login screen with SSO".into(),
                template: TemplateRef::BuiltIn,
                reviewer: reviewer.then(|| ("fake".to_owned(), "reviewer".to_owned())),
                regenerate_of: regenerate_of.map(str::to_owned),
            },
        }
    }
    fn send(&self, req: AiJobRequest) {
        self.r.h.send(EngineCommand::AiJobStart(Box::new(req)));
    }
    fn drafts(&mut self) -> Vec<PrdDraftView> {
        let before = self.r.events.len();
        self.r.h.send(EngineCommand::PrdDraftList);
        let t = Instant::now();
        loop {
            self.r.drain();
            if let Some(d) = self.r.events[before..].iter().find_map(|e| match e {
                EngineEvent::PrdAi(a) => match &**a {
                    PrdAiEvent::Drafts(d) => Some(d.clone()),
                    _ => None,
                },
                _ => None,
            }) {
                return d;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "no drafts event");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn prd_ai(&mut self, from: usize, pick: impl Fn(&PrdAiEvent) -> bool) -> PrdAiEvent {
        let t = Instant::now();
        loop {
            self.r.drain();
            if let Some(a) = self.r.events[from..].iter().find_map(|e| match e {
                EngineEvent::PrdAi(a) if pick(a) => Some((**a).clone()),
                _ => None,
            }) {
                return a;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "no PrdAi event");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn a_review_of_the_saved_prd_is_saved_listed_and_opens_and_leaves_the_prd_alone() {
    let mut w = rig();
    let (raw, hash) = w.create_prd();
    w.send(w.review_req("r1", &hash, None));
    let run = w.running("r1", None);
    assert_eq!(
        std::fs::read_to_string(w.dir("r1").join("input.md")).unwrap(),
        raw
    );
    assert!(
        w.dir("r1").join("context").join("board.md").exists()
            || !w.r.h.layout().board_md().exists()
    );
    let temp = run.temp.unwrap();
    let report = "# Review\n## Gaps\nnone\n```prd-rewrite\n# PRD-1: Reviewed\n## New\n```\n";
    w.temp_done("r1", &temp, Some(report));
    let done = w.wait_event("r1", "Completed", |a| a.phase == AiJobPhase::Completed);
    let res = done.result.unwrap();
    assert_eq!(res.rewrite.as_deref(), Some("# PRD-1: Reviewed\n## New"));
    let name = res.saved_as.unwrap();
    assert!(
        name.starts_with("PRD-1-") && name.ends_with(".md"),
        "{name}"
    );
    assert!(w.r.h.layout().prd_reviews().join(&name).is_file());
    assert_eq!(
        std::fs::read_to_string(w.r.h.layout().prd_file("PRD-1")).unwrap(),
        raw
    );

    let from = w.r.events.len();
    w.r.h
        .send(EngineCommand::PrdReviewHistory { id: "PRD-1".into() });
    let PrdAiEvent::ReviewHistory { items, .. } =
        w.prd_ai(from, |a| matches!(a, PrdAiEvent::ReviewHistory { .. }))
    else {
        unreachable!()
    };
    assert_eq!(items.len(), 1);
    assert_eq!(
        (
            items[0].provider.as_str(),
            items[0].model.as_str(),
            items[0].stale
        ),
        ("fake", "m", false)
    );
    let from = w.r.events.len();
    w.r.h.send(EngineCommand::PrdReviewOpen {
        id: "PRD-1".into(),
        name: name.clone(),
    });
    let PrdAiEvent::ReviewText { markdown, .. } =
        w.prd_ai(from, |a| matches!(a, PrdAiEvent::ReviewText { .. }))
    else {
        unreachable!()
    };
    assert_eq!(markdown, report);
    // a path in the name is refused
    let from = w.r.events.len();
    w.r.h.send(EngineCommand::PrdReviewOpen {
        id: "PRD-1".into(),
        name: "..\\..\\x.md".into(),
    });
    w.prd_ai(from, |a| matches!(a, PrdAiEvent::Refused { .. }));
}

#[test]
fn an_unsaved_draft_is_reviewed_exactly_and_a_changed_prd_is_refused() {
    let mut w = rig();
    let (_, hash) = w.create_prd();
    let draft = "# PRD-1: Reviewed\r\n\r\n## My unsaved edit\r\n";
    w.send(w.review_req("d1", &hash, Some(draft)));
    w.running("d1", None);
    assert_eq!(
        std::fs::read(w.dir("d1").join("input.md")).unwrap(),
        draft.as_bytes()
    );
    w.r.h.send(EngineCommand::AiJobCancel { job: "d1".into() });
    w.wait_event("d1", "Cancelled", |a| a.phase == AiJobPhase::Cancelled);

    w.send(w.review_req("d2", "0000", None));
    let r = w.wait_event("d2", "Refused", |a| a.phase == AiJobPhase::Refused);
    assert!(r.reason.unwrap().contains("changed on disk"));
    assert!(!w.dir("d2").exists());
}

#[test]
fn a_stale_review_is_saved_marked_stale_without_a_rewrite() {
    let mut w = rig();
    let (raw, hash) = w.create_prd();
    w.send(w.review_req("s1", &hash, None));
    let temp = w.running("s1", None).temp.unwrap();
    std::fs::write(
        w.r.h.layout().prd_file("PRD-1"),
        format!("{raw}\nedited elsewhere\n"),
    )
    .unwrap();
    w.temp_done("s1", &temp, Some("# R\n```prd-rewrite\nX\n```\n"));
    let done = w.wait_event("s1", "Completed", |a| a.phase == AiJobPhase::Completed);
    let res = done.result.clone().unwrap();
    assert!(res.stale && res.rewrite.is_none());
    assert!(
        done.warnings.iter().any(|x| x.contains("PRD-1.md")),
        "{done:?}"
    );
    let from = w.r.events.len();
    w.r.h
        .send(EngineCommand::PrdReviewHistory { id: "PRD-1".into() });
    let PrdAiEvent::ReviewHistory { items, .. } =
        w.prd_ai(from, |a| matches!(a, PrdAiEvent::ReviewHistory { .. }))
    else {
        unreachable!()
    };
    assert!(items[0].stale);
}

#[test]
fn only_the_newest_ten_reviews_are_kept_and_a_second_review_is_refused_while_one_runs() {
    let mut w = rig();
    let (_, hash) = w.create_prd();
    for i in 0..12 {
        let job = format!("k{i}");
        w.send(w.review_req(&job, &hash, None));
        let temp = w.running(&job, None).temp.unwrap();
        if i == 0 {
            w.send(w.review_req("second", &hash, None));
            let r = w.wait_event("second", "Refused", |a| a.phase == AiJobPhase::Refused);
            assert_eq!(
                r.reason.as_deref(),
                Some("A PRD review is already running.")
            );
        }
        w.temp_done(&job, &temp, Some("# R\nok"));
        w.wait_event(&job, "Completed", |a| a.phase == AiJobPhase::Completed);
    }
    let n = std::fs::read_dir(w.r.h.layout().prd_reviews())
        .unwrap()
        .count();
    assert_eq!(n, 10);
}

#[test]
fn a_workflow_review_and_a_prd_review_can_run_side_by_side() {
    let mut w = rig();
    let (_, hash) = w.create_prd();
    std::fs::write(w.r.project.join("AGENTS.md"), "# Rules\n").unwrap();
    w.send(w.review_req("p", &hash, None));
    w.running("p", None);
    let rev = am_engine::WorkflowRevision {
        target: am_core::workflow::WorkflowTarget::AgentsMd,
        hash: Some(sha_hex(b"# Rules\n")),
        modified: None,
    };
    w.send(AiJobRequest {
        job: "wf".into(),
        kind: AiJobKind::WorkflowReview,
        provider: "fake".into(),
        model: "m".into(),
        input: AiJobInput::Workflow {
            target: am_engine::WorkflowReviewTarget::File(
                am_core::workflow::WorkflowTarget::AgentsMd,
            ),
            expected: vec![rev],
            draft: None,
        },
    });
    w.running("wf", None);
}

fn sha_hex(b: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(b))
}

const WRITTEN: &str =
    "# Login with SSO\n## Goals\nSign in fast.\n### Acceptance\n- works\n## Open Questions\nnone\n";

#[test]
fn generation_runs_writer_then_reviewer_saves_a_draft_and_accept_creates_the_prd() {
    let mut w = rig();
    w.send(w.gen_req("g1", true, None));
    let writer = w.running("g1", Some("writing"));
    assert_eq!(writer.model, "writer");
    assert_eq!(
        std::fs::read_to_string(w.dir("g1").join("input.md")).unwrap(),
        "A login screen with SSO"
    );
    assert!(w.dir("g1").join("context").join("template.md").is_file());
    w.temp_done("g1", &writer.temp.clone().unwrap(), Some(WRITTEN));
    // the draft exists already while the reviewer runs
    let reviewer = w.running("g1", Some("reviewing"));
    assert_eq!(reviewer.model, "reviewer");
    assert_ne!(reviewer.temp, writer.temp, "a second temp");
    assert_eq!(
        std::fs::read_to_string(w.dir("g1").join("input.md")).unwrap(),
        "## Goals\nSign in fast.\n### Acceptance\n- works\n## Open Questions\nnone\n"
    );
    assert_eq!(w.drafts().len(), 1);
    w.temp_done(
        "g1",
        &reviewer.temp.unwrap(),
        Some("# Review\nGood\n```prd-rewrite\n## Goals\nBetter.\n```\n"),
    );
    let done = w.wait_event("g1", "Completed", |a| a.phase == AiJobPhase::Completed);
    let res = done.result.unwrap();
    assert_eq!(res.saved_as.as_deref(), Some("g1"));
    assert_eq!(res.suggested_title.as_deref(), Some("Login with SSO"));
    assert!(
        !w.r.h.layout().prd_index().exists()
            || !std::fs::read_to_string(w.r.h.layout().prd_index())
                .unwrap()
                .contains("PRD-")
    );

    let drafts = w.drafts();
    assert_eq!(drafts.len(), 1);
    let d = &drafts[0];
    assert_eq!(d.suggested_title.as_deref(), Some("Login with SSO"));
    assert!(d.text.starts_with("## Goals") && d.text.contains("### Acceptance"));
    assert!(d.review.as_deref().unwrap().contains("Good"));
    assert_eq!(d.rewrite.as_deref(), Some("## Goals\nBetter."));
    assert_eq!(d.writer.1, "writer");
    assert_eq!(d.reviewer.as_ref().unwrap().1, "reviewer");

    // Accept: the next PRD-N with this body; the draft is gone
    let from = w.r.events.len();
    w.r.h.send(EngineCommand::PrdDraftAccept {
        draft: "g1".into(),
        title: "Login with SSO".into(),
        owner: "me".into(),
        milestone: "M27".into(),
        text: d.text.clone(),
    });
    let PrdAiEvent::DraftAccepted { prd_id, .. } =
        w.prd_ai(from, |a| matches!(a, PrdAiEvent::DraftAccepted { .. }))
    else {
        unreachable!()
    };
    assert_eq!(prd_id, "PRD-1");
    let file = std::fs::read_to_string(w.r.h.layout().prd_file("PRD-1")).unwrap();
    assert!(
        file.contains("## Goals") && file.contains("### Acceptance"),
        "{file}"
    );
    assert!(!w.r.h.layout().prd_draft("g1").exists());
    assert!(w.drafts().is_empty());
}

#[test]
fn a_writer_failure_leaves_no_draft_and_no_prd() {
    let mut w = rig();
    w.send(w.gen_req("f1", true, None));
    let t = w.running("f1", Some("writing")).temp.unwrap();
    w.temp_done("f1", &t, None);
    let f = w.wait_event("f1", "Failed", |a| a.phase == AiJobPhase::Failed);
    assert_eq!(
        f.reason.as_deref(),
        Some("The AI agent ended without a valid report")
    );
    assert!(w.drafts().is_empty());
    assert!(!w.r.h.layout().prd_file("PRD-1").exists());
}

#[test]
fn without_a_reviewer_the_writer_alone_makes_the_draft_and_regenerate_keeps_the_old_one() {
    let mut w = rig();
    w.send(w.gen_req("n1", false, None));
    let t = w.running("n1", Some("writing")).temp.unwrap();
    w.temp_done("n1", &t, Some(WRITTEN));
    let done = w.wait_event("n1", "Completed", |a| a.phase == AiJobPhase::Completed);
    assert!(done.result.unwrap().rewrite.is_none());
    // regenerate: the old preview stays until the user decides
    w.send(w.gen_req("n2", false, Some("n1")));
    let t = w.running("n2", Some("writing")).temp.unwrap();
    assert_eq!(w.drafts().len(), 1);
    w.temp_done("n2", &t, Some("# Second\n## Goals\nAgain.\n"));
    w.wait_event("n2", "Completed", |a| a.phase == AiJobPhase::Completed);
    let ids: Vec<String> = w.drafts().into_iter().map(|d| d.draft).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&"n1".into()) && ids.contains(&"n2".into()));
    // discard removes the folder
    let from = w.r.events.len();
    w.r.h
        .send(EngineCommand::PrdDraftDiscard { draft: "n1".into() });
    w.prd_ai(from, |a| matches!(a, PrdAiEvent::DraftDiscarded { .. }));
    assert!(!w.r.h.layout().prd_draft("n1").exists());
    // a regenerate of a draft that is gone is refused
    w.send(w.gen_req("n3", false, Some("n1")));
    w.wait_event("n3", "Refused", |a| a.phase == AiJobPhase::Refused);
}

#[test]
fn drafts_survive_a_restart_and_only_the_newest_ten_are_kept() {
    let mut w = rig();
    for i in 0..11 {
        let job = format!("t{i}");
        w.send(w.gen_req(&job, false, None));
        let t = w.running(&job, Some("writing")).temp.unwrap();
        w.temp_done(&job, &t, Some(WRITTEN));
        w.wait_event(&job, "Completed", |a| a.phase == AiJobPhase::Completed);
        std::thread::sleep(Duration::from_millis(5));
    }
    let ids: Vec<String> = w.drafts().into_iter().map(|d| d.draft).collect();
    assert_eq!(ids.len(), 10);
    assert!(!ids.contains(&"t0".to_owned()), "the oldest went: {ids:?}");
    let project = w.r.project.clone();
    drop(w);
    let mut again = W {
        r: Rig::open_with(
            &project,
            EngineConfig {
                start_sessions: false,
                ..cfg()
            },
        ),
        cursor: 0,
    };
    assert_eq!(again.drafts().len(), 10);
}
