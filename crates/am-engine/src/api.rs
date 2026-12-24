//! Types the UI and the engine exchange: commands in, events out, plus view data.

use am_core::attachment::AttachmentRef;
use am_core::board::{AskOption, Card, CardPatch, Status};
use am_core::eventlog::LogEvent;
pub use am_core::lifecycle::StopReason;
pub use am_core::meeting::MeetingView;
use am_core::queue::{Delivery, MoveTo, QueueItem};
use am_core::registry::{AgentPatch, AgentRecord, AgentState, NewAgent};
use am_core::{FloorSettings, Message};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::provider::Provider;
use crate::provider_registry::ProviderSetting;
use std::collections::BTreeMap;

/// Tuning knobs. `Default` gives production values; tests shorten the times.
#[derive(Clone)]
pub struct EngineConfig {
    /// The `agent-monitor` binary that hooks call (`agent-monitor hook <event>`).
    pub hook_exe: PathBuf,
    /// Engine loop period.
    pub tick: Duration,
    /// File scans (outboxes, spawn requests, inboxes) run every this many ticks.
    pub scan_every: u32,
    /// Generic adapter: output quiet for this long means idle.
    pub quiet: Duration,
    /// Injected text waits until the user has not typed for this long.
    pub typing_guard: Duration,
    /// A Claude agent whose hooks never report is treated as generic after this long.
    pub telemetry_fallback: Duration,
    /// A `note` alone wakes its receiver after this long.
    pub note_wake_after: Duration,
    /// A wake that never starts a turn is given up after this long.
    pub wake_timeout: Duration,
    /// After Enter, a prompt must be proven submitted (hook, screen or acknowledgement file)
    /// within this long; then one retry; then the queue item fails and the queue pauses.
    pub submit_timeout: Duration,
    /// A start brief must be proven within this long; then one retry; then `brief unconfirmed`.
    pub brief_timeout: Duration,
    /// The meeting assistant (milestone 11): an update typed and no answer for this long is a stall.
    pub assist_no_answer: Duration,
    /// The meeting assistant is torn down after the stop when its turn ends, or after this long.
    pub assist_stop_wait: Duration,
    /// M27: an AI review (workflow, PRD, generation reviewer) is torn down after this long.
    pub ai_review_timeout: Duration,
    /// M27: the PRD writer of a generation is torn down after this long.
    pub ai_write_timeout: Duration,
    /// M27: a job's temp whose process ended without a `done` is torn down after this long.
    pub ai_job_exit_grace: Duration,
    /// M27: a `custom` agent's item that waited through a restart is typed after its terminal
    /// stayed blank this long (a CLI that prints nothing until it is typed to).
    pub blank_release: Duration,
    /// The meeting assistant: an update whose delivery failed (no proof in 2 x `submit_timeout`) may
    /// still be taken by the CLI late. Only after this long with no turn and no answer is it typed
    /// one more time (`assist_redeliver.rs`).
    pub assist_redeliver_wait: Duration,
    /// How long a login check result is trusted (default [`crate::provider_login::CACHE_TTL`]);
    /// a test makes it short to see what a later start does when the answer has expired.
    pub login_cache_ttl: Duration,
    /// Providers read from the screen: output quiet for this long (and no busy marker) is idle.
    pub screen_quiet: Duration,
    /// Per-provider settings (command, skip flag, default model, API-key opt-out). Normally read
    /// from the `providers` key of `app.json` by `Engine::start_with_state`.
    pub provider_settings: BTreeMap<String, ProviderSetting>,
    /// Skip-permissions setting per provider and model (F21). Normally read from the
    /// `skipPermissions` key of `app.json` by `Engine::start_with_state`; a missing pair is skip.
    pub skip_permissions: am_core::skipperm::SkipPermissions,
    /// "Ignore limit" per provider and model (board L1); default off.
    pub ignore_limit: am_core::ignorelimit::IgnoreLimit,
    /// Telemetry mode: an agent shown Active with no telemetry for this long and a quiet
    /// terminal is treated as interrupted (Esc, CLI failure: no `Stop` hook ran) and set Idle.
    pub interrupt_idle: Duration,
    /// Wait after pressing Cancel before accepting screen ready/quiet as turn end (M23a).
    pub cancel_settle: Duration,
    /// Screen output quiet window after Cancel to confirm turn end even without `Stop` hook (M23a).
    pub cancel_quiet: Duration,
    /// Max time to wait after Cancel before reporting `CancelFailed` (never double-presses, M23a).
    pub cancel_timeout: Duration,
    /// Non-blocking temp teardown: max time to wait across ticks for a temp process to exit
    /// before moving on to worktree/folder cleanup (AMN-68, review-m11 S4).
    pub teardown_exit_timeout: Duration,
    /// Non-blocking temp teardown: max time to retry deleting a temp's folder across ticks on
    /// transient file-lock errors before logging a warning and finishing (AMN-68, review-m11 S4).
    pub teardown_dir_timeout: Duration,
    /// Non-blocking ordinary stop: max time to wait across ticks for an agent process to exit
    /// before logging a timeout warning and continuing (M23b-B02).
    pub stop_exit_timeout: Duration,
    /// Duration of one `auto_sleep_minutes` unit (60s in production; shortened in tests, M23c).
    pub auto_sleep_minute_len: Duration,
    /// M23c (Decision 4): keep background tabs asleep at app start (default true).
    pub sleep_background_tabs_on_start: bool,
    /// M23d: max time (including queue wait) for optional pre-handoff summary (default 45s).
    pub handoff_summary_timeout: Duration,
    /// Start the CLI sessions of agents (false in tests that only check files).
    pub start_sessions: bool,
    /// Test only (H2f): the engine thread panics on the first loop turn after a floor is open, so the engine-stopped
    /// event can be checked.
    pub test_panic: bool,
    pub term_rows: u16,
    pub term_cols: u16,
    /// A clear waits this long for the agent to save its summary, then resets anyway.
    pub clear_summary_timeout: Duration,
    /// `memory.md` and `handoff.md` of every agent are trimmed this often (and at floor open).
    pub memory_check_every: Duration,
    /// M24a: how often the project root is scanned for workflow files (`AGENTS.md` / `CLAUDE.md`).
    pub workflow_scan_every: Duration,
    /// M25: how often `.agentmonitor/prds/index.json` is scanned for PRD changes.
    pub prd_scan_every: Duration,
    /// Extra or replacement providers by name (tests plug fakes in here).
    pub providers: Vec<Arc<dyn Provider>>,
    /// F15.6: before a Claude Code agent starts, mark its folder trusted in Claude's own config
    /// so no "Do you trust this folder?" dialog appears. A setting turns it off (default on).
    /// Other providers get the dialog answered on screen instead.
    pub trust_folders: bool,
    /// Claude Code's config file; `None` means `%USERPROFILE%\.claude.json`. Tests set a fixture.
    pub claude_config_path: Option<PathBuf>,
    /// The clock automations use (`None`: the PC's clock). Tests move it.
    pub clock: Option<crate::automations::Clock>,
    /// `app.json` for the automation settings and the secret names (`None`: the default path).
    pub app_json: Option<PathBuf>,
    /// Folder of the automation stores (`None`: next to `app.json`).
    pub automations_dir: Option<PathBuf>,
    /// The secret manager (`None`: Credential Manager and the default `app.json`).
    pub secrets: Option<std::sync::Arc<crate::secrets::Secrets>>,
    /// How often `<floor>/fleet.json` is refreshed (plan 3.9: every 3 seconds).
    pub fleet_every: Duration,
    /// Machine-wide `limits.json` path (`None` keeps limits in memory only for isolated tests).
    pub limits_path: Option<PathBuf>,
    /// Whether the engine automatically spawns background `/usage` polls on a timer.
    pub poll_limits: bool,
    /// M16: when true, failed queue items stay marked Failed without pausing or blocking
    /// subsequent queued items. Default false (pause-on-failure).
    pub queue_continue_on_failure: bool,
    /// The app wide recording and speech service (milestone 10). `None`: the engine makes one with
    /// the machine's own settings and model folder. Tests plug in a service with files and a fake
    /// speech backend.
    pub media: Option<crate::media::MediaHandle>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            hook_exe: crate::helper::hook_program(),
            tick: Duration::from_millis(50),
            scan_every: 5,
            quiet: Duration::from_secs(5),
            typing_guard: Duration::from_secs(2),
            telemetry_fallback: Duration::from_secs(30),
            note_wake_after: Duration::from_secs(30 * 60),
            wake_timeout: Duration::from_secs(60),
            submit_timeout: Duration::from_secs(8),
            brief_timeout: crate::brief::PROOF_TIMEOUT,
            assist_no_answer: Duration::from_secs(am_core::assist::NO_ANSWER_SECS as u64),
            assist_stop_wait: Duration::from_secs(30),
            ai_review_timeout: Duration::from_secs(15 * 60),
            ai_write_timeout: Duration::from_secs(20 * 60),
            ai_job_exit_grace: Duration::from_secs(10),
            blank_release: Duration::from_secs(60),
            assist_redeliver_wait: Duration::from_secs(30),
            login_cache_ttl: crate::provider_login::CACHE_TTL,
            screen_quiet: Duration::from_millis(1500),
            provider_settings: BTreeMap::new(),
            skip_permissions: Default::default(),
            ignore_limit: Default::default(),
            interrupt_idle: Duration::from_secs(60),
            cancel_settle: Duration::from_millis(300),
            cancel_quiet: Duration::from_millis(700),
            cancel_timeout: Duration::from_secs(10),
            teardown_exit_timeout: Duration::from_secs(3),
            teardown_dir_timeout: Duration::from_secs(2),
            stop_exit_timeout: Duration::from_secs(5),
            auto_sleep_minute_len: Duration::from_secs(60),
            sleep_background_tabs_on_start: true,
            handoff_summary_timeout: Duration::from_secs(45),
            start_sessions: true,
            test_panic: false,
            term_rows: 30,
            term_cols: 100,
            clear_summary_timeout: Duration::from_secs(180),
            memory_check_every: Duration::from_secs(60),
            workflow_scan_every: Duration::from_secs(5),
            prd_scan_every: Duration::from_secs(5),
            providers: vec![],
            trust_folders: true,
            claude_config_path: None,
            clock: None,
            app_json: None,
            automations_dir: None,
            secrets: None,
            fleet_every: Duration::from_secs(3),
            limits_path: None,
            poll_limits: false,
            queue_continue_on_failure: false,
            media: None,
        }
    }
}

