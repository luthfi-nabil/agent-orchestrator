//! Agent dialogs, detail and messages tabs: the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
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
    pub(crate) fn update_detail(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::NewAgent => {
                let default_cwd = self
                    .floor
                    .as_ref()
                    .map(|f| f.folder_path.display().to_string())
                    .unwrap_or_default();
                self.modal = Some(Modal::Form(Box::new(FormState::new_agent(
                    default_cwd,
                    &self.providers,
                ))));
                self.term_focused = false;
            }
            Message::EditAgent(id) => {
                if let Some(a) = self.agent(&id).cloned() {
                    self.modal = Some(Modal::Form(Box::new(FormState::edit_agent(&a))));
                    self.term_focused = false;
                }
            }
            Message::Form(m) => return self.update_form(m),
            // "Message" buttons lead to the agent's terminal, where the composer is the one send box.
            Message::OpenCompose(to) => return self.update_floor(Message::OpenDetail(to)),
            Message::CloseModal => self.modal = None,
            Message::DetailTab(t) => {
                self.detail_tab = t;
                self.term_focused = false;
                if let Some(id) = self.detail_agent() {
                    match t {
                        DetailTab::Memory => self.send(EngineCommand::ReadMemory(id)),
                        DetailTab::Skills => self.send(EngineCommand::ListSkills(id)),
                        _ => {}
                    }
                }
            }
            Message::MsgDir(d) => self.msg_ui.dir = d,
            Message::MsgSearch(s) => self.msg_ui.search = s,
            Message::MsgAct(a) => self.msg_ui.act = a,
            Message::SelectMsg(id) => self.msg_ui.selected = Some(id),
            _ => {}
        }
        Task::none()
    }
}
