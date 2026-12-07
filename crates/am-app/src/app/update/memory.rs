//! Memory and skills (milestone 4): the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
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
    pub(crate) fn update_memory(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MemFile(f) => {
                if let (MemFile::Raw(file), Some(fid), Some(agent)) =
                    (&f, self.active_floor_id(), self.detail_agent())
                {
                    if !self
                        .mem_ui
                        .archive
                        .contains_key(&(fid, agent.clone(), file.clone()))
                    {
                        self.send(EngineCommand::ReadArchive {
                            agent,
                            file: file.clone(),
                        });
                    }
                }
                self.mem_ui.file = Some(f);
            }
            Message::MemSource(b) => self.mem_ui.source = b,
            Message::MemSearch(q) => self.mem_ui.search = q,
            Message::MemCompact(id) => self.send(EngineCommand::CompactMemory(id)),
            Message::MemRefresh(id) => self.send(EngineCommand::ReadMemory(id)),
            Message::MemCapOpen => {
                let kb = self
                    .detail_agent()
                    .zip(self.active_floor_id())
                    .and_then(|(a, f)| self.mem_ui.data.get(&(f, a)))
                    .map_or(MEMORY_CAP_DEFAULT, |d| d.cap_bytes)
                    / 1024;
                self.modal = Some(Modal::MemCap(kb.to_string()));
                self.term_focused = false;
            }
            Message::MemCapEdit(v) => {
                if let Some(Modal::MemCap(c)) = &mut self.modal {
                    *c = v.chars().filter(char::is_ascii_digit).take(5).collect();
                }
            }
            Message::MemCapSave => {
                let bytes = match &self.modal {
                    Some(Modal::MemCap(c)) => screens::memory::parse_cap_kb(c),
                    _ => None,
                };
                if let Some(b) = bytes {
                    self.modal = None;
                    self.send(EngineCommand::SetMemoryCap(b));
                }
            }
            Message::SkillPath(p) => self.mem_ui.skill_path = p,
            Message::SkillBrowse => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Pick a skill folder (with SKILL.md)")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::SkillPicked,
                );
            }
            Message::SkillPicked(Some(p)) => {
                self.mem_ui.skill_path = p.display().to_string();
            }
            Message::SkillPicked(None) => {}
            Message::SkillInstall(replace) => {
                if let Some(agent) = self.detail_agent() {
                    let src = PathBuf::from(self.mem_ui.skill_path.trim().trim_matches('"'));
                    if screens::skills::check_source(&src).is_ok() {
                        self.send(EngineCommand::InstallSkill {
                            agent,
                            source: src,
                            replace,
                        });
                        self.mem_ui.skill_path.clear();
                    }
                }
            }
            Message::SkillSelect(n) => self.mem_ui.skill_selected = Some(n),
            Message::SkillRemoveAsk(n) => {
                self.modal = Some(Modal::RemoveSkill(n));
                self.term_focused = false;
            }
            Message::SkillRemove(name) => {
                self.modal = None;
                if let Some(agent) = self.detail_agent() {
                    if self.mem_ui.skill_selected.as_deref() == Some(name.as_str()) {
                        self.mem_ui.skill_selected = None;
                    }
                    self.send(EngineCommand::RemoveSkill { agent, name });
                }
            }
            Message::StopTemp(id) => self.send(EngineCommand::StopTemp(id)),
            _ => {}
        }
        Task::none()
    }
}
