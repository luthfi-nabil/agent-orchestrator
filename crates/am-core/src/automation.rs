//! Automations (milestone 8, plan-m8.md sections 1.2 to 1.4): missions, webhooks, the store, the
//! read-only floor copy, validation, limits and the pure time rules.
//!
//! The store lives outside the floor (`%APPDATA%\AgentMonitor\automations\<floor key>.json`), so no
//! agent can edit it. Times are ISO 8601 strings in the file; the time rules take a clock value so
//! tests can move it.

use crate::error::{Error, Result};
use crate::fsutil::{atomic_write_json, read_json};
use crate::layout::LEAD_ID;
use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub const SCHEMA: u32 = 1;
pub const MAX_MISSIONS: usize = 20;
pub const MAX_WEBHOOKS: usize = 20;
/// Newest runs or calls kept per automation.
pub const HISTORY_KEEP: usize = 20;
pub const MIN_INTERVAL_MINUTES: u32 = 15;
pub const MAX_INTERVAL_MINUTES: u32 = 10_080;
/// A due time noticed later than this is "late" (setting `lateGraceSecs`).
pub const DEFAULT_LATE_GRACE_SECS: u64 = 300;
pub const DEFAULT_WEBHOOK_PORT: u16 = 4319;
/// Refused entries are kept this long, then removed.
pub const REFUSED_KEEP_DAYS: i64 = 7;
pub const MAX_LABEL: usize = 80;
pub const MAX_TEXT: usize = 4000;
pub const MAX_DESCRIPTION: usize = 500;

pub fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

