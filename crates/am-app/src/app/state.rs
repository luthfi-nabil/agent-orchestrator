//! Screen, message and state types of the app (moved out of `app.rs`, M9-F01).

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Agents,
    Messages,
    /// The shared chat (milestone 7).
    Chat,
    Guardrails,
    /// Providers settings (S12, app-wide).
    Providers,
    /// Agent detail (S4) for one agent id.
    Detail(String),
    /// Task board (S5), plan (S13) and questions for the user (S6), milestone 3.
    Board,
    Plan,
    /// Product Requirements Documents creator & editor (M25).
    Prds,
    /// Project workflow file creator & editor (M24a).
    Workflow,
    Ask,
    /// Event log (S9, milestone 5).
    EventLog,
    /// Fleet status (S14, milestone 5).
    Fleet,
    /// Missions and webhooks of this folder (S10, milestone 8).
    Automations,
    /// Secrets and the webhook listener, shared by every folder (S11, milestone 8).
    Connections,
    Bots,
    /// Meetings of this folder and the start dialog (milestone 10).
    Meetings,
    /// Recording and speech settings, shared by every folder (milestone 10).
    Media,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Active,
    Idle,
    Archived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Terminal,
    Messages,
    Queue,
    /// Timeline of what the agent did (milestone 12).
    Activity,
    Memory,
    Skills,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneKind {
    List,
    Terminal,
}

/// The terminal in its own window. The engine still owns the PTY; the window only views the
/// screen the adapter streams and types into it.
#[derive(Debug, Clone)]
pub struct PopOut {
    pub win: iced::window::Id,
    /// The floor the agent belongs to; the window closes when another tab comes to the front.
    pub floor: FloorId,
    pub agent: String,
    pub grid: (u16, u16),
    pub focused: bool,
    /// False while the window is opened hidden, waiting for its handle so the "hide from screen
    /// sharing" switch can be applied before anything shows (S12). True once it is shown.
    pub shown: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgDir {
    All,
    Inbox,
    Sent,
}

#[derive(Debug, Clone)]
pub enum FormMsg {
    Name(String),
    Id(String),
    Cwd(String),
    Browse,
    Picked(Option<PathBuf>),
    Provider(Provider),
    Model(String),
    Role(String),
    Goal(text_editor::Action),
    Permission(PermissionMode),
    /// `None` = "Use provider setting" (milestone 13).
    SkipOverride(Option<bool>),
    StartNow(bool),
    Submit,
    /// Restart dialog after Save: back to the form, nothing saved.
    ConfirmBack,
    /// Restart dialog: save, restart at the next start.
    ConfirmLater,
    /// Restart dialog: save, then restart now.
    ConfirmRestart,
    ArchiveAgent,
    /// "Check again" in the provider picker.
    Recheck,
    /// "Log in…" for a provider that is not logged in.
    LoginTerminal(Provider),
    /// "Settings ↗": close the form and open the Providers screen.
    OpenProviders,
}

/// Fields of the Providers screen's launch settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvField {
    Command,
    Flag,
    Model,
    ModelArgs,
    ExtraArgs,
    LoginCommand,
    /// "join" or "interrupt" (plan 3.10, During a turn).
    MidTurn,
    SendKey,
    /// Key sent once to cancel a running turn (M23a).
    CancelKey,
    /// Skills folder inside the agent folder (M9-F06).
    SkillsDir,
}

/// Which multi-line environment editor on the Providers screen changed (M15-F03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvEnvKind {
    Cli,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueOp {
    Move(MoveTo),
    Cancel,
    Retry,
}

/// The "New card" dialog.
#[derive(Debug, Clone)]
pub struct NewCardState {
    pub title: String,
    /// `board::UNASSIGNED` or an agent id.
    pub assignee: String,
    pub priority: u8,
    pub deps: String,
    /// Column the card starts in.
    pub status: CardStatus,
    /// Optional parent PRD key (`PRD-N`, M25).
    pub prd: Option<String>,
    pub show_errors: bool,
}

