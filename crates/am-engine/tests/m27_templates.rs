//! M27.4 (A4.1, A4.2): `###` subsections of a template are counted and carried into a new PRD.
mod common;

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
fn a4_2_subsections_are_counted_and_carried_into_a_new_prd() {
    // This integration-test executable holds only this test: isolate the global store.
    let data = tmp("m27-appdata");
    std::env::set_var("APPDATA", &data);
    let p = project();
    let mut config = cfg();
    config.start_sessions = false;
    let mut rig = Rig::open_with(&p, config);
    let text =
        "## Goals\n\nWhy.\n\n### Metrics\n\nNumbers.\n\n### Users\n\nWho.\n\n## Scope\n\nWhat.\n";
    rig.h.send(EngineCommand::PrdTemplateSave {
        request_id: 1,
        id: None,
        expected_revision: None,
        name: "With subsections".into(),
        text: text.into(),
    });
    let PrdEvent::TemplateChanged {
        id,
        revision: Some(rev),
        ..
    } = event(&mut rig, |e| {
        matches!(e, PrdEvent::TemplateChanged { request_id: 1, .. })
    })
    else {
        unreachable!()
    };
    // the catalog reports 4 headings, 2 of them subsections
    event(&mut rig, |e| {
        matches!(e, PrdEvent::Templates { entries, .. }
            if entries.iter().any(|t| t.id == id && t.section_count == 4 && t.subsection_count == 2))
    });
    rig.h.send(EngineCommand::PrdCreateCustom {
        request_id: 2,
        template_id: id,
        expected_revision: rev,
        title: "From template".into(),
        owner: "Owner".into(),
        target_milestone: "M27".into(),
    });
    let PrdEvent::Created { loaded, .. } = event(&mut rig, |e| {
        matches!(e, PrdEvent::Created { request_id: 2, .. })
    }) else {
        unreachable!()
    };
    let heads: Vec<(u8, String)> = loaded
        .doc
        .sections
        .iter()
        .filter(|s| s.level > 1)
        .map(|s| (s.level, s.title.clone()))
        .collect();
    assert_eq!(
        heads,
        vec![
            (2, "Goals".to_owned()),
            (3, "Metrics".to_owned()),
            (3, "Users".to_owned()),
            (2, "Scope".to_owned())
        ]
    );
    assert!(loaded.raw_text.contains("### Metrics"));
    rig.h.shutdown();
    for dir in [p, data] {
        let _ = std::fs::remove_dir_all(dir);
    }
}
