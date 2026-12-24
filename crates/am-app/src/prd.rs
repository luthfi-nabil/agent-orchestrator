//! UI state, messages, and pure helpers for Product Requirements Documents (M25, plan-m25.md §4).
//!
//! Boundary: performs ZERO PRD disk reads or writes. All disk I/O goes through
//! `EngineCommand::Prd*`. Screens import UI-facing types from this module rather than
//! `am_core` or `am_engine`, while pure catalog, section-add, milestone-matching, and
//! prompt-preview helpers delegate directly to `am_core::prd`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use iced::widget::text_editor;

use am_core::prd as core;

use crate::workflow::{
    doc_render, ContentKind, EditorMode, ListStyle, Section, SectionBody, WorkflowDoc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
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

    pub fn is_targetable(self) -> bool {
        matches!(self, PrdStatus::Draft | PrdStatus::Active)
    }

    pub fn label(self) -> &'static str {
        match self {
            PrdStatus::Draft => "Draft",
            PrdStatus::Active => "Active",
            PrdStatus::Done => "Done",
            PrdStatus::Archived => "Archived",
        }
    }

    pub fn to_core(self) -> core::PrdStatus {
        match self {
            PrdStatus::Draft => core::PrdStatus::Draft,
            PrdStatus::Active => core::PrdStatus::Active,
            PrdStatus::Done => core::PrdStatus::Done,
            PrdStatus::Archived => core::PrdStatus::Archived,
        }
    }

    pub fn from_core(s: core::PrdStatus) -> Self {
        match s {
            core::PrdStatus::Draft => PrdStatus::Draft,
            core::PrdStatus::Active => PrdStatus::Active,
            core::PrdStatus::Done => PrdStatus::Done,
            core::PrdStatus::Archived => PrdStatus::Archived,
        }
    }
}

impl std::fmt::Display for PrdStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PromptInjectMode {
    #[default]
    Normal,
    PrdDev,
}

impl PromptInjectMode {
    pub fn to_core(self) -> core::PromptInjectMode {
        match self {
            PromptInjectMode::Normal => core::PromptInjectMode::Normal,
            PromptInjectMode::PrdDev => core::PromptInjectMode::PrdDev,
        }
    }