impl NewCardState {
    pub fn new() -> Self {
        Self {
            title: String::new(),
            assignee: screens::board::UNASSIGNED.into(),
            priority: 2,
            deps: String::new(),
            status: CardStatus::Todo,
            prd: None,
            show_errors: false,
        }
    }

    pub fn dep_keys(&self) -> Vec<String> {
        self.deps
            .split([',', ' '])
            .map(|d| d.trim().to_uppercase())
            .filter(|d| !d.is_empty())
            .collect()
    }

    pub fn error(&self, app: &App) -> Option<String> {
        if self.title.trim().is_empty() {
            return Some("A card needs a title.".into());
        }
        let board = &app.floor.as_ref()?.board;
        self.dep_keys()
            .into_iter()
            .find(|d| board.card(d).is_none())
            .map(|d| format!("Unknown card {d}. Depends-on keys must exist."))
    }
}

#[derive(Debug, Clone)]
pub enum NewCardMsg {
    Title(String),
    Assignee(String),
    Priority(u8),
    Deps(String),
    Status(CardStatus),
    Prd(Option<String>),
    Submit,
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Message {
    Bots(crate::bots::Action),
    /// A link of a post or question was clicked (only web and mail links open).
    OpenLink(String),
    Tick,
    ToggleTheme,
    Nav(Screen),
    Escape,
    // welcome
    PickFolder,
    FolderPicked(Option<PathBuf>),
    OpenRecent(PathBuf),
    ForgetRecent(PathBuf),
    Recheck,
    // tabs (plan 3.8)
    TabPress(TabKey),
    TabEnter(TabKey),
    DragEnd,
    TabClose(TabKey),
    CloseTabConfirmed(TabKey),
    CloseActiveTab,
    CycleTab(bool),
    TabMenu(Option<TabMenu>),
    OpenFolderDialog,
    OpenFolderPath(String),
    OpenFolderBrowse,
    OpenFolderPicked(Option<PathBuf>),
    OpenFolderGo(PathBuf),
    ReopenClosed(PathBuf),
    ReopenLast,
    WindowResized(iced::Size),
    // floor
    SelectAgent(String),
    OpenDetail(String),
    OpenQueue(String),
    SetFilter(Filter),
    FilterText(String),
    ToggleArchived,
    PaneResized(pane_grid::ResizeEvent),
    Archive(String),
    Restore(String),
    /// Opens the remove dialog for an archived agent.
    Remove(String),
    RemoveGo,
    Restart(String),
    /// Forget the saved session and start the agent with a new one (M22.2).
    StartFresh(String),
    /// M23c: put an awake permanent agent to sleep (manual).
    SleepAgent(String),
    /// M23c: confirm non-resumable conversation loss and sleep anyway.
    SleepConfirmGo,
    /// M23c: wake / start a sleeping or stopped permanent agent.
    WakeAgent(String),
    /// M23c: start all sleeping permanent agents on the active floor.
    StartAllAgents,
    /// M23c: Guardrails Sleep panel controls.
    SetAutoSleep(u32),
    AutoSleepDraft(String),
    AutoSleepCommit,
    SetSleepBackgroundTabs(bool),
    /// M23d: Job Handoff modal actions & triggers.
    OpenHandoffLead,
    OpenHandoffWorker(String),
    StartHandedOffAsk(String),
    StartHandedOffConfirmGo,
    Handoff(crate::handoff::HandoffMsg),
    /// Opens the clear dialog (the clear itself starts with `ClearGo`).
    Clear(String),
    ClearGo,
    ClearClose,
    ClearOpenHandoff,
    // memory and skills (milestone 4)
    MemFile(MemFile),
    MemSource(bool),
    MemSearch(String),
    MemCompact(String),
    MemRefresh(String),
    /// The "Retry" button of a screen whose data could not load (H6d).
    Retry(crate::bridge::RetryTarget),
    MemCapOpen,
    MemCapEdit(String),
    MemCapSave,
    SkillPath(String),
    /// Open the folder picker for the skill to install.
    SkillBrowse,
    SkillPicked(Option<PathBuf>),
    SkillInstall(bool),
    SkillSelect(String),
    SkillRemoveAsk(String),
    SkillRemove(String),
    StopTemp(String),
    // dialogs
    NewAgent,
    EditAgent(String),
    Form(FormMsg),
    OpenCompose(String),
    CloseModal,
    // detail + messages
    DetailTab(DetailTab),
    MsgDir(MsgDir),
    MsgSearch(String),
    MsgAct(Option<Act>),
    SelectMsg(String),
    // queue (plan 3.6)
    /// The composer under every terminal (plan 3.10).
    Composer(crate::composer::ComposerMsg),
    /// Window/floor-scoped composer action (async callbacks and secondary windows, M24b).
    ComposerIn(
        crate::composer::ComposerOrigin,
        String,
        crate::composer::ComposerMsg,
    ),
    /// The Chat screen (milestone 7).
    Chat(crate::chat::ChatMsg),
    /// The Activity tab (milestone 12).
    Activity(crate::activity::ActivityMsg),
    /// The Automations and Connections screens (milestone 8).
    Auto(crate::automations::AutoMsg),
    /// The Meetings and Recording and speech screens (milestone 10).
    Media(crate::media::MediaMsg),
    /// Voice input in the composers (milestone 10, M10-F05).
    Voice(crate::voice::VoiceMsg),
    /// The window gained or lost focus (a chat box is read only while it has focus).
    WindowFocus(bool),
    /// Window events with the window they came from: the main window and the popped-out
    /// terminal window both report them.
    WindowResizedIn(iced::window::Id, iced::Size),
    WindowFocusIn(iced::window::Id, bool),
    /// The user asked to close a window: the main one asks to quit, the terminal one docks back.
    CloseRequested(iced::window::Id),
    /// The main window finished opening (nothing to do; the daemon needs a message for it).
    MainOpened,
    /// The Windows handle of the main or the terminal window (for the capture switch).
    AppHandle(crate::appcapture::AppWin, u64),
    // terminal placement: dock side and the separate window (milestone 14)
    TermDockSet(crate::uiprefs::TermDock),
    /// Move this agent's terminal into its own window.
    TermPopOut(String),
    /// Close the terminal window and show the terminal in the agent view again.
    TermDockBack,
    PopOpened,
    /// The suggestions window (milestone 11, M11-F05).
    Overlay(crate::overlay::OverlayMsg),
    /// Usage window (open or focus it, close it, it finished opening).
    UsageOpen,
    UsageClose,
    UsageOpened,
    /// Composer box height: drag started on the handle, pointer moved to this y (window
    /// coordinates), double click on the handle resets the height.
    ComposerResizeStart,
    ComposerResizeMove(f32),
    ComposerResizeReset,
    /// What the popped-out terminal reports; it never shares the main window's messages, so the
    /// keys and sizes always belong to the popped-out agent.
    PopKey(Vec<u8>),
    PopFocus(bool),
    PopResized {
        cols: u16,
        rows: u16,
    },
    PopPaste,
    PopPasteText(Option<String>),
    /// Floor-scoped composer notice actions originating inside `PopOut` (M24bR-3).
    PopRestore(String),
    PopRestart(String),
    PopStartFresh(String),
    PopQueuePauseToggle(String),
    PopWakeAgent(String),
    PopSleepAgent(String),
    PopOpenHandoffLead,
    PopOpenHandoffWorker(String),
    PopStartHandedOffAsk(String),
    PopOpenDetail(String),
    PopOpenProviders,
    QueueEditStart {
        agent: String,
        item: String,
    },
    QueueEditAction(text_editor::Action),
    QueueEditSave,
    /// Drop one attachment of the item being edited.
    QueueEditRemoveAtt(usize),
    QueueEditCancel,
    /// Add files, images or a folder to the item being edited (F16.5a).
    QueueEditPickFiles,
    QueueEditPicked(Vec<PathBuf>),
    QueueEditPickFolder,
    QueueEditPickedFolder(Option<PathBuf>),
    QueueItemOp {
        agent: String,
        item: String,
        op: QueueOp,
    },
    QueuePauseToggle(String),
    QueueHistory,
    /// Copy a queue (or history) item's full text to the clipboard (M14.4).
    QueueCopy {
        agent: String,
        item: String,
    },
    // board, plan, ask me (milestone 3)
    BoardSelect(Option<String>),
    /// Go to the board with this card selected.
    BoardSelectOpen(String),
    BoardMove {
        card: String,
        to: CardStatus,
    },
    BoardWho(String),
    BoardFilter(String),
    BoardShowDone,
    BoardPrdFilter(String),
    BoardViewMode(screens::board::BoardViewMode),
    BoardToggleStrip,
    BoardToggleArchivedPrds,
    BoardTogglePrdGroup(String),
    BoardPrd {
        card: String,
        prd: Option<String>,
    },
    NewCardOpenForPrd(Option<String>),
    BoardAssignee {
        card: String,
        who: String,
    },
    BoardPriority {
        card: String,
        prio: u8,
    },
    BoardTitle(String),
    BoardTitleSave,
    /// Text of the depends-on field of the selected card.
    BoardDeps(String),
    BoardDepsSave,
    NewCardOpen,
    NewCard(NewCardMsg),
    PrefixOpen,
    PrefixEdit(String),
    PrefixSave,
    PlanSource(bool),
    PlanDevelopWithLead(String),
    /// Go to Ask me with this question selected.
    AskOpen {
        card: String,
        index: usize,
    },
    AskSearch(String),
    AskOption(usize),
    AskQuick(String),
    AskEditor(text_editor::Action),
    AskSend,
    /// Send again an answer that was saved but not sent (M3-R6).
    AskResend {
        card: String,
        index: usize,
    },
    // providers (S12)
    /// Settings toggle: pre-trust agent folders (Claude Code).
    TrustFolders(bool),
    /// M16: failed queue items stay marked Failed without pausing or blocking subsequent items.
    QueueContinueOnFailure(bool),
    ProvSelect(Provider),
    ProvEdit(ProvField, String),
    ProvEnvEdit(ProvEnvKind, text_editor::Action),
    ProvSave,
    ProvDiscard,
    ProvReset,
    Prov(ProviderCmd),
    /// Skip-permissions switch of one provider/model (milestone 13); saved at once.
    SkipToggle(Provider, String, bool),
    /// "All on" / "All off" for the listed models of a provider.
    SkipAll(Provider, bool),
    /// Providers screen: the per-model "Ignore limit" switch (board L1).
    IgnoreLimitToggle(Provider, String, bool),
    // guardrails
    SetTempsAllowed(bool),
    CapStep(i32),
    StartHeld(String),
    DiscardHeld(String),
    // terminal
    TermKey(Vec<u8>),
    TermFocus(bool),
    TermResized {
        cols: u16,
        rows: u16,
    },
    TermPaste,
    PasteText(Option<String>),
    /// Selected terminal text goes to the clipboard.
    TermCopy(String),
    // terminal search (Ctrl+Shift+F in the terminal)
    TermFindOpen,
    TermFindClose,
    TermFindQuery(String),
    /// Next hit (true) or previous (false).
    TermFindStep(bool),
    // live terminal drawer (any agent row)
    TermOpen(String),
    TermClose,
    // event log (milestone 5)
    LogQuery(String),
    LogAgent(String),
    LogRange(screens::eventlog::LogRange),
    LogKind(String),
    LogGroup(usize),
    LogReset,
    LogTail(bool),
    LogSelect(String),
    LogScrolled(bool),
    LogShowNew,
    LogCopy(String),
    LogExport,
    LogExported(Result<String, String>),
    /// "All in event log" on Guardrails: only the guardrails kinds.
    LogGuardrails,
    // fleet status (milestone 5)
    FleetLive(bool),
    FleetSort(screens::fleet::FleetSort),
    FleetJson,
    // guardrails (milestone 5)
    GuardDraft(screens::guard_m5::GuardField, String),
    GuardCommit(screens::guard_m5::GuardField),
    GuardStep(RuleKey, i32),
    Guard(GuardCmd),
    ResumeAsk(String),
    ResumeNow(String),
    ResumeRaise(String, u64),
    DismissError,
    Fault(crate::faults::FaultMsg),
    /// A keyboard shortcut (milestone 9).
    Shortcut(crate::shortcuts::Shortcut),
    JumpQuery(String),
    JumpGo(String),
    /// Answer of the window state poll (maximised, position).
    WinMaximized(bool),
    /// About dialog: open the nth data folder.
    OpenDataFolder(usize),
    OpenAbout,
    WinPosition(Option<iced::Point>),
    /// Project workflow file creator & editor (M24a).
    Workflow(crate::workflow::WorkflowMsg),
    /// Product Requirements Documents creator & editor (M25).
    Prd(crate::prd::PrdMsg),
    /// AI-assisted PRD review and generation (M27 F3).
    PrdAi(crate::prd_ai::PrdAiMsg),
    /// AI jobs run by temps (M27).
    AiJob(crate::ai_job::AiJobMsg),
    /// Board card drag and drop (M27).
    BoardDrag(crate::board_drag::DragMsg),
    /// Undo/redo in text boxes (M27).
    Undo(crate::undo::UndoMsg),
    /// Agents list scrolling (M27).
    AgentsScroll(crate::agents_scroll::AgentsScrollMsg),
    /// Window-tagged subscription events (M24b).
    WindowShortcut(iced::window::Id, crate::shortcuts::Shortcut),
    WindowEscape(iced::window::Id),
    WindowCycleTab(iced::window::Id, bool),
    WindowOpenFolderShortcut(iced::window::Id),
    WindowReopenLast(iced::window::Id),
    WindowCloseTab(iced::window::Id),
    WindowDragEnd(iced::window::Id),
    WindowMovedIn(iced::window::Id, iced::Point),
    WindowFileDropped(iced::window::Id, PathBuf),
    WindowFileDragOver(iced::window::Id, bool),
    /// Per-tab menu actions (M24b-F02).
    MoveTabToWindow(TabKey),
    TabCopyPath(TabKey),
    TabShowInExplorer(TabKey),
    /// Reduced floor window messages and lifecycle (M24b-F04).
    FloorWin(iced::window::Id, crate::moved_win::FloorWinMsg),
    MovedOpened(iced::window::Id),
    FocusMovedTab(TabKey),
    QuitConfirmed,
}

/// Which dropdown under the tab bar is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMenu {
    More,
    Add,
    /// M24b: per-tab context menu (right-click or `⋯` button on a tab).
    Tab(TabKey),
    /// M24b: title-bar dropdown listing folders open in other windows.
    Moved,
}

