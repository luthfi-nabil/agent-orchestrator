//! Engine behaviour for project workflow files (`AGENTS.md` / `CLAUDE.md`) (M24a, plan-m24.md §4).
//!
//! Owns `WorkflowState` on `Floor`: root and parent-folder scans, per-folder dismiss in `app.json`,
//! safe open (1 MiB cap, UTF-8 check, SHA-256 hash), conflict-checked atomic save, local-only
//! `@AGENTS.md` bridge writes, and queued re-read notes to running agents.

#[path = "workflow_drift.rs"]
pub(crate) mod drift;

use crate::api::{
    EngineConfig, EngineEvent, ReplicatedFile, WorkflowConflict, WorkflowEvent, WorkflowFileEntry,
    WorkflowLoaded, WorkflowOpenResult, WorkflowSaveRequest, WorkflowSaveResult, WorkflowStatus,
    WorkflowSummary,
};
use crate::floor::Floor;
use am_core::appstate::{lock_app_json, AppState};
use am_core::eventlog::EventKind;
use am_core::fsutil;
use am_core::queue::{QueueItem, QueueSource};
use am_core::workflow::{
    canonical_provider, compute_reach, has_agents_import, is_agents_md_name, is_claude_md_name,
    is_gemini_md_name, is_half_covered, needed_replica_targets, parse, plan_replica, render,
    ReplicaAction, ReplicaPlan, ScanFacts, WorkflowTarget, GEMINI_IMPORT_VERIFIED, MAX_FILE_BYTES,
};
use am_core::FloorLayout;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Default)]
pub(crate) struct ScannedPaths {
    pub saved_config_md: Option<PathBuf>,
    pub agents_md: Option<PathBuf>,
    pub claude_md: Option<PathBuf>,
    pub dot_claude_md: Option<PathBuf>,
    pub gemini_md: Option<PathBuf>,
    pub facts: ScanFacts,
}

pub(crate) struct WorkflowState {
    pub app_json: PathBuf,
    pub folder: String,
    pub dismissed: bool,
    pub last_scan: Option<Instant>,
    pub status: WorkflowStatus,
    pub scanned: ScannedPaths,
    pub master_changed: bool,
    pub previous_master: Option<String>,
    pub observed_master: Option<String>,
}

impl WorkflowState {
    pub fn new(project: &Path, cfg: &EngineConfig) -> Self {
        let app_json = cfg
            .app_json
            .clone()
            .unwrap_or_else(am_core::appstate::default_path);
        let folder = project.to_string_lossy().into_owned();
        let dismissed = AppState::load(&app_json)
            .unwrap_or_default()
            .is_workflow_flag_dismissed(&folder);
        Self {
            app_json,
            folder,
            dismissed,
            last_scan: None,
            status: WorkflowStatus {
                gemini_import_verified: GEMINI_IMPORT_VERIFIED,
                ..Default::default()
            },
            scanned: ScannedPaths::default(),
            master_changed: false,
            previous_master: None,
            observed_master: None,
        }
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn modified_iso(meta: &std::fs::Metadata) -> Option<String> {
    meta.modified().ok().map(|t| {
        chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    })
}

fn read_text_within_cap(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn read_bytes_within_cap(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read(path).ok()
}

/// Choose a deterministic matching filename in a directory (`exact_preferred` wins over other
/// case variants on case-sensitive filesystems). Checks filename BEFORE calling `is_file()` so
/// unrelated directory entries incur zero `stat` syscalls.
fn pick_named_file(
    dir: &Path,
    matcher: fn(&str) -> bool,
    exact_preferred: &str,
) -> Option<(String, PathBuf)> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut matches: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !matcher(&name) {
                return None;
            }
            let path = e.path();
            path.is_file().then_some((name, path))
        })
        .collect();
    matches.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(exact) = matches.iter().find(|(n, _)| n == exact_preferred).cloned() {
        return Some(exact);
    }
    matches.into_iter().next()
}

