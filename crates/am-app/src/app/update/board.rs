//! Board, plan and Ask me (milestone 3): the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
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
    pub(crate) fn update_board(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::BoardSelect(id) => {
                self.board_ui.selected = id;
                self.board_ui.title_draft = None;
            }
            Message::BoardSelectOpen(id) => {
                self.board_ui.selected = Some(id);
                self.board_ui.title_draft = None;
                self.screen = Screen::Board;
            }
            Message::Retry(target) => self.send(EngineCommand::Retry(target)),
            Message::BoardMove { card, to } => self.send(crate::cmd::board_move(card, to)),
            Message::BoardWho(w) => {
                self.board_ui.who = if w == screens::board::ALL_ASSIGNEES {
                    String::new()
                } else {
                    w
                };
            }
            Message::BoardFilter(s) => self.board_ui.text = s,
            Message::BoardShowDone => self.board_ui.show_all_done = !self.board_ui.show_all_done,
            Message::BoardPrdFilter(f) => {
                self.board_ui.prd_filter = f;
            }
            Message::BoardViewMode(m) => {
                self.board_ui.view_mode = m;
            }
            Message::BoardToggleStrip => {
                self.board_ui.strip_open = !self.board_ui.strip_open;
            }
            Message::BoardToggleArchivedPrds => {
                self.board_ui.show_archived_prds = !self.board_ui.show_archived_prds;
            }
            Message::BoardTogglePrdGroup(key) => {
                if !self.board_ui.collapsed_prd_groups.remove(&key) {
                    self.board_ui.collapsed_prd_groups.insert(key);
                }
            }
            Message::BoardPrd { card, prd } => {
                self.send(crate::cmd::board_edit_with_prd(
                    card,
                    None,
                    None,
                    None,
                    None,
                    Some(prd),
                ));
            }
            Message::NewCardOpenForPrd(prd) => {
                let mut state = NewCardState::new();
                state.prd = prd;
                self.modal = Some(Modal::NewCard(Box::new(state)));
                self.term_focused = false;
            }
            Message::BoardAssignee { card, who } => {
                let assignee = (who != screens::board::UNASSIGNED).then_some(who);
                self.send(crate::cmd::board_edit(
                    card,
                    None,
                    Some(assignee),
                    None,
                    None,
                ));
            }
            Message::BoardPriority { card, prio } => self.send(crate::cmd::board_edit(
                card,
                None,
                None,
                Some(Some(prio)),
                None,
            )),
            Message::BoardTitle(s) => {
                if let Some(id) = self.board_ui.selected.clone() {
                    self.board_ui.title_draft = Some((id, s));
                }
            }
            Message::BoardDeps(s) => {
                if let Some(id) = self.board_ui.selected.clone() {
                    self.board_ui.deps_draft = Some((id, s));
                }
            }
            Message::BoardDepsSave => self.save_deps(),
            Message::BoardTitleSave => {
                if let Some((card, title)) = self.board_ui.title_draft.take() {
                    let title = title.trim().to_string();
                    if !title.is_empty() {
                        self.send(crate::cmd::board_edit(card, Some(title), None, None, None));
                    }
                }
            }
            Message::NewCardOpen => {
                let mut state = NewCardState::new();
                if let Some(floor) = self.floor.as_ref() {
                    let f = screens::board::effective_prd_filter(&self.board_ui, &floor.prds.items);
                    if !f.is_empty() && f != screens::board::UNLINKED_PRD {
                        state.prd = Some(f.to_owned());
                    }
                }
                self.modal = Some(Modal::NewCard(Box::new(state)));
                self.term_focused = false;
            }
            Message::NewCard(m) => self.update_new_card(m),
            Message::PrefixOpen => {
                let cur = self
                    .floor
                    .as_ref()
                    .map(|f| f.ticket_prefix.clone())
                    .unwrap_or_default();
                self.modal = Some(Modal::Prefix(cur));
                self.term_focused = false;
            }
            Message::PrefixEdit(s) => {
                if let Some(Modal::Prefix(p)) = &mut self.modal {
                    *p = s.to_uppercase().chars().take(6).collect();
                }
            }
            Message::PrefixSave => {
                if let Some(Modal::Prefix(p)) = &self.modal {
                    if screens::board::valid_prefix(p) {
                        let p = p.clone();
                        self.modal = None;
                        self.send(EngineCommand::SetKeyPrefix(p));
                    }
                }
            }
            Message::PlanSource(b) => self.plan_ui.source = b,
            Message::PlanDevelopWithLead(id) => {
                return self.update_prd(crate::prd::PrdMsg::DevelopWithLead(id));
            }
            Message::AskOpen { card, index } => {
                self.ask_ui.selected = Some((card, index));
                self.screen = Screen::Ask;
            }
            Message::AskSearch(s) => self.ask_ui.search = s,
            Message::AskOption(i) => {
                if let Some(a) = self.current_ask().cloned() {
                    let p = self.ask_ui.picks.entry(a.key()).or_default();
                    if a.multi {
                        match p.iter().position(|x| *x == i) {
                            Some(at) => {
                                p.remove(at);
                            }
                            None => p.push(i),
                        }
                    } else {
                        *p = vec![i];
                    }
                }
            }
            Message::AskQuick(text) => {
                if let Some(a) = self.current_ask().cloned() {
                    self.ask_ui
                        .editors
                        .insert(a.key(), text_editor::Content::with_text(&text));
                }
            }
            Message::AskEditor(act) => {
                if let Some(a) = self.current_ask().cloned() {
                    self.ask_ui.editors.entry(a.key()).or_default().perform(act);
                }
            }
            Message::AskResend { card, index } => {
                self.send(EngineCommand::ResendAnswer { card, index });
            }
            Message::AskSend => {
                if let Some(a) = self.current_ask().cloned() {
                    if self.ask_ui.can_send(&a) {
                        let key = a.key();
                        // The draft stays until the engine confirms (M3-R7).
                        let text = self
                            .ask_ui
                            .editors
                            .get(&key)
                            .map(|c| c.text().trim().to_string())
                            .unwrap_or_default();
                        let chosen = self.ask_ui.picks.get(&key).cloned().unwrap_or_default();
                        self.ask_ui.sending.insert(key, self.ticks);
                        match (&a.post, a.chat) {
                            // A question with no card is answered as a reply in its thread.
                            (Some(post), true) => self.send(crate::cmd::chat_post(
                                vec![],
                                text,
                                &[],
                                Some(post.clone()),
                                chosen,
                            )),
                            // Addressed by the question's own time, so an answer cannot land on
                            // another question (M3-R5).
                            _ => match a.asked_at.clone() {
                                Some(asked_at) => self.send(EngineCommand::AnswerAskChecked {
                                    card: a.card,
                                    index: a.index,
                                    text,
                                    chosen,
                                    asked_at,
                                }),
                                None => self.send(EngineCommand::AnswerAsk {
                                    card: a.card,
                                    index: a.index,
                                    text,
                                    chosen,
                                }),
                            },
                        }
                    }
                }
            }
            _ => {}
        }
        Task::none()
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;
    use crate::bridge::RetryTarget;

    fn app() -> App {
        let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
        app.open_path(std::env::temp_dir());
        for _ in 0..3 {
            let _ = app.update(Message::Tick);
        }
        app
    }

    /// H6d: the Retry button sends the engine command and the screen fills with the data.
    #[test]
    fn retry_on_a_screen_that_has_no_data_asks_the_engine_and_the_data_arrives() {
        let mut app = app();
        let agent = "lead".to_string();
        let _ = app.update(Message::Retry(RetryTarget::Memory(agent.clone())));
        for _ in 0..3 {
            let _ = app.update(Message::Tick);
        }
        let key = (app.active_floor_id().unwrap(), agent);
        assert!(app.mem_ui.data.contains_key(&key));
        let _ = app.update(Message::Retry(RetryTarget::Automations));
        let _ = app.update(Message::Retry(RetryTarget::Board));
        for _ in 0..2 {
            let _ = app.update(Message::Tick);
        }
    }
}
