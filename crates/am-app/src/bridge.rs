//! The seam between the UI and the engine.
//!
//! The UI only ever (a) sends [`EngineCommand`]s to one floor (one tab), (b) manages floors and
//! providers through the [`Backend`] methods and (c) drains [`EngineEvent`]s. `fake.rs` is the
//! in-memory demo; `engine_backend.rs` maps `am-engine` onto the same trait. Milestone 2 added
//! several floors (every command and event carries a [`FloorId`]), the prompt queue and the
//! provider settings.

use std::path::{Path, PathBuf};

use crate::model::{
    ComposerNote, FleetFile, FloorId, FloorSnapshot, LogFileData, LogRow, MemoryData,
    ProviderCheck, ProviderCmd, ProviderInfo, RecentFolder, SkillsData, SleepNote,
};
use crate::term::TermSnapshot;

#[allow(unused_imports)]
pub use am_engine::bots::api::*;
/// The one command type: the UI sends the engine's own commands (architecture review item 4).
/// Payloads that the UI holds as `model` types are built by `crate::cmd`.
pub use am_engine::{EngineCommand, RetryTarget};

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // events are moved once; boxing every variant buys nothing
pub enum EngineEvent {
    /// Full floor state; sent on open and whenever anything changes.
    Floor(FloorId, Box<FloorSnapshot>),
    Terminal {
        floor: FloorId,
        agent: String,
        snapshot: Box<TermSnapshot>,
    },
    /// App-wide provider settings and check results (Providers screen, agent form).
    Providers(Vec<ProviderInfo>),
    /// An agent's memory files (milestone 4).
    Memory {
        floor: FloorId,
        agent: String,
        data: Box<MemoryData>,
    },
    /// Persisted prompt history for `target` (agent id or `"chat"`, M14.2).
    PromptHistory {
        floor: FloorId,
        target: String,
        entries: Vec<String>,
    },
    /// Text of one raw archive file.
    ArchiveText {
        floor: FloorId,
        agent: String,
        file: String,
        text: String,
    },
    Skills {
        floor: FloorId,
        agent: String,
        data: SkillsData,
    },
    /// Where a clear is (summary, reset, brief, done); the Clear dialog follows this.
    Clear {
        floor: FloorId,
        agent: String,
        stage: ClearStep,
        /// Outcome of the summary step: "summary saved", "summary timed out", ...
        result: Option<String>,
    },
    /// The event log as read from disk.
    LogFile {
        floor: FloorId,
        data: Box<LogFileData>,
    },
    /// `fleet.json` as last written, with its age.
    Fleet {
        floor: FloorId,
        file: FleetFile,
    },
    /// One event written to the log just now (live tail).
    LogLine {
        floor: FloorId,
        row: Box<LogRow>,
    },
    /// The engine's answer to a composer Send or Steer (plan 3.10).
    Composer {
        floor: FloorId,
        agent: String,
        note: ComposerNote,
    },
    /// Missions, webhooks and waiting approvals of one floor, and the saved secret names (M8).
    Automations {
        floor: FloorId,
        data: Box<crate::automations::AutoData>,
        secrets: Vec<crate::automations::SecretRow>,
    },
    /// The answer to Reveal: shown for 30 seconds, never logged.
    WebhookSecret {
        floor: FloorId,
        id: String,
        value: crate::automations::Secret,
    },
    /// The shared chat (milestone 7).
    Chat {
        floor: FloorId,
        note: crate::chat::ChatNote,
    },
    /// The agent activity log (milestone 12).
    Activity {
        floor: FloorId,
        note: crate::activity::ActivityNote,
    },
    /// Project workflow file status, open, save, conflict, or save error (M24a).
    Workflow {
        floor: FloorId,
        note: crate::workflow::WorkflowNote,
    },
    /// AI jobs run by temps and the PRD AI store (M27).
    AiJob {
        floor: FloorId,
        note: crate::ai_job::AiJobNote,
    },
    /// Product Requirements Documents (M25).
    Prd {
        floor: FloorId,
        note: crate::prd::PrdNote,
    },
    /// Agent sleep & wake events (M23c).
    Sleep {
        floor: FloorId,
        note: SleepNote,
    },
    /// Orchestrator switch & worker/temp job handoff events (M23d).
    Handoff {
        floor: FloorId,
        note: crate::handoff::HandoffNote,
    },
    /// Recording and speech settings, models, levels and the meetings of a floor (milestone 10).
    Media(crate::media::MediaEvent),
    Error(String),
    /// A typed engine error (milestone 9): toast, details, drawer.
    Fault {
        floor: FloorId,
        fault: FaultView,
    },
    /// The engine thread panicked: red banner on every screen.
    EngineStopped(String),
    /// What the start-up recovery pass did (one line), shown once.
    Recovered {
        summary: String,
    },
}

