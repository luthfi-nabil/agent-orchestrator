//! The real backend: implements the UI's `Backend` trait on `am_engine::Engine` (several floors,
//! one per tab, queue and tab state owned by the engine). Maps engine data to the view model.
//!
//! Provider PATH and login checks are run by `am_engine::provider_login` (M7-B02); this file only
//! maps the result to the view model and keeps the check threads. Provider edits go through `Engine::set_provider_settings`: the engine applies them to its open
//! floors and saves them in the `providers` key of `app.json`, the one place it reads them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use am_core::queue::{ItemState, QueueKind as CoreKind, QueueSource as CoreSource};
use am_core::registry::{AgentRecord, AgentState as CoreState};
use am_engine::{
    AgentView, DeliveryStatus, Engine, EngineConfig, FloorEvent, FloorView, MessageRecord,
    OpenError,
};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::bridge::{Backend, EngineCommand, EngineEvent, Restored};
use crate::cmd::{perm_from_core, status_from_core};
use crate::model::*;
use crate::term::{Cell, TermColor, TermSnapshot};

/// Rows of scrollback sent to the UI.
mod map;
mod media;
mod providers;
#[cfg(test)]
mod tests;
use map::*;
use providers::*;

const HISTORY_ROWS: usize = 1500;

type HistoryEntry = ((usize, u16), Vec<Vec<Cell>>);

/// What the UI side keeps about one open floor.
struct Open {
    id: FloorId,
    /// The engine's id of the floor.
    fid: String,
    path: PathBuf,
    last: Option<FloorView>,
    messages: Vec<MessageView>,
    msgs_dirty: bool,
    msgs_at: Instant,
    watched: Option<String>,
    term_dirty: bool,
    /// Second watched agent: the popped-out terminal window.
    watched_extra: Option<String>,
    /// Cached scrollback per agent: (scrollback length, cols) -> rows (M24b).
    history: HashMap<String, HistoryEntry>,
    /// Temps seen running, to report them as finished when they vanish.
    seen_temps: HashMap<String, AgentInfo>,
    finished: Vec<FinishedTemp>,
    /// Last `done` subject per agent (the result line of a finished temp).
    done_notes: HashMap<String, String>,
    /// Queue per agent, as the UI shows it.
    queues: HashMap<String, QueueView>,
    /// Task board, questions and `board.md` as the engine last reported them.
    board: BoardData,
    plan: PlanData,
    guard: GuardData,
    chat_unread: (usize, usize),
    /// Counter for live event log rows.
    log_seq: u64,
}

/// Result of one provider check running in a background thread.
struct CheckResult {
    provider: Provider,
    version: Option<String>,
    path: Option<String>,
    login: LoginState,
    detail: String,
    /// The login part of the check ran (else only the install check).
    login_ran: bool,
    /// Live models discovered by the check (OpenCode / Codex).
    live_models: Option<Vec<String>>,
}

/// Result of one "Refresh models" run in a background thread (HF-Model-Refresh).
struct ModelsResult {
    provider: Provider,
    outcome: am_engine::model_refresh::RefreshOutcome,
}

pub struct EngineBackend {
    engine: Engine,
    rx: UnboundedReceiver<FloorEvent>,
    opens: Vec<Open>,
    next_id: FloorId,
    out: Vec<EngineEvent>,
    /// Recent folders the user removed from the list this session.
    forgotten: HashSet<String>,
    providers: Vec<ProviderInfo>,
    /// True when the user explicitly saved a custom Codex `default_model` in `app.json`.
    codex_default_overridden: bool,
    check_tx: Sender<(u64, CheckResult)>,
    check_rx: Receiver<(u64, CheckResult)>,
    models_tx: Sender<(u64, ModelsResult, Option<String>)>,
    models_rx: Receiver<(u64, ModelsResult, Option<String>)>,
    provider_generations: HashMap<Provider, u64>,
    /// Recording and speech: the engine's parts joined into the UI's whole (milestone 10).
    media: media::MediaBridge,
}

/// The tab's name: the folder's last part.
fn tab_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `fleet.json` and how old it is (from its modified time); both `None` when it does not exist.
fn read_fleet_file(path: &std::path::Path) -> FleetFile {
    let text = std::fs::read_to_string(path).ok();
    let age_secs = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|d| d.as_secs());
    FleetFile { text, age_secs }
}

impl EngineBackend {
    /// The app: tab state in `%APPDATA%\AgentMonitor\app.json`.
    pub fn new() -> Self {
        let cfg = EngineConfig::default();
        let (engine, rx) =
            match Engine::start_with_state(cfg.clone(), am_core::appstate::default_path()) {
                Ok(pair) => pair,
                Err(_) => Engine::start(cfg),
            };
        Self::with_engine(engine, rx)
    }

    /// Tab state kept in memory only (tests).
    #[cfg(test)]
    pub fn with_config(cfg: EngineConfig) -> Self {
        let (engine, rx) = Engine::start(cfg);
        Self::with_engine(engine, rx)
    }

    fn with_engine(engine: Engine, rx: UnboundedReceiver<FloorEvent>) -> Self {
        Self::with_engine_inner(engine, rx, None, true)
    }

    #[cfg(test)]
    pub(crate) fn with_engine_isolated(
        engine: Engine,
        rx: UnboundedReceiver<FloorEvent>,
        codex_live: &[String],
        codex_config_default: Option<&str>,
    ) -> Self {
        Self::with_engine_inner(engine, rx, Some((codex_live, codex_config_default)), false)
    }

    fn with_engine_inner(
        engine: Engine,
        rx: UnboundedReceiver<FloorEvent>,
        isolated_codex: Option<(&[String], Option<&str>)>,
        run_initial_checks: bool,
    ) -> Self {
        let (check_tx, check_rx) = channel();
        let (models_tx, models_rx) = channel();
        let saved = engine.provider_settings();
        if run_initial_checks {
            // HFM-8: the lists the last refresh saved are back before the pickers are built.
            let commands: Vec<_> = saved
                .iter()
                .map(|(id, cfg)| (id.as_str(), cfg.command.as_str()))
                .collect();
            am_engine::model_refresh::prime_from_store_for(&commands);
        }
        let codex_default_overridden = saved
            .get("codex")
            .is_some_and(|s| !s.default_model.trim().is_empty());
        let providers = match isolated_codex {
            Some((live, cfg_def)) => load_providers_with(&saved, live, cfg_def),
            None => load_providers(&saved),
        };
        // F21.4b: every model the UI lists (and each default model) starts as skip when unsaved.
        let known: Vec<(&str, Vec<String>)> = providers
            .iter()
            .map(|i| {
                let mut m = if i.cfg.provider == Provider::Custom {
                    vec![String::new()]
                } else {
                    i.models.clone()
                };
                if !i.cfg.default_model.trim().is_empty()
                    && !m.iter().any(|x| x == &i.cfg.default_model)
                {
                    m.push(i.cfg.default_model.clone());
                }
                (i.cfg.provider.id(), m)
            })
            .collect();
        engine.seed_skip_models(&known);
        let mut b = Self {
            engine,
            rx,
            opens: Vec::new(),
            next_id: 1,
            out: vec![],
            forgotten: HashSet::new(),
            providers,
            codex_default_overridden,
            check_tx,
            check_rx,
            models_tx,
            models_rx,
            provider_generations: HashMap::new(),
            media: media::MediaBridge::default(),
        };
        if run_initial_checks {
            b.start_checks(None, true, false);
        }
        b
    }

