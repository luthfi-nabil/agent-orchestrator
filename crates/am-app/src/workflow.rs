//! UI state, messages, and pure helpers for the project workflow file feature (M24a, plan-m24.md §5).
//!
//! Boundary (M24a.2f): performs ZERO project file reads or writes. All disk I/O goes through
//! `EngineCommand::WorkflowOpen` / `WorkflowSave` / `WorkflowDismissFlag` / `WorkflowStatus`.
//! Screens import UI-facing types from this module rather than `am_core` or `am_engine`, while
//! pure formatting, diffing, template, list-conversion, and reach functions delegate directly to
//! `am_core::workflow` so live preview and save review match the engine 100%.

use std::path::PathBuf;

use iced::widget::text_editor;

use am_core::workflow as core;
pub use am_engine::WorkflowReviewReport;

pub use am_engine::{
    WorkflowDrift, WorkflowDriftPreview, WorkflowLastReview, WorkflowResolveAction,
    WorkflowResolveRequest, WorkflowResolved, WorkflowReviewDraft, WorkflowReviewTarget,
    WorkflowRevision,
};

/// Allowed root/dot-claude/saved workflow targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum WorkflowTarget {
    SavedConfigMd,
    AgentsMd,
    ClaudeMd,
    DotClaudeMd,
    GeminiMd,
}

