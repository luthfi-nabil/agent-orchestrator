//! Job handoff formats, backup-model parser, journal, and continuation brief helpers
//! (`M23d-B01`, `docs/plan-m23b-d.md` §4, criteria `M23d.1a`, `M23d.2a–b`, `M23d.3a–c`).
//!
//! Pure and synchronous: no processes, no threads, no UI.

use crate::error::Result;
use crate::fsutil::{atomic_write_json, read_json};
use crate::layout::FloorLayout;
use crate::models::validate_model;
use crate::queue::QueueItem;
use crate::workflow::canonical_provider;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Known canonical provider keys accepted by backup model specs.
pub const KNOWN_PROVIDERS: [&str; 8] = [
    "claude",
    "antigravity",
    "gemini",
    "opencode",
    "opencode-go",
    "codex",
    "cursor",
    "custom",
];

/// Guardrails mode when the orchestrator (`lead`) hits its usage limit (Decision 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LeadLimitFallback {
    #[default]
    OneClick,
    Automatic,
}

impl LeadLimitFallback {
    pub fn as_str(self) -> &'static str {
        match self {
            LeadLimitFallback::OneClick => "one-click",
            LeadLimitFallback::Automatic => "automatic",
        }
    }
}

/// Ordered backup `(provider, model)` candidate parsed from workflow docs (`AGENTS.md` /
/// `savedconfig.md` / `CLAUDE.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupModelSpec {
    pub provider: String,
    pub model: String,
}

/// Stage of an in-progress worker/temp handoff persisted in `handoff-journal.json` (`M23d.3a`,
/// `M23d.3c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JournalStage {
    Stopping,
    MovingFiles,
    ReassigningBoard,
    StartingTarget,
}

/// Crash-safe manifest persisted at `<floor>/handoff-journal.json` during worker/temp handoff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffJournal {
    pub id: String,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub target_is_new: bool,
    pub stage: JournalStage,
    pub started_at: String,
    #[serde(default = "default_true")]
    pub carry_queue: bool,
    #[serde(default = "default_true")]
    pub carry_cards: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source_was_temp: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_parent: Option<String>,
    #[serde(default)]
    pub move_worktree: bool,
    /// Queue item IDs that were `Delivering` when handoff started and must never be moved.
    #[serde(default)]
    pub excluded_item_ids: Vec<String>,
    /// Inbox message IDs moved from `source` to `target`.
    #[serde(default)]
    pub move_message_ids: Vec<String>,
    /// Queued `Prompt` / `Messages` items moved from `source` to `target`.
    #[serde(default)]
    pub move_queue_items: Vec<QueueItem>,
    /// Attachment directory names (`q-<id>` and `<msg_id>`) moved from `source` to `target`.
    #[serde(default)]
    pub move_attachment_dirs: Vec<String>,
    /// Open card IDs (`status != Done`) whose `assignee` moves from `source` to `target`.
    #[serde(default)]
    pub reassign_cards: Vec<String>,
    /// Open `(card_id, humanQA_index)` asks (`status != Done` && open && `from == Some(source)`).
    #[serde(default)]
    pub reassign_asks: Vec<(String, usize)>,
}

fn default_true() -> bool {
    true
}

impl HandoffJournal {
    pub fn load(layout: &FloorLayout) -> Result<Option<Self>> {
        let p = layout.handoff_journal();
        if !p.exists() {
            return Ok(None);
        }
        read_json(&p).map(Some)
    }

    pub fn save(&self, layout: &FloorLayout) -> Result<()> {
        atomic_write_json(&layout.handoff_journal(), self)
    }

    pub fn remove(layout: &FloorLayout) -> Result<()> {
        match std::fs::remove_file(layout.handoff_journal()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(crate::error::Error::io(layout.handoff_journal(), e)),
        }
    }
}

fn fence_marker(trimmed: &str) -> Option<(char, usize)> {
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    (count >= 3).then_some((ch, count))
}

fn clean_token(raw: &str) -> String {
    raw.trim()
        .trim_matches('`')
        .trim_matches('*')
        .trim_matches('_')
        .trim()
        .to_owned()
}

fn is_ignored_placeholder(raw: &str) -> bool {
    let t = clean_token(raw).to_ascii_lowercase();
    t.is_empty() || matches!(t.as_str(), "none" | "-" | "—" | "n/a" | "na")
}

