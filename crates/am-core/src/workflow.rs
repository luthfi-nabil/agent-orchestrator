//! Project workflow file (`AGENTS.md` / `CLAUDE.md`) formats and pure rules (M24a, plan-m24.md §3).
//!
//! Pure and synchronous: no processes, no UI, no external regex crate. Covers fixed case-insensitive
//! file matchers, byte-exact Markdown section parse/render, generic templates, line diffing,
//! local-only `@AGENTS.md` bridge planning, and provider reachability rules.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Maximum workflow file size accepted by open/save (1 MiB, plan-m24.md §3.1).
pub const MAX_FILE_BYTES: u64 = 1_048_576;

/// Spike M24a-S01b (`research-subscriptions.md` §7.3): Gemini CLI refused login/client, so
/// `@AGENTS.md` import inside `GEMINI.md` remains unverified (`[U]`).
pub const GEMINI_IMPORT_VERIFIED: bool = false;

/// Allowed workflow file targets inside a project root (no arbitrary paths accepted by commands).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkflowTarget {
    SavedConfigMd,
    AgentsMd,
    ClaudeMd,
    DotClaudeMd,
    GeminiMd,
}

impl WorkflowTarget {
    /// Canonical relative filename for this target.
    pub fn default_name(self) -> &'static str {
        match self {
            WorkflowTarget::SavedConfigMd => ".agentmonitor/savedconfig.md",
            WorkflowTarget::AgentsMd => "AGENTS.md",
            WorkflowTarget::ClaudeMd => "CLAUDE.md",
            WorkflowTarget::DotClaudeMd => ".claude/CLAUDE.md",
            WorkflowTarget::GeminiMd => "GEMINI.md",
        }
    }
}

/// ASCII case-insensitive match for `AGENTS.md`.
pub fn is_agents_md_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("AGENTS.md")
}

/// ASCII case-insensitive match for `CLAUDE.md`.
pub fn is_claude_md_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("CLAUDE.md")
}

/// ASCII case-insensitive match for `GEMINI.md`.
pub fn is_gemini_md_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("GEMINI.md")
}

/// True for root filenames that silence the missing-workflow flag (`AGENTS.md` or `CLAUDE.md`).
pub fn is_root_workflow_name(name: &str) -> bool {
    is_agents_md_name(name) || is_claude_md_name(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineEnding {
    Crlf,
    Lf,
}

impl LineEnding {
    /// Default line ending for newly created files on this OS.
    pub fn default_for_os() -> Self {
        if cfg!(windows) {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Crlf => "\r\n",
            LineEnding::Lf => "\n",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListStyle {
    Dash,
    Asterisk,
    Numbered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SectionBody {
    List {
        style: ListStyle,
        items: Vec<String>,
    },
    Description {
        /// Body text with normalized `\n` line endings for editing in `text_editor`.
        text: String,
        /// True when body has tables, fenced code, `###` sub-headings, nested lists,
        /// quotes, or other non-flat syntax ("Kept as written" chip in editor).
        kept_verbatim: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    /// Stable client-side id (e.g. `s0`, `s1`, ...).
    pub id: String,
    /// `0` = Intro preamble before the first `#`/`##`/`###` heading; `1` = `# `; `2` = `## `; `3` = `### `.
    pub level: u8,
    /// Heading text without leading `# ` / `## ` / `### ` and without trailing EOL. Empty when `level == 0`.
    pub title: String,
    pub body: SectionBody,
    /// Exact original slice of the file (excluding file BOM) covering this section's heading,
    /// body, original line endings, and trailing blank lines. Empty for newly added sections.
    pub raw: String,
    /// False on parse. Set true when the user edits body or switches List/Description.
    pub dirty: bool,
    /// True when only the heading text was renamed on an otherwise unedited section.
    #[serde(default)]
    pub title_dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDoc {
    pub has_bom: bool,
    pub eol: LineEnding,
    pub ends_with_newline: bool,
    pub sections: Vec<Section>,
}

// ---- Parsing & Rendering --------------------------------------------------------------------

struct RawLine<'a> {
    start: usize,
    end: usize,
    content: &'a str,
    eol: &'static str,
}

fn split_raw_lines(s: &str) -> Vec<RawLine<'_>> {
    let bytes = s.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let (content_end, eol) = if i > start && bytes[i - 1] == b'\r' {
                (i - 1, "\r\n")
            } else {
                (i, "\n")
            };
            lines.push(RawLine {
                start,
                end: i + 1,
                content: &s[start..content_end],
                eol,
            });
            start = i + 1;
        }
        i += 1;
    }
    if start < bytes.len() {
        lines.push(RawLine {
            start,
            end: bytes.len(),
            content: &s[start..],
            eol: "",
        });
    }
    lines
}

fn detect_eol(lines: &[RawLine<'_>]) -> LineEnding {
    let mut crlf = 0usize;
    let mut lf = 0usize;
    for l in lines {
        match l.eol {
            "\r\n" => crlf += 1,
            "\n" => lf += 1,
            _ => {}
        }
    }
    if crlf == 0 && lf == 0 {
        LineEnding::default_for_os()
    } else if crlf >= lf {
        LineEnding::Crlf
    } else {
        LineEnding::Lf
    }
}

/// Match a CommonMark fenced code block opener: 0-3 leading spaces + 3+ backticks (no backtick in
/// info string) or 3+ tildes. Returns `(fence_char, fence_len)`.
fn parse_fence_opener(line: &str) -> Option<(char, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let ch = bytes[i];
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
    let info = &line[i + len..];
    if ch == b'`' && info.contains('`') {
        return None;
    }
    Some((ch as char, len))
}

/// Match a CommonMark fence closer: 0-3 leading spaces + >= `min_len` of `fence_char` + optional
/// spaces/tabs to end of line.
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
    if len < min_len {
        return false;
    }
    line[i + len..].bytes().all(|b| b == b' ' || b == b'\t')
}

fn parse_heading(line: &str) -> Option<(u8, &str)> {
    if let Some(title) = line.strip_prefix("# ") {
        Some((1, title))
    } else if let Some(title) = line.strip_prefix("## ") {
        Some((2, title))
    } else if let Some(title) = line.strip_prefix("### ") {
        Some((3, title))
    } else {
        None
    }
}

fn parse_list_line(line: &str) -> Option<(ListStyle, &str)> {
    if let Some(rest) = line.strip_prefix("- ") {
        return Some((ListStyle::Dash, rest));
    }
    if let Some(rest) = line.strip_prefix("* ") {
        return Some((ListStyle::Asterisk, rest));
    }
    let digits = line.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && line[digits..].starts_with(". ") {
        return Some((ListStyle::Numbered, &line[digits + 2..]));
    }
    None
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn is_indented_list_item(line: &str) -> bool {
    let trimmed = line.trim_start_matches([' ', '\t']);
    trimmed.len() < line.len()
        && (trimmed.starts_with("- ")
            || trimmed.starts_with("* ")
            || trimmed.starts_with("+ ")
            || {
                let d = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
                d > 0 && trimmed[d..].starts_with(". ")
            })
}

fn is_sub_heading(line: &str) -> bool {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return false;
    }
    let hashes = t.bytes().take_while(|&b| b == b'#').count();
    hashes >= 4
        && (t.len() == hashes || t.as_bytes()[hashes] == b' ' || t.as_bytes()[hashes] == b'\t')
}

fn is_blockquote(line: &str) -> bool {
    let t = line.trim_start_matches(' ');
    line.len() - t.len() <= 3 && (t.starts_with("> ") || t == ">")
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    t.contains('|')
        && t.contains('-')
        && t.chars()
            .all(|c| c == '|' || c == '-' || c == ':' || c == ' ' || c == '\t')
}

fn is_setext_underline(prev: Option<&str>, line: &str) -> bool {
    let Some(prev_line) = prev else {
        return false;
    };
    if is_blank(prev_line) {
        return false;
    }
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return false;
    }
    let trimmed = t.trim_end_matches([' ', '\t']);
    if trimmed.is_empty() {
        return false;
    }
    trimmed.chars().all(|c| c == '=') || (trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-'))
}

fn detect_kept_verbatim(body_lines: &[&str]) -> bool {
    for (idx, line) in body_lines.iter().enumerate() {
        if parse_fence_opener(line).is_some()
            || is_sub_heading(line)
            || is_indented_list_item(line)
            || is_blockquote(line)
        {
            return true;
        }
        if idx > 0 && body_lines[idx - 1].contains('|') && is_table_separator(line) {
            return true;
        }
        let prev = idx.checked_sub(1).map(|p| body_lines[p]);
        if is_setext_underline(prev, line) {
            return true;
        }
    }
    false
}

fn parse_body(lines: &[&str], level: u8) -> SectionBody {
    let start = lines.iter().position(|l| !is_blank(l));
    let Some(first) = start else {
        return SectionBody::Description {
            text: String::new(),
            kept_verbatim: false,
        };
    };
    let last = lines.iter().rposition(|l| !is_blank(l)).unwrap_or(first);
    let trimmed = &lines[first..=last];

    if level <= 2 {
        if let Some((style, items)) = try_parse_flat_list(trimmed) {
            return SectionBody::List { style, items };
        }
    }

    SectionBody::Description {
        text: trimmed.join("\n"),
        kept_verbatim: detect_kept_verbatim(trimmed),
    }
}

fn try_parse_flat_list(lines: &[&str]) -> Option<(ListStyle, Vec<String>)> {
    let mut style: Option<ListStyle> = None;
    let mut items = Vec::new();
    for &line in lines {
        if is_blank(line) {
            continue;
        }
        let (line_style, item) = parse_list_line(line)?;
        match style {
            None => style = Some(line_style),
            Some(s) if s != line_style => return None,
            Some(_) => {}
        }
        items.push(item.to_owned());
    }
    style.map(|s| (s, items))
}

/// Parse a UTF-8 workflow Markdown document into sections while preserving raw slices for
/// byte-exact round-tripping of unedited sections.
pub fn parse(input: &str) -> WorkflowDoc {
    let (has_bom, rest) = if let Some(stripped) = input.strip_prefix('\u{FEFF}') {
        (true, stripped)
    } else {
        (false, input)
    };

    if rest.is_empty() {
        return WorkflowDoc {
            has_bom,
            eol: LineEnding::default_for_os(),
            ends_with_newline: false,
            sections: Vec::new(),
        };
    }

    let lines = split_raw_lines(rest);
    let eol = detect_eol(&lines);
    let ends_with_newline = rest.ends_with('\n');

    let mut boundaries: Vec<(usize, u8, String)> = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;

    for (idx, line) in lines.iter().enumerate() {
        if let Some((fc, fl)) = active_fence {
            if is_fence_closer(line.content, fc, fl) {
                active_fence = None;
            }
            continue;
        }
        if let Some((fc, fl)) = parse_fence_opener(line.content) {
            active_fence = Some((fc, fl));
            continue;
        }
        if let Some((level, title)) = parse_heading(line.content) {
            boundaries.push((idx, level, title.to_owned()));
        }
    }

    let mut ranges: Vec<(usize, usize, u8, String)> = Vec::new();
    let first_heading = boundaries.first().map(|b| b.0).unwrap_or(lines.len());
    if first_heading > 0 {
        ranges.push((0, first_heading, 0, String::new()));
    }
    for (bi, (line_idx, level, title)) in boundaries.iter().enumerate() {
        let end = boundaries.get(bi + 1).map(|b| b.0).unwrap_or(lines.len());
        ranges.push((*line_idx, end, *level, title.clone()));
    }

    let sections = ranges
        .into_iter()
        .enumerate()
        .map(|(sec_idx, (start_line, end_line, level, title))| {
            let raw_start = lines[start_line].start;
            let raw_end = lines[end_line - 1].end;
            let raw = rest[raw_start..raw_end].to_owned();
            let body_start = if level == 0 {
                start_line
            } else {
                start_line + 1
            };
            let body_lines: Vec<&str> = lines[body_start..end_line]
                .iter()
                .map(|l| l.content)
                .collect();
            let body = parse_body(&body_lines, level);
            Section {
                id: format!("s{sec_idx}"),
                level,
                title,
                body,
                raw,
                dirty: false,
                title_dirty: false,
            }
        })
        .collect();

    WorkflowDoc {
        has_bom,
        eol,
        ends_with_newline,
        sections,
    }
}

/// Convert a flat list section back into normalized `\n`-delimited description text.
pub fn list_to_description(style: ListStyle, items: &[String]) -> String {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| format!("{}{}", list_marker(style, i), item))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Attempt to convert description text into a flat single-marker list.
/// Returns `Some((Dash, []))` for empty/whitespace-only text, or `Some((style, items))` iff every
/// non-blank line has zero leading whitespace and uses the same flat list marker.
pub fn can_convert_to_list(text: &str) -> Option<(ListStyle, Vec<String>)> {
    if text.trim().is_empty() {
        return Some((ListStyle::Dash, Vec::new()));
    }
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    try_parse_flat_list(&lines)
}

fn list_marker(style: ListStyle, index: usize) -> String {
    match style {
        ListStyle::Dash => "- ".to_owned(),
        ListStyle::Asterisk => "* ".to_owned(),
        ListStyle::Numbered => format!("{}. ", index + 1),
    }
}

fn render_body(body: &SectionBody, eol: &str) -> String {
    match body {
        SectionBody::List { style, items } => items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let clean = item.replace(['\r', '\n'], "");
                format!("{}{}", list_marker(*style, i), clean)
            })
            .collect::<Vec<_>>()
            .join(eol),
        SectionBody::Description { text, .. } => {
            if text.is_empty() {
                String::new()
            } else {
                text.split('\n')
                    .map(|l| l.trim_end_matches('\r'))
                    .collect::<Vec<_>>()
                    .join(eol)
            }
        }
    }
}

fn ensure_separation_before_next(out: &mut String, eol_str: &str) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(eol_str);
        out.push_str(eol_str);
    }
}

