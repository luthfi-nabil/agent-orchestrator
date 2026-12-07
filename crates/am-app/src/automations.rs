//! Milestone 8 UI model: what the Automations and Connections screens show and keep (plan-m8.md
//! sections 3 and 4, M8-F01 to M8-F04; criteria F10.1c, F10.3a, F10.4b, F10.5f, F10.6b, F10.6d).
//!
//! `AutoData` is one floor's missions, webhooks and waiting approvals; the secret names and the
//! listener are machine wide. Everything that formats text (schedule in words, run labels, the
//! address of a webhook) is a pure function here so it can be tested without a window.
//! `auto_map.rs` builds `AutoData` from the engine's event; the screens only read it.

use std::time::{Duration, Instant};

use am_core::automation::{
    CallOutcome, CallRecord, Mission, RunOutcome, RunRecord, Schedule, Webhook, WebhookAuth,
    MAX_INTERVAL_MINUTES, MAX_LABEL, MAX_TEXT, MIN_INTERVAL_MINUTES,
};
use chrono::{DateTime, Datelike, Local};
use iced::widget::text_editor;

/// A revealed webhook secret is hidden again after this long (F10.6b).
pub const REVEAL_FOR: Duration = Duration::from_secs(30);
/// The first port the app lets the user pick; below it needs administrator rights.
pub const MIN_PORT: u16 = 1024;

/// A secret value held for a moment. Its `Debug` never shows it.
#[derive(Clone, PartialEq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// One floor's automations as the screens see them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AutoData {
    /// The first event has arrived (before it the screens say "loading").
    pub loaded: bool,
    pub missions: Vec<Mission>,
    pub webhooks: Vec<Webhook>,
    /// Requests and held calls that wait for the user's yes in Ask me.
    pub waiting: Vec<WaitRow>,
    /// `true`: "Ask me first" (default); `false`: "No approval".
    pub ask_first: bool,
    pub pending_count: usize,
    pub waiting_count: usize,
}

/// One entry that waits for the user in Ask me.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitRow {
    /// Ticket key of the question card.
    pub card: String,
    pub kind: WaitKind,
    /// Mission or webhook id.
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    MissionAdd,
    MissionEdit,
    WebhookAdd,
    WebhookEdit,
    Hold,
}

impl WaitKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::MissionAdd => "new mission",
            Self::MissionEdit => "mission change",
            Self::WebhookAdd => "new webhook",
            Self::WebhookEdit => "webhook change",
            Self::Hold => "held request",
        }
    }
}

/// Machine wide: names of the saved secrets (never values) and the listener.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConnData {
    pub secrets: Vec<SecretRow>,
    pub listener: Listener,
    /// The port saved in `app.json` (what the port box starts with).
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SecretRow {
    pub name: String,
    /// Set for a name on the API-key list.
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Listener {
    /// No webhook is switched on.
    #[default]
    Off,
    Listening(u16),
    Failed {
        port: u16,
        reason: String,
    },
}

// ------------------------------------------------------------------------------ state of rows

/// The state tag of a mission or webhook row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Live,
    Off,
    Waiting,
    Pending,
    Failed,
    Refused,
}

impl RowState {
    pub fn word(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Off => "off",
            Self::Waiting => "waiting for approval",
            Self::Pending => "pending",
            Self::Failed => "last run failed",
            Self::Refused => "refused",
        }
    }
}

pub fn mission_state(m: &Mission) -> RowState {
    use am_core::automation::Approval;
    match m.approval {
        Approval::Waiting => RowState::Waiting,
        Approval::Refused => RowState::Refused,
        Approval::Approved => {
            if !m.enabled {
                RowState::Off
            } else if m.pending.is_some() {
                RowState::Pending
            } else if m
                .runs
                .first()
                .is_some_and(|r| r.outcome == RunOutcome::Failed)
            {
                RowState::Failed
            } else {
                RowState::Live
            }
        }
    }
}

