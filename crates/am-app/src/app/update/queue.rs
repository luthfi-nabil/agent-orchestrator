//! Queue tab (plan 3.6): the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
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
    pub(crate) fn update_queue(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::QueueEditStart { agent, item } => {
                let text = self
                    .floor
                    .as_ref()
                    .and_then(|f| f.queues.get(&agent))
                    .and_then(|q| q.items.iter().find(|i| i.id == item))
                    .filter(|i| i.editable())
                    .map(|i| (i.text.clone(), i.attachments.clone()));
                if let Some((text, atts)) = text {
                    self.queue_ui.edit_paths_before = atts.iter().map(|a| a.path.clone()).collect();
                    let mut d = crate::composer::Draft::default();
                    d.set_attachments(atts);
                    self.queue_ui.edit_draft = d;
                    self.queue_ui.editing =
                        Some((agent, item, text_editor::Content::with_text(&text)));
                }
            }
            Message::QueueEditAction(a) => {
                if let Some((_, _, c)) = &mut self.queue_ui.editing {
                    c.perform(a);
                }
            }
            Message::QueueEditSave => {
                // A refused chip blocks Save until it is removed, as in the composer.
                if self.queue_ui.edit_draft.has_bad() {
                    return Task::none();
                }
                if let Some((agent, item, c)) = self.queue_ui.editing.take() {
                    let text = c.text().trim().to_string();
                    let draft = std::mem::take(&mut self.queue_ui.edit_draft);
                    let atts = draft.attachments();
                    let paths: Vec<&String> = atts.iter().map(|a| &a.path).collect();
                    let changed = paths.iter().map(|p| p.as_str()).ne(self
                        .queue_ui
                        .edit_paths_before
                        .iter()
                        .map(|p| p.as_str()));
                    if !text.is_empty() || !atts.is_empty() {
                        self.send(crate::cmd::queue_edit(
                            agent,
                            item,
                            text,
                            changed.then_some(atts.as_slice()),
                        ));
                    }
                }
            }
            Message::QueueEditRemoveAtt(i) => {
                self.queue_ui.edit_draft.remove(i);
            }
            Message::QueueEditPickFiles => {
                return Task::perform(crate::attach::pick_files(), Message::QueueEditPicked)
            }
            Message::QueueEditPicked(paths) => {
                if self.queue_ui.editing.is_some() {
                    for p in paths {
                        self.queue_ui.edit_draft.add_path(&p);
                    }
                }
            }
            Message::QueueEditPickFolder => {
                return Task::perform(crate::attach::pick_folder(), Message::QueueEditPickedFolder)
            }
            Message::QueueEditPickedFolder(p) => {
                if let (Some(p), true) = (p, self.queue_ui.editing.is_some()) {
                    self.queue_ui.edit_draft.add_path(&p);
                }
            }
            Message::QueueEditCancel => {
                self.queue_ui.editing = None;
                self.queue_ui.edit_draft = crate::composer::Draft::default();
            }
            Message::QueueItemOp { agent, item, op } => {
                if self
                    .queue_ui
                    .editing
                    .as_ref()
                    .is_some_and(|(_, i, _)| *i == item)
                {
                    self.queue_ui.editing = None;
                }
                self.send(match op {
                    QueueOp::Move(to) => crate::cmd::queue_move(agent, item, to),
                    QueueOp::Cancel => EngineCommand::QueueCancel { agent, item },
                    QueueOp::Retry => EngineCommand::QueueRetry { agent, item },
                });
            }
            Message::QueuePauseToggle(agent) => {
                let paused = self
                    .agent(&agent)
                    .is_some_and(|a| a.queue.pause.is_paused());
                self.send(if paused {
                    EngineCommand::QueueResume(agent)
                } else {
                    EngineCommand::QueuePause(agent)
                });
            }
            Message::QueueHistory => self.queue_ui.history_open = !self.queue_ui.history_open,
            Message::QueueCopy { agent, item } => {
                let text = self
                    .floor
                    .as_ref()
                    .and_then(|f| f.queues.get(&agent))
                    .and_then(|q| {
                        q.items
                            .iter()
                            .chain(q.now.iter())
                            .chain(q.history.iter())
                            .find(|i| i.id == item)
                    })
                    .map(|it| it.copy_text().to_owned());
                if let Some(text) = text.filter(|s| !s.is_empty()) {
                    self.queue_ui.copied = Some((item, self.ticks));
                    self.queue_ui.last_copied = Some(text.clone());
                    return iced::clipboard::write(text);
                }
            }
            _ => {}
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_on_queue() -> App {
        let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
        app.open_path(std::env::temp_dir());
        for _ in 0..3 {
            let _ = app.update(Message::Tick);
        }
        app
    }

    fn tmp_file(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("am-m6fix4");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, b"hello").unwrap();
        p
    }

    fn paths(app: &App) -> Vec<String> {
        app.floor.as_ref().unwrap().queues["api-dev"]
            .items
            .iter()
            .find(|i| i.id == "q2")
            .unwrap()
            .attachments
            .iter()
            .map(|a| a.path.clone())
            .collect()
    }

    fn edit_start(app: &mut App) {
        let _ = app.update(Message::QueueEditStart {
            agent: "api-dev".into(),
            item: "q2".into(),
        });
        assert!(
            app.queue_ui.editing.is_some(),
            "q2 is the user's editable item"
        );
    }

    /// M6-4: the edit dialog adds an attachment, and swapping one for another (same count) is
    /// still saved because paths are compared, not the length.
    #[test]
    fn edit_adds_an_attachment_and_a_swap_of_equal_length_is_saved() {
        let mut app = app_on_queue();
        let a = tmp_file("a.txt");
        let b = tmp_file("b.txt");
        edit_start(&mut app);
        let _ = app.update(Message::QueueEditPicked(vec![a.clone()]));
        let _ = app.update(Message::QueueEditSave);
        let _ = app.update(Message::Tick);
        assert_eq!(paths(&app), [a.display().to_string()]);

        edit_start(&mut app);
        let _ = app.update(Message::QueueEditRemoveAtt(0));
        let _ = app.update(Message::QueueEditPicked(vec![b.clone()]));
        let _ = app.update(Message::QueueEditSave);
        let _ = app.update(Message::Tick);
        assert_eq!(
            paths(&app),
            [b.display().to_string()],
            "the swap was not dropped"
        );
    }

    /// M6-4: a refused chip (missing file) blocks Save, like the composer.
    #[test]
    fn edit_with_a_refused_chip_does_not_save() {
        let mut app = app_on_queue();
        edit_start(&mut app);
        let _ = app.update(Message::QueueEditPicked(vec![PathBuf::from(
            "Z:/no/such/file.txt",
        )]));
        assert!(app.queue_ui.edit_draft.has_bad());
        let _ = app.update(Message::QueueEditSave);
        assert!(app.queue_ui.editing.is_some(), "the dialog stays open");
        let _ = app.update(Message::QueueEditRemoveAtt(0));
        let _ = app.update(Message::QueueEditSave);
        assert!(app.queue_ui.editing.is_none());
    }

    #[test]
    fn queue_copy_copies_full_text_for_queued_failed_long_and_history_items() {
        let mut app = app_on_queue();
        let long_prompt = format!(
            "Long multiline prompt exceeding 110 characters: {} \nline two with details",
            "x".repeat(120)
        );
        let _ = app.update(Message::OpenDetail("api-dev".into()));
        let _ = app.update(Message::Composer(crate::composer::ComposerMsg::Edit(
            text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(
                long_prompt.clone(),
            ))),
        )));
        let _ = app.update(Message::Composer(crate::composer::ComposerMsg::Send));
        let _ = app.update(Message::Tick);

        let long_id = app.floor.as_ref().unwrap().queues["api-dev"]
            .items
            .iter()
            .find(|i| i.text == long_prompt)
            .unwrap()
            .id
            .clone();

        // Queued long (>110 chars) item copies full text, never ellipsized.
        let _ = app.update(Message::QueueCopy {
            agent: "api-dev".into(),
            item: long_id.clone(),
        });
        assert_eq!(
            app.queue_ui.last_copied.as_deref(),
            Some(long_prompt.as_str())
        );
        assert_eq!(
            app.queue_ui.copied.as_ref().map(|c| c.0.as_str()),
            Some(long_id.as_str())
        );

        // Failed item (reviewer r2) copies full text.
        let failed_item = app.floor.as_ref().unwrap().queues["reviewer"]
            .items
            .iter()
            .find(|i| i.state == QueueState::Failed)
            .unwrap()
            .clone();
        let _ = app.update(Message::QueueCopy {
            agent: "reviewer".into(),
            item: failed_item.id.clone(),
        });
        assert_eq!(
            app.queue_ui.last_copied.as_deref(),
            Some(failed_item.text.as_str())
        );

        // History item (api-dev h1) copies full text.
        let hist_item = app.floor.as_ref().unwrap().queues["api-dev"].history[0].clone();
        let _ = app.update(Message::QueueCopy {
            agent: "api-dev".into(),
            item: hist_item.id.clone(),
        });
        assert_eq!(
            app.queue_ui.last_copied.as_deref(),
            Some(hist_item.text.as_str())
        );
    }

    #[test]
    fn queue_continue_on_failure_toggle_renders_and_updates_backend() {
        let mut app = app_on_queue();
        assert!(!app.queue_continue_on_failure);
        assert!(!app.backend.queue_continue_on_failure());

        let _ = app.update(Message::QueueContinueOnFailure(true));
        assert!(app.queue_continue_on_failure);
        assert!(app.backend.queue_continue_on_failure());

        let _ = app.update(Message::OpenQueue("reviewer".into()));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Nav(Screen::Providers));
        let _ = app.view(iced::window::Id::unique());
    }
}
