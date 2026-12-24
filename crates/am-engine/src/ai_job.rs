//! AI jobs run by temps (M27, plan-m27.md section 1): the one service that starts, watches and
//! ends an AI temp. Workflow review, PRD review and PRD generation are thin callers
//! (`workflow_review.rs`, `prd_ai.rs`).
//!
//! ```text
//! AiJobStart -> checks, input bundle in ai-jobs/<job>/ -> start_temp_with(duty "ai-job")
//! temp writes out.md, sends done -> router (consume) -> teardown -> ai_job_temp_ended
//!   -> out.md check, hash watch -> kind finish (save report / draft) -> EngineEvent::AiJob
//! ```
//!
//! The temp's `done` is never a chat post and wakes nobody: only [`Floor::ai_job_on_done`] and
//! [`Floor::ai_job_temp_ended`] read the job-to-temp map, so a stray `done` from any other agent
//! is never taken as a result.
use crate::api::*;
use crate::floor::Floor;
use crate::workflow::sha256_hex;
use am_core::ai_job::{check_output, extract_rewrite, JobFile, JobGen, DUTY_AI_JOB, OUT_INVALID};
use am_core::eventlog::EventKind;
use am_core::fsutil::{atomic_write, atomic_write_json, now_iso};
use am_core::spawn::SpawnRequest;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const TEMPS_OFF: &str =
    "Temps are switched off (Guardrails → Temps). Turn them on to run AI reviews.";
/// A failed job's folder is kept this long so its log can be read.
const KEEP_FAILED: Duration = Duration::from_secs(24 * 3600);

/// One file whose bytes are hashed before the job and after it (plan 1.5).
#[derive(Debug, Clone)]
pub(crate) struct Watch {
    pub label: String,
    pub path: PathBuf,
    /// The job reviewed this file: a change makes the report stale.
    pub reviewed: bool,
}

/// What a caller hands the service for one temp run.
#[derive(Debug, Default)]
pub(crate) struct Bundle {
    /// Exactly what the temp reviews or writes from.
    pub input_md: String,
    /// `context/<name>` copies.
    pub context: Vec<(String, Vec<u8>)>,
    pub watch: Vec<Watch>,
    pub ctx: JobCtx,
}

/// Per-kind data the finishing step needs.
#[derive(Debug, Clone, Default)]
pub(crate) enum JobCtx {
    #[default]
    None,
    Workflow {
        target: WorkflowReviewTarget,
        revisions: Vec<WorkflowRevision>,
        draft_hash: Option<String>,
    },
    Prd {
        id: String,
        /// Hash of the saved PRD file when the job started.
        hash: String,
    },
    Generate {
        prompt: String,
        template: String,
        reviewer: Option<(String, String)>,
        regenerate_of: Option<String>,
        /// The writer's text, kept while the reviewer runs.
        written: Option<String>,
        title: Option<String>,
    },
}