/// Render a [`WorkflowDoc`] back to UTF-8 text. Unedited sections emit `sec.raw` verbatim so
/// `render(&parse(s)) == s` holds byte-for-byte.
pub fn render(doc: &WorkflowDoc) -> String {
    let mut out = String::new();
    if doc.has_bom {
        out.push('\u{FEFF}');
    }
    let eol_str = doc.eol.as_str();
    let total = doc.sections.len();

    for (idx, sec) in doc.sections.iter().enumerate() {
        let is_last = idx + 1 == total;
        if !sec.dirty && !sec.title_dirty && !sec.raw.is_empty() {
            out.push_str(&sec.raw);
            if !is_last {
                ensure_separation_before_next(&mut out, eol_str);
            }
            continue;
        }

        if !sec.dirty && sec.title_dirty && !sec.raw.is_empty() && sec.level > 0 {
            let hashes = "#".repeat(sec.level as usize);
            let (first_eol, rest) = match sec.raw.find('\n') {
                Some(pos) => {
                    if pos > 0 && sec.raw.as_bytes()[pos - 1] == b'\r' {
                        ("\r\n", &sec.raw[pos + 1..])
                    } else {
                        ("\n", &sec.raw[pos + 1..])
                    }
                }
                None => ("", ""),
            };
            out.push_str(&format!("{hashes} {}{first_eol}", sec.title));
            out.push_str(rest);
            if !is_last {
                ensure_separation_before_next(&mut out, eol_str);
            }
            continue;
        }

        let body_out = render_body(&sec.body, eol_str);
        if sec.level > 0 {
            let hashes = "#".repeat(sec.level as usize);
            out.push_str(&format!("{hashes} {}", sec.title));
            if !body_out.is_empty() {
                out.push_str(eol_str);
                out.push_str(eol_str);
                out.push_str(&body_out);
            }
        } else {
            out.push_str(&body_out);
        }

        if !is_last {
            if !(sec.level == 0 && body_out.is_empty()) {
                out.push_str(eol_str);
                out.push_str(eol_str);
            }
        } else if doc.ends_with_newline && !(sec.level == 0 && body_out.is_empty()) {
            out.push_str(eol_str);
        }
    }

    out
}

// ---- Section Subtree Helpers ----------------------------------------------------------------