fn parse_pair(raw: &str) -> Option<BackupModelSpec> {
    if is_ignored_placeholder(raw) {
        return None;
    }
    let (prov_raw, model_raw) = raw.split_once('/')?;
    if is_ignored_placeholder(prov_raw) || is_ignored_placeholder(model_raw) {
        return None;
    }
    let prov_clean = clean_token(prov_raw);
    let model_clean = clean_token(model_raw);
    let provider = canonical_provider(&prov_clean);
    if !KNOWN_PROVIDERS.contains(&provider.as_str()) {
        return None;
    }
    let model = validate_model(&provider, &model_clean, &[]).ok()?;
    if model.trim().is_empty() {
        return None;
    }
    Some(BackupModelSpec { provider, model })
}

fn directive_rest(line: &str) -> Option<&str> {
    let mut s = line.trim();
    if let Some(after) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
        s = after.trim_start();
    }
    let s_unbold = s.trim_start_matches('*').trim_start();
    let lower = s_unbold.to_ascii_lowercase();
    for prefix in ["orchestrator backup:", "lead backup:", "lead fallback:"] {
        if lower.starts_with(prefix) {
            return Some(s_unbold[prefix.len()..].trim());
        }
    }
    None
}

fn parse_table_cells(line: &str) -> Option<Vec<&str>> {
    let t = line.trim();
    if !t.starts_with('|') {
        return None;
    }
    let inner = t.strip_prefix('|').unwrap_or(t);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let cells: Vec<&str> = inner.split('|').map(str::trim).collect();
    if cells.len() < 2 {
        return None;
    }
    if cells.iter().all(|c| {
        !c.is_empty()
            && c.chars()
                .all(|ch| matches!(ch, '-' | ':' | ' ' | '\t' | '='))
    }) {
        return None;
    }
    Some(cells)
}

fn push_unique(
    out: &mut Vec<BackupModelSpec>,
    seen: &mut HashSet<(String, String)>,
    spec: BackupModelSpec,
) {
    let key = (spec.provider.clone(), spec.model.to_ascii_lowercase());
    if seen.insert(key) {
        out.push(spec);
    }
}

/// Deterministically parse ordered backup `(provider, model)` pairs for `lead` from a workflow
/// Markdown document (`AGENTS.md` / `savedconfig.md` / `CLAUDE.md`):
/// - Ignores lines inside fenced code blocks (`` ``` `` or `~~~`).
/// - Priority 1: explicit `Orchestrator backup:` / `Lead backup:` / `Lead fallback:` directive line.
/// - Priority 2: Markdown table row whose first cell is `Orchestrator` or `Lead`.
/// - Ignores `none`, `-`, and `n/a`, canonicalizes providers, and validates models via
///   [`validate_model`].
pub fn parse_lead_backup_models(text: &str) -> Vec<BackupModelSpec> {
    let mut fence: Option<(char, usize)> = None;
    let mut saw_directive = false;
    let mut directive_out = Vec::new();
    let mut directive_seen = HashSet::new();
    let mut table_out = Vec::new();
    let mut table_seen = HashSet::new();

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if let Some((fch, fcount)) = fence {
            if let Some((c, n)) = fence_marker(trimmed) {
                if c == fch && n >= fcount && trimmed.chars().all(|x| x == fch) {
                    fence = None;
                }
            }
            continue;
        }
        if let Some((c, n)) = fence_marker(trimmed) {
            fence = Some((c, n));
            continue;
        }

        if let Some(rest) = directive_rest(trimmed) {
            saw_directive = true;
            for part in rest.split(',') {
                if let Some(spec) = parse_pair(part) {
                    push_unique(&mut directive_out, &mut directive_seen, spec);
                }
            }
            continue;
        }

        if let Some(cells) = parse_table_cells(trimmed) {
            let role = clean_token(cells[0]).to_ascii_lowercase();
            if matches!(role.as_str(), "orchestrator" | "lead") {
                for cell in &cells[1..] {
                    for part in cell.split(',') {
                        if let Some(spec) = parse_pair(part) {
                            push_unique(&mut table_out, &mut table_seen, spec);
                        }
                    }
                }
            }
        }
    }

    if saw_directive {
        directive_out
    } else {
        table_out
    }
}

/// Truncate `text` to at most `max_bytes` UTF-8 bytes from the start, aligned to char boundaries.
pub fn truncate_head_bytes(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    if max_bytes == 0 {
        return String::new();
    }
    let marker = "\n...(truncated)";
    let budget = max_bytes.saturating_sub(marker.len());
    let mut end = budget.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", text[..end].trim_end(), marker)
}