pub enum Modal {
    Resume(String),
    FleetJson,
    Clear(Box<ClearState>),
    /// Confirm deleting an archived agent for good: id and name.
    RemoveAgent {
        id: String,
        name: String,
    },
    MemCap(String),
    RemoveSkill(String),
    Form(Box<FormState>),
    /// Save of an edit that needs a restart: Cancel / Later / Restart now.
    EditConfirm(Box<EditConfirm>),
    OpenFolder(String),
    CloseTab(TabKey),
    /// Closing a tab that records (M10-F03).
    CloseRecording(TabKey),
    /// Closing the window while a recording runs.
    QuitRecording,
    /// M24b: closing the main window while one or more folders are open in other windows.
    QuitWithMoved,
    NewCard(Box<NewCardState>),
    Prefix(String),
    /// `F1`: the list of shortcuts.
    Shortcuts,
    /// `Ctrl+K`: jump to an agent by name.
    Jump(String),
    About,
    /// M24a: Save Review dialog for the project workflow file.
    WorkflowSaveReview,
    /// M25: Create new PRD dialog.
    PrdCreate(crate::prd::PrdCreateState),
    /// M25: Delete PRD confirmation dialog showing linked Board card count.
    PrdDelete(crate::prd::PrdDeleteState),
    /// Delete a saved PRD template (M27); holds its name.
    PrdTemplateDelete(String),
    /// A PRD AI dialog (accept, regenerate, discard, review source); the state is in `prd_ai`.
    PrdAi,
    /// M23c: confirmation modal before manually sleeping a non-resumable agent.
    SleepConfirm {
        floor: FloorId,
        agent: String,
        provider: String,
    },
    /// M23d: orchestrator switch & continue modal.
    HandoffLead(Box<crate::handoff::LeadHandoffModal>),
    /// M23d: worker / running-temp job handoff modal.
    HandoffWorker(Box<crate::handoff::WorkerHandoffModal>),
    /// M23d: confirmation before starting an agent marked `handedOffTo`.
    StartHandedOffConfirm(crate::handoff::HandedOffStartConfirm),
}

