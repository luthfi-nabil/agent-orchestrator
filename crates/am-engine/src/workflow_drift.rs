use super::*;
use crate::api::*;
use std::io::Read;

const TARGETS: [WorkflowTarget; 3] = [
    WorkflowTarget::AgentsMd,
    WorkflowTarget::ClaudeMd,
    WorkflowTarget::DotClaudeMd,
];

pub(crate) fn safe_metadata(path: &Path) -> Result<std::fs::Metadata, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        return Err("Unsafe link".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("Unsafe reparse point".into());
        }
    }
    Ok(meta)
}

pub(super) fn snapshot(
    root: &Path,
    path: &Path,
    target: WorkflowTarget,
) -> Result<(WorkflowRevision, String), String> {
    let relative = path.strip_prefix(root).map_err(|_| "Outside project")?;
    let mut current = root.to_path_buf();
    safe_metadata(root)?;
    for component in relative.components() {
        let name = component.as_os_str();
        let matches = std::fs::read_dir(&current)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&name.to_string_lossy())
            })
            .count();
        if matches > 1 {
            return Err("Ambiguous filename".into());
        }
        current.push(component);
        safe_metadata(&current)?;
    }
    let before = safe_metadata(path)?;
    if !before.is_file() || before.len() > MAX_FILE_BYTES {
        return Err("Invalid workflow file".into());
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION,
        };
        let mut final_path = vec![0u16; 32768];
        let length = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                final_path.as_mut_ptr(),
                final_path.len() as u32,
                0,
            )
        };
        if length == 0 || length as usize >= final_path.len() {
            return Err("Cannot identify opened file".into());
        }
        let opened = String::from_utf16_lossy(&final_path[..length as usize]);
        let canonical = path.canonicalize().map_err(|e| e.to_string())?;
        if !opened.eq_ignore_ascii_case(&canonical.to_string_lossy())
            || !canonical.starts_with(root.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("Opened file is outside expected project path".into());
        }
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1
        {
            return Err("Cannot verify single-link file".into());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.nlink() != 1 {
            return Err("Unsafe hard link".into());
        }
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let after = safe_metadata(path)?;
    let modified = before.modified().map_err(|e| e.to_string())?;
    if bytes.len() as u64 != before.len()
        || before.len() != after.len()
        || after.modified().ok() != Some(modified)
    {
        return Err("File changed during read".into());
    }
    let hash = sha256_hex(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| "Invalid UTF-8")?;
    Ok((
        WorkflowRevision {
            target,
            hash: Some(hash),
            modified: Some(modified),
        },
        text,
    ))
}

