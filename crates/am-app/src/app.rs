//! Application state, messages, update loop and the window shell
//! (title bar, tab bar, sidebar, modal layer). Screens live in `screens/`.

#[cfg(test)]
mod activity_tests;
#[cfg(test)]
mod assist_tests;
#[cfg(test)]
mod bot_tests;
#[cfg(test)]
mod clear_dialog_tests;
#[cfg(test)]
mod edit_confirm_tests;
#[cfg(test)]
mod handoff_tests;
#[cfg(test)]
pub(crate) mod headless_ui;
#[cfg(test)]
mod m24b_step1_tests;
#[cfg(test)]
mod m27_fix_tests;
#[cfg(test)]
mod moved_win_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod popout_tests;
#[cfg(test)]
mod prd_tests;
#[cfg(test)]
mod providers_tests;
#[cfg(test)]
mod skip_tests;
#[cfg(test)]
mod sleep_tests;
mod state;
mod update;
#[cfg(test)]
mod usage_tests;
mod view;
#[cfg(test)]
mod window_tests;
#[cfg(test)]
mod workflow_tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use iced::widget::{mouse_area, pane_grid, text_editor};
use iced::{keyboard, Alignment, Element, Length, Padding, Subscription, Task, Theme};

use am_core::appstate::same_folder;

use crate::bridge::{Backend, ClearStep, EngineCommand, EngineEvent};
use crate::model::*;
use crate::screens::{
    self,
    ask::AskUi,
    board::BoardUi,
    eventlog::LogUi,
    fleet::FleetUi,
    form::{EditConfirm, FormState},
    guard_m5::GuardUi,
    messages::MsgUi,
    plan::PlanUi,
};
use crate::term::{self, TermSnapshot};
use crate::theme::*;
use crate::ui::*;

pub use state::*;

/// The agent view's split: the list and the terminal, the terminal under or beside the list.
pub fn build_panes(dock: crate::uiprefs::TermDock) -> pane_grid::State<PaneKind> {
    use crate::uiprefs::TermDock;
    let (axis, ratio) = match dock {
        TermDock::Bottom => (pane_grid::Axis::Horizontal, 0.52),
        TermDock::Right => (pane_grid::Axis::Vertical, 0.55),
    };
    pane_grid::State::with_configuration(pane_grid::Configuration::Split {
        axis,
        ratio,
        a: Box::new(pane_grid::Configuration::Pane(PaneKind::List)),
        b: Box::new(pane_grid::Configuration::Pane(PaneKind::Terminal)),
    })
}

