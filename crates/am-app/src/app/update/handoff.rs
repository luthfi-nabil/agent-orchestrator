//! M23d Job Handoff update handlers & multi-window `FloorId` routing (`M23d-F01`).

use iced::Task;

use crate::app::*;
use crate::bridge::EngineCommand;
use crate::handoff::{
    default_model_for, HandedOffStartConfirm, HandoffMsg, HandoffNote, LeadHandoffModal,
    NewWorkerSpec, WorkerHandoffModal, WorkerHandoffTargetMode,
};
use crate::moved_win::MovedModal;

fn apply_handoff_msg_lead(
    m: &mut LeadHandoffModal,
    msg: HandoffMsg,
    providers: &[crate::model::ProviderInfo],
) -> Option<EngineCommand> {
    match msg {
        HandoffMsg::LeadSelectCandidate(p, model) => {
            m.provider = p;
            m.model = model;
            m.error = None;
            None
        }
        HandoffMsg::LeadProvider(p) => {
            if m.provider != p {
                m.provider = p;
                m.model = default_model_for(p, providers);
            }
            m.error = None;
            None
        }
        HandoffMsg::LeadModel(model) => {
            m.model = model;
            m.error = None;
            None
        }
        HandoffMsg::LeadSummarize(on) => {
            m.summarize = on;
            None
        }
        HandoffMsg::LeadNote(note) => {
            m.note = note;
            None
        }
        HandoffMsg::LeadSubmit => {
            if m.submitting {
                return None;
            }
            if m.model.trim().is_empty() {
                m.error = Some("Choose or enter a target model.".into());
                return None;
            }
            m.submitting = true;
            m.error = None;
            Some(EngineCommand::HandoffLead {
                provider: m.provider.id().to_string(),
                model: m.model.trim().to_string(),
                note: m.note.clone(),
                summarize: m.summarize,
            })
        }
        _ => None,
    }
}

fn apply_handoff_msg_worker(
    m: &mut WorkerHandoffModal,
    msg: HandoffMsg,
    providers: &[crate::model::ProviderInfo],
) -> Option<EngineCommand> {
    match msg {
        HandoffMsg::WorkerTargetMode(mode) => {
            m.target_mode = mode;
            m.error = None;
            None
        }
        HandoffMsg::WorkerExistingTarget(id) => {
            m.existing_target = Some(id);
            m.error = None;
            None
        }
        HandoffMsg::WorkerNewName(s) => {
            m.new_name = s;
            m.error = None;
            None
        }
        HandoffMsg::WorkerNewProvider(p) => {
            if m.new_provider != p {
                m.new_provider = p;
                m.new_model = default_model_for(p, providers);
            }
            m.error = None;
            None
        }
        HandoffMsg::WorkerNewModel(s) => {
            m.new_model = s;
            m.error = None;
            None
        }
        HandoffMsg::WorkerNewRole(s) => {
            m.new_role = s;
            None
        }
        HandoffMsg::WorkerNewGoal(s) => {
            m.new_goal = s;
            None
        }
        HandoffMsg::WorkerCarryQueue(on) => {
            m.carry_queue = on;
            None
        }
        HandoffMsg::WorkerCarryCards(on) => {
            m.carry_cards = on;
            None
        }
        HandoffMsg::WorkerSummarize(on) => {
            m.summarize = on;
            None
        }
        HandoffMsg::WorkerNote(s) => {
            m.note = s;
            None
        }
        HandoffMsg::WorkerSubmit => {
            if m.submitting {
                return None;
            }
            let target = match m.target_mode {
                WorkerHandoffTargetMode::Existing => {
                    let Some(tid) = m.existing_target.clone().filter(|s| !s.trim().is_empty())
                    else {
                        m.error = Some("Choose an existing target agent.".into());
                        return None;
                    };
                    am_engine::HandoffTarget::Existing(tid)
                }
                WorkerHandoffTargetMode::New => {
                    if m.new_name.trim().is_empty() {
                        m.error = Some("New agent name is required.".into());
                        return None;
                    }
                    let spec = NewWorkerSpec {
                        name: m.new_name.trim().to_string(),
                        provider: m.new_provider,
                        model: m.new_model.trim().to_string(),
                        role: m.new_role.trim().to_string(),
                        goal: m.new_goal.trim().to_string(),
                    };
                    am_engine::HandoffTarget::New(am_core::registry::NewAgent {
                        name: spec.name,
                        provider: spec.provider.id().to_string(),
                        model: spec.model,
                        role: spec.role,
                        goal: spec.goal,
                        ..Default::default()
                    })
                }
            };
            m.submitting = true;
            m.error = None;
            Some(EngineCommand::HandoffWorker {
                source: m.source.clone(),
                target,
                carry_queue: m.carry_queue,
                carry_cards: m.carry_cards,
                summarize: m.summarize,
                note: m.note.clone(),
            })
        }
        _ => None,
    }
}