fn find_parent_named_file(
    dir: &Path,
    matcher: fn(&str) -> bool,
    canonical: &str,
) -> Option<PathBuf> {
    if cfg!(windows) {
        let p = dir.join(canonical);
        return p.is_file().then_some(p);
    }
    pick_named_file(dir, matcher, canonical).map(|(_, p)| p)
}

pub(crate) fn scan_project_paths(root: &Path) -> ScannedPaths {
    let mut out = ScannedPaths::default();
    let saved_path = FloorLayout::new(root).saved_config_md();
    if saved_path.is_file() {
        out.facts.saved_config_md = Some(WorkflowTarget::SavedConfigMd.default_name().to_owned());
        out.saved_config_md = Some(saved_path);
    }

    if let Ok(rd) = std::fs::read_dir(root) {
        let mut entries: Vec<(String, PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if !(is_agents_md_name(&name)
                    || is_claude_md_name(&name)
                    || is_gemini_md_name(&name))
                {
                    return None;
                }
                let path = e.path();
                path.is_file().then_some((name, path))
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));

        for (name, path) in entries {
            if is_agents_md_name(&name) {
                if out.facts.agents_md.is_none() || name == "AGENTS.md" {
                    out.facts.agents_md = Some(name);
                    out.agents_md = Some(path);
                }
            } else if is_claude_md_name(&name) {
                if out.facts.claude_md.is_none() || name == "CLAUDE.md" {
                    out.facts.claude_md = Some(name);
                    out.claude_md = Some(path);
                }
            } else if is_gemini_md_name(&name)
                && (out.facts.gemini_md.is_none() || name == "GEMINI.md")
            {
                out.facts.gemini_md = Some(name);
                out.gemini_md = Some(path);
            }
        }
    }

    let dot_claude_dir = root.join(".claude");
    if dot_claude_dir.is_dir() {
        if let Some((name, path)) = pick_named_file(&dot_claude_dir, is_claude_md_name, "CLAUDE.md")
        {
            out.facts.dot_claude_md = Some(format!(".claude/{name}"));
            out.dot_claude_md = Some(path);
        }
    }

    // Walk ancestors up to drive root (names only, zero content reads).
    let mut cur = root.parent();
    while let Some(dir) = cur {
        let claude_here = find_parent_named_file(dir, is_claude_md_name, "CLAUDE.md");
        let agents_here = find_parent_named_file(dir, is_agents_md_name, "AGENTS.md");

        if out.facts.parent_claude_md.is_none() {
            if let Some(p) = &claude_here {
                out.facts.parent_claude_md = Some(p.clone());
            }
        }
        if out.facts.parent_file.is_none() {
            if let Some(p) = claude_here.or(agents_here) {
                out.facts.parent_file = Some(p);
            }
        }
        if out.facts.parent_claude_md.is_some() && out.facts.parent_file.is_some() {
            break;
        }
        cur = dir.parent();
    }

    out
}

/// Derive reach from the same safe local bytes used for revision and drift detection.
fn populate_content_facts(
    scanned: &mut ScannedPaths,
    candidates: &[(crate::api::WorkflowRevision, String)],
) {
    let text = |target| {
        candidates
            .iter()
            .find(|(r, _)| r.target == target && r.hash.is_some())
            .map(|(_, text)| text.as_str())
    };
    let claude = text(WorkflowTarget::ClaudeMd);
    let dot_claude = text(WorkflowTarget::DotClaudeMd);
    let gemini = scanned.gemini_md.as_deref().and_then(read_text_within_cap);
    scanned.facts.claude_imports_agents =
        claude.is_some_and(has_agents_import) || dot_claude.is_some_and(has_agents_import);
    scanned.facts.gemini_imports_agents = gemini.as_deref().is_some_and(has_agents_import);
    let reference = text(WorkflowTarget::SavedConfigMd).or_else(|| text(WorkflowTarget::AgentsMd));
    if let Some(reference) = reference {
        let preferred = if scanned.claude_md.is_some() {
            claude
        } else {
            dot_claude
        };
        scanned.facts.claude_matches_agents = preferred == Some(reference);
        scanned.facts.gemini_matches_agents = gemini.as_deref() == Some(reference);
    }
}

