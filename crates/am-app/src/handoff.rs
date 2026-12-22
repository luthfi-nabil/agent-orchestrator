//! Job handoff UI state, mirrored model types, and pure helpers (`M23d-F01`,
//! `docs/plan-m23b-d.md` §4 & §6.3; zero Iced widgets).

use crate::model::*;

/// Spec for creating a brand-new worker target during job handoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorkerSpec {
    pub name: String,
    pub provider: Provider,
    pub model: String,
    pub role: String,
    pub goal: String,
}

/// Mission or webhook still targeting a handoff source (`M23d.3g`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffAutomationRef {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub enabled: bool,
}

/// Candidate existing target for a worker/temp handoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffTargetCandidate {
    pub id: String,
    pub name: String,
    pub provider: Provider,
    pub model: String,
    pub sleeping: bool,
    pub running: bool,
}

/// Preview summary returned by `EngineCommand::HandoffPreview` (`M23d.3g`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffPreview {
    pub source: String,
    pub source_name: String,
    pub is_temp: bool,
    pub sleeping: bool,
    pub paused: bool,
    pub tearing_down: bool,
    pub eligible_queue_count: usize,
    pub eligible_inbox_count: usize,
    pub open_cards_count: usize,
    pub open_asks_count: usize,
    pub automations: Vec<HandoffAutomationRef>,
    pub candidates: Vec<HandoffTargetCandidate>,
    pub refusal: Option<String>,
}

/// Handoff notification forwarded from the engine (`M23d-F01`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandoffNote {
    Started {
        kind: String,
        source: String,
        target: String,
    },
    Done {
        kind: String,
        source: String,
        target: String,
        provider: Option<Provider>,
        model: Option<String>,
        summary_note: Option<String>,
    },
    Failed {
        kind: String,
        source: String,
        reason: String,
    },
    OpenLeadModal,
    Preview(HandoffPreview),
}

/// Target mode selector in `Modal::HandoffWorker`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkerHandoffTargetMode {
    #[default]
    Existing,
    New,
}

/// Modal state for switching the orchestrator (`lead`) to another model (`M23d-F02`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeadHandoffModal {
    pub floor: FloorId,
    pub provider: Provider,
    pub model: String,
    pub note: String,
    pub summarize: bool,
    pub submitting: bool,
    pub error: Option<String>,
}

/// Modal state for handing off a worker or running temp (`M23d-F02`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerHandoffModal {
    pub floor: FloorId,
    pub source: String,
    pub source_name: String,
    pub loading: bool,
    pub preview: Option<HandoffPreview>,
    pub target_mode: WorkerHandoffTargetMode,
    pub existing_target: Option<String>,
    pub new_name: String,
    pub new_provider: Provider,
    pub new_model: String,
    pub new_role: String,
    pub new_goal: String,
    pub carry_queue: bool,
    pub carry_cards: bool,
    pub summarize: bool,
    pub note: String,
    pub submitting: bool,
    pub error: Option<String>,
}

/// Confirmation dialog before starting an agent previously marked `handedOffTo` (`M23d.4b`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandedOffStartConfirm {
    pub floor: FloorId,
    pub agent: String,
    pub agent_name: String,
    pub handed_off_to: Option<String>,
}

/// Actions dispatched inside the handoff modals (`M23d-F02`).
#[derive(Debug, Clone)]
pub enum HandoffMsg {
    LeadSelectCandidate(Provider, String),
    LeadProvider(Provider),
    LeadModel(String),
    LeadSummarize(bool),
    LeadNote(String),
    LeadSubmit,
    WorkerTargetMode(WorkerHandoffTargetMode),
    WorkerExistingTarget(String),
    WorkerNewName(String),
    WorkerNewProvider(Provider),
    WorkerNewModel(String),
    WorkerNewRole(String),
    WorkerNewGoal(String),
    WorkerCarryQueue(bool),
    WorkerCarryCards(bool),
    WorkerSummarize(bool),
    WorkerNote(String),
    WorkerSubmit,
    Close,
}

