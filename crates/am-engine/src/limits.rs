//! Usage-limits meter: child-process `/usage` poller, status-line feed and meter-as-budget
//! enforcement (plan.md section 3.9, M5-B04 / M5-B05, F8.4a–f).

use crate::floor::{now_iso, Floor};
use crate::provider::{env_to_remove, resolve_program, split_command};
use crate::provider_screen::canonical;
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::limits::{
    agy_group_for_model, parse_agy_usage_json, parse_claude_usage_json,
    parse_opencode_go_usage_json, supports_usage_limits, LimitStatus, LimitWindowRecord,
    LimitsFile, OpenCodeLimitsResult, ParsedUsage, STALE_SECS,
};
use am_core::queue::PauseKind;
use am_core::registry::AgentState;
use chrono::{DateTime, Utc};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const POLL_TIMEOUT: Duration = Duration::from_secs(20);
const AGY_ACTIVE_POLL_EVERY: Duration = Duration::from_secs(5 * 60);
const AGY_TURN_END_COOLDOWN: Duration = Duration::from_secs(60);

pub(crate) enum PollOutcome {
    Ok { parsed: ParsedUsage, source: String },
    Status(LimitStatus, Option<String>),
    Error(String),
}

pub(crate) struct LimitsState {
    pub file: LimitsFile,
    pub path: Option<PathBuf>,
    in_flight: HashMap<String, Receiver<PollOutcome>>,
    last_poll_at: HashMap<String, Instant>,
    pub last_statusline_at: Option<Instant>,
    warned_windows: HashSet<(String, String)>,
    startup_polled: bool,
    /// When the lead last got a note about a limit pause of each agent (not saved).
    pub(crate) last_limit_note: HashMap<String, Instant>,
    /// When the lead was last woken for the 5-minute limit check (not saved).
    last_check: Option<Instant>,
    /// Agents whose start was refused by a limit: id -> the boot prompt. Started again once the
    /// gate opens (reset, "Ignore limit", "Resume anyway") (not saved).
    pub(crate) refused: HashMap<String, Option<String>>,
    /// Agents that resumed but whose resume note was throttled: the lead hears about them once
    /// no agent is held any more (not saved).
    resume_unannounced: HashSet<String>,
    /// Subjects of the notes sent to the lead (tests count them).
    #[cfg(test)]
    pub(crate) sent_notes: Vec<String>,
    /// Modified time of `limits.json` when this state last read or wrote it.
    seen_mtime: Option<std::time::SystemTime>,
}

impl LimitsState {
    pub fn load(path: Option<PathBuf>) -> Self {
        let file = path
            .as_deref()
            .and_then(|p| LimitsFile::load(p).ok())
            .unwrap_or_default();
        let seen_mtime = path
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        Self {
            seen_mtime,
            file,
            path,
            in_flight: HashMap::new(),
            last_poll_at: HashMap::new(),
            last_statusline_at: None,
            warned_windows: HashSet::new(),
            startup_polled: false,
            last_limit_note: HashMap::new(),
            last_check: None,
            refused: HashMap::new(),
            resume_unannounced: HashSet::new(),
            #[cfg(test)]
            sent_notes: Vec::new(),
        }
    }

    /// Write `limits.json`; the error text when it could not be written.
    pub fn save(&mut self) -> Option<String> {
        let p = self.path.as_ref()?;
        let err = self.file.save(p).err().map(|e| e.to_string());
        self.seen_mtime = std::fs::metadata(p).ok().and_then(|m| m.modified().ok());
        err
    }

    /// Another open floor shares `limits.json`: take its newer version before this floor edits
    /// or saves, so one floor never overwrites another's change (M5-R2).
    pub fn refresh(&mut self) {
        let Some(p) = &self.path else { return };
        let mt = std::fs::metadata(p).ok().and_then(|m| m.modified().ok());
        if mt.is_some() && mt != self.seen_mtime {
            if let Ok(f) = LimitsFile::load(p) {
                self.file = f;
            }
            self.seen_mtime = mt;
        }
    }
}

impl Floor {
    /// Save the shared `limits.json`; a failure is a `limits.save` warning, the app carries on.
    pub(crate) fn save_limits(&mut self) {
        if let Some(e) = self.limits.save() {
            self.fault("limits.save", None, format!("limits.json not saved: {e}"));
        }
    }

    pub(crate) fn limit_provider_key(name: &str) -> String {
        canonical(name)
    }

    fn usage_command_for(&self, provider: &str) -> String {
        let key = Self::limit_provider_key(provider);
        if let Some(cmd) = self
            .settings
            .provider_commands
            .get(&key)
            .or_else(|| self.settings.provider_commands.get(provider))
            .filter(|c| !c.trim().is_empty())
        {
            return cmd.clone();
        }
        if let Some(s) = self.cfg.provider_settings.get(&key) {
            if !s.command.trim().is_empty() {
                return s.command.clone();
            }
        }
        match key.as_str() {
            "antigravity" => "agy".into(),
            "cursor" => "cursor-agent".into(),
            "opencode-go" => "opencode".into(),
            _ => key,
        }
    }