/// A value that never shows in `Debug` output (secret values travel in commands).
/// It can be read from JSON (`SecretSave` from an authenticated client) but has no `Serialize`:
/// only `EngineEvent::WebhookSecret` writes its value out, on purpose (`reveal`).
#[derive(Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(transparent)]
pub struct Redacted(pub String);

/// Explicit one-time reveal of a webhook secret to the dialog that asked for it.
fn reveal<S: serde::Serializer>(v: &Redacted, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&v.0)
}

impl std::fmt::Debug for Redacted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// Id of one open floor (one tab). Assigned by the engine when the floor is opened.
pub type FloorId = String;

/// Why a floor could not be opened.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum OpenError {
    /// The folder is already open in this engine; bring that tab to the front.
    AlreadyOpen(FloorId),
    /// Another window or process holds the floor lock.
    Locked(String),
    /// More tabs than the limit.
    TooManyTabs(usize),
    Failed(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::AlreadyOpen(id) => write!(f, "this folder is already open (floor {id})"),
            OpenError::Locked(m) | OpenError::Failed(m) => write!(f, "{m}"),
            OpenError::TooManyTabs(n) => write!(f, "at most {n} tabs can be open"),
        }
    }
}

impl std::error::Error for OpenError {}

/// What the engine sends: an event and the floor it belongs to.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloorEvent {
    pub floor: FloorId,
    pub event: EngineEvent,
}

