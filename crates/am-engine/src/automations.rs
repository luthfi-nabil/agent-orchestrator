//! Missions (milestone 8, plan-m8.md section 1.4): the engine side of automations. `Automations`
//! is the state a floor owns (the store, the floor copy, the secret-use scanner); the `impl Floor`
//! block at the end carries out what it decides (queue items, temps, notes, log events).
//!
//! The clock comes from `EngineConfig::clock`, so tests can move it.

use crate::api::EngineConfig;
use crate::floor::{now_iso, Floor};
use crate::secrets::UseScanner;
use am_core::appstate::{AppState, ApprovalSetting};
use am_core::automation::{
    self, classify, fmt_time, missed_count, next_due, parse_time, repair_due, Approval,
    AutomationStore, Mission, MissionDraft, MissionPatch, Pending, RunOutcome, RunRecord, Schedule,
    Timing, Webhook,
};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::queue::{ItemState, QueueItem, QueueSource};
use am_core::spawn::SpawnRequest;
use am_core::FloorLayout;
use chrono::{DateTime, Local, Utc};
use serde_json::json;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

pub type Clock = std::sync::Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// What the Automations screen shows (the engine sends it with the next event round; until the
/// bridge carries it, read it with `Floor::automations_view`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsView {
    pub missions: Vec<Mission>,
    pub webhooks: Vec<Webhook>,
    /// Missions that came due while the app was closed and wait for Run now or Skip.
    pub pending_count: usize,
    /// Automations waiting for the user's yes in Ask me.
    pub waiting_count: usize,
    pub approval: ApprovalSetting,
}

/// Everything the Automations and Connections screens show for one floor.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsEvent {
    pub view: AutomationsView,
    pub secrets: crate::secrets::SecretsView,
    /// Requests and held calls that wait for the user's yes (also on the Ask me tab).
    pub waiting: Vec<crate::approval::ApprovalEntry>,
}

/// A mission change from the user's screen (no approval step: the user is the approver).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionSave {
    /// `None` adds a mission.
    pub id: Option<String>,
    pub label: String,
    pub to: String,
    pub body: String,
    pub schedule: Schedule,
    pub enabled: bool,
}

/// How a run was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    Scheduled,
    /// The user's Run now (also for a pending mission).
    RunNow,
}

/// Something the due check decided; the floor carries it out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Action {
    Run { id: String },
}

/// A log line the state wants written (the floor owns the log).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Note {
    pub action: &'static str,
    pub mission: String,
    pub detail: serde_json::Value,
}

pub struct Automations {
    store_path: PathBuf,
    copy_path: PathBuf,
    pub(crate) store: AutomationStore,
    /// The store file could not be read: nothing is written over it.
    read_only: bool,
    pub(crate) load_error: Option<String>,
    grace_secs: u64,
    pub(crate) approval: ApprovalSetting,
    /// Text of the floor copy as the app last wrote it.
    copy_text: Option<String>,
    dirty: bool,
    /// Missions whose last run failed: the orchestrator is told once per streak.
    failing: HashSet<String>,
    pub(crate) uses: UseScanner,
    /// `app.json`, read again when a setting may have changed (approval, port).
    pub(crate) app_json: PathBuf,
    pub(crate) folder: String,
    /// Requests that wait for the user's yes (and held webhook calls).
    pub(crate) approvals: crate::approval::ApprovalBook,
    /// Call times per webhook for the rate limit.
    pub(crate) rates: HashMap<String, VecDeque<DateTime<Utc>>>,
    /// What the UI was last sent, to send again only when it changes.
    pub(crate) last_sent: Option<AutomationsEvent>,
}

