//! In-memory M26a template, duplicate and asset commands.
use super::*;

impl DemoPrd {
    /// Dev aid (screenshots, `AM_DEMO_SEED`): two saved custom templates.
    pub(crate) fn demo_templates() -> BTreeMap<String, am_engine::PrdTemplateLoaded> {
        let mut out = BTreeMap::new();
        for (n, (name, text)) in [
            (
                "Feature brief",
                "## Opportunity\n\nWho needs this change, and why now?\n\n### Who is affected\n\n### Evidence\n\nTickets, interviews, numbers.\n\n## Scope\n\n### In scope\n\n- \n\n### Out of scope\n\n- \n\n## Launch criteria\n\nHow we know it worked.\n",
            ),
            ("Experiment", "## Hypothesis\n\n## Metric\n"),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("tpl-demo-{}", n + 100);
            let sha256 = demo_hash(text.as_bytes());
            let parsed = core::parse(text);
            let entry = am_engine::PrdTemplateEntry {
                id: id.clone(),
                name: name.into(),
                section_count: parsed.sections.iter().filter(|s| s.level > 0).count(),
                subsection_count: parsed.sections.iter().filter(|s| s.level >= 3).count(),
                revision: format!("{sha256}-{n}"),
                sha256,
            };
            out.insert(
                id,
                am_engine::PrdTemplateLoaded {
                    entry,
                    text: text.into(),
                },
            );
        }
        out
    }

    fn inventory(&self, id: &str) -> Option<am_engine::PrdAssetInventory> {
        let file = self.files.get(id)?;
        let assets = self.assets.get(id).cloned().unwrap_or_default();
        let revision = demo_hash(serde_json::to_string(&assets).ok()?.as_bytes());
        Some(am_engine::PrdAssetInventory {
            id: id.into(),
            revision: revision.clone(),
            prd_revision: format!("{}-{revision}", file.hash),
            assets,
        })
    }