/// One engine error as the UI shows it (mirrors `am_engine::ErrorView`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaultView {
    pub code: String,
    /// `error` (what was asked did not happen) or `warn` (the app carried on).
    pub is_error: bool,
    pub agent: Option<String>,
    pub text: String,
    pub time: String,
}

/// Steps of a clear, as the engine reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearStep {
    Summary,
    Reset,
    Brief,
    Done,
}

/// Tabs reopened at start.
#[derive(Debug, Default)]
pub struct Restored {
    /// One entry per remembered tab, in order.
    pub tabs: Vec<(PathBuf, Result<FloorId, String>)>,
    /// Folder of the tab that was in front.
    pub active: Option<PathBuf>,
}

/// App-wide lane, also available on a desktop with no active floor.
#[allow(
    dead_code,
    reason = "M28-U wires the Connections screen after the API freeze"
)]
pub trait BotBackend {
    fn bot_command(&mut self, command: BotCommand) -> Result<(), Busy>;
    fn bot_events(&mut self) -> Vec<BotEvent>;
}

pub trait Backend: BotBackend {
    /// Open a folder as a new floor. Fails when it cannot be opened (the same folder twice is
    /// refused by the UI before this is called). The floor's first state arrives as an event.
    fn open_floor(&mut self, path: PathBuf) -> Result<FloorId, String>;
    /// Stop the floor's agents (sessions stay resumable) and forget it.
    fn close_floor(&mut self, floor: FloorId);
    fn send(&mut self, floor: FloorId, cmd: EngineCommand);
    // ---- UI-only calls: the engine has no command for them (answered by this adapter).
    /// Keys typed into an agent's terminal.
    fn term_input(&mut self, floor: FloorId, agent: &str, bytes: Vec<u8>);
    fn term_resize(&mut self, floor: FloorId, agent: &str, cols: u16, rows: u16);
    /// Which agent's terminal the UI shows (the adapter streams that one).
    fn watch_terminal(&mut self, floor: FloorId, agent: Option<String>);
    /// A second terminal the UI shows at the same time: the popped-out window. The engine keeps
    /// owning the PTY; this only asks the adapter to stream that agent's screen too.
    fn watch_terminal_extra(&mut self, _floor: FloorId, _agent: Option<String>) {}
    /// Read `log.jsonl` (with `all`: the rotated files too); answered by `EngineEvent::LogFile`.
    fn read_log(&mut self, floor: FloorId, all: bool);
    /// Read `fleet.json`; answered by `EngineEvent::Fleet`.
    fn read_fleet(&mut self, floor: FloorId);
    fn provider_cmd(&mut self, cmd: ProviderCmd);
    /// Current provider settings and last check results.
    fn providers(&self) -> Vec<ProviderInfo>;
    /// Bring a floor's tab to the front: a floor opened in the background starts its sessions now.
    fn activate_floor(&mut self, floor: FloorId);
    /// Start a background-restored floor's sessions now without changing the saved front tab (M24b).
    fn start_floor(&mut self, _floor: FloorId) {}
    /// Drag a tab: the tab at index `from` moves to index `to` (the engine saves the order).
    fn move_floor(&mut self, from: usize, to: usize);
    /// Reopen the tabs the last run left open, in order, front floor first. The engine owns the
    /// tab state (`app.json`); a tab that cannot open is reported with its reason.
    fn restore_tabs(&mut self) -> Restored;
    /// Recently closed folders, newest first (at most 10).
    fn recently_closed(&self) -> Vec<PathBuf>;
    /// Non-blocking: everything that happened since the last call.
    fn poll(&mut self) -> Vec<EngineEvent>;
    fn recent_folders(&self) -> Vec<RecentFolder>;
    fn forget_folder(&mut self, path: &Path);
    fn provider_checks(&self) -> Vec<ProviderCheck>;
    /// The remembered provider/model of an AI-job picker (`app.json` extra `aiJobChoices`).
    fn ai_choice(&self, _use: crate::ai_job::AiUse) -> Option<(crate::model::Provider, String)> {
        None
    }
    fn save_ai_choice(
        &mut self,
        _use: crate::ai_job::AiUse,
        _provider: crate::model::Provider,
        _model: &str,
    ) {
    }
    /// F15.6 setting: mark an agent's folder trusted in Claude Code's config before it starts.
    fn trust_folders(&self) -> bool {
        true
    }
    fn set_trust_folders(&mut self, _on: bool) {}
    /// M16 setting: failed queue items stay marked Failed without pausing or blocking subsequent items.
    fn queue_continue_on_failure(&self) -> bool {
        false
    }
    fn set_queue_continue_on_failure(&mut self, _on: bool) {}
    /// M23c setting: keep background tabs asleep at app start (`app.json` `sleepBackgroundTabsOnStart`).
    fn sleep_background_tabs_on_start(&self) -> bool {
        true
    }
    fn set_sleep_background_tabs(&mut self, _on: bool) {}
    /// Skip-permissions values per provider and model (milestone 13; `app.json` `skipPermissions`).
    fn skip_settings(&self) -> crate::model::SkipSettings {
        Default::default()
    }
    /// Save one provider/model value at once; it applies at each agent's next start.
    fn set_skip_permission(
        &mut self,
        _provider: crate::model::Provider,
        _model: &str,
        _skip: bool,
    ) {
    }
    /// "Ignore limit" values per provider and model (board L1; `app.json` `ignoreLimit`).
    fn ignore_limit_settings(&self) -> crate::model::IgnoreLimitSettings {
        Default::default()
    }
    /// Save one provider/model value at once; it applies at the next start attempt.
    fn set_ignore_limit(&mut self, _provider: crate::model::Provider, _model: &str, _ignore: bool) {
    }
    /// The webhook listener and the port saved for it (machine wide; M8).
    fn listener(&self) -> (crate::automations::Listener, u16) {
        (
            crate::automations::Listener::Off,
            am_core::automation::DEFAULT_WEBHOOK_PORT,
        )
    }
    /// Save a new listener port; the listener restarts on it within a few seconds.
    fn set_webhook_port(&mut self, _port: u16) {}
    /// Activity tab opened (or "Load older"): the newest page of the agent's entries, or the page
    /// older than `before`; answered by `EngineEvent::Activity(Page)`. Marks the agent watched, so
    /// new entries follow as `ActivityNew` until [`Backend::activity_unwatch`] (plan-m12.md 2.10).
    fn activity_load(
        &mut self,
        _floor: FloorId,
        _agent: &str,
        _before: Option<u64>,
        _limit: usize,
    ) {
    }
    /// The tab closed: stop sending new entries for this agent.
    fn activity_unwatch(&mut self, _floor: FloorId, _agent: &str) {}
    /// "Search all history"; answered by `EngineEvent::Activity(Found)`.
    fn activity_search(
        &mut self,
        _floor: FloorId,
        _agent: &str,
        _query: crate::activity::ActivityQuery,
    ) {
    }
    /// The floor's `activityOn` setting.
    fn activity_set_on(&mut self, _floor: FloorId, _on: bool) {}
    /// Recording and speech: a request from the Meetings or the settings screen (plan-m10.md
    /// 2.13). The answer arrives as `EngineEvent::Media`. Default: not part of this build.
    fn media_cmd(&mut self, _floor: FloorId, _cmd: crate::media::MediaCmd) {}
    /// `false` when the engine was built without the `media` feature (F18.10c).
    fn media_available(&self) -> bool {
        false
    }
    /// Short label shown in the title bar (for example "demo data").
    fn mode_label(&self) -> Option<&'static str> {
        None
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }
}