/// What a screen's "Retry" reads again.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RetryTarget {
    /// `tasks.json` and `board.md`: the board and the Ask me tab.
    Board,
    /// Missions, webhooks, secrets and waiting approvals.
    Automations,
    /// One agent's `memory.md`, `handoff.md` and archive.
    Memory(String),
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EngineCommand {
    /// Add or edit a mission (the user's screen; live at once, no approval step).
    MissionSave(crate::automations::MissionSave),
    MissionRemove(String),
    /// Deliver one run of the mission now; clears a pending mark.
    MissionRunNow(String),
    /// Skip a pending mission: nothing is delivered.
    MissionSkip(String),
    /// Save or replace a secret (the value is write-only).
    SecretSave {
        name: String,
        value: Redacted,
    },
    SecretDelete(String),
    /// Add or edit a webhook (the user's screen; live at once). A new one gets its secret.
    WebhookSave(crate::webhooks::WebhookSave),
    WebhookRemove(String),
    /// A new secret for the webhook; the old one gets `401` from now on.
    WebhookRotate(String),
    /// Ask for the secret to show; answered by `EngineEvent::WebhookSecret`, never logged.
    WebhookReveal(String),
    /// "Ask me first" or "No approval" for this folder's automations.
    SetAutomationApproval(am_core::appstate::ApprovalSetting),
    /// Send the automations view now (answered by `EngineEvent::Automations`).
    ReadAutomations,
    /// The "Retry" button of a screen whose data could not load (H6d): read the data again and
    /// send the screen's event; a failure is reported again as a fault.
    Retry(RetryTarget),
    CreateAgent(NewAgent),
    EditAgent {
        id: String,
        patch: AgentPatch,
    },
    ArchiveAgent(String),
    RestoreAgent(String),
    /// Delete an archived agent for good (record, `agents/<id>/`, runtime state). Refused for
    /// `lead` and for an agent that is not archived: fault `floor.agent_remove`.
    RemoveAgent(String),
    /// Stop and start again (continues the conversation when the provider can).
    RestartAgent(String),
    /// Manual recovery (M22.2): stop the agent, forget its saved session id and start a fresh
    /// session that resumes nothing. Ignored for unknown or archived agents.
    StartFreshAgent(String),
    /// Clear the agent's context, summary first: the agent is asked to update `handoff.md` and
    /// `memory.md`; after that turn (or `clear_summary_timeout`) the app stamps `handoff.md` if
    /// the agent did not touch it, trims memory, and resets the context. Same path for the UI and
    /// the orchestrator's `clear` agent request.
    ClearAgent(String),
    // ---- memory and skills (milestone 4) ----
    /// Read an agent's memory; answered by `EngineEvent::Memory`.
    ReadMemory(String),
    /// Trim now ("Compact" button): memory to the cap, handoff to 12 sections. Answered by
    /// `Memory` when something moved.
    CompactMemory(String),
    /// Read one raw archive file (name from `MemoryView::archive_files`); answered by `ArchiveText`.
    ReadArchive {
        agent: String,
        file: String,
    },
    // ---- the activity log (milestone 12) ----
    /// A page of an agent's activity entries older than `before` (newest when `None`), at most
    /// `limit` (0 = 500). Marks the agent as watched: `ActivityNew` follows. Answered by
    /// `EngineEvent::Activity`.
    ActivityLoad {
        agent: String,
        before: Option<u64>,
        limit: usize,
    },
    /// The tab closed: no more `ActivityNew` for this agent.
    ActivityUnwatch(String),
    /// Search every activity file of the agent, newest first (`limit` 0 = 500). Runs on a helper
    /// thread; answered by `EngineEvent::ActivityFound`.
    ActivitySearch {
        agent: String,
        text: String,
        kinds: Vec<am_core::activity::EntryKind>,
        failed_only: bool,
        limit: usize,
    },
    /// Floor setting `activityOn`.
    SetActivity(bool),
    /// Set the memory size cap in bytes for this floor (minimum 2048); trims every agent now.
    SetMemoryCap(u64),
    /// Floor setting `chatConfirmFloorPost`: ask before a chat post to the whole floor.
    SetChatConfirmFloor(bool),
    /// Answered by `EngineEvent::Skills`.
    ListSkills(String),
    /// Copy a skill folder (with `SKILL.md`) into the agent. `replace` overwrites one of the same
    /// name. Errors arrive as `EngineEvent::Error`.
    InstallSkill {
        agent: String,
        source: PathBuf,
        replace: bool,
    },
    RemoveSkill {
        agent: String,
        name: String,
    },
    /// Tear down a temp early (user action).
    StopTemp(String),
    SetTemps {
        enabled: bool,
        max: u32,
    },
    /// Default provider and model of the orchestrator (`leadProvider`, `leadModel`). Checked
    /// against the provider's model list (`ProviderInfo::models`): a bad value is refused with
    /// the error code `settings.lead_model` and nothing changes. Used when a floor creates its
    /// orchestrator and when the orchestrator is restarted (`RestartAgent("lead")`); a running
    /// orchestrator keeps its model. The saved values are `FloorView::settings.lead_provider`
    /// and `lead_model`.
    SetLeadModel {
        provider: String,
        model: String,
    },
    /// Start a held spawn request despite the switch or the cap. Key = `HeldRequest::key`.
    StartHeld(String),
    DiscardHeld(String),
    // ---- the shared chat (milestone 7) ----
    /// A post by the user. Empty `to`: the orchestrator; `["all"]`: the whole floor. With
    /// `in_reply_to` the post joins that thread; a reply to a card question answers the card
    /// (`chosen` are option indexes), a reply to a question with no card closes it.
    ChatPost {
        to: Vec<String>,
        text: String,
        attachments: Vec<AttachmentRef>,
        in_reply_to: Option<String>,
        chosen: Vec<usize>,
        /// Optional PRD target for PRD Development Mode prompt injection (M25).
        #[serde(default)]
        prd_id: Option<String>,
    },
    /// Dismiss a question that has no card.
    ChatClose {
        post: String,
    },
    /// Move a box's read marker up to this post id.
    ChatMarkRead {
        #[serde(rename = "box")]
        box_: am_core::chat::ChatBox,
        upto: String,
    },
    /// One page of a box, newest rows last; answered by `ChatEvent::Page`.
    ChatLoad {
        #[serde(rename = "box")]
        box_: am_core::chat::ChatBox,
        before: Option<String>,
        limit: usize,
    },
    /// A thread, oldest first; answered by `ChatEvent::Thread`.
    ChatLoadThread {
        thread: String,
    },
    /// The composer's Send and Steer (milestone 6). `delivery: Idle` puts the message at the end
    /// of the agent's queue (typed when idle); `Now` is a Steer (typed at once, ahead of the
    /// queue). Files and images are copied into the floor on a helper thread and the item is
    /// queued when every copy is done; a refusal or a failed copy queues nothing and arrives as
    /// `EngineEvent::Composer`. `text` may be empty when attachments are given.
    QueueAdd {
        agent: String,
        text: String,
        attachments: Vec<AttachmentRef>,
        delivery: Delivery,
        /// "Add to top": the new item goes to the front of the open items (Send only).
        top: bool,
        /// Optional PRD target for PRD Development Mode prompt injection (M25).
        #[serde(default)]
        prd_id: Option<String>,
    },
    /// Change the text and (when `attachments` is `Some`) the attachment list of the user's own
    /// queued prompt. The list is the full wanted list: a path that already belongs to the item
    /// stays, a new path is copied, a missing one is removed. A Steer cannot be edited.
    QueueEdit {
        agent: String,
        item: String,
        text: String,
        attachments: Option<Vec<AttachmentRef>>,
    },
    /// Cancel a queued (or failed) item. Cancelled agent messages go to `inbox\.cancelled\`.
    QueueCancel {
        agent: String,
        item: String,
    },
    QueueMove {
        agent: String,
        item: String,
        to: MoveTo,
    },
    /// Short form of `QueueAdd { delivery: Now, attachments: [] }`: a user prompt typed at once,
    /// also inside a running turn (plan 3.9).
    QueueSteer {
        agent: String,
        text: String,
    },
    /// Cancel the running turn of `agent` by sending the provider's cancel key once (M23a).
    CancelTurn(String),
    /// "Send again" for a cancelled prompt or message batch (M23a): for a user prompt, returns
    /// text & attachments to the composer and lifts `PauseKind::Cancelled`; for agent messages or
    /// non-user prompts, re-queues them and lifts `PauseKind::Cancelled`.
    ResendCancelled {
        agent: String,
        item: String,
    },
    /// Load persisted prompt history for `target` (agent id or `"chat"`, M14.2).
    PromptHistoryLoad(String),
    /// Check the login of a provider now (the "test login" button, skips the 10 minute cache).
    /// The answer arrives as `EngineEvent::LoginChecked`.
    TestLogin(String),
    /// Start a throwaway agent on this provider, check that its start brief is proven, remove it.
    /// The answer arrives as `EngineEvent::BriefTested`.
    TestBrief(String),
    /// Open the provider's own login command in a separate terminal window.
    LoginInTerminal {
        provider: String,
        command: String,
    },
    // ---- task board and questions (milestone 3) ----
    /// Add a card. The app assigns the ticket key (`BoardView` follows in an event).
    BoardCreate {
        title: String,
        status: Status,
        assignee: Option<String>,
        priority: Option<i64>,
        deps: Vec<String>,
        /// Optional parent PRD key (e.g. `"PRD-1"`), M25.
        #[serde(default)]
        prd: Option<String>,
    },
    /// Move a card to a column. The assignee is kept, also on `done`.
    BoardMove {
        card: String,
        to: Status,
    },
    /// M27: a drag and drop. Moves only when the card still has status `from` (else refused and
    /// nothing changes).
    BoardDrop {
        card: String,
        from: Status,
        to: Status,
    },
    BoardEdit {
        card: String,
        patch: CardPatch,
    },
    /// Change the key prefix for new cards (2 to 6 letters or digits, starting with a letter).
    /// Existing keys never change; the counter continues.
    SetKeyPrefix(String),
    /// Answer question `index` (position in the card's `humanQA`) from the Ask me tab. `chosen`
    /// are option indexes (from 0) for a question with options; `text` may then be empty.
    /// The answer is saved on the card and sent to the asking agent through its queue.
    AnswerAsk {
        card: String,
        index: usize,
        text: String,
        chosen: Vec<usize>,
    },
    /// [`EngineCommand::AnswerAsk`] that is refused when the question at `index` is no longer the
    /// one with this `asked_at` (an agent changed the card meanwhile).
    AnswerAskChecked {
        card: String,
        index: usize,
        text: String,
        chosen: Vec<usize>,
        asked_at: String,
    },
    /// Send again an answer that was saved on the card but could not be sent ("not sent").
    ResendAnswer {
        card: String,
        index: usize,
    },
    QueuePause(String),
    QueueResume(String),
    /// Try a failed item again (also resumes the queue).
    QueueRetry {
        agent: String,
        item: String,
    },
    /// Guardrails commands (milestone 5: budget, usage limits, circuit breaker, banner).
    Guard(GuardCommand),
    /// Ask for a full floor refresh now.
    Refresh,
    // ---- meeting recorder (milestone 10, plan-m10.md 2.13) ----
    /// Start a recording on this floor. One recording at a time for the whole app.
    MeetingStart {
        title: String,
        mode: MeetingMode,
        assist: Assist,
        /// The screen or window to record (video mode); `None` in audio mode.
        source: Option<SourceRef>,
        /// "Write notes with an agent" was ticked (the notes step is M10-B08).
        notes: bool,
        /// The assistant of this meeting (Realtime only): `None` takes the saved settings
        /// (`AssistSettings::resolve`); `Some(s)` uses `s` for this meeting and leaves the saved
        /// ones alone (mode `none` is "Live transcript only": no assistant).
        #[serde(default)]
        assistant: Option<am_core::assist::AssistSettings>,
    },
    /// Stop and save the running recording; transcription starts by itself.
    MeetingStop,
    /// Write silence on the microphone track (marked in the transcript).
    MeetingMute {
        on: bool,
    },
    /// Ask for the list of this floor's meetings (`MeetingEvent::List`).
    MeetingList,
    /// One meeting with its first page of the transcript and its notes (`MeetingEvent::Detail`).
    MeetingOpen {
        id: String,
    },
    /// A later page of the transcript, starting at this line.
    MeetingMore {
        id: String,
        from: usize,
    },
    /// Run the final pass again; `None` is the model of the settings.
    MeetingTranscribe {
        id: String,
        model: Option<String>,
    },
    /// Stop the running transcription (the meeting becomes `failed` at the transcribe step).
    MeetingStopStep {
        id: String,
    },
    /// Write the notes of a finished meeting (again): "Write notes" and "Write notes again".
    MeetingNotes {
        id: String,
    },
    /// Create the proposed card `index` of the meeting's notes on the board (once).
    MeetingCreateCard {
        id: String,
        index: usize,
    },
    /// Repair an `interrupted` recording and transcribe it.
    MeetingRepair {
        id: String,
    },
    MeetingDelete {
        id: String,
        what: DeleteWhat,
    },
    /// Ask for the displays, windows and devices (`MediaEvent::Sources`), the settings, the models
    /// and the graphics card.
    MediaSources,
    MediaSet(Box<MediaSettings>),
    // ---- meeting assist, Realtime (milestone 11, plan-m11.md 2.14) ----
    /// Pin, dismiss or restore one suggestion of the running (or a past) meeting; appends a `mark`
    /// line to `suggestions.jsonl` and answers with `AssistEvent::Marked`.
    AssistMark {
        meeting: String,
        seq: u32,
        state: MarkState,
    },
    /// Dismiss every suggestion that is shown ("Clear all").
    AssistClear {
        meeting: String,
    },
    /// The "Ask the assistant" box: a normal user item in the assistant's queue; the reply comes
    /// back as a suggestion of kind `answer`.
    AssistAsk {
        meeting: String,
        text: String,
    },
    /// "Pause suggestions" and "Resume": the updates stop or go on; the live text goes on.
    AssistPause {
        on: bool,
    },
    /// "Start again" after a stall: a new assistant with a fresh brief.
    AssistRestart,
    ModelDownload {
        name: String,
    },
    ModelCancel,
    ModelDelete {
        name: String,
    },
    /// "Use a file I already have".
    ModelUseFile {
        path: PathBuf,
    },
    /// The level test of the settings screen: both meters, nothing is written.
    MediaTest {
        on: bool,
    },
    /// Voice input (M10-B09): record the microphone for the composer draft `target`.
    VoiceStart {
        target: String,
    },
    /// Stop recording and transcribe (key up, second click, focus lost).
    VoiceStop,
    /// Esc: throw the recording away.
    VoiceCancel,
    /// M24a: project workflow file (AGENTS.md / CLAUDE.md).
    WorkflowStatus,
    WorkflowDismissFlag {
        dismissed: bool,
    },
    WorkflowOpen {
        target: am_core::workflow::WorkflowTarget,
    },
    WorkflowSave(Box<WorkflowSaveRequest>),
    WorkflowDriftPreview {
        target: WorkflowTarget,
        revision: WorkflowRevision,
    },
    WorkflowResolve(Box<WorkflowResolveRequest>),
    /// Answer with `WorkflowEvent::Review`: the last saved workflow report (restored after a restart).
    WorkflowReviewLast,
    /// M27: start an AI job (workflow review, PRD review, PRD generation) in a new temp.
    AiJobStart(Box<AiJobRequest>),
    AiJobCancel {
        job: String,
    },
    /// Answer with `EngineEvent::AiJobList`: running jobs, and the interrupted ones after a restart.
    AiJobList,
    /// Answer with `PrdAiEvent::ReviewHistory` (newest 10 reports of this PRD).
    PrdReviewHistory {
        id: String,
    },
    /// Answer with `PrdAiEvent::ReviewText`.
    PrdReviewOpen {
        id: String,
        name: String,
    },
    /// Answer with `PrdAiEvent::Drafts`.
    PrdDraftList,
    /// Turn a draft into the next PRD (answer: `PrdAiEvent::DraftAccepted` or `Refused`).
    PrdDraftAccept {
        draft: String,
        title: String,
        owner: String,
        milestone: String,
        text: String,
    },
    PrdDraftDiscard {
        draft: String,
    },
    /// M25: PRD Creator/Editor and per-agent composer PRD preferences.
    PrdTemplateList {
        request_id: u64,
    },
    PrdTemplateOpen {
        request_id: u64,
        id: String,
    },
    PrdTemplatePreview {
        request_id: u64,
        text: String,
    },
    PrdTemplateSave {
        request_id: u64,
        id: Option<String>,
        expected_revision: Option<String>,
        name: String,
        text: String,
    },
    PrdTemplateRename {
        request_id: u64,
        id: String,
        expected_revision: String,
        name: String,
    },
    PrdTemplateDelete {
        request_id: u64,
        id: String,
        expected_revision: String,
    },
    PrdCreateCustom {
        request_id: u64,
        template_id: String,
        expected_revision: String,
        title: String,
        owner: String,
        target_milestone: String,
    },
    PrdDuplicate {
        request_id: u64,
        id: String,
        expect_hash: String,
        expected_revision: String,
    },
    PrdAssetImport {
        request_id: u64,
        id: String,
        sources: Vec<std::path::PathBuf>,
    },
    PrdAssetList {
        request_id: u64,
        id: String,
    },
    PrdAssetRead {
        request_id: u64,
        id: String,
        key: String,
        size: PrdAssetSize,
    },
    PrdAssetRenameAlt {
        request_id: u64,
        id: String,
        key: String,
        revision: String,
        alt: String,
    },
    PrdAssetDelete {
        request_id: u64,
        id: String,
        key: String,
        revision: String,
    },
    PrdList,
    PrdCreate {
        title: String,
        owner: String,
        target_milestone: String,
        from_template: bool,
    },
    PrdOpen {
        id: String,
    },
    PrdSave(Box<PrdSaveRequest>),
    PrdUpdateMeta {
        id: String,
        title: Option<String>,
        status: Option<am_core::prd::PrdStatus>,
        owner: Option<String>,
        target_milestone: Option<String>,
    },
    PrdDelete {
        id: String,
    },
    PrdSetComposerPref {
        target: String,
        mode: am_core::prd::ComposerPrdMode,
        prd_id: Option<String>,
    },
    /// M23c: put an awake permanent agent to sleep manually.
    SleepAgent {
        id: String,
        #[serde(default)]
        force_non_resumable: bool,
    },
    /// M23c: wake a sleeping or stopped agent manually.
    WakeAgent(String),
    /// M23c: wake every sleeping or background-deferred permanent agent on this floor.
    StartAllAgents,
    /// M23c: set orchestrator auto-sleep idle window in minutes (`0` = Off).
    SetAutoSleep(u32),
    /// M23c: set whether background tabs stay asleep at app start (`app.json`).
    SetSleepBackgroundTabs(bool),
    /// M23d: switch orchestrator (`lead`) to another `(provider, model)` keeping id `lead`.
    HandoffLead {
        provider: String,
        model: String,
        #[serde(default)]
        note: String,
        #[serde(default)]
        summarize: bool,
    },
    /// M23d: hand off a worker's or running temp's job to an existing or new agent.
    HandoffWorker {
        source: String,
        target: HandoffTarget,
        #[serde(default = "default_true")]
        carry_queue: bool,
        #[serde(default = "default_true")]
        carry_cards: bool,
        #[serde(default)]
        summarize: bool,
        #[serde(default)]
        note: String,
    },
    /// M23d: preview eligible items, open cards/asks, missions/webhooks, and candidates.
    HandoffPreview(String),
    /// M23d: clear `handed_off_to` after user confirmation and start the agent again.
    ClearHandedOffAndStart(String),
    Shutdown,
}

