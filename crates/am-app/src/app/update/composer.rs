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
use crate::composer::{
    CancelledTurn, ComposerMsg, ComposerOrigin, Draft, Notice, NoticeKind, SendMode, Sending,
};
use crate::model::*;

impl App {
    pub(crate) fn tab_key(&self) -> TabKey {
        self.tabs.get(self.active).map_or(0, |t| t.key)
    }

    pub(crate) fn draft_mut_in(&mut self, tab_key: TabKey, agent: &str) -> &mut Draft {
        self.composer
            .drafts
            .entry((tab_key, agent.to_string()))
            .or_default()
    }

    #[cfg(test)]
    pub(crate) fn draft_mut(&mut self, agent: &str) -> &mut Draft {
        let key = self.tab_key();
        self.draft_mut_in(key, agent)
    }

    /// Lazy-load persisted prompt history for `target` on `floor` (M14.2, M24b).
    pub(crate) fn ensure_prompt_history_for(&mut self, floor: FloorId, target: &str) {
        if !self
            .tabs
            .iter()
            .find(|t| t.id == Some(floor))
            .is_some_and(|t| t.ready)
        {
            return;
        }
        let target = crate::composer::history_target(target).to_string();
        if self
            .composer
            .history_requested
            .insert((floor, target.clone()))
        {
            self.backend
                .send(floor, EngineCommand::PromptHistoryLoad(target));
        }
    }

    /// Lazy-load persisted prompt history for `target` (agent id or `"chat"`, M14.2).
    pub(crate) fn ensure_prompt_history(&mut self, target: &str) {
        if let Some(fid) = self.active_floor_id() {
            self.ensure_prompt_history_for(fid, target);
        }
    }

    pub(crate) fn update_composer(&mut self, m: ComposerMsg) -> Task<Message> {
        let floor = self.active_floor_id().unwrap_or(0);
        let origin = ComposerOrigin::Main {
            tab_key: self.tab_key(),
            floor,
        };
        // On the Chat screen the shared box takes drops and pastes.
        if self.screen == Screen::Chat {
            return self.update_composer_in(origin, crate::composer::CHAT_KEY.to_string(), m);
        }
        let Some(agent) = self.selected.clone() else {
            return Task::none();
        };
        self.update_composer_in(origin, agent, m)
    }

    /// A change of the composer text that the app made (history recall, voice transcript): one
    /// undoable step. Undo and redo replay through the composer's own `Edit` message.
    pub(crate) fn composer_undo_external(
        &mut self,
        origin: ComposerOrigin,
        fid: FloorId,
        draft_key: &str,
        before: String,
        after: String,
    ) {
        if before == after {
            return;
        }
        let key = crate::composer::undo_key(fid, draft_key);
        let agent = draft_key.to_owned();
        let f = crate::undo::ActionFn(std::sync::Arc::new(move |act| {
            Message::ComposerIn(origin, agent.clone(), ComposerMsg::Edit(act))
        }));
        self.undo
            .record_editor_external(&key.id(), &before, &after, &f, std::time::Instant::now());
    }

    /// One composer, by draft key: an agent id, `chat` or `thread:<post>` (`composer::Target`).
    pub(crate) fn update_composer_for(&mut self, agent: String, m: ComposerMsg) -> Task<Message> {
        let origin = ComposerOrigin::Main {
            tab_key: self.tab_key(),
            floor: self.active_floor_id().unwrap_or(0),
        };
        self.update_composer_in(origin, agent, m)
    }