impl App {
    pub(crate) fn open_handoff_lead_in(&mut self, floor: FloorId) {
        let modal = LeadHandoffModal::open_for_floor(
            floor,
            self.floor_snapshot_by_id(floor),
            &self.providers,
        );
        if let Some(mw) = self.moved_windows.values_mut().find(|mw| mw.floor == floor) {
            mw.modal = Some(MovedModal::HandoffLead(Box::new(modal)));
            mw.term_focused = false;
        } else {
            self.modal = Some(Modal::HandoffLead(Box::new(modal)));
            self.term_focused = false;
        }
    }

    pub(crate) fn open_handoff_worker_in(&mut self, floor: FloorId, source: String) {
        let modal = WorkerHandoffModal::open_for_floor(
            floor,
            &source,
            self.floor_snapshot_by_id(floor),
            &self.providers,
        );
        if let Some(mw) = self.moved_windows.values_mut().find(|mw| mw.floor == floor) {
            mw.modal = Some(MovedModal::HandoffWorker(Box::new(modal)));
            mw.term_focused = false;
        } else {
            self.modal = Some(Modal::HandoffWorker(Box::new(modal)));
            self.term_focused = false;
        }
        self.backend
            .send(floor, EngineCommand::HandoffPreview(source));
    }

    pub(crate) fn open_start_handed_off_in(&mut self, floor: FloorId, agent: String) {
        let info = self.agent_in_floor(floor, &agent);
        let confirm = HandedOffStartConfirm {
            floor,
            agent: agent.clone(),
            agent_name: info.map_or_else(|| agent.clone(), |a| a.name.clone()),
            handed_off_to: info.and_then(|a| a.handed_off_to.clone()),
        };
        if let Some(mw) = self.moved_windows.values_mut().find(|mw| mw.floor == floor) {
            mw.modal = Some(MovedModal::StartHandedOffConfirm(confirm));
            mw.term_focused = false;
        } else {
            self.modal = Some(Modal::StartHandedOffConfirm(confirm));
            self.term_focused = false;
        }
    }

    pub(crate) fn confirm_start_handed_off(&mut self, floor: FloorId, agent: String) {
        self.restart_pending.remove(&(floor, agent.clone()));
        self.backend
            .send(floor, EngineCommand::ClearHandedOffAndStart(agent));
    }

    pub(crate) fn update_handoff(&mut self, msg: HandoffMsg) -> Task<Message> {
        if matches!(msg, HandoffMsg::Close) {
            if matches!(
                self.modal,
                Some(
                    Modal::HandoffLead(_)
                        | Modal::HandoffWorker(_)
                        | Modal::StartHandedOffConfirm(_)
                )
            ) {
                self.modal = None;
            }
            return Task::none();
        }
        let providers = self.providers.clone();
        let dispatch = match &mut self.modal {
            Some(Modal::HandoffLead(m)) => {
                apply_handoff_msg_lead(m, msg, &providers).map(|cmd| (m.floor, cmd))
            }
            Some(Modal::HandoffWorker(m)) => {
                apply_handoff_msg_worker(m, msg, &providers).map(|cmd| (m.floor, cmd))
            }
            _ => None,
        };
        if let Some((floor, cmd)) = dispatch {
            self.backend.send(floor, cmd);
        }
        Task::none()
    }

