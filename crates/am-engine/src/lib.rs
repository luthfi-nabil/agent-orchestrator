//! am-engine: the running floor. Provider adapters, supervisor, router, temps, event log.
//!
//! The UI holds an [`Engine`] (several floors, one per tab; events are [`FloorEvent`]s) or the
//! single-floor [`EngineHandle`]: it sends [`EngineCommand`]s and drains [`EngineEvent`]s.
//! The engine runs on its own thread (no async runtime needed); terminals are shared as
//! `Arc<PtySession>` so the UI can read snapshots and write keys with no round trip.

mod activity;
mod agent_requests;
mod ai_job;
mod ai_job_brief;
pub mod api;
pub mod applog;
pub mod approval;
#[cfg(feature = "media")]
mod assist;
#[cfg(not(feature = "media"))]
#[path = "assist_off.rs"]
mod assist;
#[cfg(feature = "media")]
mod assist_intake;
#[cfg(feature = "media")]
mod assist_redeliver;
#[cfg(feature = "media")]
mod assist_updates;
#[cfg(test)]
mod automation_commands_tests;
pub mod automations;
#[cfg(test)]
mod automations_tests;
mod board;
pub mod bots;
mod breaker;
pub mod brief;
mod budget;
mod cancel;
pub mod chat;
mod chat_asks;
mod clear;
pub mod codex_models;
pub mod composer;
pub mod connections;
pub mod engine;
#[cfg(test)]
mod error_codes_tests;
mod fleet;
pub mod floor;
pub mod git;
mod guard;
mod handoff;
mod handoff_brief;
pub mod helper;
pub mod hook;
pub mod index;
mod limits;
#[cfg(feature = "media")]
pub mod live;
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
pub mod model_refresh;
#[cfg(not(feature = "media"))]
pub mod media {
    //! Built without the `media` feature: the handle is a unit and every meeting command is refused.
    pub type MediaHandle = ();
}
mod lead_model;
#[cfg(test)]
mod lead_model_tests;
#[cfg(test)]
mod limits_tests;
pub mod model_detect;
pub mod opencode_models;
mod prd;
mod prd_ai;
mod prd_asset;
mod prd_template;
mod prompt_history;
pub mod protocol;
pub mod provider;
pub mod provider_login;
pub mod provider_registry;
pub mod provider_screen;
pub mod queue;
pub mod recovery;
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
mod sleep;
mod spawner;
mod stop;
mod submit_proof;
mod teardown;
pub mod trust;
pub mod version;
pub mod webhook_server;
pub mod webhooks;
mod workflow;
mod workflow_review;

pub use api::*;
pub use bots::api::*;
pub use engine::{Engine, EngineHandle, RestoredTab, TabInfo};
pub use index::MessageIndex;
pub use provider::{ClaudeProvider, GenericProvider, Provider};
pub use provider_registry::{ProviderInfo, ProviderRegistry, ProviderSetting};

/// Suppress creating a console window for non-interactive child processes on Windows.
pub(crate) fn hide_console(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hide_console_command_runs_non_interactively() {
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "echo ok"]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", "echo ok"]);
            c
        };
        cmd.stdin(std::process::Stdio::null());
        super::hide_console(&mut cmd);
        let out = cmd.output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");
    }
}