impl App {
    pub fn new(backend: Box<dyn Backend>) -> (Self, Task<Message>) {
        let recent = backend.recent_folders();
        let checks = backend.provider_checks();
        let providers = backend.providers();
        let trust_folders = backend.trust_folders();
        let queue_continue_on_failure = backend.queue_continue_on_failure();
        let sleep_background_tabs_on_start = backend.sleep_background_tabs_on_start();
        let skip = backend.skip_settings();
        let ignore_limit = backend.ignore_limit_settings();
        let mode = Mode::Dark;
        let demo = std::env::var_os("AM_DEMO").is_some();
        let term_dock = if demo || cfg!(test) {
            Default::default()
        } else {
            crate::uiprefs::load_dock(&crate::uiprefs::default_path())
        };
        let panes = build_panes(term_dock);
        let ai_pick = crate::ai_job::AiPicks::load(&*backend);
        let mut app = Self {
            backend,
            bots: Default::default(),
            mode,
            t: Tokens::for_mode(mode),
            floor: None,
            tabs: Vec::new(),
            active: 0,
            closed: Vec::new(),
            next_key: 1,
            drag: None,
            drag_from: None,
            tab_menu: None,
            window_w: 1360.0,
            recent,
            checks,
            providers,
            trust_folders,
            queue_continue_on_failure,
            sleep_background_tabs_on_start,
            prov_ui: ProvUi {
                selected: Provider::ClaudeCode,
                draft: None,
                skip_note: false,
                cli_env_editor: iced::widget::text_editor::Content::new(),
                skip_env_editor: iced::widget::text_editor::Content::new(),
                cli_env_err: None,
                skip_env_err: None,
            },
            skip,
            ignore_limit,
            screen: Screen::Agents,
            selected: None,
            filter: Filter::All,
            filter_text: String::new(),
            archived_open: false,
            panes,
            term_dock,
            popout: None,
            usage_win: None,
            overlay: Default::default(),
            app_capture: Default::default(),
            composer_h: if demo || cfg!(test) {
                None
            } else {
                crate::uiprefs::load_composer_h(&crate::uiprefs::default_path())
            },
            composer_drag: None,
            restart_pending: Default::default(),
            main_win: None,
            moved_windows: HashMap::new(),
            rejoin_highlight: None,
            focused_win: None,
            #[cfg(test)]
            last_copied_path: None,
            terms: HashMap::new(),
            term_find: TermFindState::default(),
            drawer: None,
            log_ui: LogUi::default(),
            fleet_ui: FleetUi::default(),
            guard_ui: GuardUi::default(),
            ticks: 0,
            term_focused: false,
            term_grid: (120, 32),
            detail_tab: DetailTab::Terminal,
            msg_ui: MsgUi::default(),
            queue_ui: QueueUi::default(),
            composer: Default::default(),
            chat_ui: Default::default(),
            activity_ui: Default::default(),
            activity_watch: None,
            auto: Default::default(),
            media: Default::default(),
            voice: Default::default(),
            board_ui: BoardUi::default(),
            ask_ui: AskUi::default(),
            plan_ui: PlanUi::default(),
            mem_ui: MemUi::default(),
            workflow_ui: HashMap::new(),
            prd_ui: HashMap::new(),
            ai_ui: HashMap::new(),
            prd_ai: HashMap::new(),
            prd_review_jobs: HashMap::new(),
            ai_pick,
            board_drag: Default::default(),
            undo: Default::default(),
            agents_scroll: Default::default(),
            modal: None,
            error: None,
            faults: Default::default(),
            win: crate::winstate::load(&crate::winstate::default_path()),
            win_size: iced::Size::new(1360.0, 860.0),
            win_save: std::env::var_os("AM_DEMO").is_none(),
            about_note: None,
        };
        app.overlay_init(app.win_save);
        app.sync_prov_editors();
        // Restore the tabs of the last run: the engine opens every floor in order and starts the
        // front one first; the others start behind it ("starting…" until their first state).
        let restored = app.backend.restore_tabs();
        app.bots.poll(&mut *app.backend);
        let mut failed = Vec::new();
        for (path, res) in restored.tabs {
            match res {
                Ok(id) => {
                    let key = app.next_key;
                    app.next_key += 1;
                    let mut tab = Tab::new(key, path);
                    tab.id = Some(id);
                    app.tabs.push(tab);
                }
                Err(e) => failed.push(format!("{}: {e}", path.display())),
            }
        }
        if !failed.is_empty() {
            app.error = Some(format!("Could not reopen: {}", failed.join("; ")));
        }
        if let Some(front) = restored.active {
            app.active = app
                .tabs
                .iter()
                .position(|t| same_folder(&t.path.to_string_lossy(), &front.to_string_lossy()))
                .unwrap_or(0);
        }
        app.closed = app.backend.recently_closed();
        let mut tasks = Vec::new();
        // Dev aids: AM_OPEN=<folder> opens that folder as a tab at start; AM_OPEN2=<folder> a
        // second one; AM_VIEW=queue|providers|newagent|open shows that screen first.
        for var in ["AM_OPEN", "AM_OPEN2"] {
            if let Some(p) = std::env::var_os(var) {
                tasks.push(Task::done(Message::OpenRecent(PathBuf::from(p))));
            }
        }
        match std::env::var("AM_VIEW").as_deref() {
            Ok("queue") => tasks.push(Task::done(Message::OpenQueue("api-dev".into()))),
            Ok("providers") => tasks.push(Task::done(Message::Nav(Screen::Providers))),
            Ok("newagent") => tasks.push(Task::done(Message::NewAgent)),
            Ok("board") => tasks.push(Task::done(Message::Nav(Screen::Board))),
            Ok("plan") => tasks.push(Task::done(Message::Nav(Screen::Plan))),
            Ok("prds") => tasks.push(Task::done(Message::Nav(Screen::Prds))),
            // M27 dev aids: the Manage templates page, with a saved template opened.
            Ok(v @ ("templates" | "templates-open" | "templates-builtin")) => {
                tasks.push(Task::done(Message::Nav(Screen::Prds)));
                tasks.push(Self::after_ms(
                    1200,
                    Message::Prd(crate::prd::PrdMsg::ManageTemplates),
                ));
                if v == "templates-open" {
                    tasks.push(Self::after_ms(
                        2400,
                        Message::Prd(crate::prd::PrdMsg::TemplateOpen("tpl-demo-100".into())),
                    ));
                }
                if v == "templates-builtin" {
                    tasks.push(Self::after_ms(
                        2400,
                        Message::Prd(crate::prd::PrdMsg::TemplateOpenBuiltin),
                    ));
                }
            }
            Ok("card") => tasks.push(Task::done(Message::BoardSelectOpen("APP-18".into()))),
            Ok("ask") => tasks.push(Task::done(Message::Nav(Screen::Ask))),
            Ok("eventlog") => tasks.push(Task::done(Message::Nav(Screen::EventLog))),
            Ok("fleet") => tasks.push(Task::done(Message::Nav(Screen::Fleet))),
            Ok("chat") => tasks.push(Task::done(Message::Nav(Screen::Chat))),
            Ok("activity") => {
                tasks.push(Task::done(Message::OpenDetail("api-dev".into())));
                tasks.push(Task::done(Message::DetailTab(DetailTab::Activity)));
            }
            Ok("automations") => tasks.push(Task::done(Message::Nav(Screen::Automations))),
            Ok("meetings") => tasks.push(Task::done(Message::Nav(Screen::Meetings))),
            Ok("media") => tasks.push(Task::done(Message::Nav(Screen::Media))),
            Ok("bots") => tasks.push(Task::done(Message::Nav(Screen::Bots))),
            Ok("connections") => tasks.push(Task::done(Message::Nav(Screen::Connections))),
            Ok("guardrails") => tasks.push(Task::done(Message::Nav(Screen::Guardrails))),
            Ok("newcard") => {
                tasks.push(Task::done(Message::Nav(Screen::Board)));
                tasks.push(Task::done(Message::NewCardOpen));
            }
            Ok("open") => tasks.push(Task::done(Message::OpenFolderDialog)),
            // M27 dev aids: open the Workflow review panel, optionally start a review 3 s later.
            Ok(v @ ("workflow-review" | "workflow-review-run")) => {
                tasks.push(Task::done(Message::Nav(Screen::Workflow)));
                tasks.push(Self::after_ms(
                    1500,
                    Message::Workflow(crate::workflow::WorkflowMsg::OpenReview),
                ));
                if v == "workflow-review-run" {
                    tasks.push(Self::after_ms(
                        3000,
                        Message::Workflow(crate::workflow::WorkflowMsg::StartReview),
                    ));
                }
            }
            // M27 dev aids for the PRD AI screens.
            Ok(v @ ("prd-gen" | "prd-preview" | "prd-review" | "prd-accept" | "prd-drafts")) => {
                use crate::prd_ai::PrdAiMsg as P;
                tasks.push(Task::done(Message::Nav(Screen::Prds)));
                match v {
                    "prd-gen" => tasks.push(Self::after_ms(1500, Message::PrdAi(P::GenOpen))),
                    "prd-preview" | "prd-accept" => {
                        tasks.push(Self::after_ms(
                            1500,
                            Message::PrdAi(P::DraftOpen("draft-seed-1".into())),
                        ));
                        if v == "prd-accept" {
                            tasks.push(Self::after_ms(2500, Message::PrdAi(P::AcceptOpen)));
                        }
                    }
                    "prd-review" => tasks.push(Self::after_ms(
                        1500,
                        Message::PrdAi(P::ReviewRow("PRD-1".into())),
                    )),
                    _ => {}
                }
            }
            _ => {}
        }
        let task = Task::batch(tasks);
        (app, task)
    }

    /// A message after a pause (dev aids only).
    fn after_ms(ms: u64, msg: Message) -> Task<Message> {
        Task::future(async move {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            msg
        })
    }

    pub fn title(&self, win: iced::window::Id) -> String {
        if self.usage_win == Some(win) {
            return "Usage · Agent Monitor".to_string();
        }
        if self.overlay.win == Some(win) {
            return "Suggestions · Agent Monitor".to_string();
        }
        if let Some(p) = self.popout.as_ref().filter(|p| p.win == win) {
            let name = self
                .agent_in_floor(p.floor, &p.agent)
                .map_or(p.agent.as_str(), |a| &a.name);
            return format!("{name} — terminal · Agent Monitor");
        }
        if let Some(mw) = self.moved_windows.get(&win) {
            let name = self
                .tab_index(mw.tab_key)
                .map(|i| self.tabs[i].name.as_str())
                .unwrap_or("Folder");
            return format!("{name} — Agent Monitor");
        }
        match self.tabs.get(self.active) {
            Some(t) => format!(
                "Agent Monitor {} — {}",
                screens::about::title_version(),
                t.name,
            ),
            None => format!("Agent Monitor {}", screens::about::title_version()),
        }
    }

    pub fn theme(&self, _win: iced::window::Id) -> Theme {
        self.t.iced_theme()
    }

    /// The daemon's one style for every window (it is given no window id): a clear background, so a
    /// see-through window (the suggestions window, M11-F05) can show what is under it. The main
    /// window, the terminal window and the usage window each paint their own solid background.
    pub fn style(&self, theme: &Theme) -> iced::theme::Style {
        iced::theme::Style {
            background_color: iced::Color::TRANSPARENT,
            text_color: theme.palette().text,
        }
    }