/// What a kind's finishing step decides.
pub(crate) enum Finish {
    Done(AiJobResult),
    /// A second temp for the same job (generation: the reviewer).
    Chain {
        kind: AiJobKind,
        provider: String,
        model: String,
        bundle: Box<Bundle>,
        step: String,
        ctx: JobCtx,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum End {
    Cancelled,
    Timeout(Duration),
    /// The CLI ended without a report; the last screen line (an unknown model, a usage error).
    Crashed(Option<String>),
    Login(String),
    Failed(String),
}

pub(crate) struct JobRun {
    pub id: String,
    pub kind: AiJobKind,
    pub provider: String,
    pub model: String,
    pub phase: AiJobPhase,
    pub step: Option<String>,
    pub temp: Option<String>,
    pub ctx: JobCtx,
    pub watch: Vec<Watch>,
    pub hashes: BTreeMap<String, String>,
    pub started: Option<Instant>,
    pub started_iso: Option<String>,
    pub created_iso: String,
    pub warnings: Vec<String>,
    /// The PRD of a PRD review.
    pub prd: Option<String>,
    /// The request of a PRD generation.
    pub generate: Option<JobGen>,
    wait_reason: Option<String>,
    seen_alive: bool,
    dead_since: Option<Instant>,
    end: Option<End>,
}

/// The last non-empty line of a terminal screen, cut to 160 characters.
fn last_screen_line(text: &str) -> Option<String> {
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(160).collect())
}

impl JobRun {
    pub(crate) fn event(
        &self,
        phase: AiJobPhase,
        reason: Option<String>,
        result: Option<AiJobResult>,
    ) -> AiJobEvent {
        AiJobEvent {
            job: self.id.clone(),
            kind: self.kind,
            phase,
            step: self.step.clone(),
            reason,
            temp: self.temp.clone(),
            started_at: self.started_iso.clone(),
            provider: self.provider.clone(),
            model: self.model.clone(),
            result,
            warnings: self.warnings.clone(),
            prd: self.prd.clone(),
            generate: self.generate.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct AiJobs {
    pub(crate) jobs: Vec<JobRun>,
    /// The limit text of the last refused start (to tell a limit from another start error).
    last_limit: Option<String>,
}

impl AiJobs {
    fn by_temp(&self, temp: &str) -> Option<usize> {
        self.jobs
            .iter()
            .position(|j| j.temp.as_deref() == Some(temp))
    }
    fn busy(&self, kind: AiJobKind) -> bool {
        self.jobs.iter().any(|j| j.kind.slot() == kind.slot())
    }
}

fn read_hash(path: &std::path::Path) -> String {
    std::fs::read(path)
        .map(|b| sha256_hex(&b))
        .unwrap_or_default()
}

impl Floor {
    fn ai_refuse(&self, req: &AiJobRequest, reason: impl Into<String>) {
        self.emit(EngineEvent::AiJob(Box::new(AiJobEvent {
            job: req.job.clone(),
            kind: req.kind,
            phase: AiJobPhase::Refused,
            step: None,
            reason: Some(reason.into()),
            temp: None,
            started_at: None,
            provider: req.provider.clone(),
            model: req.model.clone(),
            result: None,
            warnings: Vec::new(),
            prd: None,
            generate: None,
        })));
    }

    fn ai_timeout_for(&self, kind: AiJobKind) -> Duration {
        match kind {
            AiJobKind::PrdWrite => self.cfg.ai_write_timeout,
            _ => self.cfg.ai_review_timeout,
        }
    }

    fn ai_save_job_file(&self, j: &JobRun, phase: AiJobPhase, reason: Option<&str>) {
        let dir = self.layout.ai_job(&j.id);
        if !dir.is_dir() {
            return;
        }
        let file = JobFile {
            job: j.id.clone(),
            kind: Some(j.kind),
            provider: j.provider.clone(),
            model: j.model.clone(),
            temp: j.temp.clone(),
            phase,
            step: j.step.clone(),
            reason: reason.map(str::to_owned),
            created_at: j.created_iso.clone(),
            started_at: j.started_iso.clone(),
            ended_at: phase.is_final().then(now_iso),
            input_hashes: j.hashes.clone(),
            prd: j.prd.clone(),
            generate: j.generate.clone(),
        };
        let res = atomic_write_json(&dir.join("job.json"), &file);
        self.note_err("router.file", None, "write job.json", res);
    }

    fn ai_emit(
        &self,
        j: &JobRun,
        phase: AiJobPhase,
        reason: Option<String>,
        r: Option<AiJobResult>,
    ) {
        self.ai_save_job_file(j, phase, reason.as_deref());
        self.emit(EngineEvent::AiJob(Box::new(j.event(phase, reason, r))));
    }

    /// Writes `input.md` and `context/` of the job folder.
    fn ai_write_bundle(&self, id: &str, b: &Bundle) -> Result<(), String> {
        let dir = self.layout.ai_job(id);
        let ctx = dir.join("context");
        std::fs::create_dir_all(&ctx).map_err(|e| e.to_string())?;
        atomic_write(&dir.join("input.md"), b.input_md.as_bytes()).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(dir.join("out.md"));
        for (name, bytes) in &b.context {
            let safe: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || "._-".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            atomic_write(&ctx.join(safe), bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Adds the files every job watches and the common context copies.
    fn ai_common(&self, b: &mut Bundle) {
        for (label, path) in [
            ("board.md", self.layout.board_md()),
            ("tasks.json", self.layout.tasks()),
        ] {
            if let Ok(bytes) = std::fs::read(&path) {
                b.context.push((label.to_owned(), bytes));
            }
            b.watch.push(Watch {
                label: label.to_owned(),
                path,
                reviewed: false,
            });
        }
    }

    fn ai_bundle(&mut self, req: &AiJobRequest) -> Result<Bundle, String> {
        let mut b = match &req.input {
            AiJobInput::Workflow {
                target,
                expected,
                draft,
            } => crate::workflow_review::job_bundle(self, *target, expected, draft.clone())?,
            _ => crate::prd_ai::job_bundle(self, req)?,
        };
        self.ai_common(&mut b);
        Ok(b)
    }

    // ---- start -------------------------------------------------------------------------

    pub(crate) fn ai_job_start(&mut self, req: AiJobRequest) {
        // The id names the job folder.
        if !crate::prd_ai::safe_name(&req.job) {
            return self.ai_refuse(&req, "Invalid job id.");
        }
        if req.provider.trim().is_empty() || req.model.trim().is_empty() {
            return self.ai_refuse(&req, "Choose a provider and a model.");
        }
        if req.kind == AiJobKind::PrdGenerateReview {
            return self.ai_refuse(
                &req,
                "A generation review starts by itself after the writer.",
            );
        }
        if self.ai_jobs.jobs.iter().any(|j| j.id == req.job) {
            return self.ai_refuse(&req, "This job id is already in use.");
        }
        if self.ai_jobs.busy(req.kind) {
            let what = req.kind.label();
            let a = if what.starts_with(|c: char| "aeiou".contains(c)) {
                "An"
            } else {
                "A"
            };
            return self.ai_refuse(&req, format!("{a} {what} is already running."));
        }
        if !self.settings.temps_enabled {
            return self.ai_refuse(&req, TEMPS_OFF);
        }
        let reviewer = match &req.input {
            AiJobInput::Generate { reviewer, .. } => reviewer.as_ref(),
            _ => None,
        };
        for (provider, model) in [Some((&req.provider, &req.model))]
            .into_iter()
            .chain([reviewer.map(|(p, m)| (p, m))])
            .flatten()
        {
            // a blank reviewer choice has its own message in the input check
            if provider.trim().is_empty() || model.trim().is_empty() {
                continue;
            }
            if let Err(e) = self.ai_check_model(provider, model) {
                return self.ai_refuse(&req, e);
            }
        }
        if let Some(crate::provider_login::LoginState::NotLoggedIn(why)) =
            self.login.peek(&req.provider, Instant::now())
        {
            return self.ai_refuse(&req, format!("Not logged in to {}: {why}", req.provider));
        }
        let bundle = match self.ai_bundle(&req) {
            Ok(b) => b,
            Err(e) => return self.ai_refuse(&req, e),
        };
        if let Err(e) = self.ai_write_bundle(&req.job, &bundle) {
            return self.ai_refuse(&req, format!("Cannot prepare the job folder: {e}"));
        }
        let hashes = bundle
            .watch
            .iter()
            .map(|w| (w.label.clone(), read_hash(&w.path)))
            .collect();
        let step = (req.kind == AiJobKind::PrdWrite).then(|| "writing".to_owned());
        let job = JobRun {
            id: req.job.clone(),
            kind: req.kind,
            provider: req.provider.clone(),
            model: req.model.clone(),
            phase: AiJobPhase::Waiting,
            step,
            temp: None,
            ctx: bundle.ctx,
            watch: bundle.watch,
            hashes,
            started: None,
            started_iso: None,
            created_iso: now_iso(),
            warnings: Vec::new(),
            prd: match &req.input {
                AiJobInput::Prd { id, .. } => Some(id.clone()),
                _ => None,
            },
            generate: match &req.input {
                AiJobInput::Generate {
                    prompt,
                    template,
                    reviewer,
                    regenerate_of,
                } => Some(JobGen {
                    prompt: prompt.clone(),
                    template: template.to_code(),
                    reviewer: reviewer.clone(),
                    regenerate_of: regenerate_of.clone(),
                }),
                _ => None,
            },
            wait_reason: None,
            seen_alive: false,
            dead_since: None,
            end: None,
        };
        self.ai_save_job_file(&job, AiJobPhase::Waiting, None);
        let id = job.id.clone();
        self.ai_jobs.jobs.push(job);
        self.ai_try_start(&id);
    }

    /// The provider must be one the app knows and the model one of its configured list: the
    /// user's own list, else the live and built-in ones. `default` and the provider's default
    /// model are always valid. Claude Code and Antigravity follow the rule of the orchestrator's
    /// model setting; a provider whose list the engine does not know takes any name.
    fn ai_check_model(&self, provider: &str, model: &str) -> Result<(), String> {
        let key = crate::provider_screen::canonical(provider);
        let known = crate::provider_registry::PROVIDER_NAMES.contains(&key.as_str())
            || self.settings.provider_commands.contains_key(&key)
            || self
                .cfg
                .providers
                .iter()
                .any(|p| p.name().eq_ignore_ascii_case(&key));
        if !known {
            return Err(format!(
                "`{provider}` is not a provider set up in this app."
            ));
        }
        let setting = self.cfg.provider_settings.get(&key);
        let model = model.trim();
        if model.eq_ignore_ascii_case("default")
            || setting.is_some_and(|s| s.default_model.trim().eq_ignore_ascii_case(model))
        {
            return Ok(());
        }
        let custom = setting.map(|s| s.models.clone()).unwrap_or_default();
        let custom: Vec<String> = custom
            .iter()
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty())
            .collect();
        if custom.iter().any(|m| m.eq_ignore_ascii_case(model)) {
            return Ok(());
        }
        if key == "claude" || key == "antigravity" {
            return am_core::models::validate_model(&key, model, &custom).map(|_| ());
        }
        let unlisted = || {
            Err(format!(
                "`{model}` is not in the model list of {provider} (Providers)."
            ))
        };
        if !custom.is_empty() {
            return unlisted();
        }
        let Some(row) = self.providers.infos().into_iter().find(|i| i.name == key) else {
            return Ok(());
        };
        let builtin = am_core::models::builtin_models(&key);
        // No live list known for a CLI with its own catalogue: the engine cannot judge the name.
        let open_list = key == "custom"
            || (matches!(key.as_str(), "codex" | "opencode" | "opencode-go")
                && row.models == builtin);
        if open_list
            || row
                .models
                .iter()
                .chain(&builtin)
                .any(|m| m.eq_ignore_ascii_case(model))
        {
            Ok(())
        } else {
            unlisted()
        }
    }

    /// A new run of the same thing (Run again) replaces the interrupted job once its own temp
    /// runs: the folder goes, so it does not come back at the next restart. A start that is
    /// refused or given up keeps it, and so keeps "Run again".
    fn ai_forget_interrupted(&self, kind: AiJobKind, prd: Option<&str>) {
        let Ok(rd) = std::fs::read_dir(self.layout.ai_jobs()) else {
            return;
        };
        for e in rd.flatten() {
            let dir = e.path();
            let Ok(jf) = am_core::fsutil::read_json::<JobFile>(&dir.join("job.json")) else {
                continue;
            };
            let same = jf.phase == AiJobPhase::Interrupted
                && jf.kind.is_some_and(|k| k.slot() == kind.slot())
                && (kind != AiJobKind::PrdReview || jf.prd.as_deref() == prd);
            if same {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }

    /// Starts the temp of a waiting job when a slot is free.
    fn ai_try_start(&mut self, id: &str) {
        let Some(pos) = self.ai_jobs.jobs.iter().position(|j| j.id == id) else {
            return;
        };
        if self.ai_jobs.jobs[pos].phase != AiJobPhase::Waiting {
            return;
        }
        // Also a job that waits for a slot, or for its reviewer step, obeys the switch.
        if !self.settings.temps_enabled {
            let j = self.ai_jobs.jobs.remove(pos);
            return self.ai_finish_job(j, AiJobPhase::Refused, Some(TEMPS_OFF.into()), None);
        }
        let max = self.settings.max_temps as usize;
        let used = self.running_temp_count();
        if used >= max {
            let why = format!("Waiting for a temp slot ({used} of {max} in use)");
            let j = &mut self.ai_jobs.jobs[pos];
            if j.wait_reason.as_deref() != Some(why.as_str()) {
                j.wait_reason = Some(why.clone());
                let ev = j.event(AiJobPhase::Waiting, Some(why), None);
                self.emit(EngineEvent::AiJob(Box::new(ev)));
            }
            return;
        }
        let (kind, step, provider, model) = {
            let j = &self.ai_jobs.jobs[pos];
            (j.kind, j.step.clone(), j.provider.clone(), j.model.clone())
        };
        let dir = self.layout.ai_job(id);
        let text = crate::ai_job_brief::brief(kind, &dir, step.as_deref());
        let req = SpawnRequest {
            objective: text.clone(),
            cwd: self.layout.ai_jobs(),
            name: Some(
                if matches!(kind, AiJobKind::PrdWrite) {
                    "AI PRD writer"
                } else {
                    "AI review"
                }
                .into(),
            ),
            provider: Some(provider),
            command: None,
            model: Some(model),
            isolate: Some(false),
            token_cap: None,
            skip_permissions: None,
        };
        self.ai_jobs.last_limit = None;
        let prompt = move |_: &am_core::registry::AgentRecord| text.clone();
        match self.start_temp_with(&req, "user", DUTY_AI_JOB, Some(&prompt)) {
            Ok(info) => {
                let temp = info
                    .get("tempId")
                    .and_then(|t| t.as_str())
                    .unwrap_or_default()
                    .to_owned();
                let no_sessions = !self.cfg.start_sessions;
                let j = &mut self.ai_jobs.jobs[pos];
                j.temp = Some(temp.clone());
                j.started = Some(Instant::now());
                j.started_iso = Some(now_iso());
                j.wait_reason = None;
                j.phase = if no_sessions {
                    AiJobPhase::Running
                } else {
                    AiJobPhase::Starting
                };
                let (phase, ev) = (j.phase, j.event(j.phase, None, None));
                let (kind, prd) = (j.kind, j.prd.clone());
                self.ai_save_job_file(&self.ai_jobs.jobs[pos], phase, None);
                // With no sessions to start, the temp is running as soon as it exists.
                if no_sessions {
                    self.ai_forget_interrupted(kind, prd.as_deref());
                }
                self.emit(EngineEvent::AiJob(Box::new(ev)));
                self.log(
                    EventKind::TempStart,
                    Some(&temp),
                    json!({ "duty": DUTY_AI_JOB, "job": id, "kind": format!("{kind:?}") }),
                );
            }
            Err(e) => {
                let j = self.ai_jobs.jobs.remove(pos);
                let limit = self.ai_jobs.last_limit.take().is_some_and(|l| l == e);
                let phase = if limit {
                    AiJobPhase::Refused
                } else {
                    AiJobPhase::Failed
                };
                let reason = if limit {
                    e
                } else {
                    format!("Cannot start the AI agent: {e}")
                };
                self.ai_finish_job(j, phase, Some(reason), None);
            }
        }
    }

    /// A limit refusal of an `ai-job` temp is quiet: no note to the lead (plan 1.4).
    pub(crate) fn drop_ai_job_by_limit(
        &mut self,
        rec: &am_core::registry::AgentRecord,
        why: &str,
    ) -> String {
        self.ai_jobs.last_limit = Some(why.to_owned());
        let id = rec.id.clone();
        self.teardown_start(
            &id,
            "usage limit reached",
            crate::teardown::TeardownOnDone::None,
        );
        self.log(
            EventKind::Limit,
            Some(&id),
            json!({ "level": "start-blocked", "reason": why, "temp": true, "duty": rec.duty }),
        );
        why.to_owned()
    }

    // ---- cancel, done, end -----------------------------------------------------------

    pub(crate) fn ai_job_cancel(&mut self, job: String) {
        let Some(pos) = self.ai_jobs.jobs.iter().position(|j| j.id == job) else {
            return;
        };
        match self.ai_jobs.jobs[pos].temp.clone() {
            None => {
                let j = self.ai_jobs.jobs.remove(pos);
                self.ai_finish_job(j, AiJobPhase::Cancelled, None, None);
            }
            Some(temp) => {
                self.ai_jobs.jobs[pos].end = Some(End::Cancelled);
                self.teardown_start(&temp, "cancelled", crate::teardown::TeardownOnDone::None);
            }
        }
    }

    /// True when `agent` is the live temp of a job (the router asks before it treats a `done`).
    pub(crate) fn ai_job_owns(&self, agent: &str) -> bool {
        self.ai_jobs.by_temp(agent).is_some()
            && self.registry.get(agent).is_some_and(|r| r.is_ai_job())
    }

    /// The temp reported `done`: the job's result is what `out.md` holds; the temp is torn down.
    pub(crate) fn ai_job_on_done(&mut self, agent: &str) {
        self.teardown_start(agent, "done", crate::teardown::TeardownOnDone::None);
    }

    /// A temp was torn down (`remove_temp`): when it was a job's, the job ends.
    pub(crate) fn ai_job_temp_ended(&mut self, temp: &str, why: &str) {
        let Some(pos) = self.ai_jobs.by_temp(temp) else {
            return;
        };
        let mut job = self.ai_jobs.jobs.remove(pos);
        job.temp = None;
        let (changed, stale) = self.ai_hash_check(&job);
        job.warnings.extend(changed);
        let end = job.end.take();
        let out = self.layout.ai_job(&job.id).join("out.md");
        let outcome: Result<(), (AiJobPhase, String)> = match end {
            Some(End::Cancelled) => Err((AiJobPhase::Cancelled, String::new())),
            Some(End::Timeout(d)) => Err((
                AiJobPhase::Failed,
                format!("Timed out after {} min", (d.as_secs() / 60).max(1)),
            )),
            Some(End::Crashed(tail)) => Err((
                AiJobPhase::Failed,
                match tail {
                    Some(t) => format!("The AI agent stopped before it reported ({t})"),
                    None => "The AI agent stopped before it reported".into(),
                },
            )),
            Some(End::Login(r)) => Err((
                AiJobPhase::Failed,
                format!("Not logged in to {}: {r}", job.provider),
            )),
            Some(End::Failed(r)) => Err((AiJobPhase::Failed, r)),
            None => match why {
                "done" => Ok(()),
                "usage limit reached" => Err((
                    AiJobPhase::Refused,
                    self.ai_jobs
                        .last_limit
                        .take()
                        .unwrap_or_else(|| why.to_owned()),
                )),
                "stopped" | "shutdown" | "floor closed" => {
                    Err((AiJobPhase::Interrupted, "The AI agent was stopped".into()))
                }
                other => Err((
                    AiJobPhase::Failed,
                    format!("The AI agent ended ({other}) before it reported"),
                )),
            },
        };
        match outcome {
            Err((phase, reason)) => {
                let reason = (!reason.is_empty()).then_some(reason);
                self.ai_finish_job(job, phase, reason, None);
            }
            Ok(()) => {
                let text = std::fs::read(&out)
                    .map_err(|_| OUT_INVALID)
                    .and_then(|b| check_output(&b));
                match text {
                    Err(e) => self.ai_finish_job(job, AiJobPhase::Failed, Some(e.to_owned()), None),
                    Ok(text) => self.ai_complete(job, text, stale),
                }
            }
        }
    }

    /// The app itself just created `path` with `bytes` (the workflow auto-replicate runs when a
    /// temp starts). A running job that watched the file as missing takes these bytes as its
    /// starting point, so the app's own write is never blamed on the AI agent. Any later change
    /// (and any file that appeared by someone else's hand) still differs from this hash.
    pub(crate) fn ai_note_own_write(&mut self, path: &std::path::Path, bytes: &[u8]) {
        let hash = sha256_hex(bytes);
        for job in &mut self.ai_jobs.jobs {
            for w in &job.watch {
                if w.path == path && job.hashes.get(&w.label).is_none_or(|h| h.is_empty()) {
                    job.hashes.insert(w.label.clone(), hash.clone());
                }
            }
        }
    }

    /// Hash the watch set again: a warning per changed file and whether a reviewed file changed.
    fn ai_hash_check(&self, job: &JobRun) -> (Vec<String>, bool) {
        let mut warnings = Vec::new();
        let mut stale = false;
        for w in &job.watch {
            let before = job.hashes.get(&w.label).cloned().unwrap_or_default();
            if read_hash(&w.path) != before {
                warnings.push(format!(
                    "`{}` changed while the job ran (by the AI agent or someone else). Nothing was restored. Check the file.",
                    w.label
                ));
                stale |= w.reviewed;
            }
        }
        (warnings, stale)
    }

    fn ai_complete(&mut self, mut job: JobRun, text: String, stale: bool) {
        let mut base = AiJobResult {
            markdown: text,
            stale,
            ..Default::default()
        };
        let tag = match job.kind {
            AiJobKind::WorkflowReview => Some(am_core::ai_job::TAG_WORKFLOW_REWRITE),
            AiJobKind::PrdReview | AiJobKind::PrdGenerateReview => {
                Some(am_core::ai_job::TAG_PRD_REWRITE)
            }
            AiJobKind::PrdWrite => None,
        };
        if let Some(tag) = tag {
            match extract_rewrite(&base.markdown, tag) {
                Ok(r) => base.rewrite = r,
                Err(e) => job.warnings.push(format!("Rewrite ignored: {e}")),
            }
        }
        let finish = match job.kind {
            AiJobKind::WorkflowReview => crate::workflow_review::job_finish(self, &mut job, base),
            _ => crate::prd_ai::job_finish(self, &mut job, base),
        };
        match finish {
            Err(e) => self.ai_finish_job(job, AiJobPhase::Failed, Some(e), None),
            Ok(Finish::Done(result)) => {
                self.ai_finish_job(job, AiJobPhase::Completed, None, Some(result))
            }
            Ok(Finish::Chain {
                kind,
                provider,
                model,
                mut bundle,
                step,
                ctx,
            }) => {
                // The second temp gets, and is watched against, the board and the cards too.
                self.ai_common(&mut bundle);
                if let Err(e) = self.ai_write_bundle(&job.id, &bundle) {
                    let reason = format!("Cannot prepare the next step: {e}");
                    return self.ai_finish_job(job, AiJobPhase::Failed, Some(reason), None);
                }
                job.hashes = bundle
                    .watch
                    .iter()
                    .map(|w| (w.label.clone(), read_hash(&w.path)))
                    .collect();
                job.watch = bundle.watch;
                job.kind = kind;
                job.provider = provider;
                job.model = model;
                job.step = Some(step);
                job.ctx = ctx;
                job.phase = AiJobPhase::Waiting;
                job.wait_reason = None;
                job.seen_alive = false;
                job.dead_since = None;
                job.started = None;
                let id = job.id.clone();
                self.ai_jobs.jobs.push(job);
                self.ai_try_start(&id);
            }
        }
    }

    /// Emits the end of a job, cleans its folder (a failed one stays 24 h).
    pub(crate) fn ai_finish_job(
        &mut self,
        job: JobRun,
        phase: AiJobPhase,
        reason: Option<String>,
        result: Option<AiJobResult>,
    ) {
        self.ai_emit(&job, phase, reason.clone(), result);
        self.log(
            EventKind::TempDone,
            None,
            json!({ "duty": DUTY_AI_JOB, "job": job.id, "phase": format!("{phase:?}"), "reason": reason }),
        );
        if phase != AiJobPhase::Failed && phase != AiJobPhase::Interrupted {
            let _ = std::fs::remove_dir_all(self.layout.ai_job(&job.id));
        }
    }

    // ---- tick, sweep, close, list ------------------------------------------------------

    pub(crate) fn ai_job_tick(&mut self) {
        if self.ai_jobs.jobs.is_empty() {
            return;
        }
        let waiting: Vec<String> = self
            .ai_jobs
            .jobs
            .iter()
            .filter(|j| j.phase == AiJobPhase::Waiting)
            .map(|j| j.id.clone())
            .collect();
        for id in waiting {
            self.ai_try_start(&id);
        }
        let grace = self.cfg.ai_job_exit_grace;
        let ids: Vec<String> = self.ai_jobs.jobs.iter().map(|j| j.id.clone()).collect();
        for id in ids {
            let Some(pos) = self.ai_jobs.jobs.iter().position(|j| j.id == id) else {
                continue;
            };
            let Some(temp) = self.ai_jobs.jobs[pos].temp.clone() else {
                continue;
            };
            if self.teardowns.is_tearing_down(&temp) {
                continue;
            }
            let limit = self.ai_timeout_for(self.ai_jobs.jobs[pos].kind);
            // `had_session`: the CLI was started, so a dead session is a CLI that ended, also when
            // it ended before a tick ever saw it alive (an unknown model exits at once).
            let (alive, had_session, tail, not_logged_in, start_error) = match self.rts.get(&temp) {
                Some(rt) => (
                    rt.alive(),
                    rt.session.is_some(),
                    rt.session
                        .as_ref()
                        .and_then(|s| last_screen_line(&s.text())),
                    rt.not_logged_in.clone(),
                    rt.start_error.clone(),
                ),
                None => (false, false, None, None, None),
            };
            let j = &mut self.ai_jobs.jobs[pos];
            let mut end: Option<(End, &str)> = None;
            if let Some(r) = not_logged_in {
                end = Some((End::Login(r), "not logged in"));
            } else if let Some(e) = start_error.filter(|_| !alive) {
                end = Some((
                    End::Failed(format!("Cannot start the AI agent: {e}")),
                    "start failed",
                ));
            } else if j.started.is_some_and(|t| t.elapsed() >= limit) {
                end = Some((End::Timeout(limit), "timeout"));
            } else if alive {
                j.seen_alive = true;
                j.dead_since = None;
                if j.phase == AiJobPhase::Starting {
                    j.phase = AiJobPhase::Running;
                    let ev = j.event(AiJobPhase::Running, None, None);
                    let (kind, prd) = (j.kind, j.prd.clone());
                    self.emit(EngineEvent::AiJob(Box::new(ev)));
                    self.ai_forget_interrupted(kind, prd.as_deref());
                }
            } else if (j.seen_alive || had_session) && self.cfg.start_sessions {
                let since = *j.dead_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= grace {
                    end = Some((End::Crashed(tail), "crashed"));
                }
            }
            if let Some((e, why)) = end {
                self.ai_jobs.jobs[pos].end = Some(e);
                self.teardown_start(&temp, why, crate::teardown::TeardownOnDone::None);
            }
        }
    }

    /// Floor open: AI temps a crash left behind are removed, open `job.json` files become
    /// `Interrupted`, failed folders older than 24 h go.
    pub(crate) fn ai_job_sweep(&mut self) {
        let left: Vec<String> = self
            .registry
            .agents
            .iter()
            .filter(|a| a.is_ai_job())
            .map(|a| a.id.clone())
            .collect();
        for id in left {
            self.teardown_start(&id, "left behind", crate::teardown::TeardownOnDone::None);
        }
        let Ok(rd) = std::fs::read_dir(self.layout.ai_jobs()) else {
            return;
        };
        for e in rd.flatten() {
            let dir = e.path();
            let file = dir.join("job.json");
            let Ok(mut jf) = am_core::fsutil::read_json::<JobFile>(&file) else {
                let _ = std::fs::remove_dir_all(&dir);
                continue;
            };
            let age = std::fs::metadata(&file)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .unwrap_or_default();
            match jf.phase {
                AiJobPhase::Failed | AiJobPhase::Interrupted if age >= KEEP_FAILED => {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                AiJobPhase::Failed | AiJobPhase::Interrupted => {}
                p if p.is_final() => {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                _ => {
                    jf.phase = AiJobPhase::Interrupted;
                    jf.reason = Some("The app closed while the job ran.".into());
                    jf.ended_at = Some(now_iso());
                    let res = atomic_write_json(&file, &jf);
                    self.note_err("router.file", None, "write job.json", res);
                }
            }
        }
    }

    /// Floor close: running jobs are torn down (non-blocking) and marked interrupted.
    pub(crate) fn ai_job_close(&mut self) {
        let jobs = std::mem::take(&mut self.ai_jobs.jobs);
        for j in jobs {
            if let Some(t) = &j.temp {
                self.teardown_start(t, "floor closed", crate::teardown::TeardownOnDone::None);
            }
            self.ai_save_job_file(&j, AiJobPhase::Interrupted, Some("The floor was closed."));
        }
    }

    pub(crate) fn ai_job_list(&mut self) {
        let mut list: Vec<AiJobEvent> = self
            .ai_jobs
            .jobs
            .iter()
            .map(|j| j.event(j.phase, j.wait_reason.clone(), None))
            .collect();
        if let Ok(rd) = std::fs::read_dir(self.layout.ai_jobs()) {
            for e in rd.flatten() {
                let Ok(jf) = am_core::fsutil::read_json::<JobFile>(&e.path().join("job.json"))
                else {
                    continue;
                };
                if jf.phase != AiJobPhase::Interrupted || list.iter().any(|x| x.job == jf.job) {
                    continue;
                }
                let Some(kind) = jf.kind else { continue };
                list.push(AiJobEvent {
                    job: jf.job,
                    kind,
                    phase: AiJobPhase::Interrupted,
                    step: jf.step,
                    reason: jf.reason,
                    temp: None,
                    started_at: jf.started_at,
                    provider: jf.provider,
                    model: jf.model,
                    result: None,
                    warnings: Vec::new(),
                    prd: jf.prd,
                    generate: jf.generate,
                });
            }
        }
        self.emit(EngineEvent::AiJobList(list));
    }
}
