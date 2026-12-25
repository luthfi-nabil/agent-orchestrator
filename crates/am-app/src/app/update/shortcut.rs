//! Keyboard shortcuts (milestone 9, M9-F04): what each `Shortcut` does.

use iced::Task;

use crate::app::*;
use crate::screens;
use crate::shortcuts::Shortcut;

impl App {
    pub(crate) fn update_shortcut(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Shortcut(s) => {
                // Keys belong to the CLI while a terminal has the focus, but for the few marked
                // `terminal` on the sheet.
                if self.term_focused && !s.works_in_terminal() {
                    return Task::none();
                }
                if self.tabs.is_empty()
                    && !matches!(
                        s,
                        Shortcut::Sheet | Shortcut::Focus(_) | Shortcut::Screen(Screen::Bots)
                    )
                {
                    return Task::none();
                }
                match s {
                    Shortcut::Screen(sc) => return self.update(Message::Nav(sc)),
                    Shortcut::NewAgent => return self.update(Message::NewAgent),
                    Shortcut::Jump => {
                        self.modal = Some(Modal::Jump(String::new()));
                        self.term_focused = false;
                        return iced::widget::operation::focus(screens::shortcuts::JUMP_ID);
                    }
                    Shortcut::Composer => {
                        if !matches!(self.screen, Screen::Agents | Screen::Detail(_)) {
                            self.screen = Screen::Agents;
                        }
                        self.term_focused = false;
                        return iced::widget::operation::focus(screens::composer::COMPOSER_ID);
                    }
                    Shortcut::Sheet => {
                        self.modal = if matches!(self.modal, Some(Modal::Shortcuts)) {
                            None
                        } else {
                            Some(Modal::Shortcuts)
                        };
                        self.term_focused = false;
                    }
                    Shortcut::Errors => self.faults.drawer = !self.faults.drawer,
                    Shortcut::ActivitySearch => {
                        if self.detail_tab == DetailTab::Activity && self.detail_agent().is_some() {
                            return iced::widget::operation::focus(crate::activity::SEARCH_ID);
                        }
                    }
                    Shortcut::Focus(forward) => {
                        let step = if forward {
                            iced::widget::operation::focus_next()
                        } else {
                            iced::widget::operation::focus_previous()
                        };
                        return if self.screen == Screen::Bots {
                            step.chain(screens::bots::control::reveal())
                        } else {
                            step
                        };
                    }
                }
            }
            Message::JumpQuery(q) => {
                if let Some(Modal::Jump(cur)) = &mut self.modal {
                    *cur = q;
                }
            }
            Message::JumpGo(id) => {
                self.modal = None;
                if self.agent(&id).is_some() {
                    return self.update(Message::OpenDetail(id));
                }
            }
            _ => {}
        }
        Task::none()
    }
}