    /// Feed Claude Code's `statusline` `rate_limits` into the limits store (F8.4a).
    pub(crate) fn on_statusline_limits(&mut self, windows: Vec<LimitWindowRecord>) {
        if windows.is_empty() {
            return;
        }
        let now = now_iso();
        let rec = self.limits.file.get_or_default("claude");
        // A status line arrives every few seconds: write and log only when a reading changed.
        let changed = rec.windows != windows
            || rec.status != LimitStatus::Ok
            || rec.source.as_deref() != Some("statusline");
        rec.status = LimitStatus::Ok;
        rec.windows = windows;
        rec.checked_at = Some(now);
        rec.source = Some("statusline".into());
        rec.error = None;
        self.limits.last_statusline_at = Some(Instant::now());
        if changed {
            self.save_limits();
            self.log(
                EventKind::Limit,
                None,
                json!({ "provider": "claude", "source": "statusline", "status": "ok" }),
            );
            self.enforce_limits();
        }
    }

    /// Trigger an out-of-band `/usage` poll for `provider` (never inside an agent terminal).
    pub(crate) fn refresh_limits(&mut self, provider: &str) {
        let key = Self::limit_provider_key(provider);
        if !supports_usage_limits(&key) {
            let cmd = self.usage_command_for(&key);
            let first = split_command(&cmd)
                .into_iter()
                .next()
                .unwrap_or_else(|| cmd.clone());
            let status = if resolve_program(&first).is_err() {
                LimitStatus::NotInstalled
            } else {
                LimitStatus::NotApplicable
            };
            let rec = self.limits.file.get_or_default(&key);
            rec.status = status;
            rec.checked_at = Some(now_iso());
            self.save_limits();
            return;
        }
        if self.limits.in_flight.contains_key(&key) {
            return;
        }
        let cmd = self.usage_command_for(&key);
        let rx = spawn_usage_poll(key.clone(), cmd);
        self.limits.last_poll_at.insert(key.clone(), Instant::now());
        self.limits.in_flight.insert(key, rx);
    }

    /// Called when an Antigravity agent finishes a turn: poll `/usage` at most once a minute.
    pub(crate) fn on_agy_turn_end(&mut self) {
        if !self.cfg.poll_limits {
            return;
        }
        let due = self
            .limits
            .last_poll_at
            .get("antigravity")
            .is_none_or(|t| t.elapsed() >= AGY_TURN_END_COOLDOWN);
        if due {
            self.refresh_limits("antigravity");
        }
    }

    /// Called when an OpenCode Go agent finishes a turn: poll `experimental.usage.limits` at
    /// most once a minute.
    pub(crate) fn on_opencode_go_turn_end(&mut self) {
        if !self.cfg.poll_limits {
            return;
        }
        let due = self
            .limits
            .last_poll_at
            .get("opencode-go")
            .is_none_or(|t| t.elapsed() >= AGY_TURN_END_COOLDOWN);
        if due {
            self.refresh_limits("opencode-go");
        }
    }

    /// Poll finished child processes, check stale readings, and enforce warn/pause thresholds.
    pub(crate) fn tick_limits(&mut self) {
        self.tick_limits_at(Utc::now(), Instant::now());
    }

