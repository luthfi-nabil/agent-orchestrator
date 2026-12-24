//! `Message::AiJob` and the engine's AI-job notes (M27 F1).
use crate::ai_job::{AiJobMsg, AiJobNote};
use crate::app::*;
use crate::bridge::EngineCommand;
use crate::model::FloorId;
use iced::Task;

impl App {
    pub(crate) fn update_ai_job(&mut self, msg: AiJobMsg) -> Task<Message> {
        match msg {
            AiJobMsg::Noop => {}
            AiJobMsg::Cancel(job) => self.send(EngineCommand::AiJobCancel { job }),
            AiJobMsg::PickProvider(which, provider) => {
                let model = crate::handoff::default_model_for(provider, &self.providers);
                self.ai_pick.set(which, provider, model.clone());
                self.backend.save_ai_choice(which, provider, &model);
            }
            AiJobMsg::PickModel(which, model) => {
                let provider = self.ai_choice(which).0;
                self.ai_pick.set(which, provider, model.clone());
                self.backend.save_ai_choice(which, provider, &model);
            }
            AiJobMsg::OpenLog(job) => {
                if let Some(f) = self.floor.as_ref() {
                    let dir = f
                        .folder_path
                        .join(".agentmonitor")
                        .join("ai-jobs")
                        .join(job);
                    if dir.is_dir() {
                        let _ = open::that(dir);
                    }
                }
            }
        }
        Task::none()
    }

    pub(crate) fn apply_ai_job_note(&mut self, floor: FloorId, note: AiJobNote) {
        if let AiJobNote::Event(e) = &note {
            if e.kind == crate::ai_job::AiJobKind::WorkflowReview {
                let e = e.clone();
                self.workflow_job_event(floor, &e);
            }
        }
        self.apply_prd_ai_note(floor, &note);
        self.ai_ui.entry(floor).or_default().apply(note);
    }

    /// The provider and model a picker shows: the remembered choice, else Claude Code's default.
    /// A remembered model that left the list is kept (shown as unavailable), never swapped.
    pub(crate) fn ai_choice(
        &self,
        which: crate::ai_job::AiUse,
    ) -> (crate::model::Provider, String) {
        if let Some(c) = self.ai_pick.get(which) {
            return c.clone();
        }
        let provider = crate::model::Provider::ClaudeCode;
        (
            provider,
            crate::handoff::default_model_for(provider, &self.providers),
        )
    }
}
