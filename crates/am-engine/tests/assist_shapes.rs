//! M11-B02: the commands, events and views of the meeting assist as JSON (what the UI and the
//! browser edition send and receive). Shapes only; the behaviour comes with M11-B03 to M11-B06.

use am_engine::{
    AssistEvent, AssistState, AssistView, EngineCommand, EngineEvent, MarkState, SuggestionKind,
    SuggestionView,
};
use serde_json::json;

fn cmd(v: serde_json::Value) -> EngineCommand {
    serde_json::from_value(v).unwrap()
}

#[test]
fn the_five_assist_commands_read_from_json() {
    assert!(matches!(
        cmd(json!({ "type": "assistMark", "data": { "meeting": "m", "seq": 3, "state": "pinned" } })),
        EngineCommand::AssistMark { meeting, seq: 3, state: MarkState::Pinned } if meeting == "m"
    ));
    assert!(matches!(
        cmd(json!({ "type": "assistClear", "data": { "meeting": "m" } })),
        EngineCommand::AssistClear { meeting } if meeting == "m"
    ));
    assert!(matches!(
        cmd(json!({ "type": "assistAsk", "data": { "meeting": "m", "text": "is the login page done?" } })),
        EngineCommand::AssistAsk { text, .. } if text.starts_with("is the login")
    ));
    assert!(matches!(
        cmd(json!({ "type": "assistPause", "data": { "on": true } })),
        EngineCommand::AssistPause { on: true }
    ));
    assert!(matches!(
        cmd(json!({ "type": "assistRestart" })),
        EngineCommand::AssistRestart
    ));
}

#[test]
fn assist_events_write_camel_case() {
    let ev = EngineEvent::Assist(AssistEvent::Topic {
        text: "Release planning".into(),
        t: 754.2,
    });
    assert_eq!(
        serde_json::to_value(&ev).unwrap(),
        json!({ "type": "assist", "data": { "type": "topic", "data": { "text": "Release planning", "t": 754.2 } } })
    );
    let s = AssistEvent::Suggestion(SuggestionView {
        seq: 7,
        time: "2026-12-16T10:00:00Z".into(),
        t: 12.0,
        kind: SuggestionKind::Warn,
        text: "AMN-9 is blocked".into(),
        cards: vec!["AMN-9".into()],
        agents: vec![],
        quote: "ship Friday".into(),
        t0: 1.0,
        t1: 9.0,
        state: MarkState::New,
    });
    let j = serde_json::to_value(&s).unwrap();
    assert_eq!(j["type"], "suggestion");
    assert_eq!(j["data"]["kind"], "warn");
    assert_eq!(j["data"]["state"], "new");
    let back: AssistEvent = serde_json::from_value(j).unwrap();
    assert_eq!(back, s);
    let st = AssistEvent::State(AssistView {
        state: AssistState::Stalled,
        ..Default::default()
    });
    assert_eq!(
        serde_json::to_value(&st).unwrap()["data"]["state"],
        "stalled"
    );
    let m = AssistEvent::Marked {
        seq: 2,
        state: MarkState::Dismissed,
    };
    assert_eq!(
        serde_json::to_value(&m).unwrap()["data"],
        json!({ "seq": 2, "state": "dismissed" })
    );
    assert_eq!(
        serde_json::to_value(AssistEvent::Behind { seconds: 31 }).unwrap(),
        json!({ "type": "behind", "data": { "seconds": 31 } })
    );
}
