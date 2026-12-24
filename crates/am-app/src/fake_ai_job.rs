//! Demo AI jobs (M27): a job walks Starting, Running, then Completed on timers, so the demo app
//! can show every strip state without a real temp. A prompt containing `fail` makes the job fail.

use am_engine::EngineCommand;

use crate::ai_job::{
    AiJobEvent, AiJobInput, AiJobKind, AiJobNote, AiJobPhase, AiJobRequest, AiJobResult,
    PrdAiEvent, PrdDraftView, PrdReviewItem,
};
use crate::bridge::EngineEvent;
use crate::model::FloorId;

/// Ticks (66 ms) between the phases.
const START_AFTER: u64 = 10;
const RUN_FOR: u64 = 120;

#[derive(Default)]
pub(crate) struct DemoAiJobs {
    tick: u64,
    /// Events that fire at a tick.
    pending: Vec<(u64, AiJobEvent)>,
    live: Vec<AiJobRequest>,
    drafts: Vec<PrdDraftView>,
    reviews: Vec<(String, PrdReviewItem, String)>,
    seq: u32,
}

impl DemoAiJobs {
    /// Dev aid (`AM_DEMO_SEED`): two AI drafts, one reviewed, so the strip and preview can be seen.
    pub(crate) fn seeded() -> Self {
        let mut s = Self::default();
        if std::env::var_os("AM_DEMO_SEED").is_none() {
            return s;
        }
        s.drafts.push(PrdDraftView {
            draft: "draft-seed-1".into(),
            prompt: "Let members sign in with a passkey instead of a password. Web first. Keep SMS codes as a fallback.".into(),
            suggested_title: Some("Passkey sign-in".into()),
            text: "## Problem Statement\n\nMembers forget passwords and get locked out. Support gets 300 reset tickets a week.\n\n## Goals & Success Criteria\n\n- 40% of web sign-ins use a passkey by M9.\n\n## Scope\n\n### In scope\n\n- Passkey sign-in and setup on web.\n- SMS code fallback for one release.\n\n### Out of scope\n\n- Mobile apps.\n\n## Open Questions\n\n- Do shared family PCs need a warning?\n".into(),
            review: Some("## Gaps\n\n- No acceptance criteria section.\n\n## Unclear or untestable requirements\n\n- \"Web first\" has no date.\n\n## Suggestions\n\n- Add a failure-rate goal. A revision is included.\n".into()),
            rewrite: Some("## Problem Statement\n\nMembers forget passwords and get locked out.\n\n## Goals & Success Criteria\n\n- 40% of web sign-ins use a passkey by M9.\n- Passkey failure rate under 2%.\n".into()),
            writer: ("claude".into(), "opus-5.5".into()),
            reviewer: Some(("codex".into(), "gpt-6.3-astra".into())),
            created_at: "2026-12-23T14:20:00Z".into(),
            template: crate::ai_job::TemplateRef::BuiltIn,
        });
        s.drafts.push(PrdDraftView {
            draft: "draft-seed-2".into(),
            prompt: "Export the audit log as CSV.".into(),
            suggested_title: Some("Audit log export".into()),
            text: "## Goal\n\nExport the audit log.\n".into(),
            review: None,
            rewrite: None,
            writer: ("claude".into(), "sonnet-5.5".into()),
            reviewer: None,
            created_at: "2026-12-22T10:00:00Z".into(),
            template: crate::ai_job::TemplateRef::BuiltIn,
        });
        s
    }
}

fn event(req: &AiJobRequest, phase: AiJobPhase) -> AiJobEvent {
    AiJobEvent {
        job: req.job.clone(),
        kind: req.kind,
        phase,
        step: None,
        reason: None,
        temp: Some(format!(
            "ai-{}",
            &req.job.chars().take(6).collect::<String>()
        )),
        started_at: Some(chrono::Utc::now().to_rfc3339()),
        provider: req.provider.clone(),
        model: req.model.clone(),
        result: None,
        warnings: Vec::new(),
        prd: match &req.input {
            AiJobInput::Prd { id, .. } => Some(id.clone()),
            _ => None,
        },
        generate: match &req.input {
            AiJobInput::Generate {
                prompt,
                template,
                reviewer,
                regenerate_of,
            } => Some(am_engine::JobGen {
                prompt: prompt.clone(),
                template: template.to_code(),
                reviewer: reviewer.clone(),
                regenerate_of: regenerate_of.clone(),
            }),
            _ => None,
        },
    }
}