/// Anti-flicker hold keeping a folder tab marked `working` after its last active turn ends (M23.6).
pub(crate) const TAB_WORKING_HOLD: std::time::Duration = std::time::Duration::from_secs(3);

/// Local, stable key of a tab (floor ids only exist once the floor is open).
pub type TabKey = u32;

/// One folder tab. The active tab's snapshot lives in `App::floor`; the others keep theirs here.
pub struct Tab {
    pub key: TabKey,
    /// Set once the floor is open; `None` while it waits to start.
    pub id: Option<FloorId>,
    pub path: PathBuf,
    pub name: String,
    pub snap: Option<FloorSnapshot>,
    /// The first floor state has arrived.
    pub ready: bool,
    /// True while the floor has at least one agent in an active turn (M23.6).
    pub working_now: bool,
    /// Anti-flicker hold deadline after the last active turn ended (M23.6).
    pub working_hold_until: Option<std::time::Instant>,
    // Per-tab view state, restored when the tab comes to the front.
    pub screen: Screen,
    pub selected: Option<String>,
    pub detail_tab: DetailTab,
}

impl Tab {
    pub(crate) fn new(key: TabKey, path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self {
            key,
            id: None,
            path,
            name,
            snap: None,
            ready: false,
            working_now: false,
            working_hold_until: None,
            screen: Screen::Agents,
            selected: None,
            detail_tab: DetailTab::Terminal,
        }
    }