    pub fn agent(&self, id: &str) -> Option<&AgentInfo> {
        self.floor.as_ref()?.agents.iter().find(|a| a.id == id)
    }

    pub fn provider(&self, p: Provider) -> Option<&ProviderInfo> {
        self.providers.iter().find(|x| x.cfg.provider == p)
    }

    pub fn active_floor_id(&self) -> Option<FloorId> {
        self.tabs.get(self.active).and_then(|t| t.id)
    }

    pub fn term_snapshot(&self, floor: FloorId, agent: &str) -> Option<&TermSnapshot> {
        self.terms.get(&(floor, agent.to_owned()))
    }

    pub fn is_tab_moved(&self, key: TabKey) -> bool {
        self.moved_windows.values().any(|mw| mw.tab_key == key)
    }

    pub(crate) fn moved_win_of_tab(&self, key: TabKey) -> Option<&crate::moved_win::MovedFloorWin> {
        self.moved_windows.values().find(|mw| mw.tab_key == key)
    }

    pub fn is_rejoin_highlighted(&self, key: TabKey) -> bool {
        self.rejoin_highlight
            .as_ref()
            .is_some_and(|(k, until)| *k == key && std::time::Instant::now() < *until)
    }

    pub fn is_floor_visible_without_popout(&self, floor: FloorId) -> bool {
        Some(floor) == self.active_floor_id()
            || self.moved_windows.values().any(|mw| mw.floor == floor)
    }

    pub fn is_floor_visible(&self, floor: FloorId) -> bool {
        self.is_floor_visible_without_popout(floor)
            || self.popout.as_ref().is_some_and(|p| p.floor == floor)
    }

    pub(crate) fn is_main_win(&self, win: iced::window::Id) -> bool {
        if self.usage_win == Some(win)
            || self.overlay.win == Some(win)
            || self.popout.as_ref().is_some_and(|p| p.win == win)
            || self.moved_windows.contains_key(&win)
        {
            return false;
        }
        self.main_win.is_none_or(|m| m == win)
    }

    /// Number of tabs currently visible in the main window's tab bar (M24b).
    pub fn main_visible_tab_count(&self) -> usize {
        self.tabs
            .iter()
            .filter(|t| !self.is_tab_moved(t.key))
            .count()
    }

    pub(crate) fn tab_key_of_floor(&self, floor: FloorId) -> Option<TabKey> {
        self.tabs
            .iter()
            .find(|t| t.id == Some(floor))
            .map(|t| t.key)
    }

    pub(crate) fn floor_snapshot_by_id(&self, floor: FloorId) -> Option<&FloorSnapshot> {
        if self.active_floor_id() == Some(floor) {
            self.floor.as_ref()
        } else {
            self.tabs
                .iter()
                .find(|t| t.id == Some(floor))?
                .snap
                .as_ref()
        }
    }

    pub(crate) fn agent_in_floor(&self, floor: FloorId, id: &str) -> Option<&AgentInfo> {
        self.floor_snapshot_by_id(floor)?
            .agents
            .iter()
            .find(|a| a.id == id)
    }

    /// Snapshot of tab `i` (the active one lives in `self.floor`).
    pub fn tab_snapshot(&self, i: usize) -> Option<&FloorSnapshot> {
        if i == self.active {
            self.floor.as_ref()
        } else {
            self.tabs.get(i)?.snap.as_ref()
        }
    }

    fn send(&mut self, cmd: EngineCommand) {
        if let Some(id) = self.active_floor_id() {
            self.backend.send(id, cmd);
        }
    }

    pub(crate) fn restart_agent_in(&mut self, floor: FloorId, id: String) {
        self.restart_pending.remove(&(floor, id.clone()));
        self.backend.send(floor, EngineCommand::RestartAgent(id));
    }

    pub(crate) fn start_fresh_in(&mut self, floor: FloorId, id: String) {
        self.restart_pending.remove(&(floor, id.clone()));
        self.backend.send(floor, EngineCommand::StartFreshAgent(id));
    }

    pub(crate) fn toggle_queue_pause_in(&mut self, floor: FloorId, agent: String) {
        let paused = self
            .agent_in_floor(floor, &agent)
            .is_some_and(|a| a.queue.pause.is_paused());
        self.backend.send(
            floor,
            if paused {
                EngineCommand::QueueResume(agent)
            } else {
                EngineCommand::QueuePause(agent)
            },
        );
    }

    fn term_input(&mut self, agent: String, bytes: Vec<u8>) {
        if let Some(id) = self.active_floor_id() {
            self.backend.term_input(id, &agent, bytes);
        }
    }

    fn term_resize(&mut self, agent: String, cols: u16, rows: u16) {
        if let Some(id) = self.active_floor_id() {
            self.backend.term_resize(id, &agent, cols, rows);
        }
    }

    fn watch_terminal(&mut self, agent: Option<String>) {
        if let Some(id) = self.active_floor_id() {
            self.backend.watch_terminal(id, agent);
        }
    }

    fn read_fleet(&mut self) {
        if let Some(id) = self.active_floor_id() {
            self.backend.read_fleet(id);
        }
    }

    fn request_log(&mut self, all: bool) {
        if let Some(id) = self.active_floor_id() {
            self.backend.read_log(id, all);
        }
    }

    /// Ask the engine for the active floor's event log (shown on the Event log screen).
    fn read_log(&mut self) {
        let all = self.log_ui.range == screens::eventlog::LogRange::All;
        self.request_log(all);
    }

    /// Search hits in the watched terminal for the open search bar.
    pub fn term_matches(&self) -> Vec<term::Match> {
        let snap = self
            .active_floor_id()
            .zip(self.selected.as_ref())
            .and_then(|(fid, a)| self.term_snapshot(fid, a));
        match snap {
            Some(s) if self.term_find.open => term::find_matches(s, &self.term_find.query),
            _ => vec![],
        }
    }

    fn select(&mut self, id: Option<String>) {
        if self.selected != id {
            self.selected = id.clone();
            self.watch_terminal(id);
            if let Some(id) = self.selected.clone() {
                self.ensure_prompt_history(&id);
                // The popped-out agent keeps the size of its own window.
                let (cols, rows) = match &self.popout {
                    Some(p) if Some(p.floor) == self.active_floor_id() && p.agent == id => p.grid,
                    _ => self.term_grid,
                };
                self.term_resize(id, cols, rows);
            }
        }
    }

    // ---------------------------------------------------------------- tabs

    /// The engine saves the tabs itself; the UI only re-reads the recently closed list.
    fn refresh_closed(&mut self) {
        self.closed = self.backend.recently_closed();
    }

    fn tab_index(&self, key: TabKey) -> Option<usize> {
        self.tabs.iter().position(|t| t.key == key)
    }

