//! The meeting recorder when the engine is built without the `media` feature (F18.10c): nothing is
//! recorded, every meeting and media command is refused with one sentence, and the floor view never
//! shows a recording.

use crate::api::*;
use crate::floor::Floor;

#[derive(Default)]
pub(crate) struct Meetings;

impl Meetings {
    pub(crate) fn view(&self) -> Option<MeetingView> {
        None
    }
}

impl Floor {
    pub(crate) fn meeting_command(&mut self, cmd: EngineCommand) {
        if matches!(cmd, EngineCommand::VoiceStart { .. }) {
            return self.emit(EngineEvent::Voice(VoiceEvent::Failed {
                reason: "built without recording".into(),
            }));
        }
        self.emit(EngineEvent::Meeting(MeetingEvent::Refused {
            reason: "built without recording".into(),
        }));
    }
    pub(crate) fn meetings_open(&mut self) {}
    pub(crate) fn meetings_tick(&mut self) {}
    pub(crate) fn meetings_close(&mut self) {}
    /// The notes of a meeting need the recorder: nothing to end here.
    pub(crate) fn notes_temp_ended(&mut self, _temp: &str, _why: &str) {}
}