impl Automations {
    /// Load the store of a folder. A store that cannot be read is kept as it is on disk and the
    /// floor runs without missions (the error is reported).
    pub fn open(layout: &FloorLayout, cfg: &EngineConfig) -> Self {
        let app_json = cfg
            .app_json
            .clone()
            .unwrap_or_else(am_core::appstate::default_path);
        let dir = cfg
            .automations_dir
            .clone()
            .or_else(|| app_json.parent().map(Path::to_path_buf))
            .unwrap_or_else(automation::default_app_dir);
        let folder = layout.project().to_string_lossy().into_owned();
        let store_path = automation::store_path(&dir, &folder);
        let (store, read_only, load_error) = match AutomationStore::load(&store_path, &folder) {
            Ok(s) => (s, false, None),
            Err(e) => (AutomationStore::new(&folder), true, Some(e.to_string())),
        };
        let st = AppState::load(&app_json).unwrap_or_default();
        let approvals =
            crate::approval::ApprovalBook::load(&crate::approval::approval_path(&store_path));
        Self {
            store_path,
            copy_path: layout.automations_copy(),
            store,
            read_only,
            load_error,
            grace_secs: st.late_grace_secs,
            approval: st.approval_for(&folder),
            copy_text: None,
            dirty: false,
            failing: HashSet::new(),
            uses: UseScanner::default(),
            approvals,
            app_json,
            folder,
            rates: HashMap::new(),
            last_sent: None,
        }
    }

    /// Read the store file again (the "Retry" button). A store that now reads is used and
    /// writable again; one that still fails stays as it is on disk, with the error to report.
    pub(crate) fn reload(&mut self) {
        match AutomationStore::load(&self.store_path, &self.folder) {
            Ok(s) => {
                self.store = s;
                self.read_only = false;
                self.load_error = None;
            }
            Err(e) => {
                self.read_only = true;
                self.load_error = Some(e.to_string());
            }
        }
    }

    /// Read the settings that live in `app.json` again (the user may have changed them).
    pub(crate) fn refresh_settings(&mut self) {
        let st = AppState::load(&self.app_json).unwrap_or_default();
        self.approval = st.approval_for(&self.folder);
        self.grace_secs = st.late_grace_secs;
    }

