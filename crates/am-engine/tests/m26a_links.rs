//! M26a A3: link/junction escape and non-image/spoofed import checks (tester m26a-test-3).
mod common;

use am_core::FloorLayout;
use am_engine::{EngineCommand, EngineEvent, PrdEvent};
use common::{cfg, project, Rig};

fn reply(rig: &mut Rig, request_id: u64) -> PrdEvent {
    let matches = |event: &EngineEvent| match event {
        EngineEvent::Prd(PrdEvent::Assets { request_id: id, .. })
        | EngineEvent::Prd(PrdEvent::Refused { request_id: id, .. }) => *id == request_id,
        _ => false,
    };
    rig.wait("reply", |r| {
        r.drain();
        r.events.iter().any(matches)
    });
    match rig.events.iter().find(|e| matches(e)).unwrap() {
        EngineEvent::Prd(e) => e.clone(),
        _ => unreachable!(),
    }
}

#[test]
fn spoofed_and_directory_sources_refused_and_junction_dir_not_followed() {
    let p = project();
    let layout = FloorLayout::new(&p);
    let mut c = cfg();
    c.start_sessions = false;
    let mut rig = Rig::open_with(&p, c);
    rig.h.send(EngineCommand::PrdCreate {
        title: "Links".into(),
        owner: "".into(),
        target_milestone: "".into(),
        from_template: false,
    });
    rig.wait("created", |r| r.view().prds.items.len() == 1);
    // text renamed to .png, a directory, an SVG, and a good png
    let fake = p.join("fake.png");
    std::fs::write(&fake, b"<html>not an image</html>").unwrap();
    let dir = p.join("dir.png");
    std::fs::create_dir(&dir).unwrap();
    let svg = p.join("x.svg");
    std::fs::write(&svg, b"<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    let good = p.join("good.png");
    image::RgbImage::from_pixel(2, 2, image::Rgb([9, 9, 9]))
        .save(&good)
        .unwrap();
    rig.h.send(EngineCommand::PrdAssetImport {
        request_id: 1,
        id: "PRD-1".into(),
        sources: vec![fake, dir, svg, good],
    });
    let PrdEvent::Assets {
        inventory, errors, ..
    } = reply(&mut rig, 1)
    else {
        panic!("refused")
    };
    assert_eq!(inventory.assets.len(), 1, "{errors:?}");
    assert_eq!(errors.len(), 3, "{errors:?}");
    // replace the managed asset dir with a junction to an outside folder holding a decoy
    let managed = layout.prd_asset_dir("PRD-1");
    let outside = p.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), b"secret").unwrap();
    let parked = p.join("parked");
    std::fs::rename(&managed, &parked).unwrap();
    let st = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&managed)
        .arg(&outside)
        .output()
        .unwrap();
    assert!(st.status.success(), "{:?}", st);
    rig.h.send(EngineCommand::PrdAssetList {
        request_id: 2,
        id: "PRD-1".into(),
    });
    match reply(&mut rig, 2) {
        PrdEvent::Refused { .. } => {}
        PrdEvent::Assets { inventory, .. } => {
            assert!(inventory.assets.is_empty(), "followed junction")
        }
        other => panic!("{other:?}"),
    }
    assert!(outside.join("secret.txt").is_file(), "outside file touched");
    rig.h.send(EngineCommand::PrdAssetImport {
        request_id: 3,
        id: "PRD-1".into(),
        sources: vec![good_path(&p)],
    });
    let _ = reply(&mut rig, 3);
    assert_eq!(
        std::fs::read_dir(&outside).unwrap().count(),
        1,
        "wrote through junction"
    );
    rig.h.shutdown();
    let _ = std::process::Command::new("cmd")
        .args(["/C", "rmdir"])
        .arg(&managed)
        .output();
    std::fs::remove_dir_all(p).unwrap();
}

fn good_path(p: &std::path::Path) -> std::path::PathBuf {
    p.join("good.png")
}
