//! Tick and window shell: the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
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
    pub(crate) fn update_tick(&mut self, message: Message) -> Task<Message> {
        if let Message::Tick = message {
            let active_id = self.active_floor_id();
            let mut tasks: Vec<Task<Message>> = vec![];
            self.ticks += 1;
            self.bots.poll(&mut *self.backend);
            self.faults.tick();
            if self.win_save && self.ticks % 45 == 0 {
                if let Some(main) = self.main_win {
                    tasks.push(iced::window::is_maximized(main).map(Message::WinMaximized));
                }
                for &win in self.moved_windows.keys() {
                    tasks.push(iced::window::is_maximized(win).map(move |m| {
                        Message::FloorWin(win, crate::moved_win::FloorWinMsg::Maximized(m))
                    }));
                }
            }
            if self.screen == Screen::Fleet && self.fleet_ui.live && self.ticks % 45 == 0 {
                self.read_fleet();
            }
            for ev in self.backend.poll() {
                match ev {
                    EngineEvent::Floor(fid, s) => self.apply_floor(fid, *s),
                    EngineEvent::Terminal {
                        floor,
                        agent,
                        snapshot,
                    } => {
                        if self.is_floor_visible(floor) {
                            self.terms.insert((floor, agent), *snapshot);
                        }
                    }
                    EngineEvent::Providers(v) => self.apply_providers(v),
                    EngineEvent::Fleet { floor, file } => {
                        if self.fleet_ui.live || !self.fleet_ui.files.contains_key(&floor) {
                            self.fleet_ui.files.insert(floor, file);
                        }
                    }
                    EngineEvent::LogFile { floor, data } => {
                        self.log_ui.apply_file(floor, *data);
                    }
                    EngineEvent::LogLine { floor, row } => {
                        self.log_ui.apply_line(floor, *row);
                    }
                    EngineEvent::Memory { floor, agent, data } => {
                        // A later trim moved more notes into the archive: the cached raw
                        // archive text of this agent is stale (M4-R12). Read the open one again.
                        let changed =
                            self.mem_ui
                                .data
                                .get(&(floor, agent.clone()))
                                .is_some_and(|old| {
                                    old.archive_index.len() != data.archive_index.len()
                                        || old.archive_files != data.archive_files
                                });
                        if changed {
                            self.mem_ui
                                .archive
                                .retain(|(f, a, _), _| !(*f == floor && *a == agent));
                            if let (Some(MemFile::Raw(file)), true) = (
                                self.mem_ui.file.clone(),
                                Some(floor) == active_id
                                    && self.detail_agent().as_deref() == Some(agent.as_str()),
                            ) {
                                if let Some(id) = active_id {
                                    self.backend.send(
                                        id,
                                        EngineCommand::ReadArchive {
                                            agent: agent.clone(),
                                            file,
                                        },
                                    );
                                }
                            }
                        }
                        self.mem_ui.data.insert((floor, agent), *data);
                    }
                    EngineEvent::ArchiveText {
                        floor,
                        agent,
                        file,
                        text,
                    } => {
                        self.mem_ui.archive.insert((floor, agent, file), text);
                    }
                    EngineEvent::Skills { floor, agent, data } => {
                        self.mem_ui.skills.insert((floor, agent), data);
                    }
                    EngineEvent::Clear {
                        floor,
                        agent,
                        stage,
                        result,
                    } => {
                        if Some(floor) == active_id {
                            self.apply_clear(&agent, stage, result);
                        }
                    }
                    EngineEvent::Composer { floor, agent, note } => {
                        self.apply_composer_note(floor, &agent, note)
                    }
                    EngineEvent::PromptHistory {
                        floor,
                        target,
                        entries,
                    } => {
                        self.composer.history.insert((floor, target), entries);
                    }
                    EngineEvent::Automations {
                        floor,
                        data,
                        secrets,
                    } => self.apply_automations(floor, *data, secrets),
                    EngineEvent::WebhookSecret { floor, id, value } => {
                        self.apply_webhook_secret(floor, id, value)
                    }
                    EngineEvent::Activity { floor, note } => {
                        tasks.push(self.apply_activity_note(floor, note));
                    }
                    EngineEvent::Workflow { floor, note } => {
                        self.apply_workflow_note(floor, note);
                    }
                    EngineEvent::AiJob { floor, note } => {
                        self.apply_ai_job_note(floor, note);
                    }
                    EngineEvent::Prd { floor, note } => {
                        self.apply_prd_note(floor, note);
                    }
                    EngineEvent::Sleep { floor, note } => {
                        self.apply_sleep_note(floor, note);
                    }
                    EngineEvent::Handoff { floor, note } => {
                        self.apply_handoff_note(floor, note);
                    }
                    EngineEvent::Chat { floor, note } => {
                        tasks.push(self.apply_chat_note(floor, note));
                    }
                    EngineEvent::Media(e) => self.apply_media(e),
                    EngineEvent::Error(e) => self.error = Some(e),
                    EngineEvent::Fault { floor, fault } => self.faults.push(floor, fault),
                    EngineEvent::EngineStopped(m) => self.faults.stopped = Some(m),
                    EngineEvent::Recovered { summary } => self.faults.recovery = Some(summary),
                }
            }
            let now = std::time::Instant::now();
            for tab in &mut self.tabs {
                tab.expire_working_hold(now);
            }
            if let (Some(fid), Some(f)) = (active_id, self.floor.as_ref()) {
                let u = f.chat_unread;
                self.chat_ui.floor(fid).unread = u;
            }
            if let Some(f) = self.floor.as_ref() {
                let now = self.ticks;
                self.ask_ui.settle(&f.board, now);
            }
            self.chat_ensure_loaded();
            self.auto_tick();
            self.moved_win_tick();
            tasks.push(self.media_tick());
            tasks.push(self.board_drag_tick());
            return Task::batch(tasks);
        }
        Task::none()
    }
}
