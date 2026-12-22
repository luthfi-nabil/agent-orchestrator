//! M26a A2/A3 engine fault and recovery acceptance checks.
mod common;

use am_core::prd::{PrdIndex, PrdStatus};
use am_core::FloorLayout;
use am_engine::{EngineCommand, EngineEvent, PrdEvent};
use common::{cfg, project, Rig};

fn reply(rig: &mut Rig, request_id: u64) -> PrdEvent {
    let matches = |event: &EngineEvent| match event {
        EngineEvent::Prd(PrdEvent::Assets { request_id: id, .. })
        | EngineEvent::Prd(PrdEvent::Duplicated { request_id: id, .. })
        | EngineEvent::Prd(PrdEvent::Refused { request_id: id, .. }) => *id == request_id,
        _ => false,
    };
    rig.wait("request reply", |r| {
        r.drain();
        r.events.iter().any(matches)
    });
    match rig.events.iter().find(|e| matches(e)).unwrap() {
        EngineEvent::Prd(event) => event.clone(),
        _ => unreachable!(),
    }
}

#[test]
fn archived_duplicate_and_interrupted_publication_recovery() {
    let p = project();
    let layout = FloorLayout::new(&p);
    let mut c = cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c.clone());
    rig.h.send(EngineCommand::PrdCreate {
        title: "Archive".into(),
        owner: "Owner".into(),
        target_milestone: "M26".into(),
        from_template: false,
    });
    rig.wait("created", |r| r.view().prds.items.len() == 1);
    rig.h.send(EngineCommand::PrdUpdateMeta {
        id: "PRD-1".into(),
        title: None,
        status: Some(PrdStatus::Archived),
        owner: None,
        target_milestone: None,
    });
    rig.wait("archived", |r| {
        r.view().prds.items[0].status == PrdStatus::Archived
    });
    rig.h.send(EngineCommand::PrdAssetList {
        request_id: 1,
        id: "PRD-1".into(),
    });
    let PrdEvent::Assets { inventory, .. } = reply(&mut rig, 1) else {
        panic!("assets refused")
    };
    let source = std::fs::read(layout.prd_file("PRD-1")).unwrap();
    let tasks = std::fs::read(layout.tasks()).ok();
    let old_index = PrdIndex::load(&layout).unwrap();
    rig.h.send(EngineCommand::PrdDuplicate {
        request_id: 2,
        id: "PRD-1".into(),
        expect_hash: am_core::prd_template::sha(&source),
        expected_revision: inventory.prd_revision,
    });
    let PrdEvent::Duplicated { new_id, .. } = reply(&mut rig, 2) else {
        panic!("duplicate refused")
    };
    let index = PrdIndex::load(&layout).unwrap();
    let copy = index.find(&new_id).unwrap();
    assert_eq!(copy.status, PrdStatus::Draft);
    assert_eq!(copy.owner, "Owner");
    assert_eq!(copy.target_milestone, "M26");
    assert_eq!(copy.title, "Copy of Archive");
    assert_eq!(copy.created_at, copy.updated_at);
    assert_eq!(old_index.composer_prefs, index.composer_prefs);
    assert_eq!(tasks, std::fs::read(layout.tasks()).ok());
    assert_eq!(source, std::fs::read(layout.prd_file("PRD-1")).unwrap());
    rig.h.shutdown();
    // Mimic crash after publishing files, before the index publication.
    let orphan = "PRD-999";
    std::fs::write(
        layout.prd_duplicate_marker(),
        serde_json::json!({"id":orphan,"keys":[]}).to_string(),
    )
    .unwrap();
    std::fs::write(layout.prd_file(orphan), "unpublished").unwrap();
    let mut restarted = Rig::open_with(&p, c);
    restarted.wait("recovery", |_| !layout.prd_duplicate_marker().exists());
    assert!(!layout.prd_file(orphan).exists());
    assert!(layout.prd_file(&new_id).is_file());
    assert_eq!(PrdIndex::load(&layout).unwrap().prds.len(), 2);
    restarted.h.shutdown();
    std::fs::remove_dir_all(p).unwrap();
}