    fn track(&mut self, fid: String, path: PathBuf) -> FloorId {
        let id = self.next_id;
        self.next_id += 1;
        self.opens.push(Open {
            id,
            fid,
            path,
            last: None,
            messages: vec![],
            msgs_dirty: true,
            msgs_at: Instant::now() - Duration::from_secs(10),
            watched: None,
            term_dirty: false,
            watched_extra: None,
            history: HashMap::new(),
            seen_temps: HashMap::new(),
            finished: vec![],
            done_notes: HashMap::new(),
            queues: HashMap::new(),
            board: BoardData::default(),
            plan: PlanData::default(),
            guard: GuardData::default(),
            chat_unread: (0, 0),
            log_seq: 0,
        });
        id
    }

    /// Hand a bridge result on: commands to the floor that asked, events to the UI.
    fn send_media(&mut self, floor: FloorId, out: media::Out) {
        if let Some(fid) = self
            .opens
            .iter()
            .find(|o| o.id == floor)
            .map(|o| o.fid.clone())
        {
            for c in out.cmds {
                self.engine.send(&fid, c);
            }
        }
        self.out
            .extend(out.events.into_iter().map(EngineEvent::Media));
    }

    /// Run install and login checks in background threads (one per provider).
    fn start_checks(&mut self, only: Option<Provider>, with_login: bool, force_models: bool) {
        for p in &mut self.providers {
            if only.is_some_and(|o| o != p.cfg.provider) {
                continue;
            }
            if with_login {
                p.login_running = true;
            }
            let cfg = p.cfg.clone();
            let generation = self
                .provider_generations
                .get(&cfg.provider)
                .copied()
                .unwrap_or_default();
            let tx = self.check_tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send((
                    generation,
                    check_provider_refresh(&cfg, with_login, force_models),
                ));
            });
        }
        self.out.push(EngineEvent::Providers(self.providers_view()));
    }

    /// Run the model list command of `only` (or of every provider that has one) off the UI thread
    /// (HFM-1, HFM-7). A provider with no list command only keeps its "built-in" note.
    fn start_model_refresh(&mut self, only: Option<Provider>) {
        self.start_model_refresh_with(only, |provider, command, previous| {
            am_engine::model_refresh::refresh(provider.id(), command, previous)
        });
    }

    fn start_model_refresh_with(
        &mut self,
        only: Option<Provider>,
        refresh: impl Fn(Provider, &str, &[String]) -> am_engine::model_refresh::RefreshOutcome
            + Copy
            + Send
            + 'static,
    ) {
        for p in &mut self.providers {
            if only.is_some_and(|o| o != p.cfg.provider) {
                continue;
            }
            if !p.can_refresh_models() || p.models_refresh.running {
                continue;
            }
            p.models_refresh.running = true;
            let (provider, command, previous) =
                (p.cfg.provider, p.cfg.command.clone(), p.models.clone());
            let tx = self.models_tx.clone();
            let generation = self
                .provider_generations
                .get(&provider)
                .copied()
                .unwrap_or_default();
            let started = std::thread::Builder::new().spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    refresh(provider, &command, &previous)
                }))
                .unwrap_or_else(|_| {
                    am_engine::model_refresh::RefreshOutcome::Failed(
                        "model refresh worker panicked".into(),
                    )
                });
                let save_error = am_engine::model_refresh::take_save_error();
                let _ = tx.send((generation, ModelsResult { provider, outcome }, save_error));
            });
            if let Err(e) = started {
                p.models_refresh =
                    ModelsRefresh::failure(&format!("could not start model refresh: {e}"));
            }
        }
        self.out.push(EngineEvent::Providers(self.providers_view()));
    }

    /// Fold a finished refresh into the provider row: new list, skip-permissions seeds, note.
    /// A failure keeps the list; a default the user chose is never changed (HFM-4, HFM-5, HFM-6).
    fn apply_models_result(&mut self, r: ModelsResult) {
        use am_engine::model_refresh::RefreshOutcome;
        let mut seed: Option<(String, Vec<String>)> = None;
        let Some(p) = self
            .providers
            .iter_mut()
            .find(|p| p.cfg.provider == r.provider)
        else {
            return;
        };
        match r.outcome {
            RefreshOutcome::Ok { models, new_count } => {
                let next = am_core::models::effective_models_with_live(
                    p.cfg.provider.id(),
                    &p.cfg.models,
                    &models,
                );
                if p.models != next {
                    p.models = next.clone();
                    seed = Some((p.cfg.provider.id().to_owned(), next));
                }
                let at = chrono::Local::now().format("%H:%M").to_string();
                p.models_refresh = if r.provider == Provider::ClaudeCode {
                    ModelsRefresh::claude_done(models.len(), new_count)
                } else {
                    ModelsRefresh::done(models.len(), new_count, &at)
                };
                if r.provider == Provider::Codex && !self.codex_default_overridden {
                    // Codex's own default follows the live list until the user picks one.
                    let cfg_def = am_engine::codex_models::read_default_model();
                    let resolved =
                        resolve_codex_default_for_cfg(&p.cfg, &p.models, cfg_def.as_deref());
                    if p.cfg.default_model != resolved {
                        p.cfg.default_model = resolved;
                    }
                }
            }
            RefreshOutcome::Failed(reason) => {
                p.models_refresh = ModelsRefresh::failure(&reason);
                if r.provider == Provider::ClaudeCode {
                    p.models_refresh.note =
                        format!("Claude Code cache unavailable: {reason} (kept previous list)");
                }
            }
            RefreshOutcome::BuiltIn => {
                p.models_refresh = ModelsRefresh {
                    running: false,
                    note: ModelsRefresh::BUILT_IN_NOTE.into(),
                    failed: false,
                };
            }
        }
        if let Some((prov_id, models)) = seed {
            self.engine.seed_skip_models(&[(prov_id.as_str(), models)]);
        }
    }

    /// The engine floor id of the front tab, else of any open tab.
    fn any_floor(&self) -> Option<String> {
        self.engine
            .active_floor()
            .or_else(|| self.opens.first().map(|o| o.fid.clone()))
    }

    /// Send every provider's edited values to the engine (it saves them to `app.json`).
    fn push_settings(&self) {
        let old = self.engine.provider_settings();
        let mut m = std::collections::BTreeMap::new();
        for i in &self.providers {
            let keep = old
                .get(i.cfg.provider.id())
                .is_some_and(|s| s.allow_api_keys);
            let saved = if i.cfg.provider == Provider::Codex {
                let dyn_def =
                    (!self.codex_default_overridden).then_some(i.cfg.default_model.as_str());
                setting_of_with_codex_default(&i.cfg, keep, dyn_def)
            } else {
                setting_of(&i.cfg, keep)
            };
            if let Some(s) = saved {
                m.insert(i.cfg.provider.id().to_string(), s);
            }
        }
        self.engine.set_provider_settings(m);
    }

    fn providers_view(&self) -> Vec<ProviderInfo> {
        let mut v = self.providers.clone();
        for p in &mut v {
            p.agents = self
                .opens
                .iter()
                .filter_map(|o| o.last.as_ref())
                .flat_map(|f| f.agents.iter())
                .filter(|a| {
                    Provider::from_id(&a.record.provider) == p.cfg.provider && !a.record.archived
                })
                .count() as u32;
        }
        v
    }

    fn apply_check(&mut self, r: CheckResult) {
        let cfg_def = (r.provider == Provider::Codex)
            .then(am_engine::codex_models::read_default_model)
            .flatten();
        self.apply_check_with(r, cfg_def.as_deref());
    }

    fn apply_check_with(&mut self, r: CheckResult, codex_config_default: Option<&str>) {
        let mut seed_models: Option<(String, Vec<String>)> = None;
        let Some(p) = self
            .providers
            .iter_mut()
            .find(|p| p.cfg.provider == r.provider)
        else {
            return;
        };
        p.version = r.version;
        p.path = r.path;
        p.checked_at = chrono::Local::now().format("%H:%M").to_string();
        if r.login == LoginState::NotInstalled || r.login_ran {
            p.login = r.login;
            p.login_detail = r.detail;
        }
        if r.live_models.is_none() && p.cfg.models.is_empty() {
            p.login_running = false;
            return;
        }
        if matches!(r.provider, Provider::OpenCode | Provider::OpenCodeGo) {
            let live = r.live_models.as_deref().unwrap_or(&[]);
            let filtered = am_core::models::filter_opencode_models(p.cfg.provider.id(), live);
            if filtered.is_empty() && p.cfg.models.is_empty() {
                p.login_running = false;
                return;
            }
            let next = am_core::models::effective_models_with_live(
                p.cfg.provider.id(),
                &p.cfg.models,
                &filtered,
            );
            if p.models != next {
                p.models = next.clone();
                seed_models = Some((p.cfg.provider.id().to_owned(), next));
            }
        } else if r.provider == Provider::Codex {
            let live = r.live_models.as_deref().unwrap_or(&[]);
            let next = am_core::models::effective_models_with_live(
                p.cfg.provider.id(),
                &p.cfg.models,
                live,
            );
            if p.models != next {
                p.models = next.clone();
                if !live.is_empty() || !p.cfg.models.is_empty() {
                    seed_models = Some((p.cfg.provider.id().to_owned(), next));
                }
            }
            if !self.codex_default_overridden {
                let pool = if !p.cfg.models.is_empty() {
                    p.models.as_slice()
                } else {
                    live
                };
                let resolved =
                    am_core::models::resolve_codex_default_model(pool, codex_config_default);
                if p.cfg.default_model != resolved {
                    p.cfg.default_model = resolved;
                }
            }
        }
        p.login_running = false;
        if let Some((prov_id, models)) = seed_models {
            self.engine.seed_skip_models(&[(prov_id.as_str(), models)]);
        }
    }

    fn save_provider_with(
        &mut self,
        mut cfg: ProviderConfig,
        codex_live: &[String],
        _codex_config_default: Option<&str>,
        run_checks: bool,
    ) {
        let p = cfg.provider;
        if let Some(i) = self.providers.iter_mut().find(|i| i.cfg.provider == p) {
            if p == Provider::Codex {
                if cfg.default_model_explicit || cfg.default_model != i.cfg.default_model {
                    self.codex_default_overridden = !cfg.default_model.trim().is_empty();
                }
                cfg.default_model_explicit = self.codex_default_overridden;
            }
            let same_command = i.cfg.command == cfg.command;
            let retained: Vec<String> =
                if same_command && i.cfg.models.is_empty() && codex_live.is_empty() {
                    i.models.clone()
                } else {
                    codex_live.to_vec()
                };
            if !same_command {
                *self.provider_generations.entry(p).or_default() += 1;
                i.models_refresh = Default::default();
                i.login_running = false;
            }
            i.cfg = cfg;
            i.sync_cancel();
            i.models = if p == Provider::Codex {
                am_core::models::effective_models_with_live(p.id(), &i.cfg.models, &retained)
            } else {
                am_engine::opencode_models::effective_models(p.id(), &i.cfg.command, &i.cfg.models)
            };
        }
        self.push_settings();
        if run_checks {
            self.start_checks(Some(p), true, true);
        }
    }

    fn reset_provider_with(
        &mut self,
        p: Provider,
        codex_live: &[String],
        codex_config_default: Option<&str>,
        run_checks: bool,
    ) {
        if let Some(i) = self.providers.iter_mut().find(|i| i.cfg.provider == p) {
            *self.provider_generations.entry(p).or_default() += 1;
            i.models_refresh = Default::default();
            i.login_running = false;
            i.cfg = ProviderConfig::defaults(p);
            if p == Provider::Codex {
                self.codex_default_overridden = false;
                i.cfg.default_model =
                    resolve_codex_default_for_cfg(&i.cfg, codex_live, codex_config_default);
            }
            i.sync_cancel();
            i.models = if p == Provider::Codex {
                am_core::models::effective_models_with_live(p.id(), &i.cfg.models, codex_live)
            } else {
                am_engine::opencode_models::effective_models(p.id(), &i.cfg.command, &i.cfg.models)
            };
        }
        self.push_settings();
        if run_checks {
            self.start_checks(Some(p), true, true);
        }
    }
}