    /// `tick_limits` with the clock passed in (tests).
    pub(crate) fn tick_limits_at(&mut self, now: DateTime<Utc>, at: Instant) {
        // 1. Drain finished child-process polls
        let keys: Vec<String> = self.limits.in_flight.keys().cloned().collect();
        let mut any_updated = false;
        for key in keys {
            let done = self
                .limits
                .in_flight
                .get(&key)
                .and_then(|rx| rx.try_recv().ok());
            let Some(outcome) = done else {
                continue;
            };
            self.limits.in_flight.remove(&key);
            self.apply_poll_outcome(&key, outcome);
            any_updated = true;
        }

        // 2. Check if any `limit` pause has passed `resets_at + 60s`. The stored reading is
        // then stale (its `resets_at` is past) and never pauses again; a fresh reading decides.
        let ids: Vec<String> = self.rts.keys().cloned().collect();
        for id in ids {
            let expired = self
                .rts
                .get(&id)
                .and_then(|rt| {
                    rt.queue
                        .pause_reasons
                        .iter()
                        .find(|r| r.reason == PauseKind::Limit)
                        .and_then(|r| r.until.as_deref())
                })
                .and_then(|iso| DateTime::parse_from_rfc3339(iso).ok())
                .is_some_and(|dt| (now - dt.with_timezone(&Utc)).num_seconds() >= 60);
            if expired {
                if self.resume_from_limit(&id, "the limit window reset", at) {
                    any_updated = true;
                }
                self.refresh_after_limit_expiry(&id);
            }
        }

        // 3. Automatic background polling when `cfg.poll_limits` is enabled
        if self.cfg.poll_limits {
            if !self.limits.startup_polled {
                self.limits.startup_polled = true;
                for p in ["claude", "antigravity", "opencode-go"] {
                    if self.has_non_archived_provider(p) {
                        self.refresh_limits(p);
                    }
                }
            }
            for p in ["antigravity", "opencode-go"] {
                if self.has_active_provider(p) {
                    let due = self
                        .limits
                        .last_poll_at
                        .get(p)
                        .is_none_or(|t| t.elapsed() >= AGY_ACTIVE_POLL_EVERY);
                    if due {
                        self.refresh_limits(p);
                    }
                }
            }
            for p in ["claude", "antigravity", "opencode-go"] {
                if self.has_active_provider(p) {
                    let stale = self
                        .limits
                        .file
                        .providers
                        .get(p)
                        .is_none_or(|r| r.is_stale(now));
                    let cooled_down = self
                        .limits
                        .last_poll_at
                        .get(p)
                        .is_none_or(|t| t.elapsed() >= AGY_ACTIVE_POLL_EVERY);
                    if stale && cooled_down {
                        self.refresh_limits(p);
                    }
                }
            }
        }

        if any_updated {
            self.enforce_limits_at(now, at);
        }
        self.retry_refused_starts(now);
        self.limit_check_tick(at);
    }

    /// Start again the agents whose start was refused by a limit, once the gate is open.
    fn retry_refused_starts(&mut self, now: DateTime<Utc>) {
        if self.limits.refused.is_empty() || !self.cfg.start_sessions {
            return;
        }
        let ids: Vec<String> = self.limits.refused.keys().cloned().collect();
        for id in ids {
            if self.teardowns.is_tearing_down(&id) {
                self.limits.refused.remove(&id);
                continue;
            }
            let rec = self.registry.get(&id).filter(|r| !r.archived).cloned();
            let alive = self.rts.get(&id).is_some_and(|r| r.alive());
            let Some(rec) = rec.filter(|_| !alive) else {
                self.limits.refused.remove(&id);
                continue;
            };
            if self.start_blocked_by_limit(&rec, now).is_none() {
                let boot = self.limits.refused.remove(&id).flatten();
                self.log(
                    EventKind::Limit,
                    Some(&id),
                    json!({ "level": "start-retry" }),
                );
                self.start_session(&id, boot);
            }
        }
    }

    /// Take the `limit` pause off an agent. Logs it and tells the lead once (not for the lead
    /// itself). `true` when a pause was there.
    pub(crate) fn resume_from_limit(&mut self, id: &str, why: &str, at: Instant) -> bool {
        if !self.pause_remove(id, PauseKind::Limit) {
            return false;
        }
        self.log(
            EventKind::Limit,
            Some(id),
            json!({ "level": "resume", "reason": why }),
        );
        if id != LEAD_ID && !self.is_limit_check_excluded(id) {
            let name = self
                .registry
                .get(id)
                .map_or_else(|| id.to_owned(), |a| a.name.clone());
            let told = self.note_limit_status(
                id,
                &format!("Agent {name} resumed after usage limit"),
                &format!("Agent `{id}` is no longer paused by its usage limit ({why})."),
                at,
            );
            if !told {
                self.limits.resume_unannounced.insert(id.to_owned());
            }
        }
        true
    }

    /// After a pause expired, ask the provider for a fresh reading (respecting the cooldown).
    fn refresh_after_limit_expiry(&mut self, id: &str) {
        if !self.cfg.poll_limits {
            return;
        }
        let Some(provider) = self
            .registry
            .get(id)
            .map(|a| Self::limit_provider_key(&a.provider))
        else {
            return;
        };
        let cooled_down = self
            .limits
            .last_poll_at
            .get(&provider)
            .is_none_or(|t| t.elapsed() >= AGY_TURN_END_COOLDOWN);
        if cooled_down {
            self.refresh_limits(&provider);
        }
    }

    fn send_limit_note(&mut self, subject: &str, body: &str) {
        #[cfg(test)]
        self.limits.sent_notes.push(subject.to_owned());
        self.send_app_note(LEAD_ID, subject, body);
    }

    /// Tell the lead about an agent's limit status (paused or resumed): at most one note per agent
    /// per 60 minutes, whatever its kind, so a pause that flaps never floods the lead.
    /// `true` when the note was sent.
    pub(crate) fn note_limit_status(
        &mut self,
        a_id: &str,
        subject: &str,
        text: &str,
        at: Instant,
    ) -> bool {
        if !note_is_due(self.limits.last_limit_note.get(a_id).copied(), at) {
            return false;
        }
        self.limits.last_limit_note.insert(a_id.to_owned(), at);
        self.limits.resume_unannounced.remove(a_id);
        self.send_limit_note(subject, text);
        true
    }