/// Default model name for `p` using configured `providers` or built-in fallback.
pub fn default_model_for(provider: Provider, providers: &[ProviderInfo]) -> String {
    if let Some(info) = providers.iter().find(|p| p.cfg.provider == provider) {
        let def = info.cfg.default_model.trim();
        let stale_codex = provider == Provider::Codex
            && def == "gpt-5.1-codex"
            && !info.models.is_empty()
            && !info
                .models
                .iter()
                .any(|m| m.eq_ignore_ascii_case("gpt-5.1-codex"));
        if !def.is_empty() && !stale_codex {
            return def.to_owned();
        }
        if let Some(first) = info.models.first() {
            return first.clone();
        }
    }
    provider
        .default_models()
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// Known model options for `provider` (used by pickers).
pub fn models_for_provider(provider: Provider, providers: &[ProviderInfo]) -> Vec<String> {
    let mut out = providers
        .iter()
        .find(|p| p.cfg.provider == provider)
        .map(|p| p.models.clone())
        .unwrap_or_else(|| provider.default_models());
    if let Some(def) = providers
        .iter()
        .find(|p| p.cfg.provider == provider)
        .map(|p| p.cfg.default_model.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        let stale_codex = provider == Provider::Codex
            && def == "gpt-5.1-codex"
            && !out.is_empty()
            && !out.iter().any(|m| m.eq_ignore_ascii_case("gpt-5.1-codex"));
        if !stale_codex && !out.iter().any(|m| m.eq_ignore_ascii_case(&def)) {
            out.insert(0, def);
        }
    }
    out
}

fn antigravity_group_for_model(model: &str) -> Option<&'static str> {
    match am_core::limits::agy_group_for_model(model, &std::collections::BTreeMap::new()).as_deref()
    {
        Some("Gemini 4 Argon") => Some("Gemini 4 Argon"),
        Some("Claude and GPT models") => Some("Claude and GPT models"),
        Some("Gemini Models") => Some("Gemini Models"),
        _ => None,
    }
}

/// Live usage-limit reading for `(provider, model)`: `(used_pct, pause_pct, at_or_over_limit, label)`.
pub fn candidate_limit_meter(
    guard: &GuardData,
    provider: Provider,
    model: &str,
) -> Option<(u8, u8, bool, String)> {
    let pl = guard.provider_limit(provider)?;
    if pl.status != LimitStatus::Ok {
        return None;
    }
    let group = (provider == Provider::Antigravity)
        .then(|| antigravity_group_for_model(model))
        .flatten();
    let win = pl.fullest(group).or_else(|| pl.fullest(None))?;
    let at_limit = win.used_pct >= pl.pause_pct;
    let label = match &win.group {
        Some(g) => format!("{g} · {}% ({})", win.used_pct, win.short_name()),
        None => format!("{}% ({})", win.used_pct, win.short_name()),
    };
    Some((win.used_pct, pl.pause_pct, at_limit, label))
}

/// Red warning / block reason when selecting `(provider, model)` as a handoff target.
pub fn candidate_limit_warning(
    guard: &GuardData,
    providers: &[ProviderInfo],
    provider: Provider,
    model: &str,
) -> Option<String> {
    if let Some(info) = providers.iter().find(|p| p.cfg.provider == provider) {
        if info.login == LoginState::NotInstalled {
            return Some(format!("{} is not installed.", provider.name()));
        }
        if info.login == LoginState::NotLoggedIn {
            return Some(format!("{} is not logged in.", provider.name()));
        }
    }
    if let Some(pl) = guard.provider_limit(provider) {
        match pl.status {
            LimitStatus::NotInstalled => {
                return Some(format!("{} is not installed.", provider.name()));
            }
            LimitStatus::NotLoggedIn => {
                return Some(format!("{} is not logged in.", provider.name()));
            }
            LimitStatus::Ok => {
                if let Some((used, pause, true, label)) =
                    candidate_limit_meter(guard, provider, model)
                {
                    return Some(format!(
                        "{} / {} is at its usage limit ({label}, pause threshold {pause}% · {used}% used).",
                        provider.name(),
                        model
                    ));
                }
            }
            LimitStatus::NoReading | LimitStatus::NotApplicable | LimitStatus::Error => {}
        }
    }
    None
}

/// Why "Ask current orchestrator for a summary first" is disabled on `LeadHandoffModal`.
pub fn lead_summary_disabled_reason(snap: Option<&FloorSnapshot>) -> Option<&'static str> {
    let f = snap?;
    let lead = f.agents.iter().find(|a| a.kind == AgentKind::Lead)?;
    if lead.is_sleeping() {
        Some("Disabled while lead is sleeping — brief is built from floor files.")
    } else if lead.stopping || lead.stop_reason.is_some() {
        Some("Disabled while lead is stopped — brief is built from floor files.")
    } else if lead.state == AgentState::Paused
        || lead.queue.pause.is_paused()
        || f.guard.agent(&lead.id).is_some_and(|g| !g.pause.is_empty())
    {
        Some("Disabled while lead is paused — brief is built from floor files.")
    } else {
        None
    }
}

