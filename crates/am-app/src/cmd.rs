//! Builds the engine's own commands from the UI's `model` types (architecture review item 4).
//!
//! There is one command type, `am_engine::EngineCommand`. Commands whose payload is a plain
//! string or number are built at the call site; the ones whose payload is a UI type (an agent
//! form, a card status, a guard command, attachment chips) are built here, and the demo backend
//! reads them back with the `*_from_*` functions.

use std::path::PathBuf;

use am_core::attachment::AttachmentRef;
use am_core::board::{CardPatch, Status as CoreStatus};
use am_core::queue::{Delivery, MoveTo as CoreMove};
use am_core::registry::{AgentPatch, NewAgent, PermissionMode as CorePerm};
use am_engine::EngineCommand;

use crate::model::{AgentSpec, AttachDraft, CardStatus, GuardCmd, MoveTo, PermissionMode};

pub fn perm_to_core(p: PermissionMode) -> CorePerm {
    match p {
        PermissionMode::Ask => CorePerm::Ask,
        PermissionMode::AcceptEdits => CorePerm::AcceptEdits,
    }
}

pub fn perm_from_core(p: CorePerm) -> PermissionMode {
    match p {
        CorePerm::Ask => PermissionMode::Ask,
        CorePerm::AcceptEdits => PermissionMode::AcceptEdits,
        // Milestone 13 migrates `Bypass` away (it becomes a skip override). A leftover one shows
        // as the default mode "Ask"; the skip badge and the override card carry the real value.
        CorePerm::Bypass => PermissionMode::Ask,
    }
}

pub fn status_from_core(s: CoreStatus) -> CardStatus {
    match s {
        CoreStatus::Todo => CardStatus::Todo,
        CoreStatus::Doing => CardStatus::Doing,
        CoreStatus::Blocked => CardStatus::Blocked,
        CoreStatus::Done => CardStatus::Done,
    }
}

pub fn status_to_core(s: CardStatus) -> CoreStatus {
    match s {
        CardStatus::Todo => CoreStatus::Todo,
        CardStatus::Doing => CoreStatus::Doing,
        CardStatus::Blocked => CoreStatus::Blocked,
        CardStatus::Done => CoreStatus::Done,
    }
}

pub fn move_to_core(m: MoveTo) -> CoreMove {
    match m {
        MoveTo::Top => CoreMove::Top,
        MoveTo::Up => CoreMove::Up,
        MoveTo::Down => CoreMove::Down,
    }
}

pub fn move_from_core(m: CoreMove) -> MoveTo {
    match m {
        CoreMove::Top => MoveTo::Top,
        CoreMove::Up => MoveTo::Up,
        CoreMove::Down => MoveTo::Down,
    }
}

pub fn create_agent(s: &AgentSpec) -> EngineCommand {
    EngineCommand::CreateAgent(NewAgent {
        name: s.name.clone(),
        cwd: PathBuf::from(&s.cwd),
        provider: s.provider.id().into(),
        model: s.model.clone(),
        role: s.role.clone(),
        goal: s.goal.clone(),
        permission_mode: perm_to_core(s.permission),
        skip_permissions: s.skip_override,
        ..Default::default()
    })
}

pub fn update_agent(s: &AgentSpec) -> EngineCommand {
    EngineCommand::EditAgent {
        id: s.id.clone(),
        patch: AgentPatch {
            name: Some(s.name.clone()),
            cwd: Some(PathBuf::from(&s.cwd)),
            provider: Some(s.provider.id().into()),
            model: Some(s.model.clone()),
            role: Some(s.role.clone()),
            goal: Some(s.goal.clone()),
            permission_mode: Some(perm_to_core(s.permission)),
            command: None,
            allow_api_keys: None,
            // Outer `Some` always: "Use provider setting" (`None`) removes the field (F21.3b).
            skip_permissions: Some(s.skip_override),
        },
    }
}

pub fn board_create(
    title: String,
    status: CardStatus,
    assignee: Option<String>,
    priority: Option<u8>,
    deps: Vec<String>,
) -> EngineCommand {
    EngineCommand::BoardCreate {
        title,
        status: status_to_core(status),
        assignee,
        priority: priority.map(i64::from),
        deps,
    }
}

pub fn board_move(card: String, to: CardStatus) -> EngineCommand {
    EngineCommand::BoardMove {
        card,
        to: status_to_core(to),
    }
}

/// `Some(None)` clears the assignee or priority.
pub fn board_edit(
    card: String,
    title: Option<String>,
    assignee: Option<Option<String>>,
    priority: Option<Option<u8>>,
    deps: Option<Vec<String>>,
) -> EngineCommand {
    EngineCommand::BoardEdit {
        card,
        patch: CardPatch {
            title,
            assignee,
            priority: priority.map(|p| p.map(i64::from)),
            deps,
        },
    }
}

pub fn guard(c: GuardCmd) -> EngineCommand {
    EngineCommand::Guard(crate::guard_map::map_guard_cmd(c))
}

fn refs(attachments: &[AttachDraft]) -> Vec<AttachmentRef> {
    attachments
        .iter()
        .map(|a| AttachmentRef {
            path: a.path.clone(),
            name: Some(a.name.clone()),
        })
        .collect()
}

/// A queued message ("Send": delivered when the agent is idle); `top` is "Add to top".
pub fn queue_add(
    agent: String,
    text: String,
    top: bool,
    attachments: &[AttachDraft],
) -> EngineCommand {
    EngineCommand::QueueAdd {
        agent,
        text,
        attachments: refs(attachments),
        delivery: Delivery::Idle,
        top,
    }
}

/// A forced message ("Steer": delivered now, ahead of the queue).
pub fn queue_steer(agent: String, text: String, attachments: &[AttachDraft]) -> EngineCommand {
    EngineCommand::QueueAdd {
        agent,
        text,
        attachments: refs(attachments),
        delivery: Delivery::Now,
        top: false,
    }
}

/// The user's own edit: text and, when given, the full wanted attachment list.
pub fn queue_edit(
    agent: String,
    item: String,
    text: String,
    attachments: Option<&[AttachDraft]>,
) -> EngineCommand {
    EngineCommand::QueueEdit {
        agent,
        item,
        text,
        attachments: attachments.map(refs),
    }
}

pub fn queue_move(agent: String, item: String, to: MoveTo) -> EngineCommand {
    EngineCommand::QueueMove {
        agent,
        item,
        to: move_to_core(to),
    }
}

/// A post by the user in the chat or in a thread (`to` empty: the orchestrator; `["all"]`: the
/// whole floor). `chosen` answers a card question with options.
pub fn chat_post(
    to: Vec<String>,
    text: String,
    attachments: &[AttachDraft],
    in_reply_to: Option<String>,
    chosen: Vec<usize>,
) -> EngineCommand {
    EngineCommand::ChatPost {
        to,
        text,
        attachments: refs(attachments),
        in_reply_to,
        chosen,
    }
}
