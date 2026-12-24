//! Lifecycle and window-scoped event routing for moved reduced floor windows
//! (M24b-F04, plan-m24b.md §5.1–§5.5; criteria M24b.2, M24b.4–M24b.7).

use std::time::{Duration, Instant};

use iced::Task;

use crate::app::*;
use crate::bridge::EngineCommand;
use crate::model::*;
use crate::moved_win::{
    fit_moved_window, load_moved_place, save_moved_place, FloorWinMsg, MovedFloorWin, MovedModal,
    OpenInMainTarget, MOVED_MIN_H, MOVED_MIN_W, REJOIN_HIGHLIGHT_SECS, SAVE_AFTER_TICKS,
};
use crate::shortcuts::Shortcut;
use crate::term;

impl App {
    /// Move `key` out of the main tab bar into its own reduced floor window.
    pub(crate) fn move_tab_to_window(&mut self, key: TabKey) -> Task<Message> {
        self.tab_menu = None;
        if self.main_visible_tab_count() <= 1 || self.is_tab_moved(key) {
            return Task::none();
        }
        let Some(i) = self.tab_index(key) else {
            return Task::none();
        };
        let Some(fid) = self.tabs[i].id else {
            return Task::none();
        };

        if i == self.active {
            let Some(next_i) = self
                .tabs
                .iter()
                .enumerate()
                .find(|(j, t)| *j != i && !self.is_tab_moved(t.key))
                .map(|(j, _)| j)
            else {
                return Task::none();
            };
            self.activate(next_i);
        } else {
            self.backend.start_floor(fid);
        }

        let folder = self.tabs[i].path.display().to_string();
        let saved = if self.win_save && !cfg!(test) {
            load_moved_place(&am_core::appstate::default_path(), &folder)
        } else {
            None
        };
        let place = fit_moved_window(
            saved,
            &crate::win::monitors(),
            crate::winstate::virtual_screen(),
        );
        let selected = self.tabs[i].selected.clone().or_else(|| {
            self.tabs[i].snap.as_ref().and_then(|s| {
                s.agents
                    .iter()
                    .find(|a| a.kind == AgentKind::Lead)
                    .or_else(|| s.agents.first())
                    .map(|a| a.id.clone())
            })
        });
        let hidden = self.app_capture_wanted();
        let position = match (place.x, place.y) {
            (Some(x), Some(y)) => iced::window::Position::Specific(iced::Point::new(x, y)),
            _ => iced::window::Position::Centered,
        };
        let (win, open) = iced::window::open(iced::window::Settings {
            size: iced::Size::new(place.w, place.h),
            position,
            maximized: place.maximized,
            min_size: Some(iced::Size::new(MOVED_MIN_W, MOVED_MIN_H)),
            icon: crate::window_icon(),
            exit_on_close_request: false,
            visible: !hidden,
            ..Default::default()
        });
        let mw = MovedFloorWin::new(win, key, fid, selected.clone(), place, !hidden);
        let (cols, rows) = mw.term_grid;
        self.moved_windows.insert(win, mw);
        self.app_capture
            .moved
            .insert(win, crate::appcapture::CaptureWin::default());

        if self.tabs[i].ready {
            if let Some(ref aid) = selected {
                let is_pop = crate::screens::popout::is_popped(self, fid, aid);
                self.backend.watch_terminal(fid, Some(aid.clone()));
                if !is_pop {
                    self.backend.term_resize(fid, aid, cols, rows);
                }
                self.ensure_prompt_history_for(fid, aid);
            }
        }
        open.map(move |_| Message::MovedOpened(win))
    }

    fn detach_moved_window(&mut self, win: iced::window::Id) -> Option<MovedFloorWin> {
        let mw = self.moved_windows.remove(&win)?;
        self.flush_moved_place(&mw);
        self.app_capture_moved_closed(win);
        if self.composer.drag_win == Some(win) {
            self.composer.drag_win = None;
        }
        if self.focused_win == Some(win) {
            self.focused_win = self.main_win;
        }
        self.voice_stop_if_win(Some(win));
        Some(mw)
    }