/// Return the contiguous range `idx..end` covering `sections[idx]` and any nested child
/// sub-sections (`level > sections[idx].level`). Level-0 Intro sections have no children.
pub fn section_subtree_range(sections: &[Section], idx: usize) -> std::ops::Range<usize> {
    if idx >= sections.len() {
        return idx..idx;
    }
    let base_level = sections[idx].level;
    if base_level == 0 {
        return idx..idx + 1;
    }
    let mut end = idx + 1;
    while end < sections.len() && sections[end].level > base_level {
        end += 1;
    }
    idx..end
}

/// Return the index of the owning `##` (`level == 2`) parent for a `###` (`level == 3`)
/// sub-section, or `None` for top-level/Intro sections or orphan `###` sections.
pub fn parent_section_index(sections: &[Section], idx: usize) -> Option<usize> {
    if idx >= sections.len() || sections[idx].level != 3 {
        return None;
    }
    for j in (0..idx).rev() {
        match sections[j].level {
            2 => return Some(j),
            0 | 1 => return None,
            _ => {}
        }
    }
    None
}

/// Move `sections[idx]` up one sibling slot (within its `##` parent if `level == 3`, or as a
/// full subtree if `level <= 2`), respecting `min_idx`. Returns the moved section's new index.
#[allow(clippy::ptr_arg)]
pub fn move_section_up(sections: &mut Vec<Section>, idx: usize, min_idx: usize) -> Option<usize> {
    if idx <= min_idx || idx >= sections.len() {
        return None;
    }
    let level = sections[idx].level;
    if level == 3 {
        if sections[idx - 1].level != 3 {
            return None;
        }
        sections.swap(idx, idx - 1);
        return Some(idx - 1);
    }
    let my_range = section_subtree_range(sections, idx);
    let mut p = idx;
    let prev_start = loop {
        if p <= min_idx {
            return None;
        }
        p -= 1;
        if sections[p].level < level {
            return None;
        }
        if sections[p].level == level {
            break p;
        }
    };
    sections[prev_start..my_range.end].rotate_left(idx - prev_start);
    Some(prev_start)
}

/// Move `sections[idx]` down one sibling slot (within its `##` parent if `level == 3`, or as a
/// full subtree if `level <= 2`), respecting `min_idx`. Returns the moved section's new index.
#[allow(clippy::ptr_arg)]
pub fn move_section_down(sections: &mut Vec<Section>, idx: usize, min_idx: usize) -> Option<usize> {
    if idx < min_idx || idx >= sections.len() {
        return None;
    }
    let level = sections[idx].level;
    if level == 3 {
        if idx + 1 >= sections.len() || sections[idx + 1].level != 3 {
            return None;
        }
        sections.swap(idx, idx + 1);
        return Some(idx + 1);
    }
    let my_range = section_subtree_range(sections, idx);
    let next_idx = my_range.end;
    if next_idx >= sections.len() || sections[next_idx].level != level {
        return None;
    }
    let next_range = section_subtree_range(sections, next_idx);
    let my_len = my_range.len();
    let next_len = next_range.len();
    sections[idx..next_range.end].rotate_left(my_len);
    Some(idx + next_len)
}

/// Remove `sections[idx]` together with any nested child sub-sections, respecting `min_idx`.
pub fn remove_section_subtree(sections: &mut Vec<Section>, idx: usize, min_idx: usize) -> bool {
    if idx < min_idx || idx >= sections.len() {
        return false;
    }
    let range = section_subtree_range(sections, idx);
    sections.drain(range);
    true
}

/// Insert a new `level: 3` `SectionBody::Description` child at the end of `after_idx`'s `##`
/// parent subtree, or right after `after_idx` if `level == 3`. Returns the inserted index.
pub fn add_subsection(sections: &mut Vec<Section>, after_idx: usize, id: String) -> usize {
    let insert_idx = if after_idx >= sections.len() {
        sections.len()
    } else if sections[after_idx].level == 3 {
        after_idx + 1
    } else if sections[after_idx].level == 2 {
        section_subtree_range(sections, after_idx).end
    } else {
        after_idx + 1
    };
    sections.insert(
        insert_idx,
        Section {
            id,
            level: 3,
            title: "New sub-section".to_owned(),
            body: SectionBody::Description {
                text: String::new(),
                kept_verbatim: false,
            },
            raw: String::new(),
            dirty: true,
            title_dirty: false,
        },
    );
    insert_idx
}

// ---- Templates ------------------------------------------------------------------------------

/// Generic `AGENTS.md` starter template with `<angle-bracket>` placeholders and no app-specific
/// names or provider/model identifiers (plan-m24.md §3.5).
pub fn default_template(project_name: &str, eol: LineEnding) -> WorkflowDoc {
    let title = if project_name.trim().is_empty() {
        "<Project name>".to_owned()
    } else {
        project_name.trim().to_owned()
    };
    let sections = vec![
        Section {
            id: "s0".into(),
            level: 1,
            title,
            body: SectionBody::Description {
                text: "<One line: what this project is.>".into(),
                kept_verbatim: false,
            },
            raw: String::new(),
            dirty: false,
            title_dirty: false,
        },
        Section {
            id: "s1".into(),
            level: 2,
            title: "Rules".into(),
            body: SectionBody::List {
                style: ListStyle::Dash,
                items: vec![
                    "Code goes in <folder>.".into(),
                    "Write progress in <folder>, one file per agent per day.".into(),
                    "Never commit; the user commits.".into(),
                    "Ask before deleting files or running anything that cannot be undone.".into(),
                    "When all tasks are done, remove the agents you created.".into(),
                ],
            },
            raw: String::new(),
            dirty: false,
            title_dirty: false,
        },
        Section {
            id: "s2".into(),
            level: 2,
            title: "Agents".into(),
            body: SectionBody::List {
                style: ListStyle::Dash,
                items: vec![
                    "Planner: turns the request into a step-by-step plan with tasks.".into(),
                    "Designer: designs the screens as mockups (only when there is UI).".into(),
                    "Developer: builds from the plan and mockups.".into(),
                    "Tester: tests each acceptance criterion; reports pass or fail per criterion."
                        .into(),
                    "Reviewer: reviews the code against the plan; blocks until issues are fixed."
                        .into(),
                    "Documentation: keeps progress notes and user docs current.".into(),
                ],
            },
            raw: String::new(),
            dirty: false,
            title_dirty: false,
        },
        Section {
            id: "s3".into(),
            level: 2,
            title: "Work queue".into(),
            body: SectionBody::List {
                style: ListStyle::Numbered,
                items: vec![
                    "Planner".into(),
                    "Designer (only when the task has UI). No code starts until the user approves the plan and mockups.".into(),
                    "Developers".into(),
                    "Tester".into(),
                    "Reviewer".into(),
                    "Documentation".into(),
                ],
            },
            raw: String::new(),
            dirty: false,
            title_dirty: false,
        },
        Section {
            id: "s4".into(),
            level: 2,
            title: "Features and acceptance criteria".into(),
            body: SectionBody::Description {
                text: "1. **<Feature>**\n   - <What must be true for it to be done.>".into(),
                kept_verbatim: true,
            },
            raw: String::new(),
            dirty: false,
            title_dirty: false,
        },
        Section {
            id: "s5".into(),
            level: 2,
            title: "Specs".into(),
            body: SectionBody::List {
                style: ListStyle::Dash,
                items: vec![
                    "Plan: <docs/plan.md>".into(),
                    "Build and run: <docs/run.md>".into(),
                ],
            },
            raw: String::new(),
            dirty: false,
            title_dirty: false,
        },
    ];
    WorkflowDoc {
        has_bom: false,
        eol,
        ends_with_newline: true,
        sections,
    }
}

/// Minimal starter document with `# <Project name>` and an empty Intro ready for `+ Section`.
pub fn empty_template(project_name: &str, eol: LineEnding) -> WorkflowDoc {
    let title = if project_name.trim().is_empty() {
        "<Project name>".to_owned()
    } else {
        project_name.trim().to_owned()
    };
    WorkflowDoc {
        has_bom: false,
        eol,
        ends_with_newline: true,
        sections: vec![Section {
            id: "s0".into(),
            level: 1,
            title,
            body: SectionBody::Description {
                text: String::new(),
                kept_verbatim: false,
            },
            raw: String::new(),
            dirty: false,
            title_dirty: false,
        }],
    }
}