/// One engine error for the user (milestone 9, plan-m9.md 2.2). Plain data.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorView {
    /// `<area>.<what>`, from `am_core::errcode::CODES`.
    pub code: String,
    pub severity: am_core::errcode::Severity,
    /// The agent it concerns, when there is one.
    pub agent: Option<String>,
    /// What failed and for whom, in plain words.
    pub text: String,
    /// ISO 8601, UTC.
    pub time: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EngineEvent {
    /// Full floor state; sent when anything in it changes.
    Floor(Box<FloorView>),
    /// Guardrail state of the floor (budgets, usage limits, breaker, orchestrator banner).
    Guard(Box<GuardView>),
    /// The terminal of this agent has new output (coalesced, at most about 20 a second).
    Terminal {
        agent: String,
    },
    /// A message was delivered.
    Message(Message),
    /// One entry of an agent's message list was added or changed (the engine owns the index;
    /// read the full list with `Engine::messages`).
    MessageUpdate(MessageRecord),
    /// Result of `TestLogin` or of the check before an agent start.
    LoginChecked(LoginResult),
    /// Result of `TestBrief`.
    BriefTested(BriefTestResult),
    /// An agent's queue changed (full list, in delivery order).
    Queue(QueueView),
    /// Persisted prompt history for `target` (agent id or `"chat"`, M14.2).
    PromptHistory {
        target: String,
        entries: Vec<String>,
    },
    /// Result of a composer command that is not a queue change (milestone 6).
    Composer(ComposerEvent),
    /// The shared chat changed (milestone 7).
    Chat(ChatEvent),
    /// Missions, webhooks, secret names and waiting approvals (milestone 8); sent when any changes.
    Automations(Box<crate::automations::AutomationsEvent>),
    /// The answer to `WebhookReveal`. The UI keeps it only while the dialog is open.
    WebhookSecret {
        id: String,
        #[serde(serialize_with = "reveal")]
        value: Redacted,
    },
    /// The task board changed (full state, with every question). Sent at floor open, when
    /// `tasks.json` changes on disk, after the user's commands, and on `Refresh`.
    Board(Box<BoardView>),
    /// A new open question appeared on a card (also inside the next `Board` event).
    AskNew(AskView),
    /// `board.md` content changed or an edit of it was reverted.
    Plan(PlanView),
    /// An agent's memory view (memory.md, Rules part, handoff sections, archive index). Sent for
    /// `ReadMemory`, after a trim moved something, and after the cap changed.
    Memory(Box<MemoryEvent>),
    /// Text of one raw archive file, the answer to `ReadArchive`.
    ArchiveText(ArchiveText),
    /// An agent's installed skills; sent for `ListSkills` and after install or remove.
    Skills(SkillsView),
    /// Where a clear is: sent at every stage change (M4-R3), so the UI does not guess from the
    /// queue.
    Clear(ClearEvent),
    Log(LogEvent),
    /// Answer to `ActivityLoad`.
    Activity {
        agent: String,
        page: ActivityPage,
    },
    /// Answer to `ActivitySearch`: matches newest first, at most the limit; `more` when cut.
    ActivityFound {
        agent: String,
        query: String,
        entries: Vec<am_core::activity::Entry>,
        more: bool,
    },
    /// New or changed activity entries of an agent whose Activity tab is open (milestone 12).
    ActivityNew {
        agent: String,
        entries: Vec<am_core::activity::Entry>,
    },
    /// An error as text. Kept for the UI of milestones 1 to 8; the same failure also arrives as
    /// [`EngineEvent::Fault`] with its code. Remove this variant after M9-F03.
    Error(String),
    /// An engine error with a code, a severity and the agent (milestone 9).
    Fault(ErrorView),
    /// The engine thread stopped on a panic: the first line of the message. The app must be
    /// restarted (milestone 9).
    EngineStopped(String),
    /// The pass after a crash or a kill did something; sent once when a floor opens (milestone 9).
    /// `summary()` is the one line to show; the steps are also `recovery` lines in `log.jsonl`.
    Recovered(crate::recovery::RecoveryReport),
    /// News of the meetings of this floor (milestone 10).
    Meeting(MeetingEvent),
    /// App wide recording and speech news; always sent with an empty floor id (milestone 10).
    Media(MediaEvent),
    /// The assistant of a Realtime meeting (milestone 11); with the id of the floor of the meeting.
    Assist(AssistEvent),
    /// Voice input news, with the floor id of the composer that asked.
    Voice(VoiceEvent),
    /// M24a: workflow file status, open, save, conflict, or save error.
    Workflow(WorkflowEvent),
    /// M27: phase of an AI job (workflow review, PRD review, PRD generation).
    AiJob(Box<AiJobEvent>),
    /// M27: answer to `AiJobList`.
    AiJobList(Vec<AiJobEvent>),
    /// M27: PRD review history, report text, AI drafts, accepted or discarded drafts.
    PrdAi(Box<PrdAiEvent>),
    /// M25: PRD list, open, save, conflict, delete, or error events.
    Prd(PrdEvent),
    /// M23c: agent sleep, wake, confirmation, or refusal events.
    Sleep(SleepEvent),
    /// M23d: orchestrator switch & worker/temp handoff events.
    Handoff(HandoffEvent),
    /// The engine loop ended.
    Closed,
}