pub fn webhook_state(w: &Webhook, l: &Listener) -> RowState {
    use am_core::automation::Approval;
    match w.approval {
        Approval::Waiting => RowState::Waiting,
        Approval::Refused => RowState::Refused,
        Approval::Approved => {
            if !w.enabled {
                RowState::Off
            } else if matches!(l, Listener::Failed { .. }) {
                RowState::Failed
            } else {
                RowState::Live
            }
        }
    }
}

pub fn made_by(created_by: &str) -> &'static str {
    if created_by == "user" {
        "made by you"
    } else {
        "made by the orchestrator"
    }
}

/// How a target shows: "lead", "a new temp", or the agent id.
pub fn target_label(to: &str) -> String {
    match to {
        "" => "lead".into(),
        "temp" => "a new temp".into(),
        other => other.to_owned(),
    }
}

// ---------------------------------------------------------------------------------- text

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub fn hhmm(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// "every 30 minutes", "every 2 hours", "Mon to Fri at 09:00".
pub fn schedule_text(s: &Schedule) -> String {
    match s {
        Schedule::Weekly { days, minute } => {
            let mut d = days.clone();
            d.sort_unstable();
            d.dedup();
            let txt = if d == [1, 2, 3, 4, 5] {
                "Mon to Fri".to_owned()
            } else if d.len() == 7 {
                "every day".to_owned()
            } else {
                d.iter()
                    .filter_map(|i| DAYS.get(*i as usize))
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!("{txt} at {}", hhmm(*minute))
        }
        Schedule::Interval { every_minutes: n } => {
            let n = *n;
            if n % 1440 == 0 {
                if n == 1440 {
                    "every day".into()
                } else {
                    format!("every {} days", n / 1440)
                }
            } else if n % 60 == 0 {
                if n == 60 {
                    "every hour".into()
                } else {
                    format!("every {} hours", n / 60)
                }
            } else {
                format!("every {n} minutes")
            }
        }
    }
}

/// Local-time text of a stored UTC time: "today 09:04", "tomorrow 09:00", "Sat 14 Nov 21:00".
pub fn when_text(iso: &str) -> String {
    when_text_at(iso, Local::now())
}

pub fn when_text_at(iso: &str, now: DateTime<Local>) -> String {
    let Some(t) = am_core::automation::parse_time(iso) else {
        return iso.to_owned();
    };
    let t = t.with_timezone(&Local);
    let (d, today) = (t.date_naive(), now.date_naive());
    let hm = t.format("%H:%M");
    if d == today {
        format!("today {hm}")
    } else if Some(d) == today.succ_opt() {
        format!("tomorrow {hm}")
    } else if d.year() == today.year() {
        format!("{} {hm}", t.format("%a %-d %b"))
    } else {
        format!("{} {hm}", t.format("%a %-d %b %Y"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Ok,
    Warn,
    Bad,
}

pub fn run_label(r: &RunRecord) -> (&'static str, Tone) {
    match r.outcome {
        RunOutcome::Queued => ("queued", Tone::Ok),
        RunOutcome::SkippedPreviousQueued => ("skipped", Tone::Warn),
        RunOutcome::SkippedByUser => ("skipped by you", Tone::Plain),
        RunOutcome::Failed => ("failed", Tone::Bad),
        RunOutcome::Superseded => ("superseded", Tone::Plain),
    }
}

/// The reason line under a run, when the outcome has one.
pub fn run_why(r: &RunRecord) -> Option<String> {
    match r.outcome {
        RunOutcome::SkippedPreviousQueued => Some("the previous run was still in the queue".into()),
        RunOutcome::Superseded => Some("left pending; the next regular run was delivered".into()),
        RunOutcome::SkippedByUser => Some("you chose Skip".into()),
        _ => r.detail.clone(),
    }
}

pub fn call_label(c: &CallRecord) -> (&'static str, Tone) {
    match c.outcome {
        CallOutcome::Accepted => ("accepted", Tone::Ok),
        CallOutcome::Held => ("held for you", Tone::Warn),
        CallOutcome::DroppedByUser => ("dropped by you", Tone::Plain),
        CallOutcome::Rejected => ("rejected", Tone::Bad),
    }
}

/// Why a call was rejected, in words with the status code (the codes of plan 1.6).
pub fn reject_text(detail: Option<&str>) -> String {
    match detail.unwrap_or("") {
        "auth" => "wrong or missing secret · 401".into(),
        "rate" => "more than 30 calls in a minute · 429".into(),
        "size" => "body over 64 KB · 413".into(),
        "disabled" => "webhook off or not approved · 403".into(),
        "stale" => "timestamp older than 5 minutes · 401".into(),
        other if !other.is_empty() => other.to_owned(),
        _ => "rejected".into(),
    }
}

pub fn auth_word(a: WebhookAuth) -> &'static str {
    match a {
        WebhookAuth::Bearer => "bearer",
        WebhookAuth::Header => "header",
        WebhookAuth::Hmac => "hmac",
    }
}

/// The address a caller uses (this PC only).
pub fn webhook_url(port: u16, id: &str) -> String {
    format!("http://127.0.0.1:{port}/hook/{id}")
}

/// What the listener part of the screens says.
pub fn listener_text(l: &Listener) -> String {
    match l {
        Listener::Off => "off · no webhook is switched on".into(),
        Listener::Listening(p) => format!("listening on 127.0.0.1:{p}"),
        Listener::Failed { port, reason } => format!("cannot listen on port {port}: {reason}"),
    }
}

// ------------------------------------------------------------------------------------ state

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoTab {
    #[default]
    Missions,
    Webhooks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Interval,
    Weekly,
}

pub const UNITS: [&str; 3] = ["minutes", "hours", "days"];

/// The mission form (new or edit).
pub struct MissionForm {
    pub id: Option<String>,
    pub label: String,
    pub to: String,
    pub body: text_editor::Content,
    pub kind: Kind,
    pub every: String,
    pub unit: String,
    pub days: [bool; 7],
    pub time: String,
    pub enabled: bool,
    /// Errors show after the first Save press.
    pub tried: bool,
}

impl MissionForm {
    pub fn new(default_to: &str) -> Self {
        Self {
            id: None,
            label: String::new(),
            to: default_to.to_owned(),
            body: text_editor::Content::new(),
            kind: Kind::Interval,
            every: "1".into(),
            unit: "hours".into(),
            days: [false, true, true, true, true, true, false],
            time: "09:00".into(),
            enabled: true,
            tried: false,
        }
    }

    pub fn from(m: &Mission) -> Self {
        let mut f = Self::new(&m.to);
        f.id = Some(m.id.clone());
        f.label = m.label.clone();
        f.body = text_editor::Content::with_text(&m.body);
        f.enabled = m.enabled;
        match &m.schedule {
            Schedule::Interval { every_minutes: n } => {
                f.kind = Kind::Interval;
                let (v, u) = if n % 1440 == 0 {
                    (n / 1440, "days")
                } else if n % 60 == 0 {
                    (n / 60, "hours")
                } else {
                    (*n, "minutes")
                };
                f.every = v.to_string();
                f.unit = u.into();
            }
            Schedule::Weekly { days, minute } => {
                f.kind = Kind::Weekly;
                f.days = [false; 7];
                for d in days {
                    if let Some(x) = f.days.get_mut(*d as usize) {
                        *x = true;
                    }
                }
                f.time = hhmm(*minute);
            }
        }
        f
    }

    /// The schedule the fields describe, or what is wrong with them.
    pub fn schedule(&self) -> Result<Schedule, String> {
        match self.kind {
            Kind::Interval => {
                let n: u32 = self
                    .every
                    .trim()
                    .parse()
                    .map_err(|_| "Enter a whole number.".to_owned())?;
                let mult = match self.unit.as_str() {
                    "days" => 1440,
                    "hours" => 60,
                    _ => 1,
                };
                let minutes = n.saturating_mul(mult);
                if minutes < MIN_INTERVAL_MINUTES {
                    Err("At least every 15 minutes.".into())
                } else if minutes > MAX_INTERVAL_MINUTES {
                    Err("At most every 7 days.".into())
                } else {
                    Ok(Schedule::Interval {
                        every_minutes: minutes,
                    })
                }
            }
            Kind::Weekly => {
                let days: Vec<u8> = (0..7u8).filter(|d| self.days[*d as usize]).collect();
                if days.is_empty() {
                    return Err("Pick at least one day.".into());
                }
                let minute = parse_hhmm(&self.time).ok_or("Time as HH:MM, for example 09:00.")?;
                Ok(Schedule::Weekly { days, minute })
            }
        }
    }

    pub fn label_error(&self) -> Option<&'static str> {
        let n = self.label.trim().chars().count();
        if n == 0 {
            Some("A name is required.")
        } else if n > MAX_LABEL {
            Some("At most 80 characters.")
        } else {
            None
        }
    }

    pub fn body_error(&self) -> Option<&'static str> {
        text_error(&self.body.text())
    }

    pub fn schedule_error(&self) -> Option<String> {
        self.schedule().err()
    }

    pub fn valid(&self) -> bool {
        self.label_error().is_none() && self.body_error().is_none() && self.schedule().is_ok()
    }
}

fn text_error(s: &str) -> Option<&'static str> {
    let n = s.trim().chars().count();
    if n == 0 {
        Some("Text is required.")
    } else if n > MAX_TEXT {
        Some("At most 4,000 characters.")
    } else {
        None
    }
}

/// "09:00" or "9:05" to minutes of the day.
pub fn parse_hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60 && s.trim().len() <= 5).then_some(h * 60 + m)
}

