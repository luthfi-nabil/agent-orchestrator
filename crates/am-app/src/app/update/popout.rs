//! Terminal placement (milestone 14): the dock side in the agent view (Bottom or Right, saved in
//! `ui.json`) and the terminal in its own window. The PTY stays owned by the engine; the window
//! shows the screen the adapter streams (`Backend::watch_terminal_extra`) and sends keys through
//! `Backend::term_input`. Nothing here talks to the engine except through the backend.

use crate::app::*;
use crate::term;
use crate::uiprefs;
use iced::window;
use iced::Task;

impl App {
    pub(crate) fn update_popout(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowResizedIn(id, size) => {
                if self.overlay.win == Some(id) {
                    return self.update_overlay(crate::overlay::OverlayMsg::Resized(id, size));
                }
                if self.moved_windows.contains_key(&id) {
                    return self.moved_win_resize(id, size);
                }
                if self.main_win.is_none_or(|m| m == id) {
                    return self.update_main(Message::WindowResized(size));
                }
            }
            Message::WindowFocusIn(id, on) => {
                if on {
                    self.focused_win = Some(id);
                } else if self.focused_win == Some(id) {
                    self.focused_win = None;
                }
                if !on {
                    self.voice_stop_if_win(Some(id));
                }
                if self.overlay.win == Some(id) {
                    return Task::none();
                }
                if self.moved_windows.contains_key(&id) {
                    self.moved_win_focus(id, on);
                    return Task::none();
                }
                if self.is_main_win(id) {
                    return self.update_main(Message::WindowFocus(on));
                }
            }
            Message::UsageOpen => return self.usage_open(),
            Message::UsageClose => return self.usage_close(),
            Message::MainOpened => return self.app_handle_task(crate::appcapture::AppWin::Main),
            Message::PopOpened => return self.app_handle_task(crate::appcapture::AppWin::Pop),
            Message::AppHandle(which, h) => return self.app_handle(which, h),
            Message::UsageOpened => {}
            Message::ComposerResizeStart => {
                let start = self.composer_h.unwrap_or_else(|| self.composer_auto_h());
                self.composer_drag = Some((None, start));
            }
            Message::ComposerResizeMove(y) => self.composer_resize_move(y),
            Message::ComposerResizeReset => {
                self.composer_drag = None;
                self.composer_h = None;
                self.save_composer_h();
            }
            Message::CloseRequested(id) => {
                // The suggestions window goes first: closing it only returns to the panel (F19.4f).
                if self.overlay.win == Some(id) {
                    return self.overlay_close();
                }
                if self.usage_win == Some(id) {
                    return self.usage_close();
                }
                if self.popout.as_ref().is_some_and(|p| p.win == id) {
                    return self.dock_back();
                }
                if self.moved_windows.contains_key(&id) {
                    return self.rejoin_moved_window(id);
                }
                // Any other window (the suggestions window, M11-F05) closes alone; only the main
                // window asks to quit (a running recording asks first, M10-F03).
                if self.main_win.is_some_and(|m| m != id) {
                    return iced::window::close(id);
                }
                return self.update_main(Message::Media(crate::media::MediaMsg::QuitRequested));
            }
            Message::TermDockSet(dock) => {
                if dock != self.term_dock {
                    self.term_dock = dock;
                    self.panes = build_panes(dock);
                    // Tests and the demo never write the user's real preferences file.
                    if self.win_save && !cfg!(test) {
                        if let Err(e) = uiprefs::save_dock(&uiprefs::default_path(), dock) {
                            eprintln!("cannot save the terminal dock: {e}");
                        }
                    }
                }
            }
            Message::TermPopOut(agent) => {
                if let Some(floor) = self.active_floor_id() {
                    return self.pop_out(floor, agent);
                }
            }
            Message::TermDockBack => return self.dock_back(),
            Message::PopKey(bytes) => {
                if let Some((floor, agent)) =
                    self.popout.as_ref().map(|p| (p.floor, p.agent.clone()))
                {
                    self.backend.term_input(floor, &agent, bytes);
                }
            }
            Message::PopFocus(f) => {
                if let Some(p) = &mut self.popout {
                    p.focused = f;
                }
            }
            Message::PopResized { cols, rows } => {
                if let Some(p) = &mut self.popout {
                    p.grid = (cols, rows);
                    let (floor, agent) = (p.floor, p.agent.clone());
                    self.backend.term_resize(floor, &agent, cols, rows);
                }
            }
            Message::PopPaste => return iced::clipboard::read().map(Message::PopPasteText),
            Message::PopPasteText(Some(s)) => {
                if let Some((floor, agent)) =
                    self.popout.as_ref().map(|p| (p.floor, p.agent.clone()))
                {
                    self.backend
                        .term_input(floor, &agent, term::paste_bytes(&s));
                }
            }
            Message::PopRestore(id) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.backend.send(floor, EngineCommand::RestoreAgent(id));
                }
            }
            Message::PopRestart(id) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.restart_agent_in(floor, id);
                }
            }
            Message::PopStartFresh(id) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.start_fresh_in(floor, id);
                }
            }
            Message::PopQueuePauseToggle(agent) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.toggle_queue_pause_in(floor, agent);
                }
            }
            Message::PopWakeAgent(id) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.wake_agent_in(floor, id);
                }
            }
            Message::PopSleepAgent(id) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.sleep_agent_in(floor, id, false);
                }
            }
            Message::PopOpenHandoffLead => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.open_handoff_lead_in(floor);
                }
            }
            Message::PopOpenHandoffWorker(id) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.open_handoff_worker_in(floor, id);
                }
            }
            Message::PopStartHandedOffAsk(id) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    self.open_start_handed_off_in(floor, id);
                }
            }
            Message::PopOpenDetail(id) => {
                if let Some(floor) = self.popout.as_ref().map(|p| p.floor) {
                    if let Some(win) = self
                        .moved_windows
                        .iter()
                        .find(|(_, mw)| mw.floor == floor)
                        .map(|(&w, _)| w)
                    {
                        let task = self
                            .update_moved_win(win, crate::moved_win::FloorWinMsg::SelectAgent(id));
                        return Task::batch([task, iced::window::gain_focus(win)]);
                    }
                    if self.active_floor_id() != Some(floor) {
                        if let Some(idx) = self.tabs.iter().position(|t| t.id == Some(floor)) {
                            self.activate(idx);
                        }
                    }
                    self.select(Some(id.clone()));
                    self.detail_tab = DetailTab::Terminal;
                    self.screen = Screen::Detail(id);
                    self.term_focused = false;
                    if let Some(main) = self.main_win {
                        return iced::window::gain_focus(main);
                    }
                }
            }
            Message::PopOpenProviders => {
                if self.screen != Screen::Providers {
                    self.prov_ui.skip_note = false;
                }
                self.screen = Screen::Providers;
                self.term_focused = false;
                if let Some(main) = self.main_win {
                    return iced::window::gain_focus(main);
                }
            }
            _ => {}
        }
        Task::none()
    }

    /// Open the usage window, or bring the open one forward.
    fn usage_open(&mut self) -> Task<Message> {
        if let Some(w) = self.usage_win {
            return window::gain_focus(w);
        }
        let (win, open) = window::open(window::Settings {
            size: iced::Size::new(820.0, 640.0),
            min_size: Some(iced::Size::new(560.0, 360.0)),
            icon: crate::window_icon(),
            exit_on_close_request: false,
            ..Default::default()
        });
        self.usage_win = Some(win);
        open.map(|_| Message::UsageOpened)
    }

    fn usage_close(&mut self) -> Task<Message> {
        match self.usage_win.take() {
            Some(w) => window::close(w),
            None => Task::none(),
        }
    }

    /// Height of the composer box now when the user has not set one: what the text asks for.
    fn composer_auto_h(&self) -> f32 {
        let lines = self
            .selected
            .as_ref()
            .and_then(|id| self.composer.drafts.get(&(self.tab_key(), id.clone())))
            .map_or(1, |d| d.text.line_count());
        crate::screens::composer::auto_height(lines)
    }

    /// The pointer moved to `y` while the grip is held: up grows the box, down shrinks it.
    pub(crate) fn composer_resize_move(&mut self, y: f32) {
        let Some((start_y, start_h)) = self.composer_drag else {
            return;
        };
        match start_y {
            None => self.composer_drag = Some((Some(y), start_h)),
            Some(y0) => {
                self.composer_h = Some(crate::screens::composer::clamp_height(
                    start_h + (y0 - y),
                    self.win_size.height,
                ));
            }
        }
    }

    /// The button came up: the drag ends and the height is remembered.
    pub(crate) fn composer_drag_end(&mut self) {
        if self.composer_drag.take().is_some() && self.composer_h.is_some() {
            self.save_composer_h();
        }
    }

    fn save_composer_h(&self) {
        // Tests and the demo never write the user's real preferences file.
        if self.win_save && !cfg!(test) {
            if let Err(e) = uiprefs::save_composer_h(&uiprefs::default_path(), self.composer_h) {
                eprintln!("cannot save the composer height: {e}");
            }
        }
    }

    /// Open the terminal window for `agent` on `floor` (or switch the open one to it).
    pub(crate) fn pop_out(&mut self, floor: FloorId, agent: String) -> Task<Message> {
        if Some(floor) == self.active_floor_id() {
            if self.drawer.as_deref() == Some(agent.as_str()) {
                self.drawer = None;
            }
            self.term_focused = false;
        }
        if let Some(prev_floor) = self
            .popout
            .as_ref()
            .filter(|p| p.floor != floor)
            .map(|p| p.floor)
        {
            self.backend.watch_terminal_extra(prev_floor, None);
        }
        self.backend
            .watch_terminal_extra(floor, Some(agent.clone()));
        if let Some(p) = &mut self.popout {
            // Already open: show this agent in it.
            p.agent = agent;
            p.floor = floor;
            return Task::none();
        }
        // S12: while the app is hidden from screen sharing, the window opens hidden and is shown
        // only after its handle has come and the switch is applied (`app_handle`).
        let hidden = self.app_capture_wanted();
        let (win, open) = window::open(window::Settings {
            size: iced::Size::new(960.0, 640.0),
            min_size: Some(iced::Size::new(520.0, 360.0)),
            icon: crate::window_icon(),
            exit_on_close_request: false,
            visible: !hidden,
            ..Default::default()
        });
        self.popout = Some(PopOut {
            win,
            floor,
            agent,
            grid: self.term_grid,
            focused: true,
            shown: !hidden,
        });
        open.map(|_| Message::PopOpened)
    }

    /// Close the terminal window; the terminal shows in the agent view again.
    fn dock_back(&mut self) -> Task<Message> {
        let Some(p) = self.popout.take() else {
            return Task::none();
        };
        self.app_capture_pop_closed();
        self.backend.watch_terminal_extra(p.floor, None);
        if Some(p.floor) == self.active_floor_id() && self.selected.as_deref() == Some(&p.agent) {
            let (cols, rows) = self.term_grid;
            self.backend.term_resize(p.floor, &p.agent, cols, rows);
        } else if let Some(mw) = self
            .moved_windows
            .values()
            .find(|mw| mw.floor == p.floor && mw.selected.as_deref() == Some(&p.agent))
        {
            let (cols, rows) = mw.term_grid;
            self.backend.term_resize(p.floor, &p.agent, cols, rows);
        }
        window::close(p.win)
    }

    /// After every update: the window follows its floor. Another tab in front (when not in a
    /// moved window), or an agent that is gone, docks the terminal back.
    pub(crate) fn popout_sync(&mut self) -> Option<Task<Message>> {
        let p = self.popout.as_ref()?;
        let visible = self.is_floor_visible_without_popout(p.floor);
        let agent_gone = self
            .floor_snapshot_by_id(p.floor)
            .is_some_and(|f| !f.agents.iter().any(|a| a.id == p.agent));
        (!visible || agent_gone).then(|| self.dock_back())
    }
}
