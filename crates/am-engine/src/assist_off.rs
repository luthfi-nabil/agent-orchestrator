//! The meeting assistant when the engine is built without the `media` feature (milestone 11, task M11-B07; F19.8e): there is
//! no Realtime recording, so no assistant. Every command is answered with one sentence.

use crate::api::*;
use crate::floor::Floor;

#[derive(Default)]
pub(crate) struct Assist {
    /// Set by the spawner when a temp was dropped for its usage limit (unused here).
    pub(crate) last_start_limit: Option<String>,
}

impl Assist {
    pub(crate) fn agent(&self) -> Option<&str> {
        None
    }
}

impl Floor {
    pub(crate) fn assist_meeting_view(&self) -> Option<MeetingView> {
        self.meetings.view()
    }
    pub(crate) fn assist_sweep(&mut self) {}
    pub(crate) fn assist_tick(&mut self) {}
    pub(crate) fn assist_temp_ended(&mut self, _temp: &str, _why: &str) {}
    pub(crate) fn assist_storm(&mut self, _agent: &str) {}
    pub(crate) fn assist_restart(&mut self) {
        self.assist_refuse();
    }
    pub(crate) fn assist_ask(&mut self, _meeting: &str, _text: &str) {
        self.assist_refuse();
    }
    pub(crate) fn assist_pause(&mut self, _on: bool) {
        self.assist_refuse();
    }
    // The suggestions come in with the assistant (assist_intake.rs); nothing here.
    pub(crate) fn assist_outbox_too_large(&mut self, _s: &str, _p: &std::path::Path) -> bool {
        false
    }
    pub(crate) fn assist_intake_route(&mut self, _s: &str, _p: &std::path::Path, _t: &str) -> bool {
        false
    }
    pub(crate) fn assist_mark(
        &mut self,
        _meeting: &str,
        _seq: u32,
        _state: am_core::assist::MarkState,
    ) {
        self.assist_refuse();
    }
    pub(crate) fn assist_clear(&mut self, _meeting: &str) {
        self.assist_refuse();
    }
    pub(crate) fn assist_refuse_agent_requests(&mut self) {}
    pub(crate) fn assist_owns_requests(&self, _parent: &str) -> bool {
        false
    }
    pub(crate) fn assist_owns_agent(&self, _id: &str) -> bool {
        false
    }
    fn assist_refuse(&self) {
        self.emit(EngineEvent::Assist(AssistEvent::Refused {
            reason: "built without recording".into(),
        }));
    }
}
