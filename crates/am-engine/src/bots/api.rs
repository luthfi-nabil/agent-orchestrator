//! Desktop bot contract. Times are UTC Unix seconds, IDs are opaque strings.
//! Only vetted display text belongs in views. Commands are moved once, never persisted.
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Platform {
    Telegram,
    Discord,
    Slack,
}

impl Platform {
    pub const ALL: [Self; 3] = [Self::Telegram, Self::Discord, Self::Slack];

    pub fn label(self) -> &'static str {
        match self {
            Self::Telegram => "Telegram",
            Self::Discord => "Discord",
            Self::Slack => "Slack",
        }
    }

    /// Sender is the verified platform ID, never a display name or phone.
    pub fn queue_label(self, sender_id: &str) -> String {
        format!("[{} user {sender_id}]", self.label())
    }
}

/// Owned input from a masked field. No Clone, Display or serde.
pub struct BotSecret(String);

impl BotSecret {
    pub fn new(value: String) -> Self {
        Self(value)
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for BotSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl Drop for BotSecret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(bytes);
    }
}

#[derive(Debug)]
pub struct Credentials {
    pub token: BotSecret,
    pub app_token: Option<BotSecret>, // Slack only
    /// Discord only, public. The adapter checks that the token belongs to this application.
    pub application_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotState {
    Off,
    Connecting,
    Connected,
    Error {
        reason: String,
        retry_at: Option<i64>,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Access {
    #[default]
    View,
    Operator,
}

/// In a snapshot Phone contains only a masked hint. On save supply a fresh
/// number or keep the existing reference by editing the same grant.
#[derive(Clone, PartialEq, Eq)]
pub enum Principal {
    UserId(String),
    Username(String),
    Phone(String),
}

impl fmt::Debug for Principal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UserId(_) => "UserId",
            Self::Username(_) => "Username",
            Self::Phone(_) => "Phone",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRef {
    pub opaque_id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// Empty on create. Engine assigns the id and owns bound_id.
    pub id: String,
    pub platform: Platform,
    pub identity: Principal,
    pub access: Access,
    pub projects: Vec<String>,
    pub all: bool,
    pub bound_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub platform: Platform,
    pub id: String, // grant id
    pub observed_id: String,
    pub expires: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub platform: Platform,
    pub id: String, // sender id
    pub time: i64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardView {
    pub platform: Platform,
    pub state: BotState,
    pub enabled: bool,
    pub configured: bool,
    pub identity: Option<String>,
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionsView {
    pub revision: u64,
    pub cards: Vec<CardView>,
    pub grants: Vec<Grant>,
    pub attempts: Vec<Attempt>,
    pub candidates: Vec<Candidate>,
    pub projects: Vec<ProjectRef>,
    /// Recent global rows, newest first, bounded by the producer.
    pub audit: Vec<BotAudit>,
}

impl Default for ConnectionsView {
    fn default() -> Self {
        Self {
            revision: 0,
            cards: Platform::ALL
                .into_iter()
                .map(|platform| CardView {
                    platform,
                    state: BotState::Off,
                    enabled: false,
                    configured: false,
                    identity: None,
                    scopes: vec![],
                })
                .collect(),
            grants: vec![],
            attempts: vec![],
            candidates: vec![],
            projects: vec![],
            audit: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotVerb {
    Projects,
    Use,
    Agents,
    Agent,
    Board,
    Limits,
    Usage,
    Queue,
    Send,
    Ask,
    Summary,
    Cancel,
    Help,
    Unknown,
    Contact,
    Answer,
    Settings,
}

impl BotVerb {
    /// Only these operator commands may append a normal idle prompt.
    pub fn submits_prompt(self) -> bool {
        matches!(self, Self::Send | Self::Ask | Self::Summary)
    }
}

/// Exact operator /summary payload before the normal remote sender envelope.
pub const SUMMARY_PROMPT: &str = "Summarize this project's current progress, blockers and next steps in at most six short lines. Use the board and current agent state. Do not change files, run commands or include paths, secrets or terminal text.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotOutcome {
    Accepted,
    Rejected,
    Delivered,
    Failed,
    Cancelled,
    Unknown,
    Replied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotAudit {
    pub time: i64,
    pub platform: Platform,
    pub sender_id: String,
    pub verb: BotVerb,
    pub outcome: BotOutcome,
    /// Stable reason code only, never platform text or prompt data.
    pub reason: String,
    pub project_id: Option<String>,
    pub agent_id: Option<String>,
    pub item_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotQueueLabel {
    pub platform: Platform,
    pub sender_id: String,
}

impl fmt::Display for BotQueueLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.platform.queue_label(&self.sender_id))
    }
}

/// Desktop management only. Chat verbs (including Usage and Summary) are
/// parsed separately and never grant access to this control channel.
#[derive(Debug)]
pub enum BotCommand {
    /// None tests saved credentials.
    Test {
        request_id: u64,
        revision: u64,
        platform: Platform,
        credentials: Option<Credentials>,
    },
    Replace {
        request_id: u64,
        revision: u64,
        platform: Platform,
        credentials: Credentials,
    },
    Enable {
        request_id: u64,
        revision: u64,
        platform: Platform,
        enabled: bool,
    },
    DisableAll {
        request_id: u64,
        revision: u64,
    },
    Remove {
        request_id: u64,
        revision: u64,
        platform: Platform,
    },
    SaveGrant {
        request_id: u64,
        revision: u64,
        grant: Grant,
        risk_ack: bool,
    },
    RemoveGrant {
        request_id: u64,
        revision: u64,
        platform: Platform,
        id: String,
    },
    ConfirmBinding {
        request_id: u64,
        revision: u64,
        platform: Platform,
        id: String,
        observed_id: String,
    },
    RejectBinding {
        request_id: u64,
        revision: u64,
        platform: Platform,
        id: String,
        observed_id: String,
    },
    Refresh {
        request_id: u64,
    },
}

impl BotCommand {
    /// Refresh always reads the latest revision.
    pub fn expected_revision(&self) -> Option<u64> {
        match self {
            Self::Test { revision, .. }
            | Self::Replace { revision, .. }
            | Self::Enable { revision, .. }
            | Self::DisableAll { revision, .. }
            | Self::Remove { revision, .. }
            | Self::SaveGrant { revision, .. }
            | Self::RemoveGrant { revision, .. }
            | Self::ConfirmBinding { revision, .. }
            | Self::RejectBinding { revision, .. } => Some(*revision),
            Self::Refresh { .. } => None,
        }
    }

    pub fn request_id(&self) -> u64 {
        match self {
            Self::Test { request_id, .. }
            | Self::Replace { request_id, .. }
            | Self::Enable { request_id, .. }
            | Self::DisableAll { request_id, .. }
            | Self::Remove { request_id, .. }
            | Self::SaveGrant { request_id, .. }
            | Self::RemoveGrant { request_id, .. }
            | Self::ConfirmBinding { request_id, .. }
            | Self::RejectBinding { request_id, .. }
            | Self::Refresh { request_id } => *request_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotEvent {
    Snapshot(ConnectionsView),
    TestResult {
        request_id: u64,
        platform: Platform,
        result: Result<String, String>,
    },
    Applied {
        request_id: u64,
    },
    Refused {
        request_id: u64,
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_is_local_and_summary_is_a_submission() {
        assert!(!BotVerb::Usage.submits_prompt());
        assert!(!BotVerb::Cancel.submits_prompt());
        assert!(BotVerb::Summary.submits_prompt());
        assert!(BotVerb::Ask.submits_prompt());
        assert!(BotVerb::Send.submits_prompt());
    }

    #[test]
    fn credential_debug_is_redacted_in_both_actions() {
        let credentials = || Credentials {
            token: BotSecret::new("first-marker".into()),
            app_token: Some(BotSecret::new("second-marker".into())),
            application_id: None,
        };
        for command in [
            BotCommand::Test {
                request_id: 1,
                revision: 0,
                platform: Platform::Slack,
                credentials: Some(credentials()),
            },
            BotCommand::Replace {
                request_id: 2,
                revision: 0,
                platform: Platform::Slack,
                credentials: credentials(),
            },
        ] {
            let debug = format!("{command:?}");
            assert_eq!(debug.matches("[redacted]").count(), 2);
            assert!(!debug.contains("marker"));
        }
    }

    #[test]
    fn labels_use_platform_and_verified_id() {
        for (platform, label) in Platform::ALL
            .into_iter()
            .zip(["Telegram", "Discord", "Slack"])
        {
            assert_eq!(
                BotQueueLabel {
                    platform,
                    sender_id: "42".into()
                }
                .to_string(),
                format!("[{label} user 42]")
            );
        }
    }
}
