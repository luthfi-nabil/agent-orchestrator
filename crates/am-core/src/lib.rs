//! am-core: domain types and the file protocol of an Agent Monitor floor.
//!
//! Pure and synchronous: no processes, no network, no UI.

pub mod activity;
pub mod agentreq;
pub mod ai_job;
pub mod appstate;
pub mod assist;
pub mod attachment;
pub mod automation;
pub mod board;
pub mod breaker;
pub mod budget;
pub mod chat;
pub mod connreq;
pub mod env;
pub mod errcode;
pub mod error;
pub mod eventlog;
pub mod fleet;
pub mod floorlock;
pub mod fsutil;
pub mod handoff;
pub mod ignorelimit;
pub mod layout;
pub mod lifecycle;
pub mod limits;
pub mod media;
pub mod meeting;
pub mod memory;
pub mod message;
pub mod models;
pub mod prd;
pub mod prd_asset;
pub mod prd_template;
pub mod prompt_history;
pub mod queue;
pub mod registry;
pub mod secretname;
pub mod settings;
pub mod skills;
pub mod skipperm;
pub mod sleep;
pub mod spawn;
pub mod workflow;

pub use env::{format_env_lines, parse_env_lines};
pub use error::{Error, Result};
pub use layout::FloorLayout;
pub use message::{Act, Message, MessageDraft};
pub use registry::{AgentPatch, AgentRecord, AgentState, NewAgent, PermissionMode, Registry};
pub use settings::FloorSettings;

#[cfg(test)]
pub(crate) mod testutil {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    /// A fresh empty temp directory (not cleaned up; lives under the OS temp dir).
    pub fn tempdir() -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "am-core-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
}