impl Floor {
    /// Target path on disk, preserving any existing on-disk casing discovered by scan.
    fn resolve_workflow_path(&self, target: WorkflowTarget) -> PathBuf {
        let root = self.layout.project();
        match target {
            WorkflowTarget::SavedConfigMd => self
                .workflow
                .scanned
                .saved_config_md
                .clone()
                .unwrap_or_else(|| self.layout.saved_config_md()),
            WorkflowTarget::AgentsMd => self
                .workflow
                .scanned
                .agents_md
                .clone()
                .unwrap_or_else(|| root.join("AGENTS.md")),
            WorkflowTarget::ClaudeMd => self
                .workflow
                .scanned
                .claude_md
                .clone()
                .unwrap_or_else(|| root.join("CLAUDE.md")),
            WorkflowTarget::DotClaudeMd => self
                .workflow
                .scanned
                .dot_claude_md
                .clone()
                .unwrap_or_else(|| root.join(".claude").join("CLAUDE.md")),
            WorkflowTarget::GeminiMd => self
                .workflow
                .scanned
                .gemini_md
                .clone()
                .unwrap_or_else(|| root.join("GEMINI.md")),
        }
    }

    /// Primary root workflow path (`AGENTS.md` -> `CLAUDE.md` -> `.claude/CLAUDE.md`).
    /// Never points outside the project root (OQ3).
    pub(crate) fn primary_workflow_path(&self) -> Option<PathBuf> {
        self.workflow
            .scanned
            .agents_md
            .clone()
            .or_else(|| self.workflow.scanned.claude_md.clone())
            .or_else(|| self.workflow.scanned.dot_claude_md.clone())
    }

    /// Workflow path to include in a fresh start brief for `rec`:
    /// - Prefer root files (`AGENTS.md` -> `CLAUDE.md` -> `.claude/CLAUDE.md`), never
    ///   `.agentmonitor/savedconfig.md` if root files exist.
    /// - For `claude`: return `None` if local `CLAUDE.md` or `.claude/CLAUDE.md` exists
    ///   (avoids double-load).
    pub(crate) fn workflow_path_for_agent(
        &self,
        rec: &am_core::registry::AgentRecord,
    ) -> Option<PathBuf> {
        if canonical_provider(&rec.provider) == "claude" {
            if self.workflow.scanned.claude_md.is_some()
                || self.workflow.scanned.dot_claude_md.is_some()
            {
                return None;
            }
            return self
                .workflow
                .scanned
                .agents_md
                .clone()
                .or_else(|| self.workflow.scanned.saved_config_md.clone());
        }
        self.primary_workflow_path()
            .or_else(|| self.workflow.scanned.saved_config_md.clone())
    }

    fn running_workflow_agent_ids(&self) -> Vec<String> {
        self.registry
            .agents
            .iter()
            .filter(|r| !r.archived && !r.is_app_duty())
            .filter(|r| self.rts.get(&r.id).is_some_and(|rt| rt.alive()))
            .map(|r| r.id.clone())
            .collect()
    }

