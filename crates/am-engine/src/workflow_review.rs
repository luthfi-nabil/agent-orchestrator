//! Workflow review through an AI job (M26b B3-B5, rebuilt for M27 B2, plan-m27.md 1.6).
//!
//! The review runs in a temp started by `ai_job.rs` (`AiJobStart`); this file builds the job's input
//! from the workflow files, checks it against what the UI saw, saves the last report and answers
//! `WorkflowReviewLast`. The old start/cancel commands, runner and worker thread are gone.
use crate::api::*;
use crate::floor::Floor;
use crate::workflow::{drift, scan_project_paths, sha256_hex};
use am_core::workflow::MAX_FILE_BYTES;
use std::io::Read;

fn revisions_match(expected: &[WorkflowRevision], actual: &[WorkflowRevision]) -> bool {
    expected.len() == actual.len()
        && actual.iter().all(|a| {
            expected
                .iter()
                .any(|e| e.target == a.target && e.hash == a.hash)
        })
}

type JobInput = (
    Vec<WorkflowRevision>,
    String,
    Vec<(String, Vec<u8>)>,
    Option<String>,
);

/// The input of an AI-job review (M27): `input.md` is exactly the text under review (the editor
/// draft for a draft, the file for a file, the target's text for a drift pair); the other side of
/// a comparison goes to `context/`.
fn job_input(
    root: &std::path::Path,
    target: WorkflowReviewTarget,
    draft: Option<WorkflowReviewDraft>,
) -> Result<JobInput, String> {
    let scanned = scan_project_paths(root);
    let read = |t| drift::candidate(root, &scanned, t);
    let master = WorkflowTarget::SavedConfigMd;
    let (revisions, text, context, draft_hash) = match target {
        WorkflowReviewTarget::File(t) => {
            let (revision, text) = read(t)?;
            if revision.hash.is_none() || draft.is_some() {
                return Err("Invalid file review".into());
            }
            (vec![revision], text, Vec::new(), None)
        }
        WorkflowReviewTarget::Draft => {
            let (revision, base) = read(master)?;
            let draft = draft.ok_or("Missing review draft")?;
            if revision.hash.is_none()
                || draft.base != base
                || draft.text.len() as u64 > MAX_FILE_BYTES
            {
                return Err("Draft base changed or draft exceeds limit".into());
            }
            let hash = sha256_hex(draft.text.as_bytes());
            (
                vec![revision],
                draft.text,
                vec![("base.md".to_owned(), base.into_bytes())],
                Some(hash),
            )
        }
        WorkflowReviewTarget::Drift(t) => {
            if t == master || draft.is_some() {
                return Err("Invalid drift review".into());
            }
            let (a, old) = read(master)?;
            let (b, new) = read(t)?;
            if a.hash.is_none() || b.hash.is_none() {
                return Err("Missing drift source".into());
            }
            (
                vec![a, b],
                new,
                vec![("master.md".to_owned(), old.into_bytes())],
                None,
            )
        }
    };
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err("Review input exceeds limit".into());
    }
    Ok((revisions, text, context, draft_hash))
}

/// The bundle of a workflow review job (plan 1.6, 1.5): input rebuilt and checked by the engine.
pub(crate) fn job_bundle(
    floor: &Floor,
    target: WorkflowReviewTarget,
    expected: &[WorkflowRevision],
    draft: Option<WorkflowReviewDraft>,
) -> Result<crate::ai_job::Bundle, String> {
    let root = floor.layout.project();
    let (revisions, input_md, context, draft_hash) = job_input(root, target, draft)?;
    if !revisions_match(expected, &revisions) {
        return Err("Invalid or changed review source".into());
    }
    let reviewed: Vec<WorkflowTarget> = revisions.iter().map(|r| r.target).collect();
    let watch = [
        WorkflowTarget::SavedConfigMd,
        WorkflowTarget::AgentsMd,
        WorkflowTarget::ClaudeMd,
        WorkflowTarget::DotClaudeMd,
    ]
    .into_iter()
    .map(|t| crate::ai_job::Watch {
        // The label keys the hash table: `CLAUDE.md` and `.claude/CLAUDE.md` must not share one.
        label: if t == WorkflowTarget::DotClaudeMd {
            t.default_name().to_owned()
        } else {
            t.default_name().rsplit('/').next().unwrap_or("").to_owned()
        },
        path: root.join(t.default_name()),
        reviewed: reviewed.contains(&t),
    })
    .collect();
    Ok(crate::ai_job::Bundle {
        input_md,
        context,
        watch,
        ctx: crate::ai_job::JobCtx::Workflow {
            target,
            revisions,
            draft_hash,
        },
    })
}

