//! The engine thread and the handles the UI holds.
//!
//! [`Engine`] runs every open floor (one per tab) on one thread: commands carry the floor id,
//! events come back as [`FloorEvent`]s. It also keeps the tab state (`app.json`). [`EngineHandle`]
//! is the milestone 1 single-floor handle, kept as a thin wrapper.

use crate::api::*;
use crate::floor::{EventSink, Floor, Terminals};
use crate::index::MessageIndex;
use crate::provider_registry::ProviderSetting;
use am_core::appstate::{same_folder, AppState};
use am_core::FloorLayout;
use am_term::PtySession;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

enum Cmd {
    Open {
        id: FloorId,
        path: PathBuf,
        start: bool,
        record_tab: bool,
        terminals: Terminals,
        index: MessageIndex,
        reply: Sender<Result<(), OpenError>>,
    },
    Close {
        floor: FloorId,
        reply: Sender<()>,
    },
    /// Start this floor's sessions now (it was opened in the background).
    Activate(FloorId),
    /// Start this floor's sessions now (e.g. moved to its own window, M24b) without changing
    /// the saved active tab in `app.json`.
    StartFloor(FloorId),
    Floor(FloorId, Box<EngineCommand>),
    SetSkipPermissions(am_core::skipperm::SkipPermissions),
    SetIgnoreLimit(am_core::ignorelimit::IgnoreLimit),
    SetProviders(BTreeMap<String, ProviderSetting>),
    /// F15.6 setting: pre-trust agent folders (Claude Code).
    SetTrust(bool),
    /// M16 setting: keep delivering subsequent queued items past Failed items.
    SetQueueContinueOnFailure(bool),
    /// M23c setting: keep background tabs asleep at app start.
    SetSleepBackgroundTabs(bool),
    Shutdown,
}

/// What the UI side keeps about an open floor.
#[derive(Clone)]
struct FloorShared {
    id: FloorId,
    path: PathBuf,
    layout: FloorLayout,
    terminals: Terminals,
    index: MessageIndex,
}

/// One tab as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub floor: FloorId,
    pub path: PathBuf,
    /// Last folder name, for the tab title.
    pub name: String,
}

/// Result of opening one remembered tab at app start.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoredTab {
    pub path: String,
    pub floor: Result<FloorId, OpenError>,
}

struct TabStore {
    state: AppState,
    /// `None`: tab state is kept in memory only (tests, single-floor use).
    path: Option<PathBuf>,
    /// The `extra` keys as last read or written by the engine. Only keys that differ from this are
    /// written back, so a key the UI saved to the file (e.g. `overlay`, M11-F05) is never
    /// overwritten by the stale copy loaded at start.
    written_extra: serde_json::Map<String, serde_json::Value>,
}

impl TabStore {
    fn new(state: AppState, path: Option<PathBuf>) -> Self {
        let written_extra = state.extra.clone();
        Self {
            state,
            path,
            written_extra,
        }
    }

    /// Write the keys the engine owns (tabs, active, closed and recent folders, max tabs, the
    /// listener port and the `extra` keys it sets) onto what is on disk. `secretNames`,
    /// `automationApproval` and `lateGraceSecs` are written by the floor straight to the file
    /// (M8-1), so they are read back from disk and never overwritten from the stale copy here.
    fn save(&mut self) {
        let Some(p) = &self.path else { return };
        // S8: the UI thread also reads and writes this file (the suggestions window's place).
        let _app_json = am_core::appstate::lock_app_json();
        let mut disk = AppState::load(p).unwrap_or_default();
        disk.tabs = self.state.tabs.clone();
        disk.active = self.state.active.clone();
        disk.recently_closed = self.state.recently_closed.clone();
        disk.recent_folders = self.state.recent_folders.clone();
        disk.max_tabs = self.state.max_tabs;
        disk.webhook_port = self.state.webhook_port;
        disk.queue_continue_on_failure = self.state.queue_continue_on_failure;
        disk.sleep_background_tabs_on_start = self.state.sleep_background_tabs_on_start;
        for (k, v) in &self.state.extra {
            if self.written_extra.get(k) != Some(v) {
                disk.extra.insert(k.clone(), v.clone());
            }
        }
        self.written_extra = self.state.extra.clone();
        crate::applog::warn_err("floor.file_write", "save app.json", disk.save(p));
        self.state.automation_approval = disk.automation_approval;
        self.state.secret_names = disk.secret_names;
        self.state.late_grace_secs = disk.late_grace_secs;
        self.state.workflow_flag_dismissed = disk.workflow_flag_dismissed;
        self.state.moved_windows = disk.moved_windows;
    }
}

/// Control and read access to all open floors. Send commands from any thread.
/// A tick that takes longer than this is written to the app log (M2-R7).
const SLOW_TICK_MS: u128 = 100;

pub struct Engine {
    bots: crate::bots::BotHub,
    tx: Sender<Cmd>,
    floors: Mutex<Vec<FloorShared>>,
    /// Folder keys that are being opened (reserved before the floor exists).
    opening: Mutex<Vec<String>>,
    next_id: AtomicU64,
    tabs: Mutex<TabStore>,
    settings: Mutex<BTreeMap<String, ProviderSetting>>,
    skip: Mutex<am_core::skipperm::SkipPermissions>,
    ignore_limit: Mutex<am_core::ignorelimit::IgnoreLimit>,
    trust_folders: std::sync::atomic::AtomicBool,
    queue_continue_on_failure: std::sync::atomic::AtomicBool,
    sleep_background_tabs_on_start: std::sync::atomic::AtomicBool,
    listener: Arc<Mutex<crate::webhook_server::ListenerState>>,
    join: Mutex<Option<JoinHandle<()>>>,
}

/// Pairs the engine itself knows at start: every model of each built-in provider's list (the
/// user's own list when there is one) and its `defaultModel` setting, and `custom` with the
/// empty model (F21.2b, F21.4b). A model that appears in a list later starts as skip too.
fn builtin_skip_models_with(
    settings: &BTreeMap<String, ProviderSetting>,
    cache: Option<&crate::opencode_models::OpenCodeModelCache>,
) -> Vec<(&'static str, Vec<String>)> {
    let now = std::time::Instant::now();
    crate::provider_registry::PROVIDER_NAMES
        .iter()
        .map(|n| {
            let mut v = vec![];
            if *n == "custom" {
                v.push(String::new());
            } else {
                let s = settings.get(*n);
                let custom = s.map(|s| s.models.as_slice()).unwrap_or(&[]);
                let cmd = s.map(|s| s.command.as_str()).unwrap_or("");
                let models = match cache {
                    Some(c) => c.effective_models(n, cmd, custom, now),
                    None => crate::opencode_models::effective_models(n, cmd, custom),
                };
                v.extend(models);
            }
            if let Some(m) = settings.get(*n).map(|s| s.default_model.trim()) {
                if !m.is_empty() && !v.iter().any(|x| x == m) {
                    v.push(m.to_owned());
                }
            }
            (*n, v)
        })
        .collect()
}

