//! API shapes for the project workflow file feature (M24a, plan-m24.md §4.7).
//!
//! Plain data types exchanged between `am-engine` and `am-app` via [`crate::EngineCommand`],
//! [`crate::EngineEvent`], and [`crate::FloorView`].

pub use am_core::workflow::{
    BridgeAction, BridgePlan, LineEnding, ListStyle, ProviderReach, ReachState, Section,
    SectionBody, WorkflowDoc, WorkflowTarget,
};
use std::path::PathBuf;

/// Compact workflow status included on [`crate::FloorView`] for tab marks and floor header.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSummary {
    pub flagged: bool,
    pub dismissed: bool,
    pub has_any_file: bool,
    pub primary_target: Option<WorkflowTarget>,
    pub primary_name: Option<String>,
    pub parent_file: Option<PathBuf>,
    pub half_covered: bool,
    pub reach: Vec<ProviderReach>,
}

/// One existing root/dot-claude workflow file found on disk.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowFileEntry {
    pub target: WorkflowTarget,
    pub name: String,
    pub path: PathBuf,
}

/// Full workflow scan result for the Workflow screen and Save Review modal.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStatus {
    pub summary: WorkflowSummary,
    pub files: Vec<WorkflowFileEntry>,
    pub has_gemini_agent: bool,
    pub gemini_import_verified: bool,
}

/// Payload for [`crate::EngineCommand::WorkflowSave`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSaveRequest {
    pub target: WorkflowTarget,
    pub doc: WorkflowDoc,
    pub expect_hash: Option<String>,
    pub write_claude_bridge: bool,
    pub write_gemini_bridge: bool,
    pub notify_running: bool,
}

/// Loaded workflow file plus metadata and bridge previews.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowLoaded {
    pub target: WorkflowTarget,
    pub path: PathBuf,
    pub hash: String,
    pub modified_iso: Option<String>,
    pub raw_text: String,
    pub doc: WorkflowDoc,
    pub running_agents: usize,
    pub claude_bridge: Option<BridgePlan>,
    pub gemini_bridge: Option<BridgePlan>,
    pub status: WorkflowStatus,
}

/// Answer to [`crate::EngineCommand::WorkflowOpen`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)]
pub enum WorkflowOpenResult {
    Loaded(Box<WorkflowLoaded>),
    Missing {
        target: WorkflowTarget,
        path: PathBuf,
        running_agents: usize,
        claude_bridge: Option<BridgePlan>,
        gemini_bridge: Option<BridgePlan>,
        status: WorkflowStatus,
    },
    Refused {
        target: WorkflowTarget,
        path: PathBuf,
        reason: String,
    },
}

/// Answer to a successful [`crate::EngineCommand::WorkflowSave`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSaveResult {
    pub target: WorkflowTarget,
    pub path: PathBuf,
    pub hash: String,
    pub claude_bridge: Option<BridgeAction>,
    pub gemini_bridge: Option<BridgeAction>,
    pub bridge_warning: Option<String>,
    pub notified_agents: usize,
}

/// Disk state returned when [`crate::EngineCommand::WorkflowSave`] hits a hash/existence conflict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowConflict {
    pub target: WorkflowTarget,
    pub path: PathBuf,
    pub disk_hash: Option<String>,
    pub disk_modified: Option<String>,
    pub disk_text: Option<String>,
}

/// Events emitted by the workflow module (`EngineEvent::Workflow`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)]
pub enum WorkflowEvent {
    Status(WorkflowStatus),
    Opened(WorkflowOpenResult),
    Saved(WorkflowSaveResult),
    SaveConflict(WorkflowConflict),
    SaveFailed {
        target: WorkflowTarget,
        reason: String,
    },
}