    fn finish_rejoin(&mut self, mw: &MovedFloorWin, win: iced::window::Id) -> Task<Message> {
        self.rejoin_highlight = Some((
            mw.tab_key,
            Instant::now() + Duration::from_secs(REJOIN_HIGHLIGHT_SECS),
        ));
        let mut tasks = vec![iced::window::close(win)];
        if let Some(main) = self.main_win {
            tasks.push(iced::window::gain_focus(main));
        }
        Task::batch(tasks)
    }

    /// Return a moved folder window back to its exact original slot in the main tab bar.
    pub(crate) fn rejoin_moved_window(&mut self, win: iced::window::Id) -> Task<Message> {
        let Some(mw) = self.detach_moved_window(win) else {
            return Task::none();
        };
        if let Some(i) = self.tab_index(mw.tab_key) {
            if mw.selected.is_some() {
                self.tabs[i].selected = mw.selected.clone();
            }
            self.activate(i);
            return self.finish_rejoin(&mw, win);
        }
        iced::window::close(win)
    }

    /// Auto-rejoin a moved folder window when the last visible main tab was just closed.
    pub(crate) fn rejoin_moved_after_active_closed(
        &mut self,
        win: iced::window::Id,
    ) -> Task<Message> {
        let Some(mw) = self.detach_moved_window(win) else {
            return Task::none();
        };
        if let Some(i) = self.tab_index(mw.tab_key) {
            if mw.selected.is_some() {
                self.tabs[i].selected = mw.selected.clone();
            }
            self.active = i;
            self.floor = self.tabs[i].snap.take();
            self.restore_view(i);
            self.tab_menu = None;
            if let Some(fid) = self.tabs[i].id {
                self.backend.activate_floor(fid);
            }
            return self.finish_rejoin(&mw, win);
        }
        iced::window::close(win)
    }

    /// Close a moved folder completely (stops its floor & agents, removes tab, closes window).
    pub(crate) fn close_moved_tab(&mut self, win: iced::window::Id) -> Task<Message> {
        let Some(mw) = self.detach_moved_window(win) else {
            return Task::none();
        };
        let task = self.close_tab(mw.tab_key);
        Task::batch([task, iced::window::close(win)])
    }

    /// Handle `Ctrl+W` inside a moved floor window: confirm inside that window if busy/recording.
    pub(crate) fn request_close_moved(&mut self, win: iced::window::Id) -> Task<Message> {
        let Some(key) = self.moved_windows.get(&win).map(|mw| mw.tab_key) else {
            return Task::none();
        };
        let Some(i) = self.tab_index(key) else {
            return Task::none();
        };
        if self.records_in(i) {
            if let Some(mw) = self.moved_windows.get_mut(&win) {
                mw.modal = Some(MovedModal::CloseRecording);
                mw.term_focused = false;
            }
            Task::none()
        } else if self.running_in(i) > 0 {
            if let Some(mw) = self.moved_windows.get_mut(&win) {
                mw.modal = Some(MovedModal::CloseTab);
                mw.term_focused = false;
            }
            Task::none()
        } else {
            self.close_moved_tab(win)
        }
    }

    pub(crate) fn focus_moved_tab(&mut self, key: TabKey) -> Task<Message> {
        self.tab_menu = None;
        if let Some(win) = self.moved_win_of_tab(key).map(|mw| mw.win) {
            return iced::window::gain_focus(win);
        }
        Task::none()
    }

    pub(crate) fn flush_moved_place(&self, mw: &MovedFloorWin) {
        if !self.win_save || cfg!(test) {
            return;
        }
        let Some(i) = self.tab_index(mw.tab_key) else {
            return;
        };
        let folder = self.tabs[i].path.display().to_string();
        if let Err(e) = save_moved_place(&am_core::appstate::default_path(), &folder, mw.place) {
            eprintln!("cannot save moved floor window placement: {e}");
        }
    }