    /// The webhook listener's port from `app.json`.
    pub(crate) fn port(&self) -> u16 {
        AppState::load(&self.app_json)
            .map(|s| s.webhook_port)
            .unwrap_or(automation::DEFAULT_WEBHOOK_PORT)
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn view(&self) -> AutomationsView {
        AutomationsView {
            missions: self.store.missions.clone(),
            webhooks: self.store.webhooks.clone(),
            pending_count: self.store.pending_count(),
            waiting_count: self.store.waiting_count(),
            approval: self.approval,
        }
    }

    pub fn store(&self) -> &AutomationStore {
        &self.store
    }

    // ---- the due check ----------------------------------------------------------------------

    /// Look at every mission against `now`. On time: a run is returned. Late (the app was closed,
    /// the tab was closed or the PC slept): the mission becomes pending and nothing is returned.
    /// A mission that is off, waiting or refused never becomes pending; its due time just moves on.
    pub(crate) fn advance(&mut self, now: DateTime<Utc>) -> (Vec<Action>, Vec<Note>) {
        let local = now.with_timezone(&Local);
        let mut actions = vec![];
        let mut notes = vec![];
        let grace = self.grace_secs;
        for m in &mut self.store.missions {
            let due_local = parse_time(&m.next_due_at).map(|t| t.with_timezone(&Local));
            let Some(due) = due_local else {
                m.next_due_at = fmt_time(next_due(&m.schedule, local).with_timezone(&Utc));
                self.dirty = true;
                continue;
            };
            // A due time too far ahead means the clock was set back: start from now (risk R7).
            if let Some(fixed) = repair_due(&m.schedule, &due, &local) {
                m.next_due_at = fmt_time(fixed.with_timezone(&Utc));
                self.dirty = true;
                notes.push(Note {
                    action: "clock",
                    mission: m.id.clone(),
                    detail: json!({ "label": m.label, "reason": "due time was too far ahead" }),
                });
                continue;
            }
            match classify(&local, &due, grace) {
                Timing::NotDue => {}
                _ if !m.is_live() => {
                    m.next_due_at = fmt_time(next_due(&m.schedule, local).with_timezone(&Utc));
                    self.dirty = true;
                }
                Timing::OnTime => {
                    if m.pending.take().is_some() {
                        m.push_run(RunRecord {
                            at: fmt_time(now),
                            outcome: RunOutcome::Superseded,
                            detail: Some("the next regular run came first".into()),
                            item: None,
                        });
                        notes.push(Note {
                            action: "superseded",
                            mission: m.id.clone(),
                            detail: json!({ "label": m.label }),
                        });
                    }
                    m.next_due_at = fmt_time(next_due(&m.schedule, local).with_timezone(&Utc));
                    self.dirty = true;
                    actions.push(Action::Run { id: m.id.clone() });
                }
                Timing::Late => {
                    let first_due = m
                        .pending
                        .as_ref()
                        .and_then(|p| parse_time(&p.due_at))
                        .map(|t| t.with_timezone(&Local))
                        .unwrap_or(due);
                    let missed = missed_count(&m.schedule, &first_due, &local);
                    let newly = m.pending.is_none();
                    m.pending = Some(Pending {
                        due_at: fmt_time(first_due.with_timezone(&Utc)),
                        missed,
                    });
                    m.next_due_at = fmt_time(next_due(&m.schedule, local).with_timezone(&Utc));
                    self.dirty = true;
                    if newly {
                        notes.push(Note {
                            action: "pending",
                            mission: m.id.clone(),
                            detail: json!({ "label": m.label, "dueAt": m.pending.as_ref().map(|p| p.due_at.clone()), "missed": missed }),
                        });
                    }
                }
            }
        }
        (actions, notes)
    }

    // ---- results of a run -------------------------------------------------------------------

    /// Store the outcome of one run. Returns `true` when this is the first failure in a row (the
    /// orchestrator gets one note). A run by the user clears the pending mark.
    pub(crate) fn record_run(&mut self, id: &str, rec: RunRecord, trigger: Trigger) -> bool {
        let Some(m) = self.store.mission_mut(id) else {
            return false;
        };
        if trigger == Trigger::RunNow {
            m.pending = None;
        }
        let failed = rec.outcome == RunOutcome::Failed;
        let ok = rec.outcome == RunOutcome::Queued;
        m.push_run(rec);
        self.dirty = true;
        if failed {
            self.failing.insert(id.to_owned())
        } else {
            if ok {
                self.failing.remove(id);
            }
            false
        }
    }

    /// Skip a pending mission: nothing is delivered, the mark is cleared.
    pub(crate) fn skip(&mut self, id: &str, now: DateTime<Utc>) -> Result<(), String> {
        let Some(m) = self.store.mission_mut(id) else {
            return Err(format!("no mission {id}"));
        };
        if m.pending.take().is_none() {
            return Err(format!("mission \"{}\" is not pending", m.label));
        }
        m.push_run(RunRecord {
            at: fmt_time(now),
            outcome: RunOutcome::SkippedByUser,
            detail: None,
            item: None,
        });
        self.dirty = true;
        Ok(())
    }

    // ---- the user's edits -------------------------------------------------------------------

    /// Add or edit a mission for the user: live at once under either setting.
    pub(crate) fn save_for_user(
        &mut self,
        s: &MissionSave,
        now: DateTime<Utc>,
    ) -> Result<(String, &'static str), String> {
        let local = now.with_timezone(&Local);
        let (id, action) = match &s.id {
            None => {
                let draft = MissionDraft {
                    label: s.label.clone(),
                    to: s.to.clone(),
                    body: s.body.clone(),
                    schedule: s.schedule.clone(),
                    enabled: s.enabled,
                };
                let id = self
                    .store
                    .add_mission(&draft, Approval::Approved, "user", local)
                    .map_err(|e| e.to_string())?;
                (id, "add")
            }
            Some(id) => {
                let patch = MissionPatch {
                    label: Some(s.label.clone()),
                    to: Some(s.to.clone()),
                    body: Some(s.body.clone()),
                    schedule: Some(s.schedule.clone()),
                    enabled: Some(s.enabled),
                };
                let m = self
                    .store
                    .mission_mut(id)
                    .ok_or_else(|| format!("no mission {id}"))?;
                m.apply(&patch, local).map_err(|e| e.to_string())?;
                // The user edited it: an edit of an entry the user answers for goes live.
                if m.approval == Approval::Waiting {
                    m.approval = Approval::Approved;
                }
                (id.clone(), "edit")
            }
        };
        self.dirty = true;
        Ok((id, action))
    }

    pub(crate) fn remove(&mut self, id: &str) -> Option<Mission> {
        let m = self.store.mission(id).cloned()?;
        self.store.remove_mission(id);
        self.failing.remove(id);
        self.dirty = true;
        Some(m)
    }

    // ---- persistence and the floor copy ----------------------------------------------------

    /// Write the store and the floor copy when something changed, and put the copy back when
    /// anyone else edited it (plan 1.2). Returns `true` when the copy had to be restored.
    pub(crate) fn persist(&mut self) -> Result<bool, String> {
        let mut err = None;
        if self.dirty && !self.read_only {
            match self.store.save(&self.store_path) {
                Ok(()) => self.dirty = false,
                Err(e) => err = Some(format!("cannot save the automations: {e}")),
            }
        }
        let empty = self.store.missions.is_empty() && self.store.webhooks.is_empty();
        let expected = {
            let mut s = serde_json::to_string_pretty(&self.store.floor_copy()).unwrap_or_default();
            s.push('\n');
            s
        };
        let on_disk = std::fs::read_to_string(&self.copy_path).ok();
        let mut restored = false;
        if on_disk.is_none() && empty {
            // Nothing to show and no file: leave the folder alone.
            self.copy_text = Some(expected);
        } else if on_disk.as_deref() != Some(expected.as_str()) {
            // A file that is not what the app wrote last: someone edited it (or it is new).
            // Edited by someone else: the file is not what the app wrote last.
            restored = on_disk.is_some()
                && self.copy_text.is_some()
                && on_disk.as_deref() != self.copy_text.as_deref();
            if let Err(e) = am_core::fsutil::atomic_write(&self.copy_path, expected.as_bytes()) {
                err.get_or_insert(format!("cannot write automations.json: {e}"));
            } else {
                self.copy_text = Some(expected);
            }
        }
        match err {
            Some(e) => Err(e),
            None => Ok(restored),
        }
    }
}

// ---------------------------------------------------------------------------------- the floor

fn clock_now(cfg: &EngineConfig) -> DateTime<Utc> {
    cfg.clock.as_ref().map_or_else(Utc::now, |c| c())
}

fn mission_text(m: &Mission) -> String {
    format!("[mission {}] {}", m.label, m.body)
}

impl Floor {
    /// Send the screens' data when it changed (or `force`).
    pub(crate) fn emit_automations(&mut self, force: bool) {
        let ev = AutomationsEvent {
            view: self.automations.view(),
            secrets: self.secrets_view(),
            waiting: self.approvals_waiting(),
        };
        if force || self.automations.last_sent.as_ref() != Some(&ev) {
            self.automations.last_sent = Some(ev.clone());
            self.emit(crate::api::EngineEvent::Automations(Box::new(ev)));
        }
    }

