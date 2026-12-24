//! Job handoff coordinator (`M23d-B02` & `M23d-B03`, `docs/plan-m23b-d.md` §4,
//! criteria `M23d.1`–`M23d.4`).
//!
//! Owns [`Handoffs`] state on `Floor`:
//! - Orchestrator (`lead`) model switch keeping id `lead`, files, queues, cards, and temps.
//! - Automatic backup fallback (`LeadLimitFallback::Automatic`) parsing `AGENTS.md` /
//!   `savedconfig.md` / `CLAUDE.md`, with anti-ping-pong caps and graceful One-click fallback.
//! - Crash-safe 7-step journaled worker & temp job handoff (`handoff-journal.json`) plus shared
//!   idempotent Steps 4–6 helpers used by `recovery.rs` Rule 11.

use crate::api::{
    DeliveryStatus, EngineEvent, HandoffAutomationRef, HandoffEvent, HandoffPreviewView,
    HandoffTarget, HandoffTargetCandidate,
};
use crate::floor::{now_iso, Floor};
use crate::protocol;
use crate::provider_registry::PROVIDER_NAMES;
use am_core::automation::Approval;
use am_core::board::{with_board, Board, Status};
use am_core::eventlog::EventKind;
use am_core::fsutil;
use am_core::handoff::{
    parse_lead_backup_models, BackupModelSpec, HandoffJournal, JournalStage, LeadLimitFallback,
};
use am_core::layout::{AgentLayout, FloorLayout, LEAD_ID};
use am_core::message;
use am_core::queue::{ItemState, PauseKind, Queue, QueueItem, QueueKind, QueueSource};
use am_core::registry::{AgentPatch, AgentState, PermissionMode, Registry};
use am_core::workflow::MAX_FILE_BYTES;
use serde_json::json;
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

const AUTO_FALLBACK_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const AUTO_FALLBACK_WINDOW: Duration = Duration::from_secs(60 * 60);
const AUTO_FALLBACK_MAX_PER_HOUR: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeadStage {
    Summarizing,
    Stopping,
}

struct PendingLeadHandoff {
    handoff_id: String,
    provider: String,
    model: String,
    note: String,
    auto_reason: Option<String>,
    stage: LeadStage,
    summary_item_id: Option<String>,
    summary_deadline: Option<Instant>,
    summary_note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkerStage {
    Summarizing,
    Stopping,
}

struct PendingWorkerHandoff {
    handoff_id: String,
    source: String,
    target: HandoffTarget,
    carry_queue: bool,
    carry_cards: bool,
    note: String,
    stage: WorkerStage,
    summary_item_id: Option<String>,
    summary_deadline: Option<Instant>,
    summary_note: Option<String>,
    excluded_item_ids: Vec<String>,
    excluded_msg_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BackupModelsCache {
    fingerprint: Option<(std::path::PathBuf, Option<std::time::SystemTime>, u64)>,
    models: Vec<BackupModelSpec>,
}

#[derive(Default)]
pub(crate) struct Handoffs {
    active_lead: Option<PendingLeadHandoff>,
    active_worker: Option<PendingWorkerHandoff>,
    auto_fallback_log: Vec<(String, String, Instant)>,
    lead_auto_skipped_logged: bool,
    pub(crate) lead_fallback_status: Option<String>,
    backup_models_cache: Option<BackupModelsCache>,
    #[cfg(test)]
    backup_parse_count: u64,
    seq: u64,
}

impl Handoffs {
    fn next_id(&mut self, prefix: &str) -> String {
        self.seq += 1;
        format!("{prefix}-{}", self.seq)
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.active_lead.is_some() || self.active_worker.is_some()
    }
}

impl Floor {
    fn backup_model_candidates(&self) -> [std::path::PathBuf; 4] {
        let root = self.layout.project();
        [
            self.workflow
                .scanned
                .saved_config_md
                .clone()
                .unwrap_or_else(|| self.layout.saved_config_md()),
            self.workflow
                .scanned
                .agents_md
                .clone()
                .unwrap_or_else(|| root.join("AGENTS.md")),
            self.workflow
                .scanned
                .claude_md
                .clone()
                .unwrap_or_else(|| root.join("CLAUDE.md")),
            self.workflow
                .scanned
                .dot_claude_md
                .clone()
                .unwrap_or_else(|| root.join(".claude").join("CLAUDE.md")),
        ]
    }

    fn backup_file_fingerprint(
        &self,
    ) -> Option<(std::path::PathBuf, Option<std::time::SystemTime>, u64)> {
        for path in self.backup_model_candidates() {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !path.is_file() || meta.len() > MAX_FILE_BYTES {
                continue;
            }
            return Some((path, meta.modified().ok(), meta.len()));
        }
        None
    }

    fn parse_backup_models_file(&self, path: &Path) -> Option<Vec<BackupModelSpec>> {
        let text = std::fs::read_to_string(path).ok()?;
        let parsed = parse_lead_backup_models(&text);
        let mut out = Vec::new();
        for spec in parsed {
            if !PROVIDER_NAMES.contains(&spec.provider.as_str()) {
                continue;
            }
            let custom = self.custom_models_for(&spec.provider);
            if let Ok(model) = am_core::models::validate_model(&spec.provider, &spec.model, &custom)
            {
                if !out.iter().any(|x: &BackupModelSpec| {
                    x.provider == spec.provider && x.model.eq_ignore_ascii_case(&model)
                }) {
                    out.push(BackupModelSpec {
                        provider: spec.provider,
                        model,
                    });
                }
            }
        }
        Some(out)
    }

    pub(crate) fn invalidate_lead_backup_models_cache(&mut self) {
        self.handoffs.backup_models_cache = None;
    }

    pub(crate) fn refresh_lead_backup_models_cache(&mut self) {
        let fp = self.backup_file_fingerprint();
        if let Some(cached) = &self.handoffs.backup_models_cache {
            if cached.fingerprint == fp {
                return;
            }
        }
        let models = match &fp {
            Some((path, _, _)) => {
                #[cfg(test)]
                {
                    self.handoffs.backup_parse_count += 1;
                }
                self.parse_backup_models_file(path).unwrap_or_default()
            }
            None => Vec::new(),
        };
        self.handoffs.backup_models_cache = Some(BackupModelsCache {
            fingerprint: fp,
            models,
        });
    }

    pub(crate) fn read_lead_backup_models_cached(&mut self) -> Vec<BackupModelSpec> {
        self.refresh_lead_backup_models_cache();
        self.handoffs
            .backup_models_cache
            .as_ref()
            .map(|c| c.models.clone())
            .unwrap_or_default()
    }

    /// Read and validate ordered backup `(provider, model)` candidates for `lead` from the
    /// floor's workflow file (`.agentmonitor/savedconfig.md` -> `AGENTS.md` -> `CLAUDE.md` ->
    /// `.claude/CLAUDE.md`), returning cached models when populated.
    pub(crate) fn read_lead_backup_models(&self) -> Vec<BackupModelSpec> {
        if let Some(cached) = &self.handoffs.backup_models_cache {
            return cached.models.clone();
        }
        self.backup_file_fingerprint()
            .and_then(|(path, _, _)| self.parse_backup_models_file(&path))
            .unwrap_or_default()
    }

