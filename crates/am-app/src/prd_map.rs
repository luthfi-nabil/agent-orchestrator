//! Maps `am_engine::PrdEvent` / `PrdSummaryList` <-> UI PRD types (M25-F01).
//!
//! Keeps `am_engine` types isolated to `engine_backend.rs` and `prd_map.rs`.

use crate::prd::{
    ComposerPrdPref, PrdConflict, PrdMeta, PrdNote, PrdStatus, PrdSummary, PrdSummaryList,
};
use crate::workflow::WorkflowDoc;

pub fn summary(s: &am_engine::PrdSummary) -> PrdSummary {
    PrdSummary {
        id: s.id.clone(),
        title: s.title.clone(),
        file: s.file.clone(),
        path: s.path.clone(),
        status: PrdStatus::from_core(s.status),
        owner: s.owner.clone(),
        target_milestone: s.target_milestone.clone(),
        created_at: s.created_at.clone(),
        updated_at: s.updated_at.clone(),
        file_missing: s.file_missing,
    }
}

pub fn summary_list(list: &am_engine::PrdSummaryList) -> PrdSummaryList {
    PrdSummaryList {
        items: list.items.iter().map(summary).collect(),
        composer_prefs: list
            .composer_prefs
            .iter()
            .map(|(k, v)| (k.clone(), ComposerPrdPref::from_core(v)))
            .collect(),
    }
}

pub fn event(ev: am_engine::PrdEvent) -> PrdNote {
    match ev {
        am_engine::PrdEvent::List(list) => PrdNote::List(summary_list(&list)),
        am_engine::PrdEvent::Opened(res) => match res {
            am_engine::PrdOpenResult::Loaded(loaded) => PrdNote::Loaded {
                meta: PrdMeta::from_core(&loaded.meta),
                path: loaded.path,
                hash: loaded.hash,
                modified_iso: loaded.modified_iso,
                raw_text: loaded.raw_text,
                doc: WorkflowDoc::from_core(&loaded.doc),
            },
            am_engine::PrdOpenResult::Refused { id, path, reason } => {
                PrdNote::Refused { id, path, reason }
            }
        },
        am_engine::PrdEvent::Saved(s) => PrdNote::Saved {
            meta: PrdMeta::from_core(&s.meta),
            path: s.path,
            hash: s.hash,
        },
        am_engine::PrdEvent::SaveConflict(c) => PrdNote::SaveConflict(PrdConflict {
            id: c.id,
            path: c.path,
            disk_hash: c.disk_hash,
            disk_modified: c.disk_modified,
            disk_text: c.disk_text,
        }),
        am_engine::PrdEvent::SaveFailed { id, reason } => PrdNote::SaveFailed { id, reason },
        am_engine::PrdEvent::Deleted { id, unlinked_cards } => {
            PrdNote::Deleted { id, unlinked_cards }
        }
        other => PrdNote::Extended(other),
    }
}

/// Engine event -> UI state, against the real engine with a fake temp (M27 BE3).
#[cfg(test)]
mod real_engine_tests;