/// True when `text` contains an unreplaced `<placeholder>` token on a single line.
pub fn has_placeholder(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            while j < bytes.len()
                && bytes[j] != b'>'
                && bytes[j] != b'<'
                && bytes[j] != b'\n'
                && bytes[j] != b'\r'
            {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'>' {
                let inner = &text[i + 1..j];
                if !inner.trim().is_empty()
                    && !inner.starts_with("http://")
                    && !inner.starts_with("https://")
                {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

// ---- Line Diff ------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

fn diff_slice(old: &[&str], new: &[&str], old_off: usize, new_off: usize) -> Vec<Op> {
    let n = old.len();
    let m = new.len();
    if n == 0 && m == 0 {
        return Vec::new();
    }
    if n == 0 {
        return (0..m).map(|j| Op::Insert(new_off + j)).collect();
    }
    if m == 0 {
        return (0..n).map(|i| Op::Delete(old_off + i)).collect();
    }

    // Myers O(ND) capped at max_d to keep worst-case time bounded on huge diverging files.
    let max_d = (n + m).min(1_000);
    let offset = max_d as isize;
    let mut v = vec![0isize; 2 * max_d + 1];
    let mut trace: Vec<Vec<isize>> = Vec::new();

    'outer: for d in 0..=max_d {
        trace.push(v.clone());
        let d_i = d as isize;
        for k in (-d_i..=d_i).step_by(2) {
            let k_idx = (k + offset) as usize;
            let mut x = if k == -d_i || (k != d_i && v[k_idx - 1] < v[k_idx + 1]) {
                v[k_idx + 1]
            } else {
                v[k_idx - 1] + 1
            };
            let mut y = x - k;
            while x >= 0
                && y >= 0
                && (x as usize) < n
                && (y as usize) < m
                && old[x as usize] == new[y as usize]
            {
                x += 1;
                y += 1;
            }
            v[k_idx] = x;
            if (x as usize) >= n && (y as usize) >= m {
                break 'outer;
            }
        }
    }

    if trace.len() > max_d && (n + m) > max_d {
        // Fallback when edit script exceeds cap: emit deletions followed by insertions.
        let mut ops = Vec::with_capacity(n + m);
        for i in 0..n {
            ops.push(Op::Delete(old_off + i));
        }
        for j in 0..m {
            ops.push(Op::Insert(new_off + j));
        }
        return ops;
    }

    let mut ops = Vec::new();
    let mut x = n as isize;
    let mut y = m as isize;
    for (d, prev_v) in trace.iter().enumerate().rev() {
        let d_i = d as isize;
        let k = x - y;
        let prev_k = if k == -d_i
            || (k != d_i && prev_v[(k - 1 + offset) as usize] < prev_v[(k + 1 + offset) as usize])
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = prev_v[(prev_k + offset) as usize];
        let prev_y = prev_x - prev_k;

        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push(Op::Equal(old_off + x as usize, new_off + y as usize));
        }
        if d > 0 {
            if x == prev_x {
                y -= 1;
                ops.push(Op::Insert(new_off + y as usize));
            } else {
                x -= 1;
                ops.push(Op::Delete(old_off + x as usize));
            }
        }
    }
    ops.reverse();
    ops
}

fn split_diff_lines(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    s.split('\n').map(|l| l.trim_end_matches('\r')).collect()
}

/// Pure Rust line diff grouped into unified hunks with `context` surrounding lines.
pub fn diff_hunks(old: &str, new: &str, context: usize) -> Vec<DiffHunk> {
    if old == new {
        return Vec::new();
    }
    let old_lines = split_diff_lines(old);
    let new_lines = split_diff_lines(new);

    let mut prefix = 0usize;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix + prefix < old_lines.len()
        && suffix + prefix < new_lines.len()
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut ops = Vec::with_capacity(old_lines.len().max(new_lines.len()));
    for i in 0..prefix {
        ops.push(Op::Equal(i, i));
    }
    ops.extend(diff_slice(
        &old_lines[prefix..old_lines.len() - suffix],
        &new_lines[prefix..new_lines.len() - suffix],
        prefix,
        prefix,
    ));
    for k in 0..suffix {
        let oi = old_lines.len() - suffix + k;
        let ni = new_lines.len() - suffix + k;
        ops.push(Op::Equal(oi, ni));
    }

    // Group changed ops with `context` lines into hunks.
    let mut change_ranges: Vec<(usize, usize)> = Vec::new();
    for (idx, op) in ops.iter().enumerate() {
        if !matches!(op, Op::Equal(_, _)) {
            let start = idx.saturating_sub(context);
            let end = (idx + context + 1).min(ops.len());
            if let Some(last) = change_ranges.last_mut() {
                if start <= last.1 {
                    last.1 = last.1.max(end);
                    continue;
                }
            }
            change_ranges.push((start, end));
        }
    }

    change_ranges
        .into_iter()
        .map(|(start, end)| {
            let mut lines = Vec::with_capacity(end - start);
            let mut old_start = None;
            let mut new_start = None;
            let mut old_count = 0usize;
            let mut new_count = 0usize;
            for &op in &ops[start..end] {
                match op {
                    Op::Equal(oi, ni) => {
                        old_start.get_or_insert(oi + 1);
                        new_start.get_or_insert(ni + 1);
                        old_count += 1;
                        new_count += 1;
                        lines.push(DiffLine {
                            kind: DiffKind::Context,
                            old_line: Some(oi + 1),
                            new_line: Some(ni + 1),
                            text: old_lines[oi].to_owned(),
                        });
                    }
                    Op::Delete(oi) => {
                        old_start.get_or_insert(oi + 1);
                        old_count += 1;
                        lines.push(DiffLine {
                            kind: DiffKind::Removed,
                            old_line: Some(oi + 1),
                            new_line: None,
                            text: old_lines[oi].to_owned(),
                        });
                    }
                    Op::Insert(ni) => {
                        new_start.get_or_insert(ni + 1);
                        new_count += 1;
                        lines.push(DiffLine {
                            kind: DiffKind::Added,
                            old_line: None,
                            new_line: Some(ni + 1),
                            text: new_lines[ni].to_owned(),
                        });
                    }
                }
            }
            let os = old_start.unwrap_or(0);
            let ns = new_start.unwrap_or(0);
            DiffHunk {
                header: format!("@@ -{os},{old_count} +{ns},{new_count} @@"),
                lines,
            }
        })
        .collect()
}

// ---- Bridge Planning ------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BridgeAction {
    /// Target file does not exist; saving creates it with `@AGENTS.md`.
    Create,
    /// Target file exists without `@AGENTS.md`; saving prepends `@AGENTS.md` at the top.
    Prepend,
    /// Target file already imports `@AGENTS.md`; no write needed.
    AlreadyPresent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgePlan {
    pub file_name: String,
    pub action: BridgeAction,
    /// Resulting file text when action != AlreadyPresent.
    pub new_text: Option<String>,
}

/// True when `content` contains an `@AGENTS.md` (or `@./AGENTS.md`, case-insensitive) import
/// line outside fenced code blocks. Strips optional UTF-8 BOM.
pub fn has_agents_import(content: &str) -> bool {
    let body = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    let mut active_fence: Option<(char, usize)> = None;
    for raw_line in body.split('\n') {
        let line = raw_line.trim_end_matches('\r');
        if let Some((fc, fl)) = active_fence {
            if is_fence_closer(line, fc, fl) {
                active_fence = None;
            }
            continue;
        }
        if let Some((fc, fl)) = parse_fence_opener(line) {
            active_fence = Some((fc, fl));
            continue;
        }
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('@') {
            if rest.eq_ignore_ascii_case("AGENTS.md") || rest.eq_ignore_ascii_case("./AGENTS.md") {
                return true;
            }
        }
    }
    false
}

/// Plan a local-only `@AGENTS.md` bridge write for `CLAUDE.md` (or `GEMINI.md` if verified).
pub fn plan_bridge(file_name: &str, existing: Option<&str>, default_eol: LineEnding) -> BridgePlan {
    match existing {
        None => BridgePlan {
            file_name: file_name.to_owned(),
            action: BridgeAction::Create,
            new_text: Some(format!("@AGENTS.md{}", default_eol.as_str())),
        },
        Some(s) if has_agents_import(s) => BridgePlan {
            file_name: file_name.to_owned(),
            action: BridgeAction::AlreadyPresent,
            new_text: None,
        },
        Some(s) => {
            let (bom, body) = if let Some(rest) = s.strip_prefix('\u{FEFF}') {
                ("\u{FEFF}", rest)
            } else {
                ("", s)
            };
            let eol = detect_eol_or_default(body, default_eol);
            let new_text = if body.trim().is_empty() {
                format!("{bom}@AGENTS.md{eol}")
            } else {
                format!("{bom}@AGENTS.md{eol}{eol}{body}")
            };
            BridgePlan {
                file_name: file_name.to_owned(),
                action: BridgeAction::Prepend,
                new_text: Some(new_text),
            }
        }
    }
}

fn detect_eol_or_default(s: &str, default_eol: LineEnding) -> &'static str {
    let lines = split_raw_lines(s);
    let has_any = lines.iter().any(|l| !l.eol.is_empty());
    if has_any {
        detect_eol(&lines).as_str()
    } else {
        default_eol.as_str()
    }
}

// ---- Replication Planning -------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReplicaAction {
    /// Target file does not exist on disk and will be created with replicated bytes.
    Create,
    /// Target file exists and matches the previous source, so it will be updated cleanly.
    Update,
    /// Target file already matches the source bytes.
    UpToDate,
    /// Target file exists with different content (not matching current or previous source).
    SkipDiverged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicaPlan {
    pub target: WorkflowTarget,
    pub file_name: String,
    pub action: ReplicaAction,
}

/// Determine the provider-required replica targets in deterministic order:
/// `AgentsMd`, `ClaudeMd`, `GeminiMd` (`GeminiMd` only when a `gemini` agent is present).
/// When `include_defaults` is true, always includes `AgentsMd` and `ClaudeMd`.
pub fn needed_replica_targets(providers: &[String], include_defaults: bool) -> Vec<WorkflowTarget> {
    let mut need_agents = include_defaults;
    let mut need_claude = include_defaults;
    let mut need_gemini = false;
    for raw in providers {
        match canonical_provider(raw).as_str() {
            "claude" => need_claude = true,
            "antigravity" | "codex" | "opencode" | "opencode-go" | "cursor" => {
                need_agents = true;
            }
            "gemini" => need_gemini = true,
            _ => {}
        }
    }
    let mut out = Vec::new();
    if need_agents {
        out.push(WorkflowTarget::AgentsMd);
    }
    if need_claude {
        out.push(WorkflowTarget::ClaudeMd);
    }
    if need_gemini {
        out.push(WorkflowTarget::GeminiMd);
    }
    out
}

/// Pure replication decision for a single target file.
pub fn plan_replica(
    target: WorkflowTarget,
    file_name: &str,
    exists: bool,
    matches_source: bool,
    matches_prev_source: bool,
) -> ReplicaPlan {
    let action = if !exists {
        ReplicaAction::Create
    } else if matches_source {
        ReplicaAction::UpToDate
    } else if matches_prev_source {
        ReplicaAction::Update
    } else {
        ReplicaAction::SkipDiverged
    };
    ReplicaPlan {
        target,
        file_name: file_name.to_owned(),
        action,
    }
}

// ---- Provider Reach -------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReachState {
    /// CLI reads the workflow file directly (or via confirmed `@AGENTS.md` bridge).
    Reads,
    /// CLI does not read the present file automatically (only start-brief fallback reaches it).
    NotRead,
    /// Provider uses start brief only (`custom`).
    ViaBrief,
    /// Provider CLI not verified yet (`cursor`, or `gemini` if S01b is unverified).
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderReach {
    pub provider: String,
    pub label: String,
    pub state: ReachState,
    pub detail: String,
}

/// Pure facts gathered by the root and parent-folder scan (plan-m24.md §3.8 & §4.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanFacts {
    #[serde(default)]
    pub saved_config_md: Option<String>,
    pub agents_md: Option<String>,
    pub claude_md: Option<String>,
    pub dot_claude_md: Option<String>,
    pub gemini_md: Option<String>,
    pub claude_imports_agents: bool,
    pub gemini_imports_agents: bool,
    #[serde(default)]
    pub claude_matches_agents: bool,
    #[serde(default)]
    pub gemini_matches_agents: bool,
    pub parent_claude_md: Option<PathBuf>,
    pub parent_file: Option<PathBuf>,
}