/// Why "Ask source for a summary first" is disabled on `WorkerHandoffModal`.
pub fn worker_summary_disabled_reason(
    snap: Option<&FloorSnapshot>,
    source: &str,
    preview: Option<&HandoffPreview>,
) -> Option<&'static str> {
    if let Some(p) = preview {
        if p.sleeping {
            return Some("Disabled while source is sleeping (sleeping source is not woken).");
        }
        if p.paused {
            return Some("Disabled while source is paused — brief is built from floor files.");
        }
    }
    let f = snap?;
    let a = f.agents.iter().find(|a| a.id == source)?;
    if a.is_sleeping() {
        Some("Disabled while source is sleeping (sleeping source is not woken).")
    } else if a.stopping || a.stop_reason.is_some() || a.is_archived() {
        Some("Disabled while source is stopped — brief is built from floor files.")
    } else if a.state == AgentState::Paused
        || a.queue.pause.is_paused()
        || f.guard.agent(&a.id).is_some_and(|g| !g.pause.is_empty())
    {
        Some("Disabled while source is paused — brief is built from floor files.")
    } else {
        None
    }
}

impl LeadHandoffModal {
    /// Open the Lead Switch modal pre-filled with the first available non-current `AGENTS.md`
    /// backup model if any, falling back to the first available non-current provider/model.
    pub fn open_for_floor(
        floor: FloorId,
        snap: Option<&FloorSnapshot>,
        providers: &[ProviderInfo],
    ) -> Self {
        let lead = snap.and_then(|f| f.agents.iter().find(|a| a.kind == AgentKind::Lead));
        let cur_prov = lead.map(|l| l.provider);
        let cur_model = lead.map(|l| l.model.as_str()).unwrap_or("");
        let is_same =
            |p: Provider, m: &str| cur_prov == Some(p) && cur_model.eq_ignore_ascii_case(m.trim());
        let empty_guard = GuardData::default();
        let guard = snap.map(|f| &f.guard).unwrap_or(&empty_guard);

        let picked_backup = snap.and_then(|f| {
            f.guard
                .lead_backup_models
                .iter()
                .find(|b| {
                    !is_same(b.provider, &b.model)
                        && candidate_limit_warning(guard, providers, b.provider, &b.model).is_none()
                })
                .or_else(|| {
                    f.guard
                        .lead_backup_models
                        .iter()
                        .find(|b| !is_same(b.provider, &b.model))
                })
                .map(|b| (b.provider, b.model.clone()))
        });

        let (provider, model) = picked_backup.unwrap_or_else(|| {
            for p in Provider::ALL {
                if p == Provider::Custom {
                    continue;
                }
                for m in models_for_provider(p, providers) {
                    if !is_same(p, &m) && candidate_limit_warning(guard, providers, p, &m).is_none()
                    {
                        return (p, m);
                    }
                }
            }
            let p = cur_prov
                .filter(|p| *p != Provider::Antigravity)
                .unwrap_or(Provider::Antigravity);
            let m = default_model_for(p, providers);
            (p, m)
        });

        Self {
            floor,
            provider,
            model,
            note: String::new(),
            summarize: false,
            submitting: false,
            error: None,
        }
    }
}

