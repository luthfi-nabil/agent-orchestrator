//! AI jobs run by temps (M27, plan-m27.md section 1): the formats and the pure rules.
//!
//! `job.json` of a job folder, the check of `out.md`, and the parser of the one rewrite block a
//! report may carry. No processes and no UI types here; the service is `am-engine`'s `ai_job.rs`.

use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Value of the agent field `duty` for a temp the app starts for an AI job.
pub const DUTY_AI_JOB: &str = "ai-job";
/// Largest `out.md` and largest rewrite block (1 MiB).
pub const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
/// Largest draft the UI may send for a PRD review (1 MiB).
pub const MAX_DRAFT_BYTES: usize = 1024 * 1024;
/// Fence tag of a suggested workflow file rewrite.
pub const TAG_WORKFLOW_REWRITE: &str = "workflow-rewrite";
/// Fence tag of a suggested PRD rewrite.
pub const TAG_PRD_REWRITE: &str = "prd-rewrite";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AiJobKind {
    WorkflowReview,
    PrdReview,
    PrdWrite,
    PrdGenerateReview,
}

impl AiJobKind {
    /// The one-running-job-per-kind rule (Q9): generation and its reviewer share a slot.
    pub fn slot(self) -> AiJobKind {
        match self {
            AiJobKind::PrdGenerateReview => AiJobKind::PrdWrite,
            k => k,
        }
    }

    /// Label for messages such as "A PRD review is already running".
    pub fn label(self) -> &'static str {
        match self {
            AiJobKind::WorkflowReview => "workflow review",
            AiJobKind::PrdReview => "PRD review",
            AiJobKind::PrdWrite | AiJobKind::PrdGenerateReview => "PRD generation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AiJobPhase {
    #[default]
    Waiting,
    Starting,
    Running,
    Completed,
    Cancelled,
    Failed,
    Refused,
    Interrupted,
}

impl AiJobPhase {
    pub fn is_final(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Cancelled | Self::Failed | Self::Refused | Self::Interrupted
        )
    }
}

/// What the user asked a PRD generation for: kept in `job.json` and carried in the job's events,
/// so Run again after a restart starts from the same prompt, template and models.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobGen {
    pub prompt: String,
    /// `built-in`, `blank` or `custom:<id>`; an empty text means built-in.
    pub template: String,
    /// Reviewer provider and model; `None` = No review.
    pub reviewer: Option<(String, String)>,
    pub regenerate_of: Option<String>,
}

/// `ai-jobs/<job>/job.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobFile {
    pub job: String,
    pub kind: Option<AiJobKind>,
    pub provider: String,
    pub model: String,
    /// Id of the job's temp while one exists.
    pub temp: Option<String>,
    pub phase: AiJobPhase,
    /// `"writing"` or `"reviewing"` for generation.
    pub step: Option<String>,
    pub reason: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    /// File name (relative to the floor or project) to SHA-256 before the start (plan 1.5).
    pub input_hashes: std::collections::BTreeMap<String, String>,
    /// The PRD a PRD review is about (`PRD-N`); old files have none.
    pub prd: Option<String>,
    /// The request of a PRD generation; old files have none.
    pub generate: Option<JobGen>,
}

/// Why an `out.md` is not a valid report.
pub const OUT_INVALID: &str = "The AI agent ended without a valid report";

/// Checks the bytes of `out.md`: UTF-8, not blank, at most 1 MiB. Returns the text.
pub fn check_output(bytes: &[u8]) -> Result<String, &'static str> {
    if bytes.len() > MAX_OUTPUT_BYTES {
        return Err(OUT_INVALID);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| OUT_INVALID)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.trim().is_empty() {
        return Err(OUT_INVALID);
    }
    Ok(text.to_owned())
}

/// Finds the fenced block tagged `tag` in a report. `Ok(None)` when there is none. A block is
/// returned complete or not at all: see [`find_rewrite`]. Lines are joined with `\n`.
pub fn extract_rewrite(markdown: &str, tag: &str) -> Result<Option<String>, String> {
    let Some(range) = find_rewrite(markdown, tag)? else {
        return Ok(None);
    };
    let text = markdown[range].lines().collect::<Vec<_>>().join("\n");
    if text.len() > MAX_OUTPUT_BYTES {
        return Err(format!("The `{tag}` block is over 1 MiB"));
    }
    Ok(Some(text))
}

