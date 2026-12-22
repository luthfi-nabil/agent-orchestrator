//! API shapes for Product Requirements Documents (PRDs) and Composer PRD Development Mode
//! (M25, plan-m25.md §3.5).
//!
//! Plain data types exchanged between `am-engine` and `am-app` via [`crate::EngineCommand`],
//! [`crate::EngineEvent`], and [`crate::FloorView`].

pub use am_core::prd::{
    ComposerPrdMode, ComposerPrdPref, PrdDoc, PrdMeta, PrdStatus, PromptInjectMode,
};
pub use am_core::prd_asset::{PrdAsset, PrdAssetInventory, PrdAssetSize};
pub use am_core::prd_template::{PrdTemplateEntry, PrdTemplateLoaded, PrdTemplatePreview};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdAssetError {
    pub source: PathBuf,
    pub reason: String,
}
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Lightweight PRD metadata entry included in [`crate::FloorView::prds`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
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
    #[serde(default)]
    pub file_missing: bool,
}

/// Summary list of PRDs plus persisted per-target composer PRD preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdSummaryList {
    #[serde(default)]
    pub items: Vec<PrdSummary>,
    #[serde(default)]
    pub composer_prefs: BTreeMap<String, ComposerPrdPref>,
}

/// Payload for [`crate::EngineCommand::PrdSave`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdSaveRequest {
    pub id: String,
    pub title: String,
    pub status: PrdStatus,
    pub owner: String,
    pub target_milestone: String,
    pub doc: PrdDoc,
    pub expect_hash: Option<String>,
    #[serde(default)]
    pub metadata_changed: bool,
}

/// Loaded PRD file plus metadata and parsed structured document.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdLoaded {
    pub meta: PrdMeta,
    pub path: PathBuf,
    pub hash: String,
    pub modified_iso: Option<String>,
    pub raw_text: String,
    pub doc: PrdDoc,
}

/// Answer to [`crate::EngineCommand::PrdOpen`] or [`crate::EngineCommand::PrdCreate`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)]
pub enum PrdOpenResult {
    Loaded(Box<PrdLoaded>),
    Refused {
        id: String,
        path: PathBuf,
        reason: String,
    },
}

/// Answer to a successful [`crate::EngineCommand::PrdSave`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdSaveResult {
    pub meta: PrdMeta,
    pub path: PathBuf,
    pub hash: String,
}

/// Disk state returned when [`crate::EngineCommand::PrdSave`] hits a hash/existence conflict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdConflict {
    pub id: String,
    pub path: PathBuf,
    pub disk_hash: Option<String>,
    pub disk_modified: Option<String>,
    pub disk_text: Option<String>,
}

/// Events emitted by the PRD module (`EngineEvent::Prd`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)]
pub enum PrdEvent {
    Templates {
        request_id: u64,
        entries: Vec<PrdTemplateEntry>,
    },
    TemplateLoaded {
        request_id: u64,
        template: PrdTemplateLoaded,
    },
    TemplatePreview {
        request_id: u64,
        preview: PrdTemplatePreview,
    },
    TemplateChanged {
        request_id: u64,
        id: String,
        revision: Option<String>,
    },
    Created {
        request_id: u64,
        loaded: Box<PrdLoaded>,
    },
    Assets {
        request_id: u64,
        inventory: PrdAssetInventory,
        errors: Vec<PrdAssetError>,
    },
    AssetPixels {
        request_id: u64,
        id: String,
        key: String,
        revision: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    Duplicated {
        request_id: u64,
        source: String,
        new_id: String,
        revision: String,
    },
    Refused {
        request_id: u64,
        id: String,
        reason: String,
        conflict: bool,
    },
    List(PrdSummaryList),
    Opened(PrdOpenResult),
    Saved(PrdSaveResult),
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
