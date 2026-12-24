//! M27-BE3: AI jobs against a fake CLI that really runs (a shell in a pseudo-terminal), no account.
//!
//! Criteria (docs/plan-m27.md section 9): A1.7 (the CLI process is killed -> "stopped before it
//! reported" within 15 s), A1.9 (login refusal; usage-limit refusal with the reset time and no
//! note to the lead), and the unknown-model rule (a CLI that rejects the model ends as a clear
//! `Failed`, not a hang).

mod common;
use common::{cfg, project, Rig};

use am_core::limits::{LimitStatus, LimitWindowRecord, LimitsFile, ProviderLimitRecord};
use am_core::workflow::WorkflowTarget;
use am_engine::provider::{Capabilities, LaunchCtx, LaunchSpec, ProviderError, Telemetry};
use am_engine::provider_login::LoginState;
use am_engine::{
    AiJobEvent, AiJobInput, AiJobKind, AiJobPhase, AiJobRequest, EngineCommand, EngineConfig,
    EngineEvent, GenericProvider, Provider, WorkflowReviewTarget, WorkflowRevision,
};
use sha2::Digest;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A shell standing in for a CLI. The model `bogus` is rejected the way a real CLI does it: it
/// prints an error and exits at once. `login` is what the login check says (`None`: no check).
struct FakeCli {
    login: Option<LoginState>,
}

impl Provider for FakeCli {
    fn name(&self) -> &str {
        "fake"
    }
    fn launch(&self, ctx: &LaunchCtx) -> Result<LaunchSpec, ProviderError> {
        if ctx.agent.model == "bogus" {
            let (program, args) = if cfg!(windows) {
                (
                    "cmd.exe",
                    vec!["/c", "echo Error: unknown model bogus & exit 1"],
                )
            } else {
                (
                    "sh",
                    vec!["-c", "echo 'Error: unknown model bogus'; exit 1"],
                )
            };
            return Ok(LaunchSpec {
                program: program.into(),
                args: args.into_iter().map(str::to_owned).collect(),
                env: vec![],
                env_remove: vec![],
            });
        }
        GenericProvider {
            name: "fake".into(),
        }
        .launch(ctx)
    }
    fn uses_telemetry(&self) -> bool {
        false
    }
    fn parse_telemetry(&self, _line: &str) -> Option<Telemetry> {
        None
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            login_check: self.login.is_some(),
            ..GenericProvider {
                name: "fake".into(),
            }
            .capabilities()
        }
    }
    fn check_login(
        &self,
        _command: &str,
        _runner: &dyn am_engine::provider_login::Runner,
    ) -> LoginState {
        self.login.clone().unwrap_or(LoginState::NotRequired)
    }
}

struct W {
    r: Rig,
    cursor: usize,
}

fn rig(login: Option<LoginState>, limits: Option<LimitsFile>) -> W {
    let p = project();
    std::fs::write(p.join("AGENTS.md"), "# Rules\nBe nice.\n").unwrap();
    // The lead runs on another provider, so its start never touches the login or the limit of "fake".
    let settings = p.join(".agentmonitor").join("settings.json");
    let mut st: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    st["leadProvider"] = "tele".into();
    std::fs::write(&settings, st.to_string()).unwrap();
    let mut c: EngineConfig = cfg();
    c.start_sessions = true;
    c.trust_folders = false;
    c.providers = vec![Arc::new(FakeCli { login })];
    if let Some(file) = limits {
        let path = common::tmp("limits").join("limits.json");
        am_core::fsutil::atomic_write_json(&path, &file).unwrap();
        c.limits_path = Some(path);
        c.poll_limits = false;
    }
    W {
        r: Rig::open_with(&p, c),
        cursor: 0,
    }
}