    fn note_limit_pause(&mut self, a_id: &str, a_name: &str, text: &str, at: Instant) {
        let _ = self.note_limit_status(
            a_id,
            &format!("Agent {a_name} paused by usage limit"),
            text,
            at,
        );
    }

    /// Whether `id` should be excluded from 5-minute limit-check wakes and new limit-status
    /// notes: missing or archived agents, and temps whose assigned cards are all `done`.
    pub(crate) fn is_limit_check_excluded(&self, id: &str) -> bool {
        if self.teardowns.is_tearing_down(id) {
            return true;
        }
        let Some(rec) = self.registry.get(id) else {
            return true;
        };
        if rec.archived {
            return true;
        }
        if !rec.is_temp {
            return false;
        }
        let loaded;
        let cards: &[am_core::board::Card] = if let Some(view) = &self.board.last_view {
            &view.cards
        } else if self.layout.tasks().exists() {
            let Ok(board) = am_core::board::Board::load(&self.layout) else {
                return false;
            };
            loaded = board;
            &loaded.cards
        } else {
            return false;
        };
        let mut has_assigned = false;
        for card in cards {
            if card.assignee.as_deref().map(str::trim) == Some(id) {
                if card.status != am_core::board::Status::Done {
                    return false;
                }
                has_assigned = true;
            }
        }
        has_assigned
    }

