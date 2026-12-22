//! Floor-local AI review lifecycle (M26b B3-B5). Production adapters fail closed.
use crate::api::*;
use crate::floor::Floor;
use crate::workflow::{drift, scan_project_paths, sha256_hex};
use am_core::workflow::MAX_FILE_BYTES;
use std::io::Read;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

// An adapter must own and reap its entire execution boundary before returning.
// Only a cooperative synthetic adapter exists so far, compiled solely into unit tests.
type Runner = Box<dyn FnOnce(String, Arc<AtomicBool>) -> Result<Vec<u8>, String> + Send>;

struct Run {
    id: String,
    report: WorkflowReviewReport,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
    stop: Option<WorkflowReviewPhase>,
    result: mpsc::Receiver<Result<Vec<u8>, String>>,
    worker: std::thread::JoinHandle<()>,
}

#[derive(Default)]
pub(crate) struct ReviewState {
    active: Option<Run>,
    #[cfg(test)]
    runner: Option<(Runner, Duration)>,
}

impl ReviewState {
    fn take_runner(&mut self) -> Option<(Runner, Duration)> {
        #[cfg(test)]
        {
            self.runner.take()
        }
        #[cfg(not(test))]
        {
            None
        }
    }
}

fn revisions_match(expected: &[WorkflowRevision], actual: &[WorkflowRevision]) -> bool {
    expected.len() == actual.len()
        && actual.iter().all(|a| {
            expected
                .iter()
                .any(|e| e.target == a.target && e.hash == a.hash)
        })
}

fn input(
    root: &std::path::Path,
    target: WorkflowReviewTarget,
    draft: Option<WorkflowReviewDraft>,
) -> Result<(Vec<WorkflowRevision>, String, Option<String>), String> {
    let scanned = scan_project_paths(root);
    let read = |t| drift::candidate(root, &scanned, t);
    let master = WorkflowTarget::SavedConfigMd;
    let (revisions, text, draft_hash) = match target {
        WorkflowReviewTarget::File(t) => {
            let (revision, text) = read(t)?;
            if revision.hash.is_none() || draft.is_some() {
                return Err("Invalid file review".into());
            }
            (vec![revision], text, None)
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
            (vec![revision], review_diff(&base, &draft.text)?, Some(hash))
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
            (vec![a, b], review_diff(&old, &new)?, None)
        }
    };
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err("Review input exceeds limit".into());
    }
    Ok((revisions, text, draft_hash))
}

fn review_diff(old: &str, new: &str) -> Result<String, String> {
    // Both sides are bounded; serialize the exact pair without quadratic diff construction.
    serde_json::to_string(&serde_json::json!({"before": old, "after": new}))
        .map_err(|_| "Cannot encode review input".into())
}

impl Floor {
    fn review_emit(
        &self,
        run_id: String,
        phase: WorkflowReviewPhase,
        reason: Option<String>,
        report: Option<WorkflowReviewReport>,
    ) {
        self.emit(EngineEvent::Workflow(WorkflowEvent::Review(
            WorkflowReviewEvent {
                run_id,
                phase,
                reason,
                report,
            },
        )));
    }

    pub(crate) fn workflow_review_start(
        &mut self,
        id: String,
        target: WorkflowReviewTarget,
        expected: Vec<WorkflowRevision>,
        draft: Option<WorkflowReviewDraft>,
        provider: String,
        model: String,
    ) {
        if self.workflow_review.active.is_some() {
            self.review_emit(
                id,
                WorkflowReviewPhase::Failed,
                Some("A review is already running".into()),
                None,
            );
            return;
        }
        let Some((runner, timeout)) = self.workflow_review.take_runner() else {
            self.review_emit(id, WorkflowReviewPhase::Unavailable, Some("No provider has a verified deny-by-default subscription isolation boundary on this host.".into()), None);
            return;
        };
        self.review_emit(id.clone(), WorkflowReviewPhase::Preparing, None, None);
        let (revisions, text, draft_hash) = match input(self.layout.project(), target, draft) {
            Ok((revisions, text, hash)) if revisions_match(&expected, &revisions) => {
                (revisions, text, hash)
            }
            _ => {
                self.review_emit(
                    id,
                    WorkflowReviewPhase::Failed,
                    Some("Invalid or changed review source".into()),
                    None,
                );
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let (sender, result) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            // A receiver may disappear during floor shutdown.
            let _ = sender.send(runner(text, worker_cancel));
        });
        self.workflow_review.active = Some(Run {
            id: id.clone(),
            report: WorkflowReviewReport {
                target,
                expected_hashes: revisions,
                draft_hash,
                provider,
                model,
                time: String::new(),
                markdown: String::new(),
            },
            deadline: Instant::now() + timeout,
            cancel,
            stop: None,
            result,
            worker,
        });
        self.review_emit(id, WorkflowReviewPhase::Running, None, None);
    }

