//! API shapes for the project workflow file feature (M24a, plan-m24.md §4.7).
//!
//! Plain data types exchanged between `am-engine` and `am-app` via [`crate::EngineCommand`],
//! [`crate::EngineEvent`], and [`crate::FloorView`].

pub use am_core::workflow::{
    BridgeAction, BridgePlan, DiffHunk, LineEnding, ListStyle, ProviderReach, ReachState,
    ReplicaAction, ReplicaPlan, Section, SectionBody, WorkflowDoc, WorkflowTarget,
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
    #[serde(default)]
    pub drift_count: usize,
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
    #[serde(default)]
    pub drift: Vec<WorkflowDrift>,
    /// Safe local revisions, including confirmed missing files. Unsafe or unreadable targets are omitted.
    #[serde(default)]
    pub revisions: Vec<WorkflowRevision>,
    #[serde(default)]
    pub master_revision: Option<WorkflowRevision>,
    #[serde(default)]
    pub master_changed: bool,
}

/// One file replicated alongside a workflow save.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicatedFile {
    pub target: WorkflowTarget,
    pub path: PathBuf,
    pub action: ReplicaAction,
}

/// Payload for [`crate::EngineCommand::WorkflowSave`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSaveRequest {
    pub target: WorkflowTarget,
    pub doc: WorkflowDoc,
    pub expect_hash: Option<String>,
    #[serde(default)]
    pub write_claude_bridge: bool,
    #[serde(default)]
    pub write_gemini_bridge: bool,
    #[serde(default)]
    pub replicate_targets: Vec<WorkflowTarget>,
    pub notify_running: bool,
}

/// Loaded workflow file plus metadata and replication previews.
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
    #[serde(default)]
    pub replicas: Vec<ReplicaPlan>,
    #[serde(default)]
    pub claude_bridge: Option<BridgePlan>,
    #[serde(default)]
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
        #[serde(default)]
        replicas: Vec<ReplicaPlan>,
        #[serde(default)]
        claude_bridge: Option<BridgePlan>,
        #[serde(default)]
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
    #[serde(default)]
    pub replicated: Vec<ReplicatedFile>,
    #[serde(default)]
    pub replicate_warning: Option<String>,
    #[serde(default)]
    pub claude_bridge: Option<BridgeAction>,
    #[serde(default)]
    pub gemini_bridge: Option<BridgeAction>,
    #[serde(default)]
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
    DriftPreview(Result<WorkflowDriftPreview, String>),
    Resolved(WorkflowResolved),
    Review(WorkflowReviewEvent),
    Opened(WorkflowOpenResult),
    Saved(WorkflowSaveResult),
    SaveConflict(WorkflowConflict),
    SaveFailed {
        target: WorkflowTarget,
        reason: String,
    },
}

/// Exact file revision; missing files have neither hash nor modification time.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowRevision {
    pub target: WorkflowTarget,
    pub hash: Option<String>,
    pub modified: Option<std::time::SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowDrift {
    pub target: WorkflowTarget,
    pub name: String,
    pub master: WorkflowRevision,
    pub root: WorkflowRevision,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowDriftPreview {
    pub drift: WorkflowDrift,
    pub master_text: String,
    pub root_text: String,
    pub hunks: Vec<DiffHunk>,
    pub expected: Vec<WorkflowRevision>,
    pub running_agents: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WorkflowResolveAction {
    UseNew,
    Resync,
    Dismiss,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowResolveRequest {
    pub action: WorkflowResolveAction,
    pub source: WorkflowTarget,
    pub destinations: Vec<WorkflowTarget>,
    pub expected: Vec<WorkflowRevision>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowResolutionOutcome {
    pub target: WorkflowTarget,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowResolved {
    pub outcomes: Vec<WorkflowResolutionOutcome>,
    pub remaining: Vec<WorkflowDrift>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WorkflowReviewTarget {
    File(WorkflowTarget),
    Draft,
    Drift(WorkflowTarget),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowReviewDraft {
    pub base: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowReviewReport {
    pub target: WorkflowReviewTarget,
    pub expected_hashes: Vec<WorkflowRevision>,
    pub draft_hash: Option<String>,
    pub provider: String,
    pub model: String,
    pub time: String,
    pub markdown: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WorkflowReviewPhase {
    Preparing,
    Running,
    Completed,
    Cancelled,
    Unavailable,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowReviewEvent {
    pub run_id: String,
    pub phase: WorkflowReviewPhase,
    pub reason: Option<String>,
    pub report: Option<WorkflowReviewReport>,
}
