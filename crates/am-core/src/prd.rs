//! Product Requirements Documents (PRDs): schema, catalog, templates, prompt wrapper, and
//! `board.md` milestone matching (M25, plan-m25.md §2).
//!
//! Pure and synchronous: no processes, no network, no UI. Reuses [`crate::workflow`] Markdown
//! parse/render primitives directly without duplicating parser code or altering `workflow.rs`.

use crate::error::Result;
use crate::fsutil::{atomic_write_json, read_json};
use crate::layout::FloorLayout;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub type PrdDoc = crate::workflow::WorkflowDoc;

pub use crate::workflow::{
    add_subsection, can_convert_to_list, diff_hunks, has_placeholder, list_to_description,
    move_section_down, move_section_up, parent_section_index, parse, remove_section_subtree,
    render, section_subtree_range, DiffHunk, DiffKind, DiffLine, LineEnding, ListStyle, Section,
    SectionBody,
};

/// Maximum PRD file size accepted by open/save (1 MiB, matching `workflow::MAX_FILE_BYTES`).
pub const MAX_PRD_BYTES: u64 = crate::workflow::MAX_FILE_BYTES;

/// Canonicalize a PRD key (`"prd-1"`, `" PRD-01 "` -> `Some("PRD-1")`). Returns `None` for empty
/// or invalid keys (`PRD-0`, non-digits, path characters).
pub fn normalize_prd_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 5 {
        return None;
    }
    let (prefix, rest) = trimmed.split_at_checked(4)?;
    if !prefix.eq_ignore_ascii_case("PRD-") {
        return None;
    }
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num: u64 = rest.parse().ok()?;
    if num == 0 {
        return None;
    }
    Some(format!("PRD-{num}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrdStatus {
    #[default]
    Draft,
    Active,
    Done,
    Archived,
}

impl PrdStatus {
    pub const ALL: [PrdStatus; 4] = [
        PrdStatus::Draft,
        PrdStatus::Active,
        PrdStatus::Done,
        PrdStatus::Archived,
    ];

    /// True when the PRD can be targeted in Composer PRD Development Mode (OQ3).
    pub fn is_targetable(self) -> bool {
        matches!(self, PrdStatus::Draft | PrdStatus::Active)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PrdStatus::Draft => "draft",
            PrdStatus::Active => "active",
            PrdStatus::Done => "done",
            PrdStatus::Archived => "archived",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PrdStatus::Draft => "Draft",
            PrdStatus::Active => "Active",
            PrdStatus::Done => "Done",
            PrdStatus::Archived => "Archived",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdMeta {
    pub id: String,
    pub title: String,
    pub file: String,
    #[serde(default)]
    pub status: PrdStatus,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub target_milestone: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComposerPrdMode {
    #[default]
    Normal,
    PrdDev,
}

/// Alias matching `plan-m25.md` §2.2 naming.
pub type PromptInjectMode = ComposerPrdMode;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerPrdPref {
    #[serde(default)]
    pub mode: ComposerPrdMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prd_id: Option<String>,
}

fn default_next_id() -> u64 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdIndex {
    #[serde(default = "default_next_id")]
    pub next_id: u64,
    #[serde(default)]
    pub prds: Vec<PrdMeta>,
    /// Per-target (`<agent_id>` or `"chat"`) persisted composer prompt mode & PRD target.
    #[serde(default)]
    pub composer_prefs: BTreeMap<String, ComposerPrdPref>,
}

impl Default for PrdIndex {
    fn default() -> Self {
        Self {
            next_id: 1,
            prds: Vec::new(),
            composer_prefs: BTreeMap::new(),
        }
    }
}

impl PrdIndex {
    pub fn load(layout: &FloorLayout) -> Result<Self> {
        let path = layout.prd_index();
        if !path.exists() {
            return Ok(Self::default());
        }
        read_json(&path)
    }

    pub fn save(&self, layout: &FloorLayout) -> Result<()> {
        let dir = layout.prds_dir();
        if !dir.exists() {
            std::fs::create_dir_all(&dir).map_err(|e| crate::error::Error::io(&dir, e))?;
        }
        atomic_write_json(&layout.prd_index(), self)
    }

    pub fn find(&self, id: &str) -> Option<&PrdMeta> {
        let norm = normalize_prd_id(id)?;
        self.prds.iter().find(|p| p.id == norm)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut PrdMeta> {
        let norm = normalize_prd_id(id)?;
        self.prds.iter_mut().find(|p| p.id == norm)
    }
}

// ---- Recommended Section Catalog & Templates ------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrdCatalogEntry {
    pub key: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub list_style: Option<ListStyle>,
    pub starter_items: &'static [&'static str],
    pub starter_text: &'static str,
    pub subsections: &'static [(&'static str, &'static str)],
}

impl PrdCatalogEntry {
    pub fn default_body(&self) -> SectionBody {
        match self.list_style {
            Some(style) => SectionBody::List {
                style,
                items: self.starter_items.iter().map(|s| (*s).to_owned()).collect(),
            },
            None => SectionBody::Description {
                text: self.starter_text.to_owned(),
                kept_verbatim: false,
            },
        }
    }
}

const SCOPE_SUBSECTIONS: &[(&str, &str)] = &[
    (
        "In Scope (MVP)",
        "- <Must-have capability for initial release>",
    ),
    (
        "Out of Scope / Future Phases",
        "- <Explicitly deferred item and why>",
    ),
];

const CATALOG: &[PrdCatalogEntry] = &[
    PrdCatalogEntry {
        key: "executive_summary",
        title: "Executive Summary / Overview",
        summary: "High-level summary of what we are building, why now, and expected outcome.",
        list_style: None,
        starter_items: &[],
        starter_text: "<2–3 sentences summarizing what we are building, why now, and the expected outcome.>",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "background",
        title: "Background & Context",
        summary: "Current state, prior work, user feedback, or technical/business context.",
        list_style: None,
        starter_items: &[],
        starter_text: "<Current state, prior work, user feedback, or technical/business context motivating this PRD.>",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "problem_statement",
        title: "Problem Statement",
        summary: "Who is affected, what fails or hurts today, and the cost of not solving it.",
        list_style: None,
        starter_items: &[],
        starter_text: "<Who is affected, what fails or hurts today, and the cost of not solving it.>",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "goals_metrics",
        title: "Goals & Success Criteria",
        summary: "Primary outcomes, measurable KPIs, and guardrails / non-goals.",
        list_style: Some(ListStyle::Dash),
        starter_items: &[
            "Goal: <primary outcome to achieve>",
            "Metric / KPI: <measurable target and baseline>",
            "Guardrail / Non-goal: <what must not regress>",
        ],
        starter_text: "",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "personas",
        title: "Target Audience / Personas",
        summary: "Primary and secondary user personas, workflows, and key needs.",
        list_style: Some(ListStyle::Dash),
        starter_items: &[
            "<Primary persona>: <role, core workflow, and main need>",
            "<Secondary persona>: <role and touchpoint>",
        ],
        starter_text: "",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "scope",
        title: "Scope",
        summary: "Delivery boundaries split into In Scope (MVP) and Out of Scope sub-sections.",
        list_style: None,
        starter_items: &[],
        starter_text: "<Brief summary of delivery boundaries.>",
        subsections: SCOPE_SUBSECTIONS,
    },
    PrdCatalogEntry {
        key: "requirements",
        title: "User Stories & Functional Requirements",
        summary: "User stories with priority and verifiable acceptance criteria.",
        list_style: None,
        starter_items: &[],
        starter_text: "As a <persona>, I want <capability> so that <benefit>.\n- Priority: P1 (Must-have)\n- Acceptance criteria: <verifiable pass/fail condition>",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "ux_design",
        title: "UX & Design Considerations",
        summary: "Entry points, flows, empty/loading/error states, and theme/accessibility notes.",
        list_style: Some(ListStyle::Dash),
        starter_items: &[
            "Entry points & core user flows: <...>",
            "Empty, loading, and error states: <...>",
            "Responsiveness, accessibility & theme notes: <...>",
        ],
        starter_text: "",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "technical_nfr",
        title: "Technical Constraints & Non-Functional Requirements",
        summary: "Performance, security, privacy, compatibility, storage, and architecture rules.",
        list_style: Some(ListStyle::Dash),
        starter_items: &[
            "Performance & latency: <...>",
            "Security, privacy & permissions: <...>",
            "Compatibility, storage & migration: <...>",
            "Architecture constraints: <...>",
        ],
        starter_text: "",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "risks_dependencies",
        title: "Dependencies, Risks & Assumptions",
        summary: "Upstream dependencies, failure modes with mitigations, and key assumptions.",
        list_style: Some(ListStyle::Dash),
        starter_items: &[
            "Dependency: <upstream milestone, service, or team>",
            "Risk & mitigation: <failure mode and mitigation plan>",
            "Assumption: <condition assumed to hold>",
        ],
        starter_text: "",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "milestones",
        title: "Milestones / Phasing & Delivery Plan",
        summary: "Numbered rollout phases from MVP through verification and release.",
        list_style: Some(ListStyle::Numbered),
        starter_items: &[
            "Phase 1 (MVP): <core deliverable>",
            "Phase 2 (Follow-up): <enhancements>",
            "Verification & rollout: <testing, review, release>",
        ],
        starter_text: "",
        subsections: &[],
    },
    PrdCatalogEntry {
        key: "open_questions",
        title: "Open Questions",
        summary: "Unresolved decisions with owners and target dates.",
        list_style: Some(ListStyle::Dash),
        starter_items: &["<Decision needed> — Owner: <name> · Target: <date>"],
        starter_text: "",
        subsections: &[],
    },
];

/// The 12-section industry best-practice PRD catalog.
pub fn prd_catalog() -> &'static [PrdCatalogEntry] {
    CATALOG
}

fn header_title(meta: &PrdMeta) -> String {
    let t = meta.title.trim();
    if t.is_empty() {
        meta.id.clone()
    } else {
        format!("{}: {t}", meta.id)
    }
}

fn metadata_items(meta: &PrdMeta) -> Vec<String> {
    let owner = if meta.owner.trim().is_empty() {
        "<Unassigned>"
    } else {
        meta.owner.trim()
    };
    let milestone = if meta.target_milestone.trim().is_empty() {
        "<TBD>"
    } else {
        meta.target_milestone.trim()
    };
    vec![
        format!("**PRD ID:** {}", meta.id),
        format!("**Status:** {}", meta.status.label()),
        format!("**Owner:** {owner}"),
        format!("**Target Milestone:** {milestone}"),
    ]
}

fn metadata_section(meta: &PrdMeta) -> Section {
    Section {
        id: "s0".to_owned(),
        level: 1,
        title: header_title(meta),
        body: SectionBody::List {
            style: ListStyle::Dash,
            items: metadata_items(meta),
        },
        raw: String::new(),
        dirty: false,
        title_dirty: false,
    }
}

/// Build a full template PRD pre-filled with all 12 catalog sections (including `Scope` `###`
/// sub-sections).
pub fn template_prd(meta: &PrdMeta, eol: LineEnding) -> PrdDoc {
    let mut sections = vec![metadata_section(meta)];
    let mut next_num = 1usize;
    let mut doc = PrdDoc {
        has_bom: false,
        eol,
        ends_with_newline: true,
        sections: Vec::new(),
    };
    doc.sections.append(&mut sections);
    for entry in CATALOG {
        add_catalog_section(&mut doc, entry.key, &mut next_num);
    }
    for sec in &mut doc.sections {
        sec.dirty = false;
        sec.title_dirty = false;
    }
    doc
}

/// Build a blank PRD with only the `# <ID>: <Title>` metadata header.
pub fn blank_prd(meta: &PrdMeta, eol: LineEnding) -> PrdDoc {
    PrdDoc {
        has_bom: false,
        eol,
        ends_with_newline: true,
        sections: vec![metadata_section(meta)],
    }
}

fn next_unique_section_id(doc: &PrdDoc, next_sec_num: &mut usize) -> String {
    loop {
        let candidate = format!("s{}", *next_sec_num);
        *next_sec_num += 1;
        if !doc.sections.iter().any(|s| s.id == candidate) {
            return candidate;
        }
    }
}

/// Append a recommended catalog section (plus its default `###` sub-sections, if any).
/// Returns the index of the newly added `##` section, or `None` if `key` is unknown.
pub fn add_catalog_section(doc: &mut PrdDoc, key: &str, next_sec_num: &mut usize) -> Option<usize> {
    let entry = CATALOG.iter().find(|e| e.key == key)?;
    let idx = doc.sections.len();
    let id = next_unique_section_id(doc, next_sec_num);
    doc.sections.push(Section {
        id,
        level: 2,
        title: entry.title.to_owned(),
        body: entry.default_body(),
        raw: String::new(),
        dirty: true,
        title_dirty: false,
    });
    for &(sub_title, sub_text) in entry.subsections {
        let sub_id = next_unique_section_id(doc, next_sec_num);
        doc.sections.push(Section {
            id: sub_id,
            level: 3,
            title: sub_title.to_owned(),
            body: SectionBody::Description {
                text: sub_text.to_owned(),
                kept_verbatim: false,
            },
            raw: String::new(),
            dirty: true,
            title_dirty: false,
        });
    }
    Some(idx)
}

/// Append a custom `##` section in either List or Description mode.
pub fn add_custom_section(
    doc: &mut PrdDoc,
    title: &str,
    as_list: bool,
    next_sec_num: &mut usize,
) -> usize {
    let idx = doc.sections.len();
    let id = next_unique_section_id(doc, next_sec_num);
    let clean_title = if title.trim().is_empty() {
        "New Section".to_owned()
    } else {
        title.trim().to_owned()
    };
    let body = if as_list {
        SectionBody::List {
            style: ListStyle::Dash,
            items: vec![String::new()],
        }
    } else {
        SectionBody::Description {
            text: String::new(),
            kept_verbatim: false,
        }
    };
    doc.sections.push(Section {
        id,
        level: 2,
        title: clean_title,
        body,
        raw: String::new(),
        dirty: true,
        title_dirty: false,
    });
    idx
}

fn is_meta_bullet(line: &str) -> bool {
    let t = line.trim_start();
    let t = t
        .strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .unwrap_or(t);
    t.starts_with("**PRD ID:**")
        || t.starts_with("**Status:**")
        || t.starts_with("**Owner:**")
        || t.starts_with("**Target Milestone:**")
}

/// Sync the `#` metadata header section of `doc` with `meta` ONLY when `metadata_changed` is true.
/// When `metadata_changed` is false, `doc` is untouched so unedited sections keep byte-exact `raw`.
pub fn sync_metadata_header(doc: &mut PrdDoc, meta: &PrdMeta, metadata_changed: bool) {
    if !metadata_changed {
        return;
    }
    let want_title = header_title(meta);
    let want_items = metadata_items(meta);
    let Some(h_idx) = doc.sections.iter().position(|s| s.level == 1) else {
        let mut sec = metadata_section(meta);
        sec.dirty = true;
        doc.sections.insert(0, sec);
        return;
    };
    let sec = &mut doc.sections[h_idx];
    sec.title = want_title;
    match &sec.body {
        SectionBody::List { style, items } if items.iter().all(|it| is_meta_bullet(it)) => {
            sec.body = SectionBody::List {
                style: *style,
                items: want_items,
            };
        }
        SectionBody::Description { text, .. } if text.trim().is_empty() => {
            sec.body = SectionBody::List {
                style: ListStyle::Dash,
                items: want_items,
            };
        }
        SectionBody::List { style, items } => {
            let mut merged = want_items;
            for it in items {
                if !is_meta_bullet(it) {
                    merged.push(it.clone());
                }
            }
            sec.body = SectionBody::List {
                style: *style,
                items: merged,
            };
        }
        SectionBody::Description {
            text,
            kept_verbatim,
        } => {
            let extra: Vec<&str> = text
                .lines()
                .filter(|l| !is_meta_bullet(l))
                .collect::<Vec<_>>();
            let meta_lines: Vec<String> = want_items.iter().map(|i| format!("- {i}")).collect();
            let mut combined = meta_lines.join("\n");
            let trimmed_extra = extra.join("\n");
            if !trimmed_extra.trim().is_empty() {
                combined.push_str("\n\n");
                combined.push_str(trimmed_extra.trim_matches('\n'));
            }
            sec.body = SectionBody::Description {
                text: combined,
                kept_verbatim: *kept_verbatim,
            };
        }
    }
    sec.dirty = true;
}

// ---- PRD Development Mode Prompt Wrapper ----------------------------------------------------

/// Format the delivery-time PRD Development Mode prompt wrapper (plan-m25.md §2.5).
pub fn format_prd_prompt(meta: &PrdMeta, prd_abs_path: &Path, user_text: &str) -> String {
    format_prd_prompt_with_assets(meta, prd_abs_path, user_text, None)
}

pub fn format_prd_prompt_with_assets(
    meta: &PrdMeta,
    prd_abs_path: &Path,
    user_text: &str,
    assets: Option<&Path>,
) -> String {
    let mut out = format!(
        "[{id} Development Mode] Title: {title} | Status: {status}\n\
         PRD file: {path}\n\
         Directive: Read the PRD file above first. Plan, implement, and verify your work strictly against this PRD. When creating or updating cards in tasks.json, set \"prd\": \"{id}\" on every card belonging to this PRD, and reference {id} in board.md milestones.",
        id = meta.id,
        title = meta.title.trim(),
        status = meta.status.as_str(),
        path = prd_abs_path.display(),
    );
    if let Some(assets) = assets {
        out.push_str(&format!(
            "\nPRD reference images (read-only, original floor): {}",
            assets.display()
        ));
    }
    if !user_text.trim().is_empty() {
        out.push_str("\n\nUser request:\n");
        out.push_str(user_text);
    }
    out
}

// ---- board.md Milestone Matcher -------------------------------------------------------------

fn parse_fence_opener(line: &str) -> Option<(char, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    let ch = *bytes.get(i)?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let mut len = 0usize;
    while i + len < bytes.len() && bytes[i + len] == ch {
        len += 1;
    }
    if len < 3 {
        return None;
    }
    if ch == b'`' && line[i + len..].contains('`') {
        return None;
    }
    Some((ch as char, len))
}

fn is_fence_closer(line: &str, fence_char: char, min_len: usize) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    let target = fence_char as u8;
    let mut len = 0usize;
    while i + len < bytes.len() && bytes[i + len] == target {
        len += 1;
    }
    len >= min_len && line[i + len..].bytes().all(|b| b == b' ' || b == b'\t')
}

fn contains_prd_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let h_lower = haystack.to_ascii_lowercase();
    let n_lower = needle.to_ascii_lowercase();
    let h_bytes = h_lower.as_bytes();
    let n_len = n_lower.len();
    let mut start = 0usize;
    while let Some(rel) = h_lower[start..].find(&n_lower) {
        let idx = start + rel;
        let before_ok = idx == 0 || {
            let b = h_bytes[idx - 1];
            !b.is_ascii_alphanumeric() && b != b'-'
        };
        let end = idx + n_len;
        let after_ok = end == h_bytes.len() || {
            let b = h_bytes[end];
            !b.is_ascii_alphanumeric() && b != b'-'
        };
        if before_ok && after_ok {
            return true;
        }
        start = idx + n_len;
    }
    false
}

