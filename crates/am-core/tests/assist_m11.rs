//! M11-B02 (AMN-40): the formats of the meeting assist that need no hardware. Files written by
//! milestone 10 (or earlier) load unchanged; the new fields have defaults (F19.8c, F19.8d, F19.6b).

use am_core::appstate::AppState;
use am_core::assist::*;
use am_core::eventlog::{EventKind, LogEvent};
use am_core::media::MediaSettings;
use am_core::meeting::{Assist, MeetingFile, MeetingMode, MeetingState};
use am_core::queue::{ItemState, Queue, QueueItem, QueueKind, QueueSource};
use am_core::registry::{NewAgent, Registry};
use am_core::FloorLayout;
use serde_json::json;
use std::path::PathBuf;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("am-m11b02-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// What milestone 10 wrote for a Realtime meeting (the start dialog already offered it).
const M10_MEETING: &str = r#"{
  "schema": 1, "id": "2026-11-15_14-30_weekly-sync", "title": "Weekly sync",
  "startedAt": "2026-11-15T14:30:00Z", "endedAt": "2026-11-15T15:00:00Z", "seconds": 1800,
  "mode": "video", "assist": "realtime", "state": "done",
  "source": {}, "devices": {}, "videoPieces": 1, "speech": {}, "notes": {}, "proposals": [],
  "mutes": [], "deviceGaps": []
}"#;

/// F19.8c: a `meeting.json` of milestone 10 loads unchanged and is written back without a `live` key.
#[test]
fn f19_8c_meeting_json_of_milestone_10_loads_unchanged() {
    let m = MeetingFile::parse(M10_MEETING).unwrap();
    assert_eq!(m.assist, Assist::Realtime);
    assert_eq!(m.mode, MeetingMode::Video);
    assert_eq!(m.state, MeetingState::Done);
    assert!(m.live.is_none());
    let dir = tmp("meeting");
    m.write(&dir).unwrap();
    let text = std::fs::read_to_string(dir.join("meeting.json")).unwrap();
    assert!(!text.contains("\"live\""), "no live block is invented");
    assert_eq!(MeetingFile::read(&dir).unwrap(), m);
    // the live block is kept once there is one
    let mut m2 = m.clone();
    m2.live = Some(LiveInfo {
        assistant: Some("meeting-assistant".into()),
        state: LiveState::Running,
        segments: 3,
        ..Default::default()
    });
    m2.write(&dir).unwrap();
    let back = MeetingFile::read(&dir).unwrap();
    assert_eq!(back.live.as_ref().unwrap().segments, 3);
    assert_eq!(back, m2);
    // a block with fields missing loads
    let m3 = MeetingFile::parse(r#"{"live": {"state": "ended"}}"#).unwrap();
    assert_eq!(m3.live.unwrap().state, LiveState::Ended);
    let _ = std::fs::remove_dir_all(&dir);
}

/// F19.8c: a `media.json` of milestone 10 loads unchanged; the `assist` group takes its defaults.
#[test]
fn f19_8c_media_json_of_milestone_10_loads_unchanged() {
    let dir = tmp("media");
    let p = dir.join("media.json");
    std::fs::write(
        &p,
        r#"{"speechModel":"small","language":"en","hintWords":["Anya"],"useGpu":false,"fps":30,
            "notes":false,"pushToTalk":"F9","futureKey":1}"#,
    )
    .unwrap();
    let s = MediaSettings::load(&p);
    assert_eq!(s.speech_model, "small");
    assert_eq!(s.fps, 30);
    assert!(!s.use_gpu && !s.notes);
    assert_eq!(s.assist, AssistSettings::default());
    // a partial assist group keeps what is there and defaults the rest
    std::fs::write(
        &p,
        r#"{"assist":{"pace":"calm","assistant":"none","overlayOpacity":10,"hideOverlayFromCapture":true}}"#,
    )
    .unwrap();
    let s = MediaSettings::load(&p);
    assert_eq!(s.assist.pace, AssistPace::Calm);
    assert_eq!(s.assist.assistant, AssistantMode::None);
    assert!(s.assist.hide_overlay_from_capture);
    assert_eq!(
        s.assist.overlay_opacity, 40,
        "sanitize through MediaSettings::load"
    );
    assert_eq!(s.assist.overlay_rows, 4);
    assert_eq!(s.speech_model, MediaSettings::default().speech_model);
    // save and load again
    s.save(&p).unwrap();
    assert_eq!(MediaSettings::load(&p), s);
    // a broken file is the defaults
    std::fs::write(&p, "{ not json").unwrap();
    assert_eq!(MediaSettings::load(&p), MediaSettings::default());
    let _ = std::fs::remove_dir_all(&dir);
}