/// The byte range of the content of the one block tagged `tag`, by CommonMark's fence rules
/// (backticks or tildes; only a bare fence of the same character, at least as long, closes it).
///
/// An error when there are several such blocks, the block is not closed, a later block is left
/// open, or the block may have been cut short: a code block inside a rewrite that uses a fence as
/// long as the outer one ends the outer block early. That shows as an opening fence of that
/// length inside the block, or as a bare one after it, and either one refuses the block.
pub fn find_rewrite(markdown: &str, tag: &str) -> Result<Option<Range<usize>>, String> {
    let cut = || {
        format!(
            "The `{tag}` block may be cut short: a code fence inside or after it could also \
             close it. Run the job again so the AI puts a longer fence around the rewrite"
        )
    };
    // the open block, and where the tagged one's content starts
    let mut open: Option<(Fence, Option<usize>)> = None;
    let mut found: Option<(Range<usize>, Fence)> = None;
    let mut offset = 0;
    for line in markdown.split_inclusive('\n') {
        let at = offset;
        offset += line.len();
        let fence = Fence::read(line);
        if let (Some(f), Some((_, first))) = (&fence, &found) {
            if f.info.is_empty() && f.could_close(first) {
                return Err(cut());
            }
        }
        let Some(f) = fence else { continue };
        match &open {
            None => {
                let start = (f.info == tag).then_some(offset);
                if start.is_some() && found.is_some() {
                    return Err(format!("The report has more than one `{tag}` block"));
                }
                open = Some((f, start));
            }
            Some((outer, start)) => {
                if !f.could_close(outer) {
                    continue;
                }
                if f.info.is_empty() {
                    if let Some(start) = *start {
                        found = Some((start..at, *outer));
                    }
                    open = None;
                } else if start.is_some() {
                    return Err(cut());
                }
            }
        }
    }
    match open {
        Some((_, Some(_))) => Err(format!("The `{tag}` block is not closed")),
        Some(_) if found.is_some() => Err(format!(
            "The `{tag}` block may be cut short: the report's code fences do not balance"
        )),
        _ => Ok(found.map(|(range, _)| range)),
    }
}

/// One line that is a code fence.
#[derive(Debug, Clone, Copy)]
struct Fence<'a> {
    mark: char,
    len: usize,
    info: &'a str,
}