/// The webhook form (new or edit).
pub struct WebhookForm {
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub to: String,
    pub prompt: text_editor::Content,
    pub auth: WebhookAuth,
    pub hold: bool,
    pub enabled: bool,
    pub tried: bool,
}

impl WebhookForm {
    pub fn new(default_to: &str) -> Self {
        Self {
            id: None,
            name: String::new(),
            description: String::new(),
            to: default_to.to_owned(),
            prompt: text_editor::Content::new(),
            auth: WebhookAuth::Bearer,
            hold: false,
            enabled: true,
            tried: false,
        }
    }

    pub fn from(w: &Webhook) -> Self {
        let mut f = Self::new(&w.to);
        f.id = Some(w.id.clone());
        f.name = w.name.clone();
        f.description = w.description.clone();
        f.prompt = text_editor::Content::with_text(&w.prompt);
        f.auth = w.auth;
        f.hold = w.hold;
        f.enabled = w.enabled;
        f
    }

    pub fn name_error(&self) -> Option<&'static str> {
        let n = self.name.trim().chars().count();
        if n == 0 {
            Some("A name is required.")
        } else if n > MAX_LABEL {
            Some("At most 80 characters.")
        } else {
            None
        }
    }

    pub fn prompt_error(&self) -> Option<&'static str> {
        text_error(&self.prompt.text())
    }

    pub fn valid(&self) -> bool {
        self.name_error().is_none() && self.prompt_error().is_none()
    }
}