/// Normalize provider aliases to canonical identifiers.
pub fn canonical_provider(provider: &str) -> String {
    let k = provider.trim().to_ascii_lowercase();
    match k.as_str() {
        "agy" | "antigravity" => "antigravity".into(),
        "cursor-agent" | "cursor" => "cursor".into(),
        "claude-code" | "claude" => "claude".into(),
        "gemini-cli" | "gemini" => "gemini".into(),
        "opencode-go" | "opencode_go" | "opencode go" => "opencode-go".into(),
        _ => k,
    }
}

fn provider_label(canonical: &str) -> String {
    match canonical {
        "claude" => "Claude".into(),
        "antigravity" => "agy".into(),
        "gemini" => "Gemini".into(),
        "opencode" => "OpenCode".into(),
        "opencode-go" => "OpenCode Go".into(),
        "codex" => "Codex".into(),
        "cursor" => "Cursor".into(),
        "custom" => "Custom".into(),
        other => other.to_owned(),
    }
}

/// Compute provider reach ("Read by") for the given canonical or aliased provider list.
pub fn compute_reach(
    providers: &[String],
    facts: &ScanFacts,
    gemini_import_verified: bool,
) -> Vec<ProviderReach> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    let has_agents = facts.agents_md.is_some();
    let has_claude = facts.claude_md.is_some() || facts.dot_claude_md.is_some();

    for raw in providers {
        let canon = canonical_provider(raw);
        if canon.is_empty() || seen.iter().any(|s| s == &canon) {
            continue;
        }
        seen.push(canon.clone());
        let label = provider_label(&canon);
        let (state, detail) = match canon.as_str() {
            "claude" => {
                if has_claude {
                    if has_agents {
                        if facts.claude_matches_agents {
                            (ReachState::Reads, "reads CLAUDE.md".to_owned())
                        } else if facts.claude_imports_agents {
                            (
                                ReachState::Reads,
                                "reads CLAUDE.md -> @AGENTS.md".to_owned(),
                            )
                        } else {
                            (
                                ReachState::NotRead,
                                "CLAUDE.md differs from AGENTS.md; sync or replicate".to_owned(),
                            )
                        }
                    } else {
                        (ReachState::Reads, "reads CLAUDE.md".to_owned())
                    }
                } else if has_agents {
                    if facts.parent_claude_md.is_some() {
                        (
                            ReachState::NotRead,
                            "parent CLAUDE.md turns AGENTS.md off; add local CLAUDE.md bridge"
                                .to_owned(),
                        )
                    } else {
                        (ReachState::Reads, "reads AGENTS.md".to_owned())
                    }
                } else {
                    (
                        ReachState::NotRead,
                        "no workflow file in this folder".to_owned(),
                    )
                }
            }
            "antigravity" => {
                if has_agents {
                    (ReachState::Reads, "reads AGENTS.md".to_owned())
                } else if facts.gemini_md.is_some() {
                    (ReachState::Reads, "reads GEMINI.md".to_owned())
                } else {
                    (
                        ReachState::NotRead,
                        "agy reads AGENTS.md, not CLAUDE.md".to_owned(),
                    )
                }
            }
            "codex" => {
                if has_agents {
                    (ReachState::Reads, "reads AGENTS.md".to_owned())
                } else {
                    (
                        ReachState::NotRead,
                        "Codex reads AGENTS.md, not CLAUDE.md".to_owned(),
                    )
                }
            }
            "opencode" | "opencode-go" => {
                if has_agents {
                    (ReachState::Reads, "reads AGENTS.md".to_owned())
                } else if facts.claude_md.is_some() {
                    (
                        ReachState::Reads,
                        "reads CLAUDE.md when no AGENTS.md".to_owned(),
                    )
                } else {
                    (
                        ReachState::NotRead,
                        "reads AGENTS.md or CLAUDE.md".to_owned(),
                    )
                }
            }
            "gemini" => {
                if facts.gemini_md.is_some() {
                    if !has_agents || facts.gemini_matches_agents {
                        (ReachState::Reads, "reads GEMINI.md".to_owned())
                    } else if facts.gemini_imports_agents {
                        if gemini_import_verified {
                            (
                                ReachState::Reads,
                                "reads GEMINI.md -> @AGENTS.md".to_owned(),
                            )
                        } else {
                            (
                                ReachState::Unverified,
                                "GEMINI.md @AGENTS.md import not verified [U]".to_owned(),
                            )
                        }
                    } else {
                        (
                            ReachState::NotRead,
                            "GEMINI.md differs from AGENTS.md; sync or replicate".to_owned(),
                        )
                    }
                } else {
                    (ReachState::NotRead, "Gemini reads GEMINI.md".to_owned())
                }
            }
            "cursor" => (
                ReachState::Unverified,
                "cursor-agent not verified [U]".to_owned(),
            ),
            _ => (
                ReachState::ViaBrief,
                "start brief names the file".to_owned(),
            ),
        };
        out.push(ProviderReach {
            provider: canon,
            label,
            state,
            detail,
        });
    }
    out
}