    pub(crate) fn flush_all_moved_places(&self) {
        for mw in self.moved_windows.values() {
            self.flush_moved_place(mw);
        }
    }

    pub(crate) fn moved_win_tick(&mut self) {
        if let Some((_, until)) = self.rejoin_highlight {
            if Instant::now() >= until {
                self.rejoin_highlight = None;
            }
        }
        let mut to_flush = Vec::new();
        for (win, mw) in &mut self.moved_windows {
            if let Some(ticks) = mw.place_dirty {
                let next = ticks + 1;
                if next >= SAVE_AFTER_TICKS {
                    mw.place_dirty = None;
                    to_flush.push(*win);
                } else {
                    mw.place_dirty = Some(next);
                }
            }
        }
        for win in to_flush {
            if let Some(mw) = self.moved_windows.get(&win) {
                self.flush_moved_place(mw);
            }
        }
    }

    pub(crate) fn moved_win_resize(
        &mut self,
        win: iced::window::Id,
        size: iced::Size,
    ) -> Task<Message> {
        let Some(mw) = self.moved_windows.get_mut(&win) else {
            return Task::none();
        };
        mw.win_size = size;
        mw.window_w = size.width;
        if !mw.place.maximized && mw.shown && size.width >= 1.0 && size.height >= 1.0 {
            mw.normal_size = (mw.place.w, mw.place.h);
            mw.place.w = size.width.max(MOVED_MIN_W);
            mw.place.h = size.height.max(MOVED_MIN_H);
            mw.place_dirty = Some(0);
        }
        iced::window::is_maximized(win)
            .map(move |m| Message::FloorWin(win, FloorWinMsg::Maximized(m)))
    }

    pub(crate) fn moved_win_move(&mut self, win: iced::window::Id, pos: iced::Point) {
        if let Some(mw) = self.moved_windows.get_mut(&win) {
            if !mw.place.maximized && mw.shown && pos.x > -20000.0 && pos.y > -20000.0 {
                mw.place.x = Some(pos.x);
                mw.place.y = Some(pos.y);
                mw.place_dirty = Some(0);
            }
        }
    }

    pub(crate) fn moved_win_focus(&mut self, win: iced::window::Id, on: bool) {
        if !on {
            if let Some(mw) = self.moved_windows.get_mut(&win) {
                mw.term_focused = false;
            }
        }
    }

    pub(crate) fn moved_win_drag_end(&mut self, win: iced::window::Id) {
        if let Some(mw) = self.moved_windows.get_mut(&win) {
            if mw.composer_drag.take().is_some() && self.composer_h.is_some() {
                self.save_composer_h_for_moved();
            }
        }
    }

    fn save_composer_h_for_moved(&self) {
        if self.win_save && !cfg!(test) {
            if let Err(e) =
                crate::uiprefs::save_composer_h(&crate::uiprefs::default_path(), self.composer_h)
            {
                eprintln!("cannot save the composer height: {e}");
            }
        }
    }

    pub(crate) fn moved_win_shortcut(
        &mut self,
        win: iced::window::Id,
        s: Shortcut,
    ) -> Task<Message> {
        let Some(mw) = self.moved_windows.get_mut(&win) else {
            return Task::none();
        };
        if mw.term_focused && !s.works_in_terminal() {
            return Task::none();
        }
        match s {
            Shortcut::Composer => {
                mw.term_focused = false;
                let id = iced::widget::Id::from(format!("composer-box-{}", mw.tab_key));
                iced::widget::operation::focus(id)
            }
            Shortcut::Focus(forward) => {
                if forward {
                    iced::widget::operation::focus_next()
                } else {
                    iced::widget::operation::focus_previous()
                }
            }
            // Screen / NewAgent / Jump / Sheet / Errors / ActivitySearch never mutate main from a moved window.
            _ => Task::none(),
        }
    }

