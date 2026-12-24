//! API shapes of AI jobs run by temps (M27, plan-m27.md 1.3) and of the AI-assisted PRD flow.
//!
//! Plain data types exchanged through [`crate::EngineCommand`] and [`crate::EngineEvent`].

pub use am_core::ai_job::{AiJobKind, AiJobPhase, JobGen};

use super::workflow::{WorkflowReviewDraft, WorkflowReviewTarget, WorkflowRevision};

/// Which text a PRD generation takes as its structure.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TemplateRef {
    #[default]
    BuiltIn,
    Blank,
    /// A saved custom template (`tpl-...`).
    Custom(String),
}

impl TemplateRef {
    /// The text kept in `job.json`: `built-in`, `blank` or `custom:<id>`.
    pub fn to_code(&self) -> String {
        match self {
            TemplateRef::BuiltIn => "built-in".into(),
            TemplateRef::Blank => "blank".into(),
            TemplateRef::Custom(id) => format!("custom:{id}"),
        }
    }

    /// The reverse of [`TemplateRef::to_code`]; anything unknown is the built-in structure.
    pub fn from_code(code: &str) -> TemplateRef {
        match code {
            "blank" => TemplateRef::Blank,
            c => match c.strip_prefix("custom:") {
                Some(id) if !id.is_empty() => TemplateRef::Custom(id.to_owned()),
                _ => TemplateRef::BuiltIn,
            },
        }
    }
}

/// What the temp reviews or writes from. The engine rebuilds and verifies it (plan 1.4).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiJobInput {
    Workflow {
        target: WorkflowReviewTarget,
        expected: Vec<WorkflowRevision>,
        draft: Option<WorkflowReviewDraft>,
    },
    /// `draft: None` reviews the saved version, which must still hash to `expect_hash`.
    Prd {
        id: String,
        expect_hash: String,
        draft: Option<String>,
    },
    Generate {
        prompt: String,
        template: TemplateRef,
        /// Reviewer provider and model; `None` = No review.
        reviewer: Option<(String, String)>,
        /// The draft this run replaces when the user chose Regenerate (plus an optional extra
        /// instruction in `prompt`).
        regenerate_of: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiJobRequest {
    /// A UUID made by the UI; every event of the job carries it.
    pub job: String,
    pub kind: AiJobKind,
    pub provider: String,
    pub model: String,
    pub input: AiJobInput,
}

/// What a finished job produced.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiJobResult {
    /// The report (review) or the PRD body (writer), as the temp wrote it.
    pub markdown: String,
    /// The one `workflow-rewrite` / `prd-rewrite` block, when the report has one.
    pub rewrite: Option<String>,
    /// The reviewed file changed while the job ran: the report is shown, Apply is disabled.
    pub stale: bool,
    /// Saved report name (`PRD-N-<time>.md`) or the draft id of a generation.
    pub saved_as: Option<String>,
    /// A leading `# Title` line of a generated PRD (suggested title).
    pub suggested_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiJobEvent {
    pub job: String,
    pub kind: AiJobKind,
    pub phase: AiJobPhase,
    /// `"writing"` or `"reviewing"` for a generation.
    pub step: Option<String>,
    pub reason: Option<String>,
    /// The job's temp while one exists.
    pub temp: Option<String>,
    pub started_at: Option<String>,
    pub provider: String,
    pub model: String,
    pub result: Option<AiJobResult>,
    /// "`AGENTS.md` changed while the review ran ..." lines (plan 1.5).
    pub warnings: Vec<String>,
    /// The PRD a PRD review is about.
    pub prd: Option<String>,
    /// The request of a PRD generation (prompt, template, reviewer), for Run again.
    pub generate: Option<JobGen>,
}

/// One saved PRD review report.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdReviewItem {
    /// File name, `PRD-N-<yyyymmdd-hhmmss>.md`.
    pub name: String,
    pub time: String,
    pub provider: String,
    pub model: String,
    pub stale: bool,
    /// Hash of the saved PRD file the review was started on; empty for old reports.
    #[serde(default)]
    pub prd_hash: String,
}

/// One unaccepted AI PRD draft (`prds/drafts/<draft>/`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdDraftView {
    pub draft: String,
    pub prompt: String,
    pub suggested_title: Option<String>,
    pub text: String,
    /// The reviewer's notes (`review.md`), when a review ran.
    pub review: Option<String>,
    /// The reviewer's full revision, when it proposed one.
    pub rewrite: Option<String>,
    pub writer: (String, String),
    pub reviewer: Option<(String, String)>,
    pub created_at: String,
    /// The structure the draft was written from; Regenerate uses it again.
    pub template: TemplateRef,
}

/// News of the PRD AI store (reviews and drafts); no `PrdEvent` variant is changed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrdAiEvent {
    ReviewHistory {
        id: String,
        items: Vec<PrdReviewItem>,
    },
    ReviewText {
        id: String,
        name: String,
        markdown: String,
    },
    Drafts(Vec<PrdDraftView>),
    /// The draft became PRD `prd_id`; the draft folder is gone.
    DraftAccepted {
        draft: String,
        prd_id: String,
    },
    DraftDiscarded {
        draft: String,
    },
    Refused {
        reason: String,
    },
}