/// Find deduplicated `## ` milestone headings in `board.md` that reference `prd_id` (whole-token
/// case-insensitive match outside fenced code blocks), in document order.
pub fn find_plan_milestones(plan_md: &str, prd_id: &str) -> Vec<String> {
    let token = normalize_prd_id(prd_id).unwrap_or_else(|| prd_id.trim().to_owned());
    if token.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut current_heading: Option<String> = None;
    let mut fence: Option<(char, usize)> = None;

    for raw in plan_md.split('\n') {
        let line = raw.trim_end_matches('\r');
        if let Some((fc, fl)) = fence {
            if is_fence_closer(line, fc, fl) {
                fence = None;
            }
            continue;
        }
        if let Some((fc, fl)) = parse_fence_opener(line) {
            fence = Some((fc, fl));
            continue;
        }
        if let Some(h2) = line.strip_prefix("## ") {
            let heading = h2.trim().to_owned();
            current_heading = Some(heading.clone());
            if contains_prd_token(&heading, &token) && !out.contains(&heading) {
                out.push(heading);
            }
            continue;
        }
        if line.starts_with("# ") {
            current_heading = None;
            continue;
        }
        if let Some(ref heading) = current_heading {
            if contains_prd_token(line, &token) && !out.contains(heading) {
                out.push(heading.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_meta(id: &str, title: &str, status: PrdStatus) -> PrdMeta {
        PrdMeta {
            id: id.to_owned(),
            title: title.to_owned(),
            file: format!("{id}.md"),
            status,
            owner: "Alice".to_owned(),
            target_milestone: "M26".to_owned(),
            created_at: "2026-12-20T00:00:00Z".to_owned(),
            updated_at: "2026-12-20T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn normalize_prd_id_validates_and_uppercases() {
        assert_eq!(normalize_prd_id("prd-1"), Some("PRD-1".into()));
        assert_eq!(normalize_prd_id("  PRD-42 "), Some("PRD-42".into()));
        assert_eq!(normalize_prd_id("PrD-007"), Some("PRD-7".into()));
        assert_eq!(normalize_prd_id("prd-0"), None);
        assert_eq!(normalize_prd_id("PRD-"), None);
        assert_eq!(normalize_prd_id("AMN-1"), None);
        assert_eq!(normalize_prd_id("../PRD-1"), None);
        assert_eq!(normalize_prd_id("PRD-1a"), None);
    }

    #[test]
    fn prd_status_targetable_only_for_draft_and_active() {
        assert!(PrdStatus::Draft.is_targetable());
        assert!(PrdStatus::Active.is_targetable());
        assert!(!PrdStatus::Done.is_targetable());
        assert!(!PrdStatus::Archived.is_targetable());
    }

    #[test]
    fn prd_index_backward_compat_and_roundtrip() {
        let dir = crate::testutil::tempdir();
        let layout = FloorLayout::new(&dir);
        let empty = PrdIndex::load(&layout).unwrap();
        assert_eq!(empty.next_id, 1);
        assert!(empty.prds.is_empty());
        assert!(empty.composer_prefs.is_empty());

        let legacy_json = r#"{"nextId": 3, "prds": []}"#;
        std::fs::create_dir_all(layout.prds_dir()).unwrap();
        std::fs::write(layout.prd_index(), legacy_json).unwrap();
        let loaded = PrdIndex::load(&layout).unwrap();
        assert_eq!(loaded.next_id, 3);
        assert!(loaded.composer_prefs.is_empty());

        let mut idx = loaded;
        idx.prds
            .push(sample_meta("PRD-1", "Auth", PrdStatus::Active));
        idx.composer_prefs.insert(
            "lead".into(),
            ComposerPrdPref {
                mode: ComposerPrdMode::PrdDev,
                prd_id: Some("PRD-1".into()),
            },
        );
        idx.save(&layout).unwrap();
        let reloaded = PrdIndex::load(&layout).unwrap();
        assert_eq!(reloaded, idx);
    }

    #[test]
    fn catalog_has_12_sections_and_template_includes_scope_subsections() {
        assert_eq!(prd_catalog().len(), 12);
        let meta = sample_meta("PRD-1", "SSO Login", PrdStatus::Draft);
        let doc = template_prd(&meta, LineEnding::Lf);
        let rendered = render(&doc);
        assert!(rendered.starts_with("# PRD-1: SSO Login\n"));
        assert!(rendered.contains("## Executive Summary / Overview"));
        assert!(rendered.contains("## Scope"));
        assert!(rendered.contains("### In Scope (MVP)"));
        assert!(rendered.contains("### Out of Scope / Future Phases"));
        assert!(rendered.contains("## Open Questions"));

        // Byte-exact round-trip of parsed template
        let reparsed = parse(&rendered);
        assert_eq!(render(&reparsed), rendered);

        let blank = blank_prd(&meta, LineEnding::Lf);
        assert_eq!(blank.sections.len(), 1);
        assert_eq!(blank.sections[0].level, 1);
    }

    #[test]
    fn sync_metadata_header_preserves_untouched_sections_byte_exact() {
        let meta = sample_meta("PRD-2", "Old Title", PrdStatus::Draft);
        let initial = render(&template_prd(&meta, LineEnding::Crlf));
        let mut doc = parse(&initial);

        // No metadata change -> byte-exact unchanged
        sync_metadata_header(&mut doc, &meta, false);
        assert_eq!(render(&doc), initial);

        // Metadata change -> updates section 0 only; section 1.. remain byte-exact
        let mut updated = meta.clone();
        updated.title = "New Title".into();
        updated.status = PrdStatus::Active;
        sync_metadata_header(&mut doc, &updated, true);
        assert!(!doc.sections[1].dirty);
        let out = render(&doc);
        assert!(out.contains("# PRD-2: New Title\r\n"));
        assert!(out.contains("- **Status:** Active\r\n"));
        assert!(out.contains(&doc.sections[1].raw));
    }

    #[test]
    fn format_prd_prompt_matches_spec_and_handles_empty_user_text() {
        let meta = sample_meta("PRD-1", "User Authentication & SSO", PrdStatus::Active);
        let path = Path::new(r"D:\Koding\MyApp\.agentmonitor\prds\PRD-1.md");
        let with_text = format_prd_prompt(&meta, path, "Implement OAuth callback");
        assert!(with_text.starts_with(
            "[PRD-1 Development Mode] Title: User Authentication & SSO | Status: active\n"
        ));
        assert!(with_text.contains(r"PRD file: D:\Koding\MyApp\.agentmonitor\prds\PRD-1.md"));
        assert!(with_text.contains("set \"prd\": \"PRD-1\" on every card"));
        assert!(with_text.ends_with("\n\nUser request:\nImplement OAuth callback"));

        let att_only = format_prd_prompt(&meta, path, "   ");
        assert!(!att_only.contains("User request:"));
    }

    #[test]
    fn find_plan_milestones_uses_whole_token_and_ignores_code_fences() {
        let plan = "\
# Plan board

## M25 | Earlier (PRD-10)
Mentions PRD-10 and PRD-12 only.

## M26 | User Auth (prd-1)
Tasks linked to PRD-1.

## M27 | Follow-up
```markdown
## Fake heading
Not a real PRD-1 reference.
```
Also see PRD-1 here.

## M28 | Repeated
PRD-1 again and PRD-1 twice.
";
        assert_eq!(
            find_plan_milestones(plan, "PRD-1"),
            vec![
                "M26 | User Auth (prd-1)".to_owned(),
                "M27 | Follow-up".to_owned(),
                "M28 | Repeated".to_owned(),
            ]
        );
        assert_eq!(
            find_plan_milestones(plan, "PRD-10"),
            vec!["M25 | Earlier (PRD-10)".to_owned()]
        );
    }

    #[test]
    fn add_sections_never_collide_with_existing_ids_even_with_low_counter() {
        let meta = sample_meta("PRD-7", "Template Collision Guard", PrdStatus::Draft);
        let md = render(&template_prd(&meta, LineEnding::Lf));
        let mut doc = parse(&md);
        assert_eq!(doc.sections.len(), 15);

        let mut low_seq = 1usize;
        let custom_idx = add_custom_section(&mut doc, "Rollout Plan", false, &mut low_seq);
        assert_eq!(custom_idx, 15);
        assert_eq!(doc.sections[custom_idx].id, "s15");
        assert_eq!(low_seq, 16);

        let mut low_seq_2 = 1usize;
        let cat_idx = add_catalog_section(&mut doc, "scope", &mut low_seq_2).unwrap();
        assert_eq!(cat_idx, 16);
        assert_eq!(doc.sections[cat_idx].id, "s16");
        assert_eq!(doc.sections[cat_idx + 1].id, "s17");
        assert_eq!(doc.sections[cat_idx + 2].id, "s18");
        assert_eq!(low_seq_2, 19);

        let unique: std::collections::HashSet<&str> =
            doc.sections.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(unique.len(), doc.sections.len());
    }
}
