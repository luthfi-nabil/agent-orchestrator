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
    BridgeAction, BridgePlan, ProviderReach, WorkflowConflict, WorkflowDoc, WorkflowFileEntry,
    WorkflowNote, WorkflowStatus, WorkflowSummary, WorkflowTarget,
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
        }
    }

    pub fn path_for(&self, target: WorkflowTarget) -> PathBuf {
        match target {
            WorkflowTarget::AgentsMd => self.root.join("AGENTS.md"),
            WorkflowTarget::ClaudeMd => self.root.join("CLAUDE.md"),
            WorkflowTarget::DotClaudeMd => self.root.join(".claude").join("CLAUDE.md"),
        }
    }

    pub fn set_file(&mut self, target: WorkflowTarget, text: impl Into<String>) {
        let text = text.into();
        let hash = demo_hash(text.as_bytes());
        let name = target.default_name().to_owned();
        let path = self.path_for(target);
        self.seq += 1;
        let modified_iso = Some(format!("2026-12-19T14:{:02}:00Z", self.seq % 60));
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
            .is_some_and(|f| core::has_agents_import(&f.text));
        let gemini_imports_agents = self
            .gemini_md
            .as_deref()
            .is_some_and(core::has_agents_import);
        let parent_claude_md = self
            .parent_file
            .as_ref()
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| core::is_claude_md_name(&n.to_string_lossy()))
            })
            .cloned();

        let facts = core::ScanFacts {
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
            gemini_md: self.gemini_md.as_ref().map(|_| "GEMINI.md".into()),
            claude_imports_agents,
            gemini_imports_agents,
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

        let has_any_file = !self.files.is_empty();
        let primary_target = [
            WorkflowTarget::AgentsMd,
            WorkflowTarget::ClaudeMd,
            WorkflowTarget::DotClaudeMd,
        ]
        .into_iter()
        .find(|t| self.files.contains_key(t));
        let primary_name = primary_target.and_then(|t| self.files.get(&t).map(|f| f.name.clone()));

        let mut files = Vec::new();
        for t in [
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
                dismissed: self.dismissed,
                has_any_file,
                primary_target,
                primary_name,
                parent_file: self.parent_file.clone(),
                half_covered,
                reach,
            },
            files,
            has_gemini_agent,
            gemini_import_verified: core::GEMINI_IMPORT_VERIFIED,
        }
    }

    pub fn summary(&self, agents: &[&AgentInfo]) -> WorkflowSummary {
        self.status(agents).summary
    }

    fn bridge_plans(
        &self,
        target: WorkflowTarget,
        has_gemini_agent: bool,
        eol: core::LineEnding,
    ) -> (Option<BridgePlan>, Option<BridgePlan>) {
        if target != WorkflowTarget::AgentsMd {
            return (None, None);
        }
        let claude_existing = self
            .files
            .get(&WorkflowTarget::ClaudeMd)
            .map(|f| f.text.as_str());
        let claude = Some(BridgePlan::from_core(&core::plan_bridge(
            "CLAUDE.md",
            claude_existing,
            eol,
        )));
        let gemini = if has_gemini_agent && core::GEMINI_IMPORT_VERIFIED {
            Some(BridgePlan::from_core(&core::plan_bridge(
                "GEMINI.md",
                self.gemini_md.as_deref(),
                eol,
            )))
        } else {
            None
        };
        (claude, gemini)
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
            EngineCommand::WorkflowStatus => {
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
                    let (claude_bridge, gemini_bridge) =
                        self.bridge_plans(target, st.has_gemini_agent, parsed.eol);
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
                                claude_bridge,
                                gemini_bridge,
                                status: st,
                            },
                        }],
                        false,
                        0,
                    ))
                } else {
                    let (claude_bridge, gemini_bridge) = self.bridge_plans(
                        target,
                        st.has_gemini_agent,
                        core::LineEnding::default_for_os(),
                    );
                    Some((
                        vec![EngineEvent::Workflow {
                            floor: fid,
                            note: WorkflowNote::Missing {
                                target,
                                path: self.path_for(target),
                                running_agents,
                                claude_bridge,
                                gemini_bridge,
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
                self.set_file(target, rendered);
                let new_hash = self
                    .files
                    .get(&target)
                    .map(|f| f.hash.clone())
                    .unwrap_or_default();

                let mut claude_bridge_act = None;
                let mut gemini_bridge_act = None;
                if target == WorkflowTarget::AgentsMd {
                    if req.write_claude_bridge {
                        let existing = self
                            .files
                            .get(&WorkflowTarget::ClaudeMd)
                            .map(|f| f.text.as_str());
                        let plan = core::plan_bridge("CLAUDE.md", existing, req.doc.eol);
                        claude_bridge_act = Some(BridgeAction::from_core(&plan.action));
                        if let Some(new_text) = plan.new_text {
                            self.set_file(WorkflowTarget::ClaudeMd, new_text);
                        }
                    }
                    let st_before = self.status(agents);
                    if req.write_gemini_bridge
                        && st_before.has_gemini_agent
                        && st_before.gemini_import_verified
                    {
                        let plan =
                            core::plan_bridge("GEMINI.md", self.gemini_md.as_deref(), req.doc.eol);
                        gemini_bridge_act = Some(BridgeAction::from_core(&plan.action));
                        if let Some(new_text) = plan.new_text {
                            self.gemini_md = Some(new_text);
                        }
                    }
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
                                claude_bridge: claude_bridge_act,
                                gemini_bridge: gemini_bridge_act,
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