    fn remove_tab_silently(&mut self, key: TabKey) -> Task<Message> {
        let Some(i) = self.tab_index(key) else {
            return Task::none();
        };
        if let Some(id) = self.tabs[i].id {
            self.prd_ui.remove(&id);
        }
        let was_active = i == self.active;
        self.tabs.remove(i);
        let mut task = Task::none();
        if self.tabs.is_empty() {
            self.floor = None;
            self.active = 0;
            self.reset_view();
        } else if was_active {
            let next = (i..self.tabs.len())
                .find(|&idx| !self.is_tab_moved(self.tabs[idx].key))
                .or_else(|| {
                    (0..i)
                        .rev()
                        .find(|&idx| !self.is_tab_moved(self.tabs[idx].key))
                });
            if let Some(next_i) = next {
                self.active = next_i;
                self.floor = self.tabs[next_i].snap.take();
                self.restore_view(next_i);
                self.guard_ui.sleep_custom = false;
                self.guard_ui.sleep_custom_draft.clear();
                if let Some(fid) = self.tabs[next_i].id {
                    self.backend.activate_floor(fid);
                }
            } else {
                let rejoin_key = (i..self.tabs.len())
                    .chain((0..i).rev())
                    .map(|idx| self.tabs[idx].key)
                    .find(|&tk| self.is_tab_moved(tk));
                if let Some(win) =
                    rejoin_key.and_then(|tk| self.moved_win_of_tab(tk).map(|mw| mw.win))
                {
                    task = self.rejoin_moved_after_active_closed(win);
                }
            }
        } else if i < self.active {
            self.active -= 1;
        }
        self.refresh_closed();
        task
    }

    fn reset_view(&mut self) {
        self.selected = None;
        self.screen = Screen::Agents;
        self.detail_tab = DetailTab::Terminal;
        self.term_focused = false;
    }