    /// Observe whether the floor currently has any active turn (M23.6).
    /// Starts the 3 s anti-flicker hold on the exact working -> idle edge.
    pub(crate) fn observe_working(&mut self, working: bool, now: std::time::Instant) {
        if working {
            self.working_now = true;
            self.working_hold_until = None;
        } else if self.working_now {
            self.working_now = false;
            self.working_hold_until = Some(now + TAB_WORKING_HOLD);
        } else if self.working_hold_until.is_some_and(|u| now >= u) {
            self.working_hold_until = None;
        }
    }

    /// Expire any elapsed 3 s working hold on tick without altering `working_now`.
    pub(crate) fn expire_working_hold(&mut self, now: std::time::Instant) {
        if self.working_hold_until.is_some_and(|u| now >= u) {
            self.working_hold_until = None;
        }
    }

    pub(crate) fn is_working_at(&self, now: std::time::Instant) -> bool {
        self.working_now || self.working_hold_until.is_some_and(|u| now < u)
    }

    pub(crate) fn is_working(&self) -> bool {
        self.is_working_at(std::time::Instant::now())
    }
}

/// The terminal search bar.
#[derive(Debug, Default)]
pub struct TermFindState {
    pub open: bool,
    pub query: String,
    /// Index of the current hit.
    pub current: usize,
    /// Bumped when the user steps to another hit, so the canvas scrolls to it.
    pub seq: u32,
}

