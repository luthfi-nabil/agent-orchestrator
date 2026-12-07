//! Composer actions (plan 3.10, M6-F01/F02, criteria F16.1 to F16.4). The draft per agent lives in
//! `App::composer`; the engine's answer arrives as `EngineEvent::Composer` and ends the "sending" state.
#![allow(unused_imports)]

use std::path::PathBuf;
use std::sync::Arc;

use iced::widget::text_editor;
use iced::Task;

use crate::app::*;
use crate::attach;
use crate::bridge::EngineCommand;
use crate::composer::{ComposerMsg, Draft, Notice, NoticeKind, SendMode, Sending};
use crate::model::*;

impl App {
    pub(crate) fn tab_key(&self) -> TabKey {
        self.tabs.get(self.active).map_or(0, |t| t.key)
    }

    pub(crate) fn draft_mut(&mut self, agent: &str) -> &mut Draft {
        let key = self.tab_key();
        self.composer
            .drafts
            .entry((key, agent.to_string()))
            .or_default()
    }

    /// Lazy-load persisted prompt history for `target` (agent id or `"chat"`, M14.2).
    pub(crate) fn ensure_prompt_history(&mut self, target: &str) {
        let Some(fid) = self.active_floor_id() else {
            return;
        };
        if !self.tabs.get(self.active).is_some_and(|t| t.ready) {
            return;
        }
        let target = crate::composer::history_target(target).to_string();
        if self.composer.history_requested.insert((fid, target.clone())) {
            self.send(EngineCommand::PromptHistoryLoad(target));
        }
    }

    pub(crate) fn update_composer(&mut self, m: ComposerMsg) -> Task<Message> {
        // On the Chat screen the shared box takes drops and pastes.
        if self.screen == Screen::Chat {
            return self.update_composer_for(crate::composer::CHAT_KEY.to_string(), m);
        }
        let Some(agent) = self.selected.clone() else {
            return Task::none();
        };
        self.update_composer_for(agent, m)
    }