impl WorkerHandoffModal {
    /// Open the Worker/Temp Handoff modal in loading state while waiting for `HandoffPreview`.
    pub fn open_for_floor(
        floor: FloorId,
        source: &str,
        snap: Option<&FloorSnapshot>,
        providers: &[ProviderInfo],
    ) -> Self {
        let src = snap.and_then(|f| f.agents.iter().find(|a| a.id == source));
        let source_name = src.map_or_else(|| source.to_string(), |a| a.name.clone());
        let new_provider = src
            .map(|a| a.provider)
            .filter(|p| {
                providers
                    .iter()
                    .find(|i| i.cfg.provider == *p)
                    .is_some_and(|i| i.can_start())
            })
            .or_else(|| {
                providers
                    .iter()
                    .find(|i| i.can_start() && i.cfg.provider != Provider::Custom)
                    .map(|i| i.cfg.provider)
            })
            .unwrap_or(Provider::ClaudeCode);
        let new_model = src
            .filter(|a| a.provider == new_provider && !a.model.trim().is_empty())
            .map(|a| a.model.clone())
            .unwrap_or_else(|| default_model_for(new_provider, providers));
        let candidates: Vec<String> = snap
            .map(|f| {
                f.agents
                    .iter()
                    .filter(|a| {
                        a.id != source && !a.is_archived() && !a.assist && !a.is_handed_off()
                    })
                    .map(|a| a.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let target_mode = if candidates.is_empty() {
            WorkerHandoffTargetMode::New
        } else {
            WorkerHandoffTargetMode::Existing
        };
        let existing_target = candidates.into_iter().next();

        Self {
            floor,
            source: source.to_string(),
            source_name,
            loading: true,
            preview: None,
            target_mode,
            existing_target,
            new_name: format!("{source}-2"),
            new_provider,
            new_model,
            new_role: src.map(|a| a.role.clone()).unwrap_or_default(),
            new_goal: src.map(|a| a.goal.clone()).unwrap_or_default(),
            carry_queue: true,
            carry_cards: true,
            summarize: false,
            note: String::new(),
            submitting: false,
            error: None,
        }
    }

    pub fn apply_preview(&mut self, preview: HandoffPreview, _providers: &[ProviderInfo]) {
        self.loading = false;
        self.source_name = preview.source_name.clone();
        if let Some(ref refusal) = preview.refusal {
            self.error = Some(refusal.clone());
        }
        if self
            .existing_target
            .as_ref()
            .is_none_or(|t| !preview.candidates.iter().any(|c| &c.id == t))
        {
            self.existing_target = preview.candidates.first().map(|c| c.id.clone());
        }
        if preview.candidates.is_empty() {
            self.target_mode = WorkerHandoffTargetMode::New;
        }
        if preview.sleeping || preview.paused {
            self.summarize = false;
        }
        self.preview = Some(preview);
    }
}

#[cfg(test)]
mod tests {
    use super::antigravity_group_for_model;
    use crate::model::*;
    use std::collections::BTreeMap;

    #[test]
    fn antigravity_group_for_model_matches_core_table() {
        let empty = BTreeMap::new();
        let cases = [
            ("gemini-pro-orchestrator-g1-pro", Some("Gemini 4 Argon")),
            ("Orchestrator (Argon)", Some("Gemini 4 Argon")),
            ("gemini-4-argon-high", Some("Gemini 4 Argon")),
            ("haiku-5.5", Some("Claude and GPT models")),
            ("fable-5.2", Some("Claude and GPT models")),
            ("o1-preview", Some("Claude and GPT models")),
            ("o3-mini", Some("Claude and GPT models")),
            ("claude-sonnet-5-5-medium", Some("Claude and GPT models")),
            ("gpt-oss-120b-medium", Some("Claude and GPT models")),
            ("orchestrator", Some("Gemini Models")),
            ("Orchestrator (Neon)", Some("Gemini Models")),
            ("gemini-pro-orchestrator-neon", Some("Gemini Models")),
            ("gemini-4-neon-high", Some("Gemini Models")),
            ("", None),
            ("unknown-model", None),
        ];
        for (model, expected) in cases {
            assert_eq!(
                antigravity_group_for_model(model),
                expected,
                "model `{model}`"
            );
            assert_eq!(
                antigravity_group_for_model(model),
                am_core::limits::agy_group_for_model(model, &empty).as_deref(),
                "must stay aligned with am_core for `{model}`"
            );
        }
    }

    #[test]
    fn codex_pickers_show_live_models_without_prepending_stale_builtin() {
        let mut codex = ProviderInfo {
            cfg: ProviderConfig::defaults(Provider::Codex),
            version: Some("0.179.0".into()),
            path: Some("codex".into()),
            login: LoginState::LoggedIn,
            login_detail: "ok".into(),
            brief: BriefResult::NotRun,
            adapter: AdapterLevel::DocsOnly,
            agents: 0,
            models: vec!["gpt-6.3-astra".into(), "gpt-6-luna".into()],
            caps: Vec::new(),
            brief_how: "positional prompt".into(),
            login_running: false,
            brief_running: None,
            checked_at: "10:00".into(),
            cancel_verified: true,
            cancel_enabled: true,
            resume_by_id: false,
            models_refresh: Default::default(),
        };
        let providers = vec![codex.clone()];
        assert_eq!(
            super::models_for_provider(Provider::Codex, &providers),
            vec!["gpt-6.3-astra".to_owned(), "gpt-6-luna".to_owned()]
        );
        assert_eq!(
            super::default_model_for(Provider::Codex, &providers),
            "gpt-6.3-astra"
        );

        codex.cfg.default_model = "gpt-6-luna".into();
        let providers2 = vec![codex];
        assert_eq!(
            super::models_for_provider(Provider::Codex, &providers2),
            vec!["gpt-6.3-astra".to_owned(), "gpt-6-luna".to_owned()]
        );
        assert_eq!(
            super::default_model_for(Provider::Codex, &providers2),
            "gpt-6-luna"
        );
    }
}
