//! In-memory demo simulation for PRDs and Composer PRD Development Mode (M25-F01, plan-m25.md §4.5).
//!
//! Performs zero real disk I/O. Seeds realistic demo PRDs (`PRD-1` Active, `PRD-2` Draft)
//! and supports create, open, conflict/refused simulation, save, meta update, delete with card
//! unlinking, composer preference persistence, and delivery-time prompt inspection.

#[path = "fake_prd_m26.rs"]
mod m26;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use am_core::prd as core;

use crate::bridge::{EngineCommand, EngineEvent};
use crate::model::{BoardData, FloorId};
use crate::prd::{
    ComposerPrdPref, PrdConflict, PrdMeta, PrdNote, PrdStatus, PrdSummary, PrdSummaryList,
    PromptInjectMode,
};
use crate::workflow::WorkflowDoc;

#[derive(Debug, Clone)]
pub struct FakePrdFile {
    pub meta: PrdMeta,
    pub path: PathBuf,
    pub text: String,
    pub hash: String,
    pub modified_iso: Option<String>,
}

pub struct DemoPrd {
    assets: BTreeMap<String, Vec<am_engine::PrdAsset>>,
    pub(crate) templates: BTreeMap<String, am_engine::PrdTemplateLoaded>,
    pub root: PathBuf,
    pub next_id: u64,
    pub files: BTreeMap<String, FakePrdFile>,
    pub composer_prefs: BTreeMap<String, ComposerPrdPref>,
    pub refused: HashMap<String, String>,
    pub force_missing: HashMap<String, bool>,
    seq: u64,
}

fn demo_hash(bytes: &[u8]) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in bytes {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b);
    }
    format!("{h1:016x}{h2:016x}")
}

impl DemoPrd {
    pub fn seed(root: &Path) -> Self {
        let mut s = Self {
            root: root.to_path_buf(),
            templates: BTreeMap::new(),
            assets: BTreeMap::new(),
            next_id: 1,
            files: BTreeMap::new(),
            composer_prefs: BTreeMap::new(),
            refused: HashMap::new(),
            force_missing: HashMap::new(),
            seq: 1,
        };
        s.add_seeded(
            "Invoice Totals & VAT Migration",
            "lead",
            "M1 · Core Billing",
            PrdStatus::Active,
            true,
        );
        s.add_seeded(
            "Audit Log & Export Pipeline",
            "api-dev",
            "M2 · Compliance",
            PrdStatus::Draft,
            false,
        );
        s
    }

    fn prd_path(&self, id: &str) -> PathBuf {
        self.root
            .join(".agentmonitor")
            .join("prds")
            .join(format!("{id}.md"))
    }

    fn add_seeded(
        &mut self,
        title: &str,
        owner: &str,
        milestone: &str,
        status: PrdStatus,
        from_template: bool,
    ) {
        let id = format!("PRD-{}", self.next_id);
        self.next_id += 1;
        let now = "2026-12-20T09:00:00Z".to_owned();
        let meta = PrdMeta {
            id: id.clone(),
            title: title.to_owned(),
            file: format!("{id}.md"),
            status,
            owner: owner.to_owned(),
            target_milestone: milestone.to_owned(),
            created_at: now.clone(),
            updated_at: now,
        };
        let core_meta = meta.to_core();
        let core_doc = if from_template {
            core::template_prd(&core_meta, core::LineEnding::default_for_os())
        } else {
            let mut d = core::blank_prd(&core_meta, core::LineEnding::default_for_os());
            let mut seq = 10;
            let _ = core::add_catalog_section(&mut d, "executive_summary", &mut seq);
            let _ = core::add_catalog_section(&mut d, "scope", &mut seq);
            d
        };
        let text = core::render(&core_doc);
        let hash = demo_hash(text.as_bytes());
        let path = self.prd_path(&id);
        self.files.insert(
            id,
            FakePrdFile {
                meta,
                path,
                text,
                hash,
                modified_iso: Some("2026-12-20T09:00:00Z".to_owned()),
            },
        );
    }