    pub(crate) fn moved_win_escape(&mut self, win: iced::window::Id) -> Task<Message> {
        if self.voice.stage.matches_win(Some(win), self.main_win) {
            self.voice_cancel();
            return Task::none();
        }
        let Some(tab_key) = self.moved_windows.get(&win).map(|mw| mw.tab_key) else {
            return Task::none();
        };
        if let Some(mw) = self.moved_windows.get_mut(&win) {
            if mw.modal.is_some() {
                mw.modal = None;
                return Task::none();
            }
            if mw.open_in_main_open {
                mw.open_in_main_open = false;
                return Task::none();
            }
        }
        if self.composer.close_history_popovers(tab_key) {
            return Task::none();
        }
        if let Some(mw) = self.moved_windows.get_mut(&win) {
            if mw.term_find.open {
                mw.term_find.open = false;
            }
        }
        Task::none()
    }

    pub(crate) fn update_moved_win(
        &mut self,
        win: iced::window::Id,
        msg: FloorWinMsg,
    ) -> Task<Message> {
        let Some((tab_key, floor, selected, term_grid)) = self
            .moved_windows
            .get(&win)
            .map(|mw| (mw.tab_key, mw.floor, mw.selected.clone(), mw.term_grid))
        else {
            return Task::none();
        };

        match msg {
            FloorWinMsg::AgentsScroll(m) => {
                use crate::agents_scroll::AgentsScrollMsg;
                let Some(mw) = self.moved_windows.get_mut(&win) else {
                    return Task::none();
                };
                return match m {
                    AgentsScrollMsg::Scrolled { x, y, .. } => mw.scroll.body_moved(x, y),
                    AgentsScrollMsg::Names { y } => mw.scroll.names_moved(y),
                    AgentsScrollMsg::Header { x } => mw.scroll.header_moved(x),
                    AgentsScrollMsg::Hover(id) => {
                        mw.scroll.hover = id;
                        Task::none()
                    }
                };
            }
            FloorWinMsg::SelectAgent(id) => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.selected = Some(id.clone());
                    mw.term_find.open = false;
                    mw.open_in_main_open = false;
                }
                let is_pop = crate::screens::popout::is_popped(self, floor, &id);
                self.backend.watch_terminal(floor, Some(id.clone()));
                if !is_pop {
                    self.backend
                        .term_resize(floor, &id, term_grid.0, term_grid.1);
                }
                self.ensure_prompt_history_for(floor, &id);
            }
            FloorWinMsg::PaneResized(ev) => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.panes.resize(ev.split, ev.ratio);
                }
            }
            FloorWinMsg::MoveBack => return self.rejoin_moved_window(win),
            FloorWinMsg::ToggleOpenInMain => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.open_in_main_open = !mw.open_in_main_open;
                }
            }
            FloorWinMsg::CloseOpenInMain => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.open_in_main_open = false;
                }
            }
            FloorWinMsg::OpenInMain(target) => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.open_in_main_open = false;
                }
                match target {
                    OpenInMainTarget::Screen(Screen::Providers) => {
                        if self.screen != Screen::Providers {
                            self.prov_ui.skip_note = false;
                        }
                        self.screen = Screen::Providers;
                        self.term_focused = false;
                        if let Some(main) = self.main_win {
                            return iced::window::gain_focus(main);
                        }
                    }
                    OpenInMainTarget::Screen(scr) => {
                        let task = self.rejoin_moved_window(win);
                        let open_log = scr == Screen::EventLog;
                        let open_fleet = scr == Screen::Fleet;
                        let open_workflow = scr == Screen::Workflow;
                        let open_prds = scr == Screen::Prds;
                        self.screen = scr;
                        self.term_focused = false;
                        if open_log {
                            self.read_log();
                        }
                        if open_fleet {
                            self.read_fleet();
                        }
                        if open_workflow {
                            self.ensure_workflow_screen_loaded();
                        }
                        if open_prds {
                            self.ensure_prd_screen_loaded();
                        }
                        return task;
                    }
                    OpenInMainTarget::DetailTab { agent, tab } => {
                        let task = self.rejoin_moved_window(win);
                        self.select(Some(agent.clone()));
                        self.screen = Screen::Detail(agent);
                        let _ = self.update_detail(Message::DetailTab(tab));
                        return task;
                    }
                    OpenInMainTarget::Prd(opt_id) => {
                        return self.open_prd_in_main(floor, opt_id, false);
                    }
                    OpenInMainTarget::PrdCreate => {
                        return self.open_prd_in_main(floor, None, true);
                    }
                }
            }
            FloorWinMsg::StartFresh(id) => self.start_fresh_in(floor, id),
            FloorWinMsg::Restore(id) => {
                self.backend.send(floor, EngineCommand::RestoreAgent(id));
            }
            FloorWinMsg::Restart(id) => self.restart_agent_in(floor, id),
            FloorWinMsg::SleepAgent(id) => self.sleep_agent_in(floor, id, false),
            FloorWinMsg::SleepConfirmGo => {
                let agent = if let Some(mw) = self.moved_windows.get_mut(&win) {
                    match mw.modal.take() {
                        Some(MovedModal::SleepConfirm { agent, .. }) => Some(agent),
                        other => {
                            mw.modal = other;
                            None
                        }
                    }
                } else {
                    None
                };
                if let Some(agent) = agent {
                    self.sleep_agent_in(floor, agent, true);
                }
            }
            FloorWinMsg::WakeAgent(id) => self.wake_agent_in(floor, id),
            FloorWinMsg::StartAllAgents => {
                self.backend.send(floor, EngineCommand::StartAllAgents);
            }
            FloorWinMsg::OpenHandoffLead => self.open_handoff_lead_in(floor),
            FloorWinMsg::OpenHandoffWorker(source) => self.open_handoff_worker_in(floor, source),
            FloorWinMsg::StartHandedOffAsk(agent) => self.open_start_handed_off_in(floor, agent),
            FloorWinMsg::StartHandedOffConfirmGo => {
                let confirm = if let Some(mw) = self.moved_windows.get_mut(&win) {
                    match mw.modal.take() {
                        Some(MovedModal::StartHandedOffConfirm(c)) => Some(c),
                        other => {
                            mw.modal = other;
                            None
                        }
                    }
                } else {
                    None
                };
                if let Some(c) = confirm {
                    self.confirm_start_handed_off(c.floor, c.agent);
                }
            }
            FloorWinMsg::Handoff(m) => return self.update_handoff_in_moved(win, m),
            FloorWinMsg::QueuePauseToggle(agent) => self.toggle_queue_pause_in(floor, agent),
            FloorWinMsg::PopOut(id) => return self.pop_out(floor, id),
            FloorWinMsg::TermKey(bytes) => {
                if let Some(agent) = selected {
                    self.backend.term_input(floor, &agent, bytes);
                }
            }
            FloorWinMsg::TermFocus(on) => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.term_focused = on && mw.modal.is_none();
                }
            }
            FloorWinMsg::TermResized { cols, rows } => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.term_grid = (cols, rows);
                }
                if let Some(agent) = selected {
                    self.backend.term_resize(floor, &agent, cols, rows);
                }
            }
            FloorWinMsg::TermPaste => {
                return iced::clipboard::read()
                    .map(move |s| Message::FloorWin(win, FloorWinMsg::TermPasteText(s)));
            }
            FloorWinMsg::TermPasteText(Some(s)) => {
                if let Some(agent) = selected {
                    self.backend
                        .term_input(floor, &agent, term::paste_bytes(&s));
                }
            }
            FloorWinMsg::TermPasteText(None) => {}
            FloorWinMsg::TermCopy(text) => {
                if !text.is_empty() {
                    return iced::clipboard::write(text);
                }
            }
            FloorWinMsg::TermFindOpen => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.term_find.open = true;
                    mw.term_focused = false;
                }
                return iced::widget::operation::focus(iced::widget::Id::from(format!(
                    "term-find-{tab_key}"
                )));
            }
            FloorWinMsg::TermFindClose => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.term_find.open = false;
                }
            }
            FloorWinMsg::TermFindQuery(q) => {
                let n = selected
                    .as_deref()
                    .and_then(|aid| self.term_snapshot(floor, aid))
                    .map_or(0, |s| term::find_matches(s, &q).len());
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.term_find.query = q;
                    mw.term_find.current = n.saturating_sub(1);
                    mw.term_find.seq = mw.term_find.seq.wrapping_add(1);
                }
            }
            FloorWinMsg::TermFindStep(forward) => {
                let query = self
                    .moved_windows
                    .get(&win)
                    .map(|mw| mw.term_find.query.clone())
                    .unwrap_or_default();
                let n = selected
                    .as_deref()
                    .and_then(|aid| self.term_snapshot(floor, aid))
                    .map_or(0, |s| term::find_matches(s, &query).len());
                if n > 0 {
                    if let Some(mw) = self.moved_windows.get_mut(&win) {
                        let c = mw.term_find.current.min(n - 1);
                        mw.term_find.current = if forward {
                            (c + 1) % n
                        } else {
                            (c + n - 1) % n
                        };
                        mw.term_find.seq = mw.term_find.seq.wrapping_add(1);
                    }
                }
            }
            FloorWinMsg::Composer(agent, m) => {
                return self.update_composer_in(
                    crate::composer::ComposerOrigin::Moved {
                        win,
                        tab_key,
                        floor,
                    },
                    agent,
                    m,
                );
            }
            FloorWinMsg::ComposerResizeStart => {
                let start = self.composer_h.unwrap_or_else(|| {
                    let lines = selected
                        .as_ref()
                        .and_then(|id| self.composer.drafts.get(&(tab_key, id.clone())))
                        .map_or(1, |d| d.text.line_count());
                    crate::screens::composer::auto_height(lines)
                });
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.composer_drag = Some((None, start));
                }
            }
            FloorWinMsg::ComposerResizeMove(y) => {
                let Some(mw) = self.moved_windows.get_mut(&win) else {
                    return Task::none();
                };
                let Some((start_y, start_h)) = mw.composer_drag else {
                    return Task::none();
                };
                match start_y {
                    None => mw.composer_drag = Some((Some(y), start_h)),
                    Some(y0) => {
                        self.composer_h = Some(crate::screens::composer::clamp_height(
                            start_h + (y0 - y),
                            mw.win_size.height,
                        ));
                    }
                }
            }
            FloorWinMsg::ComposerResizeReset => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.composer_drag = None;
                }
                self.composer_h = None;
                self.save_composer_h_for_moved();
            }
            FloorWinMsg::CloseModal => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.modal = None;
                }
            }
            FloorWinMsg::CloseTabConfirmed => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.modal = None;
                }
                return self.close_moved_tab(win);
            }
            FloorWinMsg::CloseRecordingStop => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    mw.modal = None;
                }
                self.backend
                    .media_cmd(floor, crate::media::MediaCmd::MeetingStop);
                return self.close_moved_tab(win);
            }
            FloorWinMsg::Maximized(max) => {
                if let Some(mw) = self.moved_windows.get_mut(&win) {
                    let changed = mw.place.maximized != max;
                    mw.place.maximized = max;
                    if max {
                        if changed {
                            mw.place.w = mw.normal_size.0;
                            mw.place.h = mw.normal_size.1;
                            mw.place_dirty = Some(0);
                        }
                    } else if mw.shown && mw.win_size.width >= 1.0 && mw.win_size.height >= 1.0 {
                        let w = mw.win_size.width.max(MOVED_MIN_W);
                        let h = mw.win_size.height.max(MOVED_MIN_H);
                        if changed || (mw.place.w - w).abs() > 0.5 || (mw.place.h - h).abs() > 0.5 {
                            mw.place.w = w;
                            mw.place.h = h;
                            mw.normal_size = (w, h);
                            mw.place_dirty = Some(0);
                        }
                    }
                }
            }
        }
        Task::none()
    }
}
