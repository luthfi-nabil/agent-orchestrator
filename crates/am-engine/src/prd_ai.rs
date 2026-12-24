//! PRD review and AI-assisted PRD generation (M27, plan-m27.md 1.7 and 1.8): the engine side.
//!
//! Inputs for the AI-job service (`ai_job.rs`), the saved review reports
//! (`prds/reviews/PRD-N-<time>.md`, newest 10 per PRD), the store of unaccepted drafts
//! (`prds/drafts/<draft>/`: `draft.md`, `review.md`, `rewrite.md`, `meta.json`; newest 10), and
//! accepting a draft as the next PRD. Results never touch a PRD file: only Accept creates one,
//! through `create_custom_document`.
use crate::ai_job::{Bundle, Finish, JobCtx, JobRun, Watch};
use crate::api::*;
use crate::floor::Floor;
use crate::workflow::sha256_hex;
use am_core::ai_job::MAX_DRAFT_BYTES;
use am_core::eventlog::EventKind;
use am_core::fsutil::{atomic_write, atomic_write_json, now_iso, read_json};
use am_core::prd::{normalize_prd_id, PrdIndex};
use serde_json::json;
use std::path::{Path, PathBuf};

/// Reports kept per PRD, and drafts kept per floor.
const KEEP_REVIEWS: usize = 10;
const KEEP_DRAFTS: usize = 10;
/// Largest request text of a generation.
const MAX_PROMPT_BYTES: usize = 64 * 1024;
const REVIEW_HEADER: &str = "<!-- am-review ";

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DraftMeta {
    prompt: String,
    suggested_title: Option<String>,
    writer: (String, String),
    reviewer: Option<(String, String)>,
    created_at: String,
    /// `built-in`, `blank` or `custom:<id>`; a draft saved before this field reads as built-in.
    template: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ReviewHeader {
    time: String,
    provider: String,
    model: String,
    stale: bool,
    /// Hash of the saved PRD file the review was started on; empty in old reports.
    prd_hash: String,
}

pub(crate) fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !s.starts_with('.')
        && !s.contains("..")
}

fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Splits a leading `# Title` line off a generated PRD body.
fn split_title(text: &str) -> (Option<String>, String) {
    let t = text.trim_start_matches('\u{feff}');
    let trimmed = t.trim_start_matches(['\r', '\n']);
    if let Some(first) = trimmed.lines().next() {
        if let Some(title) = first.strip_prefix("# ") {
            let rest = &trimmed[first.len()..];
            let rest = rest.trim_start_matches(['\r', '\n']);
            let title = title.trim();
            if !title.is_empty() {
                return (Some(title.to_owned()), rest.to_owned());
            }
        }
    }
    (None, t.to_owned())
}

