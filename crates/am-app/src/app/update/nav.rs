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
                if s == Screen::Providers && self.screen != Screen::Providers {
                    self.prov_ui.skip_note = false;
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
                } else if self.composer.close_history_popovers(self.tab_key()) {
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
                self.open_path(p);
                self.modal = None;
                // Events arrive on the next tick; poll now so the floor shows at once.
                return Task::done(Message::Tick);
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
            Message::TabClose(key) => self.request_close(key),
            Message::CloseTabConfirmed(key) => {
                self.modal = None;
                self.close_tab(key);
            }
            Message::CloseActiveTab => {
                if let Some(t) = self.tabs.get(self.active) {
                    let key = t.key;
                    self.request_close(key);
                }
            }
            Message::CycleTab(forward) => {
                let n = self.tabs.len();
                if n > 1 {
                    let next = if forward {
                        (self.active + 1) % n
                    } else {
                        (self.active + n - 1) % n
                    };
                    self.activate(next);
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
                self.open_path(p);
                return Task::done(Message::Tick);
            }
            Message::ReopenClosed(p) => {
                self.tab_menu = None;
                if self.tabs.len() >= MAX_TABS {
                    self.modal = Some(Modal::OpenFolder(String::new()));
                } else {
                    self.open_path(p);
                    return Task::done(Message::Tick);
                }
            }
            Message::ReopenLast => {
                if let Some(p) = self.closed.first().cloned() {
                    return Task::done(Message::ReopenClosed(p));
                }
            }
            Message::MoveTabToWindow(_key) => {
                self.tab_menu = None;
                if self.main_visible_tab_count() <= 1 {
                    return Task::none();
                }
                // Step 2 (m24b-fe2) opens the reduced floor window for `_key`.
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