fn builtin_skip_models(
    settings: &BTreeMap<String, ProviderSetting>,
) -> Vec<(&'static str, Vec<String>)> {
    builtin_skip_models_with(settings, None)
}

fn folder_key(p: &Path) -> String {
    std::fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn folder_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

impl Engine {
    /// Start the engine thread. No floor is open yet; tab state is kept in memory only.
    pub fn start(cfg: EngineConfig) -> (Self, UnboundedReceiver<FloorEvent>) {
        let (tx, rx) = unbounded_channel::<FloorEvent>();
        let sink: EventSink = Arc::new(move |e| {
            // harmless: the receiver is gone, so nobody is waiting for it
            let _ = tx.send(e);
        });
        (Self::start_with(cfg, AppState::default(), None, sink), rx)
    }

    /// Start the engine thread with tab state persisted in `app_json` (normally
    /// [`am_core::appstate::default_path`]). Call [`Engine::restore_tabs`] to reopen the tabs.
    pub fn start_with_state(
        cfg: EngineConfig,
        app_json: PathBuf,
    ) -> Result<(Self, UnboundedReceiver<FloorEvent>), String> {
        // A machine file that does not parse is kept as `.corrupt-<time>`; the app starts from a
        // default instead of refusing to start (H3f).
        for f in [
            Some(app_json.clone()),
            cfg.limits_path.clone(),
            app_json.parent().map(|p| p.join("limits.json")),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(to) = crate::recovery::quarantine_corrupt_file(&f) {
                tracing::warn!(
                    code = "floor.file_corrupt",
                    "{} did not parse; kept as {}",
                    f.display(),
                    to.display()
                );
            }
        }
        let mut state = AppState::load(&app_json).map_err(|e| e.to_string())?;
        state.normalize();
        // What the file holds now: the baseline of `TabStore::save` (seeded defaults below are new).
        let disk_extra = state.extra.clone();
        let mut cfg = cfg;
        cfg.queue_continue_on_failure = state.queue_continue_on_failure;
        cfg.sleep_background_tabs_on_start = state.sleep_background_tabs_on_start;
        if cfg.app_json.is_none() {
            cfg.app_json = Some(app_json.clone());
        }
        if let Some(b) = state.extra.get("trustFolders").and_then(|v| v.as_bool()) {
            cfg.trust_folders = b;
        }
        if cfg.provider_settings.is_empty() {
            if let Some(v) = state.extra.get("providers") {
                if let Ok(m) = serde_json::from_value(v.clone()) {
                    cfg.provider_settings = m;
                }
            }
        }
        // F21: load, seed (a pair without a value is skip) and keep the file in step.
        let (mut skip, skip_warnings, skip_readable) =
            am_core::skipperm::SkipPermissions::from_extra_checked(&state.extra);
        for w in &skip_warnings {
            tracing::warn!(code = "settings.skip", "{w}");
        }
        // an unreadable key is left in the file as it is (the user may repair it by hand)
        let seeded = skip_readable && skip.seed(&builtin_skip_models(&cfg.provider_settings));
        if skip_readable && (seeded || state.extra.contains_key(am_core::skipperm::KEY)) {
            state
                .extra
                .insert(am_core::skipperm::KEY.into(), skip.to_value());
        }
        cfg.skip_permissions = skip;
        cfg.ignore_limit = am_core::ignorelimit::IgnoreLimit::from_extra(&state.extra);
        if cfg.limits_path.is_none() {
            cfg.limits_path = Some(
                app_json
                    .parent()
                    .map(|p| p.join("limits.json"))
                    .unwrap_or_else(am_core::limits::default_path),
            );
        }
        cfg.poll_limits = true;
        let (tx, rx) = unbounded_channel::<FloorEvent>();
        let sink: EventSink = Arc::new(move |e| {
            // harmless: the receiver is gone, so nobody is waiting for it
            let _ = tx.send(e);
        });
        let engine = Self::start_with(cfg, state, Some(app_json), sink);
        // Seeded defaults differ from the file, so they are written; nothing else is.
        engine.tabs.lock().unwrap().written_extra = disk_extra;
        if seeded {
            engine.tabs.lock().unwrap().save();
        }
        Ok((engine, rx))
    }

    fn start_with(
        cfg: EngineConfig,
        state: AppState,
        path: Option<PathBuf>,
        ev_tx: EventSink,
    ) -> Self {
        let (tx, rx) = channel::<Cmd>();
        let tick = cfg.tick;
        let settings = cfg.provider_settings.clone();
        let skip_start = cfg.skip_permissions.clone();
        let ignore_start = cfg.ignore_limit.clone();
        let trust_start = cfg.trust_folders;
        let queue_continue_start = cfg.queue_continue_on_failure;
        let sleep_bg_start = cfg.sleep_background_tabs_on_start;
        let test_panic = cfg.test_panic;
        let mut cfg = cfg;
        // One recording and speech service for the whole app (milestone 10).
        #[cfg(feature = "media")]
        if cfg.media.is_none() {
            cfg.media = Some(crate::media::MediaHandle::new(
                crate::media::MediaConfig::default(),
            ));
        }
        let listener: Arc<Mutex<crate::webhook_server::ListenerState>> = Arc::default();
        let hub_state = listener.clone();
        let bots =
            crate::bots::BotHub::new(path.as_deref(), cfg.secrets.as_ref().map(|s| s.store()));
        let bot_bridge = bots.bridge.clone();
        let join = std::thread::Builder::new()
            .name("am-engine".into())
            .spawn(move || {
                let ev_panic = ev_tx.clone();
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                // Plan 3.10 "Draft files": pasted images older than a day go at start (M6-1).
                crate::composer::purge_old_drafts(crate::composer::DRAFT_MAX_AGE);
                let mut floors: Vec<(FloorId, Floor)> = vec![];
                let mut hub = crate::webhook_server::WebhookHub::new(hub_state);
                let mut background: VecDeque<FloorId> = VecDeque::new();
                'run: loop {
                    if test_panic && !floors.is_empty() {
                        panic!("test panic on the engine thread
second line");
                    }
                    let mut batch: Vec<Cmd> = vec![];
                    match rx.recv_timeout(tick) {
                        Ok(c) => {
                            batch.push(c);
                            while let Ok(more) = rx.try_recv() {
                                batch.push(more);
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break 'run,
                    }
                    for c in batch {
                        match c {
                            Cmd::Shutdown => break 'run,
                            Cmd::SetProviders(m) => {
                                cfg.provider_settings = m.clone();
                                for (_, f) in floors.iter_mut() {
                                    f.log(
                                        am_core::eventlog::EventKind::Settings,
                                        None,
                                        serde_json::json!({ "key": "providers", "providers": m.keys().collect::<Vec<_>>() }),
                                    );
                                    f.set_provider_settings(m.clone());
                                }
                            }
                            Cmd::SetSkipPermissions(m) => {
                                cfg.skip_permissions = m.clone();
                                for (_, f) in floors.iter_mut() {
                                    f.log(
                                        am_core::eventlog::EventKind::Settings,
                                        None,
                                        serde_json::json!({ "key": "skipPermissions" }),
                                    );
                                    f.set_skip_permissions(m.clone());
                                }
                            }
                            Cmd::SetIgnoreLimit(m) => {
                                cfg.ignore_limit = m.clone();
                                for (_, f) in floors.iter_mut() {
                                    f.log(
                                        am_core::eventlog::EventKind::Settings,
                                        None,
                                        serde_json::json!({ "key": "ignoreLimit" }),
                                    );
                                    f.cfg.ignore_limit = m.clone();
                                    // a held or refused agent is released now, not at the next reading
                                    f.enforce_limits();
                                }
                            }
                            Cmd::SetTrust(b) => {
                                cfg.trust_folders = b;
                                for (_, f) in floors.iter_mut() {
                                    f.log(
                                        am_core::eventlog::EventKind::Settings,
                                        None,
                                        serde_json::json!({ "key": "trustFolders", "value": b }),
                                    );
                                    f.cfg.trust_folders = b;
                                }
                            }
                            Cmd::SetQueueContinueOnFailure(on) => {
                                cfg.queue_continue_on_failure = on;
                                for (_, f) in floors.iter_mut() {
                                    f.log(
                                        am_core::eventlog::EventKind::Settings,
                                        None,
                                        serde_json::json!({ "key": "queueContinueOnFailure", "value": on }),
                                    );
                                    f.cfg.queue_continue_on_failure = on;
                                    if on {
                                        let ids: Vec<String> = f.rts.keys().cloned().collect();
                                        for id in ids {
                                            f.pause_remove(
                                                &id,
                                                am_core::queue::PauseKind::DeliveryFailed,
                                            );
                                        }
                                        f.flush_queues();
                                        f.emit_view(false);
                                        f.emit_guard(false);
                                        f.flush_fleet(false);
                                    }
                                }
                            }
                            Cmd::SetSleepBackgroundTabs(on) => {
                                cfg.sleep_background_tabs_on_start = on;
                                for (_, f) in floors.iter_mut() {
                                    f.cfg.sleep_background_tabs_on_start = on;
                                    f.log(
                                        am_core::eventlog::EventKind::Settings,
                                        None,
                                        serde_json::json!({ "key": "sleepBackgroundTabsOnStart", "value": on }),
                                    );
                                    f.emit(EngineEvent::Sleep(SleepEvent::BackgroundTabsSetting {
                                        enabled: on,
                                    }));
                                    f.emit_view(true);
                                }
                            }
                            Cmd::Open {
                                id,
                                path,
                                start,
                                record_tab,
                                terminals,
                                index,
                                reply,
                            } => {
                                let r = Floor::open(
                                    id.clone(),
                                    path,
                                    cfg.clone(),
                                    ev_tx.clone(),
                                    terminals,
                                    index,
                                    start,
                                );
                                match r {
                                    Ok(mut f) => {
                                        if record_tab { f.bot_identity = crate::bots::engine::identity(f.layout.project()); }
                                        if !start && !cfg.sleep_background_tabs_on_start {
                                            background.push_back(id.clone());
                                        }
                                        floors.push((id, f));
                                        // harmless: the receiver is gone, so nobody is waiting for it
                                        let _ = reply.send(Ok(()));
                                    }
                                    Err(e) => {
                                        // harmless: the receiver is gone, so nobody is waiting for it
                                        let _ = reply.send(Err(e));
                                    }
                                }
                            }
                            Cmd::Close { floor, reply } => {
                                background.retain(|b| b != &floor);
                                if let Some(pos) = floors.iter().position(|(i, _)| i == &floor) {
                                    let (_, mut f) = floors.remove(pos);
                                    f.close();
                                    drop(f); // releases the floor lock
                                }
                                // harmless: the receiver is gone, so nobody is waiting for it
                                let _ = reply.send(());
                            }
                            Cmd::Activate(floor) | Cmd::StartFloor(floor) => {
                                background.retain(|b| b != &floor);
                                if let Some((_, f)) = floors.iter_mut().find(|(i, _)| i == &floor) {
                                    f.start_all();
                                }
                            }
                            Cmd::Floor(floor, cmd) => {
                                if let Some((_, f)) = floors.iter_mut().find(|(i, _)| i == &floor) {
                                    f.handle(*cmd);
                                }
                            }
                        }
                    }
                    for (_, f) in floors.iter_mut() {
                        let t0 = std::time::Instant::now();
                        f.tick();
                        let ms = t0.elapsed().as_millis();
                        if ms > SLOW_TICK_MS {
                            tracing::warn!(code = "engine.slow_tick", floor = f.floor_id(), ms = ms as u64, "slow engine tick");
                        }
                    }
                    bot_bridge.pump(&mut floors);
                    hub.pump(&mut floors);
                    #[cfg(feature = "media")]
                    if let Some(m) = &cfg.media {
                        m.pump(&mut floors, &ev_tx);
                    }
                    // Floors in background tabs start one after another, behind the active one.
                    if let Some(next) = background.pop_front() {
                        if let Some((_, f)) = floors.iter_mut().find(|(i, _)| i == &next) {
                            f.start_all();
                        }
                    }
                }
                #[cfg(feature = "media")]
                if let Some(m) = &cfg.media {
                    m.lock().shutdown();
                }
                for (_, mut f) in floors {
                    f.log(
                        am_core::eventlog::EventKind::AppStop,
                        None,
                        serde_json::json!({ "floor": f.floor_id() }),
                    );
                    f.close();
                }
                ev_tx(FloorEvent {
                    floor: String::new(),
                    event: EngineEvent::Closed,
                });
                }));
                // A panic here would leave a window that looks alive and does nothing: tell the
                // UI so it can show the engine-stopped banner (H2f).
                if let Err(p) = outcome {
                    let msg = p
                        .downcast_ref::<&str>()
                        .map(|s| (*s).to_owned())
                        .or_else(|| p.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "the engine thread panicked".into());
                    let first = msg.lines().next().unwrap_or("").to_owned();
                    tracing::error!(code = "engine.panic", "engine thread panicked: {first}");
                    ev_panic(FloorEvent {
                        floor: String::new(),
                        event: EngineEvent::EngineStopped(first),
                    });
                }
            })
            .expect("cannot start the engine thread");
        Self {
            bots,
            tx,
            floors: Mutex::new(vec![]),
            opening: Mutex::new(vec![]),
            next_id: AtomicU64::new(1),
            tabs: Mutex::new(TabStore::new(state, path)),
            trust_folders: std::sync::atomic::AtomicBool::new(trust_start),
            queue_continue_on_failure: std::sync::atomic::AtomicBool::new(queue_continue_start),
            sleep_background_tabs_on_start: std::sync::atomic::AtomicBool::new(sleep_bg_start),
            listener,
            settings: Mutex::new(settings),
            skip: Mutex::new(skip_start),
            ignore_limit: Mutex::new(ignore_start),
            join: Mutex::new(Some(join)),
        }
    }

    /// Called by the desktop after tab restoration, including an empty restore.
    pub fn start_bots(&self) {
        self.bots.start();
    }

    pub fn bot_command(&self, command: crate::BotCommand) -> Result<(), crate::Busy> {
        self.bots.command(command)
    }

    pub fn bot_events(&self) -> Vec<crate::BotEvent> {
        self.bots.events()
    }

    /// State of the webhook listener (Connections screen): off, listening, or why it could not
    /// bind its port.
    pub fn webhook_listener(&self) -> crate::webhook_server::ListenerState {
        self.listener.lock().unwrap().clone()
    }

    // ---- floors ---------------------------------------------------------------------------

    fn open_inner(&self, path: &Path, start: bool, record_tab: bool) -> Result<FloorId, OpenError> {
        let key = folder_key(path);
        // The folder is reserved while it opens, so two opens of one folder, or two opens at the
        // tab cap, cannot both pass the check (M2-R5).
        {
            let floors = self.floors.lock().unwrap();
            let mut opening = self.opening.lock().unwrap();
            if let Some(f) = floors
                .iter()
                .find(|f| same_folder(&folder_key(&f.path), &key))
            {
                return Err(OpenError::AlreadyOpen(f.id.clone()));
            }
            if opening.iter().any(|k| same_folder(k, &key)) {
                return Err(OpenError::Failed("this folder is being opened".into()));
            }
            let max = self.tabs.lock().unwrap().state.max_tabs;
            if floors.len() + opening.len() >= max {
                return Err(OpenError::TooManyTabs(max));
            }
            opening.push(key.clone());
        }
        let r = self.open_reserved(path, &key, start, record_tab);
        self.opening.lock().unwrap().retain(|k| k != &key);
        r
    }

    fn open_reserved(
        &self,
        path: &Path,
        key: &str,
        start: bool,
        record_tab: bool,
    ) -> Result<FloorId, OpenError> {
        let id: FloorId = format!("floor-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let terminals: Terminals = Arc::new(Mutex::new(HashMap::new()));
        let index: MessageIndex = Arc::new(Mutex::new(HashMap::new()));
        let (reply, got) = channel();
        self.tx
            .send(Cmd::Open {
                id: id.clone(),
                path: path.to_path_buf(),
                start,
                record_tab,
                terminals: terminals.clone(),
                index: index.clone(),
                reply,
            })
            .map_err(|_| OpenError::Failed("the engine has stopped".into()))?;
        got.recv()
            .map_err(|_| OpenError::Failed("the engine has stopped".into()))??;
        self.floors.lock().unwrap().push(FloorShared {
            id: id.clone(),
            path: path.to_path_buf(),
            layout: FloorLayout::new(path),
            terminals,
            index,
        });
        if record_tab {
            let mut t = self.tabs.lock().unwrap();
            // harmless: a tab that is not known is not an error
            let _ = t.state.open_tab(key);
            t.save();
        }
        Ok(id)
    }

    /// Open a folder as a new tab and bring it to the front. Blocks until the floor is open
    /// (call it off the UI thread). A folder that is already open gives
    /// `OpenError::AlreadyOpen(id)`: show that tab instead.
    pub fn open_folder(&self, path: impl AsRef<Path>) -> Result<FloorId, OpenError> {
        match self.open_inner(path.as_ref(), true, true) {
            Ok(id) => Ok(id),
            Err(OpenError::AlreadyOpen(id)) => {
                self.activate(&id);
                Err(OpenError::AlreadyOpen(id))
            }
            Err(e) => Err(e),
        }
    }

    /// Open a floor without recording a tab (single-floor use, tests).
    pub fn open_untracked(&self, path: impl AsRef<Path>) -> Result<FloorId, OpenError> {
        self.open_inner(path.as_ref(), true, false)
    }

    /// Close a tab: its agents stop (sessions stay resumable), the floor lock is released and the
    /// folder moves to the recently closed list. Blocks until the floor is closed.
    pub fn close_floor(&self, floor: &str) -> Result<(), String> {
        let shared = {
            let mut floors = self.floors.lock().unwrap();
            let pos = floors
                .iter()
                .position(|f| f.id == floor)
                .ok_or_else(|| format!("unknown floor {floor}"))?;
            floors.remove(pos)
        };
        let (reply, got) = channel();
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::Close {
            floor: floor.to_owned(),
            reply,
        });
        // harmless: an Err means the engine thread ended, so the floor is closed anyway
        let _ = got.recv();
        let mut t = self.tabs.lock().unwrap();
        // harmless: a tab that is not known is not an error
        let _ = t.state.close_tab(&folder_key(&shared.path));
        t.save();
        Ok(())
    }

    /// Reopen the most recently closed tab.
    pub fn reopen_closed(&self) -> Result<FloorId, OpenError> {
        let path = {
            let mut t = self.tabs.lock().unwrap();
            let p = t.state.take_reopen();
            t.save();
            p
        };
        match path {
            Some(p) => self.open_folder(PathBuf::from(p)),
            None => Err(OpenError::Failed("no closed tab to reopen".into())),
        }
    }

    /// Open every remembered tab, in order. Floors start in the background except the active
    /// tab's, which starts first. A tab that cannot be opened (folder gone, locked) is dropped
    /// from the tab list and reported.
    pub fn restore_tabs(&self) -> Vec<RestoredTab> {
        let (paths, active) = {
            let t = self.tabs.lock().unwrap();
            (t.state.tabs.clone(), t.state.active.clone())
        };
        {
            // The tab list is rebuilt from what opens.
            let mut t = self.tabs.lock().unwrap();
            t.state.tabs.clear();
        }
        let mut out = vec![];
        let mut active_floor: Option<FloorId> = None;
        for p in paths {
            let r = self.open_inner(Path::new(&p), false, true);
            if let Ok(id) = &r {
                if active.as_deref().is_some_and(|a| same_folder(a, &p)) {
                    active_floor = Some(id.clone());
                }
            }
            out.push(RestoredTab { path: p, floor: r });
        }
        let mut t = self.tabs.lock().unwrap();
        // `open_tab` made each new tab active; put the remembered one back in front.
        t.state.active = active
            .filter(|a| t.state.tabs.iter().any(|x| same_folder(x, a)))
            .or_else(|| t.state.tabs.first().cloned());
        t.state.normalize();
        t.save();
        drop(t);
        if let Some(id) = active_floor.or_else(|| self.floors().first().map(|f| f.floor.clone())) {
            // harmless: the receiver is gone, so nobody is waiting for it
            let _ = self.tx.send(Cmd::Activate(id));
        }
        out
    }

    /// Bring a tab to the front. Its sessions start now when it was opened in the background.
    pub fn activate(&self, floor: &str) {
        let path = self
            .floors
            .lock()
            .unwrap()
            .iter()
            .find(|f| f.id == floor)
            .map(|f| f.path.clone());
        if let Some(p) = path {
            let mut t = self.tabs.lock().unwrap();
            // harmless: a tab that is not known is not an error
            let _ = t.state.set_active(&folder_key(&p));
            t.save();
        }
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::Activate(floor.to_owned()));
    }

    /// Start a background-restored floor's sessions immediately without changing the saved
    /// front tab in `app.json` (M24b: moving an unstarted background tab to its own window).
    pub fn start_floor(&self, floor: &str) {
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::StartFloor(floor.to_owned()));
    }

    /// Drag a tab: move the tab at index `from` to index `to`.
    pub fn move_floor(&self, from: usize, to: usize) -> Result<(), String> {
        let mut floors = self.floors.lock().unwrap();
        if from >= floors.len() || to >= floors.len() {
            return Err("tab position out of range".into());
        }
        let f = floors.remove(from);
        floors.insert(to, f);
        let mut t = self.tabs.lock().unwrap();
        // harmless: a tab that is not known is not an error
        let _ = t.state.move_tab(from, to);
        t.save();
        Ok(())
    }

    /// Open tabs, left to right.
    pub fn floors(&self) -> Vec<TabInfo> {
        self.floors
            .lock()
            .unwrap()
            .iter()
            .map(|f| TabInfo {
                floor: f.id.clone(),
                path: f.path.clone(),
                name: folder_name(&f.path),
            })
            .collect()
    }

    /// The tab in front, when tab state is kept.
    pub fn active_floor(&self) -> Option<FloorId> {
        let a = self.tabs.lock().unwrap().state.active.clone()?;
        self.floors
            .lock()
            .unwrap()
            .iter()
            .find(|f| same_folder(&folder_key(&f.path), &a))
            .map(|f| f.id.clone())
    }

    /// Recently closed folders, newest first.
    pub fn recently_closed(&self) -> Vec<String> {
        self.tabs.lock().unwrap().state.recently_closed.clone()
    }

    /// Recent folders, newest first.
    pub fn recent_folders(&self) -> Vec<String> {
        self.tabs.lock().unwrap().state.recent_folders.clone()
    }

    /// The provider settings in force (from `app.json` key `providers`, or the start config).
    pub fn provider_settings(&self) -> BTreeMap<String, ProviderSetting> {
        self.settings.lock().unwrap().clone()
    }

    /// Replace the provider settings: open floors use them from now on and they are saved to
    /// the `providers` key of `app.json` (the one place the engine reads them at start).
    pub fn set_provider_settings(&self, settings: BTreeMap<String, ProviderSetting>) {
        *self.settings.lock().unwrap() = settings.clone();
        {
            let mut t = self.tabs.lock().unwrap();
            if let Ok(v) = serde_json::to_value(&settings) {
                t.state.extra.insert("providers".into(), v);
            }
            t.save();
        }
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::SetProviders(settings));
    }

    /// The skip-permissions setting per provider and model (F21).
    pub fn skip_permissions(&self) -> am_core::skipperm::SkipPermissions {
        self.skip.lock().unwrap().clone()
    }

    /// Set one provider/model pair (F21.1b): saved to `app.json` at once and sent to every open
    /// floor; a running agent keeps its value until its next start or resume.
    pub fn set_skip_permission(&self, provider: &str, model: &str, skip: bool) {
        self.update_skip(|s| {
            s.set(provider, model, skip);
            true
        });
    }

    /// Set many models of one provider at once ("All on" / "All off").
    pub fn set_skip_permissions_for(&self, provider: &str, models: &[String], skip: bool) {
        self.update_skip(|s| {
            for m in models {
                s.set(provider, m, skip);
            }
            true
        });
    }

    /// Add the models the UI knows (for example the picker lists) as skip when they have no
    /// value yet (F21.4b). Existing values never change.
    pub fn seed_skip_models(&self, known: &[(&str, Vec<String>)]) {
        self.update_skip(|s| s.seed(known));
    }

    fn update_skip(&self, f: impl FnOnce(&mut am_core::skipperm::SkipPermissions) -> bool) {
        let snapshot = {
            let mut g = self.skip.lock().unwrap();
            if !f(&mut g) {
                return;
            }
            g.clone()
        };
        {
            let mut t = self.tabs.lock().unwrap();
            t.state
                .extra
                .insert(am_core::skipperm::KEY.into(), snapshot.to_value());
            t.save();
        }
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::SetSkipPermissions(snapshot));
    }

    /// The "Ignore limit" setting per provider and model (board L1).
    pub fn ignore_limit(&self) -> am_core::ignorelimit::IgnoreLimit {
        self.ignore_limit.lock().unwrap().clone()
    }

    /// Set one provider/model pair: saved to `app.json` at once and sent to every open floor.
    pub fn set_ignore_limit(&self, provider: &str, model: &str, ignore: bool) {
        let snapshot = {
            let mut g = self.ignore_limit.lock().unwrap();
            g.set(provider, model, ignore);
            g.clone()
        };
        {
            let mut t = self.tabs.lock().unwrap();
            t.state
                .extra
                .insert(am_core::ignorelimit::KEY.into(), snapshot.to_value());
            t.save();
        }
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::SetIgnoreLimit(snapshot));
    }

    /// Whether agent folders are pre-trusted in Claude Code's config (F15.6; default on).
    pub fn trust_folders(&self) -> bool {
        self.trust_folders
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Change the pre-trust setting: open floors use it from the next agent start, and it is
    /// saved to the `trustFolders` key of `app.json`.
    pub fn set_trust_folders(&self, on: bool) {
        self.trust_folders
            .store(on, std::sync::atomic::Ordering::Relaxed);
        {
            let mut t = self.tabs.lock().unwrap();
            t.state.extra.insert("trustFolders".into(), on.into());
            t.save();
        }
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::SetTrust(on));
    }

    /// M16: whether failed queue items stay marked Failed without pausing or blocking subsequent
    /// queued items.
    pub fn queue_continue_on_failure(&self) -> bool {
        self.queue_continue_on_failure
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Change the app-wide `queueContinueOnFailure` setting, save to `app.json`, and apply to
    /// all open floors (clearing `DeliveryFailed` pauses when turned on).
    pub fn set_queue_continue_on_failure(&self, on: bool) {
        self.queue_continue_on_failure
            .store(on, std::sync::atomic::Ordering::Relaxed);
        {
            let mut t = self.tabs.lock().unwrap();
            t.state.queue_continue_on_failure = on;
            t.save();
        }
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::SetQueueContinueOnFailure(on));
    }

    /// M23c (Decision 4): whether background tabs stay asleep at app start.
    pub fn sleep_background_tabs_on_start(&self) -> bool {
        self.sleep_background_tabs_on_start
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Change `sleepBackgroundTabsOnStart` in `app.json` and update all open floors.
    pub fn set_sleep_background_tabs(&self, on: bool) {
        self.sleep_background_tabs_on_start
            .store(on, std::sync::atomic::Ordering::Relaxed);
        {
            let mut t = self.tabs.lock().unwrap();
            t.state.sleep_background_tabs_on_start = on;
            t.save();
        }
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::SetSleepBackgroundTabs(on));
    }

    /// Port of the webhook listener (machine wide; 127.0.0.1 only).
    pub fn webhook_port(&self) -> u16 {
        self.tabs.lock().unwrap().state.webhook_port
    }

    /// Save a new listener port to `app.json`; the listener restarts on it within a few seconds.
    pub fn set_webhook_port(&self, port: u16) {
        let mut t = self.tabs.lock().unwrap();
        t.state.webhook_port = port;
        t.save();
    }

    /// The whole persisted state (other owners' keys included).
    pub fn app_state(&self) -> AppState {
        self.tabs.lock().unwrap().state.clone()
    }

    // ---- commands and reads -----------------------------------------------------------------

    pub fn send(&self, floor: &str, cmd: EngineCommand) {
        if let EngineCommand::SetSleepBackgroundTabs(on) = cmd {
            self.set_sleep_background_tabs(on);
            return;
        }
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::Floor(floor.to_owned(), Box::new(cmd)));
    }

    fn shared(&self, floor: &str) -> Option<FloorShared> {
        self.floors
            .lock()
            .unwrap()
            .iter()
            .find(|f| f.id == floor)
            .cloned()
    }

    pub fn layout(&self, floor: &str) -> Option<FloorLayout> {
        self.shared(floor).map(|f| f.layout)
    }

    /// The live terminal of an agent (snapshot, write, resize, scroll go straight to it).
    pub fn terminal(&self, floor: &str, agent: &str) -> Option<Arc<PtySession>> {
        let f = self.shared(floor)?;
        let t = f.terminals.lock().unwrap().get(agent).cloned();
        t
    }

    /// Everything an agent received and sent, oldest first, from the engine's index (no disk).
    pub fn messages(&self, floor: &str, agent: &str) -> Vec<MessageRecord> {
        self.shared(floor)
            .and_then(|f| f.index.lock().unwrap().get(agent).cloned())
            .unwrap_or_default()
    }

    /// Stop the engine thread and end all agent processes.
    pub fn shutdown(&self) {
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(j) = self.join.lock().unwrap().take() {
            // harmless: the thread already ended
            let _ = j.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---- single-floor handle (milestone 1 API) -------------------------------------------------

/// Control and read access to one running floor. Kept for single-floor callers and tests; new
/// code uses [`Engine`].
/// One floor without tabs, for tests and examples. Not part of the app's API.
#[doc(hidden)]
pub struct EngineHandle {
    engine: Engine,
    floor: FloorId,
    layout: FloorLayout,
}

impl EngineHandle {
    /// Open a floor on `project` and start its engine thread. Events arrive on the receiver.
    pub fn open(
        project: impl Into<PathBuf>,
        cfg: EngineConfig,
    ) -> Result<(Self, UnboundedReceiver<EngineEvent>), String> {
        let project = project.into();
        let (tx, rx) = unbounded_channel::<EngineEvent>();
        let sink: EventSink = Arc::new(move |fe| {
            // harmless: the receiver is gone, so nobody is waiting for it
            let _ = tx.send(fe.event);
        });
        let engine = Engine::start_with(cfg, AppState::default(), None, sink);
        let floor = engine.open_untracked(&project).map_err(|e| e.to_string())?;
        let layout = FloorLayout::new(&project);
        Ok((
            Self {
                engine,
                floor,
                layout,
            },
            rx,
        ))
    }

    pub fn send(&self, cmd: EngineCommand) {
        self.engine.send(&self.floor, cmd);
    }

    pub fn layout(&self) -> &FloorLayout {
        &self.layout
    }

    pub fn terminal(&self, agent: &str) -> Option<Arc<PtySession>> {
        self.engine.terminal(&self.floor, agent)
    }

    /// Everything an agent received and sent, oldest first (from the engine's index).
    pub fn messages(&self, agent: &str) -> Vec<MessageRecord> {
        self.engine.messages(&self.floor, agent)
    }

    /// Stop the engine thread and end all agent processes.
    pub fn shutdown(self) {
        self.engine.shutdown();
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    fn tmp_app_json(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("am-skip-{tag}-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("app.json")
    }

    fn read_skip(app_json: &Path) -> serde_json::Value {
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(app_json).unwrap()).unwrap();
        v["skipPermissions"].clone()
    }

    /// F21.2a, F21.2b: no `app.json` -> everything resolves to skip, and the first start writes
    /// every built-in provider and the models it knows as `true`.
    #[test]
    fn skip_first_run_writes_every_known_pair_true() {
        let app_json = tmp_app_json("first");
        assert!(!app_json.exists());
        let (e, _rx) = Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        assert!(e.skip_permissions().get("claude", "opus-5.5"));
        assert!(e.skip_permissions().get("anything", "else"));
        e.seed_skip_models(&[
            ("claude", vec!["opus-5.5".into(), "sonnet-5.5".into()]),
            ("antigravity", vec!["gemini-3-pro".into()]),
        ]);
        let v = read_skip(&app_json);
        assert_eq!(v["schema"], 1);
        assert_eq!(v["providers"]["claude"]["opus-5.5"], true);
        assert_eq!(v["providers"]["claude"]["sonnet-5.5"], true);
        assert_eq!(v["providers"]["antigravity"]["gemini-3-pro"], true);
        assert_eq!(v["providers"]["custom"][""], true);
    }

    /// M13-1: one bad value must not reset the saved choices or let the seed overwrite them.
    #[test]
    fn one_bad_skip_value_keeps_the_saved_false() {
        let app_json = tmp_app_json("bad");
        std::fs::write(
            &app_json,
            r#"{"skipPermissions":{"schema":1,"providers":{"claude":{"sonnet-5.5":false,"opus-5.5":"no"}}}}"#,
        )
        .unwrap();
        let (e, _rx) = Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        assert!(!e.skip_permissions().get("claude", "sonnet-5.5"));
        let v = read_skip(&app_json);
        assert_eq!(v["providers"]["claude"]["sonnet-5.5"], false);
    }

    /// F21.1b, F21.2c, F21.4b: a toggle is written at once; `false` survives a restart, a reset
    /// of the provider settings and a second seed; a new model is added as `true`.
    #[test]
    fn skip_false_survives_restart_reset_and_reseed() {
        let app_json = tmp_app_json("keep");
        let (e, _rx) = Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        e.set_skip_permission("claude", "sonnet-5.5", false);
        assert_eq!(
            read_skip(&app_json)["providers"]["claude"]["sonnet-5.5"],
            false
        );
        // "Reset to defaults" on the provider replaces the provider settings only
        e.set_provider_settings(BTreeMap::new());
        assert!(!e.skip_permissions().get("claude", "sonnet-5.5"));
        assert_eq!(
            read_skip(&app_json)["providers"]["claude"]["sonnet-5.5"],
            false
        );
        drop(e);
        let (e2, _rx2) =
            Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        assert!(!e2.skip_permissions().get("claude", "sonnet-5.5"));
        e2.seed_skip_models(&[("claude", vec!["sonnet-5.5".into(), "brand-new".into()])]);
        assert!(!e2.skip_permissions().get("claude", "sonnet-5.5"));
        let v = read_skip(&app_json);
        assert_eq!(v["providers"]["claude"]["sonnet-5.5"], false);
        assert_eq!(v["providers"]["claude"]["brand-new"], true);
        e2.set_skip_permissions_for("claude", &["a".into(), "b".into()], false);
        let v = read_skip(&app_json);
        assert_eq!(
            (
                &v["providers"]["claude"]["a"],
                &v["providers"]["claude"]["b"]
            ),
            (&false.into(), &false.into())
        );
    }

    /// F21.4b: a `defaultModel` setting is written as `true` at the next start.
    #[test]
    fn skip_default_model_setting_is_seeded_at_start() {
        let app_json = tmp_app_json("defmodel");
        let mut m = BTreeMap::new();
        m.insert(
            "gemini".to_owned(),
            ProviderSetting {
                default_model: "gemini-x".into(),
                ..Default::default()
            },
        );
        let c = EngineConfig {
            provider_settings: m,
            ..Default::default()
        };
        let (_e, _rx) = Engine::start_with_state(c, app_json.clone()).unwrap();
        assert_eq!(
            read_skip(&app_json)["providers"]["gemini"]["gemini-x"],
            true
        );
    }

    /// F21.2/F21.4: every model of a provider's list is seeded as skip (true) at the first start;
    /// a saved value is never reset; a model that joins the list later starts as true.
    #[test]
    fn skip_map_lists_every_real_agy_model_and_keeps_a_saved_false() {
        let app_json = tmp_app_json("models");
        std::fs::write(
            &app_json,
            r#"{"skipPermissions":{"schema":1,"providers":{"antigravity":{"gemini-4-argon-low":false}}}}"#,
        )
        .unwrap();
        let (_e, _rx) =
            Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        let skip = read_skip(&app_json);
        let agy = &skip["providers"]["antigravity"];
        for (id, _) in am_core::models::AGY_BUILTIN {
            assert!(agy.get(*id).is_some(), "{id} not seeded");
        }
        assert_eq!(agy["claude-sonnet-5-5-medium"], true);
        assert_eq!(agy["gemini-4-argon-low"], false, "a saved value is kept");
        // No model of the old list that the CLI does not offer.
        assert!(agy.get("sonnet-5.5").is_none() && agy.get("gpt-5.1").is_none());
        assert_eq!(skip["providers"]["claude"]["opus-5.5"], true);
        // A model the user adds to the list later starts as skip.
        let mut m = BTreeMap::new();
        m.insert(
            "antigravity".to_owned(),
            ProviderSetting {
                models: vec!["gemini-5-new".into()],
                ..Default::default()
            },
        );
        let (_e2, _rx2) = Engine::start_with_state(
            EngineConfig {
                provider_settings: m,
                ..Default::default()
            },
            app_json.clone(),
        )
        .unwrap();
        assert_eq!(
            read_skip(&app_json)["providers"]["antigravity"]["gemini-5-new"],
            true
        );
    }

    /// B1 (F15.2): settings saved through the engine land in `app.json` key `providers`, apply
    /// to the registry at once and are read again after a restart.
    #[test]
    fn provider_settings_saved_through_the_engine_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("am-set-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app_json = dir.join("app.json");
        let (e, _rx) = Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        assert!(e.provider_settings().is_empty());
        let mut m = BTreeMap::new();
        m.insert(
            "antigravity".to_owned(),
            ProviderSetting {
                default_model: "gemini-x".into(),
                skip_flag: "--yolo".into(),
                extra_args: "--effort high".into(),
                ..Default::default()
            },
        );
        e.set_provider_settings(m.clone());
        let on_disk: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&app_json).unwrap()).unwrap();
        assert_eq!(
            on_disk["providers"]["antigravity"]["defaultModel"],
            "gemini-x"
        );
        assert_eq!(on_disk["providers"]["antigravity"]["skipFlag"], "--yolo");
        drop(e);
        let (e2, _rx2) = Engine::start_with_state(EngineConfig::default(), app_json).unwrap();
        assert_eq!(e2.provider_settings(), m);
        let infos = crate::provider_registry::ProviderRegistry::new(e2.provider_settings()).infos();
        let ag = infos.iter().find(|i| i.name == "antigravity").unwrap();
        assert_eq!(ag.default_model, "gemini-x");
        assert_eq!(ag.skip_flag, "--yolo");
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trust_folders_setting_round_trips_through_app_json() {
        let dir = std::env::temp_dir().join(format!("am-trust-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app_json = dir.join("app.json");
        let (e, _rx) = Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        assert!(e.trust_folders(), "default is on");
        e.set_trust_folders(false);
        assert!(!e.trust_folders());
        let on_disk: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&app_json).unwrap()).unwrap();
        assert_eq!(on_disk["trustFolders"], false);
        drop(e);
        let (e2, _rx2) =
            Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        assert!(!e2.trust_folders(), "loaded from app.json");
        e2.set_trust_folders(true);
        drop(e2);
        let (e3, _rx3) = Engine::start_with_state(EngineConfig::default(), app_json).unwrap();
        assert!(e3.trust_folders());
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builtin_skip_models_uses_cached_opencode_models_and_keeps_custom() {
        let cache = crate::opencode_models::OpenCodeModelCache::new();
        let now = std::time::Instant::now();
        // Cold cache falls back to provider default.
        let cold = builtin_skip_models_with(&BTreeMap::new(), Some(&cache));
        let oc_cold = cold.iter().find(|(n, _)| *n == "opencode").unwrap();
        assert_eq!(oc_cold.1, vec!["provider default"]);

        // Warm cache supplies live models, split between `opencode` and `opencode-go`.
        cache.put(
            "opencode",
            now,
            vec![
                "opencode-go/claude-haiku-5-5".into(),
                "opencode/claude-sonnet-5-5".into(),
                "ollama/llama3.2:1b".into(),
            ],
        );
        let warm = builtin_skip_models_with(&BTreeMap::new(), Some(&cache));
        let oc_warm = warm.iter().find(|(n, _)| *n == "opencode").unwrap();
        assert_eq!(
            oc_warm.1,
            vec!["opencode/claude-sonnet-5-5", "ollama/llama3.2:1b"]
        );
        let oc_go_warm = warm.iter().find(|(n, _)| *n == "opencode-go").unwrap();
        assert_eq!(oc_go_warm.1, vec!["opencode-go/claude-haiku-5-5"]);

        // User's custom models override the live cache.
        let mut settings = BTreeMap::new();
        settings.insert(
            "opencode".to_owned(),
            ProviderSetting {
                models: vec!["custom/my-model".into()],
                ..Default::default()
            },
        );
        let custom = builtin_skip_models_with(&settings, Some(&cache));
        let oc_custom = custom.iter().find(|(n, _)| *n == "opencode").unwrap();
        assert_eq!(oc_custom.1, vec!["custom/my-model"]);
    }

    #[test]
    fn queue_continue_on_failure_round_trips_and_survives_tab_save() {
        let dir = std::env::temp_dir().join(format!("am-qcf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app_json = dir.join("app.json");
        let (e, _rx) = Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        assert!(!e.queue_continue_on_failure(), "default is false");

        e.set_queue_continue_on_failure(true);
        assert!(e.queue_continue_on_failure());
        let on_disk: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&app_json).unwrap()).unwrap();
        assert_eq!(on_disk["queueContinueOnFailure"], true);

        // Saving another setting via TabStore::save must preserve queueContinueOnFailure.
        e.set_trust_folders(false);
        let on_disk2: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&app_json).unwrap()).unwrap();
        assert_eq!(on_disk2["queueContinueOnFailure"], true);
        drop(e);

        let (e2, _rx2) = Engine::start_with_state(EngineConfig::default(), app_json).unwrap();
        assert!(e2.queue_continue_on_failure(), "loaded from app.json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tab_save_keeps_keys_it_does_not_own() {
        let dir = std::env::temp_dir().join(format!("am-ovl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app_json = dir.join("app.json");
        std::fs::write(&app_json, r#"{"overlay":{"x":1}}"#).unwrap();
        let (e, _rx) = Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        // The UI saves a new place while the engine runs.
        std::fs::write(&app_json, r#"{"overlay":{"x":2}}"#).unwrap();
        e.set_trust_folders(false);
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&app_json).unwrap()).unwrap();
        assert_eq!(
            v["overlay"]["x"], 2,
            "stale overlay must not overwrite the UI's"
        );
        assert_eq!(v["trustFolders"], false, "owned key still written");
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tab_save_preserves_moved_windows_from_disk() {
        let dir = std::env::temp_dir().join(format!("am-mw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app_json = dir.join("app.json");
        let (e, _rx) = Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();

        // Simulate the UI saving movedWindows to disk while the engine runs.
        {
            let _g = am_core::appstate::lock_app_json();
            let mut st = AppState::load(&app_json).unwrap();
            st.set_moved_window(
                r"D:\Proj\Moved",
                am_core::appstate::MovedWinPlace {
                    w: 1040.0,
                    h: 760.0,
                    x: Some(50.0),
                    y: Some(60.0),
                    maximized: false,
                },
            );
            st.save(&app_json).unwrap();
        }

        // Engine writes an engine-owned setting via TabStore::save.
        e.set_trust_folders(false);
        let after = AppState::load(&app_json).unwrap();
        assert_eq!(
            after.moved_window_for(r"D:\Proj\Moved"),
            Some(am_core::appstate::MovedWinPlace {
                w: 1040.0,
                h: 760.0,
                x: Some(50.0),
                y: Some(60.0),
                maximized: false,
            })
        );
        assert_eq!(after.extra["trustFolders"], false);
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