fn builtin_template_text() -> String {
    use am_core::prd::{render, template_prd, PrdMeta, PrdStatus};
    let meta = PrdMeta {
        file: "PRD-0.md".into(),
        id: "PRD-0".into(),
        title: "Title".into(),
        status: PrdStatus::Draft,
        owner: String::new(),
        target_milestone: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    let mut doc = template_prd(&meta, am_core::workflow::LineEnding::Lf);
    doc.sections.retain(|s| s.level > 1);
    render(&doc)
}

impl Floor {
    fn prd_ai_refuse(&self, reason: impl Into<String>) {
        self.emit(EngineEvent::PrdAi(Box::new(PrdAiEvent::Refused {
            reason: reason.into(),
        })));
    }

    fn prd_review_files(&self, id: &str) -> Vec<(String, PathBuf)> {
        let prefix = format!("{id}-");
        let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(self.layout.prd_reviews())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                (n.starts_with(&prefix) && n.ends_with(".md")).then(|| (n, e.path()))
            })
            .collect();
        v.sort_by(|a, b| b.0.cmp(&a.0));
        v
    }

    pub(crate) fn prd_review_history(&mut self, id: String) {
        let Some(id) = normalize_prd_id(&id) else {
            return self.prd_ai_refuse(format!("invalid PRD id `{id}`"));
        };
        let items = self
            .prd_review_files(&id)
            .into_iter()
            .map(|(name, path)| {
                let h = read_review(&path).0;
                PrdReviewItem {
                    name,
                    time: h.time,
                    provider: h.provider,
                    model: h.model,
                    stale: h.stale,
                    prd_hash: h.prd_hash,
                }
            })
            .collect();
        self.emit(EngineEvent::PrdAi(Box::new(PrdAiEvent::ReviewHistory {
            id,
            items,
        })));
    }

    pub(crate) fn prd_review_open(&mut self, id: String, name: String) {
        let Some(id) = normalize_prd_id(&id) else {
            return self.prd_ai_refuse(format!("invalid PRD id `{id}`"));
        };
        if !safe_name(&name) || !name.starts_with(&format!("{id}-")) || !name.ends_with(".md") {
            return self.prd_ai_refuse("invalid review name");
        }
        let path = self.layout.prd_reviews().join(&name);
        if !path.is_file() {
            return self.prd_ai_refuse("The review report no longer exists.");
        }
        let (_, markdown) = read_review(&path);
        self.emit(EngineEvent::PrdAi(Box::new(PrdAiEvent::ReviewText {
            id,
            name,
            markdown,
        })));
    }

    fn drafts(&self) -> Vec<PrdDraftView> {
        let mut v: Vec<PrdDraftView> = std::fs::read_dir(self.layout.prd_drafts())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let draft = e.file_name().to_string_lossy().into_owned();
                let dir = e.path();
                let text = read_text(&dir.join("draft.md"))?;
                let meta: DraftMeta = read_json(&dir.join("meta.json")).unwrap_or_default();
                Some(PrdDraftView {
                    draft,
                    prompt: meta.prompt,
                    suggested_title: meta.suggested_title,
                    text,
                    review: read_text(&dir.join("review.md")),
                    rewrite: read_text(&dir.join("rewrite.md")),
                    writer: meta.writer,
                    reviewer: meta.reviewer,
                    created_at: meta.created_at,
                    template: TemplateRef::from_code(&meta.template),
                })
            })
            .collect();
        v.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.draft.cmp(&a.draft)));
        v
    }

    pub(crate) fn prd_draft_list(&mut self) {
        let list = self.drafts();
        self.emit(EngineEvent::PrdAi(Box::new(PrdAiEvent::Drafts(list))));
    }

    pub(crate) fn prd_draft_accept(
        &mut self,
        draft: String,
        title: String,
        owner: String,
        milestone: String,
        text: String,
    ) {
        if !safe_name(&draft) || !self.layout.prd_draft(&draft).is_dir() {
            return self.prd_ai_refuse("The AI draft no longer exists.");
        }
        match self.create_custom_document(title, owner, milestone, text) {
            Ok(loaded) => {
                let prd_id = loaded.meta.id.clone();
                let _ = std::fs::remove_dir_all(self.layout.prd_draft(&draft));
                self.log(
                    EventKind::Prd,
                    None,
                    json!({ "action": "create", "id": prd_id, "mode": "ai-draft", "draft": draft }),
                );
                self.scan_prds(true);
                self.emit(EngineEvent::PrdAi(Box::new(PrdAiEvent::DraftAccepted {
                    draft,
                    prd_id,
                })));
                self.prd_draft_list();
            }
            Err(e) => self.prd_ai_refuse(e),
        }
    }

    pub(crate) fn prd_draft_discard(&mut self, draft: String) {
        if !safe_name(&draft) {
            return self.prd_ai_refuse("invalid draft id");
        }
        let _ = std::fs::remove_dir_all(self.layout.prd_draft(&draft));
        self.emit(EngineEvent::PrdAi(Box::new(PrdAiEvent::DraftDiscarded {
            draft,
        })));
        self.prd_draft_list();
    }

    fn prd_trim_drafts(&self) {
        let all = self.drafts();
        for old in all.into_iter().skip(KEEP_DRAFTS) {
            let _ = std::fs::remove_dir_all(self.layout.prd_draft(&old.draft));
        }
    }

    fn prd_trim_reviews(&self, id: &str) {
        for (_, path) in self.prd_review_files(id).into_iter().skip(KEEP_REVIEWS) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Cards of `tasks.json` with `prd: id`, and the board milestones that name the PRD.
    fn prd_context(&self, id: &str, b: &mut Bundle) {
        if let Some(v) = read_text(&self.layout.tasks())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        {
            let cards: Vec<&serde_json::Value> = v
                .get("tasks")
                .and_then(|t| t.as_array())
                .map(|a| {
                    a.iter()
                        .filter(|c| c.get("prd").and_then(|p| p.as_str()) == Some(id))
                        .collect()
                })
                .unwrap_or_default();
            if let Ok(text) = serde_json::to_string_pretty(&cards) {
                b.context.push(("cards.json".into(), text.into_bytes()));
            }
        }
        if let Some(plan) = read_text(&self.layout.board_md()) {
            let heads = am_core::prd::find_plan_milestones(&plan, id);
            if !heads.is_empty() {
                let text: String = heads.iter().map(|h| format!("## {h}\n")).collect();
                b.context.push(("milestones.md".into(), text.into_bytes()));
            }
        }
    }
}