    pub fn automations_view(&self) -> AutomationsView {
        self.automations.view()
    }

    /// One tick: find due missions, carry the runs out, write what changed.
    pub(crate) fn tick_automations(&mut self) {
        if let Some(e) = self.automations.load_error.take() {
            self.fault(
                "automations.load",
                None,
                format!(
                "automations of this folder were not loaded and are left as they are on disk: {e}"
            ),
            );
        }
        let now = clock_now(&self.cfg);
        if self.automations.store.purge_refused(now) > 0 {
            self.automations.mark_dirty();
        }
        let (actions, notes) = self.automations.advance(now);
        for n in notes {
            self.log_mission(n.action, &n.mission, n.detail);
        }
        for a in actions {
            let Action::Run { id } = a;
            self.deliver_mission(&id, Trigger::Scheduled);
        }
        self.persist_automations();
    }

    /// Scan-rate work: the floor copy guard and the use of secrets by agents.
    pub(crate) fn scan_automations(&mut self) {
        self.persist_automations();
        let agents: Vec<String> = self.registry.agents.iter().map(|a| a.id.clone()).collect();
        for u in self.automations.uses.scan(&self.layout, &agents) {
            self.log(
                EventKind::Secret,
                Some(&u.agent),
                json!({ "action": "use", "names": u.names, "program": u.program }),
            );
        }
    }