fn prompt_of(req: &AiJobRequest) -> String {
    match &req.input {
        AiJobInput::Generate { prompt, .. } => prompt.clone(),
        _ => String::new(),
    }
}

fn wrap(floor: FloorId, e: AiJobEvent) -> EngineEvent {
    EngineEvent::AiJob {
        floor,
        note: AiJobNote::Event(Box::new(e)),
    }
}

fn prd_ai(floor: FloorId, p: PrdAiEvent) -> EngineEvent {
    EngineEvent::AiJob {
        floor,
        note: AiJobNote::Prd(Box::new(p)),
    }
}

impl DemoAiJobs {
    pub(crate) fn handle(&mut self, fid: FloorId, cmd: &EngineCommand) -> Option<Vec<EngineEvent>> {
        match cmd {
            EngineCommand::AiJobStart(req) => {
                if self.live.iter().any(|r| r.kind.slot() == req.kind.slot()) {
                    let mut e = event(req, AiJobPhase::Refused);
                    e.temp = None;
                    e.reason = Some(format!("A {} is already running", req.kind.label()));
                    return Some(vec![wrap(fid, e)]);
                }
                self.live.push((**req).clone());
                let t = self.tick;
                let mut run = event(req, AiJobPhase::Running);
                if req.kind == AiJobKind::PrdWrite {
                    run.step = Some("writing".into());
                }
                self.pending.push((t + START_AFTER, run));
                let end = if prompt_of(req).to_lowercase().contains("fail") {
                    let mut e = event(req, AiJobPhase::Failed);
                    e.reason = Some("The AI agent ended without a valid report".into());
                    e
                } else {
                    let mut e = event(req, AiJobPhase::Completed);
                    e.result = Some(self.result_for(req));
                    e
                };
                self.pending.push((t + START_AFTER + RUN_FOR, end));
                Some(vec![wrap(fid, event(req, AiJobPhase::Starting))])
            }
            EngineCommand::AiJobCancel { job } => {
                self.pending.retain(|(_, e)| &e.job != job);
                let req = self.live.iter().find(|r| &r.job == job).cloned();
                self.live.retain(|r| &r.job != job);
                req.map(|r| vec![wrap(fid, event(&r, AiJobPhase::Cancelled))])
                    .or(Some(Vec::new()))
            }
            EngineCommand::AiJobList => Some(vec![EngineEvent::AiJob {
                floor: fid,
                note: AiJobNote::List(Vec::new()),
            }]),
            EngineCommand::PrdReviewHistory { id } => Some(vec![prd_ai(
                fid,
                PrdAiEvent::ReviewHistory {
                    id: id.clone(),
                    items: self
                        .reviews
                        .iter()
                        .filter(|(p, ..)| p == id)
                        .map(|(_, i, _)| i.clone())
                        .collect(),
                },
            )]),
            EngineCommand::PrdReviewOpen { id, name } => Some(vec![prd_ai(
                fid,
                PrdAiEvent::ReviewText {
                    id: id.clone(),
                    name: name.clone(),
                    markdown: self
                        .reviews
                        .iter()
                        .find(|(p, i, _)| p == id && &i.name == name)
                        .map(|(_, _, m)| m.clone())
                        .unwrap_or_default(),
                },
            )]),
            EngineCommand::PrdDraftList => {
                Some(vec![prd_ai(fid, PrdAiEvent::Drafts(self.drafts.clone()))])
            }
            EngineCommand::PrdDraftAccept { draft, .. } => {
                self.drafts.retain(|d| &d.draft != draft);
                // The PRD itself is made by `DemoPrd::accept_draft` (which also says "accepted").
                Some(vec![prd_ai(fid, PrdAiEvent::Drafts(self.drafts.clone()))])
            }
            EngineCommand::PrdDraftDiscard { draft } => {
                self.drafts.retain(|d| &d.draft != draft);
                Some(vec![
                    prd_ai(
                        fid,
                        PrdAiEvent::DraftDiscarded {
                            draft: draft.clone(),
                        },
                    ),
                    prd_ai(fid, PrdAiEvent::Drafts(self.drafts.clone())),
                ])
            }
            _ => None,
        }
    }