/// Target of a worker/temp handoff (`M23d-B01`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)]
pub enum HandoffTarget {
    Existing(String),
    New(NewAgent),
}

/// Mission or webhook still targeting a handoff source (`M23d.3g`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffAutomationRef {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub enabled: bool,
}

/// Candidate existing target for a worker/temp handoff.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffTargetCandidate {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub model: String,
    pub sleeping: bool,
    pub running: bool,
}

/// Preview summary returned for `EngineCommand::HandoffPreview` (`M23d.3g`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffPreviewView {
    pub source: String,
    pub source_name: String,
    pub is_temp: bool,
    pub sleeping: bool,
    pub paused: bool,
    pub tearing_down: bool,
    pub eligible_queue_count: usize,
    pub eligible_inbox_count: usize,
    pub open_cards_count: usize,
    pub open_asks_count: usize,
    pub automations: Vec<HandoffAutomationRef>,
    pub candidates: Vec<HandoffTargetCandidate>,
    pub refusal: Option<String>,
}

/// Handoff notifications emitted by the engine (`M23d-B01`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)]
pub enum HandoffEvent {
    Started {
        kind: String,
        source: String,
        target: String,
    },
    Done {
        kind: String,
        source: String,
        target: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary_note: Option<String>,
    },
    Failed {
        kind: String,
        source: String,
        reason: String,
    },
    OpenLeadModal,
    Preview(HandoffPreviewView),
}

