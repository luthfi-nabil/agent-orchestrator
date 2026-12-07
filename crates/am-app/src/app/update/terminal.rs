//! Terminal pane, search and drawer: the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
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
    pub(crate) fn update_terminal(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TermKey(bytes) => {
                if let Some(agent) = self.selected.clone() {
                    self.term_input(agent, bytes);
                }
            }
            Message::TermFocus(f) => {
                self.term_focused = f && self.modal.is_none();
            }
            Message::TermResized { cols, rows } => {
                self.term_grid = (cols, rows);
                if let Some(agent) = self.selected.clone() {
                    self.term_resize(agent, cols, rows);
                }
            }
            Message::TermPaste => return iced::clipboard::read().map(Message::PasteText),
            Message::PasteText(Some(s)) => {
                if let Some(agent) = self.selected.clone() {
                    self.term_input(agent, term::paste_bytes(&s));
                }
            }
            Message::PasteText(None) => {}
            Message::TermCopy(text) => {
                if !text.is_empty() {
                    return iced::clipboard::write(text);
                }
            }
            Message::TermFindOpen => {
                self.term_find.open = true;
                self.term_focused = false;
                return iced::widget::operation::focus(screens::floor::TERM_FIND_ID);
            }
            Message::TermFindClose => self.term_find.open = false,
            Message::TermFindQuery(q) => {
                self.term_find.query = q;
                // Start on the newest hit.
                let n = self.term_matches().len();
                self.term_find.current = n.saturating_sub(1);
                self.term_find.seq = self.term_find.seq.wrapping_add(1);
            }
            Message::TermFindStep(forward) => {
                let n = self.term_matches().len();
                if n > 0 {
                    let c = self.term_find.current.min(n - 1);
                    self.term_find.current = if forward {
                        (c + 1) % n
                    } else {
                        (c + n - 1) % n
                    };
                    self.term_find.seq = self.term_find.seq.wrapping_add(1);
                }
            }
            Message::TermOpen(agent) => {
                self.select(Some(agent.clone()));
                self.drawer = Some(agent);
                self.term_focused = true;
            }
            Message::TermClose => {
                self.drawer = None;
                self.term_focused = false;
            }
            _ => {}
        }
        Task::none()
    }
}
