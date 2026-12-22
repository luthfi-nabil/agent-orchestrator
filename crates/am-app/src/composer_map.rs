//! Composer commands and answers, UI types to engine types and back (plan 3.10, M6-F01/F02).
//! The one place that knows how the engine takes attachments and a Steer, so the rest of
//! `am-app` does not. Called from `engine_backend.rs`.

use am_core::attachment::{Attachment, AttachmentKind};

use crate::model::{AttKind, AttachDraft, ComposerNote, SteerHold};

/// An attachment of a queue item, as the Queue tab shows it.
pub fn view_att(a: &Attachment) -> AttachDraft {
    AttachDraft {
        kind: match a.kind {
            AttachmentKind::Image => AttKind::Image,
            AttachmentKind::File => AttKind::File,
            AttachmentKind::Audio => AttKind::Audio,
            AttachmentKind::Folder => AttKind::Folder,
        },
        name: a.name.clone(),
        path: a.path.clone(),
        size: a.size,
        pasted: a.source.is_none(),
    }
}

pub fn hold(h: am_engine::SteerHold) -> SteerHold {
    match h {
        am_engine::SteerHold::PermissionPrompt => SteerHold::PermissionPrompt,
        am_engine::SteerHold::Typing => SteerHold::Typing,
    }
}

/// The engine's answer; `None` for answers the composer does not show (an edit was saved).
pub fn note(e: &am_engine::ComposerEvent) -> Option<(String, ComposerNote)> {
    use am_engine::ComposerEvent as E;
    Some(match e {
        E::Refused {
            agent,
            reason,
            steer,
        } => (
            agent.clone(),
            ComposerNote::Refused {
                reason: reason.clone(),
                steer: *steer,
            },
        ),
        E::CopyFailed { agent, reason } => (
            agent.clone(),
            ComposerNote::Refused {
                reason: format!(
                    "could not copy an attachment: {reason}. The partial copies were removed"
                ),
                steer: false,
            },
        ),
        E::Queued {
            agent,
            steer,
            attachments,
            wake_note,
            ..
        } => (
            agent.clone(),
            ComposerNote::Queued {
                steer: *steer,
                attachments: *attachments,
                wake_note: wake_note.clone(),
            },
        ),
        E::SteerFailed {
            agent,
            text,
            reason,
            ..
        } => (
            agent.clone(),
            ComposerNote::SteerFailed {
                text: text.clone(),
                reason: reason.clone(),
            },
        ),
        E::TurnCancelled {
            agent,
            item,
            can_resend,
            text,
            attachments,
            input_warning,
        } => (
            agent.clone(),
            ComposerNote::TurnCancelled {
                item: item.clone(),
                can_resend: *can_resend,
                text: text.clone(),
                attachments: attachments.iter().map(view_att).collect(),
                input_warning: input_warning.clone(),
            },
        ),
        E::PromptRestored {
            agent,
            text,
            attachments,
            ..
        } => (
            agent.clone(),
            ComposerNote::PromptRestored {
                text: text.clone(),
                attachments: attachments.iter().map(view_att).collect(),
            },
        ),
        E::CancelRefused { agent, reason } => (
            agent.clone(),
            ComposerNote::CancelRefused {
                reason: reason.clone(),
            },
        ),
        E::CancelFailed { agent, reason } => (
            agent.clone(),
            ComposerNote::CancelFailed {
                reason: reason.clone(),
            },
        ),
        E::Edited { .. } => return None,
    })
}
