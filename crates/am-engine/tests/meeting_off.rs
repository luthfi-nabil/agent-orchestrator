//! F18.10c: built without the `media` feature the engine starts, every other command works and the
//! meeting commands are refused with one sentence. Run with `--no-default-features`.
#![cfg(not(feature = "media"))]

mod common;
use am_core::meeting::MeetingMode;
use am_engine::{Assist, EngineCommand, EngineEvent, MeetingEvent, VoiceEvent};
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