    fn result_for(&mut self, req: &AiJobRequest) -> AiJobResult {
        match req.kind {
            AiJobKind::WorkflowReview => AiJobResult {
                markdown: "## Issues\n\nDemo review: consolidate overlapping rules.\n\n```workflow-rewrite\n# Workflow\n\n## Rules\n\n- Verify changes before saving.\n```\n".into(),
                rewrite: Some("# Workflow\n\n## Rules\n\n- Verify changes before saving.\n".into()),
                ..Default::default()
            },
            AiJobKind::PrdReview | AiJobKind::PrdGenerateReview => AiJobResult {
                markdown: "## Gaps\n\n- No rollback plan.\n\n## Unclear or untestable requirements\n\n- \"Fast\" has no number.\n\n## Missing acceptance criteria\n\n- None for the empty state.\n\n## Conflicts with board/plan\n\n- None found.\n\n## Risks\n\n- Scope creep.\n\n## Suggestions\n\n- Add a metric.\n\n```prd-rewrite\n## Goal\n\nDemo goal with a metric.\n\n## Requirements\n\n- One\n- Two\n- Three\n```\n".into(),
                rewrite: Some("## Goal\n\nDemo goal with a metric.\n\n## Requirements\n\n- One\n- Two\n- Three\n".into()),
                ..Default::default()
            },
            AiJobKind::PrdWrite => {
                self.seq += 1;
                let draft = format!("draft-{}", self.seq);
                AiJobResult {
                    markdown: "## Goal\n\nDemo goal.\n\n### Why\n\nDemo reason.\n\n## Requirements\n\n- One\n- Two\n".into(),
                    saved_as: Some(draft),
                    suggested_title: Some("Demo generated PRD".into()),
                    ..Default::default()
                }
            }
        }
    }

    /// Fires due events; a completed job leaves `live`.
    pub(crate) fn poll(&mut self, fid: FloorId) -> Vec<EngineEvent> {
        self.tick += 1;
        let now = self.tick;
        let mut due = Vec::new();
        self.pending.retain(|(t, e)| {
            if *t <= now {
                due.push(e.clone());
                false
            } else {
                true
            }
        });
        let mut out = Vec::new();
        for e in due {
            if e.phase.is_final() {
                let req = self.live.iter().find(|r| r.job == e.job).cloned();
                self.live.retain(|r| r.job != e.job);
                if e.phase == AiJobPhase::Completed {
                    if let (Some(req), Some(res)) = (req, e.result.as_ref()) {
                        out.extend(self.store(fid, &req, res));
                    }
                }
            }
            out.push(wrap(fid, e));
        }
        out
    }

    fn store(&mut self, fid: FloorId, req: &AiJobRequest, res: &AiJobResult) -> Vec<EngineEvent> {
        match &req.input {
            AiJobInput::Prd { id, .. } => {
                self.seq += 1;
                let name = format!("{id}-20261223-10{:02}00.md", self.seq);
                let item = PrdReviewItem {
                    name,
                    time: chrono::Utc::now().to_rfc3339(),
                    provider: req.provider.clone(),
                    model: req.model.clone(),
                    stale: false,
                    prd_hash: String::new(),
                };
                self.reviews.push((id.clone(), item, res.markdown.clone()));
                self.reviews.retain({
                    let mut n = 0;
                    move |(p, ..)| {
                        let keep = p != id || n < 10;
                        n += usize::from(p == id);
                        keep
                    }
                });
                Vec::new()
            }
            AiJobInput::Generate {
                prompt,
                reviewer,
                template,
                ..
            } if req.kind == AiJobKind::PrdWrite => {
                let draft = res.saved_as.clone().unwrap_or_default();
                self.drafts.push(PrdDraftView {
                    draft,
                    prompt: prompt.clone(),
                    suggested_title: res.suggested_title.clone(),
                    text: res.markdown.clone(),
                    review: reviewer
                        .as_ref()
                        .map(|_| "## Gaps\n\n- Demo note.\n".to_owned()),
                    rewrite: reviewer
                        .as_ref()
                        .map(|_| "## Goal\n\nDemo goal with a metric.\n\n### Why\n\nDemo reason.\n\n## Requirements\n\n- One\n- Two\n- Three\n".to_owned()),
                    writer: (req.provider.clone(), req.model.clone()),
                    reviewer: reviewer.clone(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                    template: template.clone(),
                });
                vec![prd_ai(fid, PrdAiEvent::Drafts(self.drafts.clone()))]
            }
            _ => Vec::new(),
        }
    }
}