    pub(crate) fn workflow_review_cancel(&mut self, id: String) {
        if let Some(run) = self.workflow_review.active.as_mut().filter(|r| r.id == id) {
            run.stop = Some(WorkflowReviewPhase::Cancelled);
            run.cancel.store(true, Ordering::Release);
        } else if self.workflow_review.active.is_none() {
            self.review_emit(
                id,
                WorkflowReviewPhase::Unavailable,
                Some("No matching review is running".into()),
                None,
            );
        }
    }

    pub(crate) fn workflow_review_close(&mut self) {
        if let Some(run) = self.workflow_review.active.take() {
            run.cancel.store(true, Ordering::Release);
            // Closing a floor must reap the worker; the adapter is responsible for bounded termination.
            let _ = run.worker.join();
            self.review_emit(run.id, WorkflowReviewPhase::Cancelled, None, None);
        }
    }

    pub(crate) fn workflow_review_tick(&mut self) {
        let Some(run) = self.workflow_review.active.as_mut() else {
            return;
        };
        if Instant::now() >= run.deadline && run.stop.is_none() {
            run.stop = Some(WorkflowReviewPhase::Failed);
            run.cancel.store(true, Ordering::Release);
        }
        if !run.worker.is_finished() {
            return;
        }
        let mut run = self
            .workflow_review
            .active
            .take()
            .expect("checked active review");
        let joined = run.worker.join();
        if let Some(phase) = run.stop {
            let reason = (phase == WorkflowReviewPhase::Failed).then(|| "Review timed out".into());
            self.review_emit(run.id, phase, reason, None);
            return;
        }
        let result = if joined.is_err() {
            Err("Review worker failed".into())
        } else {
            run.result
                .try_recv()
                .unwrap_or_else(|_| Err("Review worker disconnected".into()))
        };
        let result = result.and_then(|bytes| {
            if bytes.len() as u64 > MAX_FILE_BYTES {
                return Err("Review output exceeds limit".into());
            }
            let markdown = String::from_utf8(bytes).map_err(|_| "Invalid review UTF-8")?;
            let root = self.layout.project();
            let scanned = scan_project_paths(root);
            for expected in &run.report.expected_hashes {
                let (actual, _) = drift::candidate(root, &scanned, expected.target)?;
                if expected.hash != actual.hash {
                    return Err("Review source changed during execution".into());
                }
            }
            run.report.markdown = markdown;
            run.report.time = am_core::fsutil::now_iso();
            drift::safe_metadata(&self.layout.floor())?;
            let path = self.layout.workflow_review();
            if path.exists() {
                drift::safe_metadata(&path)?;
            }
            am_core::fsutil::atomic_write_json(&path, &run.report)
                .map_err(|_| "Could not persist review report".to_owned())?;
            Ok(run.report)
        });
        match result {
            Ok(report) => {
                self.review_emit(run.id, WorkflowReviewPhase::Completed, None, Some(report))
            }
            Err(reason) => {
                self.review_emit(run.id, WorkflowReviewPhase::Failed, Some(reason), None)
            }
        }
    }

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
            WorkflowReviewEvent {
                run_id: String::new(),
                phase: if report.is_some() {
                    WorkflowReviewPhase::Completed
                } else {
                    WorkflowReviewPhase::Unavailable
                },
                reason,
                report,
            },
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fixture {
        floor: Floor,
        events: Arc<Mutex<Vec<WorkflowReviewEvent>>>,
        root: std::path::PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("am-review-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(root.join(".agentmonitor")).unwrap();
            std::fs::write(root.join(".agentmonitor/savedconfig.md"), "# Rules\n").unwrap();
            Self::open(root)
        }

        fn open(root: std::path::PathBuf) -> Self {
            let events = Arc::new(Mutex::new(Vec::new()));
            let sink = events.clone();
            let floor = Floor::open(
                "review-fixture".into(),
                root.clone(),
                EngineConfig {
                    start_sessions: false,
                    app_json: Some(root.join("app.json")),
                    ..Default::default()
                },
                Arc::new(move |event| {
                    if let EngineEvent::Workflow(WorkflowEvent::Review(review)) = event.event {
                        sink.lock().unwrap().push(review);
                    }
                }),
                Arc::default(),
                Arc::default(),
                false,
            )
            .unwrap();
            Self {
                floor,
                events,
                root,
            }
        }

        fn start(&mut self, id: &str) {
            let target = WorkflowTarget::SavedConfigMd;
            let (revision, _) =
                drift::candidate(&self.root, &scan_project_paths(&self.root), target).unwrap();
            self.floor.handle(EngineCommand::WorkflowReviewStart {
                request: id.into(),
                target: WorkflowReviewTarget::File(target),
                expected_hashes: vec![revision],
                draft: None,
                provider: "synthetic".into(),
                model: "fixture".into(),
            });
        }

        fn result(&mut self, id: &str) -> WorkflowReviewEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                self.floor.workflow_review_tick();
                if let Some(event) = self.events.lock().unwrap().iter().rev().find(|e| {
                    e.run_id == id
                        && !matches!(
                            e.phase,
                            WorkflowReviewPhase::Preparing | WorkflowReviewPhase::Running
                        )
                }) {
                    return event.clone();
                }
                assert!(Instant::now() < deadline, "review did not finish");
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn set_runner(&mut self, runner: Runner, timeout: Duration) {
            self.floor.workflow_review.runner = Some((runner, timeout));
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.floor.close();
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn wait_for_cancel(_: String, cancel: Arc<AtomicBool>) -> Result<Vec<u8>, String> {
        while !cancel.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(b"late result".to_vec())
    }

    #[test]
    fn command_lifecycle_retains_last_success_on_failures() {
        let mut f = Fixture::new();
        f.start("unavailable");
        assert_eq!(
            f.result("unavailable").phase,
            WorkflowReviewPhase::Unavailable
        );
        f.set_runner(
            Box::new(|text, _| {
                assert_eq!(text, "# Rules\n");
                Ok(b"# Review".to_vec())
            }),
            Duration::from_secs(5),
        );
        f.start("success");
        let success = f.result("success");
        assert_eq!(success.phase, WorkflowReviewPhase::Completed);
        let path = f.floor.layout.workflow_review();
        let original = std::fs::read(&path).unwrap();
        for (id, result) in [
            ("oversized", Ok(vec![b'x'; MAX_FILE_BYTES as usize + 1])),
            ("invalid", Ok(vec![255])),
            ("error", Err("synthetic failure".into())),
        ] {
            f.set_runner(Box::new(move |_, _| result), Duration::from_secs(5));
            f.start(id);
            assert_eq!(f.result(id).phase, WorkflowReviewPhase::Failed);
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
        f.floor.handle(EngineCommand::WorkflowReviewLast);
        assert_eq!(f.result("").report, success.report);
        f.floor.close();
        let mut reopened = Fixture::open(f.root.clone());
        reopened.floor.handle(EngineCommand::WorkflowReviewLast);
        assert_eq!(reopened.result("").report, success.report);
    }

    #[test]
    fn busy_cancel_timeout_and_independent_floors() {
        let mut a = Fixture::new();
        let mut b = Fixture::new();
        a.set_runner(Box::new(wait_for_cancel), Duration::from_secs(5));
        a.start("cancel");
        a.start("busy");
        assert_eq!(a.result("busy").phase, WorkflowReviewPhase::Failed);
        b.set_runner(
            Box::new(|_, _| Ok(b"second floor".to_vec())),
            Duration::from_secs(5),
        );
        b.start("second");
        assert_eq!(b.result("second").phase, WorkflowReviewPhase::Completed);
        a.floor.handle(EngineCommand::WorkflowReviewCancel {
            run_id: "cancel".into(),
        });
        assert_eq!(a.result("cancel").phase, WorkflowReviewPhase::Cancelled);
        a.set_runner(Box::new(wait_for_cancel), Duration::from_millis(5));
        a.start("timeout");
        assert_eq!(
            a.result("timeout").reason.as_deref(),
            Some("Review timed out")
        );
        assert!(!a.floor.layout.workflow_review().exists());
    }

    #[test]
    fn stale_source_survives_and_does_not_replace_report() {
        let mut f = Fixture::new();
        f.set_runner(
            Box::new(|_, _| Ok(b"previous success".to_vec())),
            Duration::from_secs(5),
        );
        f.start("previous");
        assert_eq!(f.result("previous").phase, WorkflowReviewPhase::Completed);
        let report_path = f.floor.layout.workflow_review();
        let previous = std::fs::read(&report_path).unwrap();
        let (release, wait) = mpsc::channel();
        f.set_runner(
            Box::new(move |_, _| {
                wait.recv_timeout(Duration::from_secs(1)).unwrap();
                Ok(b"stale".to_vec())
            }),
            Duration::from_secs(5),
        );
        f.start("stale");
        let path = f.floor.layout.saved_config_md();
        std::fs::write(&path, "concurrent work").unwrap();
        release.send(()).unwrap();
        assert_eq!(f.result("stale").phase, WorkflowReviewPhase::Failed);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "concurrent work");
        assert_eq!(std::fs::read(report_path).unwrap(), previous);
    }

    #[test]
    fn closing_floor_reaps_worker_and_discards_late_output() {
        let mut f = Fixture::new();
        f.set_runner(Box::new(wait_for_cancel), Duration::from_secs(5));
        f.start("closing");
        f.floor.close();
        assert_eq!(f.result("closing").phase, WorkflowReviewPhase::Cancelled);
        assert!(f.floor.workflow_review.active.is_none());
        assert!(!f.floor.layout.workflow_review().exists());
    }

    #[test]
    fn draft_input_checks_base_and_preserves_exact_text() {
        let mut f = Fixture::new();
        let (revision, _) = drift::candidate(
            &f.root,
            &scan_project_paths(&f.root),
            WorkflowTarget::SavedConfigMd,
        )
        .unwrap();
        let base = "# Rules\n";
        let draft = "# Updated\r\nnew rule\n";
        f.set_runner(
            Box::new(move |text, _| {
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&text).unwrap(),
                    serde_json::json!({"before": base, "after": draft})
                );
                Ok(b"draft review".to_vec())
            }),
            Duration::from_secs(5),
        );
        f.floor.handle(EngineCommand::WorkflowReviewStart {
            request: "draft".into(),
            target: WorkflowReviewTarget::Draft,
            expected_hashes: vec![revision.clone()],
            draft: Some(WorkflowReviewDraft {
                base: base.into(),
                text: draft.into(),
            }),
            provider: "synthetic".into(),
            model: "fixture".into(),
        });
        let report = f.result("draft").report.unwrap();
        assert_eq!(report.draft_hash, Some(sha256_hex(draft.as_bytes())));
        assert_eq!(
            std::fs::read_to_string(f.floor.layout.saved_config_md()).unwrap(),
            base
        );
        f.set_runner(
            Box::new(|_, _| panic!("changed base must not launch")),
            Duration::from_secs(5),
        );
        f.floor.handle(EngineCommand::WorkflowReviewStart {
            request: "changed".into(),
            target: WorkflowReviewTarget::Draft,
            expected_hashes: vec![revision],
            draft: Some(WorkflowReviewDraft {
                base: "changed".into(),
                text: draft.into(),
            }),
            provider: "synthetic".into(),
            model: "fixture".into(),
        });
        assert_eq!(f.result("changed").phase, WorkflowReviewPhase::Failed);
        assert!(f.floor.workflow_review.active.is_none());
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