/// Sleep & wake notifications emitted by the engine (M23c).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SleepEvent {
    /// Agent entered sleep (`by` is `"auto"` or `"user"`).
    Slept { agent: String, by: String },
    /// Manual sleep on a non-resumable agent requires confirmation before losing CLI chat history.
    NeedsConfirm { agent: String, provider: String },
    /// Manual sleep or wake was refused.
    Refused { agent: String, reason: String },
    /// Sleeping or background-deferred agent started waking (`by` names the trigger).
    Woken { agent: String, by: String },
    /// Wake failed; engine will not auto-retry in a loop.
    WakeFailed { agent: String, reason: String },
    /// Result of `StartAllAgents`.
    StartedAll { woken: Vec<String> },
    /// Updated machine-wide `sleepBackgroundTabsOnStart` preference.
    BackgroundTabsSetting { enabled: bool },
}

/// Steps of a clear (plan 3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClearStage {
    /// Waiting for the agent to write its summary.
    Summary,
    /// The summary step is over; the reset is queued or being typed.
    Reset,
    /// The reset is confirmed; the new start brief is going in.
    Brief,
    /// Finished.
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearEvent {
    pub agent: String,
    pub stage: ClearStage,
    /// Result of the summary step once known: `summary saved`, `summary timed out`, ...
    pub result: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEvent {
    pub agent: String,
    pub view: am_core::memory::MemoryView,
}

/// A page of the Activity tab (milestone 12, plan-m12 2.10).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityPage {
    /// Oldest first.
    pub entries: Vec<am_core::activity::Entry>,
    /// Older entries exist (more files or more lines).
    pub has_older: bool,
    /// The provider reports no tool calls: the tab says "Partial".
    pub partial: bool,
    /// The `activityOn` setting.
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveText {
    pub agent: String,
    pub file: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillsView {
    pub agent: String,
    /// `Verified` for Claude Code (`.claude\skills`); `Unverified` for the other providers, whose
    /// skill folder is not confirmed: the skill is stored but the CLI may not read it.
    pub support: am_core::skills::SkillSupport,
    pub skills: Vec<am_core::skills::Skill>,
    /// The skills folder inside the agent folder (empty: this provider has none).
    pub dir: String,
    /// Install is on. Off when the CLI is known not to load skills from the agent folder; the
    /// reason is in `note`. Skills already copied stay listed and can be removed.
    pub install_allowed: bool,
    /// What was found, with the CLI version and the date, or why it could not be checked.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentView {
    pub record: AgentRecord,
    pub state: AgentState,
    /// The CLI exited because the session to resume does not exist and the engine did not
    /// recover it by itself; the user can choose "Start fresh" (M22.2).
    #[serde(default)]
    pub session_missing: bool,
    /// A CLI process is running for this agent.
    pub running: bool,
    pub last_tool: Option<String>,
    pub tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub context_pct: Option<f64>,
    /// Model id the CLI reported.
    pub model_seen: Option<String>,
    /// The model the CLI really runs, as the CLI names it (`Sonnet 5.5`, `Gemini 4 Argon
    /// (Medium)`); `None` when nothing was found (`model_source` is then `Unknown`). Shown next
    /// to the configured model `record.model`.
    pub model_detected: Option<String>,
    pub model_source: crate::model_detect::ModelSource,
    /// `model_detected` is not the configured `record.model`.
    pub model_differs: bool,
    /// ISO time of the last state change to idle or active.
    pub last_active: Option<String>,
    /// Messages waiting in the inbox.
    pub inbox_backlog: usize,
    /// Why not running, when the start failed.
    pub start_error: Option<String>,
    /// Items waiting in the agent's queue (queued, being delivered or failed).
    pub queue_len: usize,
    /// Open `ItemState::Failed` items in the agent's queue (M16).
    pub queue_failed: usize,
    pub queue_paused: bool,
    /// Every reason the queue types nothing (plan 3.9); the strongest is the chip.
    pub pause_reasons: Vec<am_core::queue::PauseReason>,
    /// The start brief got no proof after the retry (`brief unconfirmed`).
    pub brief_unconfirmed: bool,
    /// Why the agent was not started: the login check said "not logged in".
    pub not_logged_in: Option<String>,
    /// The login check is running before the first start.
    pub login_checking: bool,
    /// Resolved now: the agent's override, else the provider/model setting (F21.3).
    pub skip_effective: bool,
    /// Where `skip_effective` came from: the agent's own override or the provider setting.
    pub skip_from_agent: bool,
    /// The value the running process was started with; `None` when no process runs.
    pub skip_launched: Option<bool>,
    /// True while a user CancelTurn request is waiting for the turn to stop (M23a).
    #[serde(default)]
    pub cancelling: bool,
    /// True while the agent's process is stopping asynchronously across ticks (M23b-B02).
    #[serde(default)]
    pub stopping: bool,
    /// Unified reason why a non-archived agent is not currently running (M23b-B03).
    #[serde(default)]
    pub stop_reason: Option<StopReason>,
    /// ISO timestamp when the agent was put to sleep, if sleeping (M23c).
    #[serde(default)]
    pub sleep_at: Option<String>,
    /// Reason a wake attempt failed (cleared on manual retry/user prompt, M23c).
    #[serde(default)]
    pub wake_failed: Option<String>,
    /// Target agent id if this agent's job was handed off (M23d).
    #[serde(default)]
    pub handed_off_to: Option<String>,
    /// ISO timestamp when this agent's job was handed off (M23d).
    #[serde(default)]
    pub handed_off_at: Option<String>,
    /// Source agent id this agent received a handoff from (M23d).
    #[serde(default)]
    pub handed_off_from: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginStatus {
    LoggedIn,
    NotLoggedIn,
    Unknown,
    NotRequired,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BriefTestResult {
    pub provider: String,
    pub ok: bool,
    /// Proof used, time taken, or why it failed.
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResult {
    pub provider: String,
    pub status: LoginStatus,
    /// The CLI's own words (why not logged in, why unknown).
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItemView {
    pub item: QueueItem,
    /// One line for lists.
    pub preview: String,
    /// 1-based place among the open items; 0 for finished items.
    pub position: usize,
}

/// Answers of the composer that the queue view does not carry (milestone 6, plan 3.10).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ComposerEvent {
    /// Nothing was queued: a limit, a missing path or a Steer refusal. `reason` is the text to
    /// show in the composer; `steer` says whether it was a Steer.
    Refused {
        agent: String,
        reason: String,
        steer: bool,
    },
    /// Copying an attachment failed; nothing is queued and no partial copy is left.
    CopyFailed { agent: String, reason: String },
    /// The message is in the queue (`item` is its queue item id).
    Queued {
        agent: String,
        item: String,
        steer: bool,
        attachments: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wake_note: Option<String>,
    },
    /// An edit was saved.
    Edited { agent: String, item: String },
    /// A Steer could not be typed (not within 60 seconds, or no proof). The text is given back
    /// so the composer can put it into the box again; the queue is not paused.
    SteerFailed {
        agent: String,
        item: String,
        text: String,
        reason: String,
    },
    /// A running turn was cancelled via `CancelTurn` (M23a).
    TurnCancelled {
        agent: String,
        item: Option<String>,
        can_resend: bool,
        /// Text of the cancelled user prompt, if any.
        text: Option<String>,
        /// Still-present attachments of the cancelled user prompt, if any.
        #[serde(default)]
        attachments: Vec<am_core::attachment::Attachment>,
        input_warning: Option<String>,
    },
    /// Answer to `ResendCancelled` for a cancelled user prompt: put text & attachments back in
    /// the composer box to edit before sending (M23a section 11 answer 1).
    PromptRestored {
        agent: String,
        item: String,
        text: String,
        #[serde(default)]
        attachments: Vec<am_core::attachment::Attachment>,
    },
    /// `CancelTurn` was refused before sending any key (agent idle, permission prompt, modal,
    /// unverified provider, brief/clear/meeting turn, or already cancelling).
    CancelRefused { agent: String, reason: String },
    /// `CancelTurn` sent the key once, but the turn did not stop within `cancel_timeout`.
    CancelFailed { agent: String, reason: String },
}

/// Why a Steer waits (shown in the composer; the engine keeps trying for 60 seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteerHold {
    PermissionPrompt,
    /// The user typed in the agent's terminal less than 2 seconds ago.
    Typing,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueView {
    pub agent: String,
    pub paused: bool,
    /// Why the queue is paused when the app paused it (a failed delivery).
    pub pause_reason: Option<String>,
    /// All pause reasons (`pauseReasons[]` of `queue.json`), independent of each other.
    pub pause_reasons: Vec<am_core::queue::PauseReason>,
    /// Open items first, in delivery order, then recent finished items.
    pub items: Vec<QueueItemView>,
    /// Set while a waiting Steer is held back (milestone 6).
    pub steer_hold: Option<SteerHold>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeldReason {
    TempsOff,
    CapReached,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldRequest {
    /// Absolute path of the request file; use it as the key in commands.
    pub key: String,
    pub objective: String,
    /// Agent that asked (`lead` for the root `spawn-requests` folder).
    pub from: String,
    pub isolate: bool,
    pub requested: String,
    pub reason: HeldReason,
}

fn default_auto_sleep_minutes() -> u32 {
    am_core::sleep::DEFAULT_AUTO_SLEEP_MINUTES
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloorView {
    pub project: PathBuf,
    pub agents: Vec<AgentView>,
    pub held: Vec<HeldRequest>,
    pub settings: FloorSettings,
    pub running_temps: usize,
    /// Unread numbers of the chat, so a background tab's badge is right.
    pub chat_unread: ChatUnread,
    /// The recording or step of this floor that is running now (milestone 10): drives the
    /// recording bar and the tab mark. `None` when no meeting is active on this floor.
    pub meeting: Option<MeetingView>,
    /// M24a: compact workflow flag and reach summary (drives background tab marks and floor header).
    #[serde(default)]
    pub workflow: WorkflowSummary,
    /// M25: compact PRD summaries + persisted composer PRD preferences (no Markdown bodies).
    #[serde(default)]
    pub prds: PrdSummaryList,
    /// M23c: orchestrator auto-sleep idle window in minutes (`0` = Off).
    #[serde(default = "default_auto_sleep_minutes")]
    pub auto_sleep_minutes: u32,
    /// M23c (Decision 4): keep background tabs asleep at app start.
    #[serde(default = "default_true")]
    pub sleep_background_tabs_on_start: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeliveryStatus {
    /// In the inbox, a wake is pending or in flight.
    WakePending,
    /// A `note` in the inbox: rides the next wake or the 30 minute timer.
    Batched,
    /// Printed to the agent and filed in `.done`.
    Handled,
    /// Sent by the agent (outbox `.sent`).
    Sent,
    /// The user cancelled it in the queue (`inbox\.cancelled`).
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRecord {
    /// Whose list this entry belongs to (the receiver, or the sender for `Sent`).
    pub agent: String,
    pub message: Message,
    pub status: DeliveryStatus,
}

// ---- task board and questions (milestone 3) -------------------------------------------------

/// How an answer travels to the asking agent (it is a message in that agent's queue).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AnswerDelivery {
    /// Saved on the card; the message is waiting in the agent's inbox or queue.
    Queued,
    /// Printed to the agent (it is in `inbox\.done`).
    Delivered,
    /// The user cancelled the queued message.
    Cancelled,
    /// The queue item failed; the reason from the queue.
    Failed(String),
}

/// One question for the user. `card` and `index` identify it in commands.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskView {
    pub card: String,
    pub card_title: String,
    pub card_status: Status,
    /// Position in the card's `humanQA`.
    pub index: usize,
    /// The agent whose tab the ask shows on and who gets the answer: the entry's `from`, else
    /// the card's assignee, else `lead`; `lead` also when that agent is gone or archived.
    pub agent: String,
    /// The `from` field as written (None for a floor wide ask).
    pub from: Option<String>,
    /// The ask, markdown.
    pub q: String,
    pub options: Vec<AskOption>,
    pub recommended: Option<usize>,
    pub multi: bool,
    pub asked_at: Option<String>,
    pub answer: Option<String>,
    pub answered_at: Option<String>,
    pub chosen: Vec<usize>,
    /// `card` for a question on a card; `chat` for a question with no card (`card` and `index`
    /// are then empty).
    pub source: AskSource,
    /// Id of the question's post in the chat (set for a chat question and for a card question
    /// the chat already shows).
    pub post: Option<String>,
    /// Only for an answered question.
    pub delivery: Option<AnswerDelivery>,
    /// How the delivery was proven (`hook`, `screen`, `ack`) once it was; None while queued.
    pub proof: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AskSource {
    Card,
    Chat,
}

// ---- the shared chat (milestone 7, plan-m7.md 2.11) -----------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatUnread {
    pub you: usize,
    pub reports: usize,
}

/// Where one recipient's copy of a user post stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PostDeliveryState {
    Queued,
    Delivered,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostDelivery {
    pub agent: String,
    pub name: String,
    pub state: PostDeliveryState,
    pub reason: Option<String>,
}

/// The card question a post stands for, with what the buttons need.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskRefView {
    pub card: String,
    pub index: usize,
    pub options: Vec<AskOption>,
    pub recommended: Option<usize>,
    pub multi: bool,
}

/// State of a question post.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuestionState {
    Open,
    /// Answered (on the card or in the thread).
    Answered,
    /// Closed with no answer ("Dismiss").
    Dismissed,
    /// A card question the card no longer has.
    CardRemoved,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostView {
    pub post: am_core::chat::Post,
    pub in_you: bool,
    pub in_reports: bool,
    /// Replies of the thread this post starts.
    pub replies: usize,
    /// Not written by the user and newer than the box's read marker (a first post also counts
    /// unread replies of its thread through `unread_replies`).
    pub unread: bool,
    pub unread_replies: usize,
    /// `None` for a post that is not a question.
    pub question: Option<QuestionState>,
    pub ask: Option<AskRefView>,
    pub deliveries: Vec<PostDelivery>,
    /// The chat's copies of the attachments were removed (30 days).
    pub expired: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
// A page of posts is the common event; boxing it would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum ChatEvent {
    Page {
        #[serde(rename = "box")]
        box_: am_core::chat::ChatBox,
        posts: Vec<PostView>,
        has_older: bool,
    },
    Thread {
        thread: String,
        posts: Vec<PostView>,
    },
    /// A new or changed post.
    Post(PostView),
    Unread(ChatUnread),
    /// A post was refused (nothing written, nothing delivered).
    Refused {
        reason: String,
    },
    CopyFailed {
        reason: String,
    },
}

impl AskView {
    pub fn is_open(&self) -> bool {
        self.answer.as_deref().is_none_or(|a| a.trim().is_empty())
    }
}

mod ai_job;
mod assist;
mod board_guard;
mod media;
mod prd;
mod workflow;
pub use ai_job::*;
pub use assist::*;
pub use board_guard::*;
pub use media::*;
pub use prd::*;
pub use workflow::*;