/// The add / replace secret form (F10.3a).
#[derive(Debug, Clone, Default)]
pub struct SecretForm {
    /// `true` when replacing: the name is fixed.
    pub replace: bool,
    pub name: String,
    pub value: String,
    pub tried: bool,
}

impl SecretForm {
    pub fn name_error(&self) -> Option<String> {
        am_core::secretname::validate_name(&self.name)
            .err()
            .map(|e| e.to_string())
    }
    pub fn value_error(&self) -> Option<String> {
        am_core::secretname::validate_value(&self.value)
            .err()
            .map(|e| e.to_string())
    }
    pub fn warning(&self) -> Option<String> {
        am_core::secretname::api_key_warning(&self.name)
    }
    pub fn valid(&self) -> bool {
        self.name_error().is_none() && self.value_error().is_none()
    }
}

/// Everything the two screens keep in `App`.
#[derive(Default)]
pub struct AutoState {
    pub ui: AutoUi,
    /// Per floor (tab).
    pub data: std::collections::HashMap<crate::model::FloorId, AutoData>,
    /// Machine wide.
    pub conn: ConnData,
    /// Floors that were asked for their first view.
    pub requested: std::collections::HashSet<crate::model::FloorId>,
}

/// A dialog over the screen.
pub enum Dialog {
    Mission(Box<MissionForm>),
    Webhook(Box<WebhookForm>),
    Secret(SecretForm),
    /// "Remove ...?"
    RemoveMission(String),
    RemoveWebhook(String),
    RotateWebhook(String),
    DeleteSecret(String),
    /// The secret of a webhook, shown for `REVEAL_FOR`.
    Reveal {
        id: String,
    },
}

