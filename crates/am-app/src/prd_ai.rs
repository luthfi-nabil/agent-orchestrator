//! UI state and messages of the AI-assisted PRD features (M27 F3, plan-m27.md 1.7 and 1.8):
//! **Review with AI** (panel, history, rewrite) and **AI Assisted PRD Generation** (form, AI
//! drafts, preview, accept / edit / regenerate / discard).
//!
//! Boundary: no disk access. Everything goes through `EngineCommand::AiJob*` / `Prd*`.

use iced::widget::text_editor;

use crate::ai_job::PrdReviewItem;

/// Which template the generation starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GenTemplate {
    BuiltIn,
    Blank,
    Custom(String),
}

impl GenTemplate {
    pub fn from_ref(r: &crate::ai_job::TemplateRef) -> Self {
        match r {
            crate::ai_job::TemplateRef::BuiltIn => GenTemplate::BuiltIn,
            crate::ai_job::TemplateRef::Blank => GenTemplate::Blank,
            crate::ai_job::TemplateRef::Custom(id) => GenTemplate::Custom(id.clone()),
        }
    }

    pub fn to_ref(&self) -> crate::ai_job::TemplateRef {
        match self {
            GenTemplate::BuiltIn => crate::ai_job::TemplateRef::BuiltIn,
            GenTemplate::Blank => crate::ai_job::TemplateRef::Blank,
            GenTemplate::Custom(id) => crate::ai_job::TemplateRef::Custom(id.clone()),
        }
    }
}

/// The review panel of one PRD.
#[derive(Debug, Default)]
pub struct ReviewPanel {
    pub id: String,
    /// Review the unsaved editor text instead of the saved file.
    pub use_draft: bool,
    /// The text sent as the draft (and shown as "current" in the rewrite diff).
    pub draft_text: String,
    /// Hash of the saved file the review was asked against.
    pub hash: String,
    pub history: Vec<PrdReviewItem>,
    /// An older report opened from the history: (file name, markdown).
    pub shown: Option<(String, String)>,
    /// The job of this panel (its newest event holds the report).
    pub job: Option<String>,
    /// The rewrite diff is open.
    pub diff_open: bool,
}

/// The generation page.
#[derive(Debug)]
pub struct GenForm {
    pub prompt: text_editor::Content,
    pub template: GenTemplate,
    pub no_review: bool,
    pub job: Option<String>,
    pub regenerate_of: Option<String>,
}

impl Default for GenForm {
    fn default() -> Self {
        Self {
            prompt: text_editor::Content::new(),
            template: GenTemplate::BuiltIn,
            no_review: false,
            job: None,
            regenerate_of: None,
        }
    }
}

/// An opened AI draft.
#[derive(Debug)]
pub struct DraftPreview {
    pub draft: String,
    /// The reviewer's revision replaces the preview text (the writer version stays one click away).
    pub applied: bool,
    /// Hand edits: Some while the user edits the text.
    pub edit: Option<text_editor::Content>,
}

#[derive(Debug, Clone)]
pub struct AcceptForm {
    pub draft: String,
    pub title: String,
    pub owner: String,
    pub milestone: String,
}

#[derive(Debug)]
pub struct RegenForm {
    pub draft: String,
    pub extra: text_editor::Content,
}

/// What the PRD AI dialog (the one `Modal::PrdAi`) shows.
#[derive(Debug, Default)]
pub struct PrdAiUi {
    pub review: Option<ReviewPanel>,
    /// A PRD to open and then review (a list row's button): its id.
    pub pending_review: Option<String>,
    pub gen: Option<GenForm>,
    pub preview: Option<DraftPreview>,
    pub accept: Option<AcceptForm>,
    pub regen: Option<RegenForm>,
    /// Discard asks first: the draft id.
    pub discard: Option<String>,
    /// "Review saved version / my current draft": the PRD id.
    pub ask: Option<String>,
    pub notice: Option<String>,
}

impl PrdAiUi {
    pub fn close_dialogs(&mut self) {
        self.accept = None;
        self.regen = None;
        self.discard = None;
        self.ask = None;
    }
}

#[derive(Debug, Clone)]
pub enum PrdAiMsg {
    // ---- review ----
    /// A list row's "Review with AI": open the PRD, then the review.
    ReviewRow(String),
    /// The editor's "Review with AI": asks first when there are unsaved edits.
    ReviewAsk,
    ReviewSource(bool),
    ReviewStart,
    /// The editor strip's "Show": back to the panel of the running review.
    ReviewShow,
    ReviewClose,
    ReviewOpenHistory(String),
    ReviewDiff(bool),
    ReviewLoadRewrite,
    // ---- generation ----
    GenOpen,
    GenClose,
    GenPrompt(text_editor::Action),
    GenTemplate(GenTemplate),
    GenNoReview(bool),
    GenStart,
    GenAgain,
    // ---- drafts ----
    DraftOpen(String),
    DraftClose,
    DraftApplyRevision(bool),
    DraftEdit,
    DraftEditAction(text_editor::Action),
    /// Drop the hand edits and show the draft text again.
    DraftEditReset,
    AcceptOpen,
    AcceptTitle(String),
    AcceptOwner(String),
    AcceptMilestone(String),
    AcceptConfirm,
    RegenOpen,
    RegenAction(text_editor::Action),
    RegenConfirm,
    DiscardAsk,
    DiscardConfirm,
    /// Close whichever dialog is open.
    DialogCancel,
}