fn read_review(path: &Path) -> (ReviewHeader, String) {
    let text = read_text(path).unwrap_or_default();
    if let Some(rest) = text.strip_prefix(REVIEW_HEADER) {
        if let Some((json, body)) = rest.split_once("-->\n") {
            let h = serde_json::from_str(json.trim()).unwrap_or_default();
            return (h, body.to_owned());
        }
    }
    (ReviewHeader::default(), text)
}

/// The bundle of a PRD review or a PRD generation (checks of plan 1.4).
pub(crate) fn job_bundle(floor: &Floor, req: &AiJobRequest) -> Result<Bundle, String> {
    match (&req.kind, &req.input) {
        (
            AiJobKind::PrdReview,
            AiJobInput::Prd {
                id,
                expect_hash,
                draft,
            },
        ) => {
            let id = normalize_prd_id(id).ok_or_else(|| format!("invalid PRD id `{id}`"))?;
            let index = PrdIndex::load(&floor.layout).map_err(|e| e.to_string())?;
            let meta = index
                .find(&id)
                .ok_or_else(|| format!("PRD `{id}` was not found"))?;
            let path = floor.layout.prd_file(&meta.id);
            let bytes =
                std::fs::read(&path).map_err(|_| format!("PRD `{id}` is missing on disk"))?;
            if &sha256_hex(&bytes) != expect_hash {
                return Err("The PRD changed on disk since it was opened. Reload it first.".into());
            }
            let saved = String::from_utf8(bytes).map_err(|_| "The PRD is not valid UTF-8")?;
            let input_md = match draft {
                Some(d) if d.len() > MAX_DRAFT_BYTES => {
                    return Err("The draft is over 1 MiB.".into())
                }
                Some(d) => d.clone(),
                None => saved,
            };
            let mut b = Bundle {
                input_md,
                watch: vec![
                    Watch {
                        label: format!("{}.md", meta.id),
                        path,
                        reviewed: true,
                    },
                    Watch {
                        label: "prds/index.json".into(),
                        path: floor.layout.prd_index(),
                        reviewed: false,
                    },
                ],
                ctx: JobCtx::Prd {
                    id: meta.id.clone(),
                    hash: expect_hash.clone(),
                },
                ..Default::default()
            };
            floor.prd_context(&meta.id, &mut b);
            Ok(b)
        }
        (
            AiJobKind::PrdWrite,
            AiJobInput::Generate {
                prompt,
                template,
                reviewer,
                regenerate_of,
            },
        ) => {
            if prompt.trim().is_empty() {
                return Err("Write what you want the PRD to cover.".into());
            }
            if prompt.len() > MAX_PROMPT_BYTES {
                return Err("The request is over 64 KiB.".into());
            }
            if let Some((p, m)) = reviewer {
                if p.trim().is_empty() || m.trim().is_empty() {
                    return Err("Choose the reviewer's provider and model, or No review.".into());
                }
            }
            if let Some(d) = regenerate_of {
                if !safe_name(d) || !floor.layout.prd_draft(d).is_dir() {
                    return Err("The draft to regenerate no longer exists.".into());
                }
            }
            let (label, template_text) = match template {
                TemplateRef::BuiltIn => ("built-in".to_owned(), builtin_template_text()),
                TemplateRef::Blank => ("blank".to_owned(), String::new()),
                TemplateRef::Custom(id) => {
                    let store = am_core::prd_template::TemplateStore::global()
                        .map_err(|e| e.to_string())?;
                    let t = store.load(id).map_err(|e| match e {
                        am_core::Error::NotFound(_) => {
                            "The template this PRD was written from was deleted. Choose another \
                             template on the generation page."
                                .to_owned()
                        }
                        e => e.to_string(),
                    })?;
                    (format!("custom {id}"), t.text)
                }
            };
            let mut b = Bundle {
                input_md: prompt.clone(),
                watch: vec![Watch {
                    label: "prds/index.json".into(),
                    path: floor.layout.prd_index(),
                    reviewed: false,
                }],
                ctx: JobCtx::Generate {
                    prompt: prompt.clone(),
                    template: label,
                    reviewer: reviewer.clone(),
                    regenerate_of: regenerate_of.clone(),
                    written: None,
                    title: None,
                },
                ..Default::default()
            };
            if !template_text.trim().is_empty() {
                b.context
                    .push(("template.md".into(), template_text.into_bytes()));
            }
            Ok(b)
        }
        _ => Err("This job needs a PRD input.".into()),
    }
}