    fn persist_automations(&mut self) {
        match self.automations.persist() {
            Ok(true) => self.log(
                EventKind::Connection,
                None,
                json!({ "action": "mirror-restored", "file": "automations.json" }),
            ),
            Ok(false) => {}
            Err(e) => self.fault("automations.rejected", None, e),
        }
    }

    fn log_mission(&self, action: &str, id: &str, mut detail: serde_json::Value) {
        if let Some(o) = detail.as_object_mut() {
            o.insert("action".into(), action.into());
            o.insert("mission".into(), id.into());
        }
        self.log(EventKind::Mission, None, detail);
    }

    /// The user's Add or Edit of a mission.
    pub(crate) fn mission_save(&mut self, s: crate::automations::MissionSave) {
        let now = clock_now(&self.cfg);
        match self.automations.save_for_user(&s, now) {
            Ok((id, action)) => {
                self.log_mission(action, &id, json!({ "label": s.label, "by": "user" }));
                self.persist_automations();
            }
            Err(e) => self.fault("automations.rejected", None, e),
        }
    }

    pub(crate) fn mission_remove(&mut self, id: &str) {
        match self.automations.remove(id) {
            Some(m) => {
                self.log_mission("remove", id, json!({ "label": m.label, "by": "user" }));
                self.persist_automations();
            }
            None => self.fault("automations.no_mission", None, format!("no mission {id}")),
        }
    }

    /// The user's Run now: one run, now, with the same delivery rules; clears a pending mark.
    pub(crate) fn mission_run_now(&mut self, id: &str) {
        if self.automations.store.mission(id).is_none() {
            self.fault("automations.no_mission", None, format!("no mission {id}"));
            return;
        }
        self.deliver_mission(id, Trigger::RunNow);
        self.persist_automations();
    }

    pub(crate) fn mission_skip(&mut self, id: &str) {
        let now = clock_now(&self.cfg);
        match self.automations.skip(id, now) {
            Ok(()) => {
                self.log_mission("skip", id, json!({ "by": "user" }));
                self.persist_automations();
            }
            Err(e) => self.fault("automations.rejected", None, e),
        }
    }

    /// Deliver one run of a mission: a queue item for an agent, or a spawn request for a temp.
    fn deliver_mission(&mut self, id: &str, trigger: Trigger) {
        let Some(m) = self.automations.store.mission(id).cloned() else {
            return;
        };
        let now = fmt_time(clock_now(&self.cfg));
        let text = mission_text(&m);
        let target = if m.to.is_empty() {
            LEAD_ID
        } else {
            m.to.as_str()
        };
        let (outcome, detail, item): (RunOutcome, Option<String>, Option<String>) =
            if self.previous_run_open(&m, target) {
                (
                    RunOutcome::SkippedPreviousQueued,
                    Some("the previous run is still waiting".into()),
                    None,
                )
            } else if automation::is_temp_target(target) {
                match self.mission_temp(&m, &text) {
                    Ok(file) => (RunOutcome::Queued, None, Some(file)),
                    Err(e) => (RunOutcome::Failed, Some(e), None),
                }
            } else {
                match self.mission_agent_item(target, &text) {
                    Ok(item) => (RunOutcome::Queued, None, Some(item)),
                    Err(e) => (RunOutcome::Failed, Some(e), None),
                }
            };
        let action = match outcome {
            RunOutcome::Queued => "run",
            RunOutcome::Failed => "fail",
            _ => "skip",
        };
        self.log_mission(
            action,
            id,
            json!({ "label": m.label, "to": target, "detail": detail, "item": item,
                    "trigger": if trigger == Trigger::RunNow { "run-now" } else { "scheduled" } }),
        );
        let first_failure = self.automations.record_run(
            id,
            RunRecord {
                at: now,
                outcome,
                detail: detail.clone(),
                item,
            },
            trigger,
        );
        if first_failure && self.registry.get(LEAD_ID).is_some() {
            let why = detail.unwrap_or_default();
            self.send_app_note(
                LEAD_ID,
                &format!("Mission \"{}\" failed", m.label),
                &format!(
                    "The mission \"{}\" could not be delivered to {target}: {why}. Further failures of this mission are not reported until it works again.",
                    m.label
                ),
            );
        }
    }