/// A webhook secret held in memory only while the dialog shows it (F10.6b).
pub struct Revealed {
    pub id: String,
    pub value: String,
    pub until: Instant,
}

#[derive(Default)]
pub struct AutoUi {
    pub tab: AutoTab,
    pub selected: Option<String>,
    pub dialog: Option<Dialog>,
    pub revealed: Option<Revealed>,
    /// Port box of the Connections screen.
    pub port_text: String,
    pub port_error: Option<String>,
    /// Short line under the header ("Address copied").
    pub notice: Option<String>,
}

impl AutoUi {
    /// Drop the revealed secret when its time is over or the dialog is gone.
    pub fn expire(&mut self) {
        let open = matches!(self.dialog, Some(Dialog::Reveal { .. }));
        if self
            .revealed
            .as_ref()
            .is_some_and(|r| !open || r.until <= Instant::now())
        {
            self.revealed = None;
        }
        if matches!(self.dialog, Some(Dialog::Reveal { .. })) && self.revealed.is_none() {
            self.dialog = None;
        }
    }

    pub fn seconds_left(&self) -> u64 {
        self.revealed
            .as_ref()
            .map(|r| r.until.saturating_duration_since(Instant::now()).as_secs() + 1)
            .unwrap_or(0)
    }
}

/// Port box check (F10.6c): 1024 to 65535.
pub fn check_port(s: &str) -> Result<u16, String> {
    let n: u32 = s
        .trim()
        .parse()
        .map_err(|_| "Enter a port number.".to_owned())?;
    if n < MIN_PORT as u32 || n > 65_535 {
        Err("Use a port from 1024 to 65535.".into())
    } else {
        Ok(n as u16)
    }
}

/// Every message of the two screens.
#[derive(Debug, Clone)]
pub enum AutoMsg {
    Tab(AutoTab),
    Select(Option<String>),
    SetApproval(bool),
    // missions
    NewMission,
    EditMission(String),
    RunNow(String),
    Skip(String),
    RunAllPending,
    SkipAllPending,
    Toggle(String),
    // webhooks
    NewWebhook,
    EditWebhook(String),
    ToggleWebhook(String),
    CopyUrl(String),
    Reveal(String),
    CopySecret,
    // remove / rotate / delete
    RemoveAsk(String),
    RotateAsk(String),
    Confirm,
    // forms
    FLabel(String),
    FTo(String),
    FBody(text_editor::Action),
    FKind(Kind),
    FEvery(String),
    FUnit(String),
    FDay(usize),
    FTime(String),
    FEnabled(bool),
    FDescription(String),
    FAuth(WebhookAuth),
    FHold(bool),
    FSave,
    Close,
    // connections
    SecretAdd,
    SecretReplace(String),
    SecretDeleteAsk(String),
    SecretName(String),
    SecretValue(String),
    PortText(String),
    PortApply,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_read_in_words() {
        assert_eq!(
            schedule_text(&Schedule::Interval { every_minutes: 30 }),
            "every 30 minutes"
        );
        assert_eq!(
            schedule_text(&Schedule::Interval { every_minutes: 60 }),
            "every hour"
        );
        assert_eq!(
            schedule_text(&Schedule::Interval { every_minutes: 720 }),
            "every 12 hours"
        );
        assert_eq!(
            schedule_text(&Schedule::Interval {
                every_minutes: 2880
            }),
            "every 2 days"
        );
        assert_eq!(
            schedule_text(&Schedule::Weekly {
                days: vec![5, 4, 3, 2, 1],
                minute: 540
            }),
            "Mon to Fri at 09:00"
        );
        assert_eq!(
            schedule_text(&Schedule::Weekly {
                days: vec![1, 5],
                minute: 965
            }),
            "Mon, Fri at 16:05"
        );
    }