    /// Every 5 minutes wake the lead to check the agents' limits, but only while an agent is held
    /// by a usage limit. One message for all agents (not one per event).
    pub(crate) fn limit_check_tick(&mut self, at: Instant) {
        // A lead that is held by a limit itself would only pile the checks up in its paused queue.
        if self
            .rts
            .get(LEAD_ID)
            .is_some_and(|rt| rt.queue.has_pause(PauseKind::Limit))
        {
            return;
        }
        let due = self
            .limits
            .last_check
            .is_none_or(|t| at.saturating_duration_since(t) >= LIMIT_CHECK_EVERY);
        if !due {
            return;
        }
        self.limits.last_check = Some(at);
        let mut held: Vec<String> = self
            .rts
            .iter()
            .filter(|(id, rt)| {
                id.as_str() != LEAD_ID
                    && rt.queue.has_pause(PauseKind::Limit)
                    && !self.is_limit_check_excluded(id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        if held.is_empty() {
            // The last agent came back and its resume note was throttled: tell the lead once.
            if !self.limits.resume_unannounced.is_empty() {
                let candidates: Vec<String> = self.limits.resume_unannounced.drain().collect();
                let mut back: Vec<String> = candidates
                    .into_iter()
                    .filter(|id| !self.is_limit_check_excluded(id))
                    .collect();
                back.sort();
                if !back.is_empty() {
                    let subject = "Limit check: no agents held by usage limits".to_owned();
                    let body = format!(
                        "No agent is held by a usage limit any more. Resumed since the last note: {}.",
                        back.join(", ")
                    );
                    #[cfg(test)]
                    self.limits.sent_notes.push(subject.clone());
                    self.send_app_inform(LEAD_ID, &subject, &body);
                }
            }
            return;
        }
        held.sort();
        let subject = format!("Limit check: {} agent(s) held by usage limits", held.len());
        let body = format!(
            "Agents held by a usage limit: {}. See `limits` in fleet.json for the windows and reset times. This check repeats every 5 minutes while any agent is held.",
            held.join(", ")
        );
        #[cfg(test)]
        self.limits.sent_notes.push(subject.clone());
        self.send_app_inform(LEAD_ID, &subject, &body);
    }

    /// Why an agent may not start: its model's limit window is at or over the pause threshold,
    /// unless "Ignore limit" is on for that model. `None` = may start.
    pub(crate) fn start_blocked_by_limit(
        &self,
        rec: &am_core::registry::AgentRecord,
        now: DateTime<Utc>,
    ) -> Option<String> {
        let provider = Self::limit_provider_key(&rec.provider);
        let model = crate::skip::model_key(&rec.model, &self.default_model_for(&rec.provider));
        if self.cfg.ignore_limit.get(&provider, &model) {
            return None;
        }
        let p_rec = self.limits.file.providers.get(&provider)?;
        if p_rec.status != LimitStatus::Ok {
            return None;
        }
        // The user's "Resume anyway" holds until the reset.
        if p_rec
            .resume_override_until
            .as_deref()
            .and_then(|iso| DateTime::parse_from_rfc3339(iso).ok())
            .is_some_and(|dt| now < dt.with_timezone(&Utc))
        {
            return None;
        }
        let group = if provider == "antigravity" {
            agy_group_for_model(&model, &self.limits.file.agy_model_groups)
        } else {
            None
        };
        let mut live = p_rec.clone();
        live.windows.retain(|w| !window_is_stale(w, now));
        let win = live.fullest(group.as_deref())?;
        // While a sibling on this provider is held, a start needs the same margin below the
        // threshold that the held agent needs to resume (no running at 85-89% beside held ones).
        let sibling_held = self.registry.agents.iter().any(|a| {
            !a.archived
                && Self::limit_provider_key(&a.provider) == provider
                && self
                    .rts
                    .get(&a.id)
                    .is_some_and(|r| r.queue.has_pause(PauseKind::Limit))
        });
        let need = if sibling_held {
            resume_margin(p_rec.pause_pct)
        } else {
            0
        };
        if win.used_pct.saturating_add(need) < p_rec.pause_pct {
            return None;
        }
        Some(format!(
            "limit reached ({provider}): {} {}% (pause threshold {}%), {}",
            win.group.as_deref().unwrap_or(&win.window),
            win.used_pct,
            p_rec.pause_pct,
            reset_countdown(win.resets_at.as_deref(), now)
        ))
    }

    fn has_non_archived_provider(&self, provider: &str) -> bool {
        self.registry
            .agents
            .iter()
            .any(|a| !a.archived && Self::limit_provider_key(&a.provider) == provider)
    }

    fn has_active_provider(&self, provider: &str) -> bool {
        self.registry.agents.iter().any(|a| {
            !a.archived
                && Self::limit_provider_key(&a.provider) == provider
                && self
                    .rts
                    .get(&a.id)
                    .is_some_and(|r| r.state == AgentState::Active)
        })
    }

    fn apply_poll_outcome(&mut self, provider: &str, outcome: PollOutcome) {
        let now = now_iso();
        let rec = self.limits.file.get_or_default(provider);
        match outcome {
            PollOutcome::Ok { parsed, source } => {
                rec.status = LimitStatus::Ok;
                if parsed.plan.is_some() {
                    rec.plan = parsed.plan;
                }
                rec.windows = parsed.windows;
                rec.checked_at = Some(now);
                rec.source = Some(source.clone());
                rec.error = None;
                self.save_limits();
                self.log(
                    EventKind::Limit,
                    None,
                    json!({ "provider": provider, "source": source, "status": "ok" }),
                );
            }
            PollOutcome::Status(status, detail) => {
                rec.status = status;
                rec.checked_at = Some(now);
                rec.error = detail.clone();
                self.save_limits();
                self.log(
                    EventKind::Limit,
                    None,
                    json!({ "provider": provider, "status": status.as_str(), "detail": detail }),
                );
            }
            PollOutcome::Error(err) => {
                // Keep last good windows if we had a reading; otherwise mark Error (F8.4e).
                if rec.windows.is_empty() {
                    rec.status = LimitStatus::Error;
                }
                rec.error = Some(err.clone());
                self.save_limits();
                self.log(
                    EventKind::Limit,
                    None,
                    json!({ "provider": provider, "status": "error", "error": err }),
                );
            }
        }
    }

    /// M5-B05 (F8.4d): warn at `warn_pct` (default 80%), pause agents on that provider at
    /// `pause_pct` (default 90%) after their running turn ends, and clear when below `pause_pct`.
    pub(crate) fn enforce_limits(&mut self) {
        self.enforce_limits_at(Utc::now(), Instant::now());
    }

    /// `enforce_limits` with the clock passed in (tests). A window whose `resets_at` is already
    /// past is stale: it is ignored until a fresh reading replaces it.
    pub(crate) fn enforce_limits_at(&mut self, now: DateTime<Utc>, at: Instant) {
        let custom_groups = self.limits.file.agy_model_groups.clone();
        let providers: Vec<_> = self.limits.file.providers.values().cloned().collect();

        for mut p_rec in providers {
            if p_rec.status != LimitStatus::Ok {
                continue;
            }
            p_rec.windows.retain(|w| !window_is_stale(w, now));
            // Clear override if reset time has passed or all windows dropped below pause_pct
            let all_below = p_rec.windows.iter().all(|w| w.used_pct < p_rec.pause_pct);
            let override_expired = p_rec
                .resume_override_until
                .as_deref()
                .and_then(|iso| DateTime::parse_from_rfc3339(iso).ok())
                .is_some_and(|dt| now >= dt.with_timezone(&Utc));
            if all_below || override_expired {
                if let Some(mut_rec) = self.limits.file.providers.get_mut(&p_rec.provider) {
                    if mut_rec.resume_override_until.is_some() {
                        mut_rec.resume_override_until = None;
                        self.save_limits();
                    }
                }
            }
            let overridden = self
                .limits
                .file
                .providers
                .get(&p_rec.provider)
                .is_some_and(|r| r.resume_override_until.is_some());

            let agents: Vec<_> = self
                .registry
                .agents
                .iter()
                .filter(|a| {
                    !a.archived
                        && !self.teardowns.is_tearing_down(&a.id)
                        && Self::limit_provider_key(&a.provider) == p_rec.provider
                })
                .cloned()
                .collect();

            for a in agents {
                let model = self
                    .rts
                    .get(&a.id)
                    .and_then(|r| r.model_seen.as_deref())
                    .unwrap_or(&a.model);
                let group = if p_rec.provider == "antigravity" {
                    agy_group_for_model(model, &custom_groups)
                } else {
                    None
                };
                // "Ignore limit" for this model: never paused or noted, a held one is released.
                // The start gate and the Providers screen use the record's model; the CLI may report
                // another id (alias, `[1m]`, empty default). On if either key has it on.
                let default_model = self.default_model_for(&a.provider);
                let ignore_key = crate::skip::model_key(model, &default_model);
                let rec_key = crate::skip::model_key(&a.model, &default_model);
                if self.cfg.ignore_limit.get(&p_rec.provider, &ignore_key)
                    || self.cfg.ignore_limit.get(&p_rec.provider, &rec_key)
                {
                    self.resume_from_limit(&a.id, "Ignore limit is on for its model", at);
                    continue;
                }
                let Some(win) = p_rec.fullest(group.as_deref()).cloned() else {
                    continue;
                };
                if win.used_pct >= p_rec.warn_pct {
                    let wkey = (
                        p_rec.provider.clone(),
                        format!(
                            "{}:{}:{}",
                            win.group.as_deref().unwrap_or(""),
                            win.window,
                            win.resets_at.as_deref().unwrap_or("")
                        ),
                    );
                    if self.limits.warned_windows.insert(wkey) {
                        self.log(
                            EventKind::Limit,
                            Some(&a.id),
                            json!({
                                "provider": p_rec.provider,
                                "level": "warn",
                                "group": win.group,
                                "window": win.window,
                                "usedPct": win.used_pct,
                                "warnPct": p_rec.warn_pct,
                                "resetsAt": win.resets_at,
                            }),
                        );
                    }
                }
                if win.used_pct >= p_rec.pause_pct && !overridden {
                    let is_idle = self
                        .rts
                        .get(&a.id)
                        .map(|r| r.state)
                        .unwrap_or(AgentState::Idle)
                        == AgentState::Idle;
                    let already_paused = self
                        .rts
                        .get(&a.id)
                        .is_some_and(|r| r.queue.has_pause(PauseKind::Limit));
                    if is_idle && !already_paused {
                        let scope = win.group.as_deref().unwrap_or(&win.window);
                        let detail = format!(
                            "{} {} at {}% (pause threshold {}%)",
                            p_rec.provider, scope, win.used_pct, p_rec.pause_pct
                        );
                        self.pause_add(
                            &a.id,
                            PauseKind::Limit,
                            Some(detail.clone()),
                            win.resets_at.clone(),
                        );
                        self.limits.resume_unannounced.remove(&a.id);
                        self.log(
                            EventKind::Limit,
                            Some(&a.id),
                            json!({
                                "provider": p_rec.provider,
                                "level": "pause",
                                "group": win.group,
                                "window": win.window,
                                "usedPct": win.used_pct,
                                "pausePct": p_rec.pause_pct,
                                "resetsAt": win.resets_at,
                            }),
                        );
                    }
                    if (is_idle || already_paused)
                        && a.id != LEAD_ID
                        && !self.is_limit_check_excluded(&a.id)
                    {
                        let scope = win.group.as_deref().unwrap_or(&win.window);
                        let text = format!(
                            "Agent `{}` ({}) reached {}% of its `{}` usage limit ({}). Its queue is paused (`limit`).",
                            a.id,
                            p_rec.provider,
                            win.used_pct,
                            scope,
                            reset_countdown(win.resets_at.as_deref(), now)
                        );
                        self.note_limit_pause(&a.id, &a.name, &text, at);
                    }
                } else if win.used_pct.saturating_add(resume_margin(p_rec.pause_pct))
                    < p_rec.pause_pct
                {
                    self.resume_from_limit(&a.id, "usage is below the pause threshold", at);
                }
            }
        }
    }

    /// Whether a provider's reading is stale: older than 15 minutes while an agent on that
    /// provider is active (F8.4f).
    pub(crate) fn is_provider_limit_stale(&self, provider: &str, now: DateTime<Utc>) -> bool {
        let key = Self::limit_provider_key(provider);
        self.has_active_provider(&key)
            && self
                .limits
                .file
                .providers
                .get(&key)
                .and_then(|r| r.read_ago_secs(now))
                .is_some_and(|s| s > STALE_SECS)
    }
}

/// A held agent resumes only when usage is this many points under the pause threshold, so
/// readings that wobble around it (status line vs `/usage`) never pause and resume in turn.
pub(crate) const RESUME_MARGIN_PCT: u8 = 5;

/// The hysteresis margin, clamped so a low pause threshold can still be resumed by usage.
pub(crate) fn resume_margin(pause_pct: u8) -> u8 {
    RESUME_MARGIN_PCT.min(pause_pct / 2)
}
/// The least time between two limit-status notes to the lead about one agent.
pub(crate) const LIMIT_NOTE_EVERY: Duration = Duration::from_secs(60 * 60);
/// How often the lead is woken to check the agents' limits (while an agent is held).
pub(crate) const LIMIT_CHECK_EVERY: Duration = Duration::from_secs(5 * 60);

/// Whether a limit-status note may go to the lead now (once per agent per 60 minutes).
pub(crate) fn note_is_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) >= LIMIT_NOTE_EVERY)
}

