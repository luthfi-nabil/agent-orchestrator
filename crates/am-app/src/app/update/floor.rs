//! Floor list, agent actions and the clear dialog: the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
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
    pub(crate) fn update_floor(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectAgent(id) => self.select(Some(id)),
            Message::OpenDetail(id) => {
                self.select(Some(id.clone()));
                self.detail_tab = DetailTab::Terminal;
                self.screen = Screen::Detail(id);
                self.term_focused = false;
            }
            Message::OpenQueue(id) => {
                self.select(Some(id.clone()));
                self.detail_tab = DetailTab::Queue;
                self.screen = Screen::Detail(id);
                self.term_focused = false;
            }
            Message::SetFilter(f) => self.filter = f,
            Message::FilterText(s) => self.filter_text = s,
            Message::ToggleArchived => self.archived_open = !self.archived_open,
            Message::PaneResized(ev) => self.panes.resize(ev.split, ev.ratio),
            Message::Archive(id) => {
                if let Some(fid) = self.active_floor_id() {
                    self.restart_pending.remove(&(fid, id.clone()));
                }
                self.send(EngineCommand::ArchiveAgent(id));
            }
            Message::Restore(id) => self.send(EngineCommand::RestoreAgent(id)),
            Message::Remove(id) => {
                // Only an archived agent that is not the lead can be removed.
                let found = self
                    .agent(&id)
                    .filter(|a| a.is_archived() && a.kind != AgentKind::Lead)
                    .map(|a| a.name.clone());
                if let Some(name) = found {
                    self.modal = Some(Modal::RemoveAgent { id, name });
                    self.term_focused = false;
                }
            }
            Message::RemoveGo => {
                if let Some(Modal::RemoveAgent { id, .. }) = self.modal.take() {
                    if let Some(fid) = self.active_floor_id() {
                        self.restart_pending.remove(&(fid, id.clone()));
                    }
                    if self.selected.as_deref() == Some(id.as_str()) {
                        self.select(None);
                    }
                    if matches!(&self.screen, Screen::Detail(d) if *d == id) {
                        self.screen = Screen::Agents;
                    }
                    self.send(EngineCommand::RemoveAgent(id));
                }
            }
            Message::Restart(id) => {
                if let Some(fid) = self.active_floor_id() {
                    self.restart_agent_in(fid, id);
                }
            }
            Message::StartFresh(id) => {
                if let Some(fid) = self.active_floor_id() {
                    self.start_fresh_in(fid, id);
                }
            }
            Message::SleepAgent(id) => {
                if let Some(fid) = self.active_floor_id() {
                    self.sleep_agent_in(fid, id, false);
                }
            }
            Message::SleepConfirmGo => {
                if let Some(Modal::SleepConfirm { floor, agent, .. }) = self.modal.take() {
                    self.sleep_agent_in(floor, agent, true);
                }
            }
            Message::WakeAgent(id) => {
                if let Some(fid) = self.active_floor_id() {
                    self.wake_agent_in(fid, id);
                }
            }
            Message::StartAllAgents => {
                if let Some(fid) = self.active_floor_id() {
                    self.backend.send(fid, EngineCommand::StartAllAgents);
                }
            }
            Message::OpenHandoffLead => {
                if let Some(fid) = self.active_floor_id() {
                    self.open_handoff_lead_in(fid);
                }
            }
            Message::OpenHandoffWorker(source) => {
                if let Some(fid) = self.active_floor_id() {
                    self.open_handoff_worker_in(fid, source);
                }
            }
            Message::StartHandedOffAsk(agent) => {
                if let Some(fid) = self.active_floor_id() {
                    self.open_start_handed_off_in(fid, agent);
                }
            }
            Message::StartHandedOffConfirmGo => {
                if let Some(Modal::StartHandedOffConfirm(c)) = self.modal.take() {
                    self.confirm_start_handed_off(c.floor, c.agent);
                }
            }
            Message::Handoff(m) => return self.update_handoff(m),
            Message::Clear(id) => {
                let name = self.agent(&id).map(|a| a.name.clone()).unwrap_or_default();
                self.modal = Some(Modal::Clear(Box::new(ClearState {
                    agent: id,
                    name,
                    phase: ClearPhase::Confirm,
                })));
                self.term_focused = false;
            }
            Message::ClearGo => {
                let target = match &self.modal {
                    Some(Modal::Clear(c)) if matches!(c.phase, ClearPhase::Confirm) => {
                        Some(c.agent.clone())
                    }
                    _ => None,
                };
                if let Some(id) = target {
                    let before = self.agent(&id).and_then(|a| a.context_pct);
                    if let Some(Modal::Clear(c)) = &mut self.modal {
                        c.phase = ClearPhase::Running {
                            since: std::time::Instant::now(),
                            ctx_before: before,
                            stage: ClearStep::Summary,
                            result: None,
                        };
                    }
                    self.send(EngineCommand::ClearAgent(id));
                }
            }
            Message::ClearClose => self.modal = None,
            Message::ClearOpenHandoff => {
                self.modal = None;
                self.mem_ui.file = Some(MemFile::Handoff);
                let _ = self.update(Message::DetailTab(DetailTab::Memory));
            }
            _ => {}
        }
        Task::none()
    }

    pub(crate) fn sleep_agent_in(&mut self, floor: FloorId, id: String, force_non_resumable: bool) {
        self.backend.send(
            floor,
            EngineCommand::SleepAgent {
                id,
                force_non_resumable,
            },
        );
    }

    pub(crate) fn wake_agent_in(&mut self, floor: FloorId, id: String) {
        self.backend.send(floor, EngineCommand::WakeAgent(id));
    }

    pub(crate) fn apply_sleep_note(&mut self, floor: FloorId, note: SleepNote) {
        match note {
            SleepNote::NeedsConfirm { agent, provider } => {
                if let Some(mw) = self.moved_windows.values_mut().find(|mw| mw.floor == floor) {
                    mw.modal = Some(crate::moved_win::MovedModal::SleepConfirm { agent, provider });
                    mw.term_focused = false;
                } else if Some(floor) == self.active_floor_id() {
                    self.modal = Some(Modal::SleepConfirm {
                        floor,
                        agent,
                        provider,
                    });
                    self.term_focused = false;
                }
            }
            SleepNote::Slept { agent, .. } => {
                if matches!(
                    &self.modal,
                    Some(Modal::SleepConfirm { floor: f, agent: a, .. }) if *f == floor && *a == agent
                ) {
                    self.modal = None;
                }
                if let Some(mw) = self.moved_windows.values_mut().find(|mw| mw.floor == floor) {
                    if matches!(
                        &mw.modal,
                        Some(crate::moved_win::MovedModal::SleepConfirm { agent: a, .. }) if *a == agent
                    ) {
                        mw.modal = None;
                    }
                }
            }
            SleepNote::BackgroundTabsSetting { enabled } => {
                self.sleep_background_tabs_on_start = enabled;
            }
            SleepNote::Refused { .. }
            | SleepNote::Woken { .. }
            | SleepNote::WakeFailed { .. }
            | SleepNote::StartedAll { .. } => {}
        }
    }
}