    /// Window- and floor-scoped composer update (M24b).
    pub(crate) fn update_composer_in(
        &mut self,
        origin: ComposerOrigin,
        agent: String,
        m: ComposerMsg,
    ) -> Task<Message> {
        let tab_key = origin.tab_key();
        let fid = origin.floor();
        let chat_target = !matches!(
            crate::composer::Target::from_key(&agent),
            crate::composer::Target::Agent(_)
        );
        match m {
            ComposerMsg::ToggleTo(who) => {
                self.draft_mut_in(tab_key, &agent).toggle_to(&who);
                return Task::none();
            }
            ComposerMsg::Picker(on) => {
                self.draft_mut_in(tab_key, &agent).picker = on;
                return Task::none();
            }
            _ => {}
        }
        let hist_target = crate::composer::history_target(&agent).to_string();
        match m {
            ComposerMsg::ToggleTo(_) | ComposerMsg::Picker(_) => {}
            ComposerMsg::Edit(action) => {
                if action.is_edit() {
                    self.voice.notes.remove(&(tab_key, agent.clone()));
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
                let d = self.draft_mut_in(tab_key, &agent);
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
                let hist = self
                    .composer
                    .history
                    .get(&(fid, hist_target))
                    .cloned()
                    .unwrap_or_default();
                let d = self.draft_mut_in(tab_key, &agent);
                let before = d.text.text();
                if d.sending.is_none() {
                    d.history_prev(&hist);
                }
                let after = d.text.text();
                self.composer_undo_external(origin, fid, &agent, before, after);
            }
            ComposerMsg::HistoryNext => {
                let hist = self
                    .composer
                    .history
                    .get(&(fid, hist_target))
                    .cloned()
                    .unwrap_or_default();
                let d = self.draft_mut_in(tab_key, &agent);
                let before = d.text.text();
                if d.sending.is_none() {
                    d.history_next(&hist);
                }
                let after = d.text.text();
                self.composer_undo_external(origin, fid, &agent, before, after);
            }
            ComposerMsg::HistoryToggle => {
                let d = self.draft_mut_in(tab_key, &agent);
                if d.sending.is_none() {
                    d.history_open = !d.history_open;
                }
            }
            ComposerMsg::HistoryPick(idx) => {
                let hist = self
                    .composer
                    .history
                    .get(&(fid, hist_target))
                    .cloned()
                    .unwrap_or_default();
                let d = self.draft_mut_in(tab_key, &agent);
                let before = d.text.text();
                if d.sending.is_none() {
                    d.history_pick(&hist, idx);
                }
                let after = d.text.text();
                self.composer_undo_external(origin, fid, &agent, before, after);
            }
            ComposerMsg::SetMode(mode) => {
                let d = self.draft_mut_in(tab_key, &agent);
                d.mode = mode;
                d.notice = None;
            }
            ComposerMsg::Send => {
                if chat_target {
                    self.chat_send(&agent)
                } else {
                    self.composer_send_in(tab_key, fid, &agent)
                }
            }
            ComposerMsg::PickFiles => {
                return Task::perform(attach::pick_files(), move |v| {
                    Message::ComposerIn(origin, agent.clone(), ComposerMsg::Picked(v))
                })
            }
            ComposerMsg::Picked(paths) => {
                let d = self.draft_mut_in(tab_key, &agent);
                for p in paths {
                    d.add_path(&p);
                }
            }
            ComposerMsg::PickFolder => {
                return Task::perform(attach::pick_folder(), move |p| {
                    Message::ComposerIn(origin, agent.clone(), ComposerMsg::PickedFolder(p))
                })
            }
            ComposerMsg::PickedFolder(p) => {
                if let Some(p) = p {
                    self.draft_mut_in(tab_key, &agent).add_path(&p);
                }
            }
            ComposerMsg::PasteKey => {
                return Task::perform(attach::paste_image(), move |p| {
                    Message::ComposerIn(origin, agent.clone(), ComposerMsg::PastedImage(p))
                })
            }
            ComposerMsg::PastedImage(Some(p)) => self.draft_mut_in(tab_key, &agent).add_pasted(&p),
            ComposerMsg::PastedImage(None) => {
                return iced::clipboard::read().map(move |s| {
                    Message::ComposerIn(origin, agent.clone(), ComposerMsg::PastedText(s))
                })
            }
            ComposerMsg::PastedText(Some(s)) => {
                let d = self.draft_mut_in(tab_key, &agent);
                if d.sending.is_none() {
                    d.text
                        .perform(text_editor::Action::Edit(text_editor::Edit::Paste(
                            Arc::new(s),
                        )));
                }
            }
            ComposerMsg::PastedText(None) => {}
            ComposerMsg::Remove(i) => self.draft_mut_in(tab_key, &agent).remove(i),
            ComposerMsg::Dropped(p) => {
                match origin.win(self.main_win) {
                    Some(w) if self.composer.drag_win == Some(w) => {
                        self.composer.drag_win = None;
                    }
                    None => self.composer.drag_fallback = false,
                    _ => {}
                }
                self.draft_mut_in(tab_key, &agent).add_path(&p);
            }
            #[cfg(test)]
            ComposerMsg::DragOver(on) => match origin.win(self.main_win) {
                Some(w) => {
                    if on {
                        self.composer.drag_win = Some(w);
                    } else if self.composer.drag_win == Some(w) {
                        self.composer.drag_win = None;
                    }
                }
                None => self.composer.drag_fallback = on,
            },
            ComposerMsg::CancelSteer => {
                // The waiting Steer is the first open item that was sent as a Steer.
                let item = self
                    .floor_snapshot_by_id(fid)
                    .and_then(|f| f.queues.get(&agent))
                    .and_then(|q| q.items.iter().find(|i| i.steer))
                    .map(|i| i.id.clone());
                if let Some(item) = item {
                    self.backend
                        .send(fid, EngineCommand::QueueCancel { agent, item });
                }
            }
            ComposerMsg::CancelTurn => {
                if !chat_target {
                    self.draft_mut_in(tab_key, &agent).notice = None;
                    self.backend.send(fid, EngineCommand::CancelTurn(agent));
                }
            }
            ComposerMsg::ResendCancelled(item) => {
                if !chat_target {
                    self.backend
                        .send(fid, EngineCommand::ResendCancelled { agent, item });
                }
            }
            ComposerMsg::ResumeQueue => {
                if !chat_target {
                    self.draft_mut_in(tab_key, &agent).cancelled = None;
                    self.backend.send(fid, EngineCommand::QueueResume(agent));
                }
            }
            ComposerMsg::SetPrdMode(mode) => {
                let target = if chat_target {
                    crate::composer::CHAT_KEY.to_string()
                } else {
                    agent.clone()
                };
                let prd_id = {
                    let prds = self.floor_snapshot_by_id(fid).map(|f| &f.prds);
                    let existing_id = prds.and_then(|p| p.pref_for(&target).prd_id);
                    if mode == crate::prd::PromptInjectMode::PrdDev {
                        let valid_existing = existing_id.filter(|id| {
                            prds.is_some_and(|p| {
                                p.find(id).is_some_and(|item| {
                                    item.status.is_targetable() && !item.file_missing
                                })
                            })
                        });
                        valid_existing.or_else(|| {
                            prds.and_then(|p| {
                                p.targetable_items().first().map(|item| item.id.clone())
                            })
                        })
                    } else {
                        existing_id
                    }
                };
                let pref = crate::prd::ComposerPrdPref {
                    mode,
                    prd_id: prd_id.clone(),
                };
                if self.active_floor_id() == Some(fid) {
                    if let Some(f) = self.floor.as_mut() {
                        f.prds.composer_prefs.insert(target.clone(), pref);
                    }
                } else if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == Some(fid)) {
                    if let Some(snap) = tab.snap.as_mut() {
                        snap.prds.composer_prefs.insert(target.clone(), pref);
                    }
                }
                self.backend.send(
                    fid,
                    EngineCommand::PrdSetComposerPref {
                        target,
                        mode: mode.to_core(),
                        prd_id,
                    },
                );
            }
            ComposerMsg::PickPrd(id) => {
                let target = if chat_target {
                    crate::composer::CHAT_KEY.to_string()
                } else {
                    agent.clone()
                };
                let pref = crate::prd::ComposerPrdPref {
                    mode: crate::prd::PromptInjectMode::PrdDev,
                    prd_id: Some(id.clone()),
                };
                if self.active_floor_id() == Some(fid) {
                    if let Some(f) = self.floor.as_mut() {
                        f.prds.composer_prefs.insert(target.clone(), pref);
                    }
                } else if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == Some(fid)) {
                    if let Some(snap) = tab.snap.as_mut() {
                        snap.prds.composer_prefs.insert(target.clone(), pref);
                    }
                }
                self.backend.send(
                    fid,
                    EngineCommand::PrdSetComposerPref {
                        target,
                        mode: crate::prd::PromptInjectMode::PrdDev.to_core(),
                        prd_id: Some(id),
                    },
                );
            }
            ComposerMsg::OpenPrd(opt_id) => {
                return self.open_prd_in_main(fid, opt_id, false);
            }
            ComposerMsg::CreatePrd => {
                return self.open_prd_in_main(fid, None, true);
            }
        }
        Task::none()
    }

    fn composer_send_in(&mut self, tab_key: TabKey, fid: FloorId, agent: &str) {
        let waiting = self
            .agent_in_floor(fid, agent)
            .map_or(0, |a| a.queue.waiting as usize);
        let off = self
            .agent_in_floor(fid, agent)
            .and_then(crate::composer::off_reason)
            .is_some();
        let prd_res: Result<Option<String>, &'static str> = {
            let prds = self.floor_snapshot_by_id(fid).map(|f| &f.prds);
            let pref = prds.map(|p| p.pref_for(agent)).unwrap_or_default();
            if pref.mode == crate::prd::PromptInjectMode::PrdDev {
                match pref
                    .prd_id
                    .as_deref()
                    .and_then(|id| prds.and_then(|p| p.find(id)))
                {
                    Some(s) if s.status.is_targetable() && !s.file_missing => {
                        Ok(Some(s.id.clone()))
                    }
                    Some(_) => {
                        Err("Target PRD is archived/done or missing — switch PRD or use Normal.")
                    }
                    None => {
                        Err("No active or draft PRD selected — create one or switch to Normal.")
                    }
                }
            } else {
                Ok(None)
            }
        };
        let d = self.draft_mut_in(tab_key, agent);
        let prd_id = match prd_res {
            Ok(p) => p,
            Err(why) => {
                d.notice = Some(Notice::new(NoticeKind::Refused, why));
                return;
            }
        };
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
        self.backend.send(
            fid,
            if steer {
                crate::cmd::queue_steer_with_prd(agent, text, &attachments, prd_id)
            } else {
                crate::cmd::queue_add_with_prd(agent, text, false, &attachments, prd_id)
            },
        );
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
            ComposerNote::Queued {
                steer,
                attachments,
                wake_note,
            } => {
                d.clear_after_send();
                self.undo
                    .reset(&crate::composer::undo_key(floor, agent).id());
                let files = if attachments > 0 {
                    format!(
                        " with {attachments} attachment{}",
                        if attachments == 1 { "" } else { "s" }
                    )
                } else {
                    String::new()
                };
                let text = if let Some(wn) = wake_note {
                    if files.is_empty() {
                        wn
                    } else {
                        format!(
                            "{wn} ({attachments} attachment{})",
                            if attachments == 1 { "" } else { "s" }
                        )
                    }
                } else if steer {
                    format!("Steered{files}. The switch is back on Send.")
                } else {
                    format!("Queued{files}. It is typed when the agent is idle.")
                };
                d.notice = Some(Notice::new(NoticeKind::Ok, text));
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
            ComposerNote::TurnCancelled {
                item,
                can_resend,
                text,
                attachments: _,
                input_warning,
            } => {
                d.sending = None;
                d.notice = None;
                d.cancelled = Some(CancelledTurn {
                    item,
                    can_resend,
                    preview: text,
                    input_warning,
                });
            }
            ComposerNote::PromptRestored { text, attachments } => {
                let had_draft = !d.text_trimmed().is_empty() || !d.chips.is_empty();
                d.sending = None;
                d.cancelled = None;
                if had_draft {
                    let existing = d.text.text();
                    if !text.trim().is_empty() {
                        let next_text = if existing.trim().is_empty() {
                            text
                        } else {
                            format!("{}\n\n{}", existing.trim_end(), text)
                        };
                        d.text = text_editor::Content::with_text(&next_text);
                    }
                    d.merge_attachments(attachments);
                } else {
                    d.text = text_editor::Content::with_text(&text);
                    d.set_attachments(attachments);
                }
                d.text
                    .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                d.reset_history_browsing();
                d.history_open = false;
                d.notice = Some(Notice::new(
                    NoticeKind::Ok,
                    if had_draft {
                        "Cancelled prompt merged into your draft; queue resumed."
                    } else {
                        "Cancelled prompt loaded into the box to edit; queue resumed."
                    },
                ));
            }
            ComposerNote::CancelRefused { reason } => {
                d.notice = Some(Notice::new(NoticeKind::CancelRefused, reason));
            }
            ComposerNote::CancelFailed { reason } => {
                d.notice = Some(Notice::new(NoticeKind::CancelFailed, reason));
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

    #[test]
    fn m23a_cancel_turn_pauses_allows_steer_and_send_again_restores_prompt() {
        let mut app = app_with_floor();
        // Make api-dev active on a user prompt turn (n1 in demo is Delivered on api-dev).
        if let Some(a) = app
            .floor
            .as_mut()
            .and_then(|f| f.agents.iter_mut().find(|a| a.id == "api-dev"))
        {
            a.state = AgentState::Active;
        }
        let waiting_before = app.floor.as_ref().unwrap().queues["api-dev"].items.len();

        let _ = app.update(Message::Composer(ComposerMsg::CancelTurn));
        tick(&mut app);

        let a = app.agent("api-dev").unwrap();
        assert_eq!(a.state, AgentState::Idle);
        let q = &app.floor.as_ref().unwrap().queues["api-dev"];
        assert_eq!(q.pause, QueuePause::AfterCancel);

        // Steer stays allowed during QueuePause::AfterCancel (M23a.7f) and renders cleanly.
        let _ = app.update(Message::Composer(ComposerMsg::SetMode(SendMode::Steer)));
        let _ = app.view(iced::window::Id::unique());

        let cancelled = app
            .draft_mut("api-dev")
            .cancelled
            .clone()
            .expect("cancelled notice");
        assert!(cancelled.can_resend);
        let item_id = cancelled.item.expect("cancelled item id");

        // Send again on a cancelled user prompt returns text to the box without sending & lifts pause.
        let _ = app.update(Message::Composer(ComposerMsg::ResendCancelled(item_id)));
        tick(&mut app);
        let d = app.draft_mut("api-dev");
        assert!(d.cancelled.is_none());
        assert!(!d.text_trimmed().is_empty());
        assert_eq!(
            app.floor.as_ref().unwrap().queues["api-dev"].pause,
            QueuePause::Running
        );
        assert_eq!(
            app.floor.as_ref().unwrap().queues["api-dev"].items.len(),
            waiting_before,
            "prompt was returned to the box to edit, not sent yet"
        );

        // CancelRefused and CancelFailed notes render cleanly; Agent messages re-queue via Queued.
        let fid = app.active_floor_id().unwrap();
        app.apply_composer_note(
            fid,
            "api-dev",
            ComposerNote::CancelRefused {
                reason: "Agent is idle".into(),
            },
        );
        assert_eq!(
            app.draft_mut("api-dev").notice.as_ref().map(|n| n.kind),
            Some(NoticeKind::CancelRefused)
        );
        let _ = app.view(iced::window::Id::unique());

        app.apply_composer_note(
            fid,
            "api-dev",
            ComposerNote::CancelFailed {
                reason: "did not stop within 10 s".into(),
            },
        );
        assert_eq!(
            app.draft_mut("api-dev").notice.as_ref().map(|n| n.kind),
            Some(NoticeKind::CancelFailed)
        );
        let _ = app.view(iced::window::Id::unique());
    }

    #[test]
    fn m23a_composer_cancel_renders_across_floor_detail_popout_assist_and_chat() {
        let mut app = app_with_floor();
        // Floor Agents screen (docked pane)
        let _ = app.update(Message::Nav(Screen::Agents));
        let _ = app.view(iced::window::Id::unique());
        // Detail screen (normal active agent + cancelling agent + meeting assistant)
        if let Some(f) = app.floor.as_mut() {
            if let Some(a) = f.agents.iter_mut().find(|a| a.id == "api-dev") {
                a.state = AgentState::Active;
            }
            if let Some(a) = f.agents.iter_mut().find(|a| a.id == "ui-dev") {
                a.state = AgentState::Active;
                a.cancelling = true;
            }
            if let Some(a) = f.agents.iter_mut().find(|a| a.id == "qa") {
                a.assist = true;
                a.state = AgentState::Active;
            }
        }
        for id in ["api-dev", "ui-dev", "qa"] {
            let _ = app.update(Message::OpenDetail(id.into()));
            let _ = app.view(iced::window::Id::unique());
        }
        // Chat screen (no Cancel button)
        let _ = app.update(Message::Nav(Screen::Chat));
        let _ = app.view(iced::window::Id::unique());
        // Queue screen with AfterCancel pause
        if let Some(q) = app.floor.as_mut().and_then(|f| f.queues.get_mut("api-dev")) {
            q.pause = QueuePause::AfterCancel;
        }
        let _ = app.update(Message::OpenQueue("api-dev".into()));
        let _ = app.view(iced::window::Id::unique());
    }

    #[test]
    fn prompt_restored_loads_empty_draft_and_merges_non_empty_draft_without_wiping() {
        let mut app = app_with_floor();
        let fid = app.active_floor_id().unwrap();
        let tmp = std::env::temp_dir();
        let att_a = AttachDraft {
            kind: AttKind::File,
            name: "a.txt".into(),
            path: tmp.join("m23a_s1_a.txt").display().to_string(),
            size: Some(12),
            pasted: false,
        };
        let att_b = AttachDraft {
            kind: AttKind::File,
            name: "b.txt".into(),
            path: tmp.join("m23a_s1_b.txt").display().to_string(),
            size: Some(24),
            pasted: false,
        };

        // Empty draft: restores text and attachments directly.
        app.apply_composer_note(
            fid,
            "api-dev",
            ComposerNote::PromptRestored {
                text: "cancelled prompt".into(),
                attachments: vec![att_a.clone()],
            },
        );
        {
            let d = app.draft_mut("api-dev");
            assert_eq!(d.text_trimmed(), "cancelled prompt");
            assert_eq!(d.chips.len(), 1);
            assert_eq!(d.chips[0].att.path, att_a.path);
            assert_eq!(
                d.notice.as_ref().map(|n| n.text.as_str()),
                Some("Cancelled prompt loaded into the box to edit; queue resumed.")
            );
        }

        // Non-empty draft with text and chips: preserves existing text & chips, appends restored text
        // after a blank line, and merges unique attachments without duplicating att_a.
        app.draft_mut("api-dev").text = text_editor::Content::with_text("new draft");
        app.draft_mut("api-dev")
            .set_attachments(vec![att_a.clone()]);
        app.apply_composer_note(
            fid,
            "api-dev",
            ComposerNote::PromptRestored {
                text: "old cancelled".into(),
                attachments: vec![att_a.clone(), att_b.clone()],
            },
        );
        {
            let d = app.draft_mut("api-dev");
            assert_eq!(d.text_trimmed(), "new draft\n\nold cancelled");
            assert_eq!(d.chips.len(), 2);
            assert_eq!(d.chips[0].att.path, att_a.path);
            assert_eq!(d.chips[1].att.path, att_b.path);
            assert_eq!(
                d.notice.as_ref().map(|n| n.text.as_str()),
                Some("Cancelled prompt merged into your draft; queue resumed.")
            );
        }

        // Chips-only draft (no text): keeps existing chip and loads restored text.
        app.draft_mut("api-dev").text = text_editor::Content::new();
        app.draft_mut("api-dev")
            .set_attachments(vec![att_b.clone()]);
        app.apply_composer_note(
            fid,
            "api-dev",
            ComposerNote::PromptRestored {
                text: "restored text".into(),
                attachments: vec![att_a.clone()],
            },
        );
        let d = app.draft_mut("api-dev");
        assert_eq!(d.text_trimmed(), "restored text");
        assert_eq!(d.chips.len(), 2);
        assert_eq!(d.chips[0].att.path, att_b.path);
        assert_eq!(d.chips[1].att.path, att_a.path);
    }
}