    /// Accepting an AI draft (M27): the next PRD with the draft's body. Returns the list and the
    /// "accepted" news.
    pub fn accept_draft(
        &mut self,
        fid: FloorId,
        draft: &str,
        title: &str,
        owner: &str,
        milestone: &str,
        text: &str,
    ) -> Vec<EngineEvent> {
        let id = format!("PRD-{}", self.next_id);
        self.next_id += 1;
        self.seq += 1;
        let now = format!("2026-12-20T09:{:02}:00Z", self.seq % 60);
        let meta = PrdMeta {
            id: id.clone(),
            title: title.trim().to_owned(),
            file: format!("{id}.md"),
            status: PrdStatus::Draft,
            owner: owner.trim().to_owned(),
            target_milestone: milestone.trim().to_owned(),
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        let mut doc = core::blank_prd(&meta.to_core(), core::LineEnding::default_for_os());
        doc.sections.extend(
            core::parse(text)
                .sections
                .into_iter()
                .filter(|s| s.level > 0),
        );
        let rendered = core::render(&doc);
        let hash = demo_hash(rendered.as_bytes());
        let path = self.prd_path(&id);
        self.files.insert(
            id.clone(),
            FakePrdFile {
                meta,
                path,
                text: rendered,
                hash,
                modified_iso: Some(now),
            },
        );
        vec![
            EngineEvent::Prd {
                floor: fid,
                note: PrdNote::List(self.summary_list()),
            },
            EngineEvent::AiJob {
                floor: fid,
                note: crate::ai_job::AiJobNote::Prd(Box::new(
                    am_engine::PrdAiEvent::DraftAccepted {
                        draft: draft.to_owned(),
                        prd_id: id,
                    },
                )),
            },
        ]
    }

    pub fn summary_list(&self) -> PrdSummaryList {
        let items = self
            .files
            .values()
            .map(|f| PrdSummary {
                id: f.meta.id.clone(),
                title: f.meta.title.clone(),
                file: f.meta.file.clone(),
                path: f.path.clone(),
                status: f.meta.status,
                owner: f.meta.owner.clone(),
                target_milestone: f.meta.target_milestone.clone(),
                created_at: f.meta.created_at.clone(),
                updated_at: f.meta.updated_at.clone(),
                file_missing: self.force_missing.get(&f.meta.id).copied().unwrap_or(false),
            })
            .collect();
        PrdSummaryList {
            items,
            composer_prefs: self.composer_prefs.clone(),
        }
    }

    /// Simulate an external edit on disk (for testing SHA-256 disk-conflict flow).
    #[cfg(test)]
    pub fn simulate_external_edit(&mut self, id: &str, new_text: impl Into<String>) {
        if let Some(f) = self.files.get_mut(id) {
            let text = new_text.into();
            f.hash = demo_hash(text.as_bytes());
            f.text = text;
            self.seq += 1;
            f.modified_iso = Some(format!("2026-12-20T10:{:02}:00Z", self.seq % 60));
        }
    }

    /// Simulate a refused open (e.g. >1 MiB or invalid UTF-8).
    #[cfg(test)]
    pub fn simulate_refused(&mut self, id: &str, reason: impl Into<String>) {
        self.refused.insert(id.to_owned(), reason.into());
    }

    pub fn resolve_targetable(&self, raw_id: &str) -> Result<(&FakePrdFile, PathBuf), String> {
        let Some(id) = core::normalize_prd_id(raw_id) else {
            return Err(format!("invalid PRD id `{raw_id}`"));
        };
        let Some(f) = self.files.get(&id) else {
            return Err(format!("PRD `{id}` was not found"));
        };
        if !f.meta.status.is_targetable() {
            return Err(format!(
                "PRD `{id}` is {} — switch to an Active/Draft PRD or Normal mode",
                f.meta.status.label()
            ));
        }
        if self.force_missing.get(&id).copied().unwrap_or(false) {
            return Err(format!("PRD file {} is missing on disk", f.path.display()));
        }
        Ok((f, f.path.clone()))
    }

    pub fn format_prompt(&self, raw_id: &str, user_text: &str) -> Result<String, String> {
        let (f, path) = self.resolve_targetable(raw_id)?;
        let assets = self
            .assets
            .get(&f.meta.id)
            .filter(|assets| !assets.is_empty());
        let asset_dir = assets
            .and_then(|_| path.parent())
            .map(|parent| parent.join("assets").join(&f.meta.id));
        Ok(core::format_prd_prompt_with_assets(
            &f.meta.to_core(),
            &path,
            user_text,
            asset_dir.as_deref(),
        ))
    }

    pub fn handle(
        &mut self,
        fid: FloorId,
        cmd: &EngineCommand,
        board: &mut BoardData,
    ) -> Option<(Vec<EngineEvent>, bool)> {
        match cmd {
            EngineCommand::PrdList => {
                let ev = EngineEvent::Prd {
                    floor: fid,
                    note: PrdNote::List(self.summary_list()),
                };
                Some((vec![ev], false))
            }
            EngineCommand::PrdCreate {
                title,
                owner,
                target_milestone,
                from_template,
            } => {
                let clean = title.trim();
                if clean.is_empty() {
                    let ev = EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::SaveFailed {
                            id: String::new(),
                            reason: "PRD title cannot be empty".into(),
                        },
                    };
                    return Some((vec![ev], false));
                }
                let id = format!("PRD-{}", self.next_id);
                self.next_id += 1;
                self.seq += 1;
                let now = format!("2026-12-20T09:{:02}:00Z", self.seq % 60);
                let meta = PrdMeta {
                    id: id.clone(),
                    title: clean.to_owned(),
                    file: format!("{id}.md"),
                    status: PrdStatus::Draft,
                    owner: owner.trim().to_owned(),
                    target_milestone: target_milestone.trim().to_owned(),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                };
                let core_meta = meta.to_core();
                let core_doc = if *from_template {
                    core::template_prd(&core_meta, core::LineEnding::default_for_os())
                } else {
                    core::blank_prd(&core_meta, core::LineEnding::default_for_os())
                };
                let text = core::render(&core_doc);
                let hash = demo_hash(text.as_bytes());
                let path = self.prd_path(&id);
                let ui_doc = WorkflowDoc::from_core(&core::parse(&text));
                self.files.insert(
                    id.clone(),
                    FakePrdFile {
                        meta: meta.clone(),
                        path: path.clone(),
                        text: text.clone(),
                        hash: hash.clone(),
                        modified_iso: Some(now.clone()),
                    },
                );
                let evs = vec![
                    EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::List(self.summary_list()),
                    },
                    EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Loaded {
                            meta,
                            path,
                            hash,
                            modified_iso: Some(now),
                            raw_text: text,
                            doc: ui_doc,
                        },
                    },
                ];
                Some((evs, true))
            }
            EngineCommand::PrdOpen { id } => {
                let Some(norm) = core::normalize_prd_id(id) else {
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Refused {
                                id: id.clone(),
                                path: self.root.join(".agentmonitor").join("prds"),
                                reason: format!("invalid PRD id `{id}`"),
                            },
                        }],
                        false,
                    ));
                };
                if let Some(reason) = self.refused.get(&norm) {
                    let path = self.prd_path(&norm);
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Refused {
                                id: norm,
                                path,
                                reason: reason.clone(),
                            },
                        }],
                        false,
                    ));
                }
                let Some(f) = self.files.get(&norm) else {
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Refused {
                                id: norm.clone(),
                                path: self.prd_path(&norm),
                                reason: format!("PRD `{norm}` was not found"),
                            },
                        }],
                        false,
                    ));
                };
                let doc = WorkflowDoc::from_core(&core::parse(&f.text));
                Some((
                    vec![EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Loaded {
                            meta: f.meta.clone(),
                            path: f.path.clone(),
                            hash: f.hash.clone(),
                            modified_iso: f.modified_iso.clone(),
                            raw_text: f.text.clone(),
                            doc,
                        },
                    }],
                    false,
                ))
            }
            EngineCommand::PrdSave(req) => {
                let Some(norm) = core::normalize_prd_id(&req.id) else {
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::SaveFailed {
                                id: req.id.clone(),
                                reason: format!("invalid PRD id `{}`", req.id),
                            },
                        }],
                        false,
                    ));
                };
                let Some(existing) = self.files.get(&norm).cloned() else {
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::SaveFailed {
                                id: norm.clone(),
                                reason: format!("PRD `{norm}` was not found"),
                            },
                        }],
                        false,
                    ));
                };
                if req.title.trim().is_empty() {
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::SaveFailed {
                                id: norm,
                                reason: "PRD title cannot be empty".into(),
                            },
                        }],
                        false,
                    ));
                }
                if req.expect_hash.as_deref() != Some(existing.hash.as_str()) {
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::SaveConflict(PrdConflict {
                                id: norm,
                                path: existing.path,
                                disk_hash: Some(existing.hash),
                                disk_modified: existing.modified_iso,
                                disk_text: Some(existing.text),
                            }),
                        }],
                        false,
                    ));
                }
                self.seq += 1;
                let now = format!("2026-12-20T09:{:02}:00Z", self.seq % 60);
                let mut updated = existing.meta.clone();
                updated.title = req.title.trim().to_owned();
                updated.status = PrdStatus::from_core(req.status);
                updated.owner = req.owner.trim().to_owned();
                updated.target_milestone = req.target_milestone.trim().to_owned();
                updated.updated_at = now.clone();

                let mut doc = req.doc.clone();
                core::sync_metadata_header(&mut doc, &updated.to_core(), req.metadata_changed);
                let rendered = core::render(&doc);
                let hash = demo_hash(rendered.as_bytes());
                let path = existing.path.clone();
                self.files.insert(
                    norm,
                    FakePrdFile {
                        meta: updated.clone(),
                        path: path.clone(),
                        text: rendered,
                        hash: hash.clone(),
                        modified_iso: Some(now),
                    },
                );
                let evs = vec![
                    EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::List(self.summary_list()),
                    },
                    EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Saved {
                            meta: updated,
                            path,
                            hash,
                        },
                    },
                ];
                Some((evs, true))
            }
            EngineCommand::PrdUpdateMeta {
                id,
                title,
                status,
                owner,
                target_milestone,
            } => {
                let Some(norm) = core::normalize_prd_id(id) else {
                    return Some((vec![], false));
                };
                if let Some(f) = self.files.get_mut(&norm) {
                    if let Some(t) = title {
                        if !t.trim().is_empty() {
                            f.meta.title = t.trim().to_owned();
                        }
                    }
                    if let Some(st) = status {
                        f.meta.status = PrdStatus::from_core(*st);
                    }
                    if let Some(ow) = owner {
                        f.meta.owner = ow.trim().to_owned();
                    }
                    if let Some(tm) = target_milestone {
                        f.meta.target_milestone = tm.trim().to_owned();
                    }
                    self.seq += 1;
                    f.meta.updated_at = format!("2026-12-20T09:{:02}:00Z", self.seq % 60);
                    let mut doc = core::parse(&f.text);
                    core::sync_metadata_header(&mut doc, &f.meta.to_core(), true);
                    f.text = core::render(&doc);
                    f.hash = demo_hash(f.text.as_bytes());
                }
                Some((
                    vec![EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::List(self.summary_list()),
                    }],
                    true,
                ))
            }
            EngineCommand::PrdDelete { id } => {
                let Some(norm) = core::normalize_prd_id(id) else {
                    return Some((vec![], false));
                };
                self.files.remove(&norm);
                self.assets.remove(&norm);
                for pref in self.composer_prefs.values_mut() {
                    if pref.prd_id.as_deref() == Some(norm.as_str()) {
                        pref.mode = PromptInjectMode::Normal;
                        pref.prd_id = None;
                    }
                }
                let mut unlinked_cards = 0;
                for c in &mut board.cards {
                    if c.prd.as_deref() == Some(norm.as_str()) {
                        c.prd = None;
                        unlinked_cards += 1;
                    }
                }
                let evs = vec![
                    EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Deleted {
                            id: norm,
                            unlinked_cards,
                        },
                    },
                    EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::List(self.summary_list()),
                    },
                ];
                Some((evs, true))
            }
            EngineCommand::PrdSetComposerPref {
                target,
                mode,
                prd_id,
            } => {
                let clean_prd = prd_id.as_deref().and_then(core::normalize_prd_id);
                self.composer_prefs.insert(
                    target.clone(),
                    ComposerPrdPref {
                        mode: PromptInjectMode::from_core(*mode),
                        prd_id: clean_prd,
                    },
                );
                Some((
                    vec![EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::List(self.summary_list()),
                    }],
                    true,
                ))
            }
            _ => self.handle_extended(fid, cmd, board),
        }
    }
}