impl Default for EngineBackend {
    fn default() -> Self {
        Self::new()
    }
}

/// The engine keeps canonical paths (`\\?\C:\...` on Windows); show the plain form.
fn clean_path(s: &str) -> PathBuf {
    PathBuf::from(s.strip_prefix("\\\\?\\").unwrap_or(s))
}

fn open_err(e: OpenError) -> String {
    match e {
        OpenError::AlreadyOpen(_) => "This folder is already open in a tab.".into(),
        OpenError::Locked(m) => format!("This folder is open in another window. {m}"),
        OpenError::TooManyTabs(n) => format!("{n} tabs are open (the limit). Close a tab first."),
        OpenError::Failed(m) => format!("cannot open folder: {m}"),
    }
}

// ---- floor snapshot ---------------------------------------------------------------------------

impl Open {
    fn refresh_messages(&mut self, eng: &Engine, force: bool) {
        if !(force || self.msgs_dirty || self.msgs_at.elapsed() > Duration::from_secs(2)) {
            return;
        }
        self.msgs_dirty = false;
        self.msgs_at = Instant::now();
        let Some(v) = &self.last else { return };
        let mut seen: HashMap<String, MessageView> = HashMap::new();
        for a in &v.agents {
            for rec in eng.messages(&self.fid, &a.record.id) {
                let mv = message_view(&rec, None);
                // Delivered copies win over the sender's `.sent` copy of the same id.
                match seen.get(&mv.id) {
                    Some(old)
                        if rec.status == DeliveryStatus::Sent
                            && old.delivery != Delivery::Delivered => {}
                    _ => {
                        seen.insert(mv.id.clone(), mv);
                    }
                }
            }
        }
        let mut all: Vec<MessageView> = seen.into_values().collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        self.messages = all;
    }

