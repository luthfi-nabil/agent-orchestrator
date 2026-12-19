//! Events and views of the meeting assist, Realtime (milestone 11, plan-m11.md 2.14; task
//! M11-B02). Shapes only: the behaviour comes with M11-B03 to M11-B06.
//!
//! `EngineCommand::Assist*` variants live in `api.rs`; `EngineEvent::Assist` carries an
//! [`AssistEvent`] and belongs to the floor that owns the meeting. The formats themselves are in
//! `am_core::assist`. None of these shapes holds a token, a cost or a count of turns (F19.6b).

pub use am_core::assist::{
    AssistPace, AssistSettings, AssistState, AssistView, AssistantMode, LiveInfo, LiveState,
    MarkState, OverlayState, StallReason, SuggestionKind, SuggestionView,
};

/// News of the assistant of a Realtime meeting. The panel and the overlay draw from the same events.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AssistEvent {
    /// The state line changed (also the first state after the start, and "Live transcript only").
    State(AssistView),
    /// A suggestion was accepted (after the checks and the doubles rule).
    Suggestion(SuggestionView),
    /// The topic line changed; `t` is seconds from the start of the recording.
    Topic { text: String, t: f64 },
    /// Pin, dismiss or restore of suggestion `seq` was applied (`AssistMark`, `AssistClear`).
    Marked { seq: u32, state: MarkState },
    /// The live text is this many seconds behind (0 when it caught up).
    Behind { seconds: u32 },
    /// A command was refused (`AssistAsk` while no assistant runs, a bad `seq`, ...).
    Refused { reason: String },
}