    fn replica_previews(
        &self,
        target: WorkflowTarget,
        opened_bytes: Option<&[u8]>,
        has_gemini_agent: bool,
    ) -> Vec<ReplicaPlan> {
        let floor_providers: Vec<String> = self
            .registry
            .agents
            .iter()
            .filter(|a| !a.archived && !a.is_app_duty())
            .map(|a| canonical_provider(&a.provider))
            .collect();

        let candidates: Vec<WorkflowTarget> = if target == WorkflowTarget::SavedConfigMd {
            let mut list = needed_replica_targets(&floor_providers, true);
            if self.workflow.scanned.gemini_md.is_some()
                && !list.contains(&WorkflowTarget::GeminiMd)
            {
                list.push(WorkflowTarget::GeminiMd);
            }
            list
        } else {
            let needed = needed_replica_targets(&floor_providers, false);
            let mut list = Vec::new();
            if (needed.contains(&WorkflowTarget::AgentsMd)
                || self.workflow.scanned.agents_md.is_some())
                && target != WorkflowTarget::AgentsMd
            {
                list.push(WorkflowTarget::AgentsMd);
            }
            let claude_partner = if self.workflow.scanned.claude_md.is_some() {
                Some(WorkflowTarget::ClaudeMd)
            } else if self.workflow.scanned.dot_claude_md.is_some() {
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
                || self.workflow.scanned.gemini_md.is_some())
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
                let path = self.resolve_workflow_path(t);
                let file_name = match t {
                    WorkflowTarget::SavedConfigMd => t.default_name().to_owned(),
                    WorkflowTarget::AgentsMd => self
                        .workflow
                        .scanned
                        .facts
                        .agents_md
                        .clone()
                        .unwrap_or_else(|| t.default_name().to_owned()),
                    WorkflowTarget::ClaudeMd => self
                        .workflow
                        .scanned
                        .facts
                        .claude_md
                        .clone()
                        .unwrap_or_else(|| t.default_name().to_owned()),
                    WorkflowTarget::DotClaudeMd => self
                        .workflow
                        .scanned
                        .facts
                        .dot_claude_md
                        .clone()
                        .unwrap_or_else(|| t.default_name().to_owned()),
                    WorkflowTarget::GeminiMd => self
                        .workflow
                        .scanned
                        .facts
                        .gemini_md
                        .clone()
                        .unwrap_or_else(|| t.default_name().to_owned()),
                };
                let exists = path.exists();
                let existing_bytes = if exists {
                    read_bytes_within_cap(&path)
                } else {
                    None
                };
                let matches_source = match (opened_bytes, existing_bytes.as_deref()) {
                    (Some(src), Some(eb)) => src == eb,
                    _ => false,
                };
                plan_replica(t, &file_name, exists, matches_source, false)
            })
            .collect()
    }

    /// Scan the project root and parent folders for workflow files, auto-replicate missing needed
    /// provider files (never overwriting existing files), update reachability and flag status,
    /// and emit `EngineEvent::Workflow(WorkflowEvent::Status(..))` when changed or forced.
    pub(crate) fn scan_workflow(&mut self, force_emit: bool) {
        let root = self.layout.project().to_path_buf();
        let mut scanned = scan_project_paths(&root);
        let mut candidates = drift::scan_candidates(&root, &scanned);

        let floor_providers: Vec<String> = self
            .registry
            .agents
            .iter()
            .filter(|a| !a.archived && !a.is_app_duty())
            .map(|a| canonical_provider(&a.provider))
            .collect();
        let has_gemini_agent = floor_providers.iter().any(|p| p == "gemini");

        // Auto-replicate source bytes to any missing provider-needed file (never overwrite existing).
        let source_path = scanned
            .saved_config_md
            .clone()
            .or_else(|| scanned.agents_md.clone())
            .or_else(|| scanned.claude_md.clone())
            .or_else(|| scanned.dot_claude_md.clone());
        if let Some(src_path) = source_path {
            let source_target = if scanned.saved_config_md.as_ref() == Some(&src_path) {
                WorkflowTarget::SavedConfigMd
            } else if scanned.agents_md.as_ref() == Some(&src_path) {
                WorkflowTarget::AgentsMd
            } else if scanned.claude_md.as_ref() == Some(&src_path) {
                WorkflowTarget::ClaudeMd
            } else {
                WorkflowTarget::DotClaudeMd
            };
            if let Some((_, src_text)) = candidates
                .iter()
                .find(|(r, _)| r.target == source_target && r.hash.is_some())
            {
                let src_bytes = src_text.as_bytes();
                let needed = needed_replica_targets(&floor_providers, false);
                let mut did_replicate = false;
                for target in needed {
                    let exists = match target {
                        WorkflowTarget::SavedConfigMd => scanned.saved_config_md.is_some(),
                        WorkflowTarget::AgentsMd => {
                            scanned.agents_md.is_some() || root.join("AGENTS.md").exists()
                        }
                        WorkflowTarget::ClaudeMd => {
                            scanned.claude_md.is_some()
                                || scanned.dot_claude_md.is_some()
                                || root.join("CLAUDE.md").exists()
                        }
                        WorkflowTarget::DotClaudeMd => scanned.dot_claude_md.is_some(),
                        WorkflowTarget::GeminiMd => {
                            scanned.gemini_md.is_some() || root.join("GEMINI.md").exists()
                        }
                    };
                    if exists {
                        continue;
                    }
                    let dest = root.join(target.default_name());
                    if !dest.starts_with(&root)
                        || std::fs::symlink_metadata(&dest).is_ok()
                        || dest
                            .parent()
                            .is_none_or(|parent| drift::safe_metadata(parent).is_err())
                    {
                        continue;
                    }
                    match fsutil::atomic_write(&dest, src_bytes) {
                        Ok(()) => {
                            self.log(
                                EventKind::Workflow,
                                None,
                                json!({
                                    "action": "auto-replicate",
                                    "from": src_path,
                                    "to": dest,
                                }),
                            );
                            did_replicate = true;
                            self.ai_note_own_write(&dest, src_bytes);
                        }
                        Err(e) => {
                            self.fault(
                                "workflow.replicate",
                                None,
                                format!("cannot auto-replicate to {}: {e}", dest.display()),
                            );
                        }
                    }
                }
                if did_replicate {
                    scanned = scan_project_paths(&root);
                    candidates = drift::scan_candidates(&root, &scanned);
                }
            }
        }

        populate_content_facts(&mut scanned, &candidates);
        let facts = &scanned.facts;
        let has_any_file = facts.saved_config_md.is_some()
            || facts.agents_md.is_some()
            || facts.claude_md.is_some()
            || facts.dot_claude_md.is_some();
        let flagged = !has_any_file && !self.workflow.dismissed;

        let (primary_target, primary_name) = if let Some(n) = &facts.saved_config_md {
            (Some(WorkflowTarget::SavedConfigMd), Some(n.clone()))
        } else if let Some(n) = &facts.agents_md {
            (Some(WorkflowTarget::AgentsMd), Some(n.clone()))
        } else if let Some(n) = &facts.claude_md {
            (Some(WorkflowTarget::ClaudeMd), Some(n.clone()))
        } else if let Some(n) = &facts.dot_claude_md {
            (Some(WorkflowTarget::DotClaudeMd), Some(n.clone()))
        } else {
            (None, None)
        };

        let mut files = Vec::new();
        if let (Some(name), Some(path)) = (&facts.saved_config_md, &scanned.saved_config_md) {
            files.push(WorkflowFileEntry {
                target: WorkflowTarget::SavedConfigMd,
                name: name.clone(),
                path: path.clone(),
            });
        }
        if let (Some(name), Some(path)) = (&facts.agents_md, &scanned.agents_md) {
            files.push(WorkflowFileEntry {
                target: WorkflowTarget::AgentsMd,
                name: name.clone(),
                path: path.clone(),
            });
        }
        if let (Some(name), Some(path)) = (&facts.claude_md, &scanned.claude_md) {
            files.push(WorkflowFileEntry {
                target: WorkflowTarget::ClaudeMd,
                name: name.clone(),
                path: path.clone(),
            });
        }
        if let (Some(name), Some(path)) = (&facts.dot_claude_md, &scanned.dot_claude_md) {
            files.push(WorkflowFileEntry {
                target: WorkflowTarget::DotClaudeMd,
                name: name.clone(),
                path: path.clone(),
            });
        }

        let reach = compute_reach(&floor_providers, facts, GEMINI_IMPORT_VERIFIED);
        let half_covered = is_half_covered(facts, &reach);

        let drift = drift::drift_scan(&self.layout, &scanned, &candidates);
        let master_revision = drift::observe_master(&self.layout, &candidates, &mut self.workflow);
        let new_status = WorkflowStatus {
            summary: WorkflowSummary {
                flagged,
                dismissed: self.workflow.dismissed,
                has_any_file,
                primary_target,
                primary_name,
                parent_file: facts.parent_file.clone(),
                half_covered,
                reach,
                drift_count: drift.len(),
            },
            files,
            drift,
            revisions: candidates
                .into_iter()
                .map(|(revision, _)| revision)
                .collect(),
            master_revision,
            master_changed: self.workflow.master_changed,
            has_gemini_agent,
            gemini_import_verified: GEMINI_IMPORT_VERIFIED,
        };

        self.workflow.scanned = scanned;
        self.workflow.last_scan = Some(Instant::now());
        if force_emit || new_status != self.workflow.status {
            self.workflow.status = new_status.clone();
            self.emit(EngineEvent::Workflow(WorkflowEvent::Status(new_status)));
        }
    }

    pub(crate) fn tick_workflow(&mut self) {
        if self
            .workflow
            .last_scan
            .is_none_or(|t| t.elapsed() >= self.cfg.workflow_scan_every)
        {
            self.scan_workflow(false);
        }
    }

    pub(crate) fn workflow_dismiss_flag(&mut self, dismissed: bool) {
        let app_json = self.workflow.app_json.clone();
        let folder = self.workflow.folder.clone();
        let saved = {
            let _app_json = lock_app_json();
            let mut st = AppState::load(&app_json).unwrap_or_default();
            st.set_workflow_flag_dismissed(&folder, dismissed);
            st.save(&app_json)
        };
        match saved {
            Ok(()) => {
                self.workflow.dismissed = dismissed;
                self.log(
                    EventKind::Workflow,
                    None,
                    json!({ "action": if dismissed { "dismiss" } else { "show" } }),
                );
                self.scan_workflow(true);
            }
            Err(e) => {
                self.fault(
                    "workflow.dismiss",
                    None,
                    format!("cannot save workflow flag state: {e}"),
                );
            }
        }
    }

    pub(crate) fn workflow_open(&mut self, target: WorkflowTarget) {
        self.scan_workflow(false);
        let path = self.resolve_workflow_path(target);
        let status = self.workflow.status.clone();
        let running_agents = self.running_workflow_agent_ids().len();

        if !path.exists() {
            let replicas = self.replica_previews(target, None, status.has_gemini_agent);
            self.emit(EngineEvent::Workflow(WorkflowEvent::Opened(
                WorkflowOpenResult::Missing {
                    target,
                    path,
                    running_agents,
                    replicas,
                    claude_bridge: None,
                    gemini_bridge: None,
                    status,
                },
            )));
            return;
        }

        let meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                let reason = format!("cannot inspect {}: {e}", path.display());
                self.fault("workflow.open", None, reason.clone());
                self.emit(EngineEvent::Workflow(WorkflowEvent::Opened(
                    WorkflowOpenResult::Refused {
                        target,
                        path,
                        reason,
                    },
                )));
                return;
            }
        };

        if meta.len() > MAX_FILE_BYTES {
            let reason = format!(
                "File is too large to edit here ({} bytes; max {} bytes).",
                meta.len(),
                MAX_FILE_BYTES
            );
            self.fault(
                "workflow.open",
                None,
                format!("{}: {reason}", path.display()),
            );
            self.emit(EngineEvent::Workflow(WorkflowEvent::Opened(
                WorkflowOpenResult::Refused {
                    target,
                    path,
                    reason,
                },
            )));
            return;
        }

        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                let reason = format!("cannot read {}: {e}", path.display());
                self.fault("workflow.open", None, reason.clone());
                self.emit(EngineEvent::Workflow(WorkflowEvent::Opened(
                    WorkflowOpenResult::Refused {
                        target,
                        path,
                        reason,
                    },
                )));
                return;
            }
        };

        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(_) => {
                let reason = "File is not valid UTF-8 and cannot be edited here.".to_owned();
                self.fault(
                    "workflow.open",
                    None,
                    format!("{}: {reason}", path.display()),
                );
                self.emit(EngineEvent::Workflow(WorkflowEvent::Opened(
                    WorkflowOpenResult::Refused {
                        target,
                        path,
                        reason,
                    },
                )));
                return;
            }
        };

        let hash = sha256_hex(text.as_bytes());
        let mod_iso = modified_iso(&meta);
        let doc = parse(&text);
        let replicas =
            self.replica_previews(target, Some(text.as_bytes()), status.has_gemini_agent);

        self.emit(EngineEvent::Workflow(WorkflowEvent::Opened(
            WorkflowOpenResult::Loaded(Box::new(WorkflowLoaded {
                target,
                path,
                hash,
                modified_iso: mod_iso,
                raw_text: text,
                doc,
                running_agents,
                replicas,
                claude_bridge: None,
                gemini_bridge: None,
                status,
            })),
        )));
    }

    pub(crate) fn workflow_save(&mut self, req: WorkflowSaveRequest) {
        self.scan_workflow(false);
        let path = self.resolve_workflow_path(req.target);
        if let Err(reason) = drift::check_write_target(self.layout.project(), &path, req.target) {
            self.emit(EngineEvent::Workflow(WorkflowEvent::SaveFailed {
                target: req.target,
                reason,
            }));
            return;
        }

        // Conflict check BEFORE writing a single byte.
        match req.expect_hash.as_deref() {
            None => {
                if path.exists() {
                    let meta = std::fs::metadata(&path).ok();
                    let disk_modified = meta.as_ref().and_then(modified_iso);
                    let (disk_hash, disk_text) = match std::fs::read(&path) {
                        Ok(bytes) => {
                            let h = sha256_hex(&bytes);
                            let t = if (bytes.len() as u64) <= MAX_FILE_BYTES {
                                String::from_utf8(bytes).ok()
                            } else {
                                None
                            };
                            (Some(h), t)
                        }
                        Err(_) => (None, None),
                    };
                    self.emit(EngineEvent::Workflow(WorkflowEvent::SaveConflict(
                        WorkflowConflict {
                            target: req.target,
                            path,
                            disk_hash,
                            disk_modified,
                            disk_text,
                        },
                    )));
                    return;
                }
            }
            Some(expected) => {
                if !path.exists() {
                    self.emit(EngineEvent::Workflow(WorkflowEvent::SaveConflict(
                        WorkflowConflict {
                            target: req.target,
                            path,
                            disk_hash: None,
                            disk_modified: None,
                            disk_text: None,
                        },
                    )));
                    return;
                }
                let meta = std::fs::metadata(&path).ok();
                let disk_modified = meta.as_ref().and_then(modified_iso);
                let bytes = match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(e) => {
                        let reason = format!("cannot read {} before saving: {e}", path.display());
                        self.fault("workflow.save", None, reason.clone());
                        self.emit(EngineEvent::Workflow(WorkflowEvent::SaveFailed {
                            target: req.target,
                            reason,
                        }));
                        return;
                    }
                };
                let disk_hash = sha256_hex(&bytes);
                if disk_hash != expected {
                    let disk_text = if (bytes.len() as u64) <= MAX_FILE_BYTES {
                        String::from_utf8(bytes).ok()
                    } else {
                        None
                    };
                    self.emit(EngineEvent::Workflow(WorkflowEvent::SaveConflict(
                        WorkflowConflict {
                            target: req.target,
                            path,
                            disk_hash: Some(disk_hash),
                            disk_modified,
                            disk_text,
                        },
                    )));
                    return;
                }
            }
        }

        let rendered = render(&req.doc);
        if (rendered.len() as u64) > MAX_FILE_BYTES {
            let reason = format!(
                "Rendered file exceeds {} bytes ({} bytes).",
                MAX_FILE_BYTES,
                rendered.len()
            );
            self.fault("workflow.save", None, reason.clone());
            self.emit(EngineEvent::Workflow(WorkflowEvent::SaveFailed {
                target: req.target,
                reason,
            }));
            return;
        }

        if let Err(e) = fsutil::atomic_write(&path, rendered.as_bytes()) {
            let reason = format!("cannot save {}: {e}", path.display());
            self.fault("workflow.save", None, reason.clone());
            self.emit(EngineEvent::Workflow(WorkflowEvent::SaveFailed {
                target: req.target,
                reason,
            }));
            return;
        }

        let new_hash = sha256_hex(rendered.as_bytes());
        let mut replicated = Vec::new();
        let mut replicate_warning: Option<String> = None;
        let mut seen_targets = Vec::new();
        let root = self.layout.project().to_path_buf();
        for t in req.replicate_targets {
            if self.workflow.status.drift.iter().any(|d| d.target == t) {
                replicate_warning.get_or_insert_with(|| {
                    format!("Resolve drift in {} before replication.", t.default_name())
                });
                continue;
            }
            if t == req.target || seen_targets.contains(&t) {
                continue;
            }
            seen_targets.push(t);
            let rpath = self.resolve_workflow_path(t);
            if let Err(reason) = drift::check_write_target(&root, &rpath, t) {
                replicate_warning.get_or_insert(reason);
                continue;
            }
            if !rpath.starts_with(&root) {
                let warn = format!(
                    "refused to replicate outside project root: {}",
                    rpath.display()
                );
                self.fault("workflow.replicate", None, warn.clone());
                replicate_warning.get_or_insert(warn);
                continue;
            }
            let action = if !rpath.exists() {
                ReplicaAction::Create
            } else if read_bytes_within_cap(&rpath).as_deref() == Some(rendered.as_bytes()) {
                ReplicaAction::UpToDate
            } else {
                ReplicaAction::Update
            };
            if action != ReplicaAction::UpToDate {
                if let Err(e) = fsutil::atomic_write(&rpath, rendered.as_bytes()) {
                    let warn = format!("cannot replicate to {}: {e}", rpath.display());
                    self.fault("workflow.replicate", None, warn.clone());
                    replicate_warning.get_or_insert(warn);
                    continue;
                }
            }
            replicated.push(ReplicatedFile {
                target: t,
                path: rpath,
                action,
            });
        }

        let mut notified_agents = 0usize;
        if req.notify_running {
            let note = format!(
                "The workflow file {} changed. Re-read it before your next step.",
                path.display()
            );
            for id in self.running_workflow_agent_ids() {
                if let Some(rt) = self.rts.get_mut(&id) {
                    rt.queue
                        .add_forced(QueueItem::prompt(QueueSource::App, note.clone()), false);
                    self.qdirty.insert(id);
                    notified_agents += 1;
                }
            }
        }

        self.log(
            EventKind::Workflow,
            None,
            json!({
                "action": "save",
                "target": req.target,
                "path": path,
                "replicated": replicated,
                "notified": notified_agents,
            }),
        );

        self.scan_workflow(true);
        self.emit(EngineEvent::Workflow(WorkflowEvent::Saved(
            WorkflowSaveResult {
                target: req.target,
                path,
                hash: new_hash,
                replicated,
                replicate_warning,
                claude_bridge: None,
                gemini_bridge: None,
                bridge_warning: None,
                notified_agents,
            },
        )));
    }
}