pub fn fmt_time(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

// ---------------------------------------------------------------------------------- schedule

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Schedule {
    /// Every `every_minutes` minutes, 15 to 10 080.
    #[serde(rename_all = "camelCase")]
    Interval { every_minutes: u32 },
    /// On the listed days (0 = Sunday) at `minute` of the day (540 = 09:00), on this PC's clock.
    #[serde(rename_all = "camelCase")]
    Weekly { days: Vec<u8>, minute: u32 },
}

impl Schedule {
    pub fn validate(&self) -> Result<()> {
        match self {
            Schedule::Interval { every_minutes } => {
                if !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(every_minutes) {
                    return Err(Error::Invalid(format!(
                        "an interval must be {MIN_INTERVAL_MINUTES} to {MAX_INTERVAL_MINUTES} minutes (15 minutes to 7 days)"
                    )));
                }
            }
            Schedule::Weekly { days, minute } => {
                if days.is_empty() {
                    return Err(Error::Invalid(
                        "a weekly schedule needs at least one day".into(),
                    ));
                }
                if days.iter().any(|d| *d > 6) {
                    return Err(Error::Invalid("days are 0 (Sunday) to 6 (Saturday)".into()));
                }
                if *minute >= 1440 {
                    return Err(Error::Invalid("minute of the day is 0 to 1439".into()));
                }
            }
        }
        Ok(())
    }

    /// Days sorted and without repeats.
    pub fn normalized(mut self) -> Self {
        if let Schedule::Weekly { days, .. } = &mut self {
            days.sort_unstable();
            days.dedup();
        }
        self
    }

    /// Longest gap between two runs, used to spot a clock set back.
    pub fn max_gap(&self) -> Duration {
        match self {
            Schedule::Interval { every_minutes } => Duration::minutes(i64::from(*every_minutes)),
            Schedule::Weekly { .. } => Duration::days(7),
        }
    }

    /// Short words for a row: "every 12 hours", "Mon, Tue at 09:00".
    pub fn describe(&self) -> String {
        match self {
            Schedule::Interval { every_minutes: m } => {
                if m % 1440 == 0 {
                    let d = m / 1440;
                    format!("every {d} day{}", if d == 1 { "" } else { "s" })
                } else if m % 60 == 0 {
                    let h = m / 60;
                    format!("every {h} hour{}", if h == 1 { "" } else { "s" })
                } else {
                    format!("every {m} minutes")
                }
            }
            Schedule::Weekly { days, minute } => {
                const N: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
                let d: Vec<&str> = days
                    .iter()
                    .filter_map(|d| N.get(*d as usize).copied())
                    .collect();
                format!("{} at {:02}:{:02}", d.join(", "), minute / 60, minute % 60)
            }
        }
    }
}

/// The first run time strictly after `after`. Interval: `after` plus the interval. Weekly: the
/// next listed day at the listed minute in the clock's own time zone (pass `Local` in the app, a
/// fixed offset in tests). A local time that does not exist (daylight saving gap) is skipped.
pub fn next_due<Tz: TimeZone>(schedule: &Schedule, after: DateTime<Tz>) -> DateTime<Tz> {
    match schedule {
        Schedule::Interval { every_minutes } => {
            after + Duration::minutes(i64::from(*every_minutes))
        }
        Schedule::Weekly { days, minute } => {
            let tz = after.timezone();
            let start: NaiveDate = after.date_naive();
            for add in 0..=14i64 {
                let Some(date) = start.checked_add_signed(Duration::days(add)) else {
                    break;
                };
                let wd = date.weekday().num_days_from_sunday() as u8;
                if !days.contains(&wd) {
                    continue;
                }
                let Some(naive) = date.and_hms_opt(minute / 60, minute % 60, 0) else {
                    continue;
                };
                if let Some(t) = tz.from_local_datetime(&naive).earliest() {
                    if t > after {
                        return t;
                    }
                }
            }
            // No valid day listed (validation prevents this): a week from now.
            after + Duration::days(7)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timing {
    NotDue,
    OnTime,
    Late,
}

/// `now` against a due time: not yet, within the grace (on time) or later (late).
pub fn classify<Tz: TimeZone>(now: &DateTime<Tz>, due: &DateTime<Tz>, grace_secs: u64) -> Timing {
    if now < due {
        return Timing::NotDue;
    }
    let late = now.clone().signed_duration_since(due.clone());
    if late > Duration::seconds(grace_secs as i64) {
        Timing::Late
    } else {
        Timing::OnTime
    }
}

/// Runs that came due from `due` up to and including `now` (at least 1 when `now >= due`, capped).
pub fn missed_count<Tz: TimeZone>(
    schedule: &Schedule,
    due: &DateTime<Tz>,
    now: &DateTime<Tz>,
) -> u32 {
    if now < due {
        return 0;
    }
    let mut n = 1u32;
    let mut t = next_due(schedule, due.clone());
    while &t <= now && n < 1000 {
        n += 1;
        t = next_due(schedule, t);
    }
    n
}

/// A stored due time that lies further ahead than one gap of the schedule means the clock was set
/// back since it was written (risk R7): recompute it from `now`. `None` when it is fine.
pub fn repair_due<Tz: TimeZone>(
    schedule: &Schedule,
    due: &DateTime<Tz>,
    now: &DateTime<Tz>,
) -> Option<DateTime<Tz>> {
    let limit = now.clone() + schedule.max_gap() + Duration::minutes(1);
    if due > &limit {
        Some(next_due(schedule, now.clone()))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------------- shared

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Approval {
    #[default]
    Approved,
    /// Not live; a question is open in Ask me.
    Waiting,
    /// Kept 7 days for the record, then removed.
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunOutcome {
    #[default]
    Queued,
    SkippedPreviousQueued,
    SkippedByUser,
    Failed,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    pub at: String,
    pub outcome: RunOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Queue item id (or temp request) the run produced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub due_at: String,
    pub missed: u32,
}

/// Who an automation delivers to: an agent id, `lead` or `temp`. Empty means `lead`.
pub fn validate_target(to: &str) -> Result<String> {
    let t = to.trim();
    if t.is_empty() {
        return Ok(LEAD_ID.to_owned());
    }
    let ok = t.len() <= 64
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !ok {
        return Err(Error::Invalid(format!(
            "target \"{t}\" is not an agent id, lead or temp"
        )));
    }
    Ok(t.to_owned())
}

pub fn is_temp_target(to: &str) -> bool {
    to == "temp"
}

fn check_text(what: &str, s: &str, max: usize, required: bool) -> Result<String> {
    let t = s.trim();
    if required && t.is_empty() {
        return Err(Error::Invalid(format!("{what} is empty")));
    }
    if t.chars().count() > max {
        return Err(Error::Invalid(format!(
            "{what} is longer than {max} characters"
        )));
    }
    Ok(t.to_owned())
}

fn yes() -> bool {
    true
}
fn lead_str() -> String {
    LEAD_ID.to_owned()
}

// ---------------------------------------------------------------------------------- mission

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mission {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub to: String,
    pub body: String,
    pub schedule: Schedule,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub approval: Approval,
    #[serde(default = "lead_str")]
    pub created_by: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub next_due_at: String,
    #[serde(default)]
    pub pending: Option<Pending>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<RunRecord>,
    #[serde(default)]
    pub runs: Vec<RunRecord>,
    /// When the entry was refused (for the 7 day removal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_at: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What a caller gives to add a mission (the screen or a connection request).
#[derive(Debug, Clone, PartialEq)]
pub struct MissionDraft {
    pub label: String,
    pub to: String,
    pub body: String,
    pub schedule: Schedule,
    pub enabled: bool,
}

impl MissionDraft {
    pub fn validate(&self) -> Result<MissionDraft> {
        let schedule = self.schedule.clone().normalized();
        schedule.validate()?;
        Ok(MissionDraft {
            label: check_text("label", &self.label, MAX_LABEL, true)?,
            to: validate_target(&self.to)?,
            body: check_text("text", &self.body, MAX_TEXT, true)?,
            schedule,
            enabled: self.enabled,
        })
    }
}

/// Fields to change on a mission; `None` leaves a field alone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MissionPatch {
    pub label: Option<String>,
    pub to: Option<String>,
    pub body: Option<String>,
    pub schedule: Option<Schedule>,
    pub enabled: Option<bool>,
}

impl MissionPatch {
    /// Plan 1.5: an edit that changes target, text, schedule or switches on needs the user's yes
    /// under "Ask me first"; a rename or switching off does not.
    pub fn needs_approval(&self, current: &Mission) -> bool {
        self.to.as_deref().is_some_and(|t| t != current.to)
            || self.body.as_deref().is_some_and(|b| b != current.body)
            || self
                .schedule
                .as_ref()
                .is_some_and(|s| s != &current.schedule)
            || (self.enabled == Some(true) && !current.enabled)
    }
    pub fn is_empty(&self) -> bool {
        *self == MissionPatch::default()
    }
}

impl Mission {
    pub fn is_live(&self) -> bool {
        self.enabled && self.approval == Approval::Approved
    }

    /// Apply a patch. The due time is recomputed when the schedule changed or the mission was
    /// switched on (`now` is the clock). Nothing changes when a field is invalid.
    pub fn apply<Tz: TimeZone>(&mut self, patch: &MissionPatch, now: DateTime<Tz>) -> Result<()> {
        let mut m = self.clone();
        if let Some(l) = &patch.label {
            m.label = check_text("label", l, MAX_LABEL, true)?;
        }
        if let Some(t) = &patch.to {
            m.to = validate_target(t)?;
        }
        if let Some(b) = &patch.body {
            m.body = check_text("text", b, MAX_TEXT, true)?;
        }
        let mut reschedule = false;
        if let Some(s) = &patch.schedule {
            let s = s.clone().normalized();
            s.validate()?;
            reschedule = s != m.schedule;
            m.schedule = s;
        }
        if let Some(e) = patch.enabled {
            reschedule |= e && !m.enabled;
            m.enabled = e;
            if !e {
                m.pending = None;
            }
        }
        if reschedule {
            m.next_due_at = fmt_time(next_due(&m.schedule, now).with_timezone(&Utc));
            m.pending = None;
        }
        *self = m;
        Ok(())
    }

    pub fn push_run(&mut self, rec: RunRecord) {
        self.last_run = Some(rec.clone());
        self.runs.insert(0, rec);
        self.runs.truncate(HISTORY_KEEP);
    }
}

// ---------------------------------------------------------------------------------- webhook

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WebhookAuth {
    #[default]
    Bearer,
    Header,
    Hmac,
}

impl WebhookAuth {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "bearer" => Some(Self::Bearer),
            "header" => Some(Self::Header),
            "hmac" => Some(Self::Hmac),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CallOutcome {
    #[default]
    Accepted,
    Held,
    DroppedByUser,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallRecord {
    pub at: String,
    pub outcome: CallOutcome,
    /// Reason for `rejected`: auth, rate, size, disabled, stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Webhook {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub to: String,
    pub prompt: String,
    #[serde(default)]
    pub auth: WebhookAuth,
    #[serde(default)]
    pub hold: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub approval: Approval,
    #[serde(default = "lead_str")]
    pub created_by: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_call: Option<CallRecord>,
    #[serde(default)]
    pub calls: Vec<CallRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_at: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WebhookDraft {
    pub name: String,
    pub description: String,
    pub to: String,
    pub prompt: String,
    pub auth: WebhookAuth,
    pub hold: bool,
    pub enabled: bool,
}

impl WebhookDraft {
    pub fn validate(&self) -> Result<WebhookDraft> {
        Ok(WebhookDraft {
            name: check_text("name", &self.name, MAX_LABEL, true)?,
            description: check_text("description", &self.description, MAX_DESCRIPTION, false)?,
            to: validate_target(&self.to)?,
            prompt: check_text("prompt", &self.prompt, MAX_TEXT, true)?,
            auth: self.auth,
            hold: self.hold,
            enabled: self.enabled,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct WebhookPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub to: Option<String>,
    pub prompt: Option<String>,
    pub auth: Option<WebhookAuth>,
    pub hold: Option<bool>,
    pub enabled: Option<bool>,
}

impl WebhookPatch {
    /// Plan 1.5: target, prompt, auth, `hold` to off or `enabled` to on need approval.
    pub fn needs_approval(&self, current: &Webhook) -> bool {
        self.to.as_deref().is_some_and(|t| t != current.to)
            || self.prompt.as_deref().is_some_and(|p| p != current.prompt)
            || self.auth.is_some_and(|a| a != current.auth)
            || (self.hold == Some(false) && current.hold)
            || (self.enabled == Some(true) && !current.enabled)
    }
    pub fn is_empty(&self) -> bool {
        *self == WebhookPatch::default()
    }
}

impl Webhook {
    pub fn is_live(&self) -> bool {
        self.enabled && self.approval == Approval::Approved
    }

    pub fn apply(&mut self, patch: &WebhookPatch) -> Result<()> {
        let mut w = self.clone();
        if let Some(v) = &patch.name {
            w.name = check_text("name", v, MAX_LABEL, true)?;
        }
        if let Some(v) = &patch.description {
            w.description = check_text("description", v, MAX_DESCRIPTION, false)?;
        }
        if let Some(v) = &patch.to {
            w.to = validate_target(v)?;
        }
        if let Some(v) = &patch.prompt {
            w.prompt = check_text("prompt", v, MAX_TEXT, true)?;
        }
        if let Some(v) = patch.auth {
            w.auth = v;
        }
        if let Some(v) = patch.hold {
            w.hold = v;
        }
        if let Some(v) = patch.enabled {
            w.enabled = v;
        }
        *self = w;
        Ok(())
    }

    pub fn push_call(&mut self, rec: CallRecord) {
        self.last_call = Some(rec.clone());
        self.calls.insert(0, rec);
        self.calls.truncate(HISTORY_KEEP);
    }

    /// `http://127.0.0.1:<port>/hook/<id>`
    pub fn url(&self, port: u16) -> String {
        format!("http://127.0.0.1:{port}/hook/{}", self.id)
    }
}

// ---------------------------------------------------------------------------------- store

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationStore {
    #[serde(default = "schema_one")]
    pub schema: u32,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub missions: Vec<Mission>,
    #[serde(default)]
    pub webhooks: Vec<Webhook>,
}

fn schema_one() -> u32 {
    SCHEMA
}

impl AutomationStore {
    pub fn new(folder: &str) -> Self {
        Self {
            schema: SCHEMA,
            folder: folder.to_owned(),
            missions: vec![],
            webhooks: vec![],
        }
    }

    /// A missing file is an empty store; an unreadable one is an error (never silently reset).
    pub fn load(path: &Path, folder: &str) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::new(folder));
        }
        let mut s: Self = read_json(path)?;
        if s.folder.is_empty() {
            s.folder = folder.to_owned();
        }
        Ok(s)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        atomic_write_json(path, self)
    }

    pub fn mission(&self, id: &str) -> Option<&Mission> {
        self.missions.iter().find(|m| m.id == id)
    }
    pub fn mission_mut(&mut self, id: &str) -> Option<&mut Mission> {
        self.missions.iter_mut().find(|m| m.id == id)
    }
    pub fn webhook(&self, id: &str) -> Option<&Webhook> {
        self.webhooks.iter().find(|w| w.id == id)
    }
    pub fn webhook_mut(&mut self, id: &str) -> Option<&mut Webhook> {
        self.webhooks.iter_mut().find(|w| w.id == id)
    }

    /// Entries that count against the 20 caps: everything except refused ones.
    pub fn mission_count(&self) -> usize {
        self.missions
            .iter()
            .filter(|m| m.approval != Approval::Refused)
            .count()
    }
    pub fn webhook_count(&self) -> usize {
        self.webhooks
            .iter()
            .filter(|w| w.approval != Approval::Refused)
            .count()
    }

    /// Add a mission. The due time is the first run after `now`. `created_by` is `lead` or `user`.
    pub fn add_mission<Tz: TimeZone>(
        &mut self,
        draft: &MissionDraft,
        approval: Approval,
        created_by: &str,
        now: DateTime<Tz>,
    ) -> Result<String> {
        let d = draft.validate()?;
        if self.mission_count() >= MAX_MISSIONS {
            return Err(Error::Invalid(format!(
                "at most {MAX_MISSIONS} missions per folder"
            )));
        }
        let id = loop {
            let id = format!("m_{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
            if self.mission(&id).is_none() {
                break id;
            }
        };
        let due = next_due(&d.schedule, now.clone());
        self.missions.push(Mission {
            id: id.clone(),
            label: d.label,
            to: d.to,
            body: d.body,
            schedule: d.schedule,
            enabled: d.enabled,
            approval,
            created_by: created_by.to_owned(),
            created_at: fmt_time(now.with_timezone(&Utc)),
            next_due_at: fmt_time(due.with_timezone(&Utc)),
            pending: None,
            last_run: None,
            runs: vec![],
            refused_at: None,
            extra: Map::new(),
        });
        Ok(id)
    }

    pub fn add_webhook<Tz: TimeZone>(
        &mut self,
        draft: &WebhookDraft,
        approval: Approval,
        created_by: &str,
        now: DateTime<Tz>,
    ) -> Result<String> {
        let d = draft.validate()?;
        if self.webhook_count() >= MAX_WEBHOOKS {
            return Err(Error::Invalid(format!(
                "at most {MAX_WEBHOOKS} webhooks per folder"
            )));
        }
        let id = loop {
            let id = format!("wh_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
            if self.webhook(&id).is_none() {
                break id;
            }
        };
        self.webhooks.push(Webhook {
            id: id.clone(),
            name: d.name,
            description: d.description,
            to: d.to,
            prompt: d.prompt,
            auth: d.auth,
            hold: d.hold,
            enabled: d.enabled,
            approval,
            created_by: created_by.to_owned(),
            created_at: fmt_time(now.with_timezone(&Utc)),
            last_call: None,
            calls: vec![],
            refused_at: None,
            extra: Map::new(),
        });
        Ok(id)
    }

    pub fn remove_mission(&mut self, id: &str) -> bool {
        let n = self.missions.len();
        self.missions.retain(|m| m.id != id);
        self.missions.len() != n
    }
    pub fn remove_webhook(&mut self, id: &str) -> bool {
        let n = self.webhooks.len();
        self.webhooks.retain(|w| w.id != id);
        self.webhooks.len() != n
    }

    /// Drop refused entries older than 7 days. Returns how many went.
    pub fn purge_refused(&mut self, now: DateTime<Utc>) -> usize {
        let old = |at: &Option<String>| {
            at.as_deref()
                .and_then(parse_time)
                .is_some_and(|t| now - t > Duration::days(REFUSED_KEEP_DAYS))
        };
        let n = self.missions.len() + self.webhooks.len();
        self.missions
            .retain(|m| !(m.approval == Approval::Refused && old(&m.refused_at)));
        self.webhooks
            .retain(|w| !(w.approval == Approval::Refused && old(&w.refused_at)));
        n - (self.missions.len() + self.webhooks.len())
    }

    /// Missions waiting to be answered after a late start.
    pub fn pending_count(&self) -> usize {
        self.missions.iter().filter(|m| m.pending.is_some()).count()
    }
    pub fn waiting_count(&self) -> usize {
        self.missions
            .iter()
            .filter(|m| m.approval == Approval::Waiting)
            .count()
            + self
                .webhooks
                .iter()
                .filter(|w| w.approval == Approval::Waiting)
                .count()
    }

    /// The read-only copy for the orchestrator: no run history beyond the last run.
    pub fn floor_copy(&self) -> AutomationStore {
        let mut c = self.clone();
        for m in &mut c.missions {
            m.runs.clear();
        }
        for w in &mut c.webhooks {
            w.calls.clear();
        }
        c
    }
}

/// FNV-1a 64 of the folder path (separators, case and trailing slash ignored): the floor key.
pub fn floor_key(folder: &str) -> String {
    let mut s = folder.replace('/', "\\").to_lowercase();
    if let Some(r) = s.strip_prefix("\\\\?\\") {
        s = r.to_owned();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// `<app dir>\automations\<floor key>.json`
pub fn store_path(app_dir: &Path, folder: &str) -> PathBuf {
    app_dir
        .join("automations")
        .join(format!("{}.json", floor_key(folder)))
}

/// The folder that holds `app.json` (`%APPDATA%\AgentMonitor`).
pub fn default_app_dir() -> PathBuf {
    crate::appstate::default_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(test)]
#[path = "automation_tests.rs"]
mod tests;
