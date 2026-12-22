//! In-memory demo simulation for project workflow files (M24a-F01, plan-m24.md §5.5).
//!
//! Performs zero real disk I/O. Models missing, template, existing, half-covered, conflict,
//! refused, and read-only SaveFailed states behind `FakeBackend`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use am_core::workflow as core;

use crate::bridge::{EngineCommand, EngineEvent};
use crate::model::{AgentInfo, AgentState, FloorId};
use crate::workflow::{
    ProviderReach, ReplicaAction, ReplicaPlan, ReplicatedFile, WorkflowConflict, WorkflowDoc,
    WorkflowFileEntry, WorkflowNote, WorkflowStatus, WorkflowSummary, WorkflowTarget,
};

#[derive(Debug, Clone)]
pub struct FakeFile {
    pub name: String,
    pub path: PathBuf,
    pub text: String,
    pub hash: String,
    pub modified_iso: Option<String>,
}

pub struct DemoWorkflow {
    pub root: PathBuf,
    pub files: HashMap<WorkflowTarget, FakeFile>,
    pub gemini_md: Option<String>,
    pub parent_file: Option<PathBuf>,
    pub dismissed: bool,
    pub read_only_reason: Option<String>,
    pub refused: HashMap<WorkflowTarget, String>,
    seq: u64,
    drift_dismissed: HashMap<WorkflowTarget, String>,
    review_report: Option<crate::workflow::WorkflowReviewReport>,
    master_changed: bool,
}

fn demo_hash(bytes: &[u8]) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in bytes {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b);
    }
    format!("{h1:016x}{h2:016x}")
}

