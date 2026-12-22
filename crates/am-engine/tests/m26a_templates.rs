//! M26a A1 global template catalog, floor refresh, restart and instantiation.
mod common;

use am_core::FloorLayout;
use am_engine::{EngineCommand, EngineEvent, PrdEvent};
use common::{cfg, project, tmp, Rig};

fn event(rig: &mut Rig, pick: impl Fn(&PrdEvent) -> bool) -> PrdEvent {
    rig.wait("template event", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::Prd(p) if pick(p)))
    });
    rig.events
        .iter()
        .find_map(|e| match e {
            EngineEvent::Prd(p) if pick(p) => Some(p.clone()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn templates_refresh_across_floors_and_delete_does_not_delete_instance() {
    // This integration-test executable contains only this test; isolate the global store.
    let data = tmp("m26a-appdata");
    std::env::set_var("APPDATA", &data);
    let p1 = project();
    let p2 = project();
    let mut config = cfg();
    config.start_sessions = false;
    config.prd_scan_every = std::time::Duration::from_millis(100);
    let mut a = Rig::open_with(&p1, config.clone());
    let mut b = Rig::open_with(&p2, config.clone());
    a.h.send(EngineCommand::PrdTemplateSave {
        request_id: 1, id: None, expected_revision: None,
        name: "Cross floor".into(),
        text: "# PRD-88: Old\n- **Owner:** OldOwner\n\n## Body\nKeep prose ![image](assets/PRD-88/a.png)\n".into(),
    });
    let PrdEvent::TemplateChanged {
        id,
        revision: Some(rev),
        ..
    } = event(&mut a, |e| {
        matches!(e, PrdEvent::TemplateChanged { request_id: 1, .. })
    })
    else {
        unreachable!()
    };
    event(
        &mut b,
        |e| matches!(e, PrdEvent::Templates { entries, .. } if entries.iter().any(|t| t.id == id && t.section_count == 1)),
    );
    b.h.send(EngineCommand::PrdTemplateRename {
        request_id: 2,
        id: id.clone(),
        expected_revision: rev.clone(),
        name: "Renamed".into(),
    });
    let PrdEvent::TemplateChanged {
        revision: Some(updated),
        ..
    } = event(&mut b, |e| {
        matches!(e, PrdEvent::TemplateChanged { request_id: 2, .. })
    })
    else {
        unreachable!()
    };
    a.h.send(EngineCommand::PrdTemplateSave {
        request_id: 3,
        id: Some(id.clone()),
        expected_revision: Some(rev),
        name: "Stale".into(),
        text: "## Lost".into(),
    });
    event(&mut a, |e| {
        matches!(
            e,
            PrdEvent::Refused {
                request_id: 3,
                conflict: true,
                ..
            }
        )
    });
    a.h.shutdown();
    b.h.shutdown();
    let mut restarted = Rig::open_with(&p2, config);
    event(
        &mut restarted,
        |e| matches!(e, PrdEvent::Templates { entries, .. } if entries.iter().any(|t| t.name == "Renamed" && t.revision == updated)),
    );
    restarted.h.send(EngineCommand::PrdCreateCustom {
        request_id: 4,
        template_id: id.clone(),
        expected_revision: updated.clone(),
        title: "New title".into(),
        owner: "NewOwner".into(),
        target_milestone: "M26".into(),
    });
    let PrdEvent::Created { loaded, .. } = event(&mut restarted, |e| {
        matches!(e, PrdEvent::Created { request_id: 4, .. })
    }) else {
        unreachable!()
    };
    assert_eq!(loaded.meta.owner, "NewOwner");
    assert_eq!(loaded.meta.title, "New title");
    assert!(loaded.raw_text.contains("Keep prose"));
    assert!(!loaded.raw_text.contains("OldOwner"));
    assert!(!loaded.raw_text.contains("assets/PRD-88"));
    let file = FloorLayout::new(&p2).prd_file(&loaded.meta.id);
    let before = std::fs::read(&file).unwrap();
    restarted.h.send(EngineCommand::PrdTemplateDelete {
        request_id: 5,
        id,
        expected_revision: updated,
    });
    event(&mut restarted, |e| {
        matches!(
            e,
            PrdEvent::TemplateChanged {
                request_id: 5,
                revision: None,
                ..
            }
        )
    });
    assert_eq!(std::fs::read(file).unwrap(), before);
    restarted.h.shutdown();
    for dir in [p1, p2, data] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}
