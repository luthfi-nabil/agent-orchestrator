//! `model` part: queue (moved out of `model.rs`, M9-F01).

use super::*;

// ---- queue (milestone 2, plan 3.6) ---------------------------------------------------------------

/// Hard limit per agent (plan 3.6).
pub const QUEUE_CAP: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueSource {
    User,
    Agent,
    App,
    Automation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueKind {
    Prompt,
    Messages,
    Clear,
    Brief,
}

impl QueueKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::Messages => "messages",
            Self::Clear => "clear",
            Self::Brief => "start brief",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueState {
    Queued,
    Delivering,
    Delivered,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct QueueItem {
    pub bot: Option<crate::bridge::BotQueueLabel>,
    pub id: String,
    pub source: QueueSource,
    /// Sender name: agent id, automation name, or "you".
    pub who: String,
    pub kind: QueueKind,
    /// Acts of the messages in a `Messages` item.
    pub acts: Vec<Act>,
    pub text: String,
    /// Full text to copy to the clipboard when different from `text` (e.g. `Messages` batches, M14.4).
    pub copy_text: Option<String>,
    pub age_secs: u64,
    pub state: QueueState,
    /// How a delivered item was confirmed: "hook", "screen" or ".ack".
    pub confirmed_by: Option<String>,
    /// Why a failed item failed.
    pub error: Option<String>,
    /// Attachments of the message (plan 3.10); empty for most items.
    pub attachments: Vec<AttachDraft>,
    /// A Steer: typed now, ahead of the queue.
    pub steer: bool,
    /// Optional PRD target for PRD Development Mode (M25).
    pub prd_id: Option<String>,
}

impl QueueItem {
    /// Only the user's own queued prompts can be edited (assumption B3).
    pub fn editable(&self) -> bool {
        self.bot.is_none()
            && self.source == QueueSource::User
            && self.kind == QueueKind::Prompt
            && self.state == QueueState::Queued
    }

    pub fn cancellable(&self) -> bool {
        matches!(self.state, QueueState::Queued | QueueState::Failed)
    }

    /// Full untruncated text placed on the clipboard by the queue Copy button (M14.4).
    pub fn copy_text(&self) -> &str {
        self.copy_text.as_deref().unwrap_or(&self.text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueuePause {
    #[default]
    Running,
    ByUser,
    AfterFailure,
    AfterCancel,
}

impl QueuePause {
    pub fn is_paused(self) -> bool {
        self != Self::Running
    }
}

/// What the agent row and the tab need without the full list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueueSummary {
    pub waiting: u32,
    pub failed: u32,
    pub pause: QueuePause,
}

#[derive(Debug, Clone, Default)]
pub struct QueueView {
    /// Queued, delivering and failed items in delivery order.
    pub items: Vec<QueueItem>,
    /// The item whose turn is running now (delivered and confirmed).
    pub now: Option<QueueItem>,
    /// How long the current turn has run, e.g. "14 min".
    pub now_turn: String,
    /// Last 20 delivered and cancelled items, newest first.
    pub history: Vec<QueueItem>,
    pub pause: QueuePause,
    /// Set while a waiting Steer is held back (milestone 6).
    pub steer_hold: Option<SteerHold>,
}

impl QueueView {
    pub fn summary(&self) -> QueueSummary {
        QueueSummary {
            waiting: self.items.len() as u32,
            failed: self
                .items
                .iter()
                .filter(|i| i.state == QueueState::Failed)
                .count() as u32,
            pause: self.pause,
        }
    }

    pub fn failed(&self) -> Option<&QueueItem> {
        self.items.iter().find(|i| i.state == QueueState::Failed)
    }
}

pub fn fmt_age(secs: u64) -> String {
    match secs {
        0..=44 => "now".into(),
        45..=3599 => format!("{} min", (secs + 30) / 60),
        3600..=86_399 => format!("{} h", secs / 3600),
        _ => format!("{} d", secs / 86_400),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveTo {
    Top,
    Up,
    Down,
}