#[test]
fn nested_duplicate_destinations_resolve_after_source_deletion() {
    let p = project();
    let layout = FloorLayout::new(&p);
    let mut c = cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    rig.h.send(EngineCommand::PrdCreate {
        title: "Nested images".into(),
        owner: "".into(),
        target_milestone: "M26".into(),
        from_template: false,
    });
    rig.wait("created", |r| r.view().prds.items.len() == 1);
    let mut sources = Vec::new();
    for (name, width) in [("thumb.png", 2), ("full.png", 4)] {
        let path = p.join(name);
        image::RgbImage::from_pixel(width, 2, image::Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();
        sources.push(path);
    }
    rig.h.send(EngineCommand::PrdAssetImport {
        request_id: 1,
        id: "PRD-1".into(),
        sources,
    });
    let PrdEvent::Assets {
        inventory, errors, ..
    } = reply(&mut rig, 1)
    else {
        panic!("import refused")
    };
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(inventory.assets.len(), 2);
    let thumb = &inventory.assets[0].key;
    let full = &inventory.assets[1].key;
    let nested = |id: &str| {
        format!("[![alt](assets/{id}/{thumb} \"assets/PRD-1/inner\")](assets/{id}/{full} 'assets/PRD-1/outer')")
    };
    let path = layout.prd_file("PRD-1");
    let source = format!(
        "{}\n\n{}\n",
        std::fs::read_to_string(&path).unwrap(),
        nested("PRD-1")
    );
    std::fs::write(&path, &source).unwrap();
    rig.h.send(EngineCommand::PrdAssetList {
        request_id: 2,
        id: "PRD-1".into(),
    });
    let PrdEvent::Assets { inventory, .. } = reply(&mut rig, 2) else {
        panic!("asset list refused")
    };
    rig.h.send(EngineCommand::PrdDuplicate {
        request_id: 3,
        id: "PRD-1".into(),
        expect_hash: am_core::prd_template::sha(source.as_bytes()),
        expected_revision: inventory.prd_revision,
    });
    let PrdEvent::Duplicated { new_id, .. } = reply(&mut rig, 3) else {
        panic!("duplicate refused")
    };
    rig.h.send(EngineCommand::PrdDelete { id: "PRD-1".into() });
    rig.wait("source deleted", |r| {
        r.view().prds.items.len() == 1 && !path.exists()
    });
    assert!(!layout.prd_asset_dir("PRD-1").exists());
    let copy_text = std::fs::read_to_string(layout.prd_file(&new_id)).unwrap();
    assert!(copy_text.contains(&nested(&new_id)), "{copy_text}");
    for asset in &inventory.assets {
        let bytes = std::fs::read(
            layout
                .prds_dir()
                .join(format!("assets/{new_id}/{}", asset.key)),
        )
        .unwrap();
        assert_eq!(am_core::prd_template::sha(&bytes), asset.sha256);
    }
    rig.h.shutdown();
    std::fs::remove_dir_all(p).unwrap();
}

#[test]
fn imports_formats_and_refuses_oversize_and_hardlinked_managed_image() {
    let p = project();
    let layout = FloorLayout::new(&p);
    let mut c = cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    rig.h.send(EngineCommand::PrdCreate {
        title: "Formats".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    rig.wait("created", |r| r.view().prds.items.len() == 1);
    let mut sources = Vec::new();
    for ext in ["png", "jpg", "webp", "gif"] {
        let path = p.join(format!("pixel.{ext}"));
        image::RgbImage::from_pixel(3, 2, image::Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();
        sources.push(path);
    }
    let oversize = p.join("oversize.png");
    std::fs::copy(&sources[0], &oversize).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&oversize)
        .unwrap()
        .set_len(25_000_001)
        .unwrap();
    sources.push(oversize);
    rig.h.send(EngineCommand::PrdAssetImport {
        request_id: 1,
        id: "PRD-1".into(),
        sources,
    });
    let PrdEvent::Assets {
        inventory, errors, ..
    } = reply(&mut rig, 1)
    else {
        panic!("import refused")
    };
    assert_eq!(inventory.assets.len(), 4, "{errors:?}");
    assert_eq!(errors.len(), 1);
    let asset = &inventory.assets[0];
    let outside = p.join("outside-copy");
    let managed = layout.prd_asset_dir("PRD-1").join(&asset.key);
    std::fs::hard_link(&managed, &outside).unwrap();
    rig.h.send(EngineCommand::PrdAssetList {
        request_id: 2,
        id: "PRD-1".into(),
    });
    assert!(matches!(reply(&mut rig, 2), PrdEvent::Refused { .. }));
    assert!(outside.is_file());
    rig.h.shutdown();
    std::fs::remove_dir_all(p).unwrap();
}

#[test]
fn isolated_worker_receives_original_floor_asset_paths_in_queue_and_chat() {
    use am_core::queue::Delivery;
    let p = project();
    let repo = common::tmp("m26a-isolated-repo");
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("git")
            .current_dir(&repo)
            .args(args)
            .status()
            .unwrap()
            .success());
    };
    git(&["init"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--allow-empty",
        "-m",
        "test fixture",
    ]);
    let layout = FloorLayout::new(&p);
    let mut config = cfg();
    config.providers = vec![std::sync::Arc::new(AckShell)];
    let mut rig = Rig::open_with(&p, config);
    rig.h.send(EngineCommand::PrdCreate {
        title: "Images".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    rig.wait("created", |r| r.view().prds.items.len() == 1);
    let path = p.join("pixel.png");
    image::RgbImage::from_pixel(2, 2, image::Rgb([1, 2, 3]))
        .save(&path)
        .unwrap();
    rig.h.send(EngineCommand::PrdAssetImport {
        request_id: 1,
        id: "PRD-1".into(),
        sources: vec![path],
    });
    assert!(matches!(reply(&mut rig, 1), PrdEvent::Assets { .. }));
    rig.h.send(EngineCommand::PrdCreate {
        title: "No images".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    rig.wait("second PRD", |r| r.view().prds.items.len() == 2);
    let requests = p.join(".agentmonitor/spawn-requests");
    std::fs::create_dir_all(&requests).unwrap();
    std::fs::write(requests.join("isolated.json"), serde_json::json!({"objective":"fixture","cwd":repo,"name":"isolated","provider":"fake","isolate":true}).to_string()).unwrap();
    rig.settle("isolated");
    let worker = rig
        .view()
        .agents
        .into_iter()
        .find(|a| a.record.id == "isolated")
        .unwrap();
    assert_eq!(worker.record.branch.as_deref(), Some("temp/isolated"));
    assert_ne!(worker.record.cwd, p);
    let asset_path = rig.h.layout().prd_asset_dir("PRD-1");
    let asset_path = asset_path.to_string_lossy().into_owned();
    let capture = layout.agent("isolated").dir().join("fixture-input.txt");
    rig.h.send(EngineCommand::QueueAdd {
        agent: "isolated".into(),
        text: "echo M26A_QUEUE_IMAGE".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("queue image wrapper", |_| {
        std::fs::read_to_string(&capture).is_ok_and(|t| {
            t.contains("M26A_QUEUE_IMAGE")
                && t.contains("PRD reference images")
                && t.contains(&asset_path)
        })
    });
    rig.h.send(EngineCommand::ChatPost {
        to: vec!["isolated".into()],
        text: "M26A_CHAT_IMAGE".into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: Some("PRD-1".into()),
    });
    rig.wait("chat image wrapper", |_| {
        [
            layout.agent("isolated").inbox(),
            layout.agent("isolated").inbox_done(),
        ]
        .iter()
        .any(|dir| {
            std::fs::read_dir(dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    std::fs::read_to_string(entry.path()).is_ok_and(|s| {
                        let Ok(value) = serde_json::from_str::<serde_json::Value>(&s) else {
                            return false;
                        };
                        value["body"].as_str().is_some_and(|body| {
                            body.contains("M26A_CHAT_IMAGE")
                                && body.contains("PRD reference images")
                                && body.contains(&asset_path)
                        })
                    })
                })
        })
    });
    rig.wait("chat image PTY delivery", |_| {
        std::fs::read_to_string(&capture)
            .is_ok_and(|t| t.contains("M26A_CHAT_IMAGE") && t.contains(&asset_path))
    });
    rig.h.send(EngineCommand::QueueAdd {
        agent: "isolated".into(),
        text: "echo M26A_QUEUE_NO_IMAGE".into(),
        attachments: vec![],
        delivery: Delivery::Idle,
        top: false,
        prd_id: Some("PRD-2".into()),
    });
    rig.wait("no-image queue delivery", |_| {
        std::fs::read_to_string(&capture).is_ok_and(|t| {
            t.rsplit_once("[PRD-2 Development Mode]")
                .is_some_and(|(_, last)| {
                    last.contains("M26A_QUEUE_NO_IMAGE") && !last.contains("PRD reference images")
                })
        })
    });
    rig.h.send(EngineCommand::ChatPost {
        to: vec!["isolated".into()],
        text: "M26A_CHAT_NO_IMAGE".into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: Some("PRD-2".into()),
    });
    rig.wait("no-image chat wrapper", |_| {
        [
            layout.agent("isolated").inbox(),
            layout.agent("isolated").inbox_done(),
        ]
        .iter()
        .any(|dir| {
            std::fs::read_dir(dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    std::fs::read_to_string(entry.path()).is_ok_and(|s| {
                        let Ok(value) = serde_json::from_str::<serde_json::Value>(&s) else {
                            return false;
                        };
                        value["body"].as_str().is_some_and(|body| {
                            body.contains("M26A_CHAT_NO_IMAGE")
                                && body.contains("[PRD-2 Development Mode]")
                                && !body.contains("PRD reference images")
                        })
                    })
                })
        })
    });
    rig.wait("chat no-image PTY delivery", |_| {
        std::fs::read_to_string(&capture).is_ok_and(|t| {
            t.rsplit_once("[PRD-2 Development Mode]")
                .is_some_and(|(_, last)| {
                    last.contains("M26A_CHAT_NO_IMAGE") && !last.contains("PRD reference images")
                })
        })
    });
    rig.send_file("isolated", "done.json", serde_json::json!({"to":"lead","act":"done","subject":"fixture","body":"fixture completed"}));
    rig.wait("worker torn down", |r| {
        r.view().agents.iter().all(|a| a.record.id != "isolated")
    });
    rig.h.shutdown();
    std::fs::remove_dir_all(p).unwrap();
    std::fs::remove_dir_all(repo).unwrap();
}

/// The shell fixture acknowledges its launch brief via the supported receipt mechanism.
struct AckShell;
impl am_engine::Provider for AckShell {
    fn name(&self) -> &str {
        "fake"
    }
    fn launch(
        &self,
        ctx: &am_engine::provider::LaunchCtx,
    ) -> Result<am_engine::provider::LaunchSpec, am_engine::provider::ProviderError> {
        let mut spec = am_engine::GenericProvider {
            name: "fake".into(),
        }
        .launch(ctx)?;
        spec.program = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        spec.args = vec![
            "--ignored".into(),
            "--exact".into(),
            "fixture_input_capture".into(),
            "--nocapture".into(),
        ];
        spec.env.push((
            "AMN148_CAPTURE".into(),
            ctx.layout
                .agent(&ctx.agent.id)
                .dir()
                .join("fixture-input.txt")
                .to_string_lossy()
                .into_owned(),
        ));
        Ok(spec)
    }
    fn uses_telemetry(&self) -> bool {
        false
    }
    fn parse_telemetry(&self, _: &str) -> Option<am_engine::provider::Telemetry> {
        None
    }
    fn clear_text(&self) -> Option<&'static str> {
        None
    }
    fn capabilities(&self) -> am_engine::provider::Capabilities {
        am_engine::provider::Capabilities {
            brief_at_launch: am_engine::provider::BriefAtLaunch::Flag("-i"),
            ..am_engine::provider::Capabilities::GENERIC
        }
    }
    fn launch_with_brief(
        &self,
        ctx: &am_engine::provider::LaunchCtx,
        brief: Option<&str>,
    ) -> Result<am_engine::provider::LaunchSpec, am_engine::provider::ProviderError> {
        if let Some(code) = brief.and_then(|b| b.split_whitespace().find(|w| w.starts_with("BR-")))
        {
            std::fs::write(ctx.layout.agent(&ctx.agent.id).ack(), code).unwrap();
        }
        self.launch(ctx)
    }
}

/// Executed only by the disposable PTY provider, never by the normal test runner.
#[test]
#[ignore]
fn fixture_input_capture() {
    use std::io::{BufRead, Write};
    let Some(path) = std::env::var_os("AMN148_CAPTURE") else {
        return;
    };
    let mut output = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        writeln!(output, "{line}").unwrap();
        output.flush().unwrap();
        println!("fixture received input");
    }
}

#[test]
fn decimal_image_caps_and_dimension_bomb() {
    let p = project();
    let mut c = cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    rig.h.send(EngineCommand::PrdCreate {
        title: "Caps".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    rig.wait("created", |r| r.view().prds.items.len() == 1);
    let exact = p.join("exact.png");
    image::RgbImage::from_pixel(1, 1, image::Rgb([1, 2, 3]))
        .save(&exact)
        .unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&exact)
        .unwrap()
        .set_len(25_000_000)
        .unwrap();
    let bomb = p.join("dimension.png");
    image::RgbImage::from_pixel(8193, 1, image::Rgb([1, 2, 3]))
        .save(&bomb)
        .unwrap();
    rig.h.send(EngineCommand::PrdAssetImport {
        request_id: 1,
        id: "PRD-1".into(),
        sources: vec![exact.clone(), bomb],
    });
    let PrdEvent::Assets {
        inventory, errors, ..
    } = reply(&mut rig, 1)
    else {
        panic!("import refused")
    };
    assert_eq!(inventory.assets.len(), 1, "{errors:?}");
    assert_eq!(inventory.assets[0].bytes, 25_000_000);
    assert_eq!(errors.len(), 1);
    // Repeated imports have distinct generated keys; four exact-size files reach the total cap.
    for id in 2..=4 {
        rig.h.send(EngineCommand::PrdAssetImport {
            request_id: id,
            id: "PRD-1".into(),
            sources: vec![exact.clone()],
        });
        let PrdEvent::Assets {
            inventory, errors, ..
        } = reply(&mut rig, id)
        else {
            panic!("import refused")
        };
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            inventory.assets.iter().map(|a| a.bytes).sum::<u64>(),
            25_000_000 * id
        );
    }
    let small = p.join("small.png");
    image::RgbImage::from_pixel(1, 1, image::Rgb([1, 2, 3]))
        .save(&small)
        .unwrap();
    rig.h.send(EngineCommand::PrdAssetImport {
        request_id: 5,
        id: "PRD-1".into(),
        sources: vec![small],
    });
    let PrdEvent::Assets {
        inventory, errors, ..
    } = reply(&mut rig, 5)
    else {
        panic!("import refused")
    };
    assert_eq!(inventory.assets.len(), 4);
    assert_eq!(errors.len(), 1);
    rig.h.shutdown();
    std::fs::remove_dir_all(p).unwrap();
}