/// F19.8c: `app.json` of an older version loads; the `overlay` key lives in its extra keys and
/// other keys stay.
#[test]
fn f19_8c_app_json_keeps_the_overlay_key_and_the_others() {
    let dir = tmp("app");
    let p = dir.join("app.json");
    std::fs::write(
        &p,
        r#"{"tabs":["D:\\proj"],"active":"D:\\proj","somethingElse":{"a":1}}"#,
    )
    .unwrap();
    let mut st = AppState::load(&p).unwrap();
    assert_eq!(OverlayState::from_extra(&st.extra), OverlayState::default());
    let o = OverlayState {
        detached: true,
        x: 1500,
        y: 40,
        width: 420,
        height: 280,
        locked: false,
    };
    o.put_into(&mut st.extra);
    st.save(&p).unwrap();
    let back = AppState::load(&p).unwrap();
    assert_eq!(OverlayState::from_extra(&back.extra), o);
    assert_eq!(back.tabs, vec!["D:\\proj".to_owned()]);
    assert_eq!(back.extra["somethingElse"]["a"], 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// F19.8c, F19.6a: a `registry.json` written before milestone 11 loads; `duty` is empty; a
/// duty of `assist` is saved and read back; no other agent gets a `duty` key.
#[test]
fn f19_8c_registry_json_duty_defaults_to_empty() {
    let dir = tmp("registry");
    let l = FloorLayout::new(&dir);
    std::fs::create_dir_all(l.floor()).unwrap();
    std::fs::write(
        l.registry(),
        r#"{"skip_schema":1,"agents":[{"id":"ann","name":"Ann","cwd":"D:\\p","provider":"claude",
            "model":"m","role":"r","goal":"g","createdAt":"2026-11-01T00:00:00Z","skipPermissions":true}]}"#,
    )
    .unwrap();
    let mut reg = Registry::load(&l).unwrap();
    let ann = reg.get("ann").unwrap();
    assert_eq!(ann.duty, "");
    assert!(!ann.is_assist());
    let rec = reg
        .add(
            &l,
            NewAgent {
                name: "Notes helper".into(),
                cwd: dir.clone(),
                provider: "claude".into(),
                model: "m".into(),
                role: "assist".into(),
                goal: "g".into(),
                is_temp: true,
                duty: DUTY_ASSIST.into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(rec.is_assist());
    let again = Registry::load(&l).unwrap();
    assert!(again.get(&rec.id).unwrap().is_assist());
    let text = std::fs::read_to_string(l.registry()).unwrap();
    assert_eq!(
        text.matches("\"duty\"").count(),
        1,
        "only the assistant has the key"
    );
    // `meeting` is a reserved name
    let err = reg
        .add(
            &l,
            NewAgent {
                name: "Meeting".into(),
                cwd: dir.clone(),
                provider: "claude".into(),
                model: "m".into(),
                role: "r".into(),
                goal: "g".into(),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("reserved"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// F19.8c: a `queue.json` of an older version loads; the new kind is `meeting`.
#[test]
fn f19_8c_queue_json_and_the_meeting_kind() {
    let q: Queue = serde_json::from_str(
        r#"{"items":[{"id":"q-1","source":"user","kind":"prompt","text":"hi","state":"queued","added_at":"2026-11-01T00:00:00Z"}]}"#,
    )
    .unwrap();
    assert_eq!(q.items.len(), 1);
    let m = QueueItem::meeting("Meeting update 00:10 to 00:30\nYou: hello there everyone\n");
    assert_eq!(
        (m.source, m.kind, m.state),
        (QueueSource::App, QueueKind::Meeting, ItemState::Queued)
    );
    let j = serde_json::to_value(&m).unwrap();
    assert_eq!(j["kind"], "meeting");
    assert_eq!(j["source"], "app");
    assert_eq!(serde_json::from_value::<QueueItem>(j).unwrap(), m);
    assert_eq!(m.preview(40), "meeting update");
}

/// F19.8d: the six event kinds, their names and their group; the data holds no text.
#[test]
fn f19_8d_event_kinds_and_data() {
    for (k, name) in [
        (EventKind::AssistStart, "assist-start"),
        (EventKind::AssistStop, "assist-stop"),
        (EventKind::AssistSuggestion, "assist-suggestion"),
        (EventKind::AssistStalled, "assist-stalled"),
        (EventKind::AssistRefresh, "assist-refresh"),
        (EventKind::LiveBehind, "live-behind"),
    ] {
        assert_eq!(serde_json::to_string(&k).unwrap(), format!("\"{name}\""));
        assert!(k.is_meeting_group(), "{name}");
        let e = LogEvent::new(k, Some("meeting-assistant"), logdata::behind("m", 31));
        let back: LogEvent = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back.kind, k);
    }
    assert!(!EventKind::Spawn.is_meeting_group());
}

/// F19.3g, F19.3h: the plan's example answer, checked and shown once.
#[test]
fn f19_3g_3h_example_answer_is_checked_and_doubles_are_dropped() {
    let text = json!({
        "to": "meeting", "act": "inform", "work": "m1",
        "topic": "Planning next week's release; checking which cards are still open.",
        "suggestions": [
            { "kind": "info", "text": "AMN-12 (login page) is already done: Backend finished it on 14 Nov. No need to check it.",
              "cards": ["AMN-12", "AMN-404"], "agents": ["backend"], "quote": "we still have to check the login page" },
            { "kind": "nonsense", "text": "x".repeat(400) }
        ]
    })
    .to_string();
    let reply = Reply::from_text(&text).unwrap();
    let known = Known::new(["AMN-12"], ["backend"]);
    let c = check(reply, &known);
    assert_eq!(c.suggestions.len(), 2);
    assert_eq!(c.suggestions[0].cards, vec!["AMN-12"]);
    assert_eq!(c.suggestions[1].kind, SuggestionKind::Info);
    assert!(c.suggestions[1].text.chars().count() <= TEXT_MAX);
    assert_eq!(
        (c.report.dropped_cards, c.report.unknown_kind, c.report.cut),
        (1, 1, 1)
    );
    // the same suggestion again, 90 seconds later
    let shown = vec![SuggestionLine {
        seq: 1,
        t: 100.0,
        kind: c.suggestions[0].kind,
        text: c.suggestions[0].text.clone(),
        cards: c.suggestions[0].cards.clone(),
        ..Default::default()
    }];
    let s = &c.suggestions[0];
    assert!(is_double(s.kind, &s.text, &s.cards, 190.0, &shown));
}

/// F19.6b: the shapes the UI gets say nothing about tokens, cost or turns.
#[test]
fn f19_6b_no_cost_in_the_shapes() {
    let v = serde_json::to_value(AssistView {
        state: AssistState::Reading,
        agent: Some("meeting-assistant".into()),
        new_count: 3,
        ..Default::default()
    })
    .unwrap();
    let keys: Vec<String> = v
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.to_lowercase())
        .collect();
    for k in keys {
        assert!(
            !["token", "cost", "turn", "budget"]
                .iter()
                .any(|b| k.contains(b)),
            "{k}"
        );
    }
}