    pub(super) fn handle_extended(
        &mut self,
        fid: FloorId,
        cmd: &EngineCommand,
        board: &mut BoardData,
    ) -> Option<(Vec<EngineEvent>, bool)> {
        match cmd {
            EngineCommand::PrdTemplateList { request_id } => Some((
                vec![EngineEvent::Prd {
                    floor: fid,
                    note: PrdNote::Extended(am_engine::PrdEvent::Templates {
                        request_id: *request_id,
                        entries: self.templates.values().map(|t| t.entry.clone()).collect(),
                    }),
                }],
                false,
            )),
            EngineCommand::PrdTemplateOpen { request_id, id } => {
                let event = match self.templates.get(id) {
                    Some(t) => am_engine::PrdEvent::TemplateLoaded {
                        request_id: *request_id,
                        template: t.clone(),
                    },
                    None => am_engine::PrdEvent::Refused {
                        request_id: *request_id,
                        id: id.clone(),
                        reason: "Template missing".into(),
                        conflict: true,
                    },
                };
                Some((
                    vec![EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Extended(event),
                    }],
                    false,
                ))
            }
            EngineCommand::PrdTemplatePreview { request_id, text } => Some((
                vec![EngineEvent::Prd {
                    floor: fid,
                    note: PrdNote::Extended(am_engine::PrdEvent::TemplatePreview {
                        request_id: *request_id,
                        preview: am_core::prd_template::preview(text),
                    }),
                }],
                false,
            )),
            EngineCommand::PrdTemplateSave {
                request_id,
                id,
                expected_revision,
                name,
                text,
            } => {
                let name = name.trim();
                let event = if name.is_empty()
                    || self.templates.values().any(|t| {
                        Some(&t.entry.id) != id.as_ref() && t.entry.name.eq_ignore_ascii_case(name)
                    })
                    || id.as_ref().is_some_and(|id| {
                        self.templates.get(id).map(|t| &t.entry.revision)
                            != expected_revision.as_ref()
                    }) {
                    am_engine::PrdEvent::Refused {
                        request_id: *request_id,
                        id: id.clone().unwrap_or_default(),
                        reason: "Invalid name or stale revision".into(),
                        conflict: true,
                    }
                } else {
                    self.seq += 1;
                    let id = id.clone().unwrap_or_else(|| {
                        while self
                            .templates
                            .contains_key(&format!("tpl-demo-{}", self.seq))
                        {
                            self.seq += 1;
                        }
                        format!("tpl-demo-{}", self.seq)
                    });
                    let text = am_core::prd_template::preview(text).text;
                    let sha256 = demo_hash(text.as_bytes());
                    let revision =
                        format!("{}-{}-{}", sha256, demo_hash(name.as_bytes()), self.seq);
                    let entry = am_engine::PrdTemplateEntry {
                        id: id.clone(),
                        name: name.into(),
                        section_count: core::parse(&text)
                            .sections
                            .iter()
                            .filter(|s| s.level > 0)
                            .count(),
                        subsection_count: core::parse(&text)
                            .sections
                            .iter()
                            .filter(|s| s.level >= 3)
                            .count(),
                        sha256,
                        revision: revision.clone(),
                    };
                    self.templates
                        .insert(id.clone(), am_engine::PrdTemplateLoaded { entry, text });
                    am_engine::PrdEvent::TemplateChanged {
                        request_id: *request_id,
                        id,
                        revision: Some(revision),
                    }
                };
                Some((
                    vec![EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Extended(event),
                    }],
                    false,
                ))
            }
            EngineCommand::PrdTemplateRename {
                request_id,
                id,
                expected_revision,
                name,
            } => {
                let text = self
                    .templates
                    .get(id)
                    .map(|t| t.text.clone())
                    .unwrap_or_default();
                self.handle(
                    fid,
                    &EngineCommand::PrdTemplateSave {
                        request_id: *request_id,
                        id: Some(id.clone()),
                        expected_revision: Some(expected_revision.clone()),
                        name: name.clone(),
                        text,
                    },
                    board,
                )
            }
            EngineCommand::PrdTemplateDelete {
                request_id,
                id,
                expected_revision,
            } => {
                let event = if self
                    .templates
                    .get(id)
                    .is_some_and(|t| &t.entry.revision == expected_revision)
                {
                    self.templates.remove(id);
                    am_engine::PrdEvent::TemplateChanged {
                        request_id: *request_id,
                        id: id.clone(),
                        revision: None,
                    }
                } else {
                    am_engine::PrdEvent::Refused {
                        request_id: *request_id,
                        id: id.clone(),
                        reason: "Template changed".into(),
                        conflict: true,
                    }
                };
                Some((
                    vec![EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Extended(event),
                    }],
                    false,
                ))
            }
            EngineCommand::PrdCreateCustom {
                request_id,
                template_id,
                expected_revision,
                title,
                owner,
                target_milestone,
            } => {
                let Some(template) = self
                    .templates
                    .get(template_id)
                    .filter(|t| &t.entry.revision == expected_revision)
                    .cloned()
                else {
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Extended(am_engine::PrdEvent::Refused {
                                request_id: *request_id,
                                id: template_id.clone(),
                                reason: "Template changed".into(),
                                conflict: true,
                            }),
                        }],
                        false,
                    ));
                };
                let id = format!("PRD-{}", self.next_id);
                self.next_id += 1;
                self.seq += 1;
                let now = format!("2026-12-20T09:{:02}:00Z", self.seq % 60);
                let meta = PrdMeta {
                    id: id.clone(),
                    title: title.clone(),
                    file: format!("{id}.md"),
                    status: PrdStatus::Draft,
                    owner: owner.clone(),
                    target_milestone: target_milestone.clone(),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                };
                let mut doc = core::parse(&template.text);
                core::sync_metadata_header(&mut doc, &meta.to_core(), true);
                let text = core::render(&doc);
                let hash = demo_hash(text.as_bytes());
                let path = self.prd_path(&id);
                self.files.insert(
                    id,
                    FakePrdFile {
                        meta: meta.clone(),
                        path: path.clone(),
                        text: text.clone(),
                        hash: hash.clone(),
                        modified_iso: Some(now.clone()),
                    },
                );
                Some((
                    vec![
                        EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::List(self.summary_list()),
                        },
                        EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Extended(am_engine::PrdEvent::Created {
                                request_id: *request_id,
                                loaded: Box::new(am_engine::PrdLoaded {
                                    meta: meta.to_core(),
                                    path,
                                    hash,
                                    modified_iso: Some(now),
                                    raw_text: text,
                                    doc,
                                }),
                            }),
                        },
                    ],
                    true,
                ))
            }
            EngineCommand::PrdAssetImport {
                request_id,
                id,
                sources,
            } => {
                if !self.files.contains_key(id) {
                    return self.handle(
                        fid,
                        &EngineCommand::PrdAssetList {
                            request_id: *request_id,
                            id: id.clone(),
                        },
                        board,
                    );
                }
                let assets = self.assets.entry(id.clone()).or_default();
                for path in sources {
                    let Some(ext) = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(str::to_ascii_lowercase)
                        .filter(|e| ["png", "jpg", "jpeg", "webp", "gif"].contains(&e.as_str()))
                    else {
                        continue;
                    };
                    self.seq += 1;
                    assets.push(am_engine::PrdAsset {
                        key: format!("demo-{}.{ext}", self.seq),
                        alt: path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Image")
                            .into(),
                        bytes: 4,
                        sha256: self.seq.to_string(),
                    });
                }
                self.handle(
                    fid,
                    &EngineCommand::PrdAssetList {
                        request_id: *request_id,
                        id: id.clone(),
                    },
                    board,
                )
            }
            EngineCommand::PrdAssetRead {
                request_id,
                id,
                key,
                ..
            } => {
                let event = if let Some(inventory) = self
                    .inventory(id)
                    .filter(|i| i.assets.iter().any(|a| &a.key == key))
                {
                    am_engine::PrdEvent::AssetPixels {
                        request_id: *request_id,
                        id: id.clone(),
                        key: key.clone(),
                        revision: inventory.revision,
                        width: 1,
                        height: 1,
                        rgba: vec![64, 128, 192, 255],
                    }
                } else {
                    am_engine::PrdEvent::Refused {
                        request_id: *request_id,
                        id: id.clone(),
                        reason: "Image missing".into(),
                        conflict: false,
                    }
                };
                Some((
                    vec![EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Extended(event),
                    }],
                    false,
                ))
            }
            EngineCommand::PrdAssetRenameAlt {
                request_id,
                id,
                key,
                revision,
                alt,
            } => {
                if self.inventory(id).is_some_and(|i| &i.revision == revision) {
                    if let Some(asset) = self
                        .assets
                        .get_mut(id)
                        .and_then(|a| a.iter_mut().find(|a| &a.key == key))
                    {
                        asset.alt = alt.clone();
                    }
                    self.handle(
                        fid,
                        &EngineCommand::PrdAssetList {
                            request_id: *request_id,
                            id: id.clone(),
                        },
                        board,
                    )
                } else {
                    Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Extended(am_engine::PrdEvent::Refused {
                                request_id: *request_id,
                                id: id.clone(),
                                reason: "Image inventory changed".into(),
                                conflict: true,
                            }),
                        }],
                        false,
                    ))
                }
            }
            EngineCommand::PrdAssetDelete {
                request_id,
                id,
                key,
                revision,
            } => {
                if self.inventory(id).is_some_and(|i| &i.revision == revision) {
                    if let Some(assets) = self.assets.get_mut(id) {
                        assets.retain(|a| &a.key != key);
                    }
                    self.handle(
                        fid,
                        &EngineCommand::PrdAssetList {
                            request_id: *request_id,
                            id: id.clone(),
                        },
                        board,
                    )
                } else {
                    Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Extended(am_engine::PrdEvent::Refused {
                                request_id: *request_id,
                                id: id.clone(),
                                reason: "Image inventory changed".into(),
                                conflict: true,
                            }),
                        }],
                        false,
                    ))
                }
            }
            EngineCommand::PrdAssetList { request_id, id } => {
                let event = if let Some(inventory) = self.inventory(id) {
                    am_engine::PrdEvent::Assets {
                        request_id: *request_id,
                        inventory,
                        errors: vec![],
                    }
                } else {
                    am_engine::PrdEvent::Refused {
                        request_id: *request_id,
                        id: id.clone(),
                        reason: "Missing PRD".into(),
                        conflict: false,
                    }
                };
                Some((
                    vec![EngineEvent::Prd {
                        floor: fid,
                        note: PrdNote::Extended(event),
                    }],
                    false,
                ))
            }
            EngineCommand::PrdDuplicate {
                request_id,
                id,
                expect_hash,
                expected_revision,
            } => {
                let Some(source) = self
                    .files
                    .get(id)
                    .filter(|f| {
                        &f.hash == expect_hash
                            && self
                                .inventory(id)
                                .is_some_and(|i| &i.prd_revision == expected_revision)
                    })
                    .cloned()
                else {
                    return Some((
                        vec![EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Extended(am_engine::PrdEvent::Refused {
                                request_id: *request_id,
                                id: id.clone(),
                                reason: "Source changed".into(),
                                conflict: true,
                            }),
                        }],
                        false,
                    ));
                };
                let new_id = format!("PRD-{}", self.next_id);
                self.next_id += 1;
                self.seq += 1;
                let now = format!("2026-12-20T09:{:02}:00Z", self.seq % 60);
                let mut meta = source.meta;
                meta.id = new_id.clone();
                meta.file = format!("{new_id}.md");
                meta.title = format!("Copy of {}", meta.title);
                meta.status = PrdStatus::Draft;
                meta.created_at = now.clone();
                meta.updated_at = now.clone();
                let mut doc = core::parse(
                    &source
                        .text
                        .replace(&format!("assets/{id}/"), &format!("assets/{new_id}/")),
                );
                if let Some(assets) = self.assets.get(id).cloned() {
                    self.assets.insert(new_id.clone(), assets);
                }
                core::sync_metadata_header(&mut doc, &meta.to_core(), true);
                let text = core::render(&doc);
                let hash = demo_hash(text.as_bytes());
                self.files.insert(
                    new_id.clone(),
                    FakePrdFile {
                        meta,
                        path: self.prd_path(&new_id),
                        text,
                        hash: hash.clone(),
                        modified_iso: Some(now),
                    },
                );
                Some((
                    vec![
                        EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::List(self.summary_list()),
                        },
                        EngineEvent::Prd {
                            floor: fid,
                            note: PrdNote::Extended(am_engine::PrdEvent::Duplicated {
                                request_id: *request_id,
                                source: id.clone(),
                                new_id,
                                revision: hash,
                            }),
                        },
                    ],
                    true,
                ))
            }
            _ => None,
        }
    }
}