impl WorkflowTarget {
    pub fn default_name(self) -> &'static str {
        match self {
            Self::SavedConfigMd => ".agentmonitor/savedconfig.md",
            Self::AgentsMd => "AGENTS.md",
            Self::ClaudeMd => "CLAUDE.md",
            Self::DotClaudeMd => ".claude/CLAUDE.md",
            Self::GeminiMd => "GEMINI.md",
        }
    }

    pub fn to_core(self) -> core::WorkflowTarget {
        match self {
            Self::SavedConfigMd => core::WorkflowTarget::SavedConfigMd,
            Self::AgentsMd => core::WorkflowTarget::AgentsMd,
            Self::ClaudeMd => core::WorkflowTarget::ClaudeMd,
            Self::DotClaudeMd => core::WorkflowTarget::DotClaudeMd,
            Self::GeminiMd => core::WorkflowTarget::GeminiMd,
        }
    }

    pub fn from_core(t: core::WorkflowTarget) -> Self {
        match t {
            core::WorkflowTarget::SavedConfigMd => Self::SavedConfigMd,
            core::WorkflowTarget::AgentsMd => Self::AgentsMd,
            core::WorkflowTarget::ClaudeMd => Self::ClaudeMd,
            core::WorkflowTarget::DotClaudeMd => Self::DotClaudeMd,
            core::WorkflowTarget::GeminiMd => Self::GeminiMd,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Crlf,
    Lf,
}

impl LineEnding {
    pub fn default_for_os() -> Self {
        Self::from_core(core::LineEnding::default_for_os())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Crlf => "CRLF",
            Self::Lf => "LF",
        }
    }

    pub fn to_core(self) -> core::LineEnding {
        match self {
            Self::Crlf => core::LineEnding::Crlf,
            Self::Lf => core::LineEnding::Lf,
        }
    }

    pub fn from_core(e: core::LineEnding) -> Self {
        match e {
            core::LineEnding::Crlf => Self::Crlf,
            core::LineEnding::Lf => Self::Lf,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStyle {
    Dash,
    Asterisk,
    Numbered,
}

impl ListStyle {
    pub fn is_numbered(self) -> bool {
        matches!(self, Self::Numbered)
    }

    pub fn marker(self, index: usize) -> String {
        match self {
            Self::Dash => "•".to_owned(),
            Self::Asterisk => "*".to_owned(),
            Self::Numbered => format!("{}.", index + 1),
        }
    }

    pub fn to_core(self) -> core::ListStyle {
        match self {
            Self::Dash => core::ListStyle::Dash,
            Self::Asterisk => core::ListStyle::Asterisk,
            Self::Numbered => core::ListStyle::Numbered,
        }
    }

    pub fn from_core(s: core::ListStyle) -> Self {
        match s {
            core::ListStyle::Dash => Self::Dash,
            core::ListStyle::Asterisk => Self::Asterisk,
            core::ListStyle::Numbered => Self::Numbered,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionBody {
    List {
        style: ListStyle,
        items: Vec<String>,
    },
    Description {
        text: String,
        kept_verbatim: bool,
    },
}

impl SectionBody {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::List { items, .. } => items.iter().all(|s| s.trim().is_empty()),
            Self::Description { text, .. } => text.trim().is_empty(),
        }
    }

    pub fn to_core(&self) -> core::SectionBody {
        match self {
            Self::List { style, items } => core::SectionBody::List {
                style: style.to_core(),
                items: items.clone(),
            },
            Self::Description {
                text,
                kept_verbatim,
            } => core::SectionBody::Description {
                text: text.clone(),
                kept_verbatim: *kept_verbatim,
            },
        }
    }

    pub fn from_core(b: &core::SectionBody) -> Self {
        match b {
            core::SectionBody::List { style, items } => Self::List {
                style: ListStyle::from_core(*style),
                items: items.clone(),
            },
            core::SectionBody::Description {
                text,
                kept_verbatim,
            } => Self::Description {
                text: text.clone(),
                kept_verbatim: *kept_verbatim,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub id: String,
    pub level: u8,
    pub title: String,
    pub body: SectionBody,
    pub raw: String,
    pub dirty: bool,
    pub title_dirty: bool,
}

impl Section {
    pub fn is_dirty(&self) -> bool {
        self.dirty || self.title_dirty
    }

    pub fn to_core(&self) -> core::Section {
        core::Section {
            id: self.id.clone(),
            level: self.level,
            title: self.title.clone(),
            body: self.body.to_core(),
            raw: self.raw.clone(),
            dirty: self.dirty,
            title_dirty: self.title_dirty,
        }
    }

    pub fn from_core(s: &core::Section) -> Self {
        Self {
            id: s.id.clone(),
            level: s.level,
            title: s.title.clone(),
            body: SectionBody::from_core(&s.body),
            raw: s.raw.clone(),
            dirty: s.dirty,
            title_dirty: s.title_dirty,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowDoc {
    pub has_bom: bool,
    pub eol: LineEnding,
    pub ends_with_newline: bool,
    pub sections: Vec<Section>,
}

impl WorkflowDoc {
    pub fn to_core(&self) -> core::WorkflowDoc {
        core::WorkflowDoc {
            has_bom: self.has_bom,
            eol: self.eol.to_core(),
            ends_with_newline: self.ends_with_newline,
            sections: self.sections.iter().map(Section::to_core).collect(),
        }
    }

    pub fn from_core(d: &core::WorkflowDoc) -> Self {
        Self {
            has_bom: d.has_bom,
            eol: LineEnding::from_core(d.eol),
            ends_with_newline: d.ends_with_newline,
            sections: d.sections.iter().map(Section::from_core).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachState {
    Reads,
    NotRead,
    ViaBrief,
    Unverified,
}

impl ReachState {
    pub fn from_core(s: core::ReachState) -> Self {
        match s {
            core::ReachState::Reads => Self::Reads,
            core::ReachState::NotRead => Self::NotRead,
            core::ReachState::ViaBrief => Self::ViaBrief,
            core::ReachState::Unverified => Self::Unverified,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderReach {
    pub provider: String,
    pub label: String,
    pub state: ReachState,
    pub detail: String,
}

impl ProviderReach {
    pub fn from_core(r: &core::ProviderReach) -> Self {
        Self {
            provider: r.provider.clone(),
            label: r.label.clone(),
            state: ReachState::from_core(r.state),
            detail: r.detail.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkflowSummary {
    pub flagged: bool,
    pub drift_count: usize,
    pub dismissed: bool,
    pub has_any_file: bool,
    pub primary_target: Option<WorkflowTarget>,
    pub primary_name: Option<String>,
    pub parent_file: Option<PathBuf>,
    pub half_covered: bool,
    pub reach: Vec<ProviderReach>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowFileEntry {
    pub target: WorkflowTarget,
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkflowStatus {
    pub summary: WorkflowSummary,
    pub drift: Vec<WorkflowDrift>,
    pub master_revision: Option<WorkflowRevision>,
    pub revisions: Vec<WorkflowRevision>,
    pub master_changed: bool,
    pub files: Vec<WorkflowFileEntry>,
    pub has_gemini_agent: bool,
    pub gemini_import_verified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeAction {
    Create,
    Prepend,
    AlreadyPresent,
}

impl BridgeAction {
    pub fn from_core(a: &core::BridgeAction) -> Self {
        match a {
            core::BridgeAction::Create => Self::Create,
            core::BridgeAction::Prepend => Self::Prepend,
            core::BridgeAction::AlreadyPresent => Self::AlreadyPresent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePlan {
    pub file_name: String,
    pub action: BridgeAction,
    pub new_text: Option<String>,
}

impl BridgePlan {
    pub fn from_core(p: &core::BridgePlan) -> Self {
        Self {
            file_name: p.file_name.clone(),
            action: BridgeAction::from_core(&p.action),
            new_text: p.new_text.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowConflict {
    pub target: WorkflowTarget,
    pub path: PathBuf,
    pub disk_hash: Option<String>,
    pub disk_modified: Option<String>,
    pub disk_text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplicaAction {
    Create,
    Update,
    UpToDate,
    SkipDiverged,
}

impl ReplicaAction {
    pub fn from_core(a: core::ReplicaAction) -> Self {
        match a {
            core::ReplicaAction::Create => Self::Create,
            core::ReplicaAction::Update => Self::Update,
            core::ReplicaAction::UpToDate => Self::UpToDate,
            core::ReplicaAction::SkipDiverged => Self::SkipDiverged,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaPlan {
    pub target: WorkflowTarget,
    pub file_name: String,
    pub action: ReplicaAction,
}

impl ReplicaPlan {
    pub fn from_core(p: &core::ReplicaPlan) -> Self {
        Self {
            target: WorkflowTarget::from_core(p.target),
            file_name: p.file_name.clone(),
            action: ReplicaAction::from_core(p.action),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicatedFile {
    pub target: WorkflowTarget,
    pub path: PathBuf,
    pub action: ReplicaAction,
}

#[derive(Debug, Clone)]
pub enum WorkflowNote {
    Status(WorkflowStatus),
    DriftPreview(Result<WorkflowDriftPreview, String>),
    Resolved(WorkflowResolved),
    Review(WorkflowLastReview),
    Loaded {
        target: WorkflowTarget,
        path: PathBuf,
        hash: String,
        modified_iso: Option<String>,
        raw_text: String,
        doc: WorkflowDoc,
        running_agents: usize,
        replicas: Vec<ReplicaPlan>,
        claude_bridge: Option<BridgePlan>,
        gemini_bridge: Option<BridgePlan>,
        status: WorkflowStatus,
    },
    Missing {
        target: WorkflowTarget,
        path: PathBuf,
        running_agents: usize,
        replicas: Vec<ReplicaPlan>,
        claude_bridge: Option<BridgePlan>,
        gemini_bridge: Option<BridgePlan>,
        status: WorkflowStatus,
    },
    Refused {
        target: WorkflowTarget,
        path: PathBuf,
        reason: String,
    },
    Saved {
        target: WorkflowTarget,
        path: PathBuf,
        hash: String,
        replicated: Vec<ReplicatedFile>,
        replicate_warning: Option<String>,
        claude_bridge: Option<BridgeAction>,
        gemini_bridge: Option<BridgeAction>,
        bridge_warning: Option<String>,
        notified_agents: usize,
    },
    SaveConflict(WorkflowConflict),
    SaveFailed {
        target: WorkflowTarget,
        reason: String,
    },
}

// ---- Pure Core Wrappers (zero I/O) ----------------------------------------------------------

pub fn doc_render(doc: &WorkflowDoc) -> String {
    core::render(&doc.to_core())
}

pub fn doc_diff_hunks(old: &str, new: &str, context: usize) -> Vec<DiffHunk> {
    diff_from_core(core::diff_hunks(old, new, context))
}

pub fn diff_from_core(hunks: Vec<core::DiffHunk>) -> Vec<DiffHunk> {
    hunks
        .into_iter()
        .map(|h| DiffHunk {
            header: h.header,
            lines: h
                .lines
                .into_iter()
                .map(|l| DiffLine {
                    kind: match l.kind {
                        core::DiffKind::Context => DiffKind::Context,
                        core::DiffKind::Added => DiffKind::Added,
                        core::DiffKind::Removed => DiffKind::Removed,
                    },
                    old_line: l.old_line,
                    new_line: l.new_line,
                    text: l.text,
                })
                .collect(),
        })
        .collect()
}

pub fn doc_default_template(project_name: &str, eol: LineEnding) -> WorkflowDoc {
    WorkflowDoc::from_core(&core::default_template(project_name, eol.to_core()))
}

pub fn doc_empty_template(project_name: &str, eol: LineEnding) -> WorkflowDoc {
    WorkflowDoc::from_core(&core::empty_template(project_name, eol.to_core()))
}

pub fn can_convert_to_list(text: &str) -> Option<(ListStyle, Vec<String>)> {
    core::can_convert_to_list(text).map(|(style, items)| (ListStyle::from_core(style), items))
}

pub fn list_to_description(style: ListStyle, items: &[String]) -> String {
    core::list_to_description(style.to_core(), items)
}

pub fn section_subtree_range(sections: &[Section], idx: usize) -> std::ops::Range<usize> {
    let core_secs: Vec<core::Section> = sections.iter().map(Section::to_core).collect();
    core::section_subtree_range(&core_secs, idx)
}

pub fn parent_section_index(sections: &[Section], idx: usize) -> Option<usize> {
    let core_secs: Vec<core::Section> = sections.iter().map(Section::to_core).collect();
    core::parent_section_index(&core_secs, idx)
}

pub fn move_section_up(sections: &mut Vec<Section>, idx: usize, min_idx: usize) -> Option<usize> {
    let mut core_secs: Vec<core::Section> = sections.iter().map(Section::to_core).collect();
    let moved = core::move_section_up(&mut core_secs, idx, min_idx)?;
    *sections = core_secs.iter().map(Section::from_core).collect();
    Some(moved)
}

pub fn move_section_down(sections: &mut Vec<Section>, idx: usize, min_idx: usize) -> Option<usize> {
    let mut core_secs: Vec<core::Section> = sections.iter().map(Section::to_core).collect();
    let moved = core::move_section_down(&mut core_secs, idx, min_idx)?;
    *sections = core_secs.iter().map(Section::from_core).collect();
    Some(moved)
}

pub fn remove_section_subtree(sections: &mut Vec<Section>, idx: usize, min_idx: usize) -> bool {
    let mut core_secs: Vec<core::Section> = sections.iter().map(Section::to_core).collect();
    if !core::remove_section_subtree(&mut core_secs, idx, min_idx) {
        return false;
    }
    *sections = core_secs.iter().map(Section::from_core).collect();
    true
}

pub fn add_subsection(sections: &mut Vec<Section>, after_idx: usize, id: String) -> usize {
    let mut core_secs: Vec<core::Section> = sections.iter().map(Section::to_core).collect();
    let inserted = core::add_subsection(&mut core_secs, after_idx, id);
    *sections = core_secs.iter().map(Section::from_core).collect();
    inserted
}

pub fn can_move_section_up(sections: &[Section], idx: usize, min_idx: usize) -> bool {
    if idx <= min_idx || idx >= sections.len() {
        return false;
    }
    let level = sections[idx].level;
    if level == 3 {
        return sections[idx - 1].level == 3;
    }
    let mut p = idx;
    while p > min_idx {
        p -= 1;
        if sections[p].level < level {
            return false;
        }
        if sections[p].level == level {
            return true;
        }
    }
    false
}

pub fn can_move_section_down(sections: &[Section], idx: usize, min_idx: usize) -> bool {
    if idx < min_idx || idx >= sections.len() {
        return false;
    }
    let level = sections[idx].level;
    if level == 3 {
        return idx + 1 < sections.len() && sections[idx + 1].level == 3;
    }
    let next_idx = section_subtree_range(sections, idx).end;
    next_idx < sections.len() && sections[next_idx].level == level
}

pub fn has_placeholder(text: &str) -> bool {
    core::has_placeholder(text)
}

pub fn count_section_placeholders(sec: &Section) -> usize {
    let mut count = usize::from(has_placeholder(&sec.title));
    match &sec.body {
        SectionBody::List { items, .. } => {
            count += items.iter().filter(|s| has_placeholder(s)).count();
        }
        SectionBody::Description { text, .. } => {
            if has_placeholder(text) {
                count += text.lines().filter(|l| has_placeholder(l)).count().max(1);
            }
        }
    }
    count
}

pub fn count_doc_placeholders(doc: &WorkflowDoc) -> usize {
    doc.sections.iter().map(count_section_placeholders).sum()
}

pub fn doc_has_placeholder(doc: &WorkflowDoc) -> bool {
    doc.sections.iter().any(|s| {
        has_placeholder(&s.title)
            || match &s.body {
                SectionBody::List { items, .. } => items.iter().any(|i| has_placeholder(i)),
                SectionBody::Description { text, .. } => has_placeholder(text),
            }
    })
}

/// Compute the post-save "Read by" reach table for the Save Review modal (D7).
/// Updates dynamically when the user toggles provider replication checkboxes.
pub fn compute_post_save_reach(
    target: WorkflowTarget,
    doc: &WorkflowDoc,
    status: &WorkflowStatus,
    replicas: &[ReplicaChoice],
) -> Vec<ProviderReach> {
    let providers: Vec<String> = status
        .summary
        .reach
        .iter()
        .map(|r| r.provider.clone())
        .collect();
    let has_file = |t: WorkflowTarget| status.files.iter().any(|f| f.target == t);
    let is_checked = |t: WorkflowTarget| replicas.iter().any(|r| r.plan.target == t && r.checked);
    let is_up_to_date = |t: WorkflowTarget| {
        replicas
            .iter()
            .any(|r| r.plan.target == t && r.plan.action == ReplicaAction::UpToDate)
    };
    let replica_exists = |t: WorkflowTarget| {
        replicas
            .iter()
            .any(|r| r.plan.target == t && r.plan.action != ReplicaAction::Create)
    };
    let rendered = doc_render(doc);

    let has_saved =
        target == WorkflowTarget::SavedConfigMd || has_file(WorkflowTarget::SavedConfigMd);
    let has_agents = target == WorkflowTarget::AgentsMd
        || has_file(WorkflowTarget::AgentsMd)
        || is_checked(WorkflowTarget::AgentsMd);
    let has_claude = target == WorkflowTarget::ClaudeMd
        || has_file(WorkflowTarget::ClaudeMd)
        || is_checked(WorkflowTarget::ClaudeMd);
    let has_dot_claude = target == WorkflowTarget::DotClaudeMd
        || has_file(WorkflowTarget::DotClaudeMd)
        || is_checked(WorkflowTarget::DotClaudeMd);
    let has_gemini = target == WorkflowTarget::GeminiMd
        || is_checked(WorkflowTarget::GeminiMd)
        || replica_exists(WorkflowTarget::GeminiMd)
        || status
            .summary
            .reach
            .iter()
            .any(|r| r.provider == "gemini" && r.state == ReachState::Reads);

    let claude_replicated = is_checked(WorkflowTarget::ClaudeMd)
        || is_checked(WorkflowTarget::DotClaudeMd)
        || is_up_to_date(WorkflowTarget::ClaudeMd)
        || is_up_to_date(WorkflowTarget::DotClaudeMd);
    let agents_replicated =
        is_checked(WorkflowTarget::AgentsMd) || is_up_to_date(WorkflowTarget::AgentsMd);
    let gemini_replicated =
        is_checked(WorkflowTarget::GeminiMd) || is_up_to_date(WorkflowTarget::GeminiMd);

    let claude_matches_agents = match target {
        WorkflowTarget::SavedConfigMd | WorkflowTarget::AgentsMd => claude_replicated,
        WorkflowTarget::ClaudeMd | WorkflowTarget::DotClaudeMd => !has_agents || agents_replicated,
        WorkflowTarget::GeminiMd => claude_replicated && agents_replicated,
    };

    let gemini_matches_agents = match target {
        WorkflowTarget::SavedConfigMd | WorkflowTarget::AgentsMd => gemini_replicated,
        WorkflowTarget::GeminiMd => !has_agents || agents_replicated,
        WorkflowTarget::ClaudeMd | WorkflowTarget::DotClaudeMd => gemini_replicated,
    };

    let claude_imports = if matches!(
        target,
        WorkflowTarget::ClaudeMd | WorkflowTarget::DotClaudeMd
    ) {
        core::has_agents_import(&rendered)
    } else {
        !claude_matches_agents
            && status
                .summary
                .reach
                .iter()
                .find(|r| r.provider == "claude")
                .is_some_and(|r| r.detail.contains("@AGENTS.md"))
    };

    let parent_claude = status
        .summary
        .parent_file
        .as_ref()
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| core::is_claude_md_name(&n.to_string_lossy()))
        })
        .cloned();

    let facts = core::ScanFacts {
        saved_config_md: has_saved.then(|| WorkflowTarget::SavedConfigMd.default_name().into()),
        agents_md: has_agents.then(|| "AGENTS.md".into()),
        claude_md: has_claude.then(|| "CLAUDE.md".into()),
        dot_claude_md: has_dot_claude.then(|| ".claude/CLAUDE.md".into()),
        gemini_md: has_gemini.then(|| "GEMINI.md".into()),
        claude_imports_agents: claude_imports,
        gemini_imports_agents: false,
        claude_matches_agents,
        gemini_matches_agents,
        parent_claude_md: parent_claude,
        parent_file: status.summary.parent_file.clone(),
    };

    core::compute_reach(&providers, &facts, status.gemini_import_verified)
        .iter()
        .map(ProviderReach::from_core)
        .collect()
}

/// Shorten a SHA-256 hex digest for compact display (e.g. `3b91…04`).
pub fn short_hash(hash: &str) -> String {
    let chars: Vec<char> = hash.chars().collect();
    if chars.len() <= 10 {
        hash.to_owned()
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        format!("{head}…{tail}")
    }
}

/// Extract a local `HH:MM` timestamp from an ISO-8601 string if valid.
pub fn format_clock(iso: Option<&str>) -> String {
    let Some(raw) = iso else {
        return "just now".to_owned();
    };
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_else(|_| raw.to_owned())
}

// ---- UI State & Messages --------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Edit,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentKind {
    List,
    Description,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowStage {
    Idle,
    PickFile,
    CreateChoice {
        target: WorkflowTarget,
        path: PathBuf,
        running_agents: usize,
        claude_bridge: Option<BridgePlan>,
        gemini_bridge: Option<BridgePlan>,
    },
    Editing,
    Refused {
        target: WorkflowTarget,
        path: PathBuf,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaChoice {
    pub plan: ReplicaPlan,
    pub checked: bool,
}

#[derive(Debug, Clone)]
pub struct SaveReviewState {
    pub replicas: Vec<ReplicaChoice>,
    pub notify_running: bool,
    pub saving: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ReviewFileInput {
    pub revision: WorkflowRevision,
    pub text: String,
}

pub struct WorkflowUi {
    pub status: WorkflowStatus,
    pub drift_preview: Option<WorkflowDriftPreview>,
    pub drift_pending: Option<WorkflowRevision>,
    pub drift_resume: Option<core::WorkflowTarget>,
    pub drift_action: Option<WorkflowResolveAction>,
    pub drift_result: Option<WorkflowResolved>,
    pub drift_siblings: Vec<WorkflowDriftPreview>,
    pub drift_selected: Vec<core::WorkflowTarget>,
    pub drift_resolving: bool,
    pub drift_error: Option<String>,
    pub review_open: bool,
    pub review_target: Option<WorkflowReviewTarget>,
    pub review_file: Option<ReviewFileInput>,
    pub review_file_pending: Option<WorkflowTarget>,
    pub review_input_error: Option<String>,
    /// What the running (or last) review job was sent, to build its report from the result.
    pub review_pending: Option<ReviewPending>,
    pub review_report: Option<WorkflowReviewReport>,
    pub review_run: Option<String>,
    pub review_rewrite_open: bool,
    pub review_rewrite_pending: Option<WorkflowTarget>,
    pub review_stale_source: bool,
    pub review_rewrite_destination: Option<WorkflowTarget>,
    pub previous_master_text: Option<String>,
    pub review_undo: Option<(WorkflowDoc, String)>,
    /// What the rewrite replaced, until it is recorded as an undo step.
    pub pending_rewrite: Option<crate::undo::DocSnap>,
    pub stage: WorkflowStage,
    pub target: Option<WorkflowTarget>,
    pub is_new: bool,
    pub path: Option<PathBuf>,
    pub hash: Option<String>,
    pub modified_iso: Option<String>,
    pub raw_text: String,
    pub doc: Option<WorkflowDoc>,
    pub selected_sec: Option<String>,
    pub mode: EditorMode,
    pub desc_editor: text_editor::Content,
    pub running_agents: usize,
    pub replicas: Vec<ReplicaPlan>,
    pub claude_bridge: Option<BridgePlan>,
    pub gemini_bridge: Option<BridgePlan>,
    pub conflict: Option<WorkflowConflict>,
    pub compare_open: bool,
    pub save_review: Option<SaveReviewState>,
    pub save_error: Option<String>,
    pub toast: Option<String>,
    pub structure_dirty: bool,
    pub floor_menu_open: bool,
    pub next_sec_seq: usize,
}

impl Default for WorkflowUi {
    fn default() -> Self {
        Self {
            status: WorkflowStatus::default(),
            drift_preview: None,
            drift_pending: None,
            drift_resume: None,
            drift_action: None,
            drift_result: None,
            drift_siblings: Vec::new(),
            drift_selected: Vec::new(),
            drift_resolving: false,
            drift_error: None,
            review_open: false,
            review_target: None,
            review_file: None,
            review_file_pending: None,
            review_input_error: None,
            review_pending: None,
            review_report: None,
            review_run: None,
            review_rewrite_open: false,
            review_rewrite_pending: None,
            review_stale_source: false,
            review_rewrite_destination: None,
            previous_master_text: None,
            review_undo: None,
            pending_rewrite: None,
            stage: WorkflowStage::Idle,
            target: None,
            is_new: false,
            path: None,
            hash: None,
            modified_iso: None,
            raw_text: String::new(),
            doc: None,
            selected_sec: None,
            mode: EditorMode::Edit,
            desc_editor: text_editor::Content::new(),
            running_agents: 0,
            replicas: Vec::new(),
            claude_bridge: None,
            gemini_bridge: None,
            conflict: None,
            compare_open: false,
            save_review: None,
            save_error: None,
            toast: None,
            structure_dirty: false,
            floor_menu_open: false,
            next_sec_seq: 1,
        }
    }
}
impl WorkflowUi {
    /// Every reviewed file must have a known current byte revision. Missing or
    /// unsafe coverage invalidates the selection until a new snapshot is available.
    fn review_revisions_current(&self, expected: &[WorkflowRevision]) -> bool {
        !expected.is_empty()
            && expected.iter().all(|revision| {
                revision.hash.is_some()
                    && self.status.revisions.iter().any(|current| {
                        current.target == revision.target && current.hash == revision.hash
                    })
            })
    }
    pub fn review_input(
        &self,
    ) -> Option<(
        WorkflowReviewTarget,
        Vec<WorkflowRevision>,
        Option<WorkflowReviewDraft>,
    )> {
        let target = self.review_target?;
        if self.review_file_pending.is_some() {
            return None;
        }
        let input = match target {
            WorkflowReviewTarget::File(t) => {
                let file = self
                    .review_file
                    .as_ref()
                    .filter(|f| f.revision.target == t)?;
                if t == core::WorkflowTarget::SavedConfigMd
                    && self
                        .status
                        .master_revision
                        .as_ref()
                        .is_some_and(|r| r.hash != file.revision.hash)
                {
                    return None;
                }
                Some((target, vec![file.revision.clone()], None))
            }
            WorkflowReviewTarget::Draft => {
                if self.target != Some(WorkflowTarget::SavedConfigMd) {
                    return None;
                }
                let revision = WorkflowRevision {
                    target: core::WorkflowTarget::SavedConfigMd,
                    hash: self.hash.clone(),
                    modified: self
                        .modified_iso
                        .as_deref()
                        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                        .map(std::time::SystemTime::from),
                };
                if self
                    .status
                    .master_revision
                    .as_ref()
                    .is_some_and(|r| r.hash != revision.hash)
                {
                    return None;
                }
                Some((
                    target,
                    vec![revision],
                    Some(WorkflowReviewDraft {
                        base: self.raw_text.clone(),
                        text: doc_render(self.doc.as_ref()?),
                    }),
                ))
            }
            WorkflowReviewTarget::Drift(t) => {
                let p = self
                    .drift_preview
                    .as_ref()
                    .filter(|p| p.drift.target == t)?;
                if self
                    .status
                    .master_revision
                    .as_ref()
                    .is_some_and(|r| r != &p.drift.master)
                {
                    return None;
                }
                Some((
                    target,
                    vec![p.drift.master.clone(), p.drift.root.clone()],
                    None,
                ))
            }
        }?;
        self.review_revisions_current(&input.1).then_some(input)
    }

    /// Exact input sent by the engine, including both complete sides of a review diff.
    pub fn review_outbound_text(&self) -> Option<String> {
        let (target, _, draft) = self.review_input()?;
        let text = match target {
            WorkflowReviewTarget::File(_) => self.review_file.as_ref()?.text.clone(),
            WorkflowReviewTarget::Draft => {
                let draft = draft?;
                serde_json::to_string(
                    &serde_json::json!({"before": draft.base, "after": draft.text}),
                )
                .ok()?
            }
            WorkflowReviewTarget::Drift(_) => {
                let preview = self.drift_preview.as_ref()?;
                serde_json::to_string(
                    &serde_json::json!({"before": preview.master_text, "after": preview.root_text}),
                )
                .ok()?
            }
        };
        (text.len() as u64 <= core::MAX_FILE_BYTES).then_some(text)
    }
    pub fn review_matches_editor(&self, report: &WorkflowReviewReport) -> bool {
        if self.review_stale_source || !self.review_revisions_current(&report.expected_hashes) {
            return false;
        }
        let target = match report.target {
            WorkflowReviewTarget::File(t) => t,
            WorkflowReviewTarget::Draft => core::WorkflowTarget::SavedConfigMd,
            WorkflowReviewTarget::Drift(root) => {
                let Some(dest) = self.review_rewrite_destination else {
                    return false;
                };
                let dest = dest.to_core();
                if dest != root && dest != core::WorkflowTarget::SavedConfigMd {
                    return false;
                }
                let Some(drift) = self.status.drift.iter().find(|d| d.target == root) else {
                    return false;
                };
                if !report.expected_hashes.contains(&drift.master)
                    || !report.expected_hashes.contains(&drift.root)
                {
                    return false;
                }
                dest
            }
        };
        if self.target.map(WorkflowTarget::to_core) != Some(target) || self.conflict.is_some() {
            return false;
        }
        if target == core::WorkflowTarget::SavedConfigMd
            && self
                .status
                .master_revision
                .as_ref()
                .is_some_and(|r| r.hash != self.hash)
        {
            return false;
        }
        if let Some(drift) = self.status.drift.iter().find(|d| d.target == target) {
            if drift.root.hash != self.hash {
                return false;
            }
        }
        let source_matches = report
            .expected_hashes
            .iter()
            .any(|r| r.target == target && r.hash == self.hash);
        let draft_matches = match report.target {
            WorkflowReviewTarget::Draft => self.doc.as_ref().is_some_and(|doc| {
                report.draft_hash.as_deref()
                    == Some(am_core::prd_template::sha(doc_render(doc).as_bytes()).as_str())
            }),
            _ => !self.is_dirty(),
        };
        source_matches && draft_matches
    }

    pub fn apply_confirmed_rewrite(&mut self) {
        if !self.review_rewrite_open {
            return;
        }
        if let Some(text) = self.suggested_rewrite() {
            let selected = self.selected_sec.clone();
            self.pending_rewrite = self
                .doc
                .clone()
                .map(|doc| crate::undo::DocSnap { doc, selected });
            self.review_undo = self.doc.take().map(|doc| (doc, text.clone()));
            let mut doc = WorkflowDoc::from_core(&core::parse(&text));
            // Fresh ids: a box of the old document keeps its history for after an undo.
            for s in &mut doc.sections {
                self.next_sec_seq += 1;
                s.id = format!("rw-{}", self.next_sec_seq);
            }
            self.selected_sec = doc.sections.first().map(|s| s.id.clone());
            self.doc = Some(doc);
            self.structure_dirty = true;
            self.review_open = false;
            self.review_rewrite_open = false;
            self.sync_desc_editor();
        }
    }
    pub fn can_undo_rewrite(&self) -> bool {
        self.review_undo.as_ref().is_some_and(|(_, applied)| {
            self.doc
                .as_ref()
                .is_some_and(|doc| doc_render(doc) == *applied)
        })
    }

    pub fn suggested_rewrite(&self) -> Option<String> {
        let report = self.review_report.as_ref()?;
        self.review_matches_editor(report)
            .then(|| extract_rewrite(&report.markdown))
            .flatten()
    }

    /// True when the editor holds unsaved changes (or a newly created draft).
    pub fn is_dirty(&self) -> bool {
        if !matches!(self.stage, WorkflowStage::Editing) {
            return false;
        }
        let Some(doc) = &self.doc else {
            return false;
        };
        if self.is_new || self.structure_dirty {
            return true;
        }
        doc.sections.iter().any(Section::is_dirty)
    }

    pub fn can_save(&self) -> bool {
        self.is_dirty() && self.conflict.is_none()
    }

    pub fn dirty_section_count(&self) -> usize {
        self.doc
            .as_ref()
            .map_or(0, |d| d.sections.iter().filter(|s| s.is_dirty()).count())
    }

    pub fn selected_section(&self) -> Option<&Section> {
        let doc = self.doc.as_ref()?;
        let id = self.selected_sec.as_deref()?;
        doc.sections.iter().find(|s| s.id == id)
    }

    pub fn selected_section_mut(&mut self) -> Option<&mut Section> {
        let id = self.selected_sec.clone()?;
        let doc = self.doc.as_mut()?;
        doc.sections.iter_mut().find(|s| s.id == id)
    }

    /// Sync `desc_editor` to the currently selected section if it is in Description mode.
    pub fn sync_desc_editor(&mut self) {
        let text = match self.selected_section().map(|s| &s.body) {
            Some(SectionBody::Description { text, .. }) => text.clone(),
            _ => String::new(),
        };
        self.desc_editor = text_editor::Content::with_text(&text);
    }

    pub fn select_section(&mut self, id: String) {
        self.selected_sec = Some(id);
        self.compare_open = false;
        self.sync_desc_editor();
    }

    /// Start editing a newly created document (From template or Empty).
    pub fn start_draft(&mut self, target: WorkflowTarget, path: PathBuf, doc: WorkflowDoc) {
        self.target = Some(target);
        self.is_new = true;
        self.path = Some(path);
        self.hash = None;
        self.modified_iso = None;
        self.raw_text.clear();
        let first_sec = doc
            .sections
            .get(1)
            .or_else(|| doc.sections.first())
            .map(|s| s.id.clone());
        self.doc = Some(doc);
        self.stage = WorkflowStage::Editing;
        self.mode = EditorMode::Edit;
        self.conflict = None;
        self.compare_open = false;
        self.save_review = None;
        self.save_error = None;
        self.toast = None;
        self.structure_dirty = false;
        self.selected_sec = first_sec;
        self.sync_desc_editor();
    }

    /// Number of unedited sections preserved verbatim on save.
    pub fn kept_exact_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| {
            d.sections
                .iter()
                .filter(|s| !s.is_dirty() && !s.raw.is_empty())
                .count()
        })
    }
}

/// The input of a review job as sent: the report it produces is built from this and the result.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewPending {
    pub job: String,
    pub target: WorkflowReviewTarget,
    pub expected: Vec<WorkflowRevision>,
    pub draft_hash: Option<String>,
}

#[derive(Debug, Clone)]
pub enum WorkflowMsg {
    /// Open the workflow screen (smart: keeps unsaved draft, else opens primary or creator).
    OpenScreen,
    PreviewDrift(WorkflowDrift),
    ChooseDriftAction(WorkflowResolveAction),
    PreviewSibling(WorkflowRevision),
    ToggleDriftSibling(core::WorkflowTarget),
    ConfirmDrift,
    DiscardDraftForDrift,
    SaveDraftForDrift,
    CloseDrift,
    OpenReview,
    CloseReview,
    SelectReviewTarget(WorkflowReviewTarget),
    SelectReviewFile(WorkflowTarget),
    StartReview,
    PreviewRewrite,
    SelectRewriteDestination(WorkflowTarget),
    ConfirmRewrite,
    UndoRewrite,
    /// Open the creator choice for `.agentmonitor/savedconfig.md`.
    OpenCreator,
    /// Open a specific target (`savedconfig.md`, `AGENTS.md`, `CLAUDE.md`, `.claude/CLAUDE.md`, `GEMINI.md`).
    OpenTarget(WorkflowTarget),
    /// Show the file picker when multiple files exist.
    ShowPicker,
    /// Dismiss or restore the per-folder missing-workflow flag.
    DismissFlag(bool),
    /// Toggle the floor header `⋯` menu.
    ToggleFloorMenu,
    CloseFloorMenu,
    /// Creator start choice: From template or Empty.
    StartFromTemplate,
    StartEmpty,
    /// Editor top bar controls.
    SetMode(EditorMode),
    Reload,
    OpenExternal,
    CancelEdit,
    /// Section list operations.
    SelectSection(String),
    AddSection,
    AddSubSection,
    MoveSectionUp(usize),
    MoveSectionDown(usize),
    RemoveSection(usize),
    /// Selected section operations.
    SectionTitle(String),
    SetContentKind(ContentKind),
    SetListStyle(ListStyle),
    ListItemEdit(usize, String),
    ListItemAdd,
    ListItemMoveUp(usize),
    ListItemMoveDown(usize),
    ListItemRemove(usize),
    DescAction(text_editor::Action),
    /// Conflict actions.
    ToggleCompare,
    /// Save review modal.
    OpenSaveReview,
    CloseSaveReview,
    ToggleReplica(WorkflowTarget, bool),
    ToggleNotifyRunning(bool),
    ConfirmSave,
    DismissToast,
    DismissSaveError,
}

/// Extract one full rewrite, sharing the engine's validation rule.
pub fn extract_rewrite(markdown: &str) -> Option<String> {
    core::review_rewrite(markdown)
        .filter(|text| !text.contains('\0'))
        .map(str::to_owned)
}