    fn custom_models_for(&self, provider: &str) -> Vec<String> {
        let key = crate::provider_screen::canonical(provider);
        self.cfg
            .provider_settings
            .get(&key)
            .map(|s| s.models.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_lead_limit_fallback(&mut self, mode: LeadLimitFallback) {
        self.settings.lead_limit_fallback = mode;
        if let Err(e) = self.settings.save(&self.layout) {
            self.fault(
                "handoff.settings_save",
                None,
                format!("cannot save lead limit fallback setting: {e}"),
            );
            return;
        }
        self.handoffs.lead_auto_skipped_logged = false;
        self.handoffs.lead_fallback_status = None;
        self.log(
            EventKind::Settings,
            None,
            json!({ "key": "leadLimitFallback", "value": mode.as_str() }),
        );
        self.emit_view(true);
        self.emit_guard(true);
    }

    /// Switch the orchestrator (`lead`) to `(provider, model)` while preserving id `lead` and
    /// all of `agents/lead/` files, queues, inbox, cards, temps, and rights (`M23d.1`).
    pub(crate) fn handoff_lead(
        &mut self,
        provider: &str,
        model: &str,
        note: &str,
        summarize: bool,
    ) {
        self.handoff_lead_inner(provider, model, note, summarize, None);
    }

    fn handoff_lead_inner(
        &mut self,
        provider: &str,
        model: &str,
        note: &str,
        summarize: bool,
        auto_reason: Option<String>,
    ) {
        if self.handoffs.is_busy() {
            let reason = "another handoff is already in progress".to_owned();
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "lead".into(),
                source: LEAD_ID.into(),
                reason: reason.clone(),
            }));
            self.fault("handoff.refused", Some(LEAD_ID), reason);
            return;
        }
        let Some(rec) = self.registry.get(LEAD_ID).cloned() else {
            let reason = "orchestrator record is missing".to_owned();
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "lead".into(),
                source: LEAD_ID.into(),
                reason: reason.clone(),
            }));
            self.fault("handoff.invalid_target", Some(LEAD_ID), reason);
            return;
        };

        let canon = crate::provider_screen::canonical(provider);
        if !PROVIDER_NAMES.contains(&canon.as_str()) {
            let reason = format!(
                "{provider} is not a provider; use one of {}",
                PROVIDER_NAMES.join(", ")
            );
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "lead".into(),
                source: LEAD_ID.into(),
                reason: reason.clone(),
            }));
            self.fault("handoff.invalid_target", Some(LEAD_ID), reason);
            return;
        }
        let custom = self.custom_models_for(&canon);
        let validated_model = match am_core::models::validate_model(&canon, model, &custom) {
            Ok(m) => m,
            Err(reason) => {
                self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                    kind: "lead".into(),
                    source: LEAD_ID.into(),
                    reason: reason.clone(),
                }));
                self.fault("handoff.invalid_target", Some(LEAD_ID), reason);
                return;
            }
        };

        let same_model = crate::provider_screen::canonical(&rec.provider) == canon
            && rec.model.eq_ignore_ascii_case(&validated_model);
        let rt_healthy = self.rts.get(LEAD_ID).is_some_and(|r| {
            r.alive()
                && !r.queue.is_paused()
                && r.start_error.is_none()
                && r.not_logged_in.is_none()
        });
        if same_model && rt_healthy {
            let reason = format!("orchestrator is already running on {canon}/{validated_model}");
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "lead".into(),
                source: LEAD_ID.into(),
                reason: reason.clone(),
            }));
            self.fault("handoff.invalid_target", Some(LEAD_ID), reason);
            return;
        }

        // Pre-check new target limit before stopping or touching current lead.
        let mut candidate = rec.clone();
        candidate.provider = canon.clone();
        candidate.model = validated_model.clone();
        if let Some(why) = self.start_blocked_by_limit(&candidate, chrono::Utc::now()) {
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "lead".into(),
                source: LEAD_ID.into(),
                reason: why.clone(),
            }));
            self.fault("handoff.target_limited", Some(LEAD_ID), why);
            return;
        }

        let handoff_id = self.handoffs.next_id("lead");
        self.emit(EngineEvent::Handoff(HandoffEvent::Started {
            kind: "lead".into(),
            source: LEAD_ID.into(),
            target: format!("{canon}/{validated_model}"),
        }));

        let alive = self.rts.get(LEAD_ID).is_some_and(|r| r.alive());
        let sleeping = self.is_agent_sleeping(LEAD_ID);
        let paused = self.rts.get(LEAD_ID).is_some_and(|r| r.queue.is_paused());

        if summarize && alive && !sleeping && !paused {
            let item = QueueItem::prompt(
                QueueSource::App,
                protocol::summary_prompt(&self.layout, &rec),
            );
            let item_id = item.id.clone();
            self.ensure_runtime(LEAD_ID);
            if let Some(rt) = self.rts.get_mut(LEAD_ID) {
                rt.queue.add_forced(item, false);
                self.qdirty.insert(LEAD_ID.to_owned());
            }
            self.handoffs.active_lead = Some(PendingLeadHandoff {
                handoff_id,
                provider: canon,
                model: validated_model,
                note: note.to_owned(),
                auto_reason,
                stage: LeadStage::Summarizing,
                summary_item_id: Some(item_id),
                summary_deadline: Some(Instant::now() + self.cfg.handoff_summary_timeout),
                summary_note: None,
            });
            return;
        }

        let summary_note = summarize
            .then(|| "summary skipped (orchestrator was not idle/awake/unpaused)".to_owned());
        self.handoffs.active_lead = Some(PendingLeadHandoff {
            handoff_id,
            provider: canon,
            model: validated_model,
            note: note.to_owned(),
            auto_reason,
            stage: LeadStage::Stopping,
            summary_item_id: None,
            summary_deadline: None,
            summary_note,
        });
        self.begin_lead_stop();
    }

    fn begin_lead_stop(&mut self) {
        let Some(pending) = self.handoffs.active_lead.as_mut() else {
            return;
        };
        pending.stage = LeadStage::Stopping;
        let handoff_id = pending.handoff_id.clone();
        let needs_stop =
            self.rts.get(LEAD_ID).is_some_and(|r| r.alive()) || self.stops.is_stopping(LEAD_ID);
        if needs_stop {
            self.stop_session_async(
                LEAD_ID,
                crate::stop::AfterStop::ResumeHandoff { handoff_id },
            );
        } else {
            self.finish_lead_handoff();
        }
    }

    fn finish_lead_handoff(&mut self) {
        let Some(pending) = self.handoffs.active_lead.take() else {
            return;
        };
        let patch = AgentPatch {
            provider: Some(pending.provider.clone()),
            model: Some(pending.model.clone()),
            ..Default::default()
        };
        let updated = match self.registry.update(&self.layout, LEAD_ID, patch) {
            Ok(r) => r,
            Err(e) => {
                let reason = format!("cannot update orchestrator model: {e}");
                self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                    kind: "lead".into(),
                    source: LEAD_ID.into(),
                    reason: reason.clone(),
                }));
                self.fault("handoff.failed", Some(LEAD_ID), reason);
                return;
            }
        };

        if updated.sleeping {
            let _ = self
                .registry
                .set_sleeping(&self.layout, LEAD_ID, false, None);
        }
        self.sleep.wake_failed.remove(LEAD_ID);
        self.sleep.deferred_awake.insert(LEAD_ID.to_owned());
        self.sleep.note_activity(LEAD_ID);

        if self.settings.lead_defaults_pending {
            self.settings.lead_defaults_pending = false;
            self.save_lead_flag();
        }

        let _ = self.forget_session(LEAD_ID);
        self.ensure_runtime(LEAD_ID);
        if let Some(rt) = self.rts.get_mut(LEAD_ID) {
            rt.start_error = None;
            rt.not_logged_in = None;
            rt.session_missing = false;
        }

        // Clear Limit & BreakerStop & limits.refused, but KEEP PauseKind::User and PauseKind::Budget!
        self.pause_remove(LEAD_ID, PauseKind::Limit);
        self.pause_remove(LEAD_ID, PauseKind::BreakerStop);
        self.reset_breaker(LEAD_ID);
        self.limits.refused.remove(LEAD_ID);
        self.enforce_limits();

        let brief_md = self.build_lead_handoff_brief(&pending.note, pending.auto_reason.as_deref());
        let brief_path = self.layout.agent(LEAD_ID).handoff_brief();
        if let Err(e) = fsutil::atomic_write(&brief_path, brief_md.as_bytes()) {
            let reason = format!("cannot write {}: {e}", brief_path.display());
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "lead".into(),
                source: LEAD_ID.into(),
                reason: reason.clone(),
            }));
            self.fault("handoff.failed", Some(LEAD_ID), reason);
            return;
        }

        self.handoffs.lead_fallback_status = None;
        self.handoffs.lead_auto_skipped_logged = false;

        self.scan_workflow(false);
        let wf = self.workflow_path_for_agent(&updated);
        let boot =
            protocol::lead_continuation_prompt(&self.layout, &updated, &brief_path, wf.as_deref());
        self.start_session(LEAD_ID, Some(boot));

        self.log(
            EventKind::Handoff,
            Some(LEAD_ID),
            json!({
                "kind": "lead-switch",
                "provider": pending.provider,
                "model": pending.model,
                "auto": pending.auto_reason.is_some(),
                "summaryNote": pending.summary_note,
            }),
        );
        self.sync_orch_banner();
        self.emit_view(true);
        self.emit_guard(true);
        self.flush_fleet(true);
        self.emit(EngineEvent::Handoff(HandoffEvent::Done {
            kind: "lead".into(),
            source: LEAD_ID.into(),
            target: LEAD_ID.into(),
            provider: Some(pending.provider),
            model: Some(pending.model),
            summary_note: pending.summary_note,
        }));
    }

    // ---- M23d-B03: Preview & Worker/Temp Handoff -----------------------------------------------

    /// Query eligible counts, open cards/asks, missions/webhooks still pointing to `source`, and
    /// target candidates (`M23d.3g`).
    pub(crate) fn handoff_preview(&self, source: &str) {
        let Some(rec) = self.registry.get(source) else {
            self.emit(EngineEvent::Handoff(HandoffEvent::Preview(
                HandoffPreviewView {
                    source: source.to_owned(),
                    source_name: source.to_owned(),
                    is_temp: false,
                    sleeping: false,
                    paused: false,
                    tearing_down: false,
                    eligible_queue_count: 0,
                    eligible_inbox_count: 0,
                    open_cards_count: 0,
                    open_asks_count: 0,
                    automations: vec![],
                    candidates: vec![],
                    refusal: Some(format!("no agent `{source}`")),
                },
            )));
            return;
        };

        let tearing_down = self.teardowns.is_tearing_down(source);
        let refusal = if source == LEAD_ID {
            Some(
                "the orchestrator uses 'Continue on another model' instead of worker handoff"
                    .into(),
            )
        } else if rec.archived {
            Some("archived agents cannot be handed off".into())
        } else if rec.is_assist() {
            Some("the meeting assistant cannot be handed off".into())
        } else if rec.is_app_duty() {
            Some("an AI job's temp cannot be handed off".into())
        } else if tearing_down {
            Some("temp has already finished and is tearing down".into())
        } else if rec.handed_off_to.is_some() {
            Some("agent was already handed off".into())
        } else {
            None
        };

        let queue = self
            .rts
            .get(source)
            .map(|r| r.queue.clone())
            .or_else(|| Queue::load(&self.layout, source).ok())
            .unwrap_or_default();
        let eligible_queue_count = queue
            .items
            .iter()
            .filter(|i| {
                i.state == ItemState::Queued
                    && matches!(i.kind, QueueKind::Prompt | QueueKind::Messages)
            })
            .count();

        let excluded_msgs: HashSet<&str> = queue
            .items
            .iter()
            .filter(|i| i.state == ItemState::Delivering)
            .flat_map(|i| i.message_ids.iter().map(String::as_str))
            .collect();
        let eligible_inbox_count = self
            .inbox_records(source)
            .iter()
            .filter(|r| !excluded_msgs.contains(r.message.id.as_str()))
            .count();

        let cards = if let Ok(b) = Board::load(&self.layout) {
            b.cards
        } else if let Some(v) = &self.board.last_view {
            v.cards.clone()
        } else {
            vec![]
        };
        let mut open_cards_count = 0usize;
        let mut open_asks_count = 0usize;
        for c in &cards {
            if c.status == Status::Done {
                continue;
            }
            if c.assignee.as_deref() == Some(source) {
                open_cards_count += 1;
            }
            open_asks_count += c
                .human_qa
                .iter()
                .filter(|q| q.is_open() && q.from.as_deref() == Some(source))
                .count();
        }

        let mut automations = Vec::new();
        for m in &self.automations.store.missions {
            if m.to == source && m.approval != Approval::Refused {
                automations.push(HandoffAutomationRef {
                    id: m.id.clone(),
                    kind: "mission".into(),
                    label: m.label.clone(),
                    enabled: m.enabled,
                });
            }
        }
        for w in &self.automations.store.webhooks {
            if w.to == source && w.approval != Approval::Refused {
                automations.push(HandoffAutomationRef {
                    id: w.id.clone(),
                    kind: "webhook".into(),
                    label: w.name.clone(),
                    enabled: w.enabled,
                });
            }
        }

        let candidates = self
            .registry
            .agents
            .iter()
            .filter(|a| {
                a.id != source
                    && !a.archived
                    && !a.is_app_duty()
                    && !self.teardowns.is_tearing_down(&a.id)
                    && a.handed_off_to.is_none()
            })
            .map(|a| HandoffTargetCandidate {
                id: a.id.clone(),
                name: a.name.clone(),
                provider: a.provider.clone(),
                model: a.model.clone(),
                sleeping: self.is_agent_sleeping(&a.id),
                running: self.rts.get(&a.id).is_some_and(|r| r.alive()),
            })
            .collect();

        let paused = self.rts.get(source).is_some_and(|r| r.queue.is_paused());

        self.emit(EngineEvent::Handoff(HandoffEvent::Preview(
            HandoffPreviewView {
                source: source.to_owned(),
                source_name: rec.name.clone(),
                is_temp: rec.is_temp,
                sleeping: self.is_agent_sleeping(source),
                paused,
                tearing_down,
                eligible_queue_count,
                eligible_inbox_count,
                open_cards_count,
                open_asks_count,
                automations,
                candidates,
                refusal,
            },
        )));
    }

    /// Hand off a worker's or active temp's job to an existing or newly created target agent
    /// using a crash-safe 7-step journaled transfer (`M23d.3`).
    pub(crate) fn handoff_worker(
        &mut self,
        source: &str,
        target: HandoffTarget,
        carry_queue: bool,
        carry_cards: bool,
        summarize: bool,
        note: &str,
    ) -> Result<(), String> {
        let fail = |this: &mut Self, code: &'static str, reason: String| -> Result<(), String> {
            this.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "worker".into(),
                source: source.to_owned(),
                reason: reason.clone(),
            }));
            this.fault(code, Some(source), reason.clone());
            Err(reason)
        };

        if self.handoffs.is_busy() || self.layout.handoff_journal().exists() {
            return fail(
                self,
                "handoff.refused",
                "another handoff is already in progress".into(),
            );
        }
        let Some(src_rec) = self.registry.get(source).cloned() else {
            return fail(
                self,
                "handoff.invalid_target",
                format!("no agent `{source}`"),
            );
        };
        if source == LEAD_ID {
            return fail(
                self,
                "handoff.refused",
                "the orchestrator cannot be handed off as a worker; use lead switch".into(),
            );
        }
        if src_rec.archived {
            return fail(
                self,
                "handoff.refused",
                format!("agent `{source}` is archived and cannot be handed off"),
            );
        }
        if src_rec.is_assist() {
            return fail(
                self,
                "handoff.refused",
                "the meeting assistant cannot be handed off".into(),
            );
        }
        if src_rec.is_app_duty() {
            return fail(
                self,
                "handoff.refused",
                "an AI job's temp cannot be handed off".into(),
            );
        }
        if self.teardowns.is_tearing_down(source) {
            return fail(
                self,
                "handoff.refused",
                format!("temp `{source}` has already reported done and is tearing down"),
            );
        }
        if src_rec.handed_off_to.is_some() {
            return fail(
                self,
                "handoff.refused",
                format!("agent `{source}` was already handed off"),
            );
        }
        if self.stops.has_finalize_remove(source) {
            return fail(
                self,
                "handoff.refused",
                format!("agent `{source}` is being removed"),
            );
        }

        let (target_label, resolved_target) = match target {
            HandoffTarget::Existing(tid) => {
                let Some(t_rec) = self.registry.get(&tid).cloned() else {
                    return fail(
                        self,
                        "handoff.invalid_target",
                        format!("target agent `{tid}` does not exist"),
                    );
                };
                if tid == source {
                    return fail(
                        self,
                        "handoff.invalid_target",
                        "source and target agent cannot be the same".into(),
                    );
                }
                if t_rec.archived
                    || t_rec.is_app_duty()
                    || self.teardowns.is_tearing_down(&tid)
                    || self.stops.has_finalize_remove(&tid)
                    || t_rec.handed_off_to.is_some()
                {
                    return fail(
                        self,
                        "handoff.invalid_target",
                        format!("target agent `{tid}` is not eligible to receive a handoff"),
                    );
                }
                (tid.clone(), HandoffTarget::Existing(tid))
            }
            HandoffTarget::New(mut new_agent) => {
                if new_agent.name.trim().is_empty() {
                    return fail(
                        self,
                        "handoff.invalid_target",
                        "new target agent `name` is required".into(),
                    );
                }
                if am_core::chat::is_reserved_name(&new_agent.name) {
                    return fail(
                        self,
                        "handoff.invalid_target",
                        format!(
                            "`{}` is a reserved name; choose another",
                            new_agent.name.trim()
                        ),
                    );
                }
                if new_agent.cwd.as_os_str().is_empty() {
                    new_agent.cwd = src_rec.cwd.clone();
                } else if !new_agent.cwd.is_dir() {
                    return fail(
                        self,
                        "handoff.invalid_target",
                        format!("target cwd does not exist: {}", new_agent.cwd.display()),
                    );
                }
                if new_agent.provider.trim().is_empty() {
                    new_agent.provider = self.settings.default_provider.clone();
                }
                if new_agent.model.trim().is_empty() {
                    new_agent.model = self.default_model_for(&new_agent.provider);
                }
                if new_agent.role.trim().is_empty() {
                    new_agent.role = src_rec.role.clone();
                }
                if new_agent.goal.trim().is_empty() {
                    new_agent.goal = src_rec.goal.clone();
                }
                if src_rec.is_temp {
                    new_agent.is_temp = true;
                    new_agent.parent = src_rec.parent.clone();
                    new_agent.branch = src_rec.branch.clone();
                    new_agent.cwd = src_rec.cwd.clone();
                    if new_agent.token_cap.is_none() {
                        new_agent.token_cap = src_rec.token_cap;
                    }
                }
                if new_agent.permission_mode == PermissionMode::Ask {
                    new_agent.permission_mode = src_rec.permission_mode;
                }
                (new_agent.name.clone(), HandoffTarget::New(new_agent))
            }
        };

        let handoff_id = self.handoffs.next_id("worker");
        self.emit(EngineEvent::Handoff(HandoffEvent::Started {
            kind: "worker".into(),
            source: source.to_owned(),
            target: target_label,
        }));

        let alive = self.rts.get(source).is_some_and(|r| r.alive());
        let sleeping = self.is_agent_sleeping(source);
        let paused = self.rts.get(source).is_some_and(|r| r.queue.is_paused());

        // Step 0: Optional summary ONLY when alive, awake, and unpaused.
        if summarize && alive && !sleeping && !paused {
            let item = QueueItem::prompt(
                QueueSource::App,
                protocol::summary_prompt(&self.layout, &src_rec),
            );
            let item_id = item.id.clone();
            self.ensure_runtime(source);
            if let Some(rt) = self.rts.get_mut(source) {
                rt.queue.add_forced(item, false);
                self.qdirty.insert(source.to_owned());
            }
            self.handoffs.active_worker = Some(PendingWorkerHandoff {
                handoff_id,
                source: source.to_owned(),
                target: resolved_target,
                carry_queue,
                carry_cards,
                note: note.to_owned(),
                stage: WorkerStage::Summarizing,
                summary_item_id: Some(item_id),
                summary_deadline: Some(Instant::now() + self.cfg.handoff_summary_timeout),
                summary_note: None,
                excluded_item_ids: vec![],
                excluded_msg_ids: vec![],
            });
            return Ok(());
        }

        let summary_note =
            summarize.then(|| "summary skipped (source was not idle/awake/unpaused)".to_owned());
        self.handoffs.active_worker = Some(PendingWorkerHandoff {
            handoff_id,
            source: source.to_owned(),
            target: resolved_target,
            carry_queue,
            carry_cards,
            note: note.to_owned(),
            stage: WorkerStage::Stopping,
            summary_item_id: None,
            summary_deadline: None,
            summary_note,
            excluded_item_ids: vec![],
            excluded_msg_ids: vec![],
        });
        self.begin_worker_stop();
        Ok(())
    }

    fn begin_worker_stop(&mut self) {
        let Some(pending) = self.handoffs.active_worker.as_mut() else {
            return;
        };
        pending.stage = WorkerStage::Stopping;
        let source = pending.source.clone();
        let handoff_id = pending.handoff_id.clone();

        // Step 1: Snapshot Delivering item IDs BEFORE stopping so reset_queue_for_start never
        // causes an in-flight Delivering item to be picked up as Queued in Step 3.
        let mut excluded_items = Vec::new();
        let mut excluded_msgs = Vec::new();
        if let Some(rt) = self.rts.get(&source) {
            if let Some(inf) = &rt.in_flight {
                excluded_items.push(inf.item_id.clone());
                excluded_msgs.extend(inf.message_ids.iter().cloned());
            }
            for it in &rt.queue.items {
                if it.state == ItemState::Delivering && !excluded_items.contains(&it.id) {
                    excluded_items.push(it.id.clone());
                    excluded_msgs.extend(it.message_ids.iter().cloned());
                }
            }
        }
        pending.excluded_item_ids = excluded_items.clone();
        pending.excluded_msg_ids = excluded_msgs;

        let target_preview = match &pending.target {
            HandoffTarget::Existing(t) => t.clone(),
            HandoffTarget::New(n) => n.name.clone(),
        };
        // Persist Stopping journal so a crash mid-stop cleanly rolls back in Rule 11.
        let stopping_journal = HandoffJournal {
            id: handoff_id.clone(),
            source: source.clone(),
            target: target_preview,
            target_is_new: matches!(&pending.target, HandoffTarget::New(_)),
            stage: JournalStage::Stopping,
            started_at: now_iso(),
            carry_queue: pending.carry_queue,
            carry_cards: pending.carry_cards,
            note: pending.note.clone(),
            source_was_temp: self.registry.get(&source).is_some_and(|r| r.is_temp),
            source_parent: self.registry.get(&source).and_then(|r| r.parent.clone()),
            move_worktree: false,
            excluded_item_ids: excluded_items,
            move_message_ids: vec![],
            move_queue_items: vec![],
            move_attachment_dirs: vec![],
            reassign_cards: vec![],
            reassign_asks: vec![],
        };
        if let Err(e) = stopping_journal.save(&self.layout) {
            let _ = self.handoffs.active_worker.take();
            let reason = format!("cannot write stopping journal: {e}");
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "worker".into(),
                source: source.clone(),
                reason: reason.clone(),
            }));
            self.fault("handoff.failed", Some(&source), reason);
            return;
        }

        // Sleeping source stays asleep (never woken); only stop if alive or already stopping.
        let src_alive = self.rts.get(&source).is_some_and(|r| r.alive());
        if src_alive || self.stops.is_stopping(&source) {
            self.stop_session_async(
                &source,
                crate::stop::AfterStop::ResumeHandoff { handoff_id },
            );
        } else {
            self.complete_worker_handoff();
        }
    }

    fn complete_worker_handoff(&mut self) {
        let Some(pending) = self.handoffs.active_worker.take() else {
            return;
        };
        let source = pending.source.clone();
        let Some(src_rec) = self.registry.get(&source).cloned() else {
            let _ = HandoffJournal::remove(&self.layout);
            return;
        };

        // Step 2: Create New target (if New) + persist source handedOffTo / handedOffAt (NOT archived).
        let (target_id, target_is_new) = match pending.target {
            HandoffTarget::Existing(tid) => (tid, false),
            HandoffTarget::New(new_agent) => match self.registry.add(&self.layout, new_agent) {
                Ok(rec) => {
                    let _ = self.registry.set_handed_off_from(
                        &self.layout,
                        &rec.id,
                        Some(source.clone()),
                    );
                    self.ensure_runtime(&rec.id);
                    (rec.id, true)
                }
                Err(e) => {
                    let _ = HandoffJournal::remove(&self.layout);
                    let reason = format!("cannot create target agent: {e}");
                    self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                        kind: "worker".into(),
                        source: source.clone(),
                        reason: reason.clone(),
                    }));
                    self.fault("handoff.failed", Some(&source), reason);
                    return;
                }
            },
        };

        let now = now_iso();
        if let Err(e) = self.registry.set_handed_off(
            &self.layout,
            &source,
            Some(target_id.clone()),
            Some(now.clone()),
        ) {
            let _ = HandoffJournal::remove(&self.layout);
            let reason = format!("cannot mark `{source}` handed off: {e}");
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "worker".into(),
                source: source.clone(),
                reason: reason.clone(),
            }));
            self.fault("handoff.failed", Some(&source), reason);
            return;
        }
        if src_rec.sleeping {
            let _ = self
                .registry
                .set_sleeping(&self.layout, &source, false, None);
        }
        self.sleep.wake_failed.remove(&source);
        self.sleep.waking_since.remove(&source);

        // Step 3: Build deterministic manifest & write handoff-journal.json atomically (MovingFiles).
        let excluded_items: HashSet<&str> = pending
            .excluded_item_ids
            .iter()
            .map(String::as_str)
            .collect();
        let excluded_msgs: HashSet<&str> = pending
            .excluded_msg_ids
            .iter()
            .map(String::as_str)
            .collect();

        let mut move_message_ids = Vec::new();
        let mut move_queue_items = Vec::new();
        let mut move_attachment_dirs = Vec::new();
        let mut att_seen = HashSet::new();

        if pending.carry_queue {
            self.index_sync_inbox(&source);
            let recs = self.inbox_records(&source);
            for r in recs {
                if excluded_msgs.contains(r.message.id.as_str()) {
                    continue;
                }
                move_message_ids.push(r.message.id.clone());
                if self
                    .layout
                    .agent(&source)
                    .attachments_of(&r.message.id)
                    .is_dir()
                    && att_seen.insert(r.message.id.clone())
                {
                    move_attachment_dirs.push(r.message.id.clone());
                }
            }

            let src_queue = self
                .rts
                .get(&source)
                .map(|r| r.queue.clone())
                .or_else(|| Queue::load(&self.layout, &source).ok())
                .unwrap_or_default();
            for item in &src_queue.items {
                if excluded_items.contains(item.id.as_str()) {
                    continue;
                }
                if item.state != ItemState::Queued
                    || !matches!(item.kind, QueueKind::Prompt | QueueKind::Messages)
                {
                    continue;
                }
                if Some(&item.id) == pending.summary_item_id.as_ref() {
                    continue;
                }
                // Also exclude a Messages item if any of its messages was in excluded_msgs.
                if item
                    .message_ids
                    .iter()
                    .any(|m| excluded_msgs.contains(m.as_str()))
                {
                    continue;
                }
                move_queue_items.push(item.clone());
                if self.layout.agent(&source).attachments_of(&item.id).is_dir()
                    && att_seen.insert(item.id.clone())
                {
                    move_attachment_dirs.push(item.id.clone());
                }
            }
        }

        let mut reassign_cards = Vec::new();
        let mut reassign_asks = Vec::new();
        if pending.carry_cards {
            if let Ok(board) = Board::load(&self.layout) {
                for card in &board.cards {
                    if card.status == Status::Done {
                        continue;
                    }
                    if card.assignee.as_deref() == Some(source.as_str()) {
                        reassign_cards.push(card.id.clone());
                    }
                    for (idx, qa) in card.human_qa.iter().enumerate() {
                        if qa.is_open() && qa.from.as_deref() == Some(source.as_str()) {
                            reassign_asks.push((card.id.clone(), idx));
                        }
                    }
                }
            }
        }

        let move_worktree = src_rec.is_temp
            && target_is_new
            && self.layout.agent(&source).worktree_json().is_file();

        let mut journal = HandoffJournal {
            id: pending.handoff_id,
            source: source.clone(),
            target: target_id.clone(),
            target_is_new,
            stage: JournalStage::MovingFiles,
            started_at: now,
            carry_queue: pending.carry_queue,
            carry_cards: pending.carry_cards,
            note: pending.note.clone(),
            source_was_temp: src_rec.is_temp,
            source_parent: src_rec.parent.clone(),
            move_worktree,
            excluded_item_ids: pending.excluded_item_ids,
            move_message_ids,
            move_queue_items,
            move_attachment_dirs,
            reassign_cards,
            reassign_asks,
        };
        if let Err(e) = journal.save(&self.layout) {
            let reason = format!("cannot save handoff journal: {e}");
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "worker".into(),
                source: source.clone(),
                reason: reason.clone(),
            }));
            self.fault("handoff.failed", Some(&source), reason);
            return;
        }

        // Steps 4–6
        if let Err(e) = self.run_worker_journal_live(&mut journal) {
            let reason = format!("handoff failed: {e}");
            self.emit(EngineEvent::Handoff(HandoffEvent::Failed {
                kind: "worker".into(),
                source: source.clone(),
                reason: reason.clone(),
            }));
            self.fault("handoff.failed", Some(&source), reason);
            return;
        }

        let target_rec = self.registry.get(&target_id).cloned();
        self.log(
            EventKind::Handoff,
            Some(&source),
            json!({
                "kind": "worker",
                "source": source,
                "target": target_id,
                "targetIsNew": target_is_new,
                "movedQueue": journal.move_queue_items.len(),
                "movedInbox": journal.move_message_ids.len(),
                "reassignedCards": journal.reassign_cards.len(),
                "reassignedAsks": journal.reassign_asks.len(),
                "summaryNote": pending.summary_note,
            }),
        );
        self.emit_board();
        self.emit_view(true);
        self.emit_guard(true);
        self.flush_fleet(true);
        self.emit(EngineEvent::Handoff(HandoffEvent::Done {
            kind: "worker".into(),
            source,
            target: target_id,
            provider: target_rec.as_ref().map(|r| r.provider.clone()),
            model: target_rec.as_ref().map(|r| r.model.clone()),
            summary_note: pending.summary_note,
        }));
    }

    fn run_worker_journal_live(&mut self, journal: &mut HandoffJournal) -> Result<(), String> {
        if journal.stage == JournalStage::MovingFiles {
            // Flush in-memory queues before Step 4 so disk queue.json reflects all pending
            // items on both target and source before load_raw + move.
            self.flush_queues();
            execute_step4_move_files(&self.layout, journal)?;
            // Sync in-memory runtime queues & MessageIndex after disk Step 4.
            self.sync_runtime_queues_after_step4(journal);
            self.sync_index_after_step4(journal);
            journal.stage = JournalStage::ReassigningBoard;
            journal.save(&self.layout).map_err(|e| e.to_string())?;
        }
        if journal.stage == JournalStage::ReassigningBoard {
            execute_step5_reassign_board(&self.layout, journal)?;
            journal.stage = JournalStage::StartingTarget;
            journal.save(&self.layout).map_err(|e| e.to_string())?;
        }
        if journal.stage == JournalStage::StartingTarget {
            let target_id = journal.target.clone();
            let source_id = journal.source.clone();
            let target_rec = self
                .registry
                .get(&target_id)
                .cloned()
                .ok_or_else(|| format!("target `{target_id}` disappeared"))?;
            let temp_report_to = if journal.source_was_temp && !journal.target_is_new {
                Some(journal.source_parent.as_deref().unwrap_or(LEAD_ID))
            } else {
                None
            };
            let brief_md = self.build_worker_handoff_brief(&target_rec, journal, temp_report_to);
            let brief_path = self.layout.agent(&target_id).handoff_from_brief(&source_id);
            fsutil::atomic_write(&brief_path, brief_md.as_bytes()).map_err(|e| e.to_string())?;

            if target_rec.sleeping {
                self.registry
                    .set_sleeping(&self.layout, &target_id, false, None)
                    .map_err(|e| e.to_string())?;
            }
            self.sleep.wake_failed.remove(&target_id);
            self.sleep.deferred_awake.insert(target_id.clone());
            self.sleep.note_activity(&target_id);

            self.scan_workflow(false);
            let wf = self.workflow_path_for_agent(&target_rec);
            let cont_prompt = protocol::worker_continuation_prompt(
                &self.layout,
                &source_id,
                &brief_path,
                wf.as_deref(),
                temp_report_to,
            );

            self.ensure_runtime(&target_id);
            let target_alive = self.rts.get(&target_id).is_some_and(|r| r.alive());
            let target_resumable = self
                .provider_for(&target_rec.provider)
                .supports_session_resume()
                && self.session_id_file(&target_id).is_file();

            if target_alive {
                if let Some(rt) = self.rts.get_mut(&target_id) {
                    rt.queue
                        .add_forced(QueueItem::prompt(QueueSource::App, cont_prompt), true);
                    self.qdirty.insert(target_id.clone());
                }
            } else if target_resumable && !journal.target_is_new {
                if let Some(rt) = self.rts.get_mut(&target_id) {
                    rt.queue
                        .add_forced(QueueItem::prompt(QueueSource::App, cont_prompt), true);
                    self.qdirty.insert(target_id.clone());
                }
                self.start_session(&target_id, None);
            } else if journal.target_is_new {
                let mut boot = if journal.source_was_temp {
                    protocol::temp_prompt(
                        &self.layout,
                        &target_rec,
                        &target_rec.goal,
                        target_rec.parent.as_deref().unwrap_or(LEAD_ID),
                        target_rec.branch.is_some(),
                        wf.as_deref(),
                    )
                } else {
                    protocol::start_prompt(&self.layout, &target_rec, wf.as_deref())
                };
                boot.push_str("\n\n");
                boot.push_str(&cont_prompt);
                self.start_session(&target_id, Some(boot));
            } else {
                // Existing non-resumable target that was stopped/sleeping: pass brief in boot prompt.
                let mut boot = protocol::start_prompt(&self.layout, &target_rec, wf.as_deref());
                boot.push_str("\n\n");
                boot.push_str(&cont_prompt);
                self.start_session(&target_id, Some(boot));
            }

            HandoffJournal::remove(&self.layout).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn sync_runtime_queues_after_step4(&mut self, journal: &HandoffJournal) {
        if let Ok(q) = Queue::load_raw(&self.layout, &journal.target) {
            self.ensure_runtime(&journal.target);
            if let Some(rt) = self.rts.get_mut(&journal.target) {
                rt.queue = q;
            }
            self.qdirty.insert(journal.target.clone());
        }
        if let Ok(q) = Queue::load_raw(&self.layout, &journal.source) {
            if let Some(rt) = self.rts.get_mut(&journal.source) {
                rt.queue = q;
            }
            self.qdirty.insert(journal.source.clone());
        }
    }

    fn sync_index_after_step4(&mut self, journal: &HandoffJournal) {
        let moved: HashSet<&str> = journal
            .move_message_ids
            .iter()
            .map(String::as_str)
            .collect();
        if !moved.is_empty() {
            let mut idx = self.index.lock().unwrap();
            if let Some(list) = idx.get_mut(&journal.source) {
                list.retain(|r| {
                    !(r.status != DeliveryStatus::Sent && moved.contains(r.message.id.as_str()))
                });
            }
        }
        self.index_sync_inbox(&journal.target);
    }

    /// Clear `handedOffTo` after explicit user confirmation and start the agent again (`M23d.4b`).
    pub(crate) fn clear_handed_off_and_start(&mut self, id: &str) {
        let Some(rec) = self.registry.get(id).cloned() else {
            self.fault("floor.unknown_agent", Some(id), format!("no agent {id}"));
            return;
        };
        if rec.archived {
            self.fault(
                "handoff.refused",
                Some(id),
                format!("cannot start {id}: agent is archived; restore it first"),
            );
            return;
        }
        if rec.handed_off_to.is_some() {
            if let Err(e) = self.registry.set_handed_off(&self.layout, id, None, None) {
                self.fault(
                    "handoff.failed",
                    Some(id),
                    format!("cannot clear handed-off mark on {id}: {e}"),
                );
                return;
            }
            self.log(
                EventKind::Handoff,
                Some(id),
                json!({ "kind": "clear-handed-off", "previousTarget": rec.handed_off_to }),
            );
        }
        if rec.sleeping {
            let _ = self.registry.set_sleeping(&self.layout, id, false, None);
        }
        self.sleep.wake_failed.remove(id);
        self.sleep.deferred_awake.insert(id.to_owned());
        self.ensure_runtime(id);
        if self.stops.is_stopping(id) {
            self.stop_session_async(
                id,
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
            self.start_session(id, None);
        }
        self.emit_view(true);
        self.flush_fleet(true);
    }

    /// Invoked by `stop.rs` when `AfterStop::ResumeHandoff { handoff_id }` finishes exiting.
    pub(crate) fn resume_handoff_after_stop(&mut self, _id: &str, handoff_id: &str) {
        if self
            .handoffs
            .active_lead
            .as_ref()
            .is_some_and(|p| p.handoff_id == handoff_id)
        {
            self.finish_lead_handoff();
            return;
        }
        if self
            .handoffs
            .active_worker
            .as_ref()
            .is_some_and(|p| p.handoff_id == handoff_id)
        {
            self.complete_worker_handoff();
        }
    }

    /// Drive summary completion/timeout and `LeadLimitFallback::Automatic` in `Floor::tick()`.
    pub(crate) fn tick_handoffs(&mut self) {
        // 1. Drive pending lead summary step
        let lead_advance = if let Some(pending) = &mut self.handoffs.active_lead {
            if pending.stage == LeadStage::Summarizing {
                let item_done = pending.summary_item_id.as_deref().is_some_and(|iid| {
                    self.rts.get(LEAD_ID).is_some_and(|rt| {
                        let st = rt.queue.items.iter().find(|i| i.id == iid).map(|i| i.state);
                        match st {
                            Some(ItemState::Delivered) => {
                                rt.state == AgentState::Idle && rt.in_flight.is_none()
                            }
                            Some(ItemState::Failed | ItemState::Cancelled) | None => true,
                            _ => false,
                        }
                    })
                });
                let dead_or_paused = self
                    .rts
                    .get(LEAD_ID)
                    .is_none_or(|rt| !rt.alive() || rt.queue.is_paused());
                let timed_out = pending
                    .summary_deadline
                    .is_some_and(|d| Instant::now() >= d);
                if item_done {
                    pending.summary_note = Some("summary saved".into());
                    true
                } else if timed_out {
                    pending.summary_note = Some("summary timed out".into());
                    if let Some(iid) = pending.summary_item_id.take() {
                        if let Some(rt) = self.rts.get_mut(LEAD_ID) {
                            let _ = rt.queue.cancel(&iid);
                            self.qdirty.insert(LEAD_ID.to_owned());
                        }
                    }
                    true
                } else if dead_or_paused {
                    pending.summary_note = Some("summary skipped".into());
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if lead_advance {
            self.begin_lead_stop();
        }

        // 2. Drive pending worker summary step
        let worker_advance = if let Some(pending) = &mut self.handoffs.active_worker {
            if pending.stage == WorkerStage::Summarizing {
                let src = pending.source.clone();
                let item_done = pending.summary_item_id.as_deref().is_some_and(|iid| {
                    self.rts.get(&src).is_some_and(|rt| {
                        let st = rt.queue.items.iter().find(|i| i.id == iid).map(|i| i.state);
                        match st {
                            Some(ItemState::Delivered) => {
                                rt.state == AgentState::Idle && rt.in_flight.is_none()
                            }
                            Some(ItemState::Failed | ItemState::Cancelled) | None => true,
                            _ => false,
                        }
                    })
                });
                let dead_or_paused = self
                    .rts
                    .get(&src)
                    .is_none_or(|rt| !rt.alive() || rt.queue.is_paused());
                let timed_out = pending
                    .summary_deadline
                    .is_some_and(|d| Instant::now() >= d);
                if item_done {
                    pending.summary_note = Some("summary saved".into());
                    true
                } else if timed_out {
                    pending.summary_note = Some("summary timed out".into());
                    if let Some(iid) = pending.summary_item_id.take() {
                        if let Some(rt) = self.rts.get_mut(&src) {
                            let _ = rt.queue.cancel(&iid);
                            self.qdirty.insert(src);
                        }
                    }
                    true
                } else if dead_or_paused {
                    pending.summary_note = Some("summary skipped".into());
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if worker_advance {
            self.begin_worker_stop();
        }

        // 3. Automatic orchestrator fallback (`LeadLimitFallback::Automatic`)
        self.tick_lead_auto_fallback();
    }

    fn tick_lead_auto_fallback(&mut self) {
        if self.settings.lead_limit_fallback != LeadLimitFallback::Automatic {
            self.handoffs.lead_auto_skipped_logged = false;
            self.handoffs.lead_fallback_status = None;
            return;
        }
        if self.handoffs.is_busy() {
            return;
        }
        let lead_limited = self
            .rts
            .get(LEAD_ID)
            .is_some_and(|r| r.queue.has_pause(PauseKind::Limit))
            || self.limits.refused.contains_key(LEAD_ID);
        if !lead_limited {
            self.handoffs.lead_auto_skipped_logged = false;
            self.handoffs.lead_fallback_status = None;
            return;
        }
        let lead_busy = self.rts.get(LEAD_ID).is_some_and(|r| {
            r.alive()
                && (r.state == AgentState::Active
                    || r.in_flight.is_some()
                    || r.clear_flow.is_some())
        }) || self.stops.is_stopping(LEAD_ID)
            || self.cancels.is_pending(LEAD_ID);
        if lead_busy {
            return;
        }
        let Some(rec) = self.registry.get(LEAD_ID).cloned() else {
            return;
        };
        if rec.archived {
            return;
        }

        let now_inst = Instant::now();
        self.handoffs
            .auto_fallback_log
            .retain(|(_, _, t)| now_inst.saturating_duration_since(*t) < AUTO_FALLBACK_WINDOW);
        if self.handoffs.auto_fallback_log.len() >= AUTO_FALLBACK_MAX_PER_HOUR {
            let msg = "Automatic fallback paused: reached 3 automatic switches in the last hour — choose a model manually.".to_owned();
            if self.handoffs.lead_fallback_status.as_deref() != Some(msg.as_str()) {
                self.handoffs.lead_fallback_status = Some(msg);
            }
            if !self.handoffs.lead_auto_skipped_logged {
                self.handoffs.lead_auto_skipped_logged = true;
                self.log(
                    EventKind::Handoff,
                    Some(LEAD_ID),
                    json!({ "kind": "lead-auto-skipped", "reason": "hourly-cap-reached" }),
                );
            }
            return;
        }

        let backups = self.read_lead_backup_models_cached();
        if backups.is_empty() {
            let msg = "Automatic fallback is on, but no backup model was found in AGENTS.md — choose one manually or define 'Orchestrator backup: provider / model' in Workflow.".to_owned();
            if self.handoffs.lead_fallback_status.as_deref() != Some(msg.as_str()) {
                self.handoffs.lead_fallback_status = Some(msg);
            }
            if !self.handoffs.lead_auto_skipped_logged {
                self.handoffs.lead_auto_skipped_logged = true;
                self.log(
                    EventKind::Handoff,
                    Some(LEAD_ID),
                    json!({ "kind": "lead-auto-skipped", "reason": "no-backup-defined" }),
                );
            }
            return;
        }

        let cur_prov = crate::provider_screen::canonical(&rec.provider);
        let now_utc = chrono::Utc::now();
        let chosen = backups.into_iter().find(|spec| {
            if spec.provider == cur_prov && spec.model.eq_ignore_ascii_case(&rec.model) {
                return false;
            }
            let in_cooldown = self.handoffs.auto_fallback_log.iter().any(|(p, m, t)| {
                *p == spec.provider
                    && m.eq_ignore_ascii_case(&spec.model)
                    && now_inst.saturating_duration_since(*t) < AUTO_FALLBACK_COOLDOWN
            });
            if in_cooldown {
                return false;
            }
            if self
                .login
                .peek(&spec.provider, now_inst)
                .is_some_and(|st| st.blocks_start())
            {
                return false;
            }
            let mut cand = rec.clone();
            cand.provider = spec.provider.clone();
            cand.model = spec.model.clone();
            self.start_blocked_by_limit(&cand, now_utc).is_none()
        });

        let Some(spec) = chosen else {
            let msg = "Automatic fallback is on, but every backup model in AGENTS.md is currently unavailable or at its usage limit — choose one manually.".to_owned();
            if self.handoffs.lead_fallback_status.as_deref() != Some(msg.as_str()) {
                self.handoffs.lead_fallback_status = Some(msg);
            }
            if !self.handoffs.lead_auto_skipped_logged {
                self.handoffs.lead_auto_skipped_logged = true;
                self.log(
                    EventKind::Handoff,
                    Some(LEAD_ID),
                    json!({ "kind": "lead-auto-skipped", "reason": "no-available-backup" }),
                );
            }
            return;
        };

        self.handoffs
            .auto_fallback_log
            .push((spec.provider.clone(), spec.model.clone(), now_inst));
        self.handoffs.lead_auto_skipped_logged = false;
        self.handoffs.lead_fallback_status = None;
        self.handoff_lead_inner(
            &spec.provider,
            &spec.model,
            "",
            false,
            Some("automatic fallback after usage limit".into()),
        );
    }
}

// ---- Shared idempotent crash-safe Steps 4–6 helpers (used live and by recovery.rs Rule 11) ---

fn rewrite_attachment_path(raw: &str, src_att_root: &Path, dst_att_root: &Path) -> String {
    let p = Path::new(raw);
    if let Ok(rel) = p.strip_prefix(src_att_root) {
        return dst_att_root.join(rel).to_string_lossy().into_owned();
    }
    // Fallback string prefix normalization for mixed `/` vs `\` or `\\?\` differences.
    let norm = |s: &str| s.strip_prefix("\\\\?\\").unwrap_or(s).replace('\\', "/");
    let raw_n = norm(raw);
    let src_s = src_att_root.to_string_lossy();
    let src_n = norm(&src_s);
    let src_n = src_n.trim_end_matches('/');
    if raw_n.len() > src_n.len() && raw_n[..src_n.len()].eq_ignore_ascii_case(src_n) {
        if let Some(rest) = raw_n[src_n.len()..].strip_prefix('/') {
            let mut out = dst_att_root.to_path_buf();
            for comp in rest.split('/').filter(|c| !c.is_empty()) {
                out.push(comp);
            }
            return out.to_string_lossy().into_owned();
        }
    }
    raw.to_owned()
}

fn copy_dir_files_idempotent(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    let rd = std::fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))?;
    for entry in rd.flatten() {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            copy_dir_files_idempotent(&sp, &dp)?;
        } else if !dp.exists() {
            std::fs::copy(&sp, &dp)
                .map_err(|e| format!("copy {} -> {}: {e}", sp.display(), dp.display()))?;
        }
    }
    Ok(())
}

/// Idempotent Step 4: move inbox files, attachment dirs (rewriting `Attachment.path`), queue items
/// (target save first, then source prune), and optional `worktree.json`.
pub(crate) fn execute_step4_move_files(
    layout: &FloorLayout,
    journal: &HandoffJournal,
) -> Result<(), String> {
    let src_al: AgentLayout = layout.agent(&journal.source);
    let dst_al: AgentLayout = layout.agent(&journal.target);
    let src_att_root = src_al.attachments();
    let dst_att_root = dst_al.attachments();

    std::fs::create_dir_all(dst_al.inbox()).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dst_att_root).map_err(|e| e.to_string())?;

    // 1. Move inbox files (rewriting stored attachment paths inside the Message JSON).
    for mid in &journal.move_message_ids {
        let src_file = src_al.inbox().join(format!("{mid}.json"));
        let dst_file = dst_al.inbox().join(format!("{mid}.json"));
        if src_file.is_file() {
            if !dst_file.exists() {
                let mut msg = message::read_message(&src_file).map_err(|e| e.to_string())?;
                for att in &mut msg.attachments {
                    att.path = rewrite_attachment_path(&att.path, &src_att_root, &dst_att_root);
                }
                fsutil::atomic_write_json(&dst_file, &msg).map_err(|e| e.to_string())?;
            }
            if dst_file.is_file() {
                let _ = std::fs::remove_file(&src_file);
            }
        }
    }

    // 2. Move attachment directories.
    for dir_name in &journal.move_attachment_dirs {
        let sdir = src_al.attachments_of(dir_name);
        let ddir = dst_al.attachments_of(dir_name);
        if sdir.is_dir() {
            if !ddir.exists() && std::fs::rename(&sdir, &ddir).is_ok() {
                continue;
            }
            copy_dir_files_idempotent(&sdir, &ddir)?;
            std::fs::remove_dir_all(&sdir)
                .map_err(|e| format!("remove {}: {e}", sdir.display()))?;
        }
    }

    // 3. Target queue append (deduped by id) + save FIRST, then source queue prune + save.
    // Use Queue::load_raw so live Delivering items on an active target and interrupted Delivering
    // items awaiting Rule 2 prove_interrupted are preserved intact.
    if journal.carry_queue && !journal.move_queue_items.is_empty() {
        let mut dst_q = Queue::load_raw(layout, &journal.target).unwrap_or_default();
        let mut moved_ids = HashSet::new();
        for orig in &journal.move_queue_items {
            moved_ids.insert(orig.id.as_str());
            if dst_q.items.iter().any(|i| i.id == orig.id) {
                continue;
            }
            let mut item = orig.clone();
            for att in &mut item.attachments {
                att.path = rewrite_attachment_path(&att.path, &src_att_root, &dst_att_root);
            }
            dst_q.add_forced(item, false);
        }
        dst_q
            .save(layout, &journal.target)
            .map_err(|e| e.to_string())?;

        let mut src_q = Queue::load_raw(layout, &journal.source).unwrap_or_default();
        let before_len = src_q.items.len();
        src_q.items.retain(|i| !moved_ids.contains(i.id.as_str()));
        if src_q.items.len() != before_len {
            src_q
                .save(layout, &journal.source)
                .map_err(|e| e.to_string())?;
        }
    }

    // 4. Move worktree.json if temp was handed off to a newly created target.
    if journal.move_worktree {
        let src_wt = src_al.worktree_json();
        let dst_wt = dst_al.worktree_json();
        if src_wt.is_file() {
            if !dst_wt.exists() {
                let bytes = std::fs::read(&src_wt).map_err(|e| e.to_string())?;
                fsutil::atomic_write(&dst_wt, &bytes).map_err(|e| e.to_string())?;
            }
            if dst_wt.is_file() {
                let _ = std::fs::remove_file(&src_wt);
            }
        }
    }

    Ok(())
}

/// Idempotent Step 5: under `with_board` lock, reassign open cards (`status != Done`) and open
/// `humanQA` asks (`from == Some(source)`). Done cards always keep their existing assignee.
pub(crate) fn execute_step5_reassign_board(
    layout: &FloorLayout,
    journal: &HandoffJournal,
) -> Result<(), String> {
    if !journal.carry_cards
        || (journal.reassign_cards.is_empty() && journal.reassign_asks.is_empty())
    {
        return Ok(());
    }
    with_board(layout, |b| {
        let mut changed = false;
        for cid in &journal.reassign_cards {
            if let Some(c) = b.card_mut(cid) {
                if c.status != Status::Done && c.assignee.as_deref() != Some(&journal.target) {
                    c.assignee = Some(journal.target.clone());
                    changed = true;
                }
            }
        }
        for (cid, qa_idx) in &journal.reassign_asks {
            if let Some(c) = b.card_mut(cid) {
                if c.status != Status::Done {
                    if let Some(q) = c.human_qa.get_mut(*qa_idx) {
                        if q.is_open() && q.from.as_deref() == Some(&journal.source) {
                            q.from = Some(journal.target.clone());
                            changed = true;
                        }
                    }
                }
            }
        }
        Ok(((), changed))
    })
    .map_err(|e| e.to_string())
}

/// Idempotent Rule 11 recovery finish for `MovingFiles | ReassigningBoard | StartingTarget`
/// called from `Floor::open()` after `Registry::load` and before `sweep_orphan_copies` and
/// `start_all`.
pub(crate) fn recover_worker_journal(
    layout: &FloorLayout,
    registry: &mut Registry,
    journal: &mut HandoffJournal,
) -> Result<(), String> {
    if journal.stage == JournalStage::MovingFiles {
        execute_step4_move_files(layout, journal)?;
        journal.stage = JournalStage::ReassigningBoard;
        journal.save(layout).map_err(|e| e.to_string())?;
    }
    if journal.stage == JournalStage::ReassigningBoard {
        execute_step5_reassign_board(layout, journal)?;
        journal.stage = JournalStage::StartingTarget;
        journal.save(layout).map_err(|e| e.to_string())?;
    }
    if journal.stage == JournalStage::StartingTarget {
        let target_id = journal.target.clone();
        let source_id = journal.source.clone();
        let brief_path = layout.agent(&target_id).handoff_from_brief(&source_id);
        if !brief_path.is_file() {
            let src_al = layout.agent(&source_id);
            let handoff_md = am_core::handoff::truncate_tail_bytes(
                std::fs::read_to_string(src_al.handoff())
                    .unwrap_or_default()
                    .trim(),
                6 * 1024,
            );
            let memory_md = am_core::handoff::extract_memory_rules_and_tail(
                &std::fs::read_to_string(src_al.memory()).unwrap_or_default(),
                4 * 1024,
            );
            let temp_report_to = if journal.source_was_temp && !journal.target_is_new {
                Some(
                    journal
                        .source_parent
                        .as_deref()
                        .unwrap_or(LEAD_ID)
                        .to_owned(),
                )
            } else {
                None
            };
            let brief_md =
                am_core::handoff::build_continuation_brief(&am_core::handoff::HandoffBriefInput {
                    title: format!("Job Handoff Brief from `{source_id}`"),
                    subtitle: format!(
                        "You (`{target_id}`) are taking over work handed off from `{source_id}`."
                    ),
                    protocol_path: layout.protocol_md().display().to_string(),
                    workflow_path: None,
                    user_note: journal.note.clone(),
                    auto_reason: None,
                    temp_report_to,
                    handoff_md,
                    memory_md,
                    activity_summary: String::new(),
                    board_md_path: layout.board_md().display().to_string(),
                    board_summary: String::new(),
                    open_cards_summary: String::new(),
                    open_asks_summary: String::new(),
                    pending_work_summary: format!(
                        "Carried over {} queue item(s) and {} inbox message(s) from `{source_id}`.",
                        journal.move_queue_items.len(),
                        journal.move_message_ids.len()
                    ),
                    running_temps_summary: String::new(),
                });
            fsutil::atomic_write(&brief_path, brief_md.as_bytes()).map_err(|e| e.to_string())?;
        }
        if let Some(rec) = registry.get(&target_id) {
            if rec.sleeping {
                registry
                    .set_sleeping(layout, &target_id, false, None)
                    .map_err(|e| e.to_string())?;
            }
        }
        let temp_report_to = if journal.source_was_temp && !journal.target_is_new {
            Some(journal.source_parent.as_deref().unwrap_or(LEAD_ID))
        } else {
            None
        };
        let cont_prompt = protocol::worker_continuation_prompt(
            layout,
            &source_id,
            &brief_path,
            None,
            temp_report_to,
        );
        let marker = brief_path.display().to_string();
        let mut dst_q = Queue::load_raw(layout, &target_id).unwrap_or_default();
        let already_queued = dst_q.items.iter().any(|i| {
            i.kind == QueueKind::Prompt && i.text.as_deref().is_some_and(|t| t.contains(&marker))
        });
        if !already_queued {
            dst_q.add_forced(QueueItem::prompt(QueueSource::App, cont_prompt), true);
            dst_q.save(layout, &target_id).map_err(|e| e.to_string())?;
        }
        HandoffJournal::remove(layout).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::api::{EngineConfig, FloorEvent};
    use crate::floor::{EventSink, Floor};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    fn test_floor(name: &str) -> (Floor, PathBuf) {
        let p = std::env::temp_dir().join(format!("am-handoff-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        let floor_dir = p.join(".agentmonitor");
        std::fs::create_dir_all(&floor_dir).unwrap();
        let shell = if cfg!(windows) { "cmd.exe" } else { "sh" };
        let settings = serde_json::json!({
            "leadProvider": "fake",
            "leadModel": "m",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "providerCommands": { "fake": shell }
        });
        std::fs::write(floor_dir.join("settings.json"), settings.to_string()).unwrap();
        let cfg = EngineConfig {
            start_sessions: false,
            scan_every: 1,
            poll_limits: false,
            trust_folders: false,
            ..EngineConfig::default()
        };
        let sink: EventSink = Arc::new(|_e: FloorEvent| {});
        let f = Floor::open(
            "f1".into(),
            p.clone(),
            cfg,
            sink,
            Arc::new(Mutex::new(HashMap::new())),
            Arc::default(),
            false,
        )
        .unwrap();
        (f, p)
    }

    #[test]
    fn read_lead_backup_models_cache_reuses_parsed_result_until_fingerprint_changes() {
        let (mut f, p) = test_floor("s2-cache");
        let agents_md = p.join("AGENTS.md");
        std::fs::write(
            &agents_md,
            "Orchestrator backup: `antigravity` / `gemini-4-neon-high`\n",
        )
        .unwrap();

        f.emit_guard(true);
        assert_eq!(f.handoffs.backup_parse_count, 1);
        assert_eq!(f.guard_view().lead_backup_models.len(), 1);
        assert_eq!(
            f.guard_view().lead_backup_models[0].model,
            "gemini-4-neon-high"
        );

        // Calling tick() / emit_guard() repeatedly without changing AGENTS.md must NOT re-parse.
        for _ in 0..10 {
            f.tick();
            f.emit_guard(false);
        }
        assert_eq!(f.handoffs.backup_parse_count, 1);

        // Updating AGENTS.md invalidates by (path, modified, len) and re-parses once.
        std::fs::write(
            &agents_md,
            "Orchestrator backup: `antigravity` / `gemini-4-neon-high`, `claude` / `sonnet-5.5`\n",
        )
        .unwrap();
        f.emit_guard(false);
        assert_eq!(f.handoffs.backup_parse_count, 2);
        assert_eq!(f.guard_view().lead_backup_models.len(), 2);

        // Subsequent guard_view/emit_guard calls stay cached again.
        f.emit_guard(false);
        assert_eq!(f.handoffs.backup_parse_count, 2);

        f.close();
        let _ = std::fs::remove_dir_all(&p);
    }
}
