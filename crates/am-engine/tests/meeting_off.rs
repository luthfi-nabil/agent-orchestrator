//! F18.10c: built without the `media` feature the engine starts, every other command works and the
//! meeting commands are refused with one sentence. Run with `--no-default-features`.
#![cfg(not(feature = "media"))]

mod common;
use am_core::meeting::MeetingMode;
use am_engine::{Assist, AssistEvent, EngineCommand, EngineEvent, MeetingEvent, VoiceEvent};
use common::{cfg, project, Rig};

#[test]
fn without_the_media_feature_meeting_commands_are_refused_and_the_floor_works() {
    let p = project();
    let mut r = Rig::open_with(&p, cfg());
    r.h.send(EngineCommand::MeetingList);
    r.h.send(EngineCommand::MeetingStart {
        title: "x".into(),
        mode: MeetingMode::Audio,
        assist: Assist::After,
        source: None,
        notes: false,
        assistant: None,
    });
    r.h.send(EngineCommand::VoiceStart { target: "d".into() });
    r.wait("two refusals", |r| {
        r.drain();
        r.events
            .iter()
            .filter(|e| matches!(e, EngineEvent::Meeting(MeetingEvent::Refused { reason }) if reason == "built without recording"))
            .count()
            == 2
            && r.events.iter().any(|e| matches!(e, EngineEvent::Voice(VoiceEvent::Failed { reason }) if reason == "built without recording"))
    });
    assert!(r.view().meeting.is_none());
    assert!(!p.join("meetings").exists());
    r.h.shutdown();
}

/// F19.8e: Realtime is refused with the same sentence, and every assist command answers it.
#[test]
fn without_the_media_feature_realtime_and_assist_commands_are_refused() {
    let p = project();
    let mut r = Rig::open_with(&p, cfg());
    r.h.send(EngineCommand::MeetingStart {
        title: "x".into(),
        mode: MeetingMode::Audio,
        assist: Assist::Realtime,
        source: None,
        notes: false,
        assistant: None,
    });
    r.h.send(EngineCommand::AssistPause { on: true });
    r.h.send(EngineCommand::AssistRestart);
    r.wait("refusals", |r| {
        r.drain();
        let m = r
            .events
            .iter()
            .filter(|e| matches!(e, EngineEvent::Meeting(MeetingEvent::Refused { reason }) if reason == "built without recording"))
            .count();
        let a = r
            .events
            .iter()
            .filter(|e| matches!(e, EngineEvent::Assist(AssistEvent::Refused { reason }) if reason == "built without recording"))
            .count();
        m == 1 && a == 2
    });
    assert!(r.view().meeting.is_none());
    r.h.shutdown();
}