    pub(crate) fn update_handoff_in_moved(
        &mut self,
        win: iced::window::Id,
        msg: HandoffMsg,
    ) -> Task<Message> {
        if matches!(msg, HandoffMsg::Close) {
            if let Some(mw) = self.moved_windows.get_mut(&win) {
                if matches!(
                    mw.modal,
                    Some(
                        MovedModal::HandoffLead(_)
                            | MovedModal::HandoffWorker(_)
                            | MovedModal::StartHandedOffConfirm(_)
                    )
                ) {
                    mw.modal = None;
                }
            }
            return Task::none();
        }
        let providers = self.providers.clone();
        let dispatch = self
            .moved_windows
            .get_mut(&win)
            .and_then(|mw| match &mut mw.modal {
                Some(MovedModal::HandoffLead(m)) => {
                    apply_handoff_msg_lead(m, msg, &providers).map(|cmd| (m.floor, cmd))
                }
                Some(MovedModal::HandoffWorker(m)) => {
                    apply_handoff_msg_worker(m, msg, &providers).map(|cmd| (m.floor, cmd))
                }
                _ => None,
            });
        if let Some((floor, cmd)) = dispatch {
            self.backend.send(floor, cmd);
        }
        Task::none()
    }

    pub(crate) fn apply_handoff_note(&mut self, floor: FloorId, note: HandoffNote) {
        match note {
            HandoffNote::OpenLeadModal => {
                self.open_handoff_lead_in(floor);
            }
            HandoffNote::Preview(preview) => {
                let providers = self.providers.clone();
                if let Some(Modal::HandoffWorker(m)) = &mut self.modal {
                    if m.floor == floor && m.source == preview.source {
                        m.apply_preview(preview.clone(), &providers);
                    }
                }
                if let Some(mw) = self.moved_windows.values_mut().find(|mw| mw.floor == floor) {
                    if let Some(MovedModal::HandoffWorker(m)) = &mut mw.modal {
                        if m.floor == floor && m.source == preview.source {
                            m.apply_preview(preview, &providers);
                        }
                    }
                }
            }
            HandoffNote::Started { .. } => {}
            HandoffNote::Done { kind, source, .. } => {
                match &self.modal {
                    Some(Modal::HandoffLead(m)) if m.floor == floor && kind == "lead" => {
                        self.modal = None;
                    }
                    Some(Modal::HandoffWorker(m))
                        if m.floor == floor && kind == "worker" && m.source == source =>
                    {
                        self.modal = None;
                    }
                    _ => {}
                }
                if let Some(mw) = self.moved_windows.values_mut().find(|mw| mw.floor == floor) {
                    match &mw.modal {
                        Some(MovedModal::HandoffLead(_m)) if kind == "lead" => {
                            mw.modal = None;
                        }
                        Some(MovedModal::HandoffWorker(m))
                            if kind == "worker" && m.source == source =>
                        {
                            mw.modal = None;
                        }
                        _ => {}
                    }
                }
            }
            HandoffNote::Failed {
                kind,
                source,
                reason,
            } => {
                if let Some(Modal::HandoffLead(m)) = &mut self.modal {
                    if m.floor == floor && kind == "lead" {
                        m.submitting = false;
                        m.error = Some(reason.clone());
                    }
                }
                if let Some(Modal::HandoffWorker(m)) = &mut self.modal {
                    if m.floor == floor && kind == "worker" && m.source == source {
                        m.submitting = false;
                        m.error = Some(reason.clone());
                    }
                }
                if let Some(mw) = self.moved_windows.values_mut().find(|mw| mw.floor == floor) {
                    if let Some(MovedModal::HandoffLead(m)) = &mut mw.modal {
                        if kind == "lead" {
                            m.submitting = false;
                            m.error = Some(reason.clone());
                        }
                    }
                    if let Some(MovedModal::HandoffWorker(m)) = &mut mw.modal {
                        if kind == "worker" && m.source == source {
                            m.submitting = false;
                            m.error = Some(reason);
                        }
                    }
                }
            }
        }
    }
}