    fn snapshot(&mut self) -> Option<FloorSnapshot> {
        let v = self.last.clone()?;
        let mut agents: Vec<AgentInfo> = v.agents.iter().map(agent_info).collect();
        for a in &mut agents {
            if let Some(q) = self.queues.get(&a.id) {
                a.queue = q.summary();
            }
        }
        // Temps that disappeared are finished.
        let now_ids: Vec<&str> = agents.iter().map(|a| a.id.as_str()).collect();
        let gone: Vec<String> = self
            .seen_temps
            .keys()
            .filter(|k| !now_ids.contains(&k.as_str()))
            .cloned()
            .collect();
        for id in gone {
            if let Some(info) = self.seen_temps.remove(&id) {
                let note = self.done_notes.get(&id).cloned();
                let branch = info.branch.clone().unwrap_or_default();
                self.finished.insert(
                    0,
                    FinishedTemp {
                        id: id.clone(),
                        objective: info.objective.clone().unwrap_or_default(),
                        ok: note.is_some(),
                        result: note.unwrap_or_else(|| "stopped before reporting".into()),
                        branch,
                        ended: chrono::Local::now().format("%H:%M").to_string(),
                    },
                );
            }
        }
        for a in &agents {
            if a.kind == AgentKind::Temp {
                self.seen_temps.insert(a.id.clone(), a.clone());
            }
        }
        let tokens_today = agents.iter().filter_map(|a| a.tokens).sum();
        let name = v
            .project
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some(FloorSnapshot {
            folder_name: name,
            folder_path: v.project.clone(),
            ticket_prefix: v.settings.key_prefix.clone(),
            agents,
            messages: self.messages.clone(),
            temps: TempSettings {
                allowed: v.settings.temps_enabled,
                cap: v.settings.max_temps,
            },
            held: v
                .held
                .iter()
                .map(|h| HeldTemp {
                    id: h.key.clone(),
                    objective: h.objective.clone(),
                    from: h.from.clone(),
                    isolate: h.isolate,
                    requested: clock(&h.requested),
                })
                .collect(),
            finished: self.finished.clone(),
            tokens_today,
            queues: self.queues.clone(),
            board: self.board.clone(),
            plan: self.plan.clone(),
            guard: self.guard.clone(),
            chat_unread: self.chat_unread,
            chat_confirm: v.settings.chat_confirm_floor_post,
            workflow: crate::workflow_map::summary(&v.workflow),
            prds: crate::prd_map::summary_list(&v.prds),
            auto_sleep_minutes: v.auto_sleep_minutes,
            sleep_background_tabs_on_start: v.sleep_background_tabs_on_start,
        })
    }

    fn term_snapshot(&mut self, eng: &Engine, agent: &str) -> TermSnapshot {
        let Some(session) = eng.terminal(&self.fid, agent) else {
            return TermSnapshot::default();
        };
        // Always the live view: the UI does its own scrollback over `lines`.
        session.scroll_to(0);
        let snap = session.snapshot();
        let key = (snap.scrollback_len, snap.cols);
        let hist = match self.history.get(agent) {
            Some((k, rows)) if *k == key => rows.clone(),
            _ => {
                let rows: Vec<Vec<Cell>> = session
                    .history_rows(HISTORY_ROWS)
                    .iter()
                    .map(|r| r.iter().map(term_cell).collect())
                    .collect();
                self.history.insert(agent.to_owned(), (key, rows.clone()));
                rows
            }
        };
        let mut lines = hist;
        for r in 0..snap.rows {
            let start = r as usize * snap.cols as usize;
            lines.push(
                snap.cells[start..start + snap.cols as usize]
                    .iter()
                    .map(term_cell)
                    .collect(),
            );
        }
        TermSnapshot {
            screen_rows: snap.rows,
            lines,
            cursor: snap
                .cursor_visible
                .then_some((snap.cursor_row, snap.cursor_col)),
            alt_screen: snap.alt_screen,
            // Mode 9 (press only) has no wheel; 1000 and up do.
            mouse_report: matches!(
                snap.mouse_mode,
                am_term::MouseMode::PressRelease
                    | am_term::MouseMode::ButtonMotion
                    | am_term::MouseMode::AnyMotion
            ),
            mouse_enc: match snap.mouse_encoding {
                am_term::MouseEncoding::Default => crate::term::MouseEnc::Normal,
                am_term::MouseEncoding::Utf8 => crate::term::MouseEnc::Utf8,
                am_term::MouseEncoding::Sgr => crate::term::MouseEnc::Sgr,
            },
        }
    }
}

// ---- Backend ----------------------------------------------------------------------------------

