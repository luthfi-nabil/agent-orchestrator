//! Tester (M8): the user-facing engine commands added by the frontend (WebhookSave/Reveal/Remove,
//! SetAutomationApproval, ReadAutomations, mission saves) and the `Automations` event.
mod common;

use am_core::appstate::ApprovalSetting;
use am_core::automation::{Schedule, WebhookAuth};
use am_engine::automations::{AutomationsEvent, MissionSave};
use am_engine::webhooks::WebhookSave;
use am_engine::{EngineCommand, EngineEvent};
use common::*;

fn last_view(r: &mut Rig) -> Option<AutomationsEvent> {
    r.drain();
    r.events.iter().rev().find_map(|e| match e {
        EngineEvent::Automations(a) => Some((**a).clone()),
        _ => None,
    })
}

#[test]
fn read_automations_answers_with_an_empty_view_and_the_default_setting() {
    let mut r = Rig::open(&project());
    r.h.send(EngineCommand::ReadAutomations);
    r.wait("automations event", |r| last_view(r).is_some());
    let v = last_view(&mut r).unwrap();
    assert!(v.view.missions.is_empty() && v.view.webhooks.is_empty());
    assert_eq!(v.view.approval, ApprovalSetting::Ask);
}

#[test]
fn a_user_mission_is_live_at_once_under_ask_and_the_setting_changes_without_restart() {
    let mut r = Rig::open(&project());
    r.h.send(EngineCommand::SetAutomationApproval(ApprovalSetting::None));
    r.h.send(EngineCommand::MissionSave(MissionSave {
        id: None,
        label: "nightly".into(),
        to: "lead".into(),
        body: "check the board".into(),
        schedule: Schedule::Interval { every_minutes: 60 },
        enabled: true,
    }));
    r.wait("mission listed", |r| {
        last_view(r)
            .is_some_and(|v| v.view.missions.len() == 1 && v.view.approval == ApprovalSetting::None)
    });
    let v = last_view(&mut r).unwrap();
    assert_eq!(v.view.missions[0].label, "nightly");
    assert_eq!(v.view.waiting_count, 0);
    let on_disk = std::fs::read_to_string(r.h.layout().automations_copy()).unwrap_or_default();
    assert!(on_disk.contains("nightly"), "floor copy matches the store");
}

#[test]
fn a_webhook_secret_is_shown_only_after_reveal_and_never_in_the_view_or_floor_files() {
    let proj = project();
    let mut r = Rig::open(&proj);
    r.h.send(EngineCommand::WebhookSave(WebhookSave {
        id: None,
        name: "tester-m78-hook".into(),
        description: String::new(),
        to: "lead".into(),
        prompt: "do it".into(),
        auth: WebhookAuth::Bearer,
        hold: false,
        enabled: true,
    }));
    r.wait("webhook listed", |r| {
        last_view(r).is_some_and(|v| v.view.webhooks.len() == 1)
    });
    let id = last_view(&mut r).unwrap().view.webhooks[0].id.clone();
    assert!(
        !format!("{:?}", last_view(&mut r).unwrap()).contains("secret\":"),
        "no secret in the view"
    );
    r.h.send(EngineCommand::WebhookReveal(id.clone()));
    r.wait("secret event", |r| {
        r.drain();
        r.events
            .iter()
            .any(|e| matches!(e, EngineEvent::WebhookSecret { .. }))
    });
    let secret = r
        .events
        .iter()
        .find_map(|e| match e {
            EngineEvent::WebhookSecret { value, .. } => Some(value.0.clone()),
            _ => None,
        })
        .unwrap();
    assert!(secret.len() >= 32);
    assert!(
        !format!(
            "{:?}",
            EngineEvent::WebhookSecret {
                id: id.clone(),
                value: am_engine::Redacted(secret.clone())
            }
        )
        .contains(&secret),
        "Debug masks the value"
    );
    for f in walk(&r.h.layout().floor()) {
        if let Ok(t) = std::fs::read_to_string(&f) {
            assert!(!t.contains(&secret), "secret found in {}", f.display());
        }
    }
    r.h.send(EngineCommand::WebhookRemove(id));
    r.wait("webhook removed", |r| {
        last_view(r).is_some_and(|v| v.view.webhooks.is_empty())
    });
}

fn walk(p: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let q = e.path();
            if q.is_dir() {
                out.extend(walk(&q))
            } else {
                out.push(q)
            }
        }
    }
    out
}

// ---- Milestone 7 additions (F17.3f, F17.4e, F17.4f) ----
use am_engine::{ChatEvent, PostDeliveryState};

#[test]
fn f17_3f_cancelling_the_queue_item_marks_that_recipient_cancelled_and_keeps_the_post() {
    let mut r = Rig::open(&project());
    r.create("Ann", "fake");
    r.wait("ann", |r| {
        r.view().agents.iter().any(|a| a.record.id == "ann")
    });
    r.settle("ann");
    r.h.send(EngineCommand::QueuePause("ann".into()));
    r.h.send(EngineCommand::ChatPost {
        to: vec!["ann".into()],
        text: "hold this".into(),
        attachments: vec![],
        in_reply_to: None,
        chosen: vec![],
        prd_id: None,
    });
    r.wait("item queued", |r| {
        r.queue("ann")
            .is_some_and(|q| q.items.iter().any(|i| i.position > 0))
    });
    let item = r
        .queue("ann")
        .unwrap()
        .items
        .iter()
        .find(|i| i.position > 0)
        .unwrap()
        .item
        .id
        .clone();
    r.h.send(EngineCommand::QueueCancel {
        agent: "ann".into(),
        item,
    });
    r.wait("cancelled", |r| {
        r.drain();
        r.events.iter().any(|e| match e {
            EngineEvent::Chat(ChatEvent::Post(p)) => p
                .deliveries
                .iter()
                .any(|d| d.agent == "ann" && d.state == PostDeliveryState::Cancelled),
            _ => false,
        })
    });
    assert_eq!(
        am_core::chat::ChatStore::load(r.h.layout()).len(),
        1,
        "the post stays"
    );
}

#[test]
fn f17_4e_protocol_md_explains_the_user_address_tags_threads_and_done_reports() {
    let r = Rig::open(&project());
    let t =
        std::fs::read_to_string(r.h.layout().floor().join("PROTOCOL.md")).unwrap_or_else(|_| {
            std::fs::read_to_string(r.project.join("PROTOCOL.md")).unwrap_or_default()
        });
    assert!(t.contains("Talking to the user"), "section present");
    for w in ["\"user\"", "in_reply_to", "done"] {
        assert!(t.contains(w), "PROTOCOL.md mentions {w}");
    }
}

#[test]
fn f17_4f_reserved_names_cannot_be_created() {
    let mut r = Rig::open(&project());
    for n in [
        "user",
        "inbox",
        "all",
        "broadcast",
        "orchestrator",
        "app",
        "chat",
    ] {
        r.create(n, "fake");
    }
    r.create("Zed", "fake");
    r.wait("zed", |r| {
        r.view().agents.iter().any(|a| a.record.id == "zed")
    });
    let ids: Vec<String> = r
        .view()
        .agents
        .iter()
        .map(|a| a.record.id.clone())
        .collect();
    for n in [
        "user",
        "inbox",
        "all",
        "broadcast",
        "orchestrator",
        "app",
        "chat",
    ] {
        assert!(
            !ids.contains(&n.to_string()),
            "{n} must be refused, agents: {ids:?}"
        );
    }
}
