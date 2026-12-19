//! M20: the engine API as JSON (what the browser edition sends and receives).

use am_engine::{ClearEvent, ClearStage, EngineCommand, EngineEvent, FloorEvent, Redacted};
use serde_json::json;

fn cmd(v: serde_json::Value) -> Result<EngineCommand, serde_json::Error> {
    serde_json::from_value(v)
}

#[test]
fn commands_read_from_adjacently_tagged_camel_case_json() {
    assert!(matches!(
        cmd(json!({ "type": "refresh" })).unwrap(),
        EngineCommand::Refresh
    ));
    assert!(matches!(
        cmd(json!({ "type": "archiveAgent", "data": "lead" })).unwrap(),
        EngineCommand::ArchiveAgent(a) if a == "lead"
    ));
    match cmd(json!({ "type": "queueAdd", "data": {
        "agent": "lead", "text": "hi", "delivery": "idle", "top": true,
        "attachments": [{ "path": "/tmp/a.png", "name": "a.png" }]
    } }))
    .unwrap()
    {
        EngineCommand::QueueAdd {
            agent,
            text,
            attachments,
            top,
            ..
        } => {
            assert_eq!((agent.as_str(), text.as_str(), top), ("lead", "hi", true));
            assert_eq!(attachments[0].path, "/tmp/a.png");
        }
        other => panic!("wrong command: {other:?}"),
    }
    assert!(cmd(
        json!({ "type": "queueMove", "data": { "agent": "a", "item": "i", "to": "top" } })
    )
    .is_ok());
    assert!(cmd(json!({ "type": "doesNotExist" })).is_err());
}

#[test]
fn a_secret_is_readable_from_json_but_never_shown_by_debug() {
    let c = cmd(json!({ "type": "secretSave", "data": { "name": "TOKEN", "value": "hunter2" } }))
        .unwrap();
    assert!(!format!("{c:?}").contains("hunter2"), "{c:?}");
    match c {
        EngineCommand::SecretSave { name, value } => {
            assert_eq!(name, "TOKEN");
            assert_eq!(value, Redacted("hunter2".into()));
        }
        other => panic!("wrong command: {other:?}"),
    }
}

#[test]
fn events_write_camel_case_and_only_the_webhook_reveal_writes_a_secret() {
    let ev = EngineEvent::Clear(ClearEvent {
        agent: "a".into(),
        stage: ClearStage::Summary,
        result: None,
    });
    assert_eq!(
        serde_json::to_value(&ev).unwrap(),
        json!({ "type": "clear", "data": { "agent": "a", "stage": "summary", "result": null } })
    );
    let fe = FloorEvent {
        floor: "floor-1".into(),
        event: EngineEvent::Error("x".into()),
    };
    assert_eq!(
        serde_json::to_value(&fe).unwrap(),
        json!({ "floor": "floor-1", "event": { "type": "error", "data": "x" } })
    );
    let reveal = EngineEvent::WebhookSecret {
        id: "w1".into(),
        value: Redacted("s3cret".into()),
    };
    assert_eq!(
        serde_json::to_value(&reveal).unwrap(),
        json!({ "type": "webhookSecret", "data": { "id": "w1", "value": "s3cret" } })
    );
    assert!(!format!("{reveal:?}").contains("s3cret"));
}