impl<'a> Fence<'a> {
    fn read(line: &'a str) -> Option<Fence<'a>> {
        let line = line.trim_end_matches(['\r', '\n']);
        let t = line.trim_start_matches(' ');
        if line.len() - t.len() > 3 {
            return None;
        }
        let mark = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
        let len = t.chars().take_while(|c| *c == mark).count();
        let info = t[len..].trim();
        if len < 3 || (mark == '`' && info.contains('`')) {
            return None;
        }
        Some(Fence { mark, len, info })
    }

    fn could_close(&self, open: &Fence) -> bool {
        self.mark == open.mark && self.len >= open.len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_check() {
        assert!(check_output(b"  \n").is_err());
        assert!(check_output(&[0xff, 0xfe]).is_err());
        assert!(check_output(&vec![b'a'; MAX_OUTPUT_BYTES + 1]).is_err());
        assert_eq!(check_output(b"# ok").unwrap(), "# ok");
        assert_eq!(check_output("\u{feff}hi".as_bytes()).unwrap(), "hi");
    }

    #[test]
    fn rewrite_block_rules() {
        let md = "# R\n```workflow-rewrite\nline1\nline2\n```\ntail";
        assert_eq!(
            extract_rewrite(md, TAG_WORKFLOW_REWRITE)
                .unwrap()
                .as_deref(),
            Some("line1\nline2")
        );
        assert_eq!(extract_rewrite(md, TAG_PRD_REWRITE).unwrap(), None);
        let two = format!("{md}\n{md}");
        assert!(extract_rewrite(&two, TAG_WORKFLOW_REWRITE).is_err());
        assert!(extract_rewrite("```prd-rewrite\nx", TAG_PRD_REWRITE).is_err());
    }

    #[test]
    fn rewrite_block_with_inner_fence_and_other_blocks() {
        let md = "```rust\nfn a(){}\n```\n````prd-rewrite\n## A\n```sh\nls\n```\n````\n";
        assert_eq!(
            extract_rewrite(md, TAG_PRD_REWRITE).unwrap().as_deref(),
            Some("## A\n```sh\nls\n```")
        );
        // a tag mentioned inside another block is not a block of its own
        let md = "```text\n```prd-rewrite\n```\n";
        assert_eq!(extract_rewrite(md, TAG_PRD_REWRITE).unwrap(), None);
    }

    // ---- M2: a rewrite with code blocks inside is complete or refused, never cut ----

    fn prd(md: &str) -> Result<Option<String>, String> {
        extract_rewrite(md, TAG_PRD_REWRITE)
    }

    #[test]
    fn a_rewrite_with_an_equally_long_inner_block_is_refused_not_cut() {
        let inner_json =
            "```prd-rewrite\n## A\n```json\n{}\n```\n## Section after the example\n```\n";
        let inner_bare =
            "```prd-rewrite\n## A\n```\ncode\n```\n## Section after the example\n```\n";
        let two_bare = "```prd-rewrite\n```\na\n```\nmid\n```\nb\n```\nend\n```\n";
        // the outer block was never closed: the inner close would end it
        let no_outer_close = "```prd-rewrite\n## A\n```json\n{}\n```\n## After\n";
        for md in [inner_json, inner_bare, two_bare, no_outer_close] {
            let e = prd(md).expect_err(md);
            assert!(e.contains("longer fence"), "{e}");
        }
    }

    #[test]
    fn a_longer_or_tilde_outer_fence_keeps_every_inner_block() {
        let body = "## A\n```json\n{}\n```\n~~~~\n```\nnested\n```\n~~~~\n## After";
        let md = format!("# R\n`````prd-rewrite\n{body}\n`````\n\ntail\n```sh\nls\n```\n");
        assert_eq!(prd(&md).unwrap().as_deref(), Some(body));
        let body = "## A\n```json\n{}\n```\n## After";
        let md = format!("~~~prd-rewrite\n{body}\n~~~\n");
        assert_eq!(prd(&md).unwrap().as_deref(), Some(body));
    }

    #[test]
    fn crlf_and_no_inner_block() {
        let md = "# R\r\n````prd-rewrite\r\n## A\r\n```\r\nx\r\n```\r\n## B\r\n````\r\n";
        assert_eq!(prd(md).unwrap().as_deref(), Some("## A\n```\nx\n```\n## B"));
        let md = "```prd-rewrite\n## Only text\n```\nafter\n";
        assert_eq!(prd(md).unwrap().as_deref(), Some("## Only text"));
    }

    #[test]
    fn commonmark_fence_rules() {
        // four spaces of indentation is not a fence, and a shorter fence does not close
        let md = "````prd-rewrite\n    ````\n``` x\n````\n";
        assert_eq!(prd(md).unwrap().as_deref(), Some("    ````\n``` x"));
        // text after an equally long fence: it closes nothing, and the block is not trusted
        assert!(prd("````prd-rewrite\n```` x\n````\n").is_err());
        // a backtick fence's info string holds no backtick: this line opens nothing
        let md = "``` a ` b\n```prd-rewrite\nx\n```\n";
        assert_eq!(prd(md).unwrap().as_deref(), Some("x"));
        // an unclosed block after the rewrite: the report's fences do not balance
        assert!(prd("````prd-rewrite\nx\n````\n```sh\nls\n").is_err());
    }

    #[test]
    fn slots_and_phases() {
        assert_eq!(AiJobKind::PrdGenerateReview.slot(), AiJobKind::PrdWrite);
        assert_eq!(AiJobKind::PrdReview.slot(), AiJobKind::PrdReview);
        assert!(AiJobPhase::Interrupted.is_final());
        assert!(!AiJobPhase::Running.is_final());
    }

    #[test]
    fn job_file_loads_old_and_unknown_fields() {
        let j: JobFile = serde_json::from_str(r#"{"job":"j1","future":1}"#).unwrap();
        assert_eq!(j.job, "j1");
        assert_eq!(j.phase, AiJobPhase::Waiting);
        assert_eq!(j.prd, None);
        assert_eq!(j.generate, None);
    }

    #[test]
    fn job_file_keeps_its_prd_and_generation_request() {
        let mut j = JobFile {
            job: "j".into(),
            prd: Some("PRD-3".into()),
            generate: Some(JobGen {
                prompt: "a passkey".into(),
                template: "custom:tpl-1".into(),
                reviewer: Some(("codex".into(), "m".into())),
                regenerate_of: None,
            }),
            ..Default::default()
        };
        let back: JobFile = serde_json::from_str(&serde_json::to_string(&j).unwrap()).unwrap();
        assert_eq!(back, j);
        j.generate = None;
        assert_ne!(back, j);
    }
}
