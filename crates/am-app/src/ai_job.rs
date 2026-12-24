//! UI state, messages and notes of AI jobs run by temps (M27, plan-m27.md section 1).
//!
//! Boundary: no disk access here. Every start, cancel and listing goes through
//! `EngineCommand::AiJob*` / `Prd*`; the engine answers with [`AiJobNote`]s.

use std::collections::HashMap;

use crate::bridge::Backend;
use crate::model::{LoginState, Provider, ProviderInfo};

pub use am_engine::{
    AiJobEvent, AiJobInput, AiJobKind, AiJobPhase, AiJobRequest, AiJobResult, PrdAiEvent,
    PrdDraftView, PrdReviewItem, TemplateRef,
};

/// Where a remembered provider/model choice is used (`app.json` extra `aiJobChoices`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiUse {
    WorkflowReview,
    PrdReview,
    PrdWriter,
    PrdReviewer,
}

impl AiUse {
    /// Key inside `aiJobChoices`.
    pub fn key(self) -> &'static str {
        match self {
            AiUse::WorkflowReview => "workflowReview",
            AiUse::PrdReview => "prdReview",
            AiUse::PrdWriter => "prdWriter",
            AiUse::PrdReviewer => "prdReviewer",
        }
    }

    pub const ALL: [AiUse; 4] = [
        AiUse::WorkflowReview,
        AiUse::PrdReview,
        AiUse::PrdWriter,
        AiUse::PrdReviewer,
    ];
}

/// What the engine said about AI jobs, mapped by `engine_backend.rs`.
#[derive(Debug, Clone)]
pub enum AiJobNote {
    /// One job changed phase.
    Event(Box<AiJobEvent>),
    /// Answer to `AiJobList`: running jobs and interrupted ones after a restart.
    List(Vec<AiJobEvent>),
    /// News of the PRD AI store (review history, drafts, accepted or discarded drafts).
    Prd(Box<PrdAiEvent>),
}

/// Messages of the AI-job UI.
#[derive(Debug, Clone)]
pub enum AiJobMsg {
    /// Cancel a running or waiting job.
    Cancel(String),
    /// A picker's provider changed: the model list reloads with that provider's default.
    PickProvider(AiUse, Provider),
    /// A picker's model changed.
    PickModel(AiUse, String),
    /// Does nothing (a placeholder row of a dropdown was picked).
    Noop,
    /// Open `.agentmonitor/ai-jobs/<job>/` (the log of a failed job).
    OpenLog(String),
}

/// The provider and model each picker remembers. Loaded once at start (the view must not read
/// files); saved through the backend on every change.
#[derive(Debug, Default)]
pub struct AiPicks {
    choices: HashMap<AiUse, (Provider, String)>,
}

impl AiPicks {
    pub fn load(backend: &dyn Backend) -> Self {
        let mut choices = HashMap::new();
        for which in AiUse::ALL {
            if let Some(c) = backend.ai_choice(which) {
                choices.insert(which, c);
            }
        }
        Self { choices }
    }

    pub fn get(&self, which: AiUse) -> Option<&(Provider, String)> {
        self.choices.get(&which)
    }

    pub fn set(&mut self, which: AiUse, provider: Provider, model: String) {
        self.choices.insert(which, (provider, model));
    }
}

/// Why Run must stay disabled for this provider and model, or `None` when it may run.
/// `Unverified` logins are allowed: the temp's own login check decides (plan 1.4).
pub fn run_blocker(provider: Provider, model: &str, providers: &[ProviderInfo]) -> Option<String> {
    let Some(info) = providers.iter().find(|p| p.cfg.provider == provider) else {
        return Some(format!(
            "{} is not set up. Open Providers.",
            provider.name()
        ));
    };
    match info.login {
        LoginState::NotLoggedIn => {
            return Some(format!(
                "Not logged in to {}. Sign in from Providers.",
                provider.name()
            ))
        }
        LoginState::NotInstalled => return Some(format!("{} is not installed.", provider.name())),
        _ => {}
    }
    if !crate::handoff::models_for_provider(provider, providers)
        .iter()
        .any(|m| m == model)
    {
        return Some("Pick a model from the list.".to_owned());
    }
    None
}

/// Used windows of a provider at or above this percentage show a warning (plan 1.9).
pub const LIMIT_WARN_PCT: u8 = 90;

/// Per-floor AI-job state: the newest event of every job the UI has seen.
#[derive(Debug, Default)]
pub struct AiJobUi {
    pub jobs: HashMap<String, AiJobEvent>,
    /// Newest PRD AI store news, kept for F3.
    pub drafts: Vec<PrdDraftView>,
}

impl AiJobUi {
    /// The job of `kind` that is not finished yet, if any.
    pub fn active(&self, kind: AiJobKind) -> Option<&AiJobEvent> {
        self.jobs
            .values()
            .find(|j| j.kind.slot() == kind.slot() && !j.phase.is_final())
    }

    pub fn apply(&mut self, note: AiJobNote) {
        match note {
            AiJobNote::Event(e) => {
                // A new run of the same thing replaces an interrupted one (the engine removes its
                // folder too), so the old one never comes back over the new one.
                if !matches!(e.phase, AiJobPhase::Interrupted | AiJobPhase::Refused) {
                    self.jobs.retain(|id, old| {
                        *id == e.job
                            || old.phase != AiJobPhase::Interrupted
                            || old.kind.slot() != e.kind.slot()
                            || (e.kind == AiJobKind::PrdReview && old.prd != e.prd)
                    });
                }
                self.jobs.insert(e.job.clone(), *e);
            }
            AiJobNote::List(list) => {
                for e in list {
                    self.jobs.insert(e.job.clone(), e);
                }
            }
            AiJobNote::Prd(p) => {
                if let PrdAiEvent::Drafts(d) = *p {
                    self.drafts = d;
                }
            }
        }
    }
}
