//! am-engine: the running floor. Provider adapters, supervisor, router, temps, event log.
//!
//! The UI holds an [`Engine`] (several floors, one per tab; events are [`FloorEvent`]s) or the
//! single-floor [`EngineHandle`]: it sends [`EngineCommand`]s and drains [`EngineEvent`]s.
//! The engine runs on its own thread (no async runtime needed); terminals are shared as
//! `Arc<PtySession>` so the UI can read snapshots and write keys with no round trip.

mod activity;
mod agent_requests;
pub mod api;
pub mod applog;
pub mod approval;
#[cfg(test)]
mod automation_commands_tests;
pub mod automations;
#[cfg(test)]
mod automations_tests;
mod board;
mod breaker;
pub mod brief;
mod budget;
pub mod chat;
mod chat_asks;
mod clear;
pub mod composer;
pub mod connections;
pub mod engine;
#[cfg(test)]
mod error_codes_tests;
mod fleet;
pub mod floor;
pub mod git;
mod guard;
pub mod helper;
pub mod hook;
pub mod index;
mod limits;
#[cfg(feature = "media")]
pub mod media;
#[cfg(feature = "media")]
mod meeting;
#[cfg(not(feature = "media"))]
#[path = "meeting_off.rs"]
mod meeting;
#[cfg(feature = "media")]
mod meeting_files;
#[cfg(feature = "media")]
mod meeting_notes;
#[cfg(feature = "media")]
mod meeting_pass;
#[cfg(not(feature = "media"))]
pub mod media {
    //! Built without the `media` feature: the handle is a unit and every meeting command is refused.
    pub type MediaHandle = ();
}
mod lead_model;
#[cfg(test)]
mod lead_model_tests;
pub mod model_detect;
pub mod opencode_models;
mod prompt_history;
pub mod protocol;
pub mod provider;
pub mod provider_login;
pub mod provider_registry;
pub mod provider_screen;
pub mod queue;
pub mod recovery;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod recovery_tests;
mod router;
mod runtime;
#[cfg(test)]
mod runtime_tests;
pub mod secrets;
mod secrets_file;
mod session;
pub mod single_instance;
pub mod skip;
mod spawner;
mod submit_proof;
pub mod trust;
pub mod version;
pub mod webhook_server;
pub mod webhooks;

pub use api::*;
pub use engine::{Engine, EngineHandle, RestoredTab, TabInfo};
pub use index::MessageIndex;
pub use provider::{ClaudeProvider, GenericProvider, Provider};
pub use provider_registry::{ProviderInfo, ProviderRegistry, ProviderSetting};
