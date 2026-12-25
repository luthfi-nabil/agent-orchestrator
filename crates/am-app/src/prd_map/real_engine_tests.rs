//! M27 (BE3 task 2): the AI-job, PRD review, generation and drafts screens against the REAL engine
//! (not the fake backend). The temp is played by the test: it writes `out.md` and a `done` file
//! into the temp's outbox (`start_sessions` is off, so no CLI runs and no account is used).
//! Each test goes engine event -> `EngineBackend` -> `App::update(Tick)` -> UI state.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::widget::text_editor;

use crate::ai_job::{AiJobKind, AiJobMsg, AiJobPhase, AiUse};
use crate::app::{App, Message};
use crate::engine_backend::EngineBackend;
use crate::model::{FloorId, LoginState, Provider};
use crate::prd_ai::PrdAiMsg;

struct Real {
    app: App,
    fid: FloorId,
    dir: PathBuf,
}

fn unique(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "am-be3-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

fn config(dir: &std::path::Path) -> am_engine::EngineConfig {
    am_engine::EngineConfig {
        start_sessions: false,
        trust_folders: false,
        claude_config_path: Some(dir.join("claude.json")),
        tick: Duration::from_millis(30),
        scan_every: 2,
        prd_scan_every: Duration::from_millis(80),
        // The engine refuses a model that is not in the provider's list.
        provider_settings: [(
            "claude".to_owned(),
            am_engine::ProviderSetting {
                models: vec!["m".into()],
                ..Default::default()
            },
        )]
        .into(),
        ..am_engine::EngineConfig::default()
    }
}

fn open(
    tag: &str,
    prepare: impl FnOnce(&std::path::Path),
    tweak: impl FnOnce(&mut am_engine::EngineConfig),
) -> Real {
    let dir = unique(tag);
    std::fs::create_dir_all(dir.join(".agentmonitor")).unwrap();
    std::fs::write(dir.join("AGENTS.md"), "# Rules\nBe nice.\n").unwrap();
    prepare(&dir);
    let mut cfg = config(&dir);
    tweak(&mut cfg);
    let (engine, rx) = am_engine::Engine::start(cfg);
    let backend = EngineBackend::with_engine_isolated(engine, rx, &[], None);
    let (mut app, _) = App::new(Box::new(backend));
    app.main_win = Some(iced::window::Id::unique());
    app.win_save = false;
    let _ = app.open_path_task(dir.clone());
    let mut real = Real {
        app,
        fid: FloorId::default(),
        dir,
    };
    real.pump("the floor opens", 20, |a| {
        a.active_floor_id().is_some() && a.floor.is_some()
    });
    real.fid = real.app.active_floor_id().unwrap();
    real.arm();
    real
}

impl Real {
    /// A logged-in provider with one model for the pickers. The engine reports its own provider
    /// list from time to time and replaces this, so it is applied again before every message.
    fn arm(&mut self) {
        let p = self
            .app
            .providers
            .iter_mut()
            .find(|p| p.cfg.provider == Provider::ClaudeCode)
            .expect("Claude Code is a built-in provider");
        p.login = LoginState::LoggedIn;
        p.models = vec!["m".into()];
        for which in AiUse::ALL {
            self.app
                .ai_pick
                .set(which, Provider::ClaudeCode, "m".into());
        }
    }

    fn tick(&mut self) {
        let _ = self.app.update(Message::Tick);
    }

    /// Ticks the app (which polls the real engine) until `cond` holds.
    fn pump(&mut self, what: &str, secs: u64, cond: impl Fn(&App) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            self.tick();
            if cond(&self.app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("timed out waiting for: {what}");
    }

    fn send_ai(&mut self, m: PrdAiMsg) {
        self.arm();
        let _ = self.app.update(Message::PrdAi(m));
        self.tick();
    }

    fn engine(&mut self, cmd: crate::bridge::EngineCommand) {
        self.app.backend.send(self.fid, cmd);
    }

    fn job(&self, id: &str) -> Option<&crate::ai_job::AiJobEvent> {
        self.app.ai_ui.get(&self.fid)?.jobs.get(id)
    }

    fn job_dir(&self, job: &str) -> PathBuf {
        self.dir.join(".agentmonitor").join("ai-jobs").join(job)
    }

    /// Waits until `job` runs with a temp (optionally at `step`, and not on `not_temp`).
    fn running(&mut self, job: &str, step: Option<&str>, not_temp: Option<&str>) -> String {
        let (job_id, step, not_temp) = (
            job.to_owned(),
            step.map(str::to_owned),
            not_temp.map(str::to_owned),
        );
        let fid = self.fid;
        self.pump("the job runs with a temp", 20, move |a| {
            a.ai_ui
                .get(&fid)
                .and_then(|u| u.jobs.get(&job_id))
                .is_some_and(|j| {
                    j.phase == AiJobPhase::Running
                        && j.temp.is_some()
                        && j.temp != not_temp
                        && (step.is_none() || j.step == step)
                })
        });
        self.job(job).unwrap().temp.clone().unwrap()
    }

    /// The fake temp finishes: `out` (when given) is its `out.md`, then it reports `done`.
    fn temp_done(&self, job: &str, temp: &str, out: Option<&str>) {
        if let Some(out) = out {
            std::fs::write(self.job_dir(job).join("out.md"), out).unwrap();
        }
        let outbox = self
            .dir
            .join(".agentmonitor")
            .join("agents")
            .join(temp)
            .join("outbox");
        std::fs::create_dir_all(&outbox).unwrap();
        std::fs::write(
            outbox.join("done.json"),
            r#"{"to":"user","act":"done","subject":"ready","body":"ok"}"#,
        )
        .unwrap();
    }

    fn finish(&mut self, job: &str, phase: AiJobPhase) -> crate::ai_job::AiJobEvent {
        let id = job.to_owned();
        let fid = self.fid;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            self.tick();
            if self.job(&id).is_some_and(|j| j.phase.is_final()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = fid;
        let e = self.job(job).cloned();
        let e = e.unwrap_or_else(|| panic!("no event for job {job}"));
        assert_eq!(e.phase, phase, "{e:?}");
        e
    }

    /// Creates PRD-1 in the engine and opens it in the editor.
    fn open_prd(&mut self) {
        self.engine(crate::bridge::EngineCommand::PrdCreate {
            title: "Reviewed".into(),
            owner: "me".into(),
            target_milestone: "M27".into(),
            from_template: false,
        });
        self.pump("PRD-1 is open", 20, |a| {
            a.prd_ui
                .values()
                .any(|u| u.open_id.as_deref() == Some("PRD-1") && u.hash.is_some())
        });
    }

    fn prd_ai(&self) -> &crate::prd_ai::PrdAiUi {
        self.app.prd_ai.get(&self.fid).expect("prd ai state")
    }

    fn panel(&self) -> &crate::prd_ai::ReviewPanel {
        self.prd_ai().review.as_ref().expect("review panel")
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const REPORT: &str = "# Review\n## Gaps\nNo metrics.\n```prd-rewrite\n## Goals\nA metric.\n```\n";

fn paste(text: &str) -> text_editor::Action {
    text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(
        text.to_owned(),
    )))
}

/// History, open report, rewrite, stale: a PRD review through the real engine.
#[test]
fn a_prd_review_reaches_the_panel_with_report_history_rewrite_and_stale() {
    let mut r = open("review", |_| {}, |_| {});
    r.open_prd();
    r.send_ai(PrdAiMsg::ReviewAsk);
    assert!(r.prd_ai().review.is_some());
    r.send_ai(PrdAiMsg::ReviewStart);
    let job = r.panel().job.clone().expect("the panel tracks its job");
    // Waiting/Starting never leaves the strip empty: the job is in the UI at once or after one poll.
    let temp = r.running(&job, None, None);
    r.temp_done(&job, &temp, Some(REPORT));
    let done = r.finish(&job, AiJobPhase::Completed);
    let res = done.result.clone().unwrap();
    assert!(res.markdown.contains("No metrics"));
    assert!(!res.stale && done.warnings.is_empty(), "{done:?}");
    assert_eq!(res.rewrite.as_deref(), Some("## Goals\nA metric."));
    // History: the engine's saved report shows in the panel (ReviewHistory -> panel.history).
    r.pump("history", 20, |a| {
        a.prd_ai
            .values()
            .any(|u| u.review.as_ref().is_some_and(|p| p.history.len() == 1))
    });
    let item = r.panel().history[0].clone();
    assert_eq!(
        (item.provider.as_str(), item.model.as_str()),
        ("claude", "m")
    );
    assert!(!item.stale);
    assert_eq!(
        r.app.review_rewrite_text(r.fid).as_deref(),
        Some("## Goals\nA metric.")
    );
    assert!(!r.app.review_is_stale(r.fid));
    // Open the saved report from the history (ReviewText -> panel.shown).
    r.send_ai(PrdAiMsg::ReviewOpenHistory(item.name.clone()));
    r.pump("the report opens", 20, |a| {
        a.prd_ai
            .values()
            .any(|u| u.review.as_ref().is_some_and(|p| p.shown.is_some()))
    });
    let (name, markdown) = r.panel().shown.clone().unwrap();
    assert_eq!(name, item.name);
    assert!(markdown.contains("No metrics"));
    assert_eq!(
        r.app.review_rewrite_text(r.fid).as_deref(),
        Some("## Goals\nA metric."),
        "the rewrite block is read from the opened report"
    );

    // A second review while the PRD file changes on disk: the report is stale, no rewrite.
    r.send_ai(PrdAiMsg::ReviewClose);
    r.send_ai(PrdAiMsg::ReviewAsk);
    r.send_ai(PrdAiMsg::ReviewStart);
    let job2 = r.panel().job.clone().unwrap();
    assert_ne!(job2, job);
    let temp2 = r.running(&job2, None, None);
    let file = r.dir.join(".agentmonitor").join("prds").join("PRD-1.md");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\nOutside edit.\n");
    std::fs::write(&file, text).unwrap();
    r.temp_done(&job2, &temp2, Some(REPORT));
    let done2 = r.finish(&job2, AiJobPhase::Completed);
    assert!(done2.result.as_ref().unwrap().stale, "{done2:?}");
    assert!(
        done2.warnings.iter().any(|w| w.contains("PRD-1.md")),
        "{done2:?}"
    );
    assert!(r.app.review_is_stale(r.fid));
    r.pump("two reports in the history", 20, |a| {
        a.prd_ai
            .values()
            .any(|u| u.review.as_ref().is_some_and(|p| p.history.len() == 2))
    });
    assert!(r.panel().history.iter().any(|h| h.stale));
}

/// Writer then reviewer: the draft arrives with notes and a revision; accept makes the PRD.
#[test]
fn a_generation_draft_comes_with_review_notes_and_accept_creates_the_prd() {
    let mut r = open("gen", |_| {}, |_| {});
    r.send_ai(PrdAiMsg::GenOpen);
    r.send_ai(PrdAiMsg::GenPrompt(paste("A login screen with SSO")));
    r.send_ai(PrdAiMsg::GenStart);
    let job = r
        .prd_ai()
        .gen
        .as_ref()
        .and_then(|g| g.job.clone())
        .expect("the form tracks its job");
    let writer = r.running(&job, Some("writing"), None);
    r.temp_done(
        &job,
        &writer,
        Some("# Login with SSO\n## Goals\nSign in fast.\n### Acceptance\n- works\n"),
    );
    // the step changes to the reviewer with a second temp
    let reviewer = r.running(&job, Some("reviewing"), Some(&writer));
    assert_ne!(reviewer, writer);
    r.temp_done(
        &job,
        &reviewer,
        Some("# Review\nGood.\n```prd-rewrite\n## Goals\nBetter.\n```\n"),
    );
    let done = r.finish(&job, AiJobPhase::Completed);
    assert_eq!(
        done.result.as_ref().unwrap().suggested_title.as_deref(),
        Some("Login with SSO")
    );
    // Drafts event -> ai_ui.drafts
    r.pump("the draft is listed", 20, |a| {
        a.ai_ui.values().any(|u| u.drafts.len() == 1)
    });
    let d = r.app.ai_ui[&r.fid].drafts[0].clone();
    assert!(d.text.starts_with("## Goals") && d.text.contains("### Acceptance"));
    assert!(d.review.as_deref().unwrap().contains("Good."));
    assert_eq!(d.rewrite.as_deref(), Some("## Goals\nBetter."));
    assert_eq!(d.prompt, "A login screen with SSO");
    // the generation page offers this draft
    assert_eq!(
        r.app.finished_draft(r.fid).map(|f| &f.draft),
        Some(&d.draft)
    );
    // preview + apply the reviewer's revision
    r.send_ai(PrdAiMsg::DraftOpen(d.draft.clone()));
    assert_eq!(r.app.draft_text(r.fid), d.text);
    r.send_ai(PrdAiMsg::DraftApplyRevision(true));
    assert_eq!(r.app.draft_text(r.fid), "## Goals\nBetter.");
    // Accept -> DraftAccepted -> the PRD exists and opens; the draft is gone.
    r.send_ai(PrdAiMsg::AcceptOpen);
    r.send_ai(PrdAiMsg::AcceptTitle("Login with SSO".into()));
    r.send_ai(PrdAiMsg::AcceptConfirm);
    r.pump("accepted", 20, |a| {
        a.prd_ui
            .values()
            .any(|u| u.open_id.as_deref() == Some("PRD-1"))
            && a.ai_ui.values().all(|u| u.drafts.is_empty())
    });
    assert!(r.prd_ai().preview.is_none());
    let file = std::fs::read_to_string(r.dir.join(".agentmonitor/prds/PRD-1.md")).unwrap();
    assert!(file.contains("Better."), "{file}");
    assert!(!r
        .dir
        .join(".agentmonitor/prds/drafts")
        .join(&d.draft)
        .exists());
}

/// Regenerate keeps the old draft until the new one is ready; discard removes the chosen one.
#[test]
fn regenerate_and_discard_update_the_drafts_list() {
    let mut r = open("regen", |_| {}, |_| {});
    r.send_ai(PrdAiMsg::GenOpen);
    r.send_ai(PrdAiMsg::GenPrompt(paste("A report page")));
    r.send_ai(PrdAiMsg::GenNoReview(true));
    r.send_ai(PrdAiMsg::GenStart);
    let job = r.prd_ai().gen.as_ref().and_then(|g| g.job.clone()).unwrap();
    let temp = r.running(&job, None, None);
    r.temp_done(&job, &temp, Some("# Reports\n## Goals\nSee numbers.\n"));
    r.finish(&job, AiJobPhase::Completed);
    r.pump("first draft", 20, |a| {
        a.ai_ui.values().any(|u| u.drafts.len() == 1)
    });
    let first = r.app.ai_ui[&r.fid].drafts[0].draft.clone();
    // Regenerate with an extra instruction
    r.send_ai(PrdAiMsg::DraftOpen(first.clone()));
    r.send_ai(PrdAiMsg::RegenOpen);
    r.send_ai(PrdAiMsg::RegenAction(paste("shorter")));
    r.send_ai(PrdAiMsg::RegenConfirm);
    let job2 = r.prd_ai().gen.as_ref().and_then(|g| g.job.clone()).unwrap();
    assert_ne!(job2, job);
    let temp2 = r.running(&job2, None, None);
    assert!(std::fs::read_to_string(r.job_dir(&job2).join("input.md"))
        .unwrap()
        .contains("shorter"));
    r.temp_done(&job2, &temp2, Some("# Reports 2\n## Goals\nShort.\n"));
    r.finish(&job2, AiJobPhase::Completed);
    r.pump("both drafts", 20, |a| {
        a.ai_ui.values().any(|u| u.drafts.len() == 2)
    });
    // Discard the first (asks first, then DraftDiscarded -> list refreshes)
    r.send_ai(PrdAiMsg::DraftOpen(first.clone()));
    r.send_ai(PrdAiMsg::DiscardAsk);
    assert_eq!(r.prd_ai().discard.as_deref(), Some(first.as_str()));
    r.send_ai(PrdAiMsg::DiscardConfirm);
    r.pump("one draft left", 20, |a| {
        a.ai_ui.values().any(|u| u.drafts.len() == 1)
    });
    assert!(r.app.ai_ui[&r.fid].drafts.iter().all(|d| d.draft != first));
    assert!(r.prd_ai().preview.is_none());
}

/// Failed (no report) and Refused (a second review, or a source the engine rejects).
#[test]
fn failed_and_refused_jobs_reach_the_ui_with_their_reasons() {
    let mut r = open(
        "states",
        |dir| {
            std::fs::write(
                dir.join(".agentmonitor/settings.json"),
                r#"{"maxTemps": 1}"#,
            )
            .unwrap();
        },
        |_| {},
    );
    r.open_prd();
    r.send_ai(PrdAiMsg::ReviewAsk);
    r.send_ai(PrdAiMsg::ReviewStart);
    let job = r.panel().job.clone().unwrap();
    let temp = r.running(&job, None, None);
    // Refused: a second PRD review while one runs (the UI itself would not send it; the engine says no)
    let hash = r.panel().hash.clone();
    r.engine(crate::bridge::EngineCommand::AiJobStart(Box::new(
        crate::ai_job::AiJobRequest {
            job: "second".into(),
            kind: AiJobKind::PrdReview,
            provider: "claude".into(),
            model: "m".into(),
            input: crate::ai_job::AiJobInput::Prd {
                id: "PRD-1".into(),
                expect_hash: hash.clone(),
                draft: None,
            },
        },
    )));
    r.pump("refused", 20, |a| {
        a.ai_ui.values().any(|u| {
            u.jobs
                .get("second")
                .is_some_and(|j| j.phase == AiJobPhase::Refused)
        })
    });
    assert_eq!(
        r.job("second").unwrap().reason.as_deref(),
        Some("A PRD review is already running.")
    );
    // Waiting: a different kind needs a slot while the one slot is taken
    r.engine(crate::bridge::EngineCommand::AiJobStart(Box::new(
        crate::ai_job::AiJobRequest {
            job: "queued".into(),
            kind: AiJobKind::WorkflowReview,
            provider: "claude".into(),
            model: "m".into(),
            input: crate::ai_job::AiJobInput::Workflow {
                target: crate::workflow::WorkflowReviewTarget::File(
                    am_core::workflow::WorkflowTarget::AgentsMd,
                ),
                expected: vec![],
                draft: None,
            },
        },
    )));
    // expected hashes are empty, so the engine refuses it: the reason reaches the UI too
    r.pump("workflow input refused", 20, |a| {
        a.ai_ui
            .values()
            .any(|u| u.jobs.get("queued").is_some_and(|j| j.phase.is_final()))
    });
    assert_eq!(r.job("queued").unwrap().phase, AiJobPhase::Refused);
    // Failed: the temp ends without a report
    r.temp_done(&job, &temp, None);
    let failed = r.finish(&job, AiJobPhase::Failed);
    assert_eq!(
        failed.reason.as_deref(),
        Some("The AI agent ended without a valid report")
    );
    // the panel offers a new run: nothing is active any more
    assert!(r.app.ai_ui[&r.fid].active(AiJobKind::PrdReview).is_none());
}

/// A job left open by a crash: after a restart the list says Interrupted and the workflow review
/// panel shows it with "Run again".
#[test]
fn an_interrupted_job_after_a_restart_is_listed_in_the_workflow_review_strip() {
    let mut r = open(
        "interrupted",
        |dir| {
            let job_dir = dir.join(".agentmonitor/ai-jobs/old-run");
            std::fs::create_dir_all(&job_dir).unwrap();
            let file = |job: &str, kind| am_core::ai_job::JobFile {
                job: job.into(),
                kind: Some(kind),
                provider: "claude".into(),
                model: "m".into(),
                phase: am_core::ai_job::AiJobPhase::Running,
                ..Default::default()
            };
            am_core::fsutil::atomic_write_json(
                &job_dir.join("job.json"),
                &file("old-run", am_core::ai_job::AiJobKind::WorkflowReview),
            )
            .unwrap();
            let gen_dir = dir.join(".agentmonitor/ai-jobs/old-gen");
            std::fs::create_dir_all(&gen_dir).unwrap();
            am_core::fsutil::atomic_write_json(
                &gen_dir.join("job.json"),
                &file("old-gen", am_core::ai_job::AiJobKind::PrdWrite),
            )
            .unwrap();
        },
        |_| {},
    );
    let _ = r
        .app
        .update(Message::Workflow(crate::workflow::WorkflowMsg::OpenScreen));
    let _ = r
        .app
        .update(Message::Workflow(crate::workflow::WorkflowMsg::OpenReview));
    r.pump("the interrupted job is listed", 20, |a| {
        a.ai_ui.values().any(|u| {
            u.jobs
                .get("old-run")
                .is_some_and(|j| j.phase == AiJobPhase::Interrupted)
        })
    });
    let e = r.job("old-run").unwrap().clone();
    assert_eq!(e.kind, AiJobKind::WorkflowReview);
    assert!(e.temp.is_none());
    // the strip of the workflow review shows it, with Run again
    assert_eq!(
        r.app.workflow_ui[&r.fid].review_run.as_deref(),
        Some("old-run")
    );
    // the generation page shows the cut-short writer too
    r.send_ai(PrdAiMsg::GenOpen);
    r.pump(
        "the generation page tracks the interrupted writer",
        20,
        |a| {
            a.prd_ai.values().any(|u| {
                u.gen
                    .as_ref()
                    .is_some_and(|g| g.job.as_deref() == Some("old-gen"))
            })
        },
    );
    assert_eq!(r.job("old-gen").unwrap().phase, AiJobPhase::Interrupted);
}

/// Workflow review through the real engine: the report, its warnings and the stale flag reach the
/// editor state, and after the UI forgets the report `WorkflowReviewLast` restores it (A1.4).
#[test]
fn a_workflow_review_reaches_the_editor_with_warnings_and_the_last_report_is_restored() {
    use crate::workflow::WorkflowMsg;
    let mut r = open(
        "workflow",
        |dir| {
            std::fs::write(
                dir.join(".agentmonitor/savedconfig.md"),
                "# Rules\nBe nice.\n",
            )
            .unwrap()
        },
        |_| {},
    );
    let _ = r.app.update(Message::Workflow(WorkflowMsg::OpenScreen));
    r.pump("the master file is loaded", 20, |a| {
        a.workflow_ui
            .values()
            .any(|u| u.target.is_some() && !u.raw_text.is_empty())
    });
    r.arm();
    let _ = r.app.update(Message::Workflow(WorkflowMsg::OpenReview));
    r.pump("the review input is ready", 20, |a| {
        a.workflow_ui
            .values()
            .any(|u| u.review_outbound_text().is_some() && u.review_input().is_some())
    });
    r.arm();
    let _ = r.app.update(Message::Workflow(WorkflowMsg::StartReview));
    let job = r.app.workflow_ui[&r.fid]
        .review_run
        .clone()
        .expect("a review started");
    let temp = r.running(&job, None, None);
    r.temp_done(&job, &temp, Some("# Findings\nAll fine.\n"));
    let done = r.finish(&job, AiJobPhase::Completed);
    assert!(!done.result.as_ref().unwrap().stale, "{done:?}");
    r.pump("the report is in the editor state", 20, |a| {
        a.workflow_ui.values().any(|u| u.review_report.is_some())
    });
    let report = r.app.workflow_ui[&r.fid].review_report.clone().unwrap();
    assert!(report.markdown.contains("All fine."));
    assert!(!r.app.workflow_ui[&r.fid].review_stale_source);

    // A restart: the UI has no report; the engine answers WorkflowReviewLast from disk.
    r.app.workflow_ui.get_mut(&r.fid).unwrap().review_report = None;
    let _ = r.app.update(Message::Workflow(WorkflowMsg::OpenReview));
    r.pump("the last report is restored", 20, |a| {
        a.workflow_ui.values().any(|u| u.review_report.is_some())
    });
    assert!(r.app.workflow_ui[&r.fid]
        .review_report
        .as_ref()
        .unwrap()
        .markdown
        .contains("All fine."));

    // A file that changes while the review runs: warning on the event, stale in the editor.
    r.arm();
    let _ = r.app.update(Message::Workflow(WorkflowMsg::StartReview));
    let job2 = r.app.workflow_ui[&r.fid].review_run.clone().unwrap();
    assert_ne!(job2, job);
    let temp2 = r.running(&job2, None, None);
    std::fs::write(
        r.dir.join(".agentmonitor/savedconfig.md"),
        "# Rules\nChanged.\n",
    )
    .unwrap();
    r.temp_done(&job2, &temp2, Some("# Findings\nLate.\n"));
    let late = r.finish(&job2, AiJobPhase::Completed);
    assert!(late.result.as_ref().unwrap().stale, "{late:?}");
    assert!(
        late.warnings.iter().any(|w| w.contains("savedconfig.md")),
        "{late:?}"
    );
    assert!(r.app.workflow_ui[&r.fid].review_stale_source);
}

/// Waiting (no free temp slot) and Refused (temps switched off) arrive with the engine's reason;
/// Cancel on a waiting job ends it.
#[test]
fn waiting_and_refused_jobs_carry_the_engine_reason_and_cancel_ends_a_waiting_job() {
    let mut r = open("waiting", |_| {}, |_| {});
    r.open_prd();
    r.engine(crate::bridge::EngineCommand::SetTemps {
        enabled: true,
        max: 0,
    });
    r.tick();
    std::thread::sleep(Duration::from_millis(200));
    r.send_ai(PrdAiMsg::ReviewAsk);
    r.send_ai(PrdAiMsg::ReviewStart);
    let job = r.panel().job.clone().unwrap();
    r.pump("waiting", 20, |a| {
        a.ai_ui.values().any(|u| {
            u.jobs
                .get(&job)
                .is_some_and(|j| j.phase == AiJobPhase::Waiting && j.reason.is_some())
        })
    });
    assert_eq!(
        r.job(&job).unwrap().reason.as_deref(),
        Some("Waiting for a temp slot (0 of 0 in use)")
    );
    assert!(r.app.ai_ui[&r.fid].active(AiJobKind::PrdReview).is_some());
    let _ = r.app.update(Message::AiJob(AiJobMsg::Cancel(job.clone())));
    r.finish(&job, AiJobPhase::Cancelled);
    assert!(r.app.ai_ui[&r.fid].active(AiJobKind::PrdReview).is_none());

    r.engine(crate::bridge::EngineCommand::SetTemps {
        enabled: false,
        max: 2,
    });
    r.tick();
    std::thread::sleep(Duration::from_millis(200));
    r.send_ai(PrdAiMsg::ReviewStart);
    let job2 = r.panel().job.clone().unwrap();
    let refused = r.finish(&job2, AiJobPhase::Refused);
    assert!(
        refused
            .reason
            .as_deref()
            .unwrap_or_default()
            .starts_with("Temps are switched off"),
        "{refused:?}"
    );
}

fn old_job(
    dir: &std::path::Path,
    job: &str,
    kind: am_core::ai_job::AiJobKind,
    edit: impl FnOnce(&mut am_core::ai_job::JobFile),
) {
    let job_dir = dir.join(".agentmonitor/ai-jobs").join(job);
    std::fs::create_dir_all(&job_dir).unwrap();
    let mut f = am_core::ai_job::JobFile {
        job: job.into(),
        kind: Some(kind),
        provider: "claude".into(),
        model: "m".into(),
        phase: am_core::ai_job::AiJobPhase::Running,
        started_at: Some("2026-12-23T10:00:00Z".into()),
        ..Default::default()
    };
    edit(&mut f);
    am_core::fsutil::atomic_write_json(&job_dir.join("job.json"), &f).unwrap();
}

/// A1.14 / A2.6: a PRD review a restart cut short is in the review panel of that PRD only.
#[test]
fn an_interrupted_prd_review_is_restored_in_the_panel_of_its_own_prd_only() {
    use am_core::ai_job::AiJobKind as K;
    let mut r = open(
        "interrupted-review",
        |dir| {
            old_job(dir, "old-own", K::PrdReview, |f| {
                f.prd = Some("PRD-1".into())
            });
            old_job(dir, "old-other", K::PrdReview, |f| {
                f.prd = Some("PRD-2".into())
            });
        },
        |_| {},
    );
    r.open_prd();
    r.send_ai(PrdAiMsg::ReviewAsk);
    r.pump("the interrupted review is listed", 20, |a| {
        a.ai_ui
            .values()
            .any(|u| u.jobs.contains_key("old-own") && u.jobs.contains_key("old-other"))
    });
    r.pump("the panel of PRD-1 shows its own job", 20, |a| {
        a.prd_ai
            .values()
            .any(|u| u.review.as_ref().is_some_and(|p| p.job.is_some()))
    });
    assert_eq!(r.panel().job.as_deref(), Some("old-own"));
    let e = r.job("old-own").unwrap();
    assert_eq!(e.phase, AiJobPhase::Interrupted);
    assert_eq!(e.prd.as_deref(), Some("PRD-1"));
    // Closing and reopening the panel finds it again; Run again starts a new review job.
    r.send_ai(PrdAiMsg::ReviewClose);
    r.send_ai(PrdAiMsg::ReviewAsk);
    assert_eq!(r.panel().job.as_deref(), Some("old-own"));
    r.send_ai(PrdAiMsg::ReviewStart);
    assert_ne!(r.panel().job.as_deref(), Some("old-own"));
}

/// A job file from before M27's fix has no PRD: it is listed, but no panel adopts it.
#[test]
fn an_old_review_job_file_without_a_prd_is_listed_but_no_panel_claims_it() {
    let mut r = open(
        "interrupted-old",
        |dir| {
            old_job(
                dir,
                "old-none",
                am_core::ai_job::AiJobKind::PrdReview,
                |_| {},
            )
        },
        |_| {},
    );
    r.open_prd();
    r.send_ai(PrdAiMsg::ReviewAsk);
    r.pump("listed", 20, |a| {
        a.ai_ui.values().any(|u| u.jobs.contains_key("old-none"))
    });
    assert!(r.panel().job.is_none());
}

/// A2.6: an interrupted generation keeps the prompt, template and models for Run again.
#[test]
fn an_interrupted_generation_keeps_prompt_template_and_models_for_run_again() {
    let mut r = open(
        "interrupted-gen",
        |dir| {
            old_job(dir, "old-gen", am_core::ai_job::AiJobKind::PrdWrite, |f| {
                f.model = "writer-x".into();
                f.generate = Some(am_core::ai_job::JobGen {
                    prompt: "Passkey sign-in for members".into(),
                    template: "blank".into(),
                    reviewer: Some(("claude".into(), "reviewer-y".into())),
                    regenerate_of: None,
                });
            })
        },
        |_| {},
    );
    r.send_ai(PrdAiMsg::GenOpen);
    r.pump("the form tracks the interrupted job", 20, |a| {
        a.prd_ai.values().any(|u| {
            u.gen
                .as_ref()
                .is_some_and(|g| g.job.as_deref() == Some("old-gen"))
        })
    });
    let g = r.prd_ai().gen.as_ref().unwrap();
    assert_eq!(g.prompt.text().trim(), "Passkey sign-in for members");
    assert_eq!(g.template, crate::prd_ai::GenTemplate::Blank);
    assert!(!g.no_review);
    assert_eq!(r.app.ai_choice(AiUse::PrdWriter).1, "writer-x");
    assert_eq!(r.app.ai_choice(AiUse::PrdReviewer).1, "reviewer-y");
    // What the user typed meanwhile is not overwritten by a later list.
}

/// A2.7: Regenerate writes from the template the draft came from, not always the built-in one.
#[test]
fn regenerate_uses_the_template_of_the_draft() {
    let mut r = open("regen-template", |_| {}, |_| {});
    r.send_ai(PrdAiMsg::GenOpen);
    r.send_ai(PrdAiMsg::GenPrompt(paste("A report page")));
    r.send_ai(PrdAiMsg::GenTemplate(crate::prd_ai::GenTemplate::Blank));
    r.send_ai(PrdAiMsg::GenNoReview(true));
    r.send_ai(PrdAiMsg::GenStart);
    let job = r.prd_ai().gen.as_ref().and_then(|g| g.job.clone()).unwrap();
    assert!(!r.job_dir(&job).join("context/template.md").exists());
    let temp = r.running(&job, None, None);
    r.temp_done(&job, &temp, Some("# Reports\n## Goals\nSee numbers.\n"));
    r.finish(&job, AiJobPhase::Completed);
    r.pump("the draft is listed", 20, |a| {
        a.ai_ui.values().any(|u| u.drafts.len() == 1)
    });
    let draft = r.app.ai_ui[&r.fid].drafts[0].clone();
    assert_eq!(draft.template, crate::ai_job::TemplateRef::Blank);
    r.send_ai(PrdAiMsg::DraftOpen(draft.draft.clone()));
    r.send_ai(PrdAiMsg::RegenOpen);
    r.send_ai(PrdAiMsg::RegenConfirm);
    let job2 = r.prd_ai().gen.as_ref().and_then(|g| g.job.clone()).unwrap();
    assert_ne!(job2, job);
    r.running(&job2, None, None);
    assert!(
        !r.job_dir(&job2).join("context/template.md").exists(),
        "Regenerate must not switch to the built-in template"
    );
    assert_eq!(
        r.job(&job2)
            .unwrap()
            .generate
            .as_ref()
            .map(|g| g.template.as_str()),
        Some("blank")
    );
}