/// True when a workflow file exists AND at least one provider on this floor has
/// `ReachState::NotRead`.
pub fn is_half_covered(facts: &ScanFacts, floor_reach: &[ProviderReach]) -> bool {
    let has_any_root = facts.saved_config_md.is_some()
        || facts.agents_md.is_some()
        || facts.claude_md.is_some()
        || facts.dot_claude_md.is_some();
    has_any_root && floor_reach.iter().any(|r| r.state == ReachState::NotRead)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE_CLAUDE: &str = include_str!("../tests/fixtures/example_claude.md");

    #[test]
    fn name_matchers_are_ascii_case_insensitive_and_exclude_non_root_files() {
        assert!(is_agents_md_name("AGENTS.md"));
        assert!(is_agents_md_name("agents.MD"));
        assert!(is_claude_md_name("CLAUDE.md"));
        assert!(is_claude_md_name("claude.md"));
        assert!(is_gemini_md_name("GEMINI.md"));
        assert!(is_gemini_md_name("gemini.Md"));
        assert!(is_root_workflow_name("Agents.Md"));
        assert!(is_root_workflow_name("claude.md"));
        assert!(!is_root_workflow_name("CLAUDE.local.md"));
        assert!(!is_root_workflow_name("GEMINI.md"));
        assert!(!is_root_workflow_name("README.md"));
    }

    #[test]
    fn parse_and_render_roundtrip_example_claude_md_byte_exact() {
        let doc = parse(EXAMPLE_CLAUDE);
        assert!(!doc.has_bom);
        assert_eq!(doc.eol, LineEnding::Crlf);
        assert!(doc.ends_with_newline);
        assert_eq!(doc.sections.len(), 8);

        assert_eq!(doc.sections[0].level, 1);
        assert_eq!(doc.sections[0].title, "Agent Monitor workspace");
        assert!(matches!(
            &doc.sections[0].body,
            SectionBody::Description {
                kept_verbatim: false,
                ..
            }
        ));

        for (idx, expected_title) in [
            (1, "Rules"),
            (4, "Work queue"),
            (5, "Features and acceptance criteria"),
            (6, "Priority order (set by the user 2026-11-14)"),
        ] {
            assert_eq!(doc.sections[idx].level, 2);
            assert_eq!(doc.sections[idx].title, expected_title);
            assert!(
                matches!(
                    &doc.sections[idx].body,
                    SectionBody::Description {
                        kept_verbatim: true,
                        ..
                    }
                ),
                "section {idx} ({expected_title}) must be kept_verbatim"
            );
        }

        // `## Agents` before `### Model reference` is now a clean flat Dash List.
        assert_eq!(doc.sections[2].level, 2);
        assert_eq!(doc.sections[2].title, "Agents");
        match &doc.sections[2].body {
            SectionBody::List { style, items } => {
                assert_eq!(*style, ListStyle::Dash);
                assert_eq!(items.len(), 7);
            }
            other => panic!("expected Dash List for Agents, got {other:?}"),
        }

        // `### Model reference (user, 2026-11-16)` is level 3 Description (table -> kept_verbatim).
        assert_eq!(doc.sections[3].level, 3);
        assert_eq!(doc.sections[3].title, "Model reference (user, 2026-11-16)");
        assert!(matches!(
            &doc.sections[3].body,
            SectionBody::Description {
                kept_verbatim: true,
                ..
            }
        ));

        assert_eq!(doc.sections[7].level, 2);
        assert_eq!(doc.sections[7].title, "Specs");
        match &doc.sections[7].body {
            SectionBody::List { style, items } => {
                assert_eq!(*style, ListStyle::Dash);
                assert_eq!(items.len(), 7);
            }
            other => panic!("expected Dash List for Specs, got {other:?}"),
        }

        let rendered = render(&doc);
        assert_eq!(rendered.as_bytes(), EXAMPLE_CLAUDE.as_bytes());
    }

    #[test]
    fn parse_and_render_roundtrip_all_edge_fixtures_byte_exact() {
        let fixtures = [
            "",
            "\u{FEFF}",
            "# Only heading",
            "\u{FEFF}# BOM + CRLF\r\n\r\nBody\r\n",
            "---\nfront: matter\n---\n\nPreamble text.\n\n# First\n\n- a\n- b\n",
            "# Mixed endings\r\n\nLine 1\nLine 2\r\n\n## Code\n\n```md\n# Not a heading\n## Also not\n```\n\n~~~txt\n# Tilde fence\n~~~\n",
            "# Setext\n\nSub\n===\n\nSub2\n---\n\n#tag no space\n  # indented\n\n### Level 3 stays inside\n\nText without trailing newline",
            "## Table section\n\n| A | B |\n|---|---|\n| 1 | 2 |\n",
            "## Numbered\n\n1. First\n2. Second\n3. Third\n",
            "## Asterisk\n\n* One\n* Two\n",
        ];

        for fixture in fixtures {
            let doc = parse(fixture);
            let out = render(&doc);
            assert_eq!(out.as_bytes(), fixture.as_bytes(), "fixture:\n{fixture:?}");
        }

        let num_doc = parse("## Numbered\n\n1. First\n2. Second\n");
        assert!(matches!(
            &num_doc.sections[0].body,
            SectionBody::List {
                style: ListStyle::Numbered,
                items
            } if items == &vec!["First".to_string(), "Second".to_string()]
        ));

        let table_doc = parse("## Table\n\n| A | B |\n|---|---|\n| 1 | 2 |\n");
        assert!(matches!(
            &table_doc.sections[0].body,
            SectionBody::Description {
                kept_verbatim: true,
                ..
            }
        ));
    }

    #[test]
    fn editing_or_renaming_one_section_leaves_others_byte_identical() {
        let mut doc = parse(EXAMPLE_CLAUDE);
        let original_s1_raw = doc.sections[1].raw.clone();
        let original_s2_raw = doc.sections[2].raw.clone();

        // Rename section 0 only (title_dirty = true, dirty = false)
        doc.sections[0].title = "Renamed workspace".into();
        doc.sections[0].title_dirty = true;
        // Edit section 7 list
        if let SectionBody::List { items, .. } = &mut doc.sections[7].body {
            items.push("New spec".into());
        }
        doc.sections[7].dirty = true;

        let out = render(&doc);
        assert!(
            out.starts_with("# Renamed workspace\r\n\r\nAgent Monitor is a desktop application")
        );
        assert!(out.contains(&original_s1_raw));
        assert!(out.contains(&original_s2_raw));
        assert!(out.ends_with("- New spec\r\n"));
    }

    #[test]
    fn inserting_after_unedited_section_without_trailing_newline_separates_headings() {
        let mut doc = parse("# Only heading");
        doc.sections.push(Section {
            id: "s1".into(),
            level: 2,
            title: "Added".into(),
            body: SectionBody::List {
                style: ListStyle::Dash,
                items: vec!["Item".into()],
            },
            raw: String::new(),
            dirty: true,
            title_dirty: false,
        });
        doc.ends_with_newline = true;
        let out = render(&doc);
        let eol = doc.eol.as_str();
        assert_eq!(
            out,
            format!("# Only heading{eol}{eol}## Added{eol}{eol}- Item{eol}")
        );
    }

    #[test]
    fn list_description_conversion_guards_work() {
        assert_eq!(
            can_convert_to_list("   \n  "),
            Some((ListStyle::Dash, vec![]))
        );
        assert_eq!(
            can_convert_to_list("- one\n- two"),
            Some((ListStyle::Dash, vec!["one".into(), "two".into()]))
        );
        assert_eq!(
            can_convert_to_list("* one\n* two"),
            Some((ListStyle::Asterisk, vec!["one".into(), "two".into()]))
        );
        assert_eq!(
            can_convert_to_list("1. one\n2. two"),
            Some((ListStyle::Numbered, vec!["one".into(), "two".into()]))
        );
        // Mixed markers, nested bullets, or paragraphs are rejected.
        assert_eq!(can_convert_to_list("- one\n  - nested"), None);
        assert_eq!(can_convert_to_list("- one\n1. two"), None);
        assert_eq!(can_convert_to_list("Paragraph\n- one"), None);

        let desc = list_to_description(ListStyle::Numbered, &["A".into(), "B".into()]);
        assert_eq!(desc, "1. A\n2. B");
    }

    #[test]
    fn templates_are_generic_and_roundtrip_cleanly() {
        let doc = default_template("MyApp", LineEnding::Lf);
        let text = render(&doc);
        assert!(!text.contains("Agent Monitor"));
        assert!(!text.contains("claude"));
        assert!(!text.contains("antigravity"));
        assert!(text.starts_with("# MyApp\n\n"));
        assert!(has_placeholder(&text));
        assert!(!has_placeholder("plain text <http://example.com> ok"));
        assert_eq!(render(&parse(&text)), text);

        let empty = empty_template("", LineEnding::Crlf);
        assert_eq!(render(&empty), "# <Project name>\r\n");
    }

    #[test]
    fn diff_hunks_produces_expected_context_and_changes() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let new = "a\nb\nC\nd\ne\nf\ng\nh\ni\n";
        assert!(diff_hunks(old, old, 3).is_empty());
        let hunks = diff_hunks(old, new, 1);
        assert_eq!(hunks.len(), 2);
        assert!(hunks[0]
            .lines
            .iter()
            .any(|l| l.kind == DiffKind::Removed && l.text == "c"));
        assert!(hunks[0]
            .lines
            .iter()
            .any(|l| l.kind == DiffKind::Added && l.text == "C"));
        assert!(hunks[1]
            .lines
            .iter()
            .any(|l| l.kind == DiffKind::Added && l.text == "i"));
    }

    #[test]
    fn bridge_planning_handles_create_prepend_bom_and_fences() {
        assert!(!has_agents_import("```\n@AGENTS.md\n```\n"));
        assert!(has_agents_import("\u{FEFF}@agents.md\r\n# Title\r\n"));
        assert!(has_agents_import("  @./AGENTS.md  \n"));

        let created = plan_bridge("CLAUDE.md", None, LineEnding::Crlf);
        assert_eq!(created.action, BridgeAction::Create);
        assert_eq!(created.new_text.as_deref(), Some("@AGENTS.md\r\n"));

        let already = plan_bridge("CLAUDE.md", Some("@AGENTS.md\n# Rules\n"), LineEnding::Crlf);
        assert_eq!(already.action, BridgeAction::AlreadyPresent);
        assert_eq!(already.new_text, None);

        let prepended = plan_bridge(
            "CLAUDE.md",
            Some("\u{FEFF}# Project\nBody\n"),
            LineEnding::Crlf,
        );
        assert_eq!(prepended.action, BridgeAction::Prepend);
        assert_eq!(
            prepended.new_text.as_deref(),
            Some("\u{FEFF}@AGENTS.md\n\n# Project\nBody\n")
        );
    }

    #[test]
    fn compute_reach_covers_all_providers_and_parent_trap() {
        let all = vec![
            "claude".into(),
            "agy".into(),
            "gemini".into(),
            "opencode".into(),
            "opencode-go".into(),
            "codex".into(),
            "cursor".into(),
            "custom".into(),
        ];

        // Case 1: AGENTS.md only, parent CLAUDE.md present -> Claude trap!
        let facts_parent_trap = ScanFacts {
            agents_md: Some("AGENTS.md".into()),
            parent_claude_md: Some(PathBuf::from(r"D:\Koding\CLAUDE.md")),
            ..Default::default()
        };
        let r1 = compute_reach(&all, &facts_parent_trap, GEMINI_IMPORT_VERIFIED);
        let state_of =
            |r: &[ProviderReach], p: &str| r.iter().find(|x| x.provider == p).unwrap().state;
        assert_eq!(state_of(&r1, "claude"), ReachState::NotRead);
        assert_eq!(state_of(&r1, "antigravity"), ReachState::Reads);
        assert_eq!(state_of(&r1, "codex"), ReachState::Reads);
        assert_eq!(state_of(&r1, "opencode"), ReachState::Reads);
        assert_eq!(state_of(&r1, "opencode-go"), ReachState::Reads);
        assert_eq!(state_of(&r1, "gemini"), ReachState::NotRead);
        assert_eq!(state_of(&r1, "cursor"), ReachState::Unverified);
        assert_eq!(state_of(&r1, "custom"), ReachState::ViaBrief);
        assert!(is_half_covered(&facts_parent_trap, &r1));

        // Case 2: AGENTS.md + local CLAUDE.md with @AGENTS.md bridge
        let facts_bridged = ScanFacts {
            agents_md: Some("AGENTS.md".into()),
            claude_md: Some("CLAUDE.md".into()),
            claude_imports_agents: true,
            parent_claude_md: Some(PathBuf::from(r"D:\Koding\CLAUDE.md")),
            ..Default::default()
        };
        let r2 = compute_reach(&["claude".into(), "agy".into()], &facts_bridged, false);
        assert_eq!(state_of(&r2, "claude"), ReachState::Reads);
        assert_eq!(state_of(&r2, "antigravity"), ReachState::Reads);
        assert!(!is_half_covered(&facts_bridged, &r2));

        // Case 3: CLAUDE.md only with claude + agy -> half covered
        let facts_claude_only = ScanFacts {
            claude_md: Some("CLAUDE.md".into()),
            ..Default::default()
        };
        let r3 = compute_reach(
            &["claude".into(), "agy".into(), "opencode".into()],
            &facts_claude_only,
            false,
        );
        assert_eq!(state_of(&r3, "claude"), ReachState::Reads);
        assert_eq!(state_of(&r3, "antigravity"), ReachState::NotRead);
        assert_eq!(state_of(&r3, "opencode"), ReachState::Reads);
        assert!(is_half_covered(&facts_claude_only, &r3));

        // Case 4: Full-file replication (claude_matches_agents + gemini_matches_agents)
        let facts_replicated = ScanFacts {
            saved_config_md: Some(".agentmonitor/savedconfig.md".into()),
            agents_md: Some("AGENTS.md".into()),
            claude_md: Some("CLAUDE.md".into()),
            gemini_md: Some("GEMINI.md".into()),
            claude_matches_agents: true,
            gemini_matches_agents: true,
            ..Default::default()
        };
        let r4 = compute_reach(
            &["claude".into(), "agy".into(), "gemini".into()],
            &facts_replicated,
            false,
        );
        assert_eq!(state_of(&r4, "claude"), ReachState::Reads);
        assert_eq!(
            r4.iter().find(|x| x.provider == "claude").unwrap().detail,
            "reads CLAUDE.md"
        );
        assert_eq!(state_of(&r4, "antigravity"), ReachState::Reads);
        assert_eq!(state_of(&r4, "gemini"), ReachState::Reads);
        assert_eq!(
            r4.iter().find(|x| x.provider == "gemini").unwrap().detail,
            "reads GEMINI.md"
        );
        assert!(!is_half_covered(&facts_replicated, &r4));

        // Case 5: Diverged CLAUDE.md (differs from AGENTS.md and no @AGENTS.md import) -> NotRead
        let facts_diverged = ScanFacts {
            agents_md: Some("AGENTS.md".into()),
            claude_md: Some("CLAUDE.md".into()),
            ..Default::default()
        };
        let r5 = compute_reach(&["claude".into(), "agy".into()], &facts_diverged, false);
        assert_eq!(state_of(&r5, "claude"), ReachState::NotRead);
        assert_eq!(
            r5.iter().find(|x| x.provider == "claude").unwrap().detail,
            "CLAUDE.md differs from AGENTS.md; sync or replicate"
        );
        assert!(is_half_covered(&facts_diverged, &r5));
    }

    #[test]
    fn level3_subsections_always_parse_as_description_and_roundtrip_byte_exact() {
        let src = "# Project\n\n## Agents\n\n- A\n- B\n\n### Sub bullets\n\n- item 1\n- item 2\n\n#### Level 4 stays inside\n\nBody\n\n```md\n### Fenced heading\n```\n";
        let doc = parse(src);
        assert_eq!(render(&doc).as_bytes(), src.as_bytes());
        assert_eq!(doc.sections.len(), 3);
        assert_eq!(doc.sections[1].level, 2);
        assert!(matches!(
            doc.sections[1].body,
            SectionBody::List {
                style: ListStyle::Dash,
                ..
            }
        ));
        assert_eq!(doc.sections[2].level, 3);
        assert_eq!(doc.sections[2].title, "Sub bullets");
        match &doc.sections[2].body {
            SectionBody::Description {
                text,
                kept_verbatim,
            } => {
                assert!(*kept_verbatim);
                assert!(text.contains("- item 1"));
                assert!(text.contains("#### Level 4 stays inside"));
                assert!(text.contains("### Fenced heading"));
            }
            other => panic!("level 3 must always be Description, got {other:?}"),
        }

        // Level 3 with only flat bullets is still Description (not List) with kept_verbatim = false.
        let flat_sub = "## Parent\n\n### Flat sub\n\n- one\n- two\n";
        let doc2 = parse(flat_sub);
        assert_eq!(doc2.sections.len(), 2);
        assert!(matches!(
            doc2.sections[1].body,
            SectionBody::Description {
                kept_verbatim: false,
                ..
            }
        ));
        assert_eq!(render(&doc2).as_bytes(), flat_sub.as_bytes());
    }

    #[test]
    fn subtree_helpers_move_add_and_remove_cleanly() {
        let mut doc =
            parse("# Title\n\n## First\n\n### Sub A\n\nA\n\n### Sub B\n\nB\n\n## Second\n\n### Sub C\n\nC\n");
        let s = &mut doc.sections;
        assert_eq!(section_subtree_range(s, 0), 0..6);
        assert_eq!(section_subtree_range(s, 1), 1..4);
        assert_eq!(section_subtree_range(s, 2), 2..3);
        assert_eq!(section_subtree_range(s, 4), 4..6);
        assert_eq!(parent_section_index(s, 0), None);
        assert_eq!(parent_section_index(s, 1), None);
        assert_eq!(parent_section_index(s, 2), Some(1));
        assert_eq!(parent_section_index(s, 3), Some(1));
        assert_eq!(parent_section_index(s, 5), Some(4));

        // Sub-section cannot move outside its ## parent.
        assert_eq!(move_section_up(s, 2, 1), None);
        assert_eq!(move_section_down(s, 3, 1), None);
        assert_eq!(move_section_up(s, 3, 1), Some(2));
        assert_eq!(s[2].title, "Sub B");
        assert_eq!(s[3].title, "Sub A");
        assert_eq!(move_section_down(s, 2, 1), Some(3));
        assert_eq!(s[2].title, "Sub A");

        // Parent ## moves as a whole subtree.
        assert_eq!(move_section_down(s, 1, 1), Some(3));
        let titles: Vec<_> = s.iter().map(|sec| sec.title.as_str()).collect();
        assert_eq!(
            titles,
            vec!["Title", "Second", "Sub C", "First", "Sub A", "Sub B"]
        );
        assert_eq!(move_section_up(s, 3, 1), Some(1));

        // add_subsection from parent ## inserts at end of parent subtree; from ### inserts right after.
        let ins1 = add_subsection(s, 1, "sub-new-1".into());
        assert_eq!(ins1, 4);
        assert_eq!(s[4].level, 3);
        assert!(matches!(s[4].body, SectionBody::Description { .. }));

        let ins2 = add_subsection(s, 2, "sub-new-2".into());
        assert_eq!(ins2, 3);
        assert_eq!(s[3].id, "sub-new-2");

        // remove_section_subtree removes parent and all its ### children, but respects min_idx.
        assert!(!remove_section_subtree(s, 0, 1));
        assert!(remove_section_subtree(s, 1, 1));
        let remaining: Vec<_> = s.iter().map(|sec| sec.title.as_str()).collect();
        assert_eq!(remaining, vec!["Title", "Second", "Sub C"]);
    }

    #[test]
    fn replica_target_selection_and_planning_rules_hold() {
        assert_eq!(
            needed_replica_targets(&[], false),
            Vec::<WorkflowTarget>::new()
        );
        assert_eq!(
            needed_replica_targets(&[], true),
            vec![WorkflowTarget::AgentsMd, WorkflowTarget::ClaudeMd]
        );
        assert_eq!(
            needed_replica_targets(
                &[
                    "gemini".into(),
                    "claude-code".into(),
                    "agy".into(),
                    "codex".into(),
                    "opencode".into(),
                    "opencode-go".into(),
                    "cursor".into(),
                    "custom".into(),
                ],
                false
            ),
            vec![
                WorkflowTarget::AgentsMd,
                WorkflowTarget::ClaudeMd,
                WorkflowTarget::GeminiMd,
            ]
        );
        // Gemini never added unless a gemini agent is present.
        assert_eq!(
            needed_replica_targets(&["agy".into()], false),
            vec![WorkflowTarget::AgentsMd]
        );

        assert_eq!(
            plan_replica(WorkflowTarget::AgentsMd, "AGENTS.md", false, false, false).action,
            ReplicaAction::Create
        );
        assert_eq!(
            plan_replica(WorkflowTarget::AgentsMd, "AGENTS.md", true, true, false).action,
            ReplicaAction::UpToDate
        );
        assert_eq!(
            plan_replica(WorkflowTarget::AgentsMd, "AGENTS.md", true, false, true).action,
            ReplicaAction::Update
        );
        assert_eq!(
            plan_replica(WorkflowTarget::AgentsMd, "AGENTS.md", true, false, false).action,
            ReplicaAction::SkipDiverged
        );
    }
}

