//! `Message::PrdAi`: PRD review with AI and AI Assisted PRD Generation (M27 F3, plan 1.7, 1.8).
use iced::widget::text_editor;
use iced::Task;

use crate::ai_job::{
    AiJobEvent, AiJobInput, AiJobKind, AiJobNote, AiJobRequest, AiUse, PrdAiEvent,
};
use crate::app::*;
use crate::bridge::EngineCommand;
use crate::model::FloorId;
use crate::prd::{PrdMsg, PrdStage};
use crate::prd_ai::{
    AcceptForm, DraftPreview, GenForm, GenTemplate, PrdAiMsg, RegenForm, ReviewPanel,
};

fn new_job(prefix: &str) -> String {
    format!(
        "{prefix}-{}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    )
}

impl App {
    pub(crate) fn update_prd_ai(&mut self, msg: PrdAiMsg) -> Task<Message> {
        let Some(fid) = self.active_floor_id() else {
            return Task::none();
        };
        match msg {
            // ---- review ----
            PrdAiMsg::ReviewRow(id) => {
                let ai = self.prd_ai.entry(fid).or_default();
                ai.pending_review = Some(id.clone());
                // Opening the PRD loads it; `prd_ai_after_loaded` then opens the panel.
                return self.update_prd(PrdMsg::Open(id));
            }
            PrdAiMsg::ReviewAsk => {
                let Some(ui) = self.prd_ui.get(&fid) else {
                    return Task::none();
                };
                let Some(id) = ui.open_id.clone() else {
                    return Task::none();
                };
                if ui.is_dirty() {
                    let ai = self.prd_ai.entry(fid).or_default();
                    ai.close_dialogs();
                    ai.ask = Some(id);
                    self.modal = Some(Modal::PrdAi);
                } else {
                    self.open_review_panel(fid, false);
                }
            }
            PrdAiMsg::ReviewSource(use_draft) => {
                self.close_prd_ai_dialog(fid);
                self.open_review_panel(fid, use_draft);
            }
            PrdAiMsg::DialogCancel => self.close_prd_ai_dialog(fid),
            PrdAiMsg::ReviewStart => self.start_prd_review(fid),
            PrdAiMsg::ReviewShow => {
                // Looking at a running job asks nothing about unsaved edits.
                let dirty = self.prd_ui.get(&fid).is_some_and(|u| u.is_dirty());
                self.open_review_panel(fid, dirty);
            }
            PrdAiMsg::ReviewClose => {
                if let Some(ai) = self.prd_ai.get_mut(&fid) {
                    ai.review = None;
                }
            }
            PrdAiMsg::ReviewOpenHistory(name) => {
                if let Some(panel) = self.prd_ai.get_mut(&fid).and_then(|a| a.review.as_mut()) {
                    panel.diff_open = false;
                    let id = panel.id.clone();
                    self.backend
                        .send(fid, EngineCommand::PrdReviewOpen { id, name });
                }
            }
            PrdAiMsg::ReviewDiff(open) => {
                if let Some(panel) = self.prd_ai.get_mut(&fid).and_then(|a| a.review.as_mut()) {
                    panel.diff_open = open;
                }
            }
            PrdAiMsg::ReviewLoadRewrite => {
                let Some(text) = self.review_rewrite_text(fid) else {
                    return Task::none();
                };
                if self.review_is_stale(fid) {
                    return Task::none();
                }
                let loaded = self
                    .prd_ui
                    .get_mut(&fid)
                    .is_some_and(|ui| ui.load_rewrite(&text));
                if loaded {
                    if let Some(ai) = self.prd_ai.get_mut(&fid) {
                        ai.review = None;
                        ai.notice = Some(
                            "The rewrite is loaded as an unsaved draft. Save to keep it.".into(),
                        );
                    }
                    if let Some(ui) = self.prd_ui.get_mut(&fid) {
                        ui.toast = Some("Rewrite loaded as a draft. Not saved yet.".into());
                    }
                }
            }
            // ---- generation ----
            PrdAiMsg::GenOpen => {
                let ai = self.prd_ai.entry(fid).or_default();
                ai.preview = None;
                ai.close_dialogs();
                if ai.gen.is_none() {
                    ai.gen = Some(GenForm::default());
                }
                self.backend.send(fid, EngineCommand::PrdDraftList);
                self.backend.send(fid, EngineCommand::AiJobList);
                // The custom templates the choice offers.
                let ui = self.prd_ui.entry(fid).or_default();
                let request_id = ui.extended.next_request();
                ui.extended.catalog_request = request_id;
                self.backend
                    .send(fid, EngineCommand::PrdTemplateList { request_id });
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.stage = PrdStage::List;
                    ui.extended.manage_templates = false;
                }
            }
            PrdAiMsg::GenClose => {
                if let Some(ai) = self.prd_ai.get_mut(&fid) {
                    ai.gen = None;
                }
            }
            PrdAiMsg::GenPrompt(action) => {
                if let Some(g) = self.prd_ai.get_mut(&fid).and_then(|a| a.gen.as_mut()) {
                    g.prompt.perform(action);
                }
            }
            PrdAiMsg::GenTemplate(t) => {
                if let Some(g) = self.prd_ai.get_mut(&fid).and_then(|a| a.gen.as_mut()) {
                    g.template = t;
                }
            }
            PrdAiMsg::GenNoReview(v) => {
                if let Some(g) = self.prd_ai.get_mut(&fid).and_then(|a| a.gen.as_mut()) {
                    g.no_review = v;
                }
            }
            PrdAiMsg::GenStart | PrdAiMsg::GenAgain => self.start_prd_generation(fid, None),
            // ---- drafts ----
            PrdAiMsg::DraftOpen(draft) => {
                let ai = self.prd_ai.entry(fid).or_default();
                ai.gen = None;
                ai.close_dialogs();
                ai.preview = Some(DraftPreview {
                    draft,
                    applied: false,
                    edit: None,
                });
            }
            PrdAiMsg::DraftClose => {
                if let Some(ai) = self.prd_ai.get_mut(&fid) {
                    ai.preview = None;
                    ai.close_dialogs();
                }
                if matches!(self.modal, Some(Modal::PrdAi)) {
                    self.modal = None;
                }
            }
            PrdAiMsg::DraftApplyRevision(on) => {
                if let Some(p) = self.prd_ai.get_mut(&fid).and_then(|a| a.preview.as_mut()) {
                    p.applied = on;
                    p.edit = None;
                }
            }
            PrdAiMsg::DraftEdit => {
                let text = self.draft_text(fid);
                if let Some(p) = self.prd_ai.get_mut(&fid).and_then(|a| a.preview.as_mut()) {
                    p.edit = Some(text_editor::Content::with_text(&text));
                }
            }
            PrdAiMsg::DraftEditAction(action) => {
                if let Some(c) = self
                    .prd_ai
                    .get_mut(&fid)
                    .and_then(|a| a.preview.as_mut())
                    .and_then(|p| p.edit.as_mut())
                {
                    c.perform(action);
                }
            }
            PrdAiMsg::DraftEditReset => {
                if let Some(p) = self.prd_ai.get_mut(&fid).and_then(|a| a.preview.as_mut()) {
                    p.edit = None;
                }
            }
            PrdAiMsg::AcceptOpen => {
                let Some(draft) = self.draft_view(fid) else {
                    return Task::none();
                };
                let title = draft
                    .suggested_title
                    .clone()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| first_words(&draft.prompt, 8));
                let ai = self.prd_ai.entry(fid).or_default();
                ai.close_dialogs();
                ai.accept = Some(AcceptForm {
                    draft: draft.draft,
                    title,
                    owner: String::new(),
                    milestone: String::new(),
                });
                self.modal = Some(Modal::PrdAi);
            }
            PrdAiMsg::AcceptTitle(v) => {
                if let Some(a) = self.prd_ai.get_mut(&fid).and_then(|a| a.accept.as_mut()) {
                    a.title = v;
                }
            }
            PrdAiMsg::AcceptOwner(v) => {
                if let Some(a) = self.prd_ai.get_mut(&fid).and_then(|a| a.accept.as_mut()) {
                    a.owner = v;
                }
            }
            PrdAiMsg::AcceptMilestone(v) => {
                if let Some(a) = self.prd_ai.get_mut(&fid).and_then(|a| a.accept.as_mut()) {
                    a.milestone = v;
                }
            }
            PrdAiMsg::AcceptConfirm => {
                let text = self.draft_text(fid);
                let Some(form) = self.prd_ai.get(&fid).and_then(|a| a.accept.clone()) else {
                    return Task::none();
                };
                if form.title.trim().is_empty() {
                    return Task::none();
                }
                self.backend.send(
                    fid,
                    EngineCommand::PrdDraftAccept {
                        draft: form.draft,
                        title: form.title.trim().to_owned(),
                        owner: form.owner.trim().to_owned(),
                        milestone: form.milestone.trim().to_owned(),
                        text,
                    },
                );
                // The dialog stays until the engine answers (accepted or refused).
            }
            PrdAiMsg::RegenOpen => {
                let Some(draft) = self.draft_view(fid) else {
                    return Task::none();
                };
                let ai = self.prd_ai.entry(fid).or_default();
                ai.close_dialogs();
                ai.regen = Some(RegenForm {
                    draft: draft.draft,
                    extra: text_editor::Content::new(),
                });
                self.modal = Some(Modal::PrdAi);
            }
            PrdAiMsg::RegenAction(action) => {
                if let Some(r) = self.prd_ai.get_mut(&fid).and_then(|a| a.regen.as_mut()) {
                    r.extra.perform(action);
                }
            }
            PrdAiMsg::RegenConfirm => {
                let Some(r) = self.prd_ai.get_mut(&fid).and_then(|a| a.regen.take()) else {
                    return Task::none();
                };
                if matches!(self.modal, Some(Modal::PrdAi)) {
                    self.modal = None;
                }
                self.start_prd_generation(fid, Some((r.draft, r.extra.text())));
            }
            PrdAiMsg::DiscardAsk => {
                let Some(p) = self.prd_ai.get(&fid).and_then(|a| a.preview.as_ref()) else {
                    return Task::none();
                };
                let draft = p.draft.clone();
                let ai = self.prd_ai.entry(fid).or_default();
                ai.close_dialogs();
                ai.discard = Some(draft);
                self.modal = Some(Modal::PrdAi);
            }
            PrdAiMsg::DiscardConfirm => {
                if let Some(draft) = self.prd_ai.get_mut(&fid).and_then(|a| a.discard.take()) {
                    self.backend
                        .send(fid, EngineCommand::PrdDraftDiscard { draft });
                }
                if matches!(self.modal, Some(Modal::PrdAi)) {
                    self.modal = None;
                }
            }
        }
        Task::none()
    }

    fn close_prd_ai_dialog(&mut self, fid: FloorId) {
        if let Some(ai) = self.prd_ai.get_mut(&fid) {
            ai.close_dialogs();
        }
        if matches!(self.modal, Some(Modal::PrdAi)) {
            self.modal = None;
        }
    }

    /// The newest review job of the PRD `id`, running or not.
    pub(crate) fn prd_review_job(&self, fid: FloorId, id: &str) -> Option<&AiJobEvent> {
        self.ai_ui
            .get(&fid)?
            .jobs
            .values()
            .filter(|j| {
                j.kind == AiJobKind::PrdReview
                    && (j.prd.as_deref() == Some(id)
                        || self
                            .prd_review_jobs
                            .get(&(fid, j.job.clone()))
                            .is_some_and(|p| p == id))
            })
            .max_by(|a, b| a.started_at.cmp(&b.started_at))
    }

    /// Open the review panel for the open PRD: `use_draft` reviews the unsaved editor text.
    fn open_review_panel(&mut self, fid: FloorId, use_draft: bool) {
        let Some(ui) = self.prd_ui.get(&fid) else {
            return;
        };
        let (Some(id), Some(hash)) = (ui.open_id.clone(), ui.hash.clone()) else {
            return;
        };
        let draft_text = ui.rendered_preview();
        let panel = ReviewPanel {
            id: id.clone(),
            use_draft,
            draft_text,
            hash,
            ..ReviewPanel::default()
        };
        // An earlier job of this PRD that is still running (or its report) stays on screen.
        let job = self.prd_review_job(fid, &id).map(|j| j.job.clone());
        let ai = self.prd_ai.entry(fid).or_default();
        ai.review = Some(ReviewPanel { job, ..panel });
        self.backend
            .send(fid, EngineCommand::PrdReviewHistory { id });
        // A review a restart cut short is found in the job list.
        self.backend.send(fid, EngineCommand::AiJobList);
    }

    fn start_prd_review(&mut self, fid: FloorId) {
        let (provider, model) = self.ai_choice(AiUse::PrdReview);
        if crate::ai_job::run_blocker(provider, &model, &self.providers).is_some() {
            return;
        }
        let running = self
            .ai_ui
            .get(&fid)
            .is_some_and(|a| a.active(AiJobKind::PrdReview).is_some());
        if running {
            return;
        }
        let Some(panel) = self.prd_ai.get_mut(&fid).and_then(|a| a.review.as_mut()) else {
            return;
        };
        let job = new_job("prr");
        panel.job = Some(job.clone());
        panel.shown = None;
        panel.diff_open = false;
        let id = panel.id.clone();
        let input = AiJobInput::Prd {
            id: id.clone(),
            expect_hash: panel.hash.clone(),
            draft: panel.use_draft.then(|| panel.draft_text.clone()),
        };
        self.prd_review_jobs.insert((fid, job.clone()), id);
        self.backend.send(
            fid,
            EngineCommand::AiJobStart(Box::new(AiJobRequest {
                job,
                kind: AiJobKind::PrdReview,
                provider: provider.id().to_owned(),
                model,
                input,
            })),
        );
    }

    /// `regen` is (draft to replace, extra instruction).
    fn start_prd_generation(&mut self, fid: FloorId, regen: Option<(String, String)>) {
        let (provider, model) = self.ai_choice(AiUse::PrdWriter);
        if crate::ai_job::run_blocker(provider, &model, &self.providers).is_some() {
            return;
        }
        // Regenerate starts from an open preview, which has no generation form (opening a draft
        // closes it): the draft's own request, its own template and its own review choice are used.
        let (base_prompt, template, no_review) =
            match self.prd_ai.get(&fid).and_then(|a| a.gen.as_ref()) {
                Some(g) => (g.prompt.text(), g.template.to_ref(), g.no_review),
                None => {
                    let Some((draft, _)) = &regen else {
                        return;
                    };
                    let Some(d) = self
                        .ai_ui
                        .get(&fid)
                        .and_then(|u| u.drafts.iter().find(|d| &d.draft == draft))
                    else {
                        return;
                    };
                    (d.prompt.clone(), d.template.clone(), d.reviewer.is_none())
                }
            };
        let reviewer = if no_review {
            None
        } else {
            let (rp, rm) = self.ai_choice(AiUse::PrdReviewer);
            if crate::ai_job::run_blocker(rp, &rm, &self.providers).is_some() {
                return;
            }
            Some((rp.id().to_owned(), rm))
        };
        let mut prompt = base_prompt.trim().to_owned();
        if let Some((_, extra)) = &regen {
            if !extra.trim().is_empty() {
                prompt = format!("{prompt}\n\nExtra instruction: {}", extra.trim());
            }
        }
        if prompt.is_empty() {
            return;
        }
        let running = self
            .ai_ui
            .get(&fid)
            .is_some_and(|a| a.active(AiJobKind::PrdWrite).is_some());
        if running {
            return;
        }
        let job = new_job("prw");
        let form = self
            .prd_ai
            .entry(fid)
            .or_default()
            .gen
            .get_or_insert_with(|| GenForm {
                prompt: text_editor::Content::with_text(&base_prompt),
                template: GenTemplate::from_ref(&template),
                no_review,
                ..GenForm::default()
            });
        form.job = Some(job.clone());
        form.regenerate_of = regen.as_ref().map(|(d, _)| d.clone());
        self.backend.send(
            fid,
            EngineCommand::AiJobStart(Box::new(AiJobRequest {
                job,
                kind: AiJobKind::PrdWrite,
                provider: provider.id().to_owned(),
                model,
                input: AiJobInput::Generate {
                    prompt,
                    template,
                    reviewer,
                    regenerate_of: regen.map(|(d, _)| d),
                },
            })),
        );
    }

    /// The draft of the generation page's finished job, while it still exists. A reviewer that
    /// failed or was cancelled leaves the writer's draft, so any final phase counts.
    pub(crate) fn finished_draft(&self, fid: FloorId) -> Option<&crate::ai_job::PrdDraftView> {
        let ui = self.ai_ui.get(&fid)?;
        let job = self.prd_ai.get(&fid)?.gen.as_ref()?.job.as_ref()?;
        let e = ui.jobs.get(job).filter(|e| e.phase.is_final())?;
        // The engine names a draft after its job; the result repeats the name when there is one.
        let draft = e
            .result
            .as_ref()
            .and_then(|r| r.saved_as.as_ref())
            .unwrap_or(job);
        ui.drafts.iter().find(|d| &d.draft == draft)
    }

    /// The draft the preview shows.
    pub(crate) fn draft_view(&self, fid: FloorId) -> Option<crate::ai_job::PrdDraftView> {
        let id = &self.prd_ai.get(&fid)?.preview.as_ref()?.draft;
        self.ai_ui
            .get(&fid)?
            .drafts
            .iter()
            .find(|d| &d.draft == id)
            .cloned()
    }

    /// The text of the preview: hand edits, else the reviewer's revision when applied, else the
    /// writer's version.
    pub(crate) fn draft_text(&self, fid: FloorId) -> String {
        let Some(p) = self.prd_ai.get(&fid).and_then(|a| a.preview.as_ref()) else {
            return String::new();
        };
        if let Some(c) = &p.edit {
            return c.text();
        }
        let Some(d) = self.draft_view(fid) else {
            return String::new();
        };
        if p.applied {
            if let Some(r) = d.rewrite {
                return r;
            }
        }
        d.text
    }

    /// The `prd-rewrite` block of the report on screen.
    pub(crate) fn review_rewrite_text(&self, fid: FloorId) -> Option<String> {
        let panel = self.prd_ai.get(&fid)?.review.as_ref()?;
        if let Some((_, md)) = &panel.shown {
            return am_core::ai_job::extract_rewrite(md, am_core::ai_job::TAG_PRD_REWRITE)
                .ok()
                .flatten();
        }
        let job = self.ai_ui.get(&fid)?.jobs.get(panel.job.as_ref()?)?;
        job.result.as_ref()?.rewrite.clone()
    }

    /// A saved report is stale when it was flagged so at the time, or the PRD's text has changed
    /// since. Reports from before the hash was kept only have the flag.
    pub(crate) fn review_item_stale(&self, fid: FloorId, item: &am_engine::PrdReviewItem) -> bool {
        let current = self.prd_ui.get(&fid).and_then(|u| u.hash.as_deref());
        item.stale
            || (!item.prd_hash.is_empty()
                && current.is_some_and(|c| !c.eq_ignore_ascii_case(&item.prd_hash)))
    }

    /// The report on screen was made for an older file (or draft): Apply stays off.
    pub(crate) fn review_is_stale(&self, fid: FloorId) -> bool {
        let Some(panel) = self.prd_ai.get(&fid).and_then(|a| a.review.as_ref()) else {
            return false;
        };
        if let Some((name, _)) = &panel.shown {
            return panel
                .history
                .iter()
                .find(|h| &h.name == name)
                .is_some_and(|h| self.review_item_stale(fid, h));
        }
        let current = self.prd_ui.get(&fid).and_then(|u| u.hash.as_deref());
        let job_stale = panel
            .job
            .as_ref()
            .and_then(|j| self.ai_ui.get(&fid)?.jobs.get(j))
            .and_then(|j| j.result.as_ref())
            .is_some_and(|r| r.stale);
        job_stale || current != Some(panel.hash.as_str())
    }

    /// A PRD opened for a list row's review: open the panel on the saved version.
    pub(crate) fn prd_ai_after_loaded(&mut self, fid: FloorId) {
        let pending = self
            .prd_ai
            .get_mut(&fid)
            .and_then(|a| a.pending_review.take());
        let Some(id) = pending else {
            return;
        };
        if self.prd_ui.get(&fid).and_then(|u| u.open_id.as_deref()) == Some(id.as_str()) {
            self.open_review_panel(fid, false);
        }
    }

    /// News from the engine: AI job events of the PRD kinds and PRD AI store events.
    pub(crate) fn apply_prd_ai_note(&mut self, fid: FloorId, note: &AiJobNote) {
        match note {
            AiJobNote::Event(e) => self.prd_ai_job_event(fid, e),
            AiJobNote::List(list) => {
                for e in list {
                    self.prd_ai_job_event(fid, e);
                }
                self.workflow_restore_interrupted(fid, list);
                self.prd_restore_interrupted_review(fid, list);
                // A generation a restart cut short shows on the open generation page.
                let newest = list
                    .iter()
                    .filter(|e| {
                        e.kind.slot() == AiJobKind::PrdWrite
                            && e.phase == crate::ai_job::AiJobPhase::Interrupted
                    })
                    .max_by(|a, b| a.started_at.cmp(&b.started_at).then(a.job.cmp(&b.job)));
                if let Some(e) = newest {
                    self.prd_restore_interrupted_generation(fid, e);
                }
            }
            AiJobNote::Prd(p) => self.prd_ai_store_event(fid, p),
        }
    }

    /// A PRD review a restart cut short shows "Interrupted" with Run again in the panel of the
    /// PRD it was about, and in no other panel.
    fn prd_restore_interrupted_review(&mut self, fid: FloorId, list: &[AiJobEvent]) {
        use crate::ai_job::AiJobPhase;
        let Some(panel) = self.prd_ai.get_mut(&fid).and_then(|a| a.review.as_mut()) else {
            return;
        };
        if panel.job.is_some() {
            return;
        }
        let newest = list
            .iter()
            .filter(|e| {
                e.kind == AiJobKind::PrdReview
                    && e.phase == AiJobPhase::Interrupted
                    && e.prd.as_deref() == Some(panel.id.as_str())
            })
            .max_by(|a, b| a.started_at.cmp(&b.started_at).then(a.job.cmp(&b.job)));
        if let Some(e) = newest {
            panel.job = Some(e.job.clone());
        }
    }

    /// A generation a restart cut short shows on the open generation page with the prompt,
    /// template and models it was started with, so Run again repeats the same request.
    fn prd_restore_interrupted_generation(&mut self, fid: FloorId, e: &AiJobEvent) {
        let Some(g) = self.prd_ai.get_mut(&fid).and_then(|a| a.gen.as_mut()) else {
            return;
        };
        if g.job.is_some() {
            return;
        }
        g.job = Some(e.job.clone());
        let Some(req) = e.generate.clone() else {
            return;
        };
        if g.prompt.text().trim().is_empty() {
            g.prompt = text_editor::Content::with_text(&req.prompt);
            g.template =
                GenTemplate::from_ref(&crate::ai_job::TemplateRef::from_code(&req.template));
            g.no_review = req.reviewer.is_none();
            g.regenerate_of = req.regenerate_of.clone();
        }
        let writer = crate::model::Provider::from_id(&e.provider);
        self.ai_pick.set(AiUse::PrdWriter, writer, e.model.clone());
        if let Some((rp, rm)) = req.reviewer {
            self.ai_pick
                .set(AiUse::PrdReviewer, crate::model::Provider::from_id(&rp), rm);
        }
    }

    fn prd_ai_job_event(&mut self, fid: FloorId, e: &AiJobEvent) {
        use crate::ai_job::AiJobPhase;
        // The writer's draft is on disk before the reviewer starts, so a reviewer that fails or
        // is cancelled must show it too.
        if matches!(e.kind, AiJobKind::PrdWrite | AiJobKind::PrdGenerateReview) {
            if e.phase.is_final() {
                self.backend.send(fid, EngineCommand::PrdDraftList);
            }
            return;
        }
        if e.phase != AiJobPhase::Completed {
            return;
        }
        if e.kind == AiJobKind::PrdReview {
            let id = self
                .prd_ai
                .get(&fid)
                .and_then(|a| a.review.as_ref())
                .filter(|p| p.job.as_deref() == Some(e.job.as_str()))
                .map(|p| p.id.clone());
            if let Some(id) = id {
                self.backend
                    .send(fid, EngineCommand::PrdReviewHistory { id });
            }
        }
    }

    fn prd_ai_store_event(&mut self, fid: FloorId, p: &PrdAiEvent) {
        match p {
            PrdAiEvent::ReviewHistory { id, items } => {
                if let Some(panel) = self
                    .prd_ai
                    .get_mut(&fid)
                    .and_then(|a| a.review.as_mut())
                    .filter(|panel| &panel.id == id)
                {
                    panel.history = items.clone();
                }
            }
            PrdAiEvent::ReviewText { id, name, markdown } => {
                if let Some(panel) = self
                    .prd_ai
                    .get_mut(&fid)
                    .and_then(|a| a.review.as_mut())
                    .filter(|panel| &panel.id == id)
                {
                    panel.shown = Some((name.clone(), markdown.clone()));
                }
            }
            PrdAiEvent::Drafts(drafts) => {
                // A preview whose draft is gone closes.
                if let Some(ai) = self.prd_ai.get_mut(&fid) {
                    if ai
                        .preview
                        .as_ref()
                        .is_some_and(|p| !drafts.iter().any(|d| d.draft == p.draft))
                    {
                        ai.preview = None;
                    }
                }
            }
            PrdAiEvent::DraftAccepted { prd_id, .. } => {
                if let Some(ai) = self.prd_ai.get_mut(&fid) {
                    ai.preview = None;
                    ai.gen = None;
                    ai.close_dialogs();
                    ai.notice = Some(format!("Created {prd_id} from the AI draft."));
                }
                if matches!(self.modal, Some(Modal::PrdAi)) {
                    self.modal = None;
                }
                self.backend.send(fid, EngineCommand::PrdDraftList);
                let _ = self.update_prd(PrdMsg::Open(prd_id.clone()));
            }
            PrdAiEvent::DraftDiscarded { .. } => {
                if let Some(ai) = self.prd_ai.get_mut(&fid) {
                    ai.preview = None;
                    ai.notice = Some("Draft discarded.".into());
                }
                self.backend.send(fid, EngineCommand::PrdDraftList);
            }
            PrdAiEvent::Refused { reason } => {
                if let Some(ai) = self.prd_ai.get_mut(&fid) {
                    ai.notice = Some(reason.clone());
                }
            }
        }
    }
}

fn first_words(text: &str, n: usize) -> String {
    let mut out: Vec<&str> = text.split_whitespace().take(n).collect();
    if out.is_empty() {
        out.push("AI draft");
    }
    out.join(" ")
}