impl W {
    fn request(&self, job: &str, model: &str) -> AiJobRequest {
        let bytes = std::fs::read(self.r.project.join("AGENTS.md")).unwrap();
        AiJobRequest {
            job: job.into(),
            kind: AiJobKind::WorkflowReview,
            provider: "fake".into(),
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
    fn start(&self, job: &str, model: &str) {
        self.r.h.send(EngineCommand::AiJobStart(Box::new(
            self.request(job, model),
        )));
    }
    fn wait_event(
        &mut self,
        job: &str,
        what: &str,
        secs: u64,
        pick: impl Fn(&AiJobEvent) -> bool,
    ) -> AiJobEvent {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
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
    fn job_dir(&self, job: &str) -> PathBuf {
        self.r.h.layout().ai_job(job)
    }
    fn temp_gone(&mut self, temp: &str) {
        let temp = temp.to_owned();
        self.r.wait("temp removed", |r| {
            !r.view().agents.iter().any(|a| a.record.id == temp)
        });
    }
}

fn limit_file(used: u8, resets_at: &str) -> LimitsFile {
    let mut file = LimitsFile::default();
    file.providers.insert(
        "fake".into(),
        ProviderLimitRecord {
            provider: "fake".into(),
            status: LimitStatus::Ok,
            checked_at: Some(am_core::fsutil::now_iso()),
            windows: vec![LimitWindowRecord {
                group: None,
                window: "5h".into(),
                used_pct: used,
                resets_at: Some(resets_at.into()),
            }],
            ..Default::default()
        },
    );
    file
}

/// A1.7: the CLI process of the job's temp is killed (no `done`): the job fails with "stopped
/// before it reported" within 15 s, and the temp and its folder are gone.
#[test]
fn a1_7_a_killed_cli_ends_the_job_as_stopped_before_it_reported_within_15_s() {
    let mut w = rig(None, None);
    w.start("kill", "m");
    let running = w.wait_event("kill", "Running with a temp", 30, |a| {
        a.phase == AiJobPhase::Running && a.temp.is_some()
    });
    let temp = running.temp.unwrap();
    // the engine saw it alive; now the process dies without a report
    let session = w.r.h.terminal(&temp).expect("the temp has a terminal");
    assert!(session.pid().is_some());
    let killed = Instant::now();
    session.kill();
    let failed = w.wait_event("kill", "Failed", 15, |a| a.phase == AiJobPhase::Failed);
    assert!(
        killed.elapsed() < Duration::from_secs(15),
        "took {:?}",
        killed.elapsed()
    );
    assert!(
        failed
            .reason
            .as_deref()
            .unwrap_or_default()
            .starts_with("The AI agent stopped before it reported"),
        "{failed:?}"
    );
    assert!(failed.result.is_none());
    w.temp_gone(&temp);
    // no review was saved
    assert!(!w.r.h.layout().workflow_review().exists());
    w.r.h.shutdown();
}

/// Unknown model: a CLI that rejects it and exits at once (before any tick saw it alive) still
/// ends as `Failed` after the exit grace, with the CLI's last line in the reason; no hang until
/// the 15 min timeout.
#[test]
fn an_unknown_model_that_the_cli_rejects_ends_as_failed_not_as_a_hang() {
    let mut w = rig(None, None);
    w.start("bogus", "bogus");
    let failed = w.wait_event("bogus", "Failed", 25, |a| a.phase == AiJobPhase::Failed);
    let reason = failed.reason.clone().unwrap_or_default();
    assert!(
        reason.starts_with("The AI agent stopped before it reported"),
        "{failed:?}"
    );
    assert!(reason.contains("unknown model bogus"), "{reason}");
    assert!(failed.result.is_none());
    w.r.h.shutdown();
}

/// A1.9 (login, checked at the start): the login state is already known to be "not logged in"
/// (the user's own earlier check): the job is refused with the CLI's words and no temp starts.
#[test]
fn a1_9_a_known_logged_out_provider_refuses_the_job_before_any_temp_starts() {
    let mut w = rig(Some(LoginState::NotLoggedIn("sign in please".into())), None);
    // another agent on the provider made the engine learn the login state
    w.r.create("Ann", "fake");
    w.r.wait("login known", |r| {
        r.view()
            .agents
            .iter()
            .any(|a| a.record.id == "ann" && a.not_logged_in.is_some())
    });
    w.start("login-known", "m");
    let refused = w.wait_event("login-known", "Refused", 25, |a| {
        a.phase == AiJobPhase::Refused
    });
    assert_eq!(
        refused.reason.as_deref(),
        Some("Not logged in to fake: sign in please"),
        "{refused:?}"
    );
    assert!(refused.temp.is_none());
    assert!(w.r.view().agents.iter().all(|a| !a.record.is_ai_job()));
    w.r.h.shutdown();
}

/// A1.9 (login, found by the temp's own check): the first the engine hears of the login is the
/// job's temp: the job fails at once with the CLI's words, no terminal is opened and the temp goes.
#[test]
fn a1_9_a_logged_out_provider_found_by_the_temps_check_fails_the_job_with_the_login_text() {
    let mut w = rig(Some(LoginState::NotLoggedIn("sign in please".into())), None);
    w.start("login", "m");
    let failed = w.wait_event("login", "Failed", 25, |a| a.phase == AiJobPhase::Failed);
    assert_eq!(
        failed.reason.as_deref(),
        Some("Not logged in to fake: sign in please"),
        "{failed:?}"
    );
    let temp =
        w.r.events
            .iter()
            .find_map(|e| match e {
                EngineEvent::AiJob(a) if a.job == "login" => a.temp.clone(),
                _ => None,
            })
            .expect("the job had a temp");
    assert!(w.r.h.terminal(&temp).is_none(), "no terminal was opened");
    w.temp_gone(&temp);
    assert!(!w.r.h.layout().workflow_review().exists());
    w.r.h.shutdown();
}

/// A1.9 (limit): a usage window at 97 % refuses the job with the limit text and the reset time,
/// starts no temp and sends no note to the lead.
#[test]
fn a1_9_a_usage_limit_refuses_the_job_with_the_reset_time_and_does_not_note_the_lead() {
    let resets = (chrono::Utc::now() + chrono::Duration::hours(2))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let mut w = rig(None, Some(limit_file(97, &resets)));
    w.start("limit", "m");
    let refused = w.wait_event("limit", "Refused", 25, |a| a.phase == AiJobPhase::Refused);
    let reason = refused.reason.clone().unwrap_or_default();
    assert!(reason.contains("limit reached (fake)"), "{reason}");
    assert!(reason.contains("97%"), "{reason}");
    assert!(
        reason.contains("resets at"),
        "the reset time is shown: {reason}"
    );
    assert!(refused.result.is_none());
    // let the engine settle, then: no AI temp exists, no job folder is left, the lead heard nothing
    std::thread::sleep(Duration::from_millis(600));
    let view = w.r.view();
    assert!(view.agents.iter().all(|a| !a.record.is_ai_job()));
    assert!(!w.job_dir("limit").exists());
    let notes: Vec<String> =
        w.r.h
            .messages("lead")
            .iter()
            .map(|m| format!("{} {}", m.message.subject, m.message.body))
            .filter(|t| t.to_lowercase().contains("limit"))
            .collect();
    assert!(notes.is_empty(), "the lead was told: {notes:?}");
    w.r.h.shutdown();
}

/// Re-review note: a start refused by the usage limit keeps the interrupted job for "Run again".
#[test]
fn a_refused_start_keeps_the_interrupted_job() {
    let resets = (chrono::Utc::now() + chrono::Duration::hours(2))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let mut w = rig(None, Some(limit_file(97, &resets)));
    let old = w.job_dir("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("job.json"),
        serde_json::json!({ "job": "old", "kind": "WorkflowReview", "provider": "fake", "model": "m", "phase": "Interrupted" }).to_string(),
    )
    .unwrap();
    w.start("limit", "m");
    w.wait_event("limit", "Refused", 25, |a| a.phase == AiJobPhase::Refused);
    assert!(old.join("job.json").is_file());
    w.r.h.shutdown();
}