    /// One composer, by draft key: an agent id, `chat` or `thread:<post>` (`composer::Target`).
    pub(crate) fn update_composer_for(&mut self, agent: String, m: ComposerMsg) -> Task<Message> {
        let chat_target = !matches!(
            crate::composer::Target::from_key(&agent),
            crate::composer::Target::Agent(_)
        );
        match m {
            ComposerMsg::ToggleTo(who) => {
                self.draft_mut(&agent).toggle_to(&who);
                return Task::none();
            }
            ComposerMsg::Picker(on) => {
                self.draft_mut(&agent).picker = on;
                return Task::none();
            }
            _ => {}
        }
        let hist_target = crate::composer::history_target(&agent).to_string();
        let fid = self.active_floor_id();
        match m {
            ComposerMsg::ToggleTo(_) | ComposerMsg::Picker(_) => {}
            ComposerMsg::Edit(action) => {
                if action.is_edit() {
                    self.voice.notes.remove(&agent);
                }
                let is_cursor_action = matches!(
                    action,
                    text_editor::Action::Move(_)
                        | text_editor::Action::Click(_)
                        | text_editor::Action::Drag(_)
                        | text_editor::Action::Select(_)
                        | text_editor::Action::SelectWord
                        | text_editor::Action::SelectLine
                        | text_editor::Action::SelectAll
                );
                let d = self.draft_mut(&agent);
                // Read-only while the engine copies attachments.
                if d.sending.is_none() || !action.is_edit() {
                    if action.is_edit() {
                        d.notice = None;
                        d.reset_history_browsing();
                    } else if is_cursor_action && d.history_idx.is_some() {
                        d.history_pristine = false;
                    }
                    d.text.perform(action);
                }
            }
            ComposerMsg::HistoryPrev => {
                let hist = fid
                    .and_then(|f| self.composer.history.get(&(f, hist_target)))
                    .cloned()
                    .unwrap_or_default();
                let d = self.draft_mut(&agent);
                if d.sending.is_none() {
                    d.history_prev(&hist);
                }
            }
            ComposerMsg::HistoryNext => {
                let hist = fid
                    .and_then(|f| self.composer.history.get(&(f, hist_target)))
                    .cloned()
                    .unwrap_or_default();
                let d = self.draft_mut(&agent);
                if d.sending.is_none() {
                    d.history_next(&hist);
                }
            }
            ComposerMsg::HistoryToggle => {
                let d = self.draft_mut(&agent);
                if d.sending.is_none() {
                    d.history_open = !d.history_open;
                }
            }
            ComposerMsg::HistoryPick(idx) => {
                let hist = fid
                    .and_then(|f| self.composer.history.get(&(f, hist_target)))
                    .cloned()
                    .unwrap_or_default();
                let d = self.draft_mut(&agent);
                if d.sending.is_none() {
                    d.history_pick(&hist, idx);
                }
            }
            ComposerMsg::SetMode(mode) => {
                let d = self.draft_mut(&agent);
                d.mode = mode;
                d.notice = None;
            }
            ComposerMsg::Send => {
                if chat_target {
                    self.chat_send(&agent)
                } else {
                    self.composer_send(&agent)
                }
            }
            ComposerMsg::PickFiles => {
                return Task::perform(attach::pick_files(), |v| {
                    Message::Composer(ComposerMsg::Picked(v))
                })
            }
            ComposerMsg::Picked(paths) => {
                let d = self.draft_mut(&agent);
                for p in paths {
                    d.add_path(&p);
                }
            }
            ComposerMsg::PickFolder => {
                return Task::perform(attach::pick_folder(), |p| {
                    Message::Composer(ComposerMsg::PickedFolder(p))
                })
            }
            ComposerMsg::PickedFolder(p) => {
                if let Some(p) = p {
                    self.draft_mut(&agent).add_path(&p);
                }
            }
            ComposerMsg::PasteKey => {
                return Task::perform(attach::paste_image(), |p| {
                    Message::Composer(ComposerMsg::PastedImage(p))
                })
            }
            ComposerMsg::PastedImage(Some(p)) => self.draft_mut(&agent).add_pasted(&p),
            ComposerMsg::PastedImage(None) => {
                return iced::clipboard::read()
                    .map(|s| Message::Composer(ComposerMsg::PastedText(s)))
            }
            ComposerMsg::PastedText(Some(s)) => {
                let d = self.draft_mut(&agent);
                if d.sending.is_none() {
                    d.text
                        .perform(text_editor::Action::Edit(text_editor::Edit::Paste(
                            Arc::new(s),
                        )));
                }
            }
            ComposerMsg::PastedText(None) => {}
            ComposerMsg::Remove(i) => self.draft_mut(&agent).remove(i),
            ComposerMsg::Dropped(p) => {
                self.composer.drag = false;
                self.draft_mut(&agent).add_path(&p);
            }
            ComposerMsg::DragOver(on) => self.composer.drag = on,
            ComposerMsg::CancelSteer => {
                // The waiting Steer is the first open item that was sent as a Steer.
                let item = self
                    .floor
                    .as_ref()
                    .and_then(|f| f.queues.get(&agent))
                    .and_then(|q| q.items.iter().find(|i| i.steer))
                    .map(|i| i.id.clone());
                if let Some(item) = item {
                    self.send(EngineCommand::QueueCancel { agent, item });
                }
            }
        }
        Task::none()
    }

    fn composer_send(&mut self, agent: &str) {
        let waiting = self.agent(agent).map_or(0, |a| a.queue.waiting as usize);
        let off = self
            .agent(agent)
            .and_then(crate::composer::off_reason)
            .is_some();
        let d = self.draft_mut(agent);
        if off || d.sending.is_some() || !d.can_send() {
            return;
        }
        let steer = d.mode == SendMode::Steer;
        if !steer && waiting >= QUEUE_CAP as usize {
            d.notice = Some(Notice::new(
                NoticeKind::Refused,
                format!("The queue is full ({QUEUE_CAP} items). Cancel one first."),
            ));
            return;
        }
        let text = d.text_trimmed();
        let attachments = d.attachments();
        d.notice = None;
        d.sending = Some(Sending {
            files: attachments
                .iter()
                .filter(|a| a.kind != AttKind::Folder)
                .count(),
        });
        let agent = agent.to_string();
        self.send(if steer {
            crate::cmd::queue_steer(agent, text, &attachments)
        } else {
            crate::cmd::queue_add(agent, text, false, &attachments)
        });
    }

