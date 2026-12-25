//! One floor: owns the registry, the agent sessions and the per-agent runtime state.
//! Driven by the engine thread (see `engine.rs`): commands in, `tick()` on a timer.

use crate::api::*;
use crate::index::MessageIndex;
use crate::protocol;
use crate::provider::Provider;
use crate::provider_login::{LoginCache, LoginState};
use crate::provider_registry::ProviderRegistry;
pub(crate) use crate::runtime::{read_new_lines, InFlight, LoginPending, Runtime};
pub(crate) use crate::session::open_login_terminal;
use am_core::eventlog::{self, EventKind, LogEvent};
use am_core::floorlock::FloorLock;
use am_core::registry::{AgentPatch, AgentRecord, AgentState, NewAgent, PermissionMode, Registry};
use am_core::{fsutil, FloorLayout, FloorSettings};
use am_term::PtySession;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Instant;

mod agent_memory;

/// Where a floor sends its events (the engine's channel, or a test's).
pub type EventSink = Arc<dyn Fn(FloorEvent) + Send + Sync>;

pub type Terminals = Arc<Mutex<HashMap<String, Arc<PtySession>>>>;

pub struct Floor {
    pub(crate) bot_answers: Vec<crate::bots::receipts::Answer>,
    pub(crate) bot_identity: Option<String>,
    pub(crate) floor_id: FloorId,
    pub(crate) layout: FloorLayout,
    pub(crate) cfg: EngineConfig,
    pub(crate) settings: FloorSettings,
    pub(crate) registry: Registry,
    pub(crate) rts: HashMap<String, Runtime>,
    pub(crate) events: EventSink,
    pub(crate) terminals: Terminals,
    pub(crate) index: MessageIndex,
    pub(crate) providers: ProviderRegistry,
    pub(crate) login: Arc<LoginCache>,
    pub(crate) login_pending: Vec<LoginPending>,
    pub(crate) login_tests: Vec<(String, Receiver<LoginState>)>,
    /// Running brief tests: (throwaway agent id, provider, started).
    pub(crate) brief_tests: Vec<(String, String, Instant)>,
    pub(crate) held: Vec<HeldRequest>,
    /// Agents whose queue changed and must be saved and sent to the UI.
    pub(crate) qdirty: BTreeSet<String>,
    /// Composer state: attachment copy jobs and Steer holds (milestone 6).
    pub(crate) composer: crate::composer::Composer,
    /// Pending user turn cancellations and dirty-input guards (M23a).
    pub(crate) cancels: crate::cancel::Cancels,
    /// Task board and plan board state (milestone 3).
    pub(crate) board: crate::board::BoardState,
    /// The shared chat (milestone 7).
    pub(crate) chat: crate::chat::Chat,
    /// Token budgets, usage limits, circuit breaker and orchestrator banner (milestone 5).
    pub(crate) budgets: crate::budget::BudgetState,
    pub(crate) limits: crate::limits::LimitsState,
    pub(crate) breaker: am_core::breaker::BreakerTracker,
    pub(crate) orch_banner: Option<OrchBannerView>,
    pub(crate) orch_banner_card: Option<(String, am_core::queue::PauseKind)>,
    pub(crate) last_guard: Option<GuardView>,
    pub(crate) last_fleet_write: Option<Instant>,
    /// Sessions have been started on this floor (a background floor boots lazily on activate).
    pub(crate) sessions_booted: bool,
    pub(crate) last_view: Option<FloorView>,
    /// Missions and the floor copy of the automations (milestone 8).
    pub(crate) automations: crate::automations::Automations,
    /// Per-agent activity logs (milestone 12).
    pub(crate) activity: crate::activity::Activity,
    /// Recordings and their final pass (milestone 10).
    pub(crate) meetings: crate::meeting::Meetings,
    /// The meeting assistant of a Realtime recording (milestone 11, `assist.rs`).
    pub(crate) assist: crate::assist::Assist,
    /// Non-blocking temp teardown state across ticks (AMN-68, review-m11 S4).
    pub(crate) teardowns: crate::teardown::Teardowns,
    /// Non-blocking ordinary agent stop state across ticks (M23b-B02).
    pub(crate) stops: crate::stop::PendingStops,
    /// Agent sleep & wake state (M23c-B03).
    pub(crate) sleep: crate::sleep::SleepState,
    /// Orchestrator model switch & worker/temp job handoff state (M23d).
    pub(crate) handoffs: crate::handoff::Handoffs,
    /// Project workflow file (`AGENTS.md` / `CLAUDE.md`) scan & dismiss state (M24a).
    pub(crate) workflow: crate::workflow::WorkflowState,
    pub(crate) ai_jobs: crate::ai_job::AiJobs,
    /// Product Requirements Documents (PRDs) & composer PRD prefs (M25).
    pub(crate) prds: crate::prd::PrdState,
    pub(crate) tick_n: u64,
    /// When memory and handoff files were last trimmed (`None`: not yet since open).
    pub(crate) last_memory_check: Option<Instant>,
    pub(crate) _lock: Option<FloorLock>,
}

pub(crate) use am_core::fsutil::now_iso;