/// Queue-tab editor state.
#[derive(Default)]
pub struct QueueUi {
    /// (agent, item, text) being edited.
    pub editing: Option<(String, String, text_editor::Content)>,
    pub history_open: bool,
    /// Attachment chips of the edit in progress; validated like the composer's (F16.3).
    pub edit_draft: crate::composer::Draft,
    /// Paths the item had when the edit began; a change is a different list, not a different count.
    pub edit_paths_before: Vec<String>,
    /// Item id + tick when last copied to clipboard (`"Copied"` feedback for ~2 s, M14.4).
    pub copied: Option<(String, u64)>,
    /// Exact text last written to clipboard (for deterministic unit tests, M14.4).
    pub last_copied: Option<String>,
}

/// Which file the Memory tab shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemFile {
    Memory,
    Handoff,
    Index,
    Raw(String),
}

/// Memory tab and Skills tab state plus what the engine last sent.
#[derive(Default)]
pub struct MemUi {
    pub data: HashMap<(FloorId, String), MemoryData>,
    pub archive: HashMap<(FloorId, String, String), String>,
    pub skills: HashMap<(FloorId, String), SkillsData>,
    pub file: Option<MemFile>,
    /// Memory.md as source text instead of sections.
    pub source: bool,
    pub search: String,
    pub skill_path: String,
    pub skill_selected: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ClearPhase {
    Confirm,
    /// The summary turn runs, then the context is reset.
    Running {
        since: std::time::Instant,
        ctx_before: Option<u8>,
        /// Reported by the engine (M4-R3): the dialog never guesses from the queue.
        stage: ClearStep,
        /// Outcome of the summary step once the engine knows it.
        result: Option<String>,
    },
    Done {
        ctx_before: Option<u8>,
        ctx_after: Option<u8>,
        result: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct ClearState {
    pub agent: String,
    pub name: String,
    pub phase: ClearPhase,
}

/// Providers screen state.
pub struct ProvUi {
    pub selected: Provider,
    /// Unsaved edits to the selected provider.
    pub draft: Option<ProviderConfig>,
    /// Show "Applies at the next start" under the skip switches (once per visit).
    pub skip_note: bool,
    pub cli_env_editor: text_editor::Content,
    pub skip_env_editor: text_editor::Content,
    pub cli_env_err: Option<String>,
    pub skip_env_err: Option<String>,
}

pub struct App {
    pub backend: Box<dyn Backend>,
    pub bots: crate::bots::Bots,
    pub mode: Mode,
    pub t: Tokens,
    /// Snapshot of the active tab's floor.
    pub floor: Option<FloorSnapshot>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub closed: Vec<PathBuf>,
    pub next_key: TabKey,
    /// Tab being dragged to a new place.
    pub drag: Option<TabKey>,
    /// Index the dragged tab started from (for `Backend::move_floor`).
    pub drag_from: Option<usize>,
    pub tab_menu: Option<TabMenu>,
    pub window_w: f32,
    pub recent: Vec<RecentFolder>,
    pub checks: Vec<ProviderCheck>,
    pub providers: Vec<ProviderInfo>,
    /// Setting "Pre-trust agent folders (Claude Code)" (F15.6).
    pub trust_folders: bool,
    /// Setting "Continue queue on failed delivery" (M16).
    pub queue_continue_on_failure: bool,
    /// Setting "Keep background tabs asleep at app start" (M23c).
    pub sleep_background_tabs_on_start: bool,
    pub prov_ui: ProvUi,
    /// Skip-permissions values per provider and model (milestone 13).
    pub skip: SkipSettings,
    /// "Ignore limit" values per provider and model (board L1).
    pub ignore_limit: IgnoreLimitSettings,
    pub screen: Screen,
    pub selected: Option<String>,
    pub filter: Filter,
    pub filter_text: String,
    pub archived_open: bool,
    pub panes: pane_grid::State<PaneKind>,
    /// Where the terminal sits in the agent view; saved in `ui.json`.
    pub term_dock: crate::uiprefs::TermDock,
    /// The terminal window, when the terminal is popped out.
    pub popout: Option<PopOut>,
    /// The usage window, when open.
    pub usage_win: Option<iced::window::Id>,
    /// The suggestions window of a Realtime meeting (M11-F05).
    pub overlay: crate::overlay::OverlayWin,
    /// The switch "hide the whole app from screen sharing" on the main and terminal windows.
    pub app_capture: crate::appcapture::AppCapture,
    /// Height of the composer's text box in px; `None` = grows with the text (saved in `ui.json`).
    pub composer_h: Option<f32>,
    /// Handle being dragged: (pointer y at the first move, box height when it started).
    pub composer_drag: Option<(Option<f32>, f32)>,
    /// Agents whose saved edit waits for a restart ("Later" in the edit dialog), keyed by floor.
    pub restart_pending: std::collections::HashSet<(FloorId, String)>,
    /// The main window (set when the daemon opens it).
    pub main_win: Option<iced::window::Id>,
    /// M24b: folders currently detached into their own reduced floor windows (UI-only runtime state).
    pub moved_windows: HashMap<iced::window::Id, crate::moved_win::MovedFloorWin>,
    /// M24b: recently rejoined tab highlighted for 2 s in the main tab bar (State 6).
    pub rejoin_highlight: Option<(TabKey, std::time::Instant)>,
    /// Which window currently has OS focus (M24b).
    pub focused_win: Option<iced::window::Id>,
    /// Exact folder path last copied via TabMenu::Tab (for unit tests, M24b).
    #[cfg(test)]
    pub last_copied_path: Option<String>,
    pub terms: HashMap<(FloorId, String), TermSnapshot>,
    pub term_find: TermFindState,
    /// Agent whose live terminal drawer is open over the current screen.
    pub drawer: Option<String>,
    pub log_ui: LogUi,
    pub fleet_ui: FleetUi,
    pub guard_ui: GuardUi,
    /// Ticks since start (66 ms each), for the 3 second fleet refresh.
    pub ticks: u64,
    pub term_focused: bool,
    pub term_grid: (u16, u16),
    pub detail_tab: DetailTab,
    pub msg_ui: MsgUi,
    pub queue_ui: QueueUi,
    pub composer: crate::composer::ComposerUi,
    pub chat_ui: crate::chat::ChatUi,
    /// Activity tab state per (floor, agent) (milestone 12); kept across tab and screen switches.
    pub activity_ui: HashMap<(FloorId, String), crate::activity::AgentActivity>,
    /// The agent whose Activity tab is open, which the engine sends new entries for.
    pub activity_watch: Option<(FloorId, String)>,
    pub auto: crate::automations::AutoState,
    pub media: crate::media::MediaState,
    /// Voice input stage and the line under each composer (M10-F05).
    pub voice: crate::voice::VoiceUi,
    pub board_ui: BoardUi,
    pub ask_ui: AskUi,
    pub plan_ui: PlanUi,
    pub mem_ui: MemUi,
    /// Per-floor workflow editor & creator state (M24a); preserves unsaved edits across tab switches.
    pub workflow_ui: HashMap<FloorId, crate::workflow::WorkflowUi>,
    /// Per-floor PRD list & editor state (M25); preserves unsaved edits across tab switches.
    pub prd_ui: HashMap<FloorId, crate::prd::PrdUi>,
    /// Per-floor AI-job state (M27).
    pub ai_ui: HashMap<FloorId, crate::ai_job::AiJobUi>,
    /// PRD review panel, generation page and AI drafts (M27 F3), per floor.
    pub prd_ai: HashMap<FloorId, crate::prd_ai::PrdAiUi>,
    /// Which PRD each PRD-review job was asked for: (floor, job) -> PRD id.
    pub prd_review_jobs: HashMap<(FloorId, String), String>,
    /// Remembered provider/model of each AI picker (M27).
    pub ai_pick: crate::ai_job::AiPicks,
    /// Card drag in progress (M27).
    pub board_drag: crate::board_drag::DragState,
    /// Undo/redo history, memory only (M27).
    pub undo: crate::undo::UndoState,
    /// Agents list scroll state per window (M27).
    pub agents_scroll: crate::agents_scroll::AgentsScrollState,
    pub modal: Option<Modal>,
    pub error: Option<String>,
    pub faults: crate::faults::FaultUi,
    /// Last window state written (`window.json`) and the last size seen.
    pub win: crate::winstate::WinState,
    pub win_size: iced::Size,
    pub win_save: bool,
    /// Why a data folder did not open (About dialog).
    pub about_note: Option<String>,
}