    /// The engine's answer to a Send or Steer.
    pub(crate) fn apply_composer_note(&mut self, floor: FloorId, agent: &str, note: ComposerNote) {
        let Some(key) = self
            .tabs
            .iter()
            .find(|t| t.id == Some(floor))
            .map(|t| t.key)
        else {
            return;
        };
        let d = self
            .composer
            .drafts
            .entry((key, agent.to_string()))
            .or_default();
        match note {
            ComposerNote::Queued { steer, attachments } => {
                d.clear_after_send();
                let files = if attachments > 0 {
                    format!(
                        " with {attachments} attachment{}",
                        if attachments == 1 { "" } else { "s" }
                    )
                } else {
                    String::new()
                };
                d.notice = Some(Notice::new(
                    NoticeKind::Ok,
                    if steer {
                        format!("Steered{files}. The switch is back on Send.")
                    } else {
                        format!("Queued{files}. It is typed when the agent is idle.")
                    },
                ));
            }
            ComposerNote::Refused { reason, .. } => {
                d.sending = None;
                d.notice = Some(Notice::new(NoticeKind::Refused, reason));
            }
            ComposerNote::SteerFailed { text, reason } => {
                d.sending = None;
                if d.text_trimmed().is_empty() {
                    d.text = text_editor::Content::with_text(&text);
                }
                d.mode = SendMode::Steer;
                d.notice = Some(Notice::new(NoticeKind::Failed, reason));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composer::SendMode;

    fn app_with_floor() -> App {
        let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
        app.open_path(std::env::temp_dir());
        for _ in 0..3 {
            let _ = app.update(Message::Tick);
        }
        let _ = app.update(Message::OpenDetail("api-dev".into()));
        app
    }

    fn type_text(app: &mut App, s: &str) {
        let _ = app.update(Message::Composer(ComposerMsg::Edit(
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(s.to_string()))),
        )));
    }

    fn tick(app: &mut App) {
        let _ = app.update(Message::Tick);
    }

    fn queued(app: &App, text: &str) -> Option<QueueItem> {
        app.floor
            .as_ref()?
            .queues
            .get("api-dev")?
            .items
            .iter()
            .find(|i| i.text == text)
            .cloned()
    }

    #[test]
    fn enter_on_text_queues_it_and_the_answer_clears_the_box() {
        let mut app = app_with_floor();
        type_text(&mut app, "check the totals");
        let _ = app.update(Message::Composer(ComposerMsg::Send));
        tick(&mut app);
        let it = queued(&app, "check the totals").expect("queued");
        assert!(!it.steer);
        let d = app.draft_mut("api-dev");
        assert!(d.text_trimmed().is_empty() && d.sending.is_none());
        assert_eq!(d.notice.as_ref().map(|n| n.kind), Some(NoticeKind::Ok));
    }

    #[test]
    fn an_empty_box_sends_nothing() {
        let mut app = app_with_floor();
        let before = app.agent("api-dev").map_or(0, |a| a.queue.waiting);
        let _ = app.update(Message::Composer(ComposerMsg::Send));
        tick(&mut app);
        assert_eq!(app.agent("api-dev").map_or(0, |a| a.queue.waiting), before);
        assert!(app.draft_mut("api-dev").sending.is_none());
    }

    #[test]
    fn a_refused_chip_blocks_the_send_until_it_is_removed() {
        let mut app = app_with_floor();
        type_text(&mut app, "look at this");
        let _ = app.update(Message::Composer(ComposerMsg::Picked(vec![PathBuf::from(
            "Z:/no/such/file.txt",
        )])));
        assert!(app.draft_mut("api-dev").has_bad());
        let _ = app.update(Message::Composer(ComposerMsg::Send));
        tick(&mut app);
        assert!(
            queued(&app, "look at this").is_none(),
            "nothing is queued with a refused chip"
        );
        let _ = app.update(Message::Composer(ComposerMsg::Remove(0)));
        let _ = app.update(Message::Composer(ComposerMsg::Send));
        tick(&mut app);
        assert!(queued(&app, "look at this").is_some());
    }

    #[test]
    fn steer_is_delivered_now_and_the_switch_goes_back_to_send() {
        let mut app = app_with_floor();
        let _ = app.update(Message::Composer(ComposerMsg::SetMode(SendMode::Steer)));
        type_text(&mut app, "use staging");
        let _ = app.update(Message::Composer(ComposerMsg::Send));
        tick(&mut app);
        assert!(queued(&app, "use staging").is_some_and(|i| i.steer));
        assert_eq!(app.draft_mut("api-dev").mode, SendMode::Send);
    }

    #[test]
    fn drafts_are_kept_per_agent() {
        let mut app = app_with_floor();
        type_text(&mut app, "for api-dev");
        let _ = app.update(Message::OpenDetail("ui-dev".into()));
        assert!(app.draft_mut("ui-dev").text_trimmed().is_empty());
        let _ = app.update(Message::OpenDetail("api-dev".into()));
        assert_eq!(app.draft_mut("api-dev").text_trimmed(), "for api-dev");
    }

    #[test]
    fn a_failed_steer_puts_the_text_back_in_steer_mode() {
        let mut app = app_with_floor();
        let fid = app.active_floor_id().unwrap();
        app.apply_composer_note(
            fid,
            "api-dev",
            ComposerNote::SteerFailed {
                text: "stop".into(),
                reason: "not typed within 60 s".into(),
            },
        );
        let d = app.draft_mut("api-dev");
        assert_eq!(d.text_trimmed(), "stop");
        assert_eq!(d.mode, SendMode::Steer);
        assert_eq!(d.notice.as_ref().map(|n| n.kind), Some(NoticeKind::Failed));
    }

    #[test]
    fn every_composer_state_draws_without_panicking() {
        let mut app = app_with_floor();
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Composer(ComposerMsg::SetMode(SendMode::Steer)));
        let _ = app.update(Message::Composer(ComposerMsg::Picked(vec![
            std::env::temp_dir(),
            PathBuf::from("Z:/gone.txt"),
        ])));
        let _ = app.update(Message::Composer(ComposerMsg::DragOver(true)));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::OpenQueue("api-dev".into()));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Nav(Screen::Providers));
        let _ = app.view(iced::window::Id::unique());
    }

    #[test]
    fn prompt_history_loads_steps_stashes_edits_and_isolates_per_agent() {
        let mut app = app_with_floor();
        tick(&mut app);

        // Seeded entries for api-dev exist; ui-dev has none.
        let fid = app.active_floor_id().unwrap();
        assert!(!app
            .composer
            .history
            .get(&(fid, "api-dev".into()))
            .unwrap()
            .is_empty());

        // Type a live draft, then step back with HistoryPrev -> stashes draft.
        type_text(&mut app, "unsent draft");
        let _ = app.update(Message::Composer(ComposerMsg::HistoryPrev));
        let newest = app.composer.history[&(fid, "api-dev".into())]
            .last()
            .unwrap()
            .clone();
        assert_eq!(app.draft_mut("api-dev").text_trimmed(), newest);

        // Step forward past newest restores the live draft.
        let _ = app.update(Message::Composer(ComposerMsg::HistoryNext));
        assert_eq!(app.draft_mut("api-dev").text_trimmed(), "unsent draft");

        // Recall again and edit: editing resets browsing state cleanly.
        let _ = app.update(Message::Composer(ComposerMsg::HistoryPrev));
        assert!(app.draft_mut("api-dev").history_idx.is_some());
        type_text(&mut app, " edited");
        assert_eq!(app.draft_mut("api-dev").history_idx, None);
        assert!(!app.draft_mut("api-dev").history_pristine);

        // Send records into api-dev history; ui-dev remains isolated.
        let _ = app.update(Message::Composer(ComposerMsg::Send));
        tick(&mut app);
        let hist_api = &app.composer.history[&(fid, "api-dev".into())];
        assert!(hist_api.last().unwrap().ends_with(" edited"));

        let _ = app.update(Message::OpenDetail("ui-dev".into()));
        tick(&mut app);
        assert!(app
            .composer
            .history
            .get(&(fid, "ui-dev".into()))
            .is_none_or(Vec::is_empty));

        // Popover toggle, pick, and Escape close.
        let _ = app.update(Message::OpenDetail("api-dev".into()));
        let _ = app.update(Message::Composer(ComposerMsg::HistoryToggle));
        assert!(app.draft_mut("api-dev").history_open);
        let _ = app.update(Message::Escape);
        assert!(!app.draft_mut("api-dev").history_open);
        let _ = app.update(Message::Composer(ComposerMsg::HistoryToggle));
        let _ = app.update(Message::Composer(ComposerMsg::HistoryPick(0)));
        assert!(!app.draft_mut("api-dev").history_open);
        assert_eq!(app.draft_mut("api-dev").history_idx, Some(0));
    }
}