    /// Is the previous run of this mission still waiting in the target's queue (or, for a temp,
    /// in the spawner)?
    fn previous_run_open(&self, m: &Mission, target: &str) -> bool {
        let Some(last) = &m.last_run else {
            return false;
        };
        if last.outcome != RunOutcome::Queued {
            return false;
        }
        let Some(item) = &last.item else {
            return false;
        };
        if automation::is_temp_target(target) {
            return self
                .layout
                .agent(LEAD_ID)
                .spawn_requests()
                .join(item)
                .exists();
        }
        self.rts
            .get(target)
            .and_then(|rt| rt.queue.get(item))
            .is_some_and(|i| matches!(i.state, ItemState::Queued | ItemState::Delivering))
    }

    pub(crate) fn mission_agent_item(
        &mut self,
        target: &str,
        text: &str,
    ) -> Result<String, String> {
        let Some(rec) = self.registry.get(target) else {
            return Err(format!("agent {target} does not exist"));
        };
        if rec.archived {
            return Err(format!("agent {target} is archived"));
        }
        self.ensure_runtime(target);
        let rt = self.rts.get_mut(target).ok_or("no runtime")?;
        let id = rt
            .queue
            .add(QueueItem::prompt(QueueSource::Automation, text))
            .map_err(|e| e.to_string())?;
        self.qdirty.insert(target.to_owned());
        self.log(
            EventKind::QueueAdd,
            Some(target),
            json!({ "item": id, "source": "automation", "kind": "prompt" }),
        );
        self.try_wake_for_work(target, "mission", false);
        Ok(id)
    }

    /// A temp: the run becomes a spawn request in the orchestrator's folder, so the temps switch
    /// and the cap apply and a request over the cap waits like any other.
    fn mission_temp(&mut self, m: &Mission, text: &str) -> Result<String, String> {
        self.spawn_temp_for(&format!("mission-{}", m.id), text)
    }

    /// Ask for a temp whose objective is `text` (used by missions and webhooks). Returns the
    /// request file name.
    pub(crate) fn spawn_temp_for(&mut self, name: &str, text: &str) -> Result<String, String> {
        if !self.settings.temps_enabled {
            return Err("temps are off".into());
        }
        let req = SpawnRequest {
            objective: text.to_owned(),
            cwd: self.layout.project().to_path_buf(),
            name: Some(name.to_owned()),
            provider: None,
            command: None,
            model: None,
            isolate: None,
            token_cap: None,
            skip_permissions: None,
        };
        let dir = self.layout.agent(LEAD_ID).spawn_requests();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = format!("{name}-{}.json", now_iso().replace([':', '.'], "-"));
        let body = serde_json::to_string_pretty(&req).map_err(|e| e.to_string())?;
        am_core::fsutil::atomic_write(&dir.join(&file), body.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(file)
    }
}

// ---------------------------------------------------------------------------------- secrets

impl Floor {
    pub(crate) fn secrets(&self) -> std::sync::Arc<crate::secrets::Secrets> {
        self.cfg.secrets.clone().unwrap_or_else(|| {
            std::sync::Arc::new(crate::secrets::Secrets::new(
                crate::secrets::default_store(),
                self.cfg
                    .app_json
                    .clone()
                    .unwrap_or_else(am_core::appstate::default_path),
            ))
        })
    }

    /// Names and warnings for the Connections screen; never values.
    pub fn secrets_view(&self) -> crate::secrets::SecretsView {
        self.secrets().view()
    }

    pub(crate) fn secret_save(&mut self, name: &str, value: &str) {
        match self.secrets().save(name, value) {
            Ok(warning) => self.log(
                EventKind::Secret,
                None,
                json!({ "action": "save", "name": name, "warning": warning.is_some() }),
            ),
            Err(e) => self.fault("automations.rejected", None, e),
        }
    }

    pub(crate) fn secret_delete(&mut self, name: &str) {
        match self.secrets().delete(name) {
            Ok(()) => self.log(
                EventKind::Secret,
                None,
                json!({ "action": "delete", "name": name }),
            ),
            Err(e) => self.fault("automations.rejected", None, e),
        }
    }
}