/// A valid `out.md` of a workflow review: saves the last report (`workflow-review.json`) and
/// returns the result. A stale report is shown but not saved as the last good one.
pub(crate) fn job_finish(
    floor: &mut Floor,
    job: &mut crate::ai_job::JobRun,
    mut result: AiJobResult,
) -> Result<crate::ai_job::Finish, String> {
    if let crate::ai_job::JobCtx::Workflow {
        target,
        revisions,
        draft_hash,
    } = job.ctx.clone()
    {
        if result.stale {
            result.rewrite = result.rewrite.take().filter(|_| false);
        } else {
            let report = WorkflowReviewReport {
                target,
                expected_hashes: revisions,
                draft_hash,
                provider: job.provider.clone(),
                model: job.model.clone(),
                time: am_core::fsutil::now_iso(),
                markdown: result.markdown.clone(),
            };
            let path = floor.layout.workflow_review();
            drift::safe_metadata(&floor.layout.floor())?;
            if path.exists() {
                drift::safe_metadata(&path)?;
            }
            am_core::fsutil::atomic_write_json(&path, &report)
                .map_err(|_| "Could not persist review report".to_owned())?;
        }
    }
    Ok(crate::ai_job::Finish::Done(result))
}

impl Floor {
    pub(crate) fn workflow_review_last(&self) {
        let path = self.layout.workflow_review();
        let result = (|| -> Result<WorkflowReviewReport, String> {
            let meta = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.file_type().is_symlink() {
                return Err("Unsafe review report".into());
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err("Unsafe review report".into());
                }
            }
            let mut text = String::new();
            // JSON escaping may enlarge the on-disk representation of bounded Markdown.
            let cap = 8 * am_core::workflow::MAX_FILE_BYTES;
            std::fs::File::open(path)
                .map_err(|e| e.to_string())?
                .take(cap + 1)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            if text.len() as u64 > cap {
                return Err("Review report exceeds size limit".into());
            }
            let report: WorkflowReviewReport =
                serde_json::from_str(&text).map_err(|_| "Malformed review report")?;
            if report.markdown.len() as u64 > am_core::workflow::MAX_FILE_BYTES {
                return Err("Review Markdown exceeds size limit".into());
            }
            Ok(report)
        })();
        let (report, reason) = match result {
            Ok(report) => (Some(report), None),
            Err(reason) => (None, Some(reason)),
        };
        self.emit(EngineEvent::Workflow(WorkflowEvent::Review(
            WorkflowLastReview { report, reason },
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{EngineCommand, EngineConfig, EngineEvent};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    struct Fixture {
        floor: Floor,
        jobs: Arc<Mutex<Vec<AiJobEvent>>>,
        last: Arc<Mutex<Vec<WorkflowLastReview>>>,
        root: std::path::PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            Self::with_timeout(Duration::from_secs(60))
        }

        fn with_timeout(timeout: Duration) -> Self {
            let root = std::env::temp_dir().join(format!("am-review-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(root.join(".agentmonitor")).unwrap();
            std::fs::write(root.join(".agentmonitor/savedconfig.md"), "# Rules\n").unwrap();
            // the reviews run on a provider this floor has set up (the engine refuses others)
            std::fs::write(
                root.join(".agentmonitor/settings.json"),
                r#"{"providerCommands":{"synthetic":"synthetic"}}"#,
            )
            .unwrap();
            Self::open(root, timeout)
        }

        fn open(root: std::path::PathBuf, timeout: Duration) -> Self {
            let jobs = Arc::new(Mutex::new(Vec::new()));
            let last = Arc::new(Mutex::new(Vec::new()));
            let (j, l) = (jobs.clone(), last.clone());
            let floor = Floor::open(
                "review-fixture".into(),
                root.clone(),
                EngineConfig {
                    start_sessions: false,
                    app_json: Some(root.join("app.json")),
                    ai_review_timeout: timeout,
                    ..Default::default()
                },
                Arc::new(move |event| match event.event {
                    EngineEvent::AiJob(a) => j.lock().unwrap().push(*a),
                    EngineEvent::Workflow(WorkflowEvent::Review(r)) => l.lock().unwrap().push(r),
                    _ => {}
                }),
                Arc::default(),
                Arc::default(),
                false,
            )
            .unwrap();
            Self {
                floor,
                jobs,
                last,
                root,
            }
        }

        fn revision(&self, target: WorkflowTarget) -> WorkflowRevision {
            drift::candidate(&self.root, &scan_project_paths(&self.root), target)
                .unwrap()
                .0
        }

        fn start(&mut self, id: &str) {
            let target = WorkflowTarget::SavedConfigMd;
            self.floor
                .handle(EngineCommand::AiJobStart(Box::new(AiJobRequest {
                    job: id.into(),
                    kind: AiJobKind::WorkflowReview,
                    provider: "synthetic".into(),
                    model: "fixture".into(),
                    input: AiJobInput::Workflow {
                        target: WorkflowReviewTarget::File(target),
                        expected: vec![self.revision(target)],
                        draft: None,
                    },
                })));
        }

        fn events(&self, id: &str) -> Vec<AiJobEvent> {
            self.jobs
                .lock()
                .unwrap()
                .iter()
                .filter(|e| e.job == id)
                .cloned()
                .collect()
        }

        /// Ticks the floor until the job reaches a final phase.
        fn result(&mut self, id: &str) -> AiJobEvent {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                self.floor.tick();
                if let Some(e) = self.events(id).into_iter().find(|e| e.phase.is_final()) {
                    return e;
                }
                assert!(Instant::now() < deadline, "review did not finish");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn temp_of(&mut self, id: &str) -> String {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                self.floor.tick();
                if let Some(t) = self.events(id).into_iter().find_map(|e| e.temp) {
                    return t;
                }
                assert!(Instant::now() < deadline, "no temp for {id}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// The fake temp writes `out` (when given) and reports done.
        fn temp_reports(&mut self, id: &str, out: Option<&[u8]>) {
            let temp = self.temp_of(id);
            if let Some(out) = out {
                std::fs::write(self.floor.layout.ai_job(id).join("out.md"), out).unwrap();
            }
            let outbox = self.floor.layout.agent(&temp).outbox();
            std::fs::create_dir_all(&outbox).unwrap();
            std::fs::write(
                outbox.join("done.json"),
                r#"{"to":"user","act":"done","subject":"ready","body":"ok"}"#,
            )
            .unwrap();
        }

        fn last_report(&mut self) -> WorkflowLastReview {
            self.floor.handle(EngineCommand::WorkflowReviewLast);
            self.last.lock().unwrap().last().unwrap().clone()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.floor.close();
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn command_lifecycle_retains_last_success_on_failures() {
        let mut f = Fixture::new();
        let none = f.last_report();
        assert!(none.report.is_none() && none.reason.is_some());
        f.start("success");
        assert_eq!(
            std::fs::read_to_string(f.floor.layout.ai_job("success").join("input.md")).unwrap(),
            "# Rules\n"
        );
        f.temp_reports("success", Some(b"# Review"));
        assert_eq!(f.result("success").phase, AiJobPhase::Completed);
        let path = f.floor.layout.workflow_review();
        let original = std::fs::read(&path).unwrap();
        let oversized = vec![b'x'; MAX_FILE_BYTES as usize + 1];
        for (id, out) in [
            ("oversized", Some(oversized.as_slice())),
            ("invalid", Some([255u8].as_slice())),
            ("blank", Some(b"  \n".as_slice())),
            ("missing", None),
        ] {
            f.start(id);
            f.temp_reports(id, out);
            assert_eq!(f.result(id).phase, AiJobPhase::Failed, "{id}");
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
        let success = f.last_report();
        assert!(success.reason.is_none());
        assert_eq!(success.report.as_ref().unwrap().markdown, "# Review");
        f.floor.close();
        let mut reopened = Fixture::open(f.root.clone(), Duration::from_secs(60));
        assert_eq!(reopened.last_report().report, success.report);
    }

    #[test]
    fn busy_cancel_timeout_and_independent_floors() {
        let mut a = Fixture::new();
        let mut b = Fixture::new();
        a.start("cancel");
        a.start("busy");
        let busy = a.result("busy");
        assert_eq!(busy.phase, AiJobPhase::Refused);
        assert_eq!(
            busy.reason.as_deref(),
            Some("A workflow review is already running.")
        );
        b.start("second");
        b.temp_reports("second", Some(b"second floor"));
        assert_eq!(b.result("second").phase, AiJobPhase::Completed);
        a.floor.handle(EngineCommand::AiJobCancel {
            job: "cancel".into(),
        });
        assert_eq!(a.result("cancel").phase, AiJobPhase::Cancelled);
        assert!(!a.floor.layout.workflow_review().exists());
        let mut t = Fixture::with_timeout(Duration::from_millis(30));
        t.start("timeout");
        let r = t.result("timeout");
        assert_eq!(r.phase, AiJobPhase::Failed);
        assert!(r.reason.unwrap().starts_with("Timed out after"));
        assert!(!t.floor.layout.workflow_review().exists());
    }

    #[test]
    fn stale_source_is_marked_stale_and_does_not_replace_the_report() {
        let mut f = Fixture::new();
        f.start("previous");
        f.temp_reports("previous", Some(b"previous success"));
        assert_eq!(f.result("previous").phase, AiJobPhase::Completed);
        let report_path = f.floor.layout.workflow_review();
        let previous = std::fs::read(&report_path).unwrap();
        f.start("stale");
        let temp = f.temp_of("stale");
        let path = f.floor.layout.saved_config_md();
        std::fs::write(&path, "concurrent work").unwrap();
        f.temp_reports("stale", Some(b"stale"));
        let e = f.result("stale");
        assert_eq!(e.phase, AiJobPhase::Completed);
        assert!(e.result.clone().unwrap().stale);
        assert!(
            e.warnings.iter().any(|w| w.contains("savedconfig.md")),
            "{e:?}"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "concurrent work");
        assert_eq!(std::fs::read(report_path).unwrap(), previous);
        assert!(!temp.is_empty());
    }

    #[test]
    fn closing_the_floor_interrupts_the_job_and_keeps_no_report() {
        let mut f = Fixture::new();
        f.start("closing");
        f.floor.close();
        let job = am_core::fsutil::read_json::<am_core::ai_job::JobFile>(
            &f.floor.layout.ai_job("closing").join("job.json"),
        )
        .unwrap();
        assert_eq!(job.phase, AiJobPhase::Interrupted);
        assert!(!f.floor.layout.workflow_review().exists());
    }

    #[test]
    fn draft_input_checks_base_and_preserves_exact_text() {
        let mut f = Fixture::new();
        let revision = f.revision(WorkflowTarget::SavedConfigMd);
        let base = "# Rules\n";
        let draft = "# Updated\r\nnew rule\n";
        f.floor
            .handle(EngineCommand::AiJobStart(Box::new(AiJobRequest {
                job: "draft".into(),
                kind: AiJobKind::WorkflowReview,
                provider: "synthetic".into(),
                model: "fixture".into(),
                input: AiJobInput::Workflow {
                    target: WorkflowReviewTarget::Draft,
                    expected: vec![revision.clone()],
                    draft: Some(WorkflowReviewDraft {
                        base: base.into(),
                        text: draft.into(),
                    }),
                },
            })));
        let dir = f.floor.layout.ai_job("draft");
        assert_eq!(
            std::fs::read(dir.join("input.md")).unwrap(),
            draft.as_bytes()
        );
        f.temp_reports("draft", Some(b"draft review"));
        assert_eq!(f.result("draft").phase, AiJobPhase::Completed);
        let report = f.last_report().report.unwrap();
        assert_eq!(report.draft_hash, Some(sha256_hex(draft.as_bytes())));
        assert_eq!(
            std::fs::read_to_string(f.floor.layout.saved_config_md()).unwrap(),
            base
        );
        f.floor
            .handle(EngineCommand::AiJobStart(Box::new(AiJobRequest {
                job: "changed".into(),
                kind: AiJobKind::WorkflowReview,
                provider: "synthetic".into(),
                model: "fixture".into(),
                input: AiJobInput::Workflow {
                    target: WorkflowReviewTarget::Draft,
                    expected: vec![revision],
                    draft: Some(WorkflowReviewDraft {
                        base: "changed".into(),
                        text: draft.into(),
                    }),
                },
            })));
        let r = f.result("changed");
        assert_eq!(r.phase, AiJobPhase::Refused);
        assert!(f.floor.ai_jobs.jobs.is_empty());
        assert!(!f.floor.layout.ai_job("changed").exists());
    }
}

// The Job Object probe deliberately uses the test executable and a stdin gate so the
// child cannot create descendants before assignment. It proves lifetime control only.
#[cfg(all(test, windows))]
mod windows_lifetime_probe {
    use am_term::job::SessionJob;
    use std::io::{Read, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn child(test: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--ignored", "--exact", test, "--nocapture"])
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x08000000); // CREATE_NO_WINDOW
        command
    }

    fn require_scratch() {
        let current = std::env::current_dir().unwrap();
        assert!(current
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("am-job-"));
        assert_eq!(std::fs::read("sentinel.txt").unwrap(), b"fixture");
    }

    #[test]
    #[ignore = "only invoked as a gated synthetic process"]
    fn gated_parent() {
        let mut gate = [0];
        std::io::stdin().read_exact(&mut gate).unwrap();
        // This is a deliberately unrestricted synthetic fixture. A Job Object alone
        // permits filesystem access, so it must never be used as reviewer isolation.
        require_scratch();
        std::fs::write("parent-access.txt", b"parent read succeeded").unwrap();
        let mut child = child("workflow_review::windows_lifetime_probe::gated_child")
            .spawn()
            .unwrap();
        // Keep the descendant's input pipe alive until the job is terminated: `Child::wait`
        // closes the child's stdin first, so take the handle out and hold it.
        let _stdin = child.stdin.take();
        let _ = child.wait();
    }

    #[test]
    #[ignore = "only invoked as a synthetic descendant"]
    fn gated_child() {
        require_scratch();
        std::fs::write("child-access.txt", b"child read succeeded").unwrap();
        let mut gate = [0];
        let _ = std::io::stdin().read_exact(&mut gate);
    }

    #[test]
    fn job_terminates_gated_synthetic_process_tree() {
        let scratch =
            Scratch(std::env::temp_dir().join(format!("am-job-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir(&scratch.0).unwrap();
        std::fs::write(scratch.0.join("sentinel.txt"), b"fixture").unwrap();
        let mut parent = child("workflow_review::windows_lifetime_probe::gated_parent")
            .current_dir(&scratch.0)
            .spawn()
            .unwrap();
        let Some(job) = SessionJob::for_pid(parent.id()) else {
            parent.kill().unwrap();
            parent.wait().unwrap();
            panic!("could not assign synthetic process to job");
        };
        parent.stdin.as_mut().unwrap().write_all(&[1]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while (job.active_processes() < 2 || !scratch.0.join("child-access.txt").exists())
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        let observed = job.active_processes();
        assert!(job.terminate());
        assert!(!parent.wait().unwrap().success());
        let deadline = Instant::now() + Duration::from_secs(5);
        while job.active_processes() != 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(job.active_processes(), 0);
        assert!(observed >= 2, "descendant was never observed inside job");
        assert_eq!(
            std::fs::read(scratch.0.join("parent-access.txt")).unwrap(),
            b"parent read succeeded"
        );
        assert_eq!(
            std::fs::read(scratch.0.join("child-access.txt")).unwrap(),
            b"child read succeeded"
        );
    }
}