impl crate::bridge::BotBackend for EngineBackend {
    fn bot_command(
        &mut self,
        command: crate::bridge::BotCommand,
    ) -> Result<(), crate::bridge::Busy> {
        self.engine.bot_command(command)
    }

    fn bot_events(&mut self) -> Vec<crate::bridge::BotEvent> {
        self.engine.bot_events()
    }
}

impl Backend for EngineBackend {
    fn open_floor(&mut self, path: PathBuf) -> Result<FloorId, String> {
        if !path.is_dir() {
            return Err(format!("Folder not found: {}", path.display()));
        }
        // Blocks until the floor is open (the engine's own contract).
        let fid = self.engine.open_folder(&path).map_err(open_err)?;
        Ok(self.track(fid, path))
    }

    fn close_floor(&mut self, floor: FloorId) {
        if let Some(pos) = self.opens.iter().position(|o| o.id == floor) {
            let o = self.opens.remove(pos);
            // The agents stop; sessions stay resumable; the folder joins the closed list.
            let _ = self.engine.close_floor(&o.fid);
        }
        if let Some(e) = self.media.floor_closed(floor) {
            self.out.push(EngineEvent::Media(e));
        }
        self.out.push(EngineEvent::Providers(self.providers_view()));
    }

    fn activate_floor(&mut self, floor: FloorId) {
        if let Some(o) = self.opens.iter().find(|o| o.id == floor) {
            self.engine.activate(&o.fid);
        }
    }

    fn start_floor(&mut self, floor: FloorId) {
        if let Some(o) = self.opens.iter().find(|o| o.id == floor) {
            self.engine.start_floor(&o.fid);
        }
    }

    fn move_floor(&mut self, from: usize, to: usize) {
        let _ = self.engine.move_floor(from, to);
        // Keep the UI's own order the same as the engine's.
        if from < self.opens.len() && to < self.opens.len() {
            let o = self.opens.remove(from);
            self.opens.insert(to, o);
        }
    }

    fn restore_tabs(&mut self) -> Restored {
        let mut tabs = Vec::new();
        for r in self.engine.restore_tabs() {
            let path = clean_path(&r.path);
            let res = match r.floor {
                Ok(fid) => Ok(self.track(fid, path.clone())),
                Err(e) => Err(open_err(e)),
            };
            tabs.push((path, res));
        }
        let active = self.engine.active_floor().and_then(|a| {
            self.engine
                .floors()
                .into_iter()
                .find(|f| f.floor == a)
                .map(|f| clean_path(&f.path.to_string_lossy()))
        });
        self.engine.start_bots();
        Restored { tabs, active }
    }

    fn recently_closed(&self) -> Vec<PathBuf> {
        self.engine
            .recently_closed()
            .into_iter()
            .map(|p| clean_path(&p))
            .collect()
    }

    fn send(&mut self, floor: FloorId, cmd: EngineCommand) {
        if let Some(o) = self.opens.iter().find(|o| o.id == floor) {
            self.engine.send(&o.fid, cmd);
        }
    }

    fn term_input(&mut self, floor: FloorId, agent: &str, bytes: Vec<u8>) {
        let Some(o) = self.opens.iter().find(|o| o.id == floor) else {
            return;
        };
        if let Some(t) = self.engine.terminal(&o.fid, agent) {
            let _ = t.write_user(&bytes);
        }
    }

    fn term_resize(&mut self, floor: FloorId, agent: &str, cols: u16, rows: u16) {
        let Some(o) = self.opens.iter_mut().find(|o| o.id == floor) else {
            return;
        };
        if let Some(t) = self.engine.terminal(&o.fid, agent) {
            let _ = t.resize(rows, cols);
        }
        o.term_dirty = true;
    }

    fn watch_terminal(&mut self, floor: FloorId, agent: Option<String>) {
        if let Some(o) = self.opens.iter_mut().find(|o| o.id == floor) {
            o.watched = agent;
            o.term_dirty = true;
        }
    }

    fn watch_terminal_extra(&mut self, floor: FloorId, agent: Option<String>) {
        if let Some(o) = self.opens.iter_mut().find(|o| o.id == floor) {
            o.watched_extra = agent;
            o.term_dirty = true;
        }
    }

    fn read_log(&mut self, floor: FloorId, all: bool) {
        let Some(o) = self.opens.iter().find(|o| o.id == floor) else {
            return;
        };
        let layout = am_core::FloorLayout::new(&o.path);
        let data = read_log_files(&layout.log(), all);
        self.out.push(EngineEvent::LogFile {
            floor: o.id,
            data: Box::new(data),
        });
    }

    fn activity_load(&mut self, floor: FloorId, agent: &str, before: Option<u64>, limit: usize) {
        self.send(
            floor,
            EngineCommand::ActivityLoad {
                agent: agent.to_string(),
                before,
                limit,
            },
        );
    }

    fn activity_unwatch(&mut self, floor: FloorId, agent: &str) {
        self.send(floor, EngineCommand::ActivityUnwatch(agent.to_string()));
    }

    fn activity_search(&mut self, floor: FloorId, agent: &str, q: crate::activity::ActivityQuery) {
        self.send(
            floor,
            EngineCommand::ActivitySearch {
                agent: agent.to_string(),
                text: q.text,
                kinds: crate::activity_map::kinds_of(&q.chips),
                failed_only: q.failed_only,
                limit: q.limit,
            },
        );
    }

    fn activity_set_on(&mut self, floor: FloorId, on: bool) {
        self.send(floor, EngineCommand::SetActivity(on));
    }

    fn read_fleet(&mut self, floor: FloorId) {
        let Some(o) = self.opens.iter().find(|o| o.id == floor) else {
            return;
        };
        let path = am_core::FloorLayout::new(&o.path).fleet();
        let file = read_fleet_file(&path);
        self.out.push(EngineEvent::Fleet { floor: o.id, file });
    }

    fn listener(&self) -> (crate::automations::Listener, u16) {
        (
            crate::auto_map::listener(&self.engine.webhook_listener()),
            self.engine.webhook_port(),
        )
    }

    fn set_webhook_port(&mut self, port: u16) {
        self.engine.set_webhook_port(port);
    }

    fn ai_choice(&self, which: crate::ai_job::AiUse) -> Option<(Provider, String)> {
        let _lock = am_core::appstate::lock_app_json();
        let state = am_core::appstate::AppState::load(&am_core::appstate::default_path()).ok()?;
        // The old workflow-review choice is the fallback for that picker.
        let value = state
            .extra
            .get("aiJobChoices")
            .and_then(|c| c.get(which.key()))
            .or_else(|| {
                (which == crate::ai_job::AiUse::WorkflowReview)
                    .then(|| state.extra.get("workflowReviewChoice"))
                    .flatten()
            })?;
        let provider = value.get("provider")?.as_str()?;
        let provider = Provider::ALL.into_iter().find(|p| p.id() == provider)?;
        let model = value.get("model")?.as_str()?.to_owned();
        Some((provider, model))
    }