pub(super) fn check_write_target(
    root: &Path,
    path: &Path,
    target: WorkflowTarget,
) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => snapshot(root, path, target).map(|_| ()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let relative = path.strip_prefix(root).map_err(|_| "Outside project")?;
            let mut current = root.to_path_buf();
            safe_metadata(root)?;
            for component in relative.components() {
                current.push(component);
                match std::fs::symlink_metadata(&current) {
                    Ok(_) => {
                        safe_metadata(&current)?;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Dismissals {
    version: u32,
    last_master_hash: Option<String>,
    hashes: std::collections::HashMap<WorkflowTarget, String>,
    #[serde(flatten)]
    extra: std::collections::HashMap<String, serde_json::Value>,
}

fn load_dismissals(layout: &FloorLayout) -> Dismissals {
    snapshot(
        layout.project(),
        &layout.workflow_drift(),
        WorkflowTarget::SavedConfigMd,
    )
    .ok()
    .and_then(|(_, text)| serde_json::from_str(&text).ok())
    .unwrap_or_default()
}

fn save_dismissals(layout: &FloorLayout, state: &Dismissals) -> Result<(), String> {
    let path = layout.workflow_drift();
    safe_metadata(layout.project())?;
    safe_metadata(&layout.floor())?;
    match std::fs::symlink_metadata(&path) {
        Ok(_) => {
            let (_, text) = snapshot(layout.project(), &path, WorkflowTarget::SavedConfigMd)?;
            let _: Dismissals = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    fsutil::atomic_write_json(&path, state).map_err(|e| e.to_string())
}

pub(crate) fn candidate(
    root: &Path,
    scanned: &ScannedPaths,
    target: WorkflowTarget,
) -> Result<(WorkflowRevision, String), String> {
    let path = match target {
        WorkflowTarget::SavedConfigMd => &scanned.saved_config_md,
        WorkflowTarget::AgentsMd => &scanned.agents_md,
        WorkflowTarget::ClaudeMd => &scanned.claude_md,
        WorkflowTarget::DotClaudeMd => &scanned.dot_claude_md,
        WorkflowTarget::GeminiMd => return Err("Gemini is excluded".into()),
    };
    if let Some(path) = path {
        return snapshot(root, path, target);
    }
    let path = root.join(target.default_name());
    let mut current = root.to_path_buf();
    safe_metadata(root)?;
    for component in path
        .strip_prefix(root)
        .map_err(|_| "Outside project")?
        .components()
    {
        let name = component.as_os_str().to_string_lossy();
        let mut matching = false;
        for entry in std::fs::read_dir(&current).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(&name)
            {
                if matching {
                    return Err("Ambiguous filename".into());
                }
                matching = true;
            }
        }
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !matching => break,
            Ok(_) if matching && current != path => {
                if !safe_metadata(&current)?.is_dir() {
                    return Err("Invalid workflow directory".into());
                }
            }
            _ => return Err("Unsafe or unreadable workflow file".into()),
        }
    }
    Ok((
        WorkflowRevision {
            target,
            hash: None,
            modified: None,
        },
        String::new(),
    ))
}

fn differs(master: &WorkflowRevision, root: &WorkflowRevision) -> bool {
    match (
        master.modified,
        master.hash.as_deref(),
        root.modified,
        root.hash.as_deref(),
    ) {
        (Some(mt), Some(mh), Some(rt), Some(rh)) => {
            am_core::workflow::is_workflow_drift(mt, mh, rt, rh)
        }
        _ => false,
    }
}

/// Collect one bounded snapshot per local workflow target for the status scan.
pub(super) fn scan_candidates(
    root: &Path,
    scanned: &ScannedPaths,
) -> Vec<(WorkflowRevision, String)> {
    std::iter::once(WorkflowTarget::SavedConfigMd)
        .chain(TARGETS)
        .filter_map(|target| candidate(root, scanned, target).ok())
        .collect()
}

/// Observe master bytes locally without initiating any review.
pub(super) fn observe_master(
    layout: &FloorLayout,
    candidates: &[(WorkflowRevision, String)],
    state: &mut WorkflowState,
) -> Option<WorkflowRevision> {
    let (revision, text) = candidates
        .iter()
        .find(|(r, _)| r.target == WorkflowTarget::SavedConfigMd)?;
    let hash = revision.hash.as_ref()?;
    let mut persisted = load_dismissals(layout);
    if persisted.last_master_hash.as_ref() != Some(hash) {
        if persisted.last_master_hash.is_some() {
            state.master_changed = true;
            state.previous_master = state.observed_master.take();
        }
        persisted.last_master_hash = Some(hash.clone());
        persisted.version = 1;
        let _ = save_dismissals(layout, &persisted);
    }
    state.observed_master = Some(text.clone());
    Some(revision.clone())
}

pub(super) fn drift_scan(
    layout: &FloorLayout,
    scanned: &ScannedPaths,
    candidates: &[(WorkflowRevision, String)],
) -> Vec<WorkflowDrift> {
    let mut dismissed = load_dismissals(layout);
    let before = dismissed.hashes.clone();
    let master = candidates
        .iter()
        .find(|(r, _)| r.target == WorkflowTarget::SavedConfigMd && r.hash.is_some());
    let mut result = Vec::new();
    for target in TARGETS {
        let Some((revision, _)) = candidates.iter().find(|(r, _)| r.target == target) else {
            dismissed.hashes.remove(&target);
            continue;
        };
        if revision.hash.is_none() {
            dismissed.hashes.remove(&target);
            continue;
        }
        if dismissed.hashes.get(&target) != revision.hash.as_ref() {
            dismissed.hashes.remove(&target);
        }
        if let Some((master, _)) = &master {
            if differs(master, revision) && !dismissed.hashes.contains_key(&target) {
                let name = match target {
                    WorkflowTarget::AgentsMd => &scanned.facts.agents_md,
                    WorkflowTarget::ClaudeMd => &scanned.facts.claude_md,
                    _ => &scanned.facts.dot_claude_md,
                };
                result.push(WorkflowDrift {
                    target,
                    name: name.clone().unwrap_or_else(|| target.default_name().into()),
                    master: master.clone(),
                    root: revision.clone(),
                });
            }
        }
    }
    if before != dismissed.hashes {
        let _ = save_dismissals(layout, &dismissed);
    }
    result
}

impl Floor {
    pub(crate) fn workflow_drift_preview(
        &mut self,
        target: WorkflowTarget,
        revision: WorkflowRevision,
    ) {
        self.scan_workflow(false);
        let result = (|| {
            let root = self.layout.project();
            let scanned = &self.workflow.scanned;
            if !TARGETS.contains(&target) {
                return Err("Invalid drift target".into());
            }
            let (master, master_text) = candidate(root, scanned, WorkflowTarget::SavedConfigMd)?;
            let (changed, root_text) = candidate(root, scanned, target)?;
            if master.hash.is_none() || changed != revision {
                return Err("Revision changed; refresh selection".into());
            }
            let mut expected = vec![master.clone()];
            for t in TARGETS {
                if let Ok((r, _)) = candidate(root, scanned, t) {
                    expected.push(r);
                }
            }
            Ok(WorkflowDriftPreview {
                drift: WorkflowDrift {
                    target,
                    name: match target {
                        WorkflowTarget::AgentsMd => &scanned.facts.agents_md,
                        WorkflowTarget::ClaudeMd => &scanned.facts.claude_md,
                        _ => &scanned.facts.dot_claude_md,
                    }
                    .clone()
                    .unwrap_or_else(|| target.default_name().into()),
                    master,
                    root: changed,
                },
                hunks: am_core::workflow::diff_hunks(&master_text, &root_text, 3),
                master_text,
                root_text,
                expected,
                running_agents: self.running_workflow_agent_ids().len(),
            })
        })();
        self.emit(EngineEvent::Workflow(WorkflowEvent::DriftPreview(result)));
    }

    pub(crate) fn workflow_resolve(&mut self, req: WorkflowResolveRequest) {
        self.scan_workflow(false);
        let mut outcomes = Vec::new();
        let result: Result<(), String> = (|| {
            let root = self.layout.project();
            let scanned = &self.workflow.scanned;
            let master = WorkflowTarget::SavedConfigMd;
            let source = match req.action {
                WorkflowResolveAction::UseNew if TARGETS.contains(&req.source) => req.source,
                WorkflowResolveAction::UseNew => return Err("Invalid adoption source".into()),
                _ => master,
            };
            let mut destinations = req.destinations.clone();
            if destinations
                .iter()
                .any(|t| !TARGETS.contains(t) || *t == source)
            {
                return Err("Invalid destination".into());
            }
            let mut unique = std::collections::HashSet::new();
            if destinations.iter().any(|t| !unique.insert(*t)) {
                return Err("Duplicate destination".into());
            }
            if req.action == WorkflowResolveAction::UseNew {
                destinations.insert(0, master);
            }
            let verify = |t| -> Result<String, String> {
                let (r, text) = candidate(root, scanned, t)?;
                if !req.expected.contains(&r) {
                    return Err("Stale or missing expected revision".into());
                }
                Ok(text)
            };
            let text = verify(source)?;
            verify(master)?;
            if candidate(root, scanned, source)?.0.hash.is_none()
                || candidate(root, scanned, master)?.0.hash.is_none()
            {
                return Err("Missing resolution source or master".into());
            }
            for &t in &destinations {
                verify(t)?;
            }
            if req.action == WorkflowResolveAction::Dismiss {
                let mut state = load_dismissals(&self.layout);
                state.version = 1;
                for t in destinations {
                    let (r, _) = candidate(root, scanned, t)?;
                    if !req.expected.contains(&r) {
                        return Err("Stale dismissal".into());
                    }
                    state.hashes.insert(t, r.hash.ok_or("Missing hash")?);
                    outcomes.push(WorkflowResolutionOutcome {
                        target: t,
                        error: None,
                    });
                }
                save_dismissals(&self.layout, &state)?;
            } else {
                for t in destinations {
                    let result = verify(source).and_then(|_| verify(t)).and_then(|_| {
                        fsutil::atomic_write(&self.resolve_workflow_path(t), text.as_bytes())
                            .map_err(|e| e.to_string())
                    });
                    outcomes.push(WorkflowResolutionOutcome {
                        target: t,
                        error: result.err(),
                    });
                }
            }
            Ok(())
        })();
        self.scan_workflow(true);
        let remaining = TARGETS
            .iter()
            .filter_map(|&t| {
                let (master, _) = candidate(
                    self.layout.project(),
                    &self.workflow.scanned,
                    WorkflowTarget::SavedConfigMd,
                )
                .ok()?;
                let (root, _) = candidate(self.layout.project(), &self.workflow.scanned, t).ok()?;
                (master.hash.is_some() && root.hash.is_some() && master.hash != root.hash).then(
                    || WorkflowDrift {
                        target: t,
                        name: t.default_name().into(),
                        master,
                        root,
                    },
                )
            })
            .collect();
        self.emit(EngineEvent::Workflow(WorkflowEvent::Resolved(
            WorkflowResolved {
                outcomes,
                remaining,
                error: result.err(),
            },
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions_distinguish_missing_from_invalid_or_unsafe_sources() {
        let root =
            std::env::temp_dir().join(format!("workflow-revisions-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let revisions = |target| {
            scan_candidates(&root, &scan_project_paths(&root))
                .into_iter()
                .find(|(r, _)| r.target == target)
                .map(|(r, _)| r)
        };
        assert!(revisions(WorkflowTarget::DotClaudeMd)
            .unwrap()
            .hash
            .is_none());
        std::fs::write(root.join(".claude"), "not a directory").unwrap();
        assert!(revisions(WorkflowTarget::DotClaudeMd).is_none());
        std::fs::write(root.join("AGENTS.md"), [255]).unwrap();
        assert!(revisions(WorkflowTarget::AgentsMd).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_invalid_utf8_and_linked_files() {
        let root = std::env::temp_dir().join(format!("workflow-drift-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let file = root.join("AGENTS.md");
        std::fs::write(&file, [255]).unwrap();
        assert!(snapshot(&root, &file, WorkflowTarget::AgentsMd).is_err());
        std::fs::write(&file, b"valid").unwrap();
        assert!(snapshot(&root, &file, WorkflowTarget::AgentsMd).is_ok());
        std::fs::hard_link(&file, root.join("alias.md")).unwrap();
        assert!(snapshot(&root, &file, WorkflowTarget::AgentsMd).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