/// Truncate `text` to at most `max_bytes` UTF-8 bytes from the end, aligned to char boundaries.
pub fn truncate_tail_bytes(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    if max_bytes == 0 {
        return String::new();
    }
    let marker = "...(truncated)\n";
    let budget = max_bytes.saturating_sub(marker.len());
    let mut start = text.len().saturating_sub(budget);
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("{}{}", marker, text[start..].trim_start())
}

/// Extract the `## Rules (never moved)` section plus the newest notes tail of `memory.md` within
/// `max_bytes`.
pub fn extract_memory_rules_and_tail(memory_md: &str, max_bytes: usize) -> String {
    let trimmed = memory_md.trim();
    if trimmed.is_empty() || trimmed.len() <= max_bytes {
        return trimmed.to_owned();
    }
    let mut rules = String::new();
    let mut rest = String::new();
    let mut in_rules = false;
    for line in trimmed.lines() {
        let t = line.trim();
        if t.starts_with("## ") {
            in_rules = t.to_ascii_lowercase().starts_with("## rules");
        }
        if in_rules {
            if !rules.is_empty() {
                rules.push('\n');
            }
            rules.push_str(line);
        } else {
            if !rest.is_empty() {
                rest.push('\n');
            }
            rest.push_str(line);
        }
    }
    if rules.is_empty() {
        return truncate_tail_bytes(trimmed, max_bytes);
    }
    if rules.len() >= max_bytes {
        return truncate_head_bytes(&rules, max_bytes);
    }
    let rest_trimmed = rest.trim();
    if rest_trimmed.is_empty() {
        return rules;
    }
    let sep = "\n\n";
    let remaining = max_bytes.saturating_sub(rules.len() + sep.len());
    if remaining < 64 {
        return rules;
    }
    format!(
        "{rules}{sep}{}",
        truncate_tail_bytes(rest_trimmed, remaining)
    )
}

/// Pure inputs assembled by `am-engine/src/handoff_brief.rs` to render a continuation brief.
#[derive(Debug, Clone, Default)]
pub struct HandoffBriefInput {
    pub title: String,
    pub subtitle: String,
    pub protocol_path: String,
    pub workflow_path: Option<String>,
    pub user_note: String,
    pub auto_reason: Option<String>,
    pub temp_report_to: Option<String>,
    pub handoff_md: String,
    pub memory_md: String,
    pub activity_summary: String,
    pub board_md_path: String,
    pub board_summary: String,
    pub open_cards_summary: String,
    pub open_asks_summary: String,
    pub pending_work_summary: String,
    pub running_temps_summary: String,
}