    pub fn from_core(m: core::PromptInjectMode) -> Self {
        match m {
            core::PromptInjectMode::Normal => PromptInjectMode::Normal,
            core::PromptInjectMode::PrdDev => PromptInjectMode::PrdDev,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ComposerPrdPref {
    pub mode: PromptInjectMode,
    pub prd_id: Option<String>,
}

impl ComposerPrdPref {
    pub fn from_core(p: &core::ComposerPrdPref) -> Self {
        Self {
            mode: PromptInjectMode::from_core(p.mode),
            prd_id: p.prd_id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrdSummary {
    pub id: String,
    pub title: String,
    pub file: String,
    pub path: PathBuf,
    pub status: PrdStatus,
    pub owner: String,
    pub target_milestone: String,
    pub created_at: String,
    pub updated_at: String,
    pub file_missing: bool,
}

impl PrdSummary {
    pub fn display_label(&self) -> String {
        let title = if self.title.chars().count() > 26 {
            let s: String = self.title.chars().take(25).collect();
            format!("{s}…")
        } else {
            self.title.clone()
        };
        format!("{} · {} [{}]", self.id, title, self.status.label())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrdSummaryList {
    pub items: Vec<PrdSummary>,
    pub composer_prefs: BTreeMap<String, ComposerPrdPref>,
}

impl PrdSummaryList {
    pub fn pref_for(&self, target: &str) -> ComposerPrdPref {
        self.composer_prefs.get(target).cloned().unwrap_or_default()
    }

    pub fn targetable_items(&self) -> Vec<&PrdSummary> {
        self.items
            .iter()
            .filter(|p| p.status.is_targetable() && !p.file_missing)
            .collect()
    }

    pub fn find(&self, id: &str) -> Option<&PrdSummary> {
        self.items.iter().find(|p| p.id == id)
    }

    pub fn active_draft_count(&self) -> usize {
        self.items
            .iter()
            .filter(|p| p.status.is_targetable())
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrdMeta {
    pub id: String,
    pub title: String,
    pub file: String,
    pub status: PrdStatus,
    pub owner: String,
    pub target_milestone: String,
    pub created_at: String,
    pub updated_at: String,
}

impl PrdMeta {
    pub fn from_core(m: &core::PrdMeta) -> Self {
        Self {
            id: m.id.clone(),
            title: m.title.clone(),
            file: m.file.clone(),
            status: PrdStatus::from_core(m.status),
            owner: m.owner.clone(),
            target_milestone: m.target_milestone.clone(),
            created_at: m.created_at.clone(),
            updated_at: m.updated_at.clone(),
        }
    }

    pub fn to_core(&self) -> core::PrdMeta {
        core::PrdMeta {
            id: self.id.clone(),
            title: self.title.clone(),
            file: self.file.clone(),
            status: self.status.to_core(),
            owner: self.owner.clone(),
            target_milestone: self.target_milestone.clone(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrdConflict {
    pub id: String,
    pub path: PathBuf,
    pub disk_hash: Option<String>,
    pub disk_modified: Option<String>,
    pub disk_text: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PrdNote {
    Extended(am_engine::PrdEvent),
    List(PrdSummaryList),
    Loaded {
        meta: PrdMeta,
        path: PathBuf,
        hash: String,
        modified_iso: Option<String>,
        raw_text: String,
        doc: WorkflowDoc,
    },
    Refused {
        id: String,
        path: PathBuf,
        reason: String,
    },
    Saved {
        meta: PrdMeta,
        path: PathBuf,
        hash: String,
    },
    SaveConflict(PrdConflict),
    SaveFailed {
        id: String,
        reason: String,
    },
    Deleted {
        id: String,
        unlinked_cards: usize,
    },
}

// ---- Pure Core Wrappers (zero I/O) ----------------------------------------------------------

#[derive(Debug, Clone)]
pub struct PrdCatalogItem {
    pub key: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub is_list: bool,
}

pub fn prd_catalog_items() -> Vec<PrdCatalogItem> {
    core::prd_catalog()
        .iter()
        .map(|e| PrdCatalogItem {
            key: e.key,
            title: e.title,
            summary: e.summary,
            is_list: e.list_style.is_some(),
        })
        .collect()
}

pub fn add_catalog_section(
    doc: &mut WorkflowDoc,
    key: &str,
    next_sec_num: &mut usize,
) -> Option<usize> {
    let mut core_doc = doc.to_core();
    let idx = core::add_catalog_section(&mut core_doc, key, next_sec_num)?;
    *doc = WorkflowDoc::from_core(&core_doc);
    Some(idx)
}

pub fn add_custom_section(
    doc: &mut WorkflowDoc,
    title: &str,
    as_list: bool,
    next_sec_num: &mut usize,
) -> usize {
    let mut core_doc = doc.to_core();
    let idx = core::add_custom_section(&mut core_doc, title, as_list, next_sec_num);
    *doc = WorkflowDoc::from_core(&core_doc);
    idx
}

/// Titles and levels (2 or 3) of the built-in PRD template, for the read-only view (M27).
pub fn builtin_template_outline() -> Vec<(u8, String)> {
    let meta = core::PrdMeta {
        id: "PRD-0".into(),
        title: String::new(),
        file: String::new(),
        status: core::PrdStatus::Draft,
        owner: String::new(),
        target_milestone: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    core::template_prd(&meta, am_core::workflow::LineEnding::Lf)
        .sections
        .iter()
        .filter(|s| s.level >= 2)
        .map(|s| (s.level, s.title.clone()))
        .collect()
}

pub fn find_plan_milestones(plan_md: &str, prd_id: &str) -> Vec<String> {
    core::find_plan_milestones(plan_md, prd_id)
}

/// M24-HF1 guard: suppress launching external editor/File Explorer during `cargo test` or `AM_DEMO`.
pub(crate) fn open_prd_external(path: &Path) -> Result<(), String> {
    if cfg!(test) || std::env::var_os("AM_DEMO").is_some() {
        return open_prd_external_with(path, &|_| Ok(()));
    }
    open_prd_external_with(path, &|p| open::that(p))
}

pub(crate) fn open_prd_external_with(
    path: &Path,
    opener: &dyn Fn(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    opener(path).map_err(|e| format!("Could not open {}: {e}", path.display()))
}

// ---- UI State & Messages --------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrdStatusFilter {
    #[default]
    All,
    Draft,
    Active,
    Done,
    Archived,
}

impl PrdStatusFilter {
    pub const ALL: [PrdStatusFilter; 5] = [
        PrdStatusFilter::All,
        PrdStatusFilter::Draft,
        PrdStatusFilter::Active,
        PrdStatusFilter::Done,
        PrdStatusFilter::Archived,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PrdStatusFilter::All => "All",
            PrdStatusFilter::Draft => "Draft",
            PrdStatusFilter::Active => "Active",
            PrdStatusFilter::Done => "Done",
            PrdStatusFilter::Archived => "Archived",
        }
    }

    pub fn matches(self, status: PrdStatus) -> bool {
        match self {
            PrdStatusFilter::All => true,
            PrdStatusFilter::Draft => status == PrdStatus::Draft,
            PrdStatusFilter::Active => status == PrdStatus::Active,
            PrdStatusFilter::Done => status == PrdStatus::Done,
            PrdStatusFilter::Archived => status == PrdStatus::Archived,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PrdStage {
    #[default]
    List,
    Editing,
    Refused {
        id: String,
        path: PathBuf,
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct PrdCreateState {
    pub custom: Option<am_engine::PrdTemplateLoaded>,
    pub pending_custom: bool,
    pub error: Option<String>,
    pub title: String,
    pub owner: String,
    pub target_milestone: String,
    pub from_template: bool,
    pub show_errors: bool,
}

impl PrdCreateState {
    pub fn new(from_template: bool) -> Self {
        Self {
            title: String::new(),
            owner: String::new(),
            target_milestone: String::new(),
            from_template,
            custom: None,
            pending_custom: false,
            error: None,
            show_errors: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PrdDeleteState {
    pub id: String,
    pub title: String,
    pub linked_cards: usize,
}

pub struct PrdUi {
    pub extended: ExtendedPrdUi,
    pub status_filter: PrdStatusFilter,
    pub search: String,
    pub stage: PrdStage,
    pub open_id: Option<String>,
    pub orig_meta: Option<PrdMeta>,
    pub title_draft: String,
    pub owner_draft: String,
    pub milestone_draft: String,
    pub status_draft: PrdStatus,
    pub path: Option<PathBuf>,
    pub hash: Option<String>,
    pub modified_iso: Option<String>,
    pub raw_text: String,
    pub doc: Option<WorkflowDoc>,
    pub selected_sec: Option<String>,
    pub mode: EditorMode,
    pub desc_editor: text_editor::Content,
    pub list_editors: Vec<text_editor::Content>,
    pub list_focus: Option<usize>,
    pub conflict: Option<PrdConflict>,
    pub compare_open: bool,
    pub save_error: Option<String>,
    pub toast: Option<String>,
    pub saving: bool,
    pub structure_dirty: bool,
    pub next_sec_seq: usize,
    pub catalog_open: bool,
    pub custom_open: bool,
    pub custom_title: String,
    pub custom_as_list: bool,
    pub confirm_back: bool,
    /// A whole-document change the app made (a loaded rewrite): the document text before and after.
    /// `App` turns it into one undo step and takes it away.
    pub pending_doc_step: Option<crate::undo::DocSnap>,
    /// The text of the loaded rewrite, for the "Undo suggested rewrite" button.
    pub review_undo: Option<String>,
}

impl Default for PrdUi {
    fn default() -> Self {
        Self {
            extended: ExtendedPrdUi::default(),
            status_filter: PrdStatusFilter::All,
            search: String::new(),
            stage: PrdStage::List,
            open_id: None,
            orig_meta: None,
            title_draft: String::new(),
            owner_draft: String::new(),
            milestone_draft: String::new(),
            status_draft: PrdStatus::Draft,
            path: None,
            hash: None,
            modified_iso: None,
            raw_text: String::new(),
            doc: None,
            selected_sec: None,
            mode: EditorMode::Edit,
            desc_editor: text_editor::Content::new(),
            list_editors: Vec::new(),
            list_focus: None,
            conflict: None,
            compare_open: false,
            save_error: None,
            toast: None,
            saving: false,
            structure_dirty: false,
            next_sec_seq: 1,
            catalog_open: false,
            custom_open: false,
            custom_title: String::new(),
            custom_as_list: true,
            confirm_back: false,
            pending_doc_step: None,
            review_undo: None,
        }
    }
}

impl PrdUi {
    pub fn metadata_changed(&self) -> bool {
        let Some(orig) = &self.orig_meta else {
            return false;
        };
        orig.title.trim() != self.title_draft.trim()
            || orig.status != self.status_draft
            || orig.owner.trim() != self.owner_draft.trim()
            || orig.target_milestone.trim() != self.milestone_draft.trim()
    }

    pub fn is_dirty(&self) -> bool {
        if !matches!(self.stage, PrdStage::Editing) {
            return false;
        }
        let Some(doc) = &self.doc else {
            return false;
        };
        self.structure_dirty
            || self.metadata_changed()
            || doc.sections.iter().any(Section::is_dirty)
    }

    pub fn can_save(&self) -> bool {
        self.is_dirty()
            && !self.saving
            && self.conflict.is_none()
            && !self.title_draft.trim().is_empty()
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

    pub fn sync_desc_editor(&mut self) {
        let text = match self.selected_section().map(|s| &s.body) {
            Some(SectionBody::Description { text, .. }) => text.clone(),
            _ => String::new(),
        };
        self.desc_editor = text_editor::Content::with_text(&text);
        self.sync_list_editors();
    }

    pub fn sync_list_editors(&mut self) {
        self.list_editors = match self.selected_section().map(|s| &s.body) {
            Some(SectionBody::List { items, .. }) => items
                .iter()
                .map(|item| text_editor::Content::with_text(item))
                .collect(),
            _ => Vec::new(),
        };
        self.list_focus = None;
    }

    pub fn select_section(&mut self, id: String) {
        self.selected_sec = Some(id);
        self.compare_open = false;
        self.sync_desc_editor();
    }

    pub fn kept_exact_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| {
            d.sections
                .iter()
                .filter(|s| !s.is_dirty() && !s.raw.is_empty())
                .count()
        })
    }

    pub fn has_catalog_section(&self, title: &str) -> bool {
        let Some(doc) = &self.doc else {
            return false;
        };
        let want = title.trim().to_ascii_lowercase();
        doc.sections
            .iter()
            .any(|s| s.level == 2 && s.title.trim().to_ascii_lowercase() == want)
    }

    /// Load a reviewer's rewrite as an unsaved draft: the open PRD keeps its metadata header, every
    /// other section becomes the proposal's and counts as edited. Nothing is written until Save.
    pub fn load_rewrite(&mut self, text: &str) -> bool {
        let Some(doc) = self.doc.as_mut() else {
            return false;
        };
        let Some(header) = doc.sections.first().cloned() else {
            return false;
        };
        let before = crate::undo::DocSnap {
            doc: doc.clone(),
            selected: self.selected_sec.clone(),
        };
        let mut parsed = WorkflowDoc::from_core(&core::parse(text)).sections;
        if parsed.first().is_some_and(|s| s.level == 0) {
            parsed.remove(0);
        }
        // The rewrite may repeat the "# PRD-N: Title" line; the header section covers it.
        parsed.retain(|s| s.level > 0);
        if parsed.is_empty() {
            return false;
        }
        let mut seq = self.next_sec_seq.max(doc.sections.len() + 1);
        for s in &mut parsed {
            s.id = format!("s{seq}");
            seq += 1;
            s.dirty = true;
            s.title_dirty = true;
            s.raw = String::new();
        }
        self.next_sec_seq = seq;
        let mut sections = vec![header];
        sections.extend(parsed);
        let first = sections.get(1).map(|s| s.id.clone());
        doc.sections = sections;
        self.structure_dirty = true;
        self.selected_sec = first;
        self.sync_desc_editor();
        self.review_undo = self.doc.as_ref().map(doc_render);
        self.pending_doc_step = Some(before);
        true
    }

    /// Puts a kept document back into the editor: undo or redo of a loaded rewrite.
    pub(crate) fn restore_doc(&mut self, snap: crate::undo::DocSnap) {
        self.structure_dirty = doc_render(&snap.doc) != self.raw_text;
        self.selected_sec = snap.selected;
        self.doc = Some(snap.doc);
        self.sync_desc_editor();
    }

    /// The editor still holds the loaded rewrite as it was loaded.
    pub fn can_undo_rewrite(&self) -> bool {
        self.review_undo
            .as_ref()
            .is_some_and(|applied| self.doc.as_ref().is_some_and(|d| doc_render(d) == *applied))
    }

    pub fn rendered_preview(&self) -> String {
        let Some(doc) = &self.doc else {
            return String::new();
        };
        if !self.metadata_changed() {
            return doc_render(doc);
        }
        let Some(orig) = &self.orig_meta else {
            return doc_render(doc);
        };
        let mut draft_meta = orig.clone();
        draft_meta.title = self.title_draft.trim().to_owned();
        draft_meta.status = self.status_draft;
        draft_meta.owner = self.owner_draft.trim().to_owned();
        draft_meta.target_milestone = self.milestone_draft.trim().to_owned();
        let mut core_doc = doc.to_core();
        core::sync_metadata_header(&mut core_doc, &draft_meta.to_core(), true);
        core::render(&core_doc)
    }

    pub fn reset_to_list(&mut self) {
        self.extended.inventory = None;
        self.extended.image = None;
        self.extended.thumbnails.clear();
        self.extended.thumbnail_requests.clear();
        self.extended.duplicate = None;
        self.extended.duplicate_hash = None;
        self.stage = PrdStage::List;
        self.open_id = None;
        self.orig_meta = None;
        self.path = None;
        self.hash = None;
        self.modified_iso = None;
        self.raw_text.clear();
        self.doc = None;
        self.selected_sec = None;
        self.conflict = None;
        self.compare_open = false;
        self.save_error = None;
        self.saving = false;
        self.structure_dirty = false;
        self.catalog_open = false;
        self.custom_open = false;
        self.confirm_back = false;
    }
}

#[derive(Debug, Clone)]
pub enum PrdMsg {
    ManageTemplates,
    TemplateOpen(String),
    /// Open the built-in template read-only (M27).
    TemplateOpenBuiltin,
    TemplateAddSubsection,
    TemplateMoveUp,
    TemplateMoveDown,
    TemplateRemoveConfirm,
    TemplateRemoveCancel,
    TemplateCancelDelete,
    TemplateNew,
    TemplateFromPrd,
    TemplateName(String),
    TemplateEdit(text_editor::Action),
    TemplateSelectSection(usize),
    TemplateSectionTitle(String),
    TemplateSectionBody(text_editor::Action),
    TemplateAddSection,
    TemplateRemoveSection,
    TemplatePreview,
    TemplateSave,
    TemplateRename,
    TemplateDelete,
    TemplateConfirmDelete,
    TemplateClose,
    CreateCustom(String),
    Duplicate(String),
    DuplicateSaved,
    DuplicateAfterSave,
    CancelDuplicate,
    RefreshAssets,
    ImportImages(Vec<PathBuf>),
    PickImages,
    PasteImage,
    PastedImage(crate::model::FloorId, String, Option<PathBuf>),
    PickedImages(crate::model::FloorId, String, Vec<PathBuf>),
    RenameImage(String, String),
    CommitImageAlt,
    DeleteImage(String),
    ConfirmDeleteImage,
    CancelDeleteImage,
    CopyImage(String),
    InsertImage(String),
    OpenImage(String),
    CloseImage,
    // List view
    StatusFilter(PrdStatusFilter),
    Search(String),
    Open(String),
    SetStatus(String, PrdStatus),
    ViewCards(String),
    DevelopWithLead(String),
    BackToList,
    ConfirmDiscardBack,
    CancelDiscardBack,
    // Create modal
    OpenCreateModal(bool),
    CreateTitle(String),
    CreateOwner(String),
    CreateMilestone(String),
    CreateMode(bool),
    CreateSubmit,
    // Delete modal
    OpenDeleteModal(String),
    DeleteArchiveInstead(String),
    DeleteConfirm(String),
    // Editor top bar & metadata
    SetMode(EditorMode),
    Reload,
    OpenExternal,
    Save,
    MetaTitle(String),
    MetaStatus(PrdStatus),
    MetaOwner(String),
    MetaMilestone(String),
    // Section tree
    SelectSection(String),
    ToggleCatalog,
    AddCatalogSection(String),
    ToggleCustomForm,
    CustomTitle(String),
    CustomKind(bool),
    AddCustomSection,
    AddSubSection,
    MoveSectionUp(usize),
    MoveSectionDown(usize),
    RemoveSection(usize),
    // Selected section editor
    SectionTitle(String),
    SetContentKind(ContentKind),
    SetListStyle(ListStyle),
    #[cfg(test)]
    ListItemEdit(usize, String),
    ListAction(usize, text_editor::Action),
    ListItemAdd,
    ListItemMoveUp(usize),
    ListItemMoveDown(usize),
    ListItemRemove(usize),
    DescAction(text_editor::Action),
    // Banners
    ToggleCompare,
    DismissToast,
    DismissSaveError,
}

/// M26a request state scoped to a floor. IDs never reset on navigation.
#[derive(Default)]
pub struct ExtendedPrdUi {
    /// The template Markdown before and after a section edit regenerated it; `App` records it as
    /// one undo step and takes it away.
    pub pending_template_regen: Option<(String, String)>,
    pub scratch: BTreeMap<u64, PathBuf>,
    pub thumbnails: BTreeMap<String, iced::widget::image::Handle>,
    pub thumbnail_requests: BTreeMap<u64, String>,
    pub templates: Vec<am_engine::PrdTemplateEntry>,
    pub template_request: u64,
    /// Counts the templates put into the builder; part of the undo keys of its boxes.
    pub template_serial: u64,
    pub catalog_request: u64,
    pub manage_templates: bool,
    pub template: Option<am_engine::PrdTemplateLoaded>,
    pub template_name: String,
    pub template_text: text_editor::Content,
    pub template_doc: Option<WorkflowDoc>,
    pub template_section: Option<usize>,
    pub template_body: text_editor::Content,
    pub template_preview: Option<am_engine::PrdTemplatePreview>,
    pub template_delete: bool,
    /// The built-in template is open read-only (M27).
    pub template_builtin: bool,
    /// Asking to remove a section that has subsections (M27).
    pub template_remove_confirm: bool,
    /// A refused delete (the template changed elsewhere), shown above the page (M27).
    pub template_delete_error: Option<String>,
    pub create_custom_request: u64,

    pub seq: u64,
    pub inventory: Option<am_engine::PrdAssetInventory>,
    pub asset_request: u64,
    pub pixel_request: u64,
    pub image: Option<iced::widget::image::Handle>,
    pub delete_image: Option<String>,
    pub rename_image: Option<(String, String)>,
    pub duplicate: Option<String>,
    pub copied_id: Option<String>,
    pub loading_custom: bool,
    pub duplicate_request: u64,
    pub duplicate_after_save: bool,
    pub duplicate_hash: Option<String>,
}
impl ExtendedPrdUi {
    pub fn load_template_text(&mut self, text: &str) {
        self.template_text = text_editor::Content::with_text(text);
        self.template_doc = Some(WorkflowDoc::from_core(&core::parse(text)));
        self.select_template_section(0);
    }

    pub fn select_template_section(&mut self, index: usize) {
        let section = self
            .template_doc
            .as_ref()
            .and_then(|doc| doc.sections.get(index));
        self.template_section = section.map(|_| index);
        let text = match section.map(|s| &s.body) {
            Some(SectionBody::Description { text, .. }) => text.clone(),
            Some(SectionBody::List { style, items }) => {
                crate::workflow::list_to_description(*style, items)
            }
            None => String::new(),
        };
        self.template_body = text_editor::Content::with_text(&text);
    }

    pub fn template_section_mut(&mut self) -> Option<&mut Section> {
        self.template_doc
            .as_mut()?
            .sections
            .get_mut(self.template_section?)
    }

    pub fn template_changed(&mut self) {
        if let Some(doc) = &self.template_doc {
            let before = self.template_text.text();
            self.template_text = text_editor::Content::with_text(&doc_render(doc));
            // One undo step for the regenerated Markdown (the first `before` of a batch stays).
            let after = self.template_text.text();
            let before = self
                .pending_template_regen
                .take()
                .map_or(before, |(first, _)| first);
            self.pending_template_regen = Some((before, after));
        }
        self.template_preview = None;
        self.template_request = self.next_request();
    }

    pub fn next_request(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

impl Drop for ExtendedPrdUi {
    fn drop(&mut self) {
        for path in self.scratch.values() {
            // Closing a floor abandons its current imports; remove clipboard scratch best-effort.
            let _ = std::fs::remove_file(path);
        }
    }
}
