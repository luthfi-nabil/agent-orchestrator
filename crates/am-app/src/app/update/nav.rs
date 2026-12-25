//! Navigation, welcome, tabs (plan 3.8): the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
//! No behaviour change.
#![allow(unused_imports)]

use crate::app::*;
use crate::bridge::{ClearStep, EngineCommand};
use crate::model::*;
use crate::screens;
use crate::term;
use crate::theme::*;
use iced::Task;
use std::path::PathBuf;

impl App {
    pub(crate) fn update_nav(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleTheme => {
                self.mode = self.mode.toggled();
                self.t = Tokens::for_mode(self.mode);
            }
            Message::Nav(s) => {
                if let Screen::Detail(id) = &s {
                    self.select(Some(id.clone()));
                }
                let open_log = s == Screen::EventLog;
                let open_fleet = s == Screen::Fleet;
                let open_workflow = s == Screen::Workflow;
                let open_prds = s == Screen::Prds;
                if s == Screen::Providers && self.screen != Screen::Providers {
                    self.prov_ui.skip_note = false;
                }
                if s == Screen::Bots {
                    self.bots
                        .update(crate::bots::Action::Home, &mut *self.backend);
                    self.bots
                        .update(crate::bots::Action::Refresh, &mut *self.backend);
                }
                self.screen = s;
                self.term_focused = false;
                self.tab_menu = None;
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
            }
            Message::Escape => {
                if matches!(self.voice.stage, crate::voice::Stage::Held { .. }) {
                    // F16.8f: Esc during a hold keeps no text and no file.
                    self.voice_cancel();
                } else if self.media.ui.listening_key {
                    self.media.ui.listening_key = false;
                } else if self.media.ui.dialog.is_some() {
                    self.media.ui.dialog = None;
                } else if self.media.page.delete.is_some() {
                    self.media.page.delete = None;
                } else if self.modal.is_some() {
                    if matches!(self.modal, Some(Modal::WorkflowSaveReview)) {
                        if let Some(fid) = self.active_floor_id() {
                            if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                                ui.save_review = None;
                            }
                        }
                    }
                    self.modal = None;
                } else if self.close_prd_popovers()
                    || self.composer.close_history_popovers(self.tab_key())
                {
                } else if self.screen == Screen::Bots {
                    self.bots.escape();
                } else if self.term_find.open {
                    self.term_find.open = false;
                } else if self.drawer.is_some() {
                    self.drawer = None;
                    self.term_focused = false;
                } else if self.tab_menu.is_some() {
                    self.tab_menu = None;
                }
            }
            Message::PickFolder => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Open a project folder")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::FolderPicked,
                );
            }
            Message::FolderPicked(Some(p)) | Message::OpenRecent(p) => {
                let focus_task = self.open_path_task(p);
                self.modal = None;
                // Events arrive on the next tick; poll now so the floor shows at once.
                return iced::Task::batch([focus_task, Task::done(Message::Tick)]);
            }
            Message::FolderPicked(None) => {}
            Message::ForgetRecent(p) => {
                self.backend.forget_folder(&p);
                self.recent = self.backend.recent_folders();
            }
            Message::Recheck => {
                self.checks = self.backend.provider_checks();
                self.backend.provider_cmd(ProviderCmd::CheckAll);
            }
            Message::TabPress(key) => {
                self.tab_menu = None;
                if let Some(i) = self.tab_index(key) {
                    self.activate(i);
                }
                self.drag = Some(key);
                self.drag_from = self.tab_index(key);
            }
            Message::TabEnter(key) => {
                if let Some(drag) = self.drag {
                    if drag != key {
                        if let (Some(from), Some(to)) = (self.tab_index(drag), self.tab_index(key))
                        {
                            let active_key = self.tabs[self.active].key;
                            let t = self.tabs.remove(from);
                            self.tabs.insert(to, t);
                            self.active = self.tab_index(active_key).unwrap_or(0);
                        }
                    }
                }
            }
            Message::DragEnd => {
                self.composer_drag_end();
                let key = self.drag.take();
                if let (Some(key), Some(from)) = (key, self.drag_from.take()) {
                    if let Some(to) = self.tab_index(key) {
                        if to != from {
                            self.backend.move_floor(from, to);
                        }
                    }
                }
            }
            Message::TabClose(key) => return self.request_close(key),
            Message::CloseTabConfirmed(key) => {
                self.modal = None;
                return self.close_tab(key);
            }
            Message::CloseActiveTab => {
                if let Some(t) = self.tabs.get(self.active) {
                    let key = t.key;
                    return self.request_close(key);
                }
            }
            Message::CycleTab(forward) => {
                let visible: Vec<usize> = (0..self.tabs.len())
                    .filter(|&i| !self.is_tab_moved(self.tabs[i].key))
                    .collect();
                if visible.len() > 1 {
                    let pos = visible.iter().position(|&i| i == self.active).unwrap_or(0);
                    let next_pos = if forward {
                        (pos + 1) % visible.len()
                    } else {
                        (pos + visible.len() - 1) % visible.len()
                    };
                    self.activate(visible[next_pos]);
                }
            }
            Message::TabMenu(m) => {
                self.tab_menu = if self.tab_menu == m { None } else { m };
            }
            Message::OpenFolderDialog => {
                self.tab_menu = None;
                self.modal = Some(Modal::OpenFolder(String::new()));
                self.term_focused = false;
            }
            Message::OpenFolderPath(s) => {
                if let Some(Modal::OpenFolder(p)) = &mut self.modal {
                    *p = s;
                }
            }
            Message::OpenFolderBrowse => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Open a project folder")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::OpenFolderPicked,
                );
            }
            Message::OpenFolderPicked(p) => {
                if let (Some(p), Some(Modal::OpenFolder(s))) = (p, &mut self.modal) {
                    *s = p.display().to_string();
                }
            }
            Message::OpenFolderGo(p) => {
                self.modal = None;
                let focus_task = self.open_path_task(p);
                return iced::Task::batch([focus_task, Task::done(Message::Tick)]);
            }
            Message::ReopenClosed(p) => {
                self.tab_menu = None;
                if self.tabs.len() >= MAX_TABS {
                    self.modal = Some(Modal::OpenFolder(String::new()));
                } else {
                    let focus_task = self.open_path_task(p);
                    return iced::Task::batch([focus_task, Task::done(Message::Tick)]);
                }
            }
            Message::ReopenLast => {
                if let Some(p) = self.closed.first().cloned() {
                    return Task::done(Message::ReopenClosed(p));
                }
            }
            Message::MoveTabToWindow(key) => return self.move_tab_to_window(key),
            Message::FocusMovedTab(key) => return self.focus_moved_tab(key),
            Message::QuitConfirmed => {
                self.modal = None;
                self.flush_all_moved_places();
                return iced::exit();
            }
            Message::TabCopyPath(key) => {
                self.tab_menu = None;
                if let Some(i) = self.tab_index(key) {
                    let path_str = self.tabs[i].path.display().to_string();
                    #[cfg(test)]
                    {
                        self.last_copied_path = Some(path_str.clone());
                    }
                    return iced::clipboard::write(path_str);
                }
            }
            Message::TabShowInExplorer(key) => {
                self.tab_menu = None;
                if let Some(i) = self.tab_index(key) {
                    let path = self.tabs[i].path.clone();
                    let res = if cfg!(test) || std::env::var_os("AM_DEMO").is_some() {
                        screens::about::open_folder_with(&path, &|_| Ok(()))
                    } else {
                        screens::about::open_folder(&path)
                    };
                    if let Err(e) = res {
                        self.error = Some(e);
                    }
                }
            }
            Message::WindowResized(size) => {
                self.window_w = size.width;
                self.win_size = size;
            }
            _ => {}
        }
        Task::none()
    }
}