    #[test]
    fn interval_form_refuses_five_minutes_and_nine_days() {
        let mut f = MissionForm::new("lead");
        f.every = "5".into();
        f.unit = "minutes".into();
        assert_eq!(f.schedule().unwrap_err(), "At least every 15 minutes.");
        f.every = "9".into();
        f.unit = "days".into();
        assert_eq!(f.schedule().unwrap_err(), "At most every 7 days.");
        f.every = "2".into();
        f.unit = "hours".into();
        assert_eq!(
            f.schedule().unwrap(),
            Schedule::Interval { every_minutes: 120 }
        );
    }

    #[test]
    fn weekly_form_needs_a_day_and_a_time() {
        let mut f = MissionForm::new("lead");
        f.kind = Kind::Weekly;
        f.days = [false; 7];
        assert!(f.schedule().is_err());
        f.days[1] = true;
        f.time = "25:00".into();
        assert!(f.schedule().is_err());
        f.time = "9:05".into();
        assert_eq!(
            f.schedule().unwrap(),
            Schedule::Weekly {
                days: vec![1],
                minute: 545
            }
        );
    }

    #[test]
    fn editing_a_mission_fills_the_form_from_it() {
        let m = Mission {
            id: "m_1".into(),
            label: "Board update".into(),
            to: "lead".into(),
            body: "Do it".into(),
            schedule: Schedule::Interval { every_minutes: 720 },
            enabled: true,
            approval: Default::default(),
            created_by: "lead".into(),
            created_at: String::new(),
            next_due_at: String::new(),
            pending: None,
            last_run: None,
            runs: vec![],
            refused_at: None,
            extra: Default::default(),
        };
        let f = MissionForm::from(&m);
        assert_eq!((f.every.as_str(), f.unit.as_str()), ("12", "hours"));
        assert_eq!(f.body.text().trim(), "Do it");
        assert!(f.valid());
    }

    #[test]
    fn port_box_takes_1024_to_65535() {
        assert!(check_port("80").is_err());
        assert!(check_port("abc").is_err());
        assert!(check_port("70000").is_err());
        assert_eq!(check_port(" 4319 "), Ok(4319));
    }

    #[test]
    fn secret_form_checks_name_value_and_warns_on_api_key_names() {
        let mut f = SecretForm {
            name: "OPENAI_API_KEY".into(),
            value: "short".into(),
            ..Default::default()
        };
        assert!(f.warning().is_some());
        assert!(f.value_error().is_some());
        f.value = "long-enough-value".into();
        assert!(f.valid());
        f.name = "bad name".into();
        assert!(f.name_error().is_some());
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn reveal_expires_and_closes_its_dialog() {
        let mut ui = AutoUi::default();
        ui.dialog = Some(Dialog::Reveal { id: "wh_1".into() });
        ui.revealed = Some(Revealed {
            id: "wh_1".into(),
            value: "x".into(),
            until: Instant::now(),
        });
        ui.expire();
        assert!(ui.revealed.is_none() && ui.dialog.is_none());
    }

    #[test]
    fn times_show_today_and_tomorrow_in_local_time() {
        let now = Local::now();
        let iso = am_core::automation::fmt_time(now.with_timezone(&chrono::Utc));
        assert!(when_text_at(&iso, now).starts_with("today "));
        let next = am_core::automation::fmt_time(
            (now + chrono::Duration::days(1)).with_timezone(&chrono::Utc),
        );
        assert!(when_text_at(&next, now).starts_with("tomorrow "));
    }

    #[test]
    fn rejections_name_the_status_code() {
        assert!(reject_text(Some("rate")).contains("429"));
        assert!(reject_text(Some("auth")).contains("401"));
    }
}