    fn save_ai_choice(&mut self, which: crate::ai_job::AiUse, provider: Provider, model: &str) {
        let _lock = am_core::appstate::lock_app_json();
        let path = am_core::appstate::default_path();
        if let Ok(mut state) = am_core::appstate::AppState::load(&path) {
            let entry = state
                .extra
                .entry("aiJobChoices".to_owned())
                .or_insert_with(|| serde_json::json!({}));
            if !entry.is_object() {
                *entry = serde_json::json!({});
            }
            entry[which.key()] = serde_json::json!({"provider": provider.id(), "model": model});
            if let Err(error) = state.save(&path) {
                eprintln!("Could not save AI job preference: {error}");
            }
        }
    }

    fn trust_folders(&self) -> bool {
        self.engine.trust_folders()
    }

    fn skip_settings(&self) -> SkipSettings {
        SkipSettings::from_map(self.engine.skip_permissions().providers)
    }

    fn set_skip_permission(&mut self, provider: Provider, model: &str, skip: bool) {
        self.engine.set_skip_permission(provider.id(), model, skip);
    }

    fn ignore_limit_settings(&self) -> IgnoreLimitSettings {
        IgnoreLimitSettings::from_map(self.engine.ignore_limit().providers)
    }

    fn set_ignore_limit(&mut self, provider: Provider, model: &str, ignore: bool) {
        self.engine.set_ignore_limit(provider.id(), model, ignore);
    }

    fn set_trust_folders(&mut self, on: bool) {
        self.engine.set_trust_folders(on);
    }

    fn queue_continue_on_failure(&self) -> bool {
        self.engine.queue_continue_on_failure()
    }

    fn set_queue_continue_on_failure(&mut self, on: bool) {
        self.engine.set_queue_continue_on_failure(on);
    }

    fn sleep_background_tabs_on_start(&self) -> bool {
        self.engine.sleep_background_tabs_on_start()
    }

    fn set_sleep_background_tabs(&mut self, on: bool) {
        self.engine.set_sleep_background_tabs(on);
    }

    fn provider_cmd(&mut self, cmd: ProviderCmd) {
        match cmd {
            ProviderCmd::CheckAll => self.start_checks(None, true, true),
            ProviderCmd::TestLogin(p) => self.start_checks(Some(p), true, true),
            ProviderCmd::RefreshModels(p) => self.start_model_refresh(Some(p)),
            ProviderCmd::RefreshAllModels => self.start_model_refresh(None),
            ProviderCmd::Save(cfg) => {
                let (live, cfg_def) = if cfg.provider == Provider::Codex {
                    (
                        am_engine::codex_models::live_models(&cfg.command),
                        am_engine::codex_models::read_default_model(),
                    )
                } else {
                    (Vec::new(), None)
                };
                self.save_provider_with(cfg, &live, cfg_def.as_deref(), true);
            }
            ProviderCmd::Reset(p) => {
                let (live, cfg_def) = if p == Provider::Codex {
                    (
                        am_engine::codex_models::live_models(Provider::Codex.default_command()),
                        am_engine::codex_models::read_default_model(),
                    )
                } else {
                    (Vec::new(), None)
                };
                self.reset_provider_with(p, &live, cfg_def.as_deref(), true);
            }
            ProviderCmd::TestBrief(p) => {
                let Some(fid) = self.any_floor() else {
                    self.out.push(EngineEvent::Error(
                        "Open a folder first: the brief test runs a short-lived agent on a floor."
                            .into(),
                    ));
                    return;
                };
                if let Some(i) = self.providers.iter_mut().find(|i| i.cfg.provider == p) {
                    i.brief_running = Some("…".into());
                }
                self.engine
                    .send(&fid, am_engine::EngineCommand::TestBrief(p.id().into()));
                self.out.push(EngineEvent::Providers(self.providers_view()));
            }
            ProviderCmd::LoginInTerminal(p) => {
                let Some(fid) = self.any_floor() else {
                    self.out.push(EngineEvent::Error(
                        "Open a folder first, or run the CLI's own login in a terminal.".into(),
                    ));
                    return;
                };
                let command = self
                    .providers
                    .iter()
                    .find(|i| i.cfg.provider == p)
                    .map(|i| i.cfg.login_command.clone())
                    .unwrap_or_default();
                self.engine.send(
                    &fid,
                    am_engine::EngineCommand::LoginInTerminal {
                        provider: p.id().into(),
                        command,
                    },
                );
                if let Some(i) = self.providers.iter_mut().find(|i| i.cfg.provider == p) {
                    i.login_detail =
                        "Login opened in a terminal window. Finish it there, then press Test login."
                            .into();
                }
                self.out.push(EngineEvent::Providers(self.providers_view()));
            }
        }
    }

    fn providers(&self) -> Vec<ProviderInfo> {
        self.providers_view()
    }