impl Floor {
    /// Open a floor on a project folder: take the floor lock, create the floor folder, load
    /// state, make sure the orchestrator exists and, when `start` is set, start the sessions of
    /// all non-archived agents. A floor opened with `start = false` (a background tab) starts
    /// later with [`Floor::start_all`].
    pub fn open(
        floor_id: FloorId,
        project: PathBuf,
        cfg: EngineConfig,
        events: EventSink,
        terminals: Terminals,
        index: MessageIndex,
        start: bool,
    ) -> Result<Self, OpenError> {
        let layout = FloorLayout::new(&project);
        std::fs::create_dir_all(layout.floor()).map_err(|e| {
            OpenError::Failed(format!("cannot create {}: {e}", layout.floor().display()))
        })?;
        let lock = FloorLock::acquire(&layout).map_err(|e| match e {
            am_core::Error::Exists(m) => OpenError::Locked(m),
            other => OpenError::Failed(other.to_string()),
        })?;
        for d in [
            layout.floor(),
            layout.agents(),
            layout.spawn_requests(),
            layout.spawn_requests_done(),
            layout.spawn_requests_failed(),
        ] {
            std::fs::create_dir_all(&d)
                .map_err(|e| OpenError::Failed(format!("cannot create {}: {e}", d.display())))?;
        }
        // Recovery after a crash or a kill (milestone 9): files that do not parse are kept as
        // `.corrupt-<time>` before anything is loaded; leftovers are swept.
        let mut recovery = crate::recovery::quarantine_corrupt(&layout);
        recovery
            .steps
            .extend(crate::recovery::sweep_leftovers(&layout).steps);
        let settings =
            FloorSettings::load(&layout).map_err(|e| OpenError::Failed(e.to_string()))?;
        let mut registry = Registry::load(&layout).map_err(|e| OpenError::Failed(e.to_string()))?;
        // Rule 2 proof runs BEFORE Rule 11 recover_handoff so queue.json's pre-crash mtime is
        // still intact when matching UserPromptSubmit hook lines, while recover_handoff keeps
        // Delivering items intact via Queue::load_raw.
        recovery
            .steps
            .extend(crate::recovery::prove_interrupted(&layout, &registry).steps);
        // M23d Rule 11: resolve any interrupted handoff journal AFTER Registry::load and
        // prove_interrupted, and BEFORE sweep_orphan_copies and start_all.
        recovery
            .steps
            .extend(crate::recovery::recover_handoff(&layout, &mut registry).steps);
        recovery
            .steps
            .extend(crate::recovery::count_interrupted(&layout, &registry).steps);
        recovery
            .steps
            .extend(crate::recovery::repair_temps(&layout, &mut registry).steps);
        recovery
            .steps
            .extend(crate::recovery::sweep_orphan_copies(&layout, &registry).steps);
        let login_ttl = cfg.login_cache_ttl;
        let providers = ProviderRegistry::new(cfg.provider_settings.clone());
        let budgets = crate::budget::BudgetState::load(&layout);
        let limits = crate::limits::LimitsState::load(cfg.limits_path.clone());
        let mut breaker = am_core::breaker::BreakerTracker::default();
        breaker.rules = settings.breaker_rules;
        let automations = crate::automations::Automations::open(&layout, &cfg);
        let workflow = crate::workflow::WorkflowState::new(&project, &cfg);
        let chat = crate::chat::Chat::load(&layout);
        let settings_activity_on = settings.activity_on;
        let mut f = Floor {
            bot_answers: vec![],
            bot_identity: None,
            floor_id,
            layout,
            cfg,
            settings,
            registry,
            rts: HashMap::new(),
            events,
            terminals,
            index,
            providers,
            login: Arc::new(LoginCache::with_ttl(login_ttl)),
            login_pending: vec![],
            login_tests: vec![],
            brief_tests: vec![],
            held: vec![],
            qdirty: BTreeSet::new(),
            activity: crate::activity::Activity::new(settings_activity_on),
            composer: Default::default(),
            cancels: Default::default(),
            board: Default::default(),
            chat,
            budgets,
            limits,
            breaker,
            orch_banner: None,
            orch_banner_card: None,
            last_guard: None,
            last_fleet_write: None,
            sessions_booted: false,
            last_view: None,
            automations,
            meetings: Default::default(),
            assist: Default::default(),
            teardowns: Default::default(),
            stops: Default::default(),
            sleep: Default::default(),
            handoffs: Default::default(),
            workflow,
            ai_jobs: Default::default(),
            prds: Default::default(),
            tick_n: 0,
            last_memory_check: None,
            _lock: Some(lock),
        };
        // M8-2: masks are lost at exit; every saved secret and webhook secret is masked again
        {
            let secrets = f.secrets();
            secrets.register_all();
            let ids: Vec<String> = f
                .automations
                .store()
                .webhooks
                .iter()
                .map(|w| w.id.clone())
                .collect();
            secrets.register_webhooks(ids.iter().map(String::as_str));
        }
        f.settings
            .save(&f.layout)
            .map_err(|e| OpenError::Failed(e.to_string()))?;
        fsutil::atomic_write(
            &f.layout.protocol_md(),
            protocol::protocol_md(&f.layout).as_bytes(),
        )
        .map_err(|e| OpenError::Failed(e.to_string()))?;
        if !f.layout.board_md().exists() {
            {
                let res = fsutil::atomic_write(
                    &f.layout.board_md(),
                    b"# Plan board\n\n(only the orchestrator writes here)\n",
                );
                f.note_err("floor.file_write", None, "write the floor note", res)
            };
        }
        // L2: keep the floor out of the user's `git add -A`.
        {
            let res = crate::git::exclude_floor_dir(&project);
            f.note_err(
                "floor.file_write",
                None,
                "exclude the floor folder from git",
                res,
            )
        };
        f.report_recovery(recovery);
        if let Some(m) = crate::helper::missing_helper_message() {
            f.fault("provider.helper_missing", None, m);
        }
        f.log(
            EventKind::AppStart,
            None,
            json!({ "project": project, "version": crate::version::VERSION, "commit": crate::version::COMMIT, "buildDate": crate::version::BUILD_DATE }),
        );
        f.log(
            EventKind::FloorOpen,
            None,
            json!({ "floor": f.floor_id, "project": project, "background": !start }),
        );
        // F21.2d: an old registry was migrated once at load; the log says how many agents.
        if f.registry.migrated_skip > 0 {
            f.log(
                EventKind::Settings,
                None,
                json!({ "event": "skip_migrated", "count": f.registry.migrated_skip }),
            );
            f.registry.migrated_skip = 0;
        }
        f.ensure_lead().map_err(OpenError::Failed)?;
        f.index_load_all();
        f.chat_rebuild();
        f.chat_warn_reserved();
        f.scan_board();
        f.meetings_open();
        f.assist_sweep();
        f.ai_job_sweep();
        let ids: Vec<String> = f.registry.agents.iter().map(|a| a.id.clone()).collect();
        for id in ids {
            f.ensure_runtime(&id);
            f.qdirty.insert(id);
        }
        f.scan_workflow(false);
        f.scan_prds(false);
        if start {
            f.start_all();
        }
        f.flush_queues();
        f.sync_orch_banner();
        f.emit_view(true);
        f.emit_guard(true);
        f.flush_fleet(true);
        Ok(f)
    }

    /// Start the sessions of eligible non-archived agents (once).
    pub fn start_all(&mut self) {
        if self.sessions_booted {
            return;
        }
        self.sessions_booted = true;
        let ids: Vec<String> =
            self.registry
                .agents
                .iter()
                .filter(|a| {
                    let has_breaker_stop = self.rts.get(&a.id).is_some_and(|rt| {
                        rt.queue.has_pause(am_core::queue::PauseKind::BreakerStop)
                    });
                    let already_up = self
                        .rts
                        .get(&a.id)
                        .is_some_and(|rt| rt.alive() || rt.login_checking);
                    am_core::lifecycle::should_auto_start(a, has_breaker_stop) && !already_up
                })
                .map(|a| a.id.clone())
                .collect();
        for id in ids {
            self.sleep.deferred_awake.insert(id.clone());
            self.sleep.note_activity(&id);
            self.ensure_runtime(&id);
            self.start_session(&id, None);
        }
        self.emit_view(true);
    }

    /// Stop every agent process, save the queues, release the floor lock. Sessions stay
    /// resumable (the saved session ids are kept).
    pub fn close(&mut self) {
        self.ai_job_close();
        self.meetings_close();
        let ids: Vec<String> = self.rts.keys().cloned().collect();
        for id in &ids {
            if self.rts.get(id).is_some_and(|r| r.alive()) || self.stops.has_start_session(id) {
                self.stop_session_async(id, crate::stop::AfterStop::None);
            }
            self.qdirty.insert(id.clone());
        }
        self.drain_stops_on_close();
        self.drain_teardowns_on_close();
        self.flush_queues();
        self.flush_budgets(true);
        self.flush_fleet(true);
        self.log(
            EventKind::FloorClose,
            None,
            json!({ "floor": self.floor_id }),
        );
        self._lock = None;
        self.sessions_booted = false;
    }