    fn save_view(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.screen = self.screen.clone();
            t.selected = self.selected.clone();
            t.detail_tab = self.detail_tab;
            t.snap = self.floor.take();
            if let Some(fid) = t.id {
                self.backend.watch_terminal(fid, None);
            }
        }
    }

    fn restore_view(&mut self, i: usize) {
        self.term_focused = false;
        let t = &self.tabs[i];
        self.screen = t.screen.clone();
        self.detail_tab = t.detail_tab;
        self.selected = t.selected.clone();
        // Ask the floor for its terminal again.
        if let (Some(id), Some(agent)) = (t.id, self.selected.clone()) {
            self.backend.watch_terminal(id, Some(agent.clone()));
            if !crate::screens::popout::is_popped(self, id, &agent) {
                let (cols, rows) = self.term_grid;
                self.backend.term_resize(id, &agent, cols, rows);
            }
            self.ensure_prompt_history(&agent);
        }
    }

    fn activate(&mut self, i: usize) {
        if i >= self.tabs.len() || i == self.active {
            return;
        }
        self.save_view();
        self.active = i;
        self.floor = self.tabs[i].snap.take();
        self.restore_view(i);
        self.tab_menu = None;
        self.guard_ui.sleep_custom = false;
        self.guard_ui.sleep_custom_draft.clear();
        if let Some(id) = self.tabs[i].id {
            self.backend.activate_floor(id);
        }
    }

    /// Open `path` as a tab, or bring the tab (or moved window) that already shows it to the front.
    pub(crate) fn open_path_task(&mut self, path: PathBuf) -> Task<Message> {
        let canon = |p: &PathBuf| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        let want = canon(&path);
        if let Some(i) = self.tabs.iter().position(|t| canon(&t.path) == want) {
            if let Some(win) = self.moved_win_of_tab(self.tabs[i].key).map(|mw| mw.win) {
                return iced::window::gain_focus(win);
            }
            self.activate(i);
            return Task::none();
        }
        self.open_path(path);
        Task::none()
    }

    /// Open `path` as a tab, or bring the tab that already shows it to the front.
    fn open_path(&mut self, path: PathBuf) {
        let canon = |p: &PathBuf| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        let want = canon(&path);
        if let Some(i) = self.tabs.iter().position(|t| canon(&t.path) == want) {
            if !self.is_tab_moved(self.tabs[i].key) {
                self.activate(i);
            }
            return;
        }
        if !path.is_dir() {
            self.error = Some(format!("Folder not found: {}", path.display()));
            return;
        }
        if self.tabs.len() >= MAX_TABS {
            self.error = Some(format!(
                "{MAX_TABS} tabs are open (the limit). Close a tab first."
            ));
            return;
        }
        let id = match self.backend.open_floor(path.clone()) {
            Ok(id) => id,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let key = self.next_key;
        self.next_key += 1;
        if !self.tabs.is_empty() {
            self.save_view();
        }
        self.guard_ui.sleep_custom = false;
        self.guard_ui.sleep_custom_draft.clear();
        let mut tab = Tab::new(key, path.clone());
        tab.id = Some(id);
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.reset_view();
        self.closed.retain(|c| *c != path);
        self.recent = self.backend.recent_folders();
        self.tab_menu = None;
        self.refresh_closed();
    }

    fn running_in(&self, i: usize) -> usize {
        self.tab_snapshot(i).map_or(0, |f| {
            f.agents
                .iter()
                .filter(|a| a.state == AgentState::Active)
                .count()
        })
    }

    fn request_close(&mut self, key: TabKey) -> Task<Message> {
        let Some(i) = self.tab_index(key) else {
            return Task::none();
        };
        if self.records_in(i) {
            self.modal = Some(Modal::CloseRecording(key));
            Task::none()
        } else if self.running_in(i) > 0 {
            self.modal = Some(Modal::CloseTab(key));
            Task::none()
        } else {
            self.close_tab(key)
        }
    }

    pub(crate) fn close_tab(&mut self, key: TabKey) -> Task<Message> {
        if let Some(win) = self.moved_win_of_tab(key).map(|mw| mw.win) {
            return self.close_moved_tab(win);
        }
        let Some(i) = self.tab_index(key) else {
            return Task::none();
        };
        if let Some(id) = self.tabs[i].id {
            self.backend.close_floor(id);
            self.terms.retain(|(f, _), _| *f != id);
            self.restart_pending.retain(|(f, _)| *f != id);
            self.prd_ui.remove(&id);
            // The floor is gone: so are the undo histories of its text boxes.
            let _ = self.update(Message::Undo(crate::undo::UndoMsg::DropScope(format!(
                "f{id}/"
            ))));
        }
        let path = self.tabs[i].path.clone();
        self.closed.retain(|c| *c != path);
        self.closed.insert(0, path);
        self.closed.truncate(10);
        let task = if i != self.active {
            // The front tab stays in front; only drop the other one.
            self.tabs.remove(i);
            if i < self.active {
                self.active -= 1;
            }
            self.refresh_closed();
            Task::none()
        } else {
            self.remove_tab_silently(key)
        };
        self.recent = self.backend.recent_folders();
        task
    }

    pub(crate) fn apply_floor(&mut self, fid: FloorId, snap: FloorSnapshot) {
        let Some(i) = self.tabs.iter().position(|t| t.id == Some(fid)) else {
            return;
        };
        self.tabs[i].ready = true;
        self.sync_workflow_summary(fid, snap.workflow.clone());
        self.tabs[i].observe_working(
            screens::tabs::floor_is_working(&snap),
            std::time::Instant::now(),
        );
        if i != self.active {
            let mut watch_moved: Option<(String, (u16, u16))> = None;
            let moved_win_key = self.tabs[i].key;
            if let Some(mw) = self
                .moved_windows
                .values_mut()
                .find(|mw| mw.tab_key == moved_win_key)
            {
                let keep = mw
                    .selected
                    .as_ref()
                    .is_some_and(|s| snap.agents.iter().any(|a| &a.id == s));
                if !keep {
                    let first = snap
                        .agents
                        .iter()
                        .find(|a| a.kind == AgentKind::Lead)
                        .or_else(|| snap.agents.first())
                        .map(|a| a.id.clone());
                    mw.selected = first.clone();
                    if let Some(id) = first {
                        watch_moved = Some((id, mw.term_grid));
                    }
                }
            }
            self.tabs[i].snap = Some(snap);
            if let Some((id, (cols, rows))) = watch_moved {
                let is_pop = crate::screens::popout::is_popped(self, fid, &id);
                self.backend.watch_terminal(fid, Some(id.clone()));
                if !is_pop {
                    self.backend.term_resize(fid, &id, cols, rows);
                }
                self.ensure_prompt_history_for(fid, &id);
            }
            return;
        }
        let keep = self
            .selected
            .as_ref()
            .is_some_and(|s| snap.agents.iter().any(|a| &a.id == s));
        let first = snap
            .agents
            .iter()
            .find(|a| a.kind == AgentKind::Lead)
            .map(|a| a.id.clone());
        self.floor = Some(snap);
        if !keep {
            self.selected = None;
            self.select(first);
        }
        if let Screen::Detail(id) = &self.screen {
            if self.agent(id).is_none() {
                self.screen = Screen::Agents;
            }
        }
    }

    /// The agent whose detail screen is open.
    pub fn detail_agent(&self) -> Option<String> {
        match &self.screen {
            Screen::Detail(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// The engine says where the clear is; the dialog shows that (M4-R3, R4.5).
    fn apply_clear(&mut self, agent: &str, stage: ClearStep, result: Option<String>) {
        let Some(Modal::Clear(c)) = &self.modal else {
            return;
        };
        if c.agent != agent {
            return;
        }
        let ClearPhase::Running {
            since,
            ctx_before,
            result: old,
            ..
        } = &c.phase
        else {
            return;
        };
        let (since, ctx_before) = (*since, *ctx_before);
        let result = result.or_else(|| old.clone());
        if stage == ClearStep::Done {
            let after = self.agent(agent).and_then(|a| a.context_pct);
            if let Some(Modal::Clear(c)) = &mut self.modal {
                c.phase = ClearPhase::Done {
                    ctx_before,
                    ctx_after: after,
                    result,
                };
            }
            self.send(EngineCommand::ReadMemory(agent.to_owned()));
        } else if let Some(Modal::Clear(c)) = &mut self.modal {
            c.phase = ClearPhase::Running {
                since,
                ctx_before,
                stage,
                result,
            };
        }
    }

    fn apply_providers(&mut self, list: Vec<ProviderInfo>) {
        self.providers = list;
        self.skip = self.backend.skip_settings();
        self.ignore_limit = self.backend.ignore_limit_settings();
        if self.prov_ui.draft.is_none() {
            self.sync_prov_editors();
        }
        if let Some(Modal::Form(form)) = &mut self.modal {
            if form.editing.is_none()
                && form.provider == Provider::Codex
                && form.model == "gpt-5.1-codex"
            {
                if let Some(codex) = self
                    .providers
                    .iter()
                    .find(|p| p.cfg.provider == Provider::Codex)
                {
                    if !codex.models.is_empty()
                        && !codex
                            .models
                            .iter()
                            .any(|m| m.eq_ignore_ascii_case("gpt-5.1-codex"))
                    {
                        let next = codex.cfg.default_model.trim();
                        form.model = if !next.is_empty() {
                            next.to_owned()
                        } else {
                            codex.models.first().cloned().unwrap_or_default()
                        };
                    }
                }
            }
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let ticked = matches!(message, Message::Tick);
        if let Message::WindowFocusIn(win, false) = &message {
            self.board_drag_hook(crate::board_drag::DragMsg::Unfocused(*win));
        }
        let was_bots = self.screen == Screen::Bots;
        let task = self.update_main(message);
        if was_bots && self.screen != Screen::Bots {
            self.bots.cancel();
        }
        self.undo_doc_sync();
        if !ticked {
            self.undo_scope_sync();
        }
        self.activity_sync();
        self.app_capture_sync();
        let mut tasks = vec![task];
        tasks.extend(self.overlay_sync(ticked));
        tasks.extend(self.popout_sync());
        Task::batch(tasks)
    }

    fn update_main(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Bots(crate::bots::Action::Audit(on)) => {
                self.bots.audit = on;
                self.update_nav(Message::Nav(Screen::EventLog))
            }
            Message::Bots(action) => {
                let reset_scroll = matches!(
                    action,
                    crate::bots::Action::Home
                        | crate::bots::Action::Access(_)
                        | crate::bots::Action::New(_)
                        | crate::bots::Action::EditGrant(_)
                );
                self.bots.update(action, &mut *self.backend);
                if reset_scroll {
                    return iced::widget::operation::snap_to(
                        "bot-scroll",
                        iced::widget::operation::RelativeOffset::START,
                    );
                }
                Task::none()
            }
            Message::Tick => self.update_tick(message),
            Message::ToggleTheme
            | Message::Nav(..)
            | Message::Escape
            | Message::PickFolder
            | Message::FolderPicked(..)
            | Message::OpenRecent(..)
            | Message::ForgetRecent(..)
            | Message::Recheck
            | Message::TabPress(..)
            | Message::TabEnter(..)
            | Message::DragEnd
            | Message::TabClose(..)
            | Message::CloseTabConfirmed(..)
            | Message::CloseActiveTab
            | Message::CycleTab(..)
            | Message::TabMenu(..)
            | Message::OpenFolderDialog
            | Message::OpenFolderPath(..)
            | Message::OpenFolderBrowse
            | Message::OpenFolderPicked(..)
            | Message::OpenFolderGo(..)
            | Message::ReopenClosed(..)
            | Message::ReopenLast
            | Message::MoveTabToWindow(..)
            | Message::TabCopyPath(..)
            | Message::TabShowInExplorer(..)
            | Message::FocusMovedTab(..)
            | Message::QuitConfirmed
            | Message::WindowResized(..) => self.update_nav(message),
            Message::FloorWin(win, m) => self.update_moved_win(win, m),
            Message::MovedOpened(win) => {
                self.app_handle_task(crate::appcapture::AppWin::Moved(win))
            }
            Message::SelectAgent(..)
            | Message::OpenDetail(..)
            | Message::OpenQueue(..)
            | Message::SetFilter(..)
            | Message::FilterText(..)
            | Message::ToggleArchived
            | Message::PaneResized(..)
            | Message::Archive(..)
            | Message::Restore(..)
            | Message::Remove(..)
            | Message::RemoveGo
            | Message::Restart(..)
            | Message::StartFresh(..)
            | Message::SleepAgent(..)
            | Message::SleepConfirmGo
            | Message::WakeAgent(..)
            | Message::StartAllAgents
            | Message::OpenHandoffLead
            | Message::OpenHandoffWorker(..)
            | Message::StartHandedOffAsk(..)
            | Message::StartHandedOffConfirmGo
            | Message::Handoff(..)
            | Message::Clear(..)
            | Message::ClearGo
            | Message::ClearClose
            | Message::ClearOpenHandoff => self.update_floor(message),
            Message::MemFile(..)
            | Message::MemSource(..)
            | Message::MemSearch(..)
            | Message::MemCompact(..)
            | Message::MemRefresh(..)
            | Message::MemCapOpen
            | Message::MemCapEdit(..)
            | Message::MemCapSave
            | Message::SkillPath(..)
            | Message::SkillBrowse
            | Message::SkillPicked(..)
            | Message::SkillInstall(..)
            | Message::SkillSelect(..)
            | Message::SkillRemoveAsk(..)
            | Message::SkillRemove(..)
            | Message::StopTemp(..) => self.update_memory(message),
            Message::NewAgent
            | Message::EditAgent(..)
            | Message::Form(..)
            | Message::OpenCompose(..)
            | Message::CloseModal
            | Message::DetailTab(..)
            | Message::MsgDir(..)
            | Message::MsgSearch(..)
            | Message::MsgAct(..)
            | Message::SelectMsg(..) => self.update_detail(message),
            Message::Composer(m) => self.update_composer(m),
            Message::ComposerIn(origin, agent, m) => self.update_composer_in(origin, agent, m),
            Message::WindowShortcut(win, s) => {
                if self.is_main_win(win) {
                    return self.update_shortcut(Message::Shortcut(s));
                }
                if self.moved_windows.contains_key(&win) {
                    return self.moved_win_shortcut(win, s);
                }
                Task::none()
            }
            Message::WindowEscape(win) => {
                self.board_drag_hook(crate::board_drag::DragMsg::Escape(win));
                if self.is_main_win(win) {
                    return self.update_nav(Message::Escape);
                }
                if self.moved_windows.contains_key(&win) {
                    return self.moved_win_escape(win);
                }
                if let Some(floor) = self
                    .popout
                    .as_ref()
                    .filter(|p| p.win == win)
                    .map(|p| p.floor)
                {
                    if self.voice.stage.matches_win(Some(win), self.main_win) {
                        self.voice_cancel();
                    } else if let Some(pop_tab_key) = self.tab_key_of_floor(floor) {
                        self.composer.close_history_popovers(pop_tab_key);
                    }
                }
                Task::none()
            }
            Message::WindowCycleTab(win, fwd) => {
                if self.is_main_win(win) {
                    return self.update_nav(Message::CycleTab(fwd));
                }
                Task::none()
            }
            Message::WindowOpenFolderShortcut(win) => {
                if self.is_main_win(win) {
                    return self.update_nav(Message::OpenFolderDialog);
                }
                Task::none()
            }
            Message::WindowReopenLast(win) => {
                if self.is_main_win(win) {
                    return self.update_nav(Message::ReopenLast);
                }
                Task::none()
            }
            Message::WindowCloseTab(win) => {
                if self.is_main_win(win) {
                    return self.update_nav(Message::CloseActiveTab);
                }
                if self.moved_windows.contains_key(&win) {
                    return self.request_close_moved(win);
                }
                Task::none()
            }
            Message::WindowDragEnd(win) => {
                self.board_drag_hook(crate::board_drag::DragMsg::WindowEnd(win));
                if self.is_main_win(win) {
                    return self.update_nav(Message::DragEnd);
                }
                if self.moved_windows.contains_key(&win) {
                    self.moved_win_drag_end(win);
                    return Task::none();
                }
                if self.popout.as_ref().is_some_and(|p| p.win == win) {
                    self.composer_drag_end();
                }
                Task::none()
            }
            Message::WindowMovedIn(win, p) => {
                if self.moved_windows.contains_key(&win) {
                    self.moved_win_move(win, p);
                    return Task::none();
                }
                self.update_overlay(crate::overlay::OverlayMsg::Moved(win, p))
            }
            Message::WindowFileDragOver(win, on) => {
                if self.usage_win == Some(win) || self.overlay.win == Some(win) {
                    return Task::none();
                }
                let is_pop = self.popout.as_ref().is_some_and(|p| p.win == win);
                let is_moved = self.moved_windows.contains_key(&win);
                let is_main = self.is_main_win(win);
                if is_pop || is_moved || is_main {
                    if on {
                        self.composer.drag_win = Some(win);
                        if self.main_win.is_none() && is_main {
                            self.composer.drag_fallback = true;
                        }
                    } else {
                        if self.composer.drag_win == Some(win) {
                            self.composer.drag_win = None;
                        }
                        if self.main_win.is_none() && is_main {
                            self.composer.drag_fallback = false;
                        }
                    }
                }
                Task::none()
            }
            Message::WindowFileDropped(win, p) => {
                if self.composer.drag_win == Some(win) {
                    self.composer.drag_win = None;
                }
                if self.main_win.is_none() && self.is_main_win(win) {
                    self.composer.drag_fallback = false;
                }
                if self.usage_win == Some(win) || self.overlay.win == Some(win) {
                    return Task::none();
                }
                if let Some(mw) = self.moved_windows.get(&win) {
                    let (tab_key, floor, selected) = (mw.tab_key, mw.floor, mw.selected.clone());
                    let Some(agent) = selected else {
                        return Task::none();
                    };
                    return self.update_composer_in(
                        crate::composer::ComposerOrigin::Moved {
                            win,
                            tab_key,
                            floor,
                        },
                        agent,
                        crate::composer::ComposerMsg::Dropped(p),
                    );
                }
                if let Some(pop) = self.popout.as_ref().filter(|pop| pop.win == win) {
                    let (floor, agent) = (pop.floor, pop.agent.clone());
                    let tab_key = self
                        .tab_key_of_floor(floor)
                        .unwrap_or_else(|| self.tab_key());
                    return self.update_composer_in(
                        crate::composer::ComposerOrigin::Popout {
                            win,
                            tab_key,
                            floor,
                        },
                        agent,
                        crate::composer::ComposerMsg::Dropped(p),
                    );
                }
                if self.is_main_win(win) {
                    if self.screen == Screen::Prds
                        && self
                            .prd_ui_active()
                            .is_some_and(|ui| matches!(ui.stage, crate::prd::PrdStage::Editing))
                    {
                        return self.update_prd(crate::prd::PrdMsg::ImportImages(vec![p]));
                    }
                    return self.update_composer(crate::composer::ComposerMsg::Dropped(p));
                }
                Task::none()
            }
            Message::OpenLink(u) => {
                crate::app::update::open_link(&u);
                Task::none()
            }
            Message::Chat(m) => self.update_chat(m),
            Message::Activity(m) => self.update_activity(m),
            Message::Auto(m) => self.update_auto(m),
            Message::Media(m) => self.update_media(m),
            Message::Overlay(m) => self.update_overlay(m),
            Message::Voice(m) => self.update_voice(m),
            Message::WindowResizedIn(..)
            | Message::WindowFocusIn(..)
            | Message::CloseRequested(..)
            | Message::MainOpened
            | Message::AppHandle(..)
            | Message::TermDockSet(..)
            | Message::TermPopOut(..)
            | Message::TermDockBack
            | Message::PopOpened
            | Message::UsageOpen
            | Message::UsageClose
            | Message::UsageOpened
            | Message::ComposerResizeStart
            | Message::ComposerResizeMove(..)
            | Message::ComposerResizeReset
            | Message::PopKey(..)
            | Message::PopFocus(..)
            | Message::PopResized { .. }
            | Message::PopPaste
            | Message::PopPasteText(..)
            | Message::PopRestore(..)
            | Message::PopRestart(..)
            | Message::PopStartFresh(..)
            | Message::PopQueuePauseToggle(..)
            | Message::PopWakeAgent(..)
            | Message::PopSleepAgent(..)
            | Message::PopOpenHandoffLead
            | Message::PopOpenHandoffWorker(..)
            | Message::PopStartHandedOffAsk(..)
            | Message::PopOpenDetail(..)
            | Message::PopOpenProviders => self.update_popout(message),
            Message::WindowFocus(on) => {
                self.chat_ui.focused = on;
                if !on {
                    // F16.8d: the recording stops and what was said is transcribed.
                    self.voice_stop_if_win(self.main_win);
                }
                if on {
                    self.chat_mark_visible();
                }
                Task::none()
            }
            Message::QueueEditStart { .. }
            | Message::QueueEditAction(..)
            | Message::QueueEditSave
            | Message::QueueEditRemoveAtt(..)
            | Message::QueueEditCancel
            | Message::QueueEditPickFiles
            | Message::QueueEditPicked(..)
            | Message::QueueEditPickFolder
            | Message::QueueEditPickedFolder(..)
            | Message::QueueItemOp { .. }
            | Message::QueuePauseToggle(..)
            | Message::QueueHistory
            | Message::QueueCopy { .. } => self.update_queue(message),
            Message::BoardSelect(..)
            | Message::BoardSelectOpen(..)
            | Message::BoardMove { .. }
            | Message::BoardWho(..)
            | Message::BoardFilter(..)
            | Message::BoardShowDone
            | Message::BoardPrdFilter(..)
            | Message::BoardViewMode(..)
            | Message::BoardToggleStrip
            | Message::BoardToggleArchivedPrds
            | Message::BoardTogglePrdGroup(..)
            | Message::BoardPrd { .. }
            | Message::NewCardOpenForPrd(..)
            | Message::BoardAssignee { .. }
            | Message::BoardPriority { .. }
            | Message::BoardTitle(..)
            | Message::BoardDeps(..)
            | Message::BoardDepsSave
            | Message::BoardTitleSave
            | Message::NewCardOpen
            | Message::NewCard(..)
            | Message::PrefixOpen
            | Message::PrefixEdit(..)
            | Message::PrefixSave
            | Message::PlanSource(..)
            | Message::PlanDevelopWithLead(..)
            | Message::AskOpen { .. }
            | Message::AskSearch(..)
            | Message::AskOption(..)
            | Message::AskQuick(..)
            | Message::AskEditor(..)
            | Message::AskSend
            | Message::AskResend { .. }
            | Message::Retry(..) => self.update_board(message),
            Message::ProvSelect(..)
            | Message::ProvEdit(..)
            | Message::ProvEnvEdit(..)
            | Message::ProvSave
            | Message::ProvDiscard
            | Message::ProvReset
            | Message::TrustFolders(..)
            | Message::QueueContinueOnFailure(..)
            | Message::SetAutoSleep(..)
            | Message::AutoSleepDraft(..)
            | Message::AutoSleepCommit
            | Message::SetSleepBackgroundTabs(..)
            | Message::Prov(..)
            | Message::SkipToggle(..)
            | Message::SkipAll(..)
            | Message::IgnoreLimitToggle(..)
            | Message::SetTempsAllowed(..)
            | Message::CapStep(..)
            | Message::StartHeld(..)
            | Message::DiscardHeld(..) => self.update_settings(message),
            Message::TermKey(..)
            | Message::TermFocus(..)
            | Message::TermResized { .. }
            | Message::TermPaste
            | Message::PasteText(..)
            | Message::TermCopy(..)
            | Message::TermFindOpen
            | Message::TermFindClose
            | Message::TermFindQuery(..)
            | Message::TermFindStep(..)
            | Message::TermOpen(..)
            | Message::TermClose => self.update_terminal(message),
            Message::FleetLive(..)
            | Message::FleetSort(..)
            | Message::FleetJson
            | Message::GuardDraft(..)
            | Message::GuardCommit(..)
            | Message::GuardStep(..)
            | Message::Guard(..)
            | Message::ResumeAsk(..)
            | Message::ResumeNow(..)
            | Message::ResumeRaise(..)
            | Message::LogGuardrails
            | Message::LogQuery(..)
            | Message::LogAgent(..)
            | Message::LogRange(..)
            | Message::LogKind(..)
            | Message::LogGroup(..)
            | Message::LogReset
            | Message::LogTail(..)
            | Message::LogSelect(..)
            | Message::LogScrolled(..)
            | Message::LogShowNew
            | Message::LogCopy(..)
            | Message::LogExport
            | Message::LogExported(..)
            | Message::DismissError => self.update_monitor(message),
            Message::Fault(m) => self.update_fault(m),
            Message::WinMaximized(..)
            | Message::WinPosition(..)
            | Message::OpenDataFolder(..)
            | Message::OpenAbout => self.update_window(message),
            Message::Shortcut(..) | Message::JumpQuery(..) | Message::JumpGo(..) => {
                self.update_shortcut(message)
            }
            Message::Workflow(m) => self.update_workflow(m),
            Message::Prd(m) => self.update_prd(m),
            Message::PrdAi(m) => self.update_prd_ai(m),
            Message::AiJob(m) => self.update_ai_job(m),
            Message::BoardDrag(m) => self.update_board_drag(m),
            Message::Undo(m) => self.update_undo(m),
            Message::AgentsScroll(m) => self.update_agents_scroll(m),
        }
    }

    fn update_form(&mut self, m: FormMsg) -> Task<Message> {
        // Messages that do not need the form borrowed first.
        match &m {
            FormMsg::Recheck => {
                self.backend.provider_cmd(ProviderCmd::CheckAll);
                return Task::none();
            }
            FormMsg::LoginTerminal(p) => {
                self.backend.provider_cmd(ProviderCmd::LoginInTerminal(*p));
                return Task::none();
            }
            FormMsg::OpenProviders => {
                self.modal = None;
                self.screen = Screen::Providers;
                return Task::none();
            }
            FormMsg::ConfirmBack => {
                if let Some(Modal::EditConfirm(c)) = self.modal.take() {
                    self.modal = Some(Modal::Form(Box::new(c.form)));
                }
                return Task::none();
            }
            FormMsg::ConfirmLater | FormMsg::ConfirmRestart => {
                if let Some(Modal::EditConfirm(c)) = self.modal.take() {
                    let id = c.spec.id.clone();
                    self.send(crate::cmd::update_agent(&c.spec));
                    if matches!(m, FormMsg::ConfirmRestart) {
                        if let Some(fid) = self.active_floor_id() {
                            self.restart_pending.remove(&(fid, id.clone()));
                        }
                        self.send(EngineCommand::RestartAgent(id));
                    } else if let Some(fid) = self.active_floor_id() {
                        self.restart_pending.insert((fid, id));
                    }
                }
                return Task::none();
            }
            _ => {}
        }
        let providers = self.providers.clone();
        let Some(Modal::Form(form)) = &mut self.modal else {
            return Task::none();
        };
        match m {
            FormMsg::Name(s) => form.set_name(s),
            FormMsg::Id(s) => form.set_id(s),
            FormMsg::Cwd(s) => form.cwd = s,
            FormMsg::Browse => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Working folder")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    |p| Message::Form(FormMsg::Picked(p)),
                );
            }
            FormMsg::Picked(p) => {
                if let Some(p) = p {
                    form.cwd = p.display().to_string();
                }
            }
            FormMsg::Provider(p) => form.set_provider(p, &providers),
            FormMsg::Model(s) => form.model = s,
            FormMsg::Role(s) => form.role = s,
            FormMsg::Goal(a) => form.goal.perform(a),
            FormMsg::Permission(p) => form.permission = p,
            FormMsg::SkipOverride(o) => form.skip_override = o,
            FormMsg::StartNow(b) => form.start_now = b,
            FormMsg::ArchiveAgent => {
                if let Some(id) = form.editing.clone() {
                    self.modal = None;
                    self.send(EngineCommand::ArchiveAgent(id));
                }
            }
            FormMsg::Submit => {
                let existing: Vec<String> = self
                    .floor
                    .as_ref()
                    .map(|f| f.agents.iter().map(|a| a.id.clone()).collect())
                    .unwrap_or_default();
                form.show_errors = true;
                if form.validate(&existing).is_empty() {
                    let mut spec = form.spec();
                    let editing = form.editing.is_some();
                    // Not logged in: the agent is saved but not started (plan 3.7).
                    let blocked = providers
                        .iter()
                        .find(|p| p.cfg.provider == spec.provider)
                        .is_some_and(|p| !p.can_start());
                    if blocked {
                        spec.start_now = false;
                    }
                    let changes = self
                        .floor
                        .as_ref()
                        .and_then(|f| f.agents.iter().find(|a| a.id == spec.id))
                        .filter(|a| editing && !a.is_archived())
                        .map(|a| form.restart_changes(a, &self.skip, &providers))
                        .unwrap_or_default();
                    if !changes.is_empty() {
                        if let Some(Modal::Form(f)) = self.modal.take() {
                            self.modal = Some(Modal::EditConfirm(Box::new(EditConfirm {
                                form: *f,
                                spec,
                                changes,
                            })));
                        }
                        return Task::none();
                    }
                    self.modal = None;
                    self.send(if editing {
                        crate::cmd::update_agent(&spec)
                    } else {
                        crate::cmd::create_agent(&spec)
                    });
                }
            }
            FormMsg::Recheck
            | FormMsg::LoginTerminal(_)
            | FormMsg::OpenProviders
            | FormMsg::ConfirmBack
            | FormMsg::ConfirmLater
            | FormMsg::ConfirmRestart => {}
        }
        Task::none()
    }

    /// The question the Ask me screen shows now.
    fn current_ask(&self) -> Option<&AskItem> {
        self.ask_ui.current(&self.floor.as_ref()?.board)
    }

    /// Replace the depends-on list of the selected card with the keys typed in the draft.
    fn save_deps(&mut self) {
        let Some((card, text)) = self.board_ui.deps_draft.clone() else {
            return;
        };
        let keys: Vec<String> = text
            .split([',', ' '])
            .map(|d| d.trim().to_uppercase())
            .filter(|d| !d.is_empty())
            .collect();
        let bad = self.floor.as_ref().and_then(|f| {
            keys.iter()
                .find(|k| k.eq_ignore_ascii_case(&card) || f.board.card(k).is_none())
                .cloned()
        });
        if let Some(k) = bad {
            self.error = Some(format!(
                "Cannot depend on {k}: the card must exist and differ from {card}."
            ));
            return;
        }
        self.board_ui.deps_draft = None;
        self.send(crate::cmd::board_edit(card, None, None, None, Some(keys)));
    }

    fn update_new_card(&mut self, m: NewCardMsg) {
        let Some(Modal::NewCard(c)) = &mut self.modal else {
            return;
        };
        match m {
            NewCardMsg::Title(s) => c.title = s,
            NewCardMsg::Assignee(s) => c.assignee = s,
            NewCardMsg::Priority(p) => c.priority = p,
            NewCardMsg::Deps(s) => c.deps = s,
            NewCardMsg::Status(s) => c.status = s,
            NewCardMsg::Prd(p) => c.prd = p,
            NewCardMsg::Submit => {
                c.show_errors = true;
                let c = (**c).clone();
                if c.error(self).is_none() {
                    self.modal = None;
                    let assignee =
                        (c.assignee != screens::board::UNASSIGNED).then(|| c.assignee.clone());
                    self.send(crate::cmd::board_create_with_prd(
                        c.title.trim().to_string(),
                        c.status,
                        assignee,
                        Some(c.priority),
                        c.dep_keys(),
                        c.prd,
                    ));
                }
            }
        }
    }
}

/// Helper for tab-bar drag and per-tab context menu: reports press, right-press, and enter.
pub fn tab_area<'a>(content: impl Into<Element<'a, Message>>, key: TabKey) -> Element<'a, Message> {
    mouse_area(content)
        .on_press(Message::TabPress(key))
        .on_right_press(Message::TabMenu(Some(TabMenu::Tab(key))))
        .on_enter(Message::TabEnter(key))
        .into()
}