/// A window whose reset time is past: its reading belongs to a window that no longer exists.
pub(crate) fn window_is_stale(w: &LimitWindowRecord, now: DateTime<Utc>) -> bool {
    w.resets_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .is_some_and(|dt| dt.with_timezone(&Utc) <= now)
}

/// "resets at 2026-11-20T20:00Z (in 3h 12m)", or "reset time unknown".
pub(crate) fn reset_countdown(resets_at: Option<&str>, now: DateTime<Utc>) -> String {
    let Some(dt) = resets_at
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
    else {
        return "reset time unknown".into();
    };
    let secs = (dt - now).num_seconds();
    let when = dt.format("%Y-%m-%dT%H:%MZ");
    if secs <= 0 {
        return format!("resets at {when} (already passed)");
    }
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3_600, secs % 3_600 / 60);
    let left = if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m")
    } else {
        "<1m".into()
    };
    format!("resets at {when} (in {left})")
}

fn spawn_usage_poll(provider: String, command: String) -> Receiver<PollOutcome> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name(format!("am-usage-{provider}"))
        .spawn(move || {
            let outcome = run_usage_command(&provider, &command);
            // harmless: the receiver is gone, so nobody is waiting for it
            let _ = tx.send(outcome);
        })
        .ok();
    rx
}