    fn poll(&mut self) -> Vec<EngineEvent> {
        let mut out = std::mem::take(&mut self.out);
        let mut providers_changed = false;
        while let Ok((generation, r)) = self.check_rx.try_recv() {
            if self
                .provider_generations
                .get(&r.provider)
                .copied()
                .unwrap_or_default()
                != generation
            {
                continue;
            }
            self.apply_check(r);
            providers_changed = true;
        }
        while let Ok((generation, r, save_error)) = self.models_rx.try_recv() {
            if self
                .provider_generations
                .get(&r.provider)
                .copied()
                .unwrap_or_default()
                != generation
            {
                continue;
            }
            let provider = r.provider;
            self.apply_models_result(r);
            if let Some(error) = save_error {
                if let Some(p) = self
                    .providers
                    .iter_mut()
                    .find(|p| p.cfg.provider == provider)
                {
                    p.models_refresh.note.push_str(&format!("; {error}"));
                    p.models_refresh.failed = true;
                }
            }
            providers_changed = true;
        }
        let mut dirty: HashSet<FloorId> = HashSet::new();
        while let Ok(FloorEvent { floor, event }) = self.rx.try_recv() {
            let engine = &self.engine;
            // App wide recording and speech news comes with an empty floor id.
            if let am_engine::EngineEvent::Media(m) = event {
                out.extend(self.media.on_media(m).into_iter().map(EngineEvent::Media));
                continue;
            }
            let Some(o) = self.opens.iter_mut().find(|o| o.fid == floor) else {
                continue;
            };
            match event {
                am_engine::EngineEvent::Media(_) => {}
                am_engine::EngineEvent::AiJob(e) => out.push(EngineEvent::AiJob {
                    floor: o.id,
                    note: crate::ai_job::AiJobNote::Event(e),
                }),
                am_engine::EngineEvent::AiJobList(list) => out.push(EngineEvent::AiJob {
                    floor: o.id,
                    note: crate::ai_job::AiJobNote::List(list),
                }),
                am_engine::EngineEvent::PrdAi(p) => out.push(EngineEvent::AiJob {
                    floor: o.id,
                    note: crate::ai_job::AiJobNote::Prd(p),
                }),
                am_engine::EngineEvent::Assist(a) => {
                    out.push(EngineEvent::Media(media::MediaBridge::on_assist(a)))
                }
                am_engine::EngineEvent::Voice(v) => {
                    out.push(EngineEvent::Media(media::MediaBridge::on_voice(v)))
                }
                am_engine::EngineEvent::Meeting(m) => {
                    let tab = tab_name(&o.path);
                    let r = self.media.on_meeting(o.id, &tab, m);
                    out.extend(r.events.into_iter().map(EngineEvent::Media));
                    for c in r.cmds {
                        engine.send(&o.fid, c);
                    }
                }
                am_engine::EngineEvent::LoginChecked(r) => {
                    // Keep the provider list in step with the engine's own login check.
                    if let Some(p) = self
                        .providers
                        .iter_mut()
                        .find(|p| p.cfg.provider == Provider::from_id(&r.provider))
                    {
                        p.login = match r.status {
                            am_engine::LoginStatus::LoggedIn => LoginState::LoggedIn,
                            am_engine::LoginStatus::NotLoggedIn => LoginState::NotLoggedIn,
                            am_engine::LoginStatus::Unknown => LoginState::Unverified,
                            am_engine::LoginStatus::NotRequired => LoginState::NoCheck,
                        };
                        p.login_detail = r.detail;
                        p.login_running = false;
                        providers_changed = true;
                    }
                }
                am_engine::EngineEvent::BriefTested(r) => {
                    if let Some(p) = self
                        .providers
                        .iter_mut()
                        .find(|p| p.cfg.provider == Provider::from_id(&r.provider))
                    {
                        p.brief_running = None;
                        p.brief = if r.ok {
                            BriefResult::Confirmed(r.detail)
                        } else {
                            BriefResult::Unconfirmed(r.detail)
                        };
                        providers_changed = true;
                    }
                }
                am_engine::EngineEvent::Floor(v) => {
                    // The red bar and the tab mark follow this floor's meeting (any tab).
                    let tab = tab_name(&o.path);
                    out.extend(
                        self.media
                            .view(o.id, &tab, v.meeting.as_ref())
                            .map(EngineEvent::Media),
                    );
                    o.chat_unread = (v.chat_unread.you, v.chat_unread.reports);
                    o.last = Some(*v);
                    dirty.insert(o.id);
                    providers_changed = true;
                }
                am_engine::EngineEvent::Guard(g) => {
                    o.guard = crate::guard_map::map_guard_view(&g);
                    dirty.insert(o.id);
                }
                am_engine::EngineEvent::Terminal { agent } => {
                    if o.watched.as_deref() == Some(agent.as_str())
                        || o.watched_extra.as_deref() == Some(agent.as_str())
                    {
                        o.term_dirty = true;
                    }
                }
                am_engine::EngineEvent::Message(m) => {
                    o.msgs_dirty = true;
                    if m.act == am_core::Act::Done {
                        o.done_notes.insert(m.from.clone(), m.subject.clone());
                    }
                    dirty.insert(o.id);
                }
                am_engine::EngineEvent::MessageUpdate(_) => {
                    o.msgs_dirty = true;
                    dirty.insert(o.id);
                }
                am_engine::EngineEvent::Queue(q) => {
                    let active = o
                        .last
                        .as_ref()
                        .and_then(|f| f.agents.iter().find(|a| a.record.id == q.agent))
                        .is_some_and(|a| a.state == CoreState::Active);
                    o.queues
                        .insert(q.agent.clone(), map_queue(engine, &o.fid, &q, active));
                    dirty.insert(o.id);
                }
                am_engine::EngineEvent::Composer(c) => {
                    if let Some((agent, note)) = crate::composer_map::note(&c) {
                        out.push(EngineEvent::Composer {
                            floor: o.id,
                            agent,
                            note,
                        });
                    }
                }
                am_engine::EngineEvent::Chat(c) => {
                    let live: Vec<String> = o
                        .last
                        .as_ref()
                        .map(|v| v.agents.iter().map(|a| a.record.id.clone()).collect())
                        .unwrap_or_default();
                    let n = crate::chat_map::note(
                        &c,
                        &crate::chat::today_iso(),
                        &|id| live.iter().any(|x| x == id),
                        false,
                    );
                    if let crate::chat::ChatNote::Unread { you, reports } = &n {
                        // The badge on a background tab: carried in the next floor snapshot.
                        o.chat_unread = (*you, *reports);
                        dirty.insert(o.id);
                    }
                    out.push(EngineEvent::Chat {
                        floor: o.id,
                        note: n,
                    });
                }
                am_engine::EngineEvent::Activity { agent, page } => {
                    out.push(EngineEvent::Activity {
                        floor: o.id,
                        note: crate::activity::ActivityNote::Page {
                            agent,
                            page: crate::activity_map::page(&page),
                        },
                    });
                }
                am_engine::EngineEvent::ActivityFound {
                    agent,
                    query,
                    entries,
                    more,
                } => {
                    out.push(EngineEvent::Activity {
                        floor: o.id,
                        note: crate::activity::ActivityNote::Found {
                            agent,
                            query,
                            entries: crate::activity_map::entries(&entries),
                            more,
                        },
                    });
                }
                am_engine::EngineEvent::ActivityNew { agent, entries } => {
                    out.push(EngineEvent::Activity {
                        floor: o.id,
                        note: crate::activity::ActivityNote::New {
                            agent,
                            entries: crate::activity_map::entries(&entries),
                        },
                    });
                }
                am_engine::EngineEvent::Board(b) => {
                    o.board = map_board(&b);
                    dirty.insert(o.id);
                }
                am_engine::EngineEvent::Plan(p) => {
                    o.plan = map_plan(&p);
                    dirty.insert(o.id);
                }
                am_engine::EngineEvent::Memory(m) => out.push(EngineEvent::Memory {
                    floor: o.id,
                    agent: m.agent.clone(),
                    data: Box::new(map_memory(&m.view)),
                }),
                am_engine::EngineEvent::ArchiveText(t) => out.push(EngineEvent::ArchiveText {
                    floor: o.id,
                    agent: t.agent,
                    file: t.file,
                    text: t.text,
                }),
                am_engine::EngineEvent::Skills(v) => out.push(EngineEvent::Skills {
                    floor: o.id,
                    agent: v.agent.clone(),
                    data: map_skills(&v),
                }),
                am_engine::EngineEvent::Clear(c) => out.push(EngineEvent::Clear {
                    floor: o.id,
                    agent: c.agent,
                    stage: match c.stage {
                        am_engine::ClearStage::Summary => crate::bridge::ClearStep::Summary,
                        am_engine::ClearStage::Reset => crate::bridge::ClearStep::Reset,
                        am_engine::ClearStage::Brief => crate::bridge::ClearStep::Brief,
                        am_engine::ClearStage::Done => crate::bridge::ClearStep::Done,
                    },
                    result: c.result,
                }),
                // The same failure arrives as `Fault` with its code and agent.
                am_engine::EngineEvent::Error(_) => {}
                am_engine::EngineEvent::Fault(v) => out.push(EngineEvent::Fault {
                    floor: o.id,
                    fault: crate::bridge::FaultView {
                        is_error: v.severity == am_core::errcode::Severity::Error,
                        code: v.code,
                        agent: v.agent,
                        text: v.text,
                        time: v.time,
                    },
                }),
                am_engine::EngineEvent::Recovered(r) => {
                    let summary = r.summary();
                    if !summary.is_empty() {
                        out.push(EngineEvent::Recovered { summary });
                    }
                }
                am_engine::EngineEvent::EngineStopped(m) => out.push(EngineEvent::EngineStopped(m)),
                // A new ask is also inside the next `Board` event.
                am_engine::EngineEvent::Log(ev) => {
                    o.log_seq += 1;
                    let data = ev.data.clone();
                    let kind = serde_json::to_value(ev.kind)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default();
                    let raw = serde_json::to_string(&ev).unwrap_or_default();
                    out.push(EngineEvent::LogLine {
                        floor: o.id,
                        row: Box::new(LogRow::new(
                            format!("live:{}", o.log_seq),
                            0,
                            &ev.time,
                            &kind,
                            ev.agent.as_deref(),
                            &data,
                            raw,
                        )),
                    });
                }
                am_engine::EngineEvent::PromptHistory { target, entries } => {
                    out.push(EngineEvent::PromptHistory {
                        floor: o.id,
                        target,
                        entries,
                    });
                }
                am_engine::EngineEvent::Closed | am_engine::EngineEvent::AskNew(_) => {}
                am_engine::EngineEvent::Sleep(s) => {
                    out.push(EngineEvent::Sleep {
                        floor: o.id,
                        note: sleep_note(s),
                    });
                }
                am_engine::EngineEvent::Handoff(h) => {
                    out.push(EngineEvent::Handoff {
                        floor: o.id,
                        note: handoff_note(h),
                    });
                }
                am_engine::EngineEvent::Prd(p) => {
                    if let am_engine::PrdEvent::List(ref list) = p {
                        if let Some(last) = o.last.as_mut() {
                            last.prds = list.clone();
                        }
                        dirty.insert(o.id);
                    }
                    out.push(EngineEvent::Prd {
                        floor: o.id,
                        note: crate::prd_map::event(p),
                    });
                }
                am_engine::EngineEvent::Workflow(w) => {
                    if let am_engine::WorkflowEvent::Status(ref st) = w {
                        if let Some(last) = o.last.as_mut() {
                            last.workflow = st.summary.clone();
                        }
                        dirty.insert(o.id);
                    }
                    out.push(EngineEvent::Workflow {
                        floor: o.id,
                        note: crate::workflow_map::event(w),
                    });
                }
                am_engine::EngineEvent::Automations(a) => out.push(EngineEvent::Automations {
                    floor: o.id,
                    data: Box::new(crate::auto_map::data(&a)),
                    secrets: crate::auto_map::secrets(&a),
                }),
                am_engine::EngineEvent::WebhookSecret { id, value } => {
                    out.push(EngineEvent::WebhookSecret {
                        floor: o.id,
                        id,
                        value: crate::automations::Secret(value.0),
                    })
                }
            }
        }
        let engine = &self.engine;
        for o in &mut self.opens {
            let before = o.messages.len();
            o.refresh_messages(engine, false);
            if o.messages.len() != before {
                dirty.insert(o.id);
            }
            if dirty.contains(&o.id) {
                if let Some(s) = o.snapshot() {
                    out.push(EngineEvent::Floor(o.id, Box::new(s)));
                }
            }
            if o.term_dirty {
                o.term_dirty = false;
                let mut ids: Vec<String> = o.watched.iter().cloned().collect();
                if let Some(x) = o.watched_extra.clone().filter(|x| !ids.contains(x)) {
                    ids.push(x);
                }
                o.history.retain(|k, _| ids.contains(k));
                for id in ids {
                    let snap = o.term_snapshot(engine, &id);
                    out.push(EngineEvent::Terminal {
                        floor: o.id,
                        agent: id,
                        snapshot: Box::new(snap),
                    });
                }
            }
        }
        if providers_changed {
            out.push(EngineEvent::Providers(self.providers_view()));
        }
        out
    }

    fn recent_folders(&self) -> Vec<RecentFolder> {
        self.engine
            .recent_folders()
            .into_iter()
            .filter(|p| !self.forgotten.contains(p))
            .map(|p| recent_entry(&clean_path(&p)))
            .collect()
    }

    fn forget_folder(&mut self, path: &Path) {
        self.forgotten.insert(path.display().to_string());
    }

    fn media_cmd(&mut self, floor: FloorId, cmd: crate::media::MediaCmd) {
        let out = self.media.command(floor, cmd);
        self.send_media(floor, out);
    }

    fn media_available(&self) -> bool {
        // The engine is built with recording only when this crate's `media` feature forwards it.
        cfg!(feature = "media")
    }

    fn provider_checks(&self) -> Vec<ProviderCheck> {
        am_engine::provider_login::tool_checks()
            .into_iter()
            .map(|t| ProviderCheck {
                name: t.name,
                ok: t.ok,
                detail: t.detail,
            })
            .collect()
    }

    fn mode_label(&self) -> Option<&'static str> {
        None
    }
}