/// Render a deterministic Markdown continuation brief from bounded sections (`M23d.1c`, `M23d.3a`).
pub fn build_continuation_brief(input: &HandoffBriefInput) -> String {
    let mut out = format!("# {}\n\n", input.title.trim());
    if !input.subtitle.trim().is_empty() {
        out.push_str(input.subtitle.trim());
        out.push_str("\n\n");
    }
    out.push_str(&format!("- Floor protocol: `{}`\n", input.protocol_path));
    out.push_str(&format!("- Plan board: `{}`\n", input.board_md_path));
    if let Some(wf) = &input.workflow_path {
        out.push_str(&format!("- Project rules: `{wf}` (read it first)\n"));
    }
    if let Some(parent) = &input.temp_report_to {
        out.push_str(&format!(
            "- Temp completion reporting: when finished, send ONE `act: \"done\"` message to `{parent}`.\n"
        ));
    }
    if let Some(reason) = input
        .auto_reason
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        out.push_str(&format!("- Automatic switch reason: {}\n", reason.trim()));
    }
    if !input.user_note.trim().is_empty() {
        out.push_str(&format!("\n## Handoff note\n{}\n", input.user_note.trim()));
    }
    let mut push_sec = |heading: &str, body: &str| {
        let t = body.trim();
        if !t.is_empty() {
            out.push_str(&format!("\n## {heading}\n{t}\n"));
        }
    };
    push_sec("Open cards", &input.open_cards_summary);
    push_sec("Open questions (humanQA)", &input.open_asks_summary);
    push_sec("Pending queue and inbox", &input.pending_work_summary);
    push_sec("Running temps", &input.running_temps_summary);
    push_sec("Recent handoff.md", &input.handoff_md);
    push_sec("Memory (Rules + recent notes)", &input.memory_md);
    push_sec("Recent activity", &input.activity_summary);
    push_sec("Plan board summary", &input.board_summary);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lead_backup_models_prioritizes_directive_over_table_and_ignores_fences() {
        let doc = r#"# Workflow

```markdown
Orchestrator backup: codex / gpt-5.1-codex
| Orchestrator | `codex` / `gpt-5.1-codex` |
```

| Role | 1st | Fallback |
|---|---|---|
| Orchestrator | `claude` / `sonnet` | `antigravity` / `Gemini 4 Neon (High)` |

Orchestrator backup: `agy` / `Gemini 4 Neon (High)`, none, `claude` / `opus-5.5`, -
"#;
        let parsed = parse_lead_backup_models(doc);
        assert_eq!(
            parsed,
            vec![
                BackupModelSpec {
                    provider: "antigravity".into(),
                    model: "gemini-4-neon-high".into(),
                },
                BackupModelSpec {
                    provider: "claude".into(),
                    model: "opus-5.5".into(),
                },
            ]
        );
    }

    #[test]
    fn parse_lead_backup_models_parses_lead_fallback_and_table_rows_and_ignores_invalid() {
        let table_doc = r#"### Model reference
| Role | 1st choice | Fallback |
|---|---|---|
| Planner | `claude` / `claude-opus-5-5` | none |
| Lead | `claude` / `sonnet-5.5` | n/a | `antigravity` / `Claude Opus 5.5 (High)` |
"#;
        let parsed = parse_lead_backup_models(table_doc);
        assert_eq!(
            parsed,
            vec![
                BackupModelSpec {
                    provider: "claude".into(),
                    model: "sonnet-5.5".into(),
                },
                BackupModelSpec {
                    provider: "antigravity".into(),
                    model: "claude-opus-5-5-high".into(),
                },
            ]
        );

        let fallback_doc =
            "Lead fallback: `antigravity` / `Claude Sonnet 4.6 (Thinking)`, `claude` / `haiku`";
        let parsed2 = parse_lead_backup_models(fallback_doc);
        assert_eq!(
            parsed2,
            vec![BackupModelSpec {
                provider: "claude".into(),
                model: "haiku".into(),
            }]
        );

        let none_doc = "Lead backup: none\n| Orchestrator | `claude` / `sonnet` |";
        assert!(parse_lead_backup_models(none_doc).is_empty());
    }

    #[test]
    fn handoff_journal_round_trips_and_removes() {
        let d = crate::testutil::tempdir();
        let l = FloorLayout::new(&d);
        std::fs::create_dir_all(l.floor()).unwrap();
        assert_eq!(HandoffJournal::load(&l).unwrap(), None);

        let j = HandoffJournal {
            id: "ho-1".into(),
            source: "ann".into(),
            target: "bob".into(),
            target_is_new: false,
            stage: JournalStage::MovingFiles,
            started_at: "2026-12-20T12:00:00Z".into(),
            carry_queue: true,
            carry_cards: true,
            note: "take over".into(),
            source_was_temp: false,
            source_parent: None,
            move_worktree: false,
            excluded_item_ids: vec!["q-0".into()],
            move_message_ids: vec!["m-1".into()],
            move_queue_items: vec![QueueItem::prompt(crate::queue::QueueSource::User, "hi")],
            move_attachment_dirs: vec!["q-1".into()],
            reassign_cards: vec!["AMN-1".into()],
            reassign_asks: vec![("AMN-1".into(), 0)],
        };
        j.save(&l).unwrap();
        let loaded = HandoffJournal::load(&l).unwrap().unwrap();
        assert_eq!(loaded, j);
        HandoffJournal::remove(&l).unwrap();
        assert_eq!(HandoffJournal::load(&l).unwrap(), None);
    }

    #[test]
    fn continuation_brief_extracts_memory_rules_and_truncates_utf8_cleanly() {
        let mem =
            "## Rules (never moved)\n- Always run tests.\n\n## Old\n".to_owned() + &"x".repeat(500);
        let extracted = extract_memory_rules_and_tail(&mem, 160);
        assert!(extracted.contains("## Rules (never moved)"));
        assert!(extracted.contains("Always run tests."));
        assert!(extracted.len() <= 160);

        let utf8 = "é".repeat(50);
        assert!(truncate_head_bytes(&utf8, 30).len() <= 30);
        assert!(truncate_tail_bytes(&utf8, 30).len() <= 30);
    }
}