/// What a finished PRD job does: save the report, save the draft, or start the reviewer.
pub(crate) fn job_finish(
    floor: &mut Floor,
    job: &mut JobRun,
    mut result: AiJobResult,
) -> Result<Finish, String> {
    match job.kind {
        AiJobKind::PrdReview => {
            let JobCtx::Prd { id, hash } = job.ctx.clone() else {
                return Err("The job lost its PRD.".into());
            };
            if result.stale {
                result.rewrite = None;
            }
            let dir = floor.layout.prd_reviews();
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
            let mut name = format!("{id}-{stamp}.md");
            let mut n = 2;
            while dir.join(&name).exists() {
                name = format!("{id}-{stamp}-{n}.md");
                n += 1;
            }
            let header = ReviewHeader {
                time: now_iso(),
                provider: job.provider.clone(),
                model: job.model.clone(),
                stale: result.stale,
                prd_hash: hash,
            };
            let text = format!(
                "{REVIEW_HEADER}{}-->\n{}",
                serde_json::to_string(&header).map_err(|e| e.to_string())?,
                result.markdown
            );
            atomic_write(&dir.join(&name), text.as_bytes()).map_err(|e| e.to_string())?;
            floor.prd_trim_reviews(&id);
            result.saved_as = Some(name);
            Ok(Finish::Done(result))
        }
        AiJobKind::PrdWrite => {
            let JobCtx::Generate {
                prompt,
                template,
                reviewer,
                regenerate_of,
                ..
            } = job.ctx.clone()
            else {
                return Err("The job lost its request.".into());
            };
            let (title, body) = split_title(&result.markdown);
            if body.trim().is_empty() {
                return Err("The AI agent ended without a valid report".into());
            }
            let dir = floor.layout.prd_draft(&job.id);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            atomic_write(&dir.join("draft.md"), body.as_bytes()).map_err(|e| e.to_string())?;
            let meta = DraftMeta {
                prompt: prompt.clone(),
                suggested_title: title.clone(),
                writer: (job.provider.clone(), job.model.clone()),
                reviewer: reviewer.clone(),
                created_at: now_iso(),
                template: job
                    .generate
                    .as_ref()
                    .map(|g| g.template.clone())
                    .unwrap_or_default(),
            };
            atomic_write_json(&dir.join("meta.json"), &meta).map_err(|e| e.to_string())?;
            floor.prd_trim_drafts();
            let _ = (template, regenerate_of);
            match reviewer {
                None => {
                    result.markdown = body;
                    result.rewrite = None;
                    result.saved_as = Some(job.id.clone());
                    result.suggested_title = title;
                    Ok(Finish::Done(result))
                }
                Some((provider, model)) => {
                    let mut bundle = Bundle {
                        input_md: body.clone(),
                        context: vec![("request.md".into(), prompt.clone().into_bytes())],
                        watch: vec![Watch {
                            label: "prds/index.json".into(),
                            path: floor.layout.prd_index(),
                            reviewed: false,
                        }],
                        ..Default::default()
                    };
                    let ctx = JobCtx::Generate {
                        prompt,
                        template: String::new(),
                        reviewer: Some((provider.clone(), model.clone())),
                        regenerate_of: None,
                        written: Some(body),
                        title,
                    };
                    bundle.ctx = ctx.clone();
                    Ok(Finish::Chain {
                        kind: AiJobKind::PrdGenerateReview,
                        provider,
                        model,
                        bundle: Box::new(bundle),
                        step: "reviewing".into(),
                        ctx,
                    })
                }
            }
        }
        AiJobKind::PrdGenerateReview => {
            let JobCtx::Generate { written, title, .. } = job.ctx.clone() else {
                return Err("The job lost its request.".into());
            };
            let dir = floor.layout.prd_draft(&job.id);
            if !dir.join("draft.md").is_file() {
                return Err("The draft was discarded while the reviewer ran.".into());
            }
            atomic_write(&dir.join("review.md"), result.markdown.as_bytes())
                .map_err(|e| e.to_string())?;
            match &result.rewrite {
                Some(r) => atomic_write(&dir.join("rewrite.md"), r.as_bytes())
                    .map_err(|e| e.to_string())?,
                None => {
                    let _ = std::fs::remove_file(dir.join("rewrite.md"));
                }
            }
            let _ = written;
            result.saved_as = Some(job.id.clone());
            result.suggested_title = title;
            Ok(Finish::Done(result))
        }
        AiJobKind::WorkflowReview => Ok(Finish::Done(result)),
    }
}