/// A newer replica is drifted only when its raw bytes differ.
pub fn is_workflow_drift(
    master_time: std::time::SystemTime,
    master_hash: &str,
    replica_time: std::time::SystemTime,
    replica_hash: &str,
) -> bool {
    replica_time > master_time && replica_hash != master_hash
}

#[cfg(test)]
mod drift_tests {
    use super::is_workflow_drift;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn drift_requires_both_newer_time_and_different_bytes() {
        let master = UNIX_EPOCH + Duration::from_micros(2);
        for age in 1..=3 {
            for hash in ["same", "different"] {
                assert_eq!(
                    is_workflow_drift(
                        master,
                        "same",
                        UNIX_EPOCH + Duration::from_micros(age),
                        hash
                    ),
                    age == 3 && hash != "same"
                );
            }
        }
    }
}

/// Return the sole complete, nonempty full-document rewrite in a review.
pub fn review_rewrite(markdown: &str) -> Option<&str> {
    if markdown.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    let mut offset = 0;
    let mut start = None;
    let mut result = None;
    let mut other_fence = false;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "```workflow-rewrite" && !other_fence {
            if start.is_some() || result.is_some() {
                return None;
            }
            start = Some(offset + line.len());
        } else if trimmed == "```" {
            if let Some(begin) = start.take() {
                let text = &markdown[begin..offset];
                if text.trim().is_empty() {
                    return None;
                }
                result = Some(text);
            } else {
                other_fence = false;
            }
        } else if trimmed.starts_with("```") && start.is_none() {
            other_fence = true;
        }
        offset += line.len();
    }
    if start.is_some() {
        return None;
    }
    result
}

#[cfg(test)]
mod rewrite_tests {
    use super::review_rewrite;

    #[test]
    fn requires_one_complete_nonempty_rewrite() {
        let valid = "```workflow-rewrite\n# Rules\n```";
        assert_eq!(review_rewrite(valid), Some("# Rules\n"));
        assert_eq!(review_rewrite("```workflow-rewrite\n# Rules"), None);
        assert_eq!(review_rewrite("```workflow-rewrite\n \n```"), None);
        assert_eq!(review_rewrite(&format!("{valid}\n{valid}")), None);
    }
}
