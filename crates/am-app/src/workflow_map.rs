//! Maps `am_engine::WorkflowEvent` / `WorkflowSummary` <-> UI workflow types (M24a-F01).
//!
//! Keeps `am_engine` types isolated to `engine_backend.rs` and `workflow_map.rs`.

use crate::workflow::{
    BridgeAction, BridgePlan, ProviderReach, ReplicaAction, ReplicaPlan, ReplicatedFile,
    WorkflowConflict, WorkflowDoc, WorkflowFileEntry, WorkflowNote, WorkflowStatus,
    WorkflowSummary, WorkflowTarget,
};

pub fn summary(s: &am_engine::WorkflowSummary) -> WorkflowSummary {
    WorkflowSummary {
        flagged: s.flagged,
        drift_count: s.drift_count,
        dismissed: s.dismissed,
        has_any_file: s.has_any_file,
        primary_target: s.primary_target.map(WorkflowTarget::from_core),
        primary_name: s.primary_name.clone(),
        parent_file: s.parent_file.clone(),
        half_covered: s.half_covered,
        reach: s.reach.iter().map(ProviderReach::from_core).collect(),
    }
}

pub fn status(s: &am_engine::WorkflowStatus) -> WorkflowStatus {
    WorkflowStatus {
        summary: summary(&s.summary),
        drift: s.drift.clone(),
        master_revision: s.master_revision.clone(),
        revisions: s.revisions.clone(),
        master_changed: s.master_changed,
        files: s
            .files
            .iter()
            .map(|f| WorkflowFileEntry {
                target: WorkflowTarget::from_core(f.target),
                name: f.name.clone(),
                path: f.path.clone(),
            })
            .collect(),
        has_gemini_agent: s.has_gemini_agent,
        gemini_import_verified: s.gemini_import_verified,
    }
}

pub fn event(ev: am_engine::WorkflowEvent) -> WorkflowNote {
    match ev {
        am_engine::WorkflowEvent::Status(s) => WorkflowNote::Status(status(&s)),
        am_engine::WorkflowEvent::DriftPreview(p) => WorkflowNote::DriftPreview(p),
        am_engine::WorkflowEvent::Resolved(r) => WorkflowNote::Resolved(r),
        am_engine::WorkflowEvent::Review(r) => WorkflowNote::Review(r),
        am_engine::WorkflowEvent::Opened(res) => match res {
            am_engine::WorkflowOpenResult::Loaded(loaded) => WorkflowNote::Loaded {
                target: WorkflowTarget::from_core(loaded.target),
                path: loaded.path,
                hash: loaded.hash,
                modified_iso: loaded.modified_iso,
                raw_text: loaded.raw_text,
                doc: WorkflowDoc::from_core(&loaded.doc),
                running_agents: loaded.running_agents,
                replicas: loaded.replicas.iter().map(ReplicaPlan::from_core).collect(),
                claude_bridge: loaded.claude_bridge.as_ref().map(BridgePlan::from_core),
                gemini_bridge: loaded.gemini_bridge.as_ref().map(BridgePlan::from_core),
                status: status(&loaded.status),
            },
            am_engine::WorkflowOpenResult::Missing {
                target,
                path,
                running_agents,
                replicas,
                claude_bridge,
                gemini_bridge,
                status: st,
            } => WorkflowNote::Missing {
                target: WorkflowTarget::from_core(target),
                path,
                running_agents,
                replicas: replicas.iter().map(ReplicaPlan::from_core).collect(),
                claude_bridge: claude_bridge.as_ref().map(BridgePlan::from_core),
                gemini_bridge: gemini_bridge.as_ref().map(BridgePlan::from_core),
                status: status(&st),
            },
            am_engine::WorkflowOpenResult::Refused {
                target,
                path,
                reason,
            } => WorkflowNote::Refused {
                target: WorkflowTarget::from_core(target),
                path,
                reason,
            },
        },
        am_engine::WorkflowEvent::Saved(s) => WorkflowNote::Saved {
            target: WorkflowTarget::from_core(s.target),
            path: s.path,
            hash: s.hash,
            replicated: s
                .replicated
                .into_iter()
                .map(|r| ReplicatedFile {
                    target: WorkflowTarget::from_core(r.target),
                    path: r.path,
                    action: ReplicaAction::from_core(r.action),
                })
                .collect(),
            replicate_warning: s.replicate_warning,
            claude_bridge: s.claude_bridge.as_ref().map(BridgeAction::from_core),
            gemini_bridge: s.gemini_bridge.as_ref().map(BridgeAction::from_core),
            bridge_warning: s.bridge_warning,
            notified_agents: s.notified_agents,
        },
        am_engine::WorkflowEvent::SaveConflict(c) => WorkflowNote::SaveConflict(WorkflowConflict {
            target: WorkflowTarget::from_core(c.target),
            path: c.path,
            disk_hash: c.disk_hash,
            disk_modified: c.disk_modified,
            disk_text: c.disk_text,
        }),
        am_engine::WorkflowEvent::SaveFailed { target, reason } => WorkflowNote::SaveFailed {
            target: WorkflowTarget::from_core(target),
            reason,
        },
    }
}