fn run_usage_command(provider: &str, command: &str) -> PollOutcome {
    let mut parts = split_command(command);
    if parts.is_empty() {
        return PollOutcome::Status(LimitStatus::NotInstalled, None);
    }
    let first = parts.remove(0);
    let (program, mut args) = match resolve_program(&first) {
        Ok(p) => p,
        Err(_) => return PollOutcome::Status(LimitStatus::NotInstalled, None),
    };
    args.extend(parts);
    if provider == "opencode-go" {
        return run_opencode_go_usage(&program, &args);
    }
    args.extend([
        "-p".into(),
        "/usage".into(),
        "--output-format".into(),
        "json".into(),
    ]);

    let mut cmd = Command::new(&program);
    cmd.args(&args).stdin(std::process::Stdio::null());
    crate::hide_console(&mut cmd);
    for k in env_to_remove(false) {
        cmd.env_remove(k);
    }
    // Run in a job with a time limit: a hung grandchild cannot keep the poll or its pipes alive
    // (M2-R6).
    let out = match crate::provider_login::run_captured(cmd, POLL_TIMEOUT) {
        Ok(o) if o.timed_out => {
            return PollOutcome::Error("/usage poll timed out after 20s".into());
        }
        Ok(o) => o,
        Err(e) => return PollOutcome::Error(format!("cannot spawn {program}: {e}")),
    };
    let stdout = out.stdout.trim().to_owned();
    let stderr = out.stderr.trim().to_owned();
    let combined_lower = format!("{stdout}\n{stderr}").to_ascii_lowercase();

    let parsed = if provider == "antigravity" {
        parse_agy_usage_json(&stdout)
    } else {
        parse_claude_usage_json(&stdout, Utc::now())
    };
    match parsed {
        Ok(p) => PollOutcome::Ok {
            parsed: p,
            source: "/usage".into(),
        },
        Err(err) => {
            if combined_lower.contains("not logged in")
                || combined_lower.contains("please sign in")
                || combined_lower.contains("login required")
            {
                PollOutcome::Status(LimitStatus::NotLoggedIn, Some(err))
            } else {
                PollOutcome::Error(err)
            }
        }
    }
}

fn run_opencode_go_once(
    program: &str,
    base_args: &[String],
    extra: &[&str],
) -> Result<crate::provider_login::Captured, String> {
    let mut cmd = Command::new(program);
    cmd.args(base_args)
        .args(extra)
        .stdin(std::process::Stdio::null());
    crate::hide_console(&mut cmd);
    for k in env_to_remove(false) {
        cmd.env_remove(k);
    }
    crate::provider_login::run_captured(cmd, POLL_TIMEOUT)
}

