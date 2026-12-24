//! M27-BE3: AI-assisted PRD generation with `TemplateRef::Custom` (A3.2 with a saved template).
//! One test per executable: it points `APPDATA` at a scratch folder to isolate the template store.
mod common;
use common::{cfg, project, tmp, Rig};

use am_engine::{
    AiJobInput, AiJobKind, AiJobPhase, AiJobRequest, EngineCommand, EngineEvent, PrdEvent,
    TemplateRef,
};
use std::time::{Duration, Instant};

const TEMPLATE: &str = "## Goals\n\nWhy.\n\n### Metrics\n\nNumbers.\n\n## Scope\n\nWhat.\n";

fn next_job(
    rig: &mut Rig,
    from: &mut usize,
    pick: impl Fn(&am_engine::AiJobEvent) -> bool,
) -> am_engine::AiJobEvent {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) {
        rig.drain();
        while *from < rig.events.len() {
            let e = &rig.events[*from];
            *from += 1;
            if let EngineEvent::AiJob(a) = e {
                if pick(a) {
                    return (**a).clone();
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for an AI job event");
}

#[test]
fn a_custom_template_is_the_structure_the_writer_gets_and_an_unknown_one_fails() {
    let data = tmp("m27-custom-appdata");
    std::env::set_var("APPDATA", &data);
    let p = project();
    let mut config = cfg();
    config.start_sessions = false;
    let mut rig = Rig::open_with(&p, config);
    rig.h.send(EngineCommand::PrdTemplateSave {
        request_id: 1,
        id: None,
        expected_revision: None,
        name: "Mine".into(),
        text: TEMPLATE.into(),
    });
    rig.wait("template saved", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(
                e,
                EngineEvent::Prd(PrdEvent::TemplateChanged {
                    request_id: 1,
                    revision: Some(_),
                    ..
                })
            )
        })
    });
    let id = rig
        .events
        .iter()
        .find_map(|e| match e {
            EngineEvent::Prd(PrdEvent::TemplateChanged { id, .. }) => Some(id.clone()),
            _ => None,
        })
        .unwrap();
    let request = |job: &str, template: TemplateRef| AiJobRequest {
        job: job.into(),
        kind: AiJobKind::PrdWrite,
        provider: "fake".into(),
        model: "writer".into(),
        input: AiJobInput::Generate {
            prompt: "A login screen".into(),
            template,
            reviewer: None,
            regenerate_of: None,
        },
    };
    let mut from = 0;
    rig.h.send(EngineCommand::AiJobStart(Box::new(request(
        "c1",
        TemplateRef::Custom(id.clone()),
    ))));
    let running = next_job(&mut rig, &mut from, |a| {
        a.job == "c1" && a.phase == AiJobPhase::Running && a.temp.is_some()
    });
    // the writer gets the custom template's text, subsections included, as its structure
    let tpl = rig
        .h
        .layout()
        .ai_job("c1")
        .join("context")
        .join("template.md");
    assert_eq!(std::fs::read_to_string(tpl).unwrap(), TEMPLATE);
    let temp = running.temp.unwrap();
    std::fs::write(
        rig.h.layout().ai_job("c1").join("out.md"),
        "# Login\n## Goals\nSign in.\n### Metrics\n- fast\n## Scope\nOnly SSO.\n",
    )
    .unwrap();
    rig.send_file(
        &temp,
        "done.json",
        serde_json::json!({ "to": "user", "act": "done", "subject": "ready", "body": "ok" }),
    );
    let done = next_job(&mut rig, &mut from, |a| {
        a.job == "c1" && a.phase == AiJobPhase::Completed
    });
    assert_eq!(done.result.unwrap().saved_as.as_deref(), Some("c1"));
    // the draft records the template it was written from (Regenerate uses it again)
    rig.h.send(EngineCommand::PrdDraftList);
    rig.wait("the draft is listed", |r| {
        r.drain();
        r.events.iter().any(|e| matches!(e, EngineEvent::PrdAi(p) if matches!(&**p, am_engine::PrdAiEvent::Drafts(d) if d.iter().any(|x| x.draft == "c1"))))
    });
    let draft_template = rig
        .events
        .iter()
        .rev()
        .find_map(|e| match e {
            EngineEvent::PrdAi(p) => match &**p {
                am_engine::PrdAiEvent::Drafts(d) => d
                    .iter()
                    .find(|x| x.draft == "c1")
                    .map(|x| x.template.clone()),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    assert_eq!(draft_template, TemplateRef::Custom(id.clone()));
    // the template is deleted, then the draft is regenerated: refused, in plain words
    rig.h.send(EngineCommand::PrdTemplateDelete {
        request_id: 2,
        id: id.clone(),
        expected_revision: rig
            .events
            .iter()
            .find_map(|e| match e {
                EngineEvent::Prd(PrdEvent::TemplateChanged {
                    revision: Some(r), ..
                }) => Some(r.clone()),
                _ => None,
            })
            .unwrap(),
    });
    rig.wait("template deleted", |r| {
        r.drain();
        r.events.iter().any(|e| {
            matches!(
                e,
                EngineEvent::Prd(PrdEvent::TemplateChanged { request_id: 2, .. })
            )
        })
    });
    let regen = |job: &str| AiJobRequest {
        job: job.into(),
        kind: AiJobKind::PrdWrite,
        provider: "fake".into(),
        model: "writer".into(),
        input: AiJobInput::Generate {
            prompt: "A login screen".into(),
            template: draft_template.clone(),
            reviewer: None,
            regenerate_of: Some("c1".into()),
        },
    };
    rig.h
        .send(EngineCommand::AiJobStart(Box::new(regen("c1b"))));
    let gone = next_job(&mut rig, &mut from, |a| {
        a.job == "c1b" && a.phase.is_final()
    });
    assert_eq!(gone.phase, AiJobPhase::Refused, "{gone:?}");
    assert!(
        gone.reason
            .as_deref()
            .unwrap_or_default()
            .contains("was deleted"),
        "{gone:?}"
    );
    // a template that does not exist is refused with a clear reason, nothing starts
    rig.h.send(EngineCommand::AiJobStart(Box::new(request(
        "c2",
        TemplateRef::Custom("tpl-00000000-0000-0000-0000-000000000000".into()),
    ))));
    let bad = next_job(&mut rig, &mut from, |a| a.job == "c2" && a.phase.is_final());
    assert_eq!(bad.phase, AiJobPhase::Refused, "{bad:?}");
    assert!(bad.temp.is_none());
    assert!(!bad.reason.unwrap_or_default().is_empty());
    rig.h.shutdown();
    for dir in [p, data] {
        let _ = std::fs::remove_dir_all(dir);
    }
}