    /// Log each recovery step, show the files kept as corrupt as errors, and tell the UI once.
    fn report_recovery(&self, report: crate::recovery::RecoveryReport) {
        if report.is_empty() {
            return;
        }
        crate::recovery::log_steps(&self.layout, &report);
        for s in report.steps.iter().filter(|s| s.rule == 8) {
            self.fault("floor.file_corrupt", s.agent.as_deref(), s.what.clone());
        }
        self.emit(EngineEvent::Recovered(report));
    }

    pub fn floor_id(&self) -> &str {
        &self.floor_id
    }

    fn ensure_lead(&mut self) -> Result<(), String> {
        if self.registry.get(am_core::layout::LEAD_ID).is_some() {
            return Ok(());
        }
        let new = NewAgent {
            name: "Orchestrator".into(),
            cwd: self.layout.project().to_path_buf(),
            provider: self.settings.lead_provider.clone(),
            model: self.settings.lead_model.clone(),
            role: "Orchestrator".into(),
            goal: "Supervise this floor: plan on board.md, message agents, and start temps with spawn requests.".into(),
            permission_mode: PermissionMode::Ask,
            fixed_id: Some(am_core::layout::LEAD_ID.into()),
            ..Default::default()
        };
        self.registry
            .add(&self.layout, new)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ---- logging and events ----------------------------------------------------------------

    pub(crate) fn log(&self, kind: EventKind, agent: Option<&str>, data: Value) {
        // Masked once, so the live stream and the file agree (M5-R1).
        let ev = eventlog::masked(&LogEvent::new(kind, agent, data));
        if let Err(e) = eventlog::append(&self.layout, &ev) {
            tracing::warn!("log.jsonl append failed: {e}");
        }
        self.activity.push_log(&ev);
        self.emit(EngineEvent::Log(ev));
    }

    pub(crate) fn emit(&self, event: EngineEvent) {
        (self.events)(FloorEvent {
            floor: self.floor_id.clone(),
            event,
        });
    }

    /// Report an engine error: one `error` line in `log.jsonl`, one [`EngineEvent::Fault`] with
    /// the code, and the old text-only event for UIs that have not moved yet. `code` must be in
    /// `am_core::errcode::CODES`.
    pub(crate) fn fault(&self, code: &'static str, agent: Option<&str>, text: impl Into<String>) {
        let text = text.into();
        debug_assert!(am_core::errcode::known(code), "unknown error code {code}");
        let severity = am_core::errcode::severity(code);
        let time = now_iso();
        self.log(
            EventKind::Error,
            agent,
            json!({ "code": code, "severity": severity.name(), "text": text }),
        );
        tracing::warn!(code, agent = agent.unwrap_or("-"), "{text}");
        self.emit(EngineEvent::Fault(ErrorView {
            code: code.to_owned(),
            severity,
            agent: agent.map(str::to_owned),
            text: text.clone(),
            time,
        }));
        if severity == am_core::errcode::Severity::Error {
            self.emit(EngineEvent::Error(text));
        }
    }

    /// Run a write of floor data that may fail; a failure is reported as a warning with `code`
    /// instead of being dropped. Returns whether it worked.
    pub(crate) fn note_err<T, E: std::fmt::Display>(
        &self,
        code: &'static str,
        agent: Option<&str>,
        what: &str,
        r: Result<T, E>,
    ) -> bool {
        match r {
            Ok(_) => true,
            Err(e) => {
                self.fault(code, agent, format!("{what}: {e}"));
                false
            }
        }
    }

    pub fn view(&self) -> FloorView {
        let agents = self
            .registry
            .agents
            .iter()
            .map(|rec| {
                let rt = self.rts.get(&rec.id);
                let running = rt.is_some_and(|r| r.alive());
                let stopping = self.stops.is_stopping(&rec.id);
                let has_breaker_stop =
                    rt.is_some_and(|r| r.queue.has_pause(am_core::queue::PauseKind::BreakerStop));
                let limit_refused = self.limits.refused.contains_key(&rec.id);
                let not_logged_in = rt.is_some_and(|r| r.not_logged_in.is_some());
                let has_start_error = rt.is_some_and(|r| r.start_error.is_some());
                let stop_reason = am_core::lifecycle::derive_stop_reason(
                    rec,
                    running,
                    self.sessions_booted || self.sleep.deferred_awake.contains(&rec.id),
                    has_breaker_stop,
                    limit_refused,
                    not_logged_in,
                    has_start_error,
                );
                let state = if rec.archived {
                    AgentState::Archived
                } else if !running {
                    AgentState::Idle
                } else {
                    rt.map(|r| r.state).unwrap_or(AgentState::Idle)
                };
                let (skip_effective, src) = self.skip_for(rec);
                AgentView {
                    skip_effective,
                    session_missing: rt.is_some_and(|r| r.session_missing),
                    skip_from_agent: src == crate::skip::SkipSource::Agent,
                    skip_launched: if running {
                        rt.and_then(|r| r.launched_skip)
                    } else {
                        None
                    },
                    cancelling: self.cancels.is_pending(&rec.id),
                    stopping,
                    stop_reason,
                    sleep_at: rec.sleep_at.clone(),
                    wake_failed: self.sleep.wake_failed.get(&rec.id).cloned(),
                    handed_off_to: rec.handed_off_to.clone(),
                    handed_off_at: rec.handed_off_at.clone(),
                    handed_off_from: rec.handed_off_from.clone(),
                    record: rec.clone(),
                    state,
                    running,
                    last_tool: rt.and_then(|r| r.last_tool.clone()),
                    tokens: rt.and_then(|r| r.tokens),
                    cost_usd: rt.and_then(|r| r.cost_usd),
                    context_pct: rt.and_then(|r| r.context_pct),
                    model_seen: rt.and_then(|r| r.model_seen.clone()),
                    model_differs: rt
                        .and_then(|r| r.model_detected.as_deref())
                        .is_some_and(|d| !am_core::models::same_model(&rec.model, d)),
                    model_detected: rt.and_then(|r| r.model_detected.clone()),
                    model_source: rt.map(|r| r.model_source).unwrap_or_default(),
                    last_active: rt.and_then(|r| r.last_active.clone()),
                    inbox_backlog: self.index_backlog(&rec.id),
                    start_error: rt.and_then(|r| r.start_error.clone()),
                    brief_unconfirmed: rt.is_some_and(|r| r.brief_unconfirmed),
                    not_logged_in: rt.and_then(|r| r.not_logged_in.clone()),
                    login_checking: rt.is_some_and(|r| r.login_checking),
                    queue_len: rt.map(|r| r.queue.open_count()).unwrap_or(0),
                    queue_failed: rt.map(|r| r.queue.failed_count()).unwrap_or(0),
                    queue_paused: rt.is_some_and(|r| r.queue.is_paused()),
                    pause_reasons: rt
                        .map(|r| r.queue.pause_reasons.clone())
                        .unwrap_or_default(),
                }
            })
            .collect();
        FloorView {
            project: self.layout.project().to_path_buf(),
            agents,
            held: self.held.clone(),
            settings: self.settings.clone(),
            running_temps: self.running_temp_count(),
            chat_unread: self.chat.unread(),
            meeting: self.assist_meeting_view(),
            workflow: self.workflow.status.summary.clone(),
            prds: self.prd_summary_list(),
            auto_sleep_minutes: self.settings.auto_sleep_minutes,
            sleep_background_tabs_on_start: self.cfg.sleep_background_tabs_on_start,
        }
    }

    /// Delete an archived, non-lead agent for good (M18). Every refusal leaves record and
    /// folder untouched. `tasks.json` cards keep their assignee.
    pub(crate) fn remove_agent(&mut self, id: &str) {
        if self.stops.has_finalize_remove(id) {
            self.fault(
                "floor.agent_remove",
                Some(id),
                format!("cannot remove {id}: removal is already in progress"),
            );
            return;
        }
        let refuse = if id == am_core::layout::LEAD_ID {
            Some("the orchestrator cannot be removed")
        } else {
            match self.registry.get(id) {
                None => Some("no such agent"),
                Some(r) if !r.archived => Some("only an archived agent can be removed"),
                Some(_) => None,
            }
        };
        if let Some(why) = refuse {
            self.fault(
                "floor.agent_remove",
                Some(id),
                format!("cannot remove {id}: {why}"),
            );
            return;
        }
        self.stop_session_async(
            id,
            crate::stop::AfterStop::FinalizeRemove { log_remove: true },
        );
    }

    pub(crate) fn emit_view(&mut self, force: bool) {
        let v = self.view();
        if force || self.last_view.as_ref() != Some(&v) {
            self.last_view = Some(v.clone());
            self.emit(EngineEvent::Floor(Box::new(v)));
        }
    }

    // ---- providers --------------------------------------------------------------------------

    /// New provider settings from the user: used by the next start, login check and queue item.
    pub(crate) fn set_provider_settings(
        &mut self,
        m: std::collections::BTreeMap<String, crate::provider_registry::ProviderSetting>,
    ) {
        self.cfg.provider_settings = m.clone();
        self.providers = ProviderRegistry::new(m);
        self.invalidate_lead_backup_models_cache();
    }

    /// New skip-permissions setting: used by the next start or resume of each agent (F21.3).
    pub(crate) fn set_skip_permissions(&mut self, m: am_core::skipperm::SkipPermissions) {
        self.cfg.skip_permissions = m;
    }

    pub(crate) fn provider_for(&self, name: &str) -> Arc<dyn Provider> {
        let key = name.trim().to_ascii_lowercase();
        if let Some(p) = self
            .cfg
            .providers
            .iter()
            .find(|p| p.name().eq_ignore_ascii_case(&key))
        {
            return p.clone();
        }
        self.providers.get(&key)
    }

    /// The model an agent gets when none is named: the provider's default setting, or for Codex
    /// the resolved live/config default when available, else empty for the CLI's own default
    /// (L9; never the temp model).
    pub(crate) fn default_model_for(&self, provider: &str) -> String {
        self.default_model_for_with(
            provider,
            crate::codex_models::live_models,
            crate::codex_models::read_default_model,
        )
    }

    pub(crate) fn default_model_for_with(
        &self,
        provider: &str,
        codex_live: impl FnOnce(&str) -> Vec<String>,
        codex_cfg_default: impl FnOnce() -> Option<String>,
    ) -> String {
        let key = crate::provider_screen::canonical(provider);
        let setting = self.cfg.provider_settings.get(&key).or_else(|| {
            self.cfg
                .provider_settings
                .iter()
                .find(|(k, _)| crate::provider_screen::canonical(k) == key)
                .map(|(_, v)| v)
        });
        if let Some(m) = setting
            .map(|s| s.default_model.trim())
            .filter(|m| !m.is_empty())
        {
            return m.to_owned();
        }
        if key == "codex" {
            let custom: Vec<String> = setting
                .map(|s| {
                    s.models
                        .iter()
                        .map(|m| m.trim().to_owned())
                        .filter(|m| !m.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let live = if custom.is_empty() {
                let cmd = setting
                    .map(|s| s.command.as_str())
                    .filter(|c| !c.trim().is_empty())
                    .unwrap_or("codex");
                codex_live(cmd)
            } else {
                Vec::new()
            };
            let pool = if !custom.is_empty() { &custom } else { &live };
            let cfg_def = codex_cfg_default();
            if !pool.is_empty() || cfg_def.is_some() {
                return am_core::models::resolve_codex_default_model(pool, cfg_def.as_deref());
            }
        }
        String::new()
    }

    /// The skip-permissions value of an agent now, and where it comes from (F21.3).
    pub(crate) fn skip_for(&self, rec: &AgentRecord) -> (bool, crate::skip::SkipSource) {
        crate::skip::resolve(
            rec,
            &self.cfg.skip_permissions,
            &self.default_model_for(&rec.provider),
        )
    }

    pub(crate) fn command_for(&self, rec: &AgentRecord) -> Option<String> {
        rec.command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .or_else(|| {
                self.settings
                    .provider_commands
                    .get(&rec.provider.to_ascii_lowercase())
                    .cloned()
            })
            .filter(|c| !c.trim().is_empty())
    }

    // ---- commands ---------------------------------------------------------------------------

    pub fn handle(&mut self, cmd: EngineCommand) {
        self.limits.refresh();
        match cmd {
            EngineCommand::CreateAgent(new) => match self.registry.add(&self.layout, new) {
                Ok(rec) => {
                    self.ensure_runtime(&rec.id);
                    self.start_session(&rec.id, None);
                    self.scan_workflow(false);
                }
                Err(e) => self.fault(
                    "floor.agent_create",
                    None,
                    format!("cannot create agent: {e}"),
                ),
            },
            c @ (EngineCommand::MeetingStart { .. }
            | EngineCommand::MeetingStop
            | EngineCommand::MeetingMute { .. }
            | EngineCommand::MeetingList
            | EngineCommand::MeetingOpen { .. }
            | EngineCommand::MeetingMore { .. }
            | EngineCommand::MeetingTranscribe { .. }
            | EngineCommand::MeetingStopStep { .. }
            | EngineCommand::MeetingNotes { .. }
            | EngineCommand::MeetingCreateCard { .. }
            | EngineCommand::MeetingRepair { .. }
            | EngineCommand::MeetingDelete { .. }
            | EngineCommand::MediaSources
            | EngineCommand::MediaSet(_)
            | EngineCommand::ModelDownload { .. }
            | EngineCommand::ModelCancel
            | EngineCommand::ModelDelete { .. }
            | EngineCommand::ModelUseFile { .. }
            | EngineCommand::VoiceStart { .. }
            | EngineCommand::VoiceStop
            | EngineCommand::VoiceCancel
            | EngineCommand::MediaTest { .. }) => self.meeting_command(c),
            // The meeting assistant (milestone 11): `assist.rs` (M11-B04) answers these two.
            EngineCommand::AssistRestart => self.assist_restart(),
            EngineCommand::AssistPause { on } => self.assist_pause(on),
            EngineCommand::AssistMark {
                meeting,
                seq,
                state,
            } => self.assist_mark(&meeting, seq, state),
            EngineCommand::AssistClear { meeting } => self.assist_clear(&meeting),
            EngineCommand::AssistAsk { meeting, text } => self.assist_ask(&meeting, &text),
            EngineCommand::EditAgent { id, patch } => {
                // A model the user sets in the edit dialog is newer than the default: a restart
                // keeps it.
                // The flag is cleared only when the edit really changed the record (N-5).
                let pair = |f: &Self| {
                    f.registry
                        .get(&id)
                        .map(|r| (r.provider.clone(), r.model.clone()))
                };
                let before = (id == am_core::layout::LEAD_ID
                    && self.settings.lead_defaults_pending)
                    .then(|| pair(self))
                    .flatten();
                self.edit_agent(&id, patch);
                if let Some(b) = before {
                    if pair(self).is_some_and(|n| n != b) {
                        self.settings.lead_defaults_pending = false;
                        self.save_lead_flag();
                    }
                }
                self.scan_workflow(false);
            }
            EngineCommand::ArchiveAgent(id) => {
                if self.teardowns.is_tearing_down(&id) {
                    return;
                }
                match self.registry.archive(&self.layout, &id) {
                    Ok(()) => {
                        self.stop_session_async(&id, crate::stop::AfterStop::None);
                        self.log(EventKind::Archive, Some(&id), json!({}));
                        self.scan_workflow(false);
                    }
                    Err(e) => self.fault(
                        "floor.agent_archive",
                        Some(&id),
                        format!("cannot archive {id}: {e}"),
                    ),
                }
            }
            EngineCommand::RemoveAgent(id) => {
                self.remove_agent(&id);
                self.scan_workflow(false);
            }
            EngineCommand::RestoreAgent(id) => {
                if self.stops.has_finalize_remove(&id) {
                    self.fault(
                        "floor.agent_restore",
                        Some(&id),
                        format!("cannot restore {id}: removal is already in progress"),
                    );
                    return;
                }
                match self.registry.restore(&self.layout, &id) {
                    Ok(()) => {
                        if self.registry.get(&id).is_some_and(|r| r.sleeping) {
                            let _ = self.registry.set_sleeping(&self.layout, &id, false, None);
                        }
                        self.sleep.wake_failed.remove(&id);
                        self.sleep.deferred_awake.insert(id.clone());
                        self.log(EventKind::Restore, Some(&id), json!({}));
                        self.ensure_runtime(&id);
                        if self.stops.is_stopping(&id) {
                            self.stop_session_async(
                                &id,
                                crate::stop::AfterStop::StartSession {
                                    boot: None,
                                    forget_session: false,
                                    apply_lead_defaults: false,
                                    clear_breaker_and_budget: false,
                                    clear_session_missing: false,
                                    mark_clear_brief_wait: false,
                                    spawn_log_event: None,
                                },
                            );
                        } else {
                            self.start_session(&id, None);
                        }
                        self.scan_workflow(false);
                    }
                    Err(e) => self.fault(
                        "floor.agent_restore",
                        Some(&id),
                        format!("cannot restore {id}: {e}"),
                    ),
                }
            }
            EngineCommand::RestartAgent(id) => {
                if self.assist_owns_agent(&id) {
                    self.assist_restart();
                } else if !self.teardowns.is_tearing_down(&id)
                    && !self.stops.has_finalize_remove(&id)
                    && self.registry.get(&id).is_some_and(|r| !r.archived)
                {
                    if self.registry.get(&id).is_some_and(|r| r.sleeping) {
                        let _ = self.registry.set_sleeping(&self.layout, &id, false, None);
                    }
                    self.sleep.wake_failed.remove(&id);
                    self.sleep.deferred_awake.insert(id.clone());
                    self.stop_session_async(
                        &id,
                        crate::stop::AfterStop::StartSession {
                            boot: None,
                            forget_session: false,
                            apply_lead_defaults: id == am_core::layout::LEAD_ID,
                            clear_breaker_and_budget: true,
                            clear_session_missing: false,
                            mark_clear_brief_wait: false,
                            spawn_log_event: None,
                        },
                    );
                }
            }
            EngineCommand::StartFreshAgent(id) => {
                if self.assist_owns_agent(&id) {
                    self.assist_restart();
                } else if !self.teardowns.is_tearing_down(&id)
                    && !self.stops.has_finalize_remove(&id)
                    && self.registry.get(&id).is_some_and(|r| !r.archived)
                {
                    if self.registry.get(&id).is_some_and(|r| r.sleeping) {
                        let _ = self.registry.set_sleeping(&self.layout, &id, false, None);
                    }
                    self.sleep.wake_failed.remove(&id);
                    self.sleep.deferred_awake.insert(id.clone());
                    let _ = self.forget_session(&id);
                    self.stop_session_async(
                        &id,
                        crate::stop::AfterStop::StartSession {
                            boot: None,
                            forget_session: true,
                            apply_lead_defaults: false,
                            clear_breaker_and_budget: false,
                            clear_session_missing: true,
                            mark_clear_brief_wait: false,
                            spawn_log_event: Some("manual-fresh-start"),
                        },
                    );
                }
            }
            EngineCommand::ClearAgent(id) => {
                if !self.teardowns.is_tearing_down(&id) {
                    self.clear_agent(&id);
                }
            }
            EngineCommand::ReadMemory(id) => {
                if self.registry.get(&id).is_some() {
                    self.emit_memory(&id);
                }
            }
            EngineCommand::CompactMemory(id) => {
                if self.registry.get(&id).is_some() && self.compact_memory(&id).is_empty() {
                    self.emit_memory(&id);
                }
            }
            EngineCommand::ActivityLoad {
                agent,
                before,
                limit,
            } => self.activity_load(&agent, before, limit),
            EngineCommand::ActivityUnwatch(agent) => {
                self.activity.watched.remove(&agent);
            }
            EngineCommand::ActivitySearch {
                agent,
                text,
                kinds,
                failed_only,
                limit,
            } => self.activity_search(&agent, text, kinds, failed_only, limit),
            EngineCommand::SetActivity(on) => self.set_activity(on),
            EngineCommand::ReadArchive { agent, file } => {
                if self.registry.get(&agent).is_none() {
                    self.fault("floor.unknown_agent", None, format!("no agent {agent}"));
                    return;
                }
                match am_core::memory::read_archive_file(&self.layout.agent(&agent), &file) {
                    Ok(text) => {
                        self.emit(EngineEvent::ArchiveText(ArchiveText { agent, file, text }))
                    }
                    Err(e) => self.fault(
                        "memory.archive_read",
                        Some(&agent),
                        format!("cannot read archive: {e}"),
                    ),
                }
            }
            EngineCommand::SetChatConfirmFloor(on) => {
                self.settings.chat_confirm_floor_post = on;
                if let Err(e) = self.settings.save(&self.layout) {
                    self.fault(
                        "floor.settings_save",
                        None,
                        format!("cannot save settings: {e}"),
                    );
                }
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "chatConfirmFloorPost", "value": on }),
                );
            }
            EngineCommand::SetMemoryCap(bytes) => {
                self.settings.memory_cap_bytes = bytes.max(2048);
                if let Err(e) = self.settings.save(&self.layout) {
                    self.fault(
                        "floor.settings_save",
                        None,
                        format!("cannot save settings: {e}"),
                    );
                }
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "memoryCapBytes", "value": self.settings.memory_cap_bytes }),
                );
                for id in self
                    .registry
                    .agents
                    .iter()
                    .map(|a| a.id.clone())
                    .collect::<Vec<_>>()
                {
                    if self.compact_memory(&id).is_empty() {
                        self.emit_memory(&id);
                    }
                }
            }
            EngineCommand::ListSkills(id) => {
                if self.registry.get(&id).is_some() {
                    self.emit_skills(&id);
                }
            }
            EngineCommand::InstallSkill { agent, .. } if self.registry.get(&agent).is_none() => {
                self.fault(
                    "floor.unknown_agent",
                    None,
                    format!("cannot install a skill: no agent {agent}"),
                );
            }
            EngineCommand::InstallSkill {
                agent,
                source,
                replace,
            } => {
                let (plan, root) = self.skills_root(&agent);
                if !plan.install_allowed() {
                    self.fault(
                        "skills.install",
                        Some(&agent),
                        format!("skills are not installed for {agent}: {}", plan.note),
                    );
                    return;
                }
                match am_core::skills::install_in(&root, &source, replace) {
                    Ok(s) => {
                        self.log(
                            EventKind::Skill,
                            Some(&agent),
                            json!({ "action": "install", "skill": s.name }),
                        );
                        self.emit_skills(&agent);
                    }
                    Err(e) => self.fault(
                        "skills.install",
                        Some(&agent),
                        format!("cannot install skill for {agent}: {e}"),
                    ),
                }
            }
            EngineCommand::RemoveSkill { agent, .. } if self.registry.get(&agent).is_none() => {
                self.fault(
                    "floor.unknown_agent",
                    None,
                    format!("cannot remove a skill: no agent {agent}"),
                );
            }
            EngineCommand::RemoveSkill { agent, name } => {
                let (_, root) = self.skills_root(&agent);
                match am_core::skills::remove_in(&root, &name) {
                    Ok(()) => {
                        self.log(
                            EventKind::Skill,
                            Some(&agent),
                            json!({ "action": "remove", "skill": name }),
                        );
                        self.emit_skills(&agent);
                    }
                    Err(e) => self.fault(
                        "skills.remove",
                        Some(&agent),
                        format!("cannot remove skill {name} of {agent}: {e}"),
                    ),
                }
            }
            EngineCommand::StopTemp(id) => self.stop_temp(&id),
            EngineCommand::SetTemps { enabled, max } => {
                self.settings.temps_enabled = enabled;
                self.settings.max_temps = max;
                if let Err(e) = self.settings.save(&self.layout) {
                    self.fault(
                        "floor.settings_save",
                        None,
                        format!("cannot save settings: {e}"),
                    );
                }
                self.log(
                    EventKind::Settings,
                    None,
                    json!({ "key": "temps", "enabled": enabled, "max": max }),
                );
                self.scan_spawn_requests();
            }
            EngineCommand::SetLeadModel { provider, model } => {
                self.set_lead_model(&provider, &model)
            }
            EngineCommand::StartHeld(key) => self.start_held(&key),
            EngineCommand::DiscardHeld(key) => self.discard_held(&key),
            EngineCommand::ChatPost {
                to,
                text,
                attachments,
                in_reply_to,
                chosen,
                prd_id,
            } => self.chat_post(to, text, attachments, in_reply_to, chosen, prd_id),
            EngineCommand::ChatClose { post } => self.chat_close(&post),
            EngineCommand::ChatMarkRead { box_, upto } => self.chat_mark_read(box_, &upto),
            EngineCommand::ChatLoad {
                box_,
                before,
                limit,
            } => self.chat_load(box_, before, limit),
            EngineCommand::ChatLoadThread { thread } => self.chat_load_thread(&thread),
            EngineCommand::QueueAdd {
                agent,
                text,
                attachments,
                delivery,
                top,
                prd_id,
            } => self.composer_send(&agent, &text, attachments, delivery, top, prd_id),
            EngineCommand::QueueEdit {
                agent,
                item,
                text,
                attachments,
            } => self.composer_edit(&agent, &item, &text, attachments),
            EngineCommand::QueueCancel { agent, item } => self.queue_cancel(&agent, &item),
            EngineCommand::QueueMove { agent, item, to } => self.queue_move(&agent, &item, to),
            EngineCommand::TestLogin(provider) => self.test_login(&provider),
            EngineCommand::TestBrief(provider) => self.test_brief(&provider),
            EngineCommand::LoginInTerminal { provider, command } => {
                match open_login_terminal(&command) {
                    Ok(()) => self.log(
                        EventKind::LoginCheck,
                        None,
                        json!({ "provider": provider, "login_terminal": command }),
                    ),
                    Err(e) => self.fault(
                        "provider.terminal",
                        None,
                        format!("cannot open a terminal for {provider}: {e}"),
                    ),
                }
            }
            EngineCommand::BoardCreate {
                title,
                status,
                assignee,
                priority,
                deps,
                prd,
            } => self.board_create(am_core::board::NewCard {
                title,
                status,
                assignee,
                priority,
                deps,
                prd,
            }),
            EngineCommand::BoardMove { card, to } => self.board_move(&card, to),
            EngineCommand::BoardDrop { card, from, to } => self.board_drop(&card, from, to),
            EngineCommand::MissionSave(m) => self.mission_save(m),
            EngineCommand::MissionRemove(id) => self.mission_remove(&id),
            EngineCommand::MissionRunNow(id) => self.mission_run_now(&id),
            EngineCommand::MissionSkip(id) => self.mission_skip(&id),
            EngineCommand::SecretSave { name, value } => self.secret_save(&name, &value.0),
            EngineCommand::SecretDelete(name) => self.secret_delete(&name),
            EngineCommand::WebhookSave(w) => self.webhook_save(w),
            EngineCommand::WebhookRemove(id) => self.webhook_remove(&id),
            EngineCommand::WebhookRotate(id) => self.webhook_rotate_secret(&id),
            EngineCommand::WebhookReveal(id) => {
                if let Some(v) = self.webhook_reveal_secret(&id) {
                    self.emit(EngineEvent::WebhookSecret {
                        id,
                        value: crate::api::Redacted(v),
                    });
                }
            }
            EngineCommand::SetAutomationApproval(s) => self.set_automation_approval(s),
            EngineCommand::ReadAutomations => self.emit_automations(true),
            EngineCommand::Retry(target) => self.retry(target),
            EngineCommand::BoardEdit { card, patch } => self.board_edit(&card, patch),
            EngineCommand::SetKeyPrefix(p) => self.set_key_prefix(&p),
            EngineCommand::AnswerAsk {
                card,
                index,
                text,
                chosen,
            } => {
                self.answer_ask_full(&card, index, &text, &chosen);
            }
            EngineCommand::AnswerAskChecked {
                card,
                index,
                text,
                chosen,
                asked_at,
            } => {
                self.answer_ask_checked_full(&card, index, &text, &chosen, Some(&asked_at));
            }
            EngineCommand::ResendAnswer { card, index } => self.resend_answer(&card, index),
            EngineCommand::QueuePause(agent) => self.queue_pause(&agent),
            EngineCommand::QueueSteer { agent, text } => self.queue_steer(&agent, &text),
            EngineCommand::CancelTurn(agent) => self.cancel_turn(&agent),
            EngineCommand::ResendCancelled { agent, item } => self.resend_cancelled(&agent, &item),
            EngineCommand::PromptHistoryLoad(target) => self.prompt_history_load(&target),
            EngineCommand::QueueResume(agent) => self.queue_resume(&agent),
            EngineCommand::QueueRetry { agent, item } => self.queue_retry(&agent, &item),
            EngineCommand::Guard(cmd) => self.handle_guard(cmd),
            EngineCommand::WorkflowStatus => self.scan_workflow(true),
            EngineCommand::WorkflowDismissFlag { dismissed } => {
                self.workflow_dismiss_flag(dismissed)
            }
            EngineCommand::WorkflowOpen { target } => self.workflow_open(target),
            EngineCommand::WorkflowSave(req) => self.workflow_save(*req),
            EngineCommand::WorkflowDriftPreview { target, revision } => {
                self.workflow_drift_preview(target, revision)
            }
            EngineCommand::WorkflowResolve(req) => self.workflow_resolve(*req),
            EngineCommand::WorkflowReviewLast => self.workflow_review_last(),
            EngineCommand::AiJobStart(req) => self.ai_job_start(*req),
            EngineCommand::AiJobCancel { job } => self.ai_job_cancel(job),
            EngineCommand::AiJobList => self.ai_job_list(),
            EngineCommand::PrdReviewHistory { id } => self.prd_review_history(id),
            EngineCommand::PrdReviewOpen { id, name } => self.prd_review_open(id, name),
            EngineCommand::PrdDraftList => self.prd_draft_list(),
            EngineCommand::PrdDraftAccept {
                draft,
                title,
                owner,
                milestone,
                text,
            } => self.prd_draft_accept(draft, title, owner, milestone, text),
            EngineCommand::PrdDraftDiscard { draft } => self.prd_draft_discard(draft),
            EngineCommand::PrdTemplateList { request_id } => self.prd_template_list(request_id),
            EngineCommand::PrdTemplateOpen { request_id, id } => {
                self.prd_template_open(request_id, &id)
            }
            EngineCommand::PrdTemplatePreview { request_id, text } => {
                self.emit(EngineEvent::Prd(crate::api::PrdEvent::TemplatePreview {
                    request_id,
                    preview: am_core::prd_template::preview(&text),
                }))
            }
            EngineCommand::PrdTemplateSave {
                request_id,
                id,
                expected_revision,
                name,
                text,
            } => self.prd_template_save(
                request_id,
                id.as_deref(),
                expected_revision.as_deref(),
                &name,
                &text,
            ),
            EngineCommand::PrdTemplateRename {
                request_id,
                id,
                expected_revision,
                name,
            } => self.prd_template_rename(request_id, &id, &expected_revision, &name),
            EngineCommand::PrdTemplateDelete {
                request_id,
                id,
                expected_revision,
            } => self.prd_template_delete(request_id, &id, &expected_revision),
            EngineCommand::PrdCreateCustom {
                request_id,
                template_id,
                expected_revision,
                title,
                owner,
                target_milestone,
            } => self.prd_create_custom(
                request_id,
                &template_id,
                &expected_revision,
                title,
                owner,
                target_milestone,
            ),
            EngineCommand::PrdDuplicate {
                request_id,
                id,
                expect_hash,
                expected_revision,
            } => self.prd_duplicate(request_id, &id, &expect_hash, &expected_revision),
            EngineCommand::PrdAssetImport {
                request_id,
                id,
                sources,
            } => self.prd_asset_import(request_id, &id, sources),
            EngineCommand::PrdAssetList { request_id, id } => self.prd_asset_list(request_id, &id),
            EngineCommand::PrdAssetRead {
                request_id,
                id,
                key,
                size,
            } => self.prd_asset_read(request_id, &id, &key, size),
            EngineCommand::PrdAssetRenameAlt {
                request_id,
                id,
                key,
                revision,
                alt,
            } => self.prd_asset_change(request_id, &id, &key, &revision, Some(alt)),
            EngineCommand::PrdAssetDelete {
                request_id,
                id,
                key,
                revision,
            } => self.prd_asset_change(request_id, &id, &key, &revision, None),
            EngineCommand::PrdList => self.scan_prds(true),
            EngineCommand::PrdCreate {
                title,
                owner,
                target_milestone,
                from_template,
            } => self.prd_create(title, owner, target_milestone, from_template),
            EngineCommand::PrdOpen { id } => self.prd_open(&id),
            EngineCommand::PrdSave(req) => self.prd_save(*req),
            EngineCommand::PrdUpdateMeta {
                id,
                title,
                status,
                owner,
                target_milestone,
            } => self.prd_update_meta(&id, title, status, owner, target_milestone),
            EngineCommand::PrdDelete { id } => self.prd_delete(&id),
            EngineCommand::PrdSetComposerPref {
                target,
                mode,
                prd_id,
            } => self.prd_set_composer_pref(&target, mode, prd_id),
            EngineCommand::SleepAgent {
                id,
                force_non_resumable,
            } => {
                let _ = self.sleep_agent(&id, "user", force_non_resumable);
            }
            EngineCommand::WakeAgent(id) => {
                let _ = self.wake_agent_manual(&id);
            }
            EngineCommand::StartAllAgents => self.start_all_sleeping(),
            EngineCommand::SetAutoSleep(minutes) => self.set_auto_sleep(minutes),
            EngineCommand::SetSleepBackgroundTabs(enabled) => {
                self.set_sleep_background_tabs_on_floor(enabled)
            }
            EngineCommand::HandoffLead {
                provider,
                model,
                note,
                summarize,
            } => self.handoff_lead(&provider, &model, &note, summarize),
            EngineCommand::HandoffWorker {
                source,
                target,
                carry_queue,
                carry_cards,
                summarize,
                note,
            } => {
                let _ = self.handoff_worker(
                    &source,
                    target,
                    carry_queue,
                    carry_cards,
                    summarize,
                    &note,
                );
            }
            EngineCommand::HandoffPreview(source) => self.handoff_preview(&source),
            EngineCommand::ClearHandedOffAndStart(id) => self.clear_handed_off_and_start(&id),
            EngineCommand::Refresh => {
                for id in self.rts.keys().cloned().collect::<Vec<_>>() {
                    self.qdirty.insert(id);
                }
                self.scan_workflow(true);
                self.scan_prds(true);
                self.emit_board();
                self.emit_view(true);
                self.emit_guard(true);
                self.flush_fleet(true);
            }
            EngineCommand::Shutdown => {}
        }
        self.reconcile_all();
        self.flush_queues();
        self.sync_orch_banner();
        self.emit_view(false);
        self.emit_guard(false);
        self.flush_fleet(false);
    }

    /// The one path of a card answer, from Ask me or from the chat thread: save it on the card,
    /// tell the asking agent, settle an approval or the orchestrator banner when the card is one.
    pub(crate) fn answer_ask_full(
        &mut self,
        card: &str,
        index: usize,
        text: &str,
        chosen: &[usize],
    ) {
        self.answer_ask_checked_full(card, index, text, chosen, None);
    }

    pub(crate) fn answer_ask_checked_full(
        &mut self,
        card: &str,
        index: usize,
        text: &str,
        chosen: &[usize],
        asked_at: Option<&str>,
    ) {
        let banner_kind = self
            .orch_banner_card
            .as_ref()
            .filter(|(cid, _)| cid == card)
            .map(|(_, k)| *k);
        let is_banner_card = banner_kind.is_some();
        if self.automations.approvals.by_card(card).is_some() {
            self.answer_approval_card(card, index, text, chosen, asked_at);
            return;
        }
        if let (Some(kind), Some(&opt)) = (banner_kind, chosen.first()) {
            if Self::is_orch_banner_handoff_option(kind, opt) {
                self.handle_orch_banner_answer(opt, false);
                return;
            }
        }
        self.answer_ask_checked(card, index, text, chosen, asked_at);
        if is_banner_card {
            if let Some(&opt) = chosen.first() {
                self.handle_orch_banner_answer(opt, false);
            }
        }
    }

    // ---- the tick ---------------------------------------------------------------------------

    pub fn tick(&mut self) {
        self.tick_n += 1;
        self.limits.refresh();
        self.poll_login();
        self.poll_brief_tests();
        self.poll_copies();
        self.teardown_tick();
        self.stop_tick();
        self.chat_sweep();
        self.meetings_tick();
        self.assist_tick();
        let ids: Vec<String> = self.rts.keys().cloned().collect();
        for id in &ids {
            self.update_runtime(id);
            self.cancel_tick(id);
            self.advance_clear(id);
        }
        if self
            .last_memory_check
            .is_none_or(|t| t.elapsed() >= self.cfg.memory_check_every)
        {
            self.last_memory_check = Some(Instant::now());
            for id in self
                .registry
                .agents
                .iter()
                .map(|a| a.id.clone())
                .collect::<Vec<_>>()
            {
                if self.teardowns.is_tearing_down(&id) {
                    continue;
                }
                // An agent that is writing is left alone; the next check trims (M4-R5).
                if self
                    .rts
                    .get(&id)
                    .is_some_and(|r| r.alive() && r.state == AgentState::Active)
                {
                    continue;
                }
                self.compact_memory(&id);
            }
        }
        let scan = self.tick_n % u64::from(self.cfg.scan_every.max(1)) == 0;
        if scan {
            self.route_outboxes();
            self.scan_spawn_requests();
            self.scan_agent_requests();
            self.scan_board();
            self.reconcile_approval_cards();
            self.reconcile_all();
            self.refresh_board_delivery();
            self.scan_automations();
            self.scan_connections();
        }
        self.tick_automations();
        self.emit_automations(false);
        self.tick_workflow();
        self.ai_job_tick();
        self.tick_prds();
        for id in &ids {
            if self.teardowns.is_tearing_down(id) || self.stops.is_stopping(id) {
                continue;
            }
            self.try_deliver(id);
            self.composer_note_hold(id);
        }
        // Coalesced terminal redraw events.
        for (id, rt) in &self.rts {
            if rt.dirty.swap(false, Ordering::AcqRel) {
                self.emit(EngineEvent::Terminal { agent: id.clone() });
            }
        }
        self.flush_queues();
        self.tick_limits();
        self.tick_breaker();
        self.sleep_tick();
        self.tick_handoffs();
        self.flush_activity();
        self.poll_activity_search();
        self.flush_budgets(false);
        self.sync_orch_banner();
        self.emit_view(false);
        self.emit_guard(false);
        self.flush_fleet(false);
    }

    // ---- accessors --------------------------------------------------------------------------

    pub fn layout(&self) -> &FloorLayout {
        &self.layout
    }

    pub(crate) fn running_temp_count(&self) -> usize {
        // The meeting assistant (milestone 11) and temps currently tearing down or handed off do not hold slots.
        self.registry
            .active_temps()
            .filter(|a| {
                !a.is_assist()
                    && !self.teardowns.is_tearing_down(&a.id)
                    && a.handed_off_to.is_none()
            })
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderSetting;
    use std::collections::BTreeMap;

    #[test]
    fn default_model_for_codex_honors_custom_models_and_explicit_default() {
        let dir = std::env::temp_dir().join(format!(
            "am-floor-codex-def-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".agentmonitor")).unwrap();
        std::fs::write(
            dir.join(".agentmonitor").join("settings.json"),
            r#"{"leadProvider":"fake","leadModel":"m","defaultProvider":"fake","defaultTempModel":"m"}"#,
        )
        .unwrap();

        let sink: EventSink = Arc::new(|_| {});
        let cfg = EngineConfig {
            start_sessions: false,
            ..EngineConfig::default()
        };
        let mut f = Floor::open(
            "f1".into(),
            dir.clone(),
            cfg,
            sink,
            Arc::new(Mutex::new(HashMap::new())),
            Arc::default(),
            true,
        )
        .expect("open floor");

        // Custom models pool wins over live cache and resolves without querying live models.
        let mut settings = BTreeMap::new();
        settings.insert(
            "codex".to_owned(),
            ProviderSetting {
                models: vec!["  custom-codex-a ".into(), "custom-codex-b".into()],
                ..Default::default()
            },
        );
        f.set_provider_settings(settings);
        assert_eq!(f.default_model_for("codex"), "custom-codex-a");
        assert_eq!(
            f.default_model_for_with(
                "codex",
                |_| panic!("live_models should not be called when custom models are set"),
                || Some("custom-codex-b".into()),
            ),
            "custom-codex-b"
        );
        assert_eq!(
            f.default_model_for_with(
                "codex",
                |_| panic!("live_models should not be called when custom models are set"),
                || Some("not-in-custom".into()),
            ),
            "custom-codex-a"
        );

        // Explicit default_model overrides custom pool and live models.
        let mut settings2 = BTreeMap::new();
        settings2.insert(
            "codex".to_owned(),
            ProviderSetting {
                default_model: "  explicit-codex  ".into(),
                models: vec!["custom-codex-a".into()],
                ..Default::default()
            },
        );
        f.set_provider_settings(settings2);
        assert_eq!(
            f.default_model_for_with(
                "codex",
                |_| panic!("live_models should not be called"),
                || panic!("config_default should not be called"),
            ),
            "explicit-codex"
        );

        // Empty custom models falls back to live models + config default.
        f.set_provider_settings(BTreeMap::new());
        assert_eq!(
            f.default_model_for_with(
                "codex",
                |cmd| {
                    assert_eq!(cmd, "codex");
                    vec!["gpt-6.3-astra".into(), "gpt-6-luna".into()]
                },
                || Some("gpt-6-luna".into()),
            ),
            "gpt-6-luna"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