fn run_opencode_go_usage(program: &str, base_args: &[String]) -> PollOutcome {
    // Try daemon-backed `api` first (~0.57s); fall back to `--standalone` if no service is up.
    if let Ok(out) = run_opencode_go_once(program, base_args, &["api", "experimental.usage.limits"])
    {
        if !out.timed_out && out.ok {
            let outcome = eval_opencode_go_output(&out.stdout, &out.stderr);
            if !matches!(outcome, PollOutcome::Error(_)) {
                return outcome;
            }
        }
    }
    match run_opencode_go_once(
        program,
        base_args,
        &["--standalone", "api", "experimental.usage.limits"],
    ) {
        Ok(o) if o.timed_out => {
            PollOutcome::Error("experimental.usage.limits poll timed out after 20s".into())
        }
        Ok(o) => eval_opencode_go_output(&o.stdout, &o.stderr),
        Err(e) => PollOutcome::Error(format!("cannot spawn {program}: {e}")),
    }
}

pub(crate) fn eval_opencode_go_output(stdout: &str, stderr: &str) -> PollOutcome {
    let stdout = stdout.trim();
    let stderr = stderr.trim();
    let combined_lower = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    match parse_opencode_go_usage_json(stdout) {
        Ok(OpenCodeLimitsResult::Ok(parsed)) => PollOutcome::Ok {
            parsed,
            source: "/api/experimental/usage/limits".into(),
        },
        Ok(OpenCodeLimitsResult::NotLoggedIn) => PollOutcome::Status(
            LimitStatus::NotLoggedIn,
            Some("not signed in to OpenCode Console".into()),
        ),
        Ok(OpenCodeLimitsResult::NoGoPlan) => PollOutcome::Status(
            LimitStatus::NotApplicable,
            Some("signed in to OpenCode Console, no OpenCode Go allowance".into()),
        ),
        Err(err) => {
            if combined_lower.contains("not logged in")
                || combined_lower.contains("not signed in")
                || combined_lower.contains("please sign in")
                || combined_lower.contains("login required")
            {
                PollOutcome::Status(LimitStatus::NotLoggedIn, Some(err))
            } else {
                PollOutcome::Error(err)
            }
        }
    }
}

#[cfg(test)]
mod shared_state_tests {
    use super::*;

    /// Two floors share one `limits.json`: a change saved by one is seen by the other before it
    /// edits (M5-R2).
    #[test]
    fn a_second_state_takes_the_first_ones_saved_change() {
        let dir = std::env::temp_dir().join(format!("am-lim-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("limits.json");
        let mut a = LimitsState::load(Some(path.clone()));
        let _ = a.save();
        let mut b = LimitsState::load(Some(path.clone()));
        a.file.get_or_default("claude").warn_pct = 61;
        std::thread::sleep(Duration::from_millis(30));
        let _ = a.save();
        assert_ne!(b.file.get_or_default("claude").warn_pct, 61);
        b.refresh();
        assert_eq!(b.file.get_or_default("claude").warn_pct, 61);
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opencode_go_eval_maps_ok_not_logged_in_and_no_go_plan() {
        let sample = r#"{"location":{"directory":"C:\\Users\\Luthfi"},"data":{"workspace":{"id":"org_1","name":"Personal","usageURL":"https://opencode.ai/console/org_1/activity/overview"},"go":{"rolling":{"percent":13,"limited":false,"resetsAt":1795159327000},"weekly":{"percent":6,"limited":false,"resetsAt":1795392000000},"monthly":{"percent":3,"limited":false,"resetsAt":1797699337000}},"budgets":[]}}"#;
        match eval_opencode_go_output(sample, "") {
            PollOutcome::Ok { parsed, source } => {
                assert_eq!(source, "/api/experimental/usage/limits");
                assert_eq!(parsed.plan.as_deref(), Some("OpenCode Go (Personal)"));
                assert_eq!(parsed.windows.len(), 3);
                assert_eq!(parsed.windows[0].window, "5h");
                assert_eq!(parsed.windows[0].used_pct, 13);
            }
            _ => panic!("expected Ok"),
        }
        assert!(matches!(
            eval_opencode_go_output(r#"{"data":null}"#, ""),
            PollOutcome::Status(LimitStatus::NotLoggedIn, _)
        ));
        assert!(matches!(
            eval_opencode_go_output(r#"{"data":{"workspace":{"id":"org_1"},"budgets":[]}}"#, ""),
            PollOutcome::Status(LimitStatus::NotApplicable, _)
        ));
        assert!(matches!(
            eval_opencode_go_output("", "ECONNREFUSED"),
            PollOutcome::Error(_)
        ));
    }
}