impl DemoWorkflow {
    pub fn seed(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            files: HashMap::new(),
            gemini_md: None,
            parent_file: None,
            dismissed: false,
            read_only_reason: None,
            refused: HashMap::new(),
            seq: 1,
            drift_dismissed: HashMap::new(),
            review_report: None,
            master_changed: false,
        }
    }

    pub fn path_for(&self, target: WorkflowTarget) -> PathBuf {
        match target {
            WorkflowTarget::SavedConfigMd => self.root.join(".agentmonitor").join("savedconfig.md"),
            WorkflowTarget::AgentsMd => self.root.join("AGENTS.md"),
            WorkflowTarget::ClaudeMd => self.root.join("CLAUDE.md"),
            WorkflowTarget::DotClaudeMd => self.root.join(".claude").join("CLAUDE.md"),
            WorkflowTarget::GeminiMd => self.root.join("GEMINI.md"),
        }
    }

    fn text_for(&self, target: WorkflowTarget) -> Option<&str> {
        if let Some(f) = self.files.get(&target) {
            return Some(f.text.as_str());
        }
        if target == WorkflowTarget::GeminiMd {
            return self.gemini_md.as_deref();
        }
        None
    }

    pub fn set_file(&mut self, target: WorkflowTarget, text: impl Into<String>) {
        let text = text.into();
        if target == WorkflowTarget::GeminiMd {
            self.gemini_md = Some(text.clone());
        }
        let hash = demo_hash(text.as_bytes());
        if target == WorkflowTarget::SavedConfigMd
            && self.files.get(&target).is_some_and(|f| f.hash != hash)
        {
            self.master_changed = true;
        }
        if self
            .drift_dismissed
            .get(&target)
            .is_some_and(|old| old != &hash)
        {
            self.drift_dismissed.remove(&target);
        }
        let name = target.default_name().to_owned();
        let path = self.path_for(target);
        self.seq += 1;
        let modified_iso = chrono::DateTime::from_timestamp(1_797_689_600 + self.seq as i64, 0)
            .map(|t| t.to_rfc3339());
        self.files.insert(
            target,
            FakeFile {
                name,
                path,
                text,
                hash,
                modified_iso,
            },
        );
    }

    pub fn auto_replicate(&mut self, agents: &[&AgentInfo]) {
        let Some(src_text) = [
            WorkflowTarget::SavedConfigMd,
            WorkflowTarget::AgentsMd,
            WorkflowTarget::ClaudeMd,
            WorkflowTarget::DotClaudeMd,
        ]
        .into_iter()
        .find_map(|t| self.files.get(&t).map(|f| f.text.clone())) else {
            return;
        };
        let providers: Vec<String> = agents
            .iter()
            .filter(|a| !a.is_archived() && !a.assist)
            .map(|a| core::canonical_provider(a.provider.id()))
            .collect();
        for core_t in core::needed_replica_targets(&providers, false) {
            let t = WorkflowTarget::from_core(core_t);
            let exists = match t {
                WorkflowTarget::ClaudeMd => {
                    self.files.contains_key(&WorkflowTarget::ClaudeMd)
                        || self.files.contains_key(&WorkflowTarget::DotClaudeMd)
                }
                WorkflowTarget::GeminiMd => self.text_for(WorkflowTarget::GeminiMd).is_some(),
                _ => self.files.contains_key(&t),
            };
            if !exists {
                self.set_file(t, src_text.clone());
            }
        }
    }

    fn revision(&self, target: WorkflowTarget) -> crate::workflow::WorkflowRevision {
        let file = self.files.get(&target);
        crate::workflow::WorkflowRevision {
            target: target.to_core(),
            hash: file.map(|f| f.hash.clone()),
            modified: file
                .and_then(|f| f.modified_iso.as_deref())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(std::time::SystemTime::from),
        }
    }

    fn drifts(&self) -> Vec<crate::workflow::WorkflowDrift> {
        let master = self.revision(WorkflowTarget::SavedConfigMd);
        let Some(master_hash) = &master.hash else {
            return vec![];
        };
        [
            WorkflowTarget::AgentsMd,
            WorkflowTarget::ClaudeMd,
            WorkflowTarget::DotClaudeMd,
        ]
        .into_iter()
        .filter_map(|target| {
            let root = self.revision(target);
            let hash = root.hash.as_ref()?;
            (root.modified > master.modified
                && hash != master_hash
                && self.drift_dismissed.get(&target) != Some(hash))
            .then(|| crate::workflow::WorkflowDrift {
                target: target.to_core(),
                name: target.default_name().into(),
                master: master.clone(),
                root,
            })
        })
        .collect()
    }

    pub fn status(&self, agents: &[&AgentInfo]) -> WorkflowStatus {
        let providers: Vec<String> = agents
            .iter()
            .filter(|a| !a.is_archived())
            .map(|a| a.provider.id().to_owned())
            .collect();
        let has_gemini_agent = providers
            .iter()
            .any(|p| core::canonical_provider(p) == "gemini");

        let claude_imports_agents = self
            .files
            .get(&WorkflowTarget::ClaudeMd)
            .is_some_and(|f| core::has_agents_import(&f.text))
            || self
                .files
                .get(&WorkflowTarget::DotClaudeMd)
                .is_some_and(|f| core::has_agents_import(&f.text));
        let gemini_text = self.text_for(WorkflowTarget::GeminiMd);
        let gemini_imports_agents = gemini_text.is_some_and(core::has_agents_import);
        let ref_text = self
            .text_for(WorkflowTarget::SavedConfigMd)
            .or_else(|| self.text_for(WorkflowTarget::AgentsMd));
        let claude_text = self
            .text_for(WorkflowTarget::ClaudeMd)
            .or_else(|| self.text_for(WorkflowTarget::DotClaudeMd));
        let claude_matches_agents = match (ref_text, claude_text) {
            (Some(r), Some(c)) => r == c,
            _ => false,
        };
        let gemini_matches_agents = match (ref_text, gemini_text) {
            (Some(r), Some(g)) => r == g,
            _ => false,
        };
        let parent_claude_md = self
            .parent_file
            .as_ref()
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| core::is_claude_md_name(&n.to_string_lossy()))
            })
            .cloned();

        let facts = core::ScanFacts {
            saved_config_md: self
                .files
                .get(&WorkflowTarget::SavedConfigMd)
                .map(|f| f.name.clone()),
            agents_md: self
                .files
                .get(&WorkflowTarget::AgentsMd)
                .map(|f| f.name.clone()),
            claude_md: self
                .files
                .get(&WorkflowTarget::ClaudeMd)
                .map(|f| f.name.clone()),
            dot_claude_md: self
                .files
                .get(&WorkflowTarget::DotClaudeMd)
                .map(|f| f.name.clone()),
            gemini_md: gemini_text.map(|_| "GEMINI.md".into()),
            claude_imports_agents,
            gemini_imports_agents,
            claude_matches_agents,
            gemini_matches_agents,
            parent_claude_md,
            parent_file: self.parent_file.clone(),
        };

        let reach: Vec<ProviderReach> =
            core::compute_reach(&providers, &facts, core::GEMINI_IMPORT_VERIFIED)
                .iter()
                .map(ProviderReach::from_core)
                .collect();
        let core_reach = core::compute_reach(&providers, &facts, core::GEMINI_IMPORT_VERIFIED);
        let half_covered = core::is_half_covered(&facts, &core_reach);

        let has_any_file = facts.saved_config_md.is_some()
            || facts.agents_md.is_some()
            || facts.claude_md.is_some()
            || facts.dot_claude_md.is_some();
        let primary_target = [
            WorkflowTarget::SavedConfigMd,
            WorkflowTarget::AgentsMd,
            WorkflowTarget::ClaudeMd,
            WorkflowTarget::DotClaudeMd,
        ]
        .into_iter()
        .find(|t| self.files.contains_key(t));
        let primary_name = primary_target.and_then(|t| self.files.get(&t).map(|f| f.name.clone()));

        let mut files = Vec::new();
        for t in [
            WorkflowTarget::SavedConfigMd,
            WorkflowTarget::AgentsMd,
            WorkflowTarget::ClaudeMd,
            WorkflowTarget::DotClaudeMd,
        ] {
            if let Some(f) = self.files.get(&t) {
                files.push(WorkflowFileEntry {
                    target: t,
                    name: f.name.clone(),
                    path: f.path.clone(),
                });
            }
        }

        WorkflowStatus {
            summary: WorkflowSummary {
                flagged: !has_any_file && !self.dismissed,
                drift_count: self.drifts().len(),
                dismissed: self.dismissed,
                has_any_file,
                primary_target,
                primary_name,
                parent_file: self.parent_file.clone(),
                half_covered,
                reach,
            },
            files,
            drift: self.drifts(),
            revisions: [
                WorkflowTarget::SavedConfigMd,
                WorkflowTarget::AgentsMd,
                WorkflowTarget::ClaudeMd,
                WorkflowTarget::DotClaudeMd,
            ]
            .into_iter()
            .filter(|target| !self.refused.contains_key(target))
            .map(|target| self.revision(target))
            .collect(),
            master_revision: self
                .files
                .contains_key(&WorkflowTarget::SavedConfigMd)
                .then(|| self.revision(WorkflowTarget::SavedConfigMd)),
            master_changed: self.master_changed,
            has_gemini_agent,
            gemini_import_verified: core::GEMINI_IMPORT_VERIFIED,
        }
    }

    pub fn summary(&self, agents: &[&AgentInfo]) -> WorkflowSummary {
        self.status(agents).summary
    }

    fn replica_previews(
        &self,
        target: WorkflowTarget,
        opened_text: Option<&str>,
        agents: &[&AgentInfo],
    ) -> Vec<ReplicaPlan> {
        let floor_providers: Vec<String> = agents
            .iter()
            .filter(|a| !a.is_archived() && !a.assist)
            .map(|a| core::canonical_provider(a.provider.id()))
            .collect();
        let has_gemini_agent = floor_providers.iter().any(|p| p == "gemini");

        let candidates: Vec<WorkflowTarget> = if target == WorkflowTarget::SavedConfigMd {
            let mut list: Vec<WorkflowTarget> =
                core::needed_replica_targets(&floor_providers, true)
                    .into_iter()
                    .map(WorkflowTarget::from_core)
                    .collect();
            if self.text_for(WorkflowTarget::GeminiMd).is_some()
                && !list.contains(&WorkflowTarget::GeminiMd)
            {
                list.push(WorkflowTarget::GeminiMd);
            }
            list
        } else {
            let needed: Vec<WorkflowTarget> = core::needed_replica_targets(&floor_providers, false)
                .into_iter()
                .map(WorkflowTarget::from_core)
                .collect();
            let mut list = Vec::new();
            if (needed.contains(&WorkflowTarget::AgentsMd)
                || self.files.contains_key(&WorkflowTarget::AgentsMd))
                && target != WorkflowTarget::AgentsMd
            {
                list.push(WorkflowTarget::AgentsMd);
            }
            let claude_partner = if self.files.contains_key(&WorkflowTarget::ClaudeMd) {
                Some(WorkflowTarget::ClaudeMd)
            } else if self.files.contains_key(&WorkflowTarget::DotClaudeMd) {
                Some(WorkflowTarget::DotClaudeMd)
            } else if needed.contains(&WorkflowTarget::ClaudeMd) {
                Some(WorkflowTarget::ClaudeMd)
            } else {
                None
            };
            if let Some(ct) = claude_partner {
                if ct != target {
                    list.push(ct);
                }
            }
            if (has_gemini_agent
                || needed.contains(&WorkflowTarget::GeminiMd)
                || self.text_for(WorkflowTarget::GeminiMd).is_some())
                && target != WorkflowTarget::GeminiMd
            {
                list.push(WorkflowTarget::GeminiMd);
            }
            list
        };

        candidates
            .into_iter()
            .filter(|&t| t != target)
            .map(|t| {
                let existing = self.text_for(t);
                let exists = existing.is_some();
                let matches_source =
                    matches!((opened_text, existing), (Some(src), Some(eb)) if src == eb);
                ReplicaPlan::from_core(&core::plan_replica(
                    t.to_core(),
                    t.default_name(),
                    exists,
                    matches_source,
                    false,
                ))
            })
            .collect()
    }

    pub fn handle(
        &mut self,
        fid: FloorId,
        cmd: &EngineCommand,
        agents: &[&AgentInfo],
    ) -> Option<(Vec<EngineEvent>, bool, usize)> {
        let running_agents = agents
            .iter()
            .filter(|a| !a.is_archived() && !a.assist && a.state != AgentState::Paused)
            .count();

        match cmd {
            EngineCommand::WorkflowDriftPreview { target, revision } => {
                let target = WorkflowTarget::from_core(*target);
                let result = (|| {
                    if ![
                        WorkflowTarget::AgentsMd,
                        WorkflowTarget::ClaudeMd,
                        WorkflowTarget::DotClaudeMd,
                    ]
                    .contains(&target)
                        || self.revision(target) != *revision
                    {
                        return Err("Workflow revision changed".to_owned());
                    }
                    let master_text = self
                        .text_for(WorkflowTarget::SavedConfigMd)
                        .ok_or("Master missing")?
                        .to_owned();
                    let root_text = self.text_for(target).ok_or("Root missing")?.to_owned();
                    let drift = crate::workflow::WorkflowDrift {
                        target: target.to_core(),
                        name: target.default_name().into(),
                        master: self.revision(WorkflowTarget::SavedConfigMd),
                        root: revision.clone(),
                    };
                    let hunks = core::diff_hunks(&master_text, &root_text, 3);
                    let expected = [
                        WorkflowTarget::SavedConfigMd,
                        WorkflowTarget::AgentsMd,
                        WorkflowTarget::ClaudeMd,
                        WorkflowTarget::DotClaudeMd,
                    ]
                    .into_iter()
                    .map(|t| self.revision(t))
                    .filter(|r| r.hash.is_some())
                    .collect();
                    Ok(crate::workflow::WorkflowDriftPreview {
                        drift,
                        master_text,
                        root_text,
                        hunks,
                        expected,
                        running_agents,
                    })
                })();
                Some((
                    vec![EngineEvent::Workflow {
                        floor: fid,
                        note: WorkflowNote::DriftPreview(result),
                    }],
                    false,
                    0,
                ))
            }
            EngineCommand::WorkflowResolve(req) => {
                use crate::workflow::{WorkflowResolveAction as Action, WorkflowResolved};
                let source = WorkflowTarget::from_core(req.source);
                let stale = req
                    .expected
                    .iter()
                    .any(|r| self.revision(WorkflowTarget::from_core(r.target)) != *r);
                let error = if stale {
                    Some("Workflow revision changed".to_owned())
                } else {
                    None
                };
                let mut outcomes = Vec::new();
                if !stale {
                    let destinations = if req.action == Action::UseNew {
                        std::iter::once(WorkflowTarget::SavedConfigMd)
                            .chain(
                                req.destinations
                                    .iter()
                                    .copied()
                                    .map(WorkflowTarget::from_core),
                            )
                            .collect::<Vec<_>>()
                    } else {
                        req.destinations
                            .iter()
                            .copied()
                            .map(WorkflowTarget::from_core)
                            .collect()
                    };
                    let text = self
                        .text_for(if req.action == Action::UseNew {
                            source
                        } else {
                            WorkflowTarget::SavedConfigMd
                        })
                        .map(str::to_owned);
                    for target in destinations {
                        if req.action == Action::Dismiss {
                            if let Some(hash) = self.revision(target).hash {
                                self.drift_dismissed.insert(target, hash);
                            }
                        } else if let Some(text) = &text {
                            self.set_file(target, text.clone());
                        }
                        outcomes.push(am_engine::WorkflowResolutionOutcome {
                            target: target.to_core(),
                            error: None,
                        });
                    }
                }
                let master = self.revision(WorkflowTarget::SavedConfigMd);
                let remaining = [
                    WorkflowTarget::AgentsMd,
                    WorkflowTarget::ClaudeMd,
                    WorkflowTarget::DotClaudeMd,
                ]
                .into_iter()
                .filter_map(|t| {
                    let root = self.revision(t);
                    (root.hash.is_some() && root.hash != master.hash).then(|| {
                        crate::workflow::WorkflowDrift {
                            target: t.to_core(),
                            name: t.default_name().into(),
                            master: master.clone(),
                            root,
                        }
                    })
                })
                .collect();
                let result = WorkflowResolved {
                    outcomes,
                    remaining,
                    error,
                };
                Some((
                    vec![
                        EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::Resolved(result),
                        },
                        EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::Status(self.status(agents)),
                        },
                    ],
                    true,
                    0,
                ))
            }
            EngineCommand::WorkflowReviewStart {
                request,
                target,
                expected_hashes,
                draft,
                provider,
                model,
            } => {
                use crate::workflow::{
                    WorkflowReviewEvent, WorkflowReviewPhase, WorkflowReviewReport,
                };
                let stale = expected_hashes
                    .iter()
                    .any(|r| self.revision(WorkflowTarget::from_core(r.target)).hash != r.hash);
                let report = (!stale).then(|| WorkflowReviewReport { target: *target, expected_hashes: expected_hashes.clone(), draft_hash: draft.as_ref().map(|d| am_core::prd_template::sha(d.text.as_bytes())), provider: provider.clone(), model: model.clone(), time: chrono::Utc::now().to_rfc3339(), markdown: "## Issues\nDemo review: consolidate overlapping rules.\n\n```workflow-rewrite\n# Workflow\n\n## Rules\n\n- Verify changes before saving.\n```".into() });
                if let Some(report) = &report {
                    self.review_report = Some(report.clone());
                }
                let phase = if stale {
                    WorkflowReviewPhase::Failed
                } else {
                    WorkflowReviewPhase::Completed
                };
                let events = [
                    WorkflowReviewPhase::Preparing,
                    WorkflowReviewPhase::Running,
                    phase,
                ]
                .into_iter()
                .map(|phase| EngineEvent::Workflow {
                    floor: fid,
                    note: WorkflowNote::Review(WorkflowReviewEvent {
                        run_id: request.clone(),
                        report: (phase == WorkflowReviewPhase::Completed)
                            .then(|| report.clone())
                            .flatten(),
                        reason: (phase == WorkflowReviewPhase::Failed)
                            .then(|| "Workflow changed".into()),
                        phase,
                    }),
                })
                .collect();
                Some((events, false, 0))
            }
            EngineCommand::WorkflowReviewCancel { run_id } => Some((
                vec![EngineEvent::Workflow {
                    floor: fid,
                    note: WorkflowNote::Review(crate::workflow::WorkflowReviewEvent {
                        run_id: run_id.clone(),
                        phase: crate::workflow::WorkflowReviewPhase::Cancelled,
                        reason: None,
                        report: None,
                    }),
                }],
                false,
                0,
            )),
            EngineCommand::WorkflowReviewLast => Some((
                vec![EngineEvent::Workflow {
                    floor: fid,
                    note: WorkflowNote::Review(crate::workflow::WorkflowReviewEvent {
                        run_id: String::new(),
                        phase: if self.review_report.is_some() {
                            crate::workflow::WorkflowReviewPhase::Completed
                        } else {
                            crate::workflow::WorkflowReviewPhase::Unavailable
                        },
                        reason: None,
                        report: self.review_report.clone(),
                    }),
                }],
                false,
                0,
            )),
            EngineCommand::WorkflowStatus => {
                self.auto_replicate(agents);
                let st = self.status(agents);
                Some((
                    vec![EngineEvent::Workflow {
                        floor: fid,
                        note: WorkflowNote::Status(st),
                    }],
                    false,
                    0,
                ))
            }
            EngineCommand::WorkflowDismissFlag { dismissed } => {
                self.dismissed = *dismissed;
                self.auto_replicate(agents);
                let st = self.status(agents);
                Some((
                    vec![EngineEvent::Workflow {
                        floor: fid,
                        note: WorkflowNote::Status(st),
                    }],
                    true,
                    0,
                ))
            }
            EngineCommand::WorkflowOpen { target } => {
                let target = WorkflowTarget::from_core(*target);
                self.auto_replicate(agents);
                let st = self.status(agents);
                if let Some(reason) = self.refused.get(&target) {
                    return Some((
                        vec![EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::Refused {
                                target,
                                path: self.path_for(target),
                                reason: reason.clone(),
                            },
                        }],
                        false,
                        0,
                    ));
                }
                if let Some(file) = self.files.get(&target).cloned() {
                    let parsed = core::parse(&file.text);
                    let replicas = self.replica_previews(target, Some(&file.text), agents);
                    Some((
                        vec![EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::Loaded {
                                target,
                                path: file.path,
                                hash: file.hash,
                                modified_iso: file.modified_iso,
                                raw_text: file.text,
                                doc: WorkflowDoc::from_core(&parsed),
                                running_agents,
                                replicas,
                                claude_bridge: None,
                                gemini_bridge: None,
                                status: st,
                            },
                        }],
                        false,
                        0,
                    ))
                } else {
                    let replicas = self.replica_previews(target, None, agents);
                    Some((
                        vec![EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::Missing {
                                target,
                                path: self.path_for(target),
                                running_agents,
                                replicas,
                                claude_bridge: None,
                                gemini_bridge: None,
                                status: st,
                            },
                        }],
                        false,
                        0,
                    ))
                }
            }
            EngineCommand::WorkflowSave(req) => {
                let target = WorkflowTarget::from_core(req.target);
                let path = self.path_for(target);
                if let Some(reason) = &self.read_only_reason {
                    return Some((
                        vec![EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::SaveFailed {
                                target,
                                reason: reason.clone(),
                            },
                        }],
                        false,
                        0,
                    ));
                }
                let current = self.files.get(&target);
                match (&req.expect_hash, current) {
                    (None, Some(disk)) => {
                        return Some((
                            vec![EngineEvent::Workflow {
                                floor: fid,
                                note: WorkflowNote::SaveConflict(WorkflowConflict {
                                    target,
                                    path,
                                    disk_hash: Some(disk.hash.clone()),
                                    disk_modified: disk.modified_iso.clone(),
                                    disk_text: Some(disk.text.clone()),
                                }),
                            }],
                            false,
                            0,
                        ));
                    }
                    (Some(_), None) => {
                        return Some((
                            vec![EngineEvent::Workflow {
                                floor: fid,
                                note: WorkflowNote::SaveConflict(WorkflowConflict {
                                    target,
                                    path,
                                    disk_hash: None,
                                    disk_modified: None,
                                    disk_text: None,
                                }),
                            }],
                            false,
                            0,
                        ));
                    }
                    (Some(expected), Some(disk)) if *expected != disk.hash => {
                        return Some((
                            vec![EngineEvent::Workflow {
                                floor: fid,
                                note: WorkflowNote::SaveConflict(WorkflowConflict {
                                    target,
                                    path,
                                    disk_hash: Some(disk.hash.clone()),
                                    disk_modified: disk.modified_iso.clone(),
                                    disk_text: Some(disk.text.clone()),
                                }),
                            }],
                            false,
                            0,
                        ));
                    }
                    _ => {}
                }

                let rendered = core::render(&req.doc);
                self.set_file(target, rendered.clone());
                let new_hash = self
                    .files
                    .get(&target)
                    .map(|f| f.hash.clone())
                    .unwrap_or_default();

                let mut replicated = Vec::new();
                let mut seen = Vec::new();
                for raw_t in &req.replicate_targets {
                    let rt = WorkflowTarget::from_core(*raw_t);
                    if rt == target || seen.contains(&rt) {
                        continue;
                    }
                    seen.push(rt);
                    let action = match self.text_for(rt) {
                        None => ReplicaAction::Create,
                        Some(existing) if existing == rendered => ReplicaAction::UpToDate,
                        Some(_) => ReplicaAction::Update,
                    };
                    if action != ReplicaAction::UpToDate {
                        self.set_file(rt, rendered.clone());
                    }
                    replicated.push(ReplicatedFile {
                        target: rt,
                        path: self.path_for(rt),
                        action,
                    });
                }

                let notified = if req.notify_running {
                    running_agents
                } else {
                    0
                };
                let st = self.status(agents);
                Some((
                    vec![
                        EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::Saved {
                                target,
                                path,
                                hash: new_hash,
                                replicated,
                                replicate_warning: None,
                                claude_bridge: None,
                                gemini_bridge: None,
                                bridge_warning: None,
                                notified_agents: notified,
                            },
                        },
                        EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::Status(st),
                        },
                    ],
                    true,
                    notified,
                ))
            }
            _ => None,
        }
    }
}
