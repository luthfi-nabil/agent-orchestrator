//! AI-assisted PRD screens (M27 F3; mockups `design/prd-review-m27.html` and
//! `design/prd-generate-m27.html`; plan-m27.md 1.7 and 1.8): the review panel, the AI Assisted PRD
//! Generation page, the AI drafts strip, the draft preview and the accept / regenerate / discard
//! dialogs. The shared picker, job strip and report parts come from `screens::ai_pick` and
//! `screens::ai_job`.
//!
//! Boundary: imports only `crate::app`, `crate::ai_job`, `crate::prd_ai`, `crate::theme`,
//! `crate::ui`, `crate::screens::{ai_pick, ai_job}`.

use iced::widget::{column, container, row, scrollable, text_editor};
use iced::{Alignment, Element, Length, Padding};

use crate::ai_job::{AiJobEvent, AiJobKind, AiUse, PrdDraftView};
use crate::app::{App, Message};
use crate::prd::PrdUi;
use crate::prd_ai::{GenTemplate, PrdAiMsg};
use crate::screens::ai_job as job_ui;
use crate::screens::ai_pick;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

fn msg(m: PrdAiMsg) -> Message {
    Message::PrdAi(m)
}

fn narrow(app: &App) -> bool {
    app.window_w < 1000.0
}

/// Two columns when wide, stacked when narrow.
fn split<'a>(
    app: &App,
    left: Element<'a, Message>,
    right: Element<'a, Message>,
) -> Element<'a, Message> {
    if narrow(app) {
        column![left, right].spacing(SP_4).into()
    } else {
        row![
            container(left).width(Length::FillPortion(3)),
            container(right).width(Length::FillPortion(2)),
        ]
        .spacing(SP_4)
        .into()
    }
}

fn panel_box<'a>(t: &Tokens, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let t = *t;
    container(body)
        .padding(SP_4)
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_surface, t.border, R_LG))
        .into()
}

fn short_time(iso: &str) -> String {
    iso.get(11..16).unwrap_or(iso).to_owned()
}

fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    ellipsize(line.trim(), max)
}

// ---- AI drafts strip (PRD list) ----------------------------------------------------------

/// "AI drafts" above the PRD list: not PRDs yet, newest 10 kept.
pub fn drafts_strip<'a>(app: &'a App) -> Option<Element<'a, Message>> {
    let t = app.t;
    let fid = app.active_floor_id()?;
    let drafts = &app.ai_ui.get(&fid)?.drafts;
    if drafts.is_empty() {
        return None;
    }
    let mut col = column![row![
        bold("AI drafts", TS_MD, t.text),
        tag(drafts.len().to_string(), t.accent),
        label(
            "Not PRDs yet. Agents do not see them. Newest 10 kept.",
            TS_SM,
            t.text_muted
        ),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .wrap()]
    .spacing(SP_2);
    for d in drafts {
        let title = d
            .suggested_title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| first_line(&d.prompt, 48));
        let reviewer = match &d.reviewer {
            Some((p, m)) => format!("{} → {p} · {m}", d.writer.1),
            None => format!("{} · no review", d.writer.1),
        };
        let state = if d.review.is_some() {
            ("reviewed", t.ok)
        } else {
            ("written", t.text_muted)
        };
        let meta = format!(
            "{} · {reviewer} · {}",
            d.writer.0,
            short_time(&d.created_at)
        );
        let open = btn_sm(
            &t,
            "Open preview",
            Btn::Primary,
            Some(msg(PrdAiMsg::DraftOpen(d.draft.clone()))),
        );
        let line: Element<'a, Message> = if narrow(app) {
            // Narrow: the title on its own line, the facts and the button below.
            column![
                row![tag("AI draft", t.accent), bold(title, TS_MD, t.text)]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                row![
                    label(meta, TS_XS, t.text_muted),
                    tag(state.0, state.1),
                    grow(),
                    open
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center)
                .wrap(),
            ]
            .spacing(SP_1)
            .into()
        } else {
            row![
                tag("AI draft", t.accent),
                bold(title, TS_MD, t.text),
                grow(),
                label(ellipsize(&meta, 70), TS_XS, t.text_muted),
                tag(state.0, state.1),
                open,
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center)
            .into()
        };
        col = col.push(line);
    }
    let accent = t.accent;
    Some(
        container(col)
            .padding(SP_3)
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_surface, accent, R_LG))
            .into(),
    )
}

// ---- generation page ---------------------------------------------------------------------

pub fn generate_page<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let fid = app.active_floor_id();
    let Some(gen) = fid
        .and_then(|f| app.prd_ai.get(&f))
        .and_then(|a| a.gen.as_ref())
    else {
        return column![].into();
    };
    let ai_ui = fid.and_then(|f| app.ai_ui.get(&f));
    let job: Option<&AiJobEvent> = gen
        .job
        .as_ref()
        .and_then(|j| ai_ui.and_then(|a| a.jobs.get(j)));
    let running = ai_ui.is_some_and(|a| a.active(AiJobKind::PrdWrite).is_some());

    let head = row![
        btn_sm(&t, "← PRDs", Btn::Ghost, Some(msg(PrdAiMsg::GenClose))),
        page_title(&t, "AI Assisted PRD Generation"),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);

    // Left: the request and the template choice.
    let prompt_empty = gen.prompt.text().trim().is_empty();
    let mut left = column![
        bold("What do you want?", TS_MD, t.text),
        label(
            "Plain words. The writer turns this into a full PRD.",
            TS_SM,
            t.text_muted
        ),
        undo_editor(
            UndoKey::new("prd.gen.prompt", app.undo_scope("")),
            &gen.prompt,
            |a| { msg(PrdAiMsg::GenPrompt(a)) }
        )
        .height(Length::Fixed(190.0)),
        label("TEMPLATE", TS_XS, t.text_muted),
    ]
    .spacing(SP_2);
    let customs: Vec<_> = fid
        .and_then(|f| app.prd_ui.get(&f))
        .map(|u| u.extended.templates.clone())
        .unwrap_or_default();
    let mut choices = row![
        template_card(
            &t,
            "Built-in",
            "12 standard sections".to_owned(),
            gen.template == GenTemplate::BuiltIn,
            GenTemplate::BuiltIn,
        ),
        template_card(
            &t,
            "Blank",
            "Headings chosen by the writer".to_owned(),
            gen.template == GenTemplate::Blank,
            GenTemplate::Blank,
        ),
    ]
    .spacing(SP_2);
    for c in &customs {
        choices = choices.push(template_card(
            &t,
            &c.name,
            crate::screens::prd_templates::counts_text(c.section_count, c.subsection_count),
            gen.template == GenTemplate::Custom(c.id.clone()),
            GenTemplate::Custom(c.id.clone()),
        ));
    }
    left = left.push(choices.wrap().vertical_spacing(SP_2));

    // Right: writer, reviewer, generate.
    let writer_block = ai_pick::picker(app, AiUse::PrdWriter, "Writer");
    let reviewer_block: Element<'a, Message> = if gen.no_review {
        column![
            row![
                bold("Reviewer", TS_MD, t.text),
                grow(),
                iced::widget::checkbox(gen.no_review)
                    .label("No review")
                    .on_toggle(|v| msg(PrdAiMsg::GenNoReview(v)))
                    .size(14)
                    .text_size(TS_SM),
            ]
            .align_y(Alignment::Center),
            label(
                "The draft is written and not reviewed.",
                TS_SM,
                t.text_muted
            ),
        ]
        .spacing(SP_2)
        .into()
    } else {
        column![
            row![
                grow(),
                iced::widget::checkbox(gen.no_review)
                    .label("No review")
                    .on_toggle(|v| msg(PrdAiMsg::GenNoReview(v)))
                    .size(14)
                    .text_size(TS_SM),
            ],
            ai_pick::picker(app, AiUse::PrdReviewer, "Reviewer"),
        ]
        .spacing(SP_1)
        .into()
    };
    let blocker = ai_pick::blocker(app, AiUse::PrdWriter).or_else(|| {
        (!gen.no_review)
            .then(|| ai_pick::blocker(app, AiUse::PrdReviewer))
            .flatten()
    });
    let hint = if running {
        Some("A draft is being written.".to_owned())
    } else if prompt_empty {
        Some("Write what you want first.".to_owned())
    } else {
        blocker
    };
    let can_run = hint.is_none();
    let mut right = column![
        writer_block,
        hline(&t),
        reviewer_block,
        row![
            btn(
                &t,
                "Generate",
                Btn::Primary,
                can_run.then_some(msg(PrdAiMsg::GenStart))
            ),
            label(hint.unwrap_or_default(), TS_SM, t.text_muted),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center)
        .wrap(),
    ]
    .spacing(SP_3);
    if let Some(j) = job {
        right = right.push(job_ui::strip(
            app,
            j,
            job_ui::StripActions {
                again: can_run.then_some(msg(PrdAiMsg::GenAgain)),
                steps: !gen.no_review,
                ..Default::default()
            },
        ));
        if !j.warnings.is_empty() {
            right = right.push(job_ui::warnings(&t, &j.warnings));
        }
        if let Some(d) = fid.and_then(|f| app.finished_draft(f)) {
            let text = if d.review.is_some() {
                "The draft is written and reviewed."
            } else if d.reviewer.is_some() {
                "The draft is written, but its review did not finish."
            } else {
                "The draft is written."
            };
            right = right.push(callout(
                &t,
                CalloutKind::Info,
                "i",
                row![
                    label(text, TS_SM, t.text),
                    btn_sm(
                        &t,
                        "Open preview",
                        Btn::Primary,
                        Some(msg(PrdAiMsg::DraftOpen(d.draft.clone()))),
                    ),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center)
                .wrap(),
            ));
        }
    }
    // The notice has a fixed slot, so the prompt box below keeps its focus and cursor.
    let notice: Element<'a, Message> = match fid
        .and_then(|f| app.prd_ai.get(&f))
        .and_then(|a| a.notice.as_deref())
    {
        Some(n) => container(callout(&t, CalloutKind::Info, "i", label(n, TS_SM, t.text)))
            .padding(Padding {
                bottom: SP_4,
                ..Padding::ZERO
            })
            .into(),
        None => iced::widget::space().into(),
    };
    let mut body = column![
        container(head).padding(Padding {
            bottom: SP_4,
            ..Padding::ZERO
        }),
        notice
    ];
    body = body.push(split(app, left.into(), right.into()));
    scrollable(container(body).padding(SP_4).width(Length::Fill))
        .height(Length::Fill)
        .into()
}

fn template_card<'a>(
    t: &Tokens,
    name: &str,
    sub: String,
    selected: bool,
    value: GenTemplate,
) -> Element<'a, Message> {
    let t = *t;
    let line = if selected { t.accent } else { t.border };
    let bg = if selected {
        t.bg_selected
    } else {
        t.bg_surface
    };
    iced::widget::button(
        column![
            bold(name.to_owned(), TS_MD, t.text),
            label(sub, TS_XS, t.text_muted)
        ]
        .spacing(2),
    )
    .width(Length::Fixed(190.0))
    .padding(Padding::from([SP_2, SP_3]))
    .style(move |_, st| {
        let mut s = button_style(&t, Btn::Row, st);
        s.background = Some(iced::Background::Color(bg));
        s.border = iced::Border {
            color: line,
            width: 1.0,
            radius: R_MD.into(),
        };
        s
    })
    .on_press(msg(PrdAiMsg::GenTemplate(value)))
    .into()
}

// ---- draft preview -----------------------------------------------------------------------

pub fn preview_page<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let Some(fid) = app.active_floor_id() else {
        return column![].into();
    };
    let Some(p) = app.prd_ai.get(&fid).and_then(|a| a.preview.as_ref()) else {
        return column![].into();
    };
    let Some(d) = app.draft_view(fid) else {
        return container(label("This draft is gone.", TS_MD, t.text_muted))
            .center(Length::Fill)
            .into();
    };
    let title = d
        .suggested_title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| first_line(&d.prompt, 48));
    let head = row![
        btn_sm(&t, "← PRDs", Btn::Ghost, Some(msg(PrdAiMsg::DraftClose))),
        tag("AI draft", t.accent),
        bold(title, TS_XL, t.text),
        label("not a PRD yet", TS_SM, t.text_muted),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .wrap();
    let actions = row![
        btn_sm(&t, "Accept…", Btn::Primary, Some(msg(PrdAiMsg::AcceptOpen))),
        btn_sm(&t, "Edit", Btn::Default, Some(msg(PrdAiMsg::DraftEdit))),
        btn_sm(
            &t,
            "Regenerate…",
            Btn::Default,
            Some(msg(PrdAiMsg::RegenOpen))
        ),
        grow(),
        btn_sm(&t, "Discard", Btn::Danger, Some(msg(PrdAiMsg::DiscardAsk))),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let version = if p.edit.is_some() {
        "your edits"
    } else if p.applied {
        "reviewer's revision"
    } else {
        "writer version"
    };
    let body_view: Element<'a, Message> = match &p.edit {
        Some(content) => column![
            undo_editor(
                UndoKey::new("prd.draft.edit", app.undo_scope(&d.draft)),
                content,
                |a| msg(PrdAiMsg::DraftEditAction(a))
            )
            .height(Length::Fixed(420.0)),
            btn_sm(
                &t,
                "Drop my edits",
                Btn::Ghost,
                Some(msg(PrdAiMsg::DraftEditReset))
            ),
        ]
        .spacing(SP_2)
        .into(),
        None => job_ui::report(&t, &app.draft_text(fid)),
    };
    let preview = panel_box(
        &t,
        column![
            row![
                bold("Preview", TS_LG, t.text),
                tag(version, t.text_muted),
                grow(),
                label(
                    if p.edit.is_some() {
                        "editing"
                    } else {
                        "read-only"
                    },
                    TS_XS,
                    t.text_faint
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
            body_view,
        ]
        .spacing(SP_3),
    );

    let mut side = column![].spacing(SP_3);
    if let Some(notes) = &d.review {
        let who = d
            .reviewer
            .as_ref()
            .map(|(p, m)| format!("{p} · {m}"))
            .unwrap_or_default();
        side = side.push(panel_box(
            &t,
            column![
                row![
                    bold("Review notes", TS_MD, t.text),
                    label(who, TS_XS, t.text_muted)
                ]
                .spacing(SP_2),
                job_ui::report(&t, notes),
            ]
            .spacing(SP_2),
        ));
    } else {
        side = side.push(panel_box(
            &t,
            label("This draft was not reviewed.", TS_SM, t.text_muted),
        ));
    }
    if d.rewrite.is_some() {
        side = side.push(
            row![
                if p.applied {
                    btn_sm(
                        &t,
                        "Show writer version",
                        Btn::Default,
                        Some(msg(PrdAiMsg::DraftApplyRevision(false))),
                    )
                } else {
                    btn(
                        &t,
                        "Apply reviewer's revision",
                        Btn::Primary,
                        Some(msg(PrdAiMsg::DraftApplyRevision(true))),
                    )
                },
                label("Changes only this preview.", TS_SM, t.text_muted),
            ]
            .spacing(SP_3)
            .align_y(Alignment::Center)
            .wrap(),
        );
    }
    side = side.push(panel_box(&t, draft_facts(&t, &d)));

    let content = column![
        container(head).padding(Padding::from([SP_3, SP_4])),
        hline(&t),
        container(actions).padding(Padding::from([SP_2, SP_4])),
        hline(&t),
        container(split(app, preview, side.into())).padding(SP_4),
    ];
    scrollable(content).height(Length::Fill).into()
}

fn draft_facts<'a>(t: &Tokens, d: &PrdDraftView) -> Element<'a, Message> {
    let reviewer = d
        .reviewer
        .as_ref()
        .map(|(p, m)| format!(" · Reviewer: {p} · {m}"))
        .unwrap_or_default();
    column![
        label(
            format!("Asked: {}", ellipsize(d.prompt.trim(), 160)),
            TS_SM,
            t.text
        ),
        label(
            format!(
                "Writer: {} · {}{reviewer} · {}",
                d.writer.0,
                d.writer.1,
                short_time(&d.created_at)
            ),
            TS_XS,
            t.text_muted
        ),
    ]
    .spacing(SP_1)
    .into()
}

// ---- review panel ------------------------------------------------------------------------

/// The review panel of the open PRD (it replaces the editor until Close).
pub fn review_panel<'a>(app: &'a App, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = app.t;
    let Some(fid) = app.active_floor_id() else {
        return column![].into();
    };
    let Some(panel) = app.prd_ai.get(&fid).and_then(|a| a.review.as_ref()) else {
        return column![].into();
    };
    let ai_ui = app.ai_ui.get(&fid);
    let job: Option<&AiJobEvent> = panel
        .job
        .as_ref()
        .and_then(|j| ai_ui.and_then(|a| a.jobs.get(j)));
    let running = ai_ui.is_some_and(|a| a.active(AiJobKind::PrdReview).is_some());
    let stale = app.review_is_stale(fid);

    let head = row![
        bold("Review with AI", TS_LG, t.text),
        tag(panel.id.clone(), t.text_muted),
        grow(),
        btn_sm(
            &t,
            "✕ Close",
            Btn::Default,
            Some(msg(PrdAiMsg::ReviewClose))
        ),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);

    // Left: what is reviewed, and the history.
    let mut left = column![
        label("WHAT TO REVIEW", TS_XS, t.text_muted),
        label(
            if panel.use_draft {
                "Your current draft (unsaved edits)"
            } else {
                "The saved version"
            },
            TS_MD,
            t.text
        ),
        label(
            "Reads the PRD, board.md, the cards linked to it and its milestone. Changes nothing.",
            TS_SM,
            t.text_muted
        ),
        label("HISTORY", TS_XS, t.text_muted),
    ]
    .spacing(SP_2);
    if panel.history.is_empty() {
        left = left.push(label(
            "No earlier reviews of this PRD.",
            TS_SM,
            t.text_muted,
        ));
    }
    for h in &panel.history {
        let open = panel.shown.as_ref().is_some_and(|(n, _)| n == &h.name);
        let mut line = row![
            label(short_time(&h.time), TS_SM, t.text),
            label(format!("{} · {}", h.provider, h.model), TS_XS, t.text_muted),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center);
        if app.review_item_stale(fid, h) {
            line = line.push(tag("stale", t.warn));
        }
        line = line.push(grow());
        line = line.push(btn_sm(
            &t,
            "Open",
            if open { Btn::Selected } else { Btn::Default },
            Some(msg(PrdAiMsg::ReviewOpenHistory(h.name.clone()))),
        ));
        left = left.push(line);
    }

    // Right: picker, Review, strip, report.
    let blocker = ai_pick::blocker(app, AiUse::PrdReview);
    let hint = if running {
        Some("A PRD review is already running.".to_owned())
    } else {
        blocker
    };
    let can_run = hint.is_none();
    let mut right = column![
        ai_pick::picker(app, AiUse::PrdReview, "Reviewer"),
        row![
            btn(
                &t,
                if job.is_some() {
                    "Review again"
                } else {
                    "Review"
                },
                Btn::Primary,
                can_run.then_some(msg(PrdAiMsg::ReviewStart))
            ),
            label(hint.unwrap_or_default(), TS_SM, t.text_muted),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center)
        .wrap(),
    ]
    .spacing(SP_3);
    if let Some(j) = job {
        right = right.push(job_ui::strip(
            app,
            j,
            job_ui::StripActions {
                again: can_run.then_some(msg(PrdAiMsg::ReviewStart)),
                ..Default::default()
            },
        ));
        if !j.warnings.is_empty() {
            right = right.push(job_ui::warnings(&t, &j.warnings));
        }
    }
    let markdown: Option<String> = panel.shown.as_ref().map(|(_, md)| md.clone()).or_else(|| {
        job.and_then(|j| j.result.as_ref())
            .map(|r| r.markdown.clone())
    });
    match markdown {
        Some(md) => {
            if stale {
                right = right.push(job_ui::stale_note(&t));
            }
            right = right.push(panel_box(&t, job_ui::report(&t, &md)));
            if let Some(rewrite) = app.review_rewrite_text(fid) {
                right = right.push(rewrite_block(app, ui, panel.diff_open, &rewrite, stale));
            }
        }
        None => {
            right = right.push(panel_box(
                &t,
                column![
                    bold("No report yet", TS_MD, t.text),
                    label(
                        "Pick a reviewer and press Review, or open an earlier report from the history.",
                        TS_SM,
                        t.text_muted
                    ),
                ]
                .spacing(SP_1),
            ));
        }
    }
    let body = column![
        container(head).padding(Padding::from([SP_3, SP_4])),
        hline(&t),
        container(split(app, right.into(), left.into())).padding(SP_4),
    ];
    scrollable(body).height(Length::Fill).into()
}

fn rewrite_block<'a>(
    app: &'a App,
    ui: &'a PrdUi,
    diff_open: bool,
    rewrite: &str,
    stale: bool,
) -> Element<'a, Message> {
    let t = app.t;
    let mut col = column![row![
        bold("Suggested rewrite", TS_MD, t.text),
        grow(),
        btn_sm(
            &t,
            if diff_open {
                "Hide changes"
            } else {
                "Show changes"
            },
            Btn::Default,
            Some(msg(PrdAiMsg::ReviewDiff(!diff_open)))
        ),
        btn_sm(
            &t,
            "Load into editor as draft",
            Btn::Primary,
            (!stale).then_some(msg(PrdAiMsg::ReviewLoadRewrite))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center)
    .wrap()]
    .spacing(SP_2);
    col = col.push(label(
        "Nothing is saved. The editor gets the text as an unsaved draft; Save writes it.",
        TS_SM,
        t.text_muted,
    ));
    if diff_open {
        col = col.push(job_ui::rewrite_diff(&t, &ui.rendered_preview(), rewrite));
    }
    panel_box(&t, col)
}

// ---- dialogs -----------------------------------------------------------------------------

/// The PRD AI dialog: whichever one is open (`Modal::PrdAi`).
pub fn modal<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let Some(ai) = app.active_floor_id().and_then(|f| app.prd_ai.get(&f)) else {
        return column![].into();
    };
    let body: Element<'a, Message> =
        if let Some(a) = &ai.accept {
            let ok = !a.title.trim().is_empty();
            column![
                bold("Accept as a PRD", TS_LG, t.text),
                label(
                    "Creates the next PRD-N with this text. The AI draft is removed.",
                    TS_SM,
                    t.text_muted
                ),
                label("Title", TS_SM, t.text_muted),
                undo_input(
                    UndoKey::new("prd.accept.title", app.undo_scope("")),
                    "PRD title",
                    &a.title,
                    |v| msg(PrdAiMsg::AcceptTitle(v))
                )
                .padding(SP_2),
                label("Owner", TS_SM, t.text_muted),
                undo_input(
                    UndoKey::new("prd.accept.owner", app.undo_scope("")),
                    "lead",
                    &a.owner,
                    |v| msg(PrdAiMsg::AcceptOwner(v))
                )
                .padding(SP_2),
                label("Milestone", TS_SM, t.text_muted),
                undo_input(
                    UndoKey::new("prd.accept.milestone", app.undo_scope("")),
                    "M27",
                    &a.milestone,
                    |v| msg(PrdAiMsg::AcceptMilestone(v))
                )
                .padding(SP_2),
                row![
                    grow(),
                    btn(
                        &t,
                        "Cancel",
                        Btn::Default,
                        Some(msg(PrdAiMsg::DialogCancel))
                    ),
                    btn(
                        &t,
                        "Create PRD",
                        Btn::Primary,
                        ok.then_some(msg(PrdAiMsg::AcceptConfirm))
                    ),
                ]
                .spacing(SP_2),
            ]
            .spacing(SP_2)
            .into()
        } else if let Some(r) = &ai.regen {
            column![
            bold("Regenerate", TS_LG, t.text),
            label(
                "Writes a new draft from the same request. The current one stays until you pick.",
                TS_SM,
                t.text_muted
            ),
            label("Extra instruction (optional)", TS_SM, t.text_muted),
            undo_editor(
                UndoKey::new("prd.regen.extra", app.undo_scope(&r.draft)),
                &r.extra,
                |a| msg(PrdAiMsg::RegenAction(a))
            )
            .height(Length::Fixed(110.0)),
            row![
                grow(),
                btn(&t, "Cancel", Btn::Default, Some(msg(PrdAiMsg::DialogCancel))),
                btn(
                    &t,
                    "Regenerate",
                    Btn::Primary,
                    Some(msg(PrdAiMsg::RegenConfirm))
                ),
            ]
            .spacing(SP_2),
        ]
            .spacing(SP_2)
            .into()
        } else if ai.discard.is_some() {
            column![
                bold("Discard this AI draft?", TS_LG, t.danger),
                label(
                    "The draft and its review notes are deleted. No PRD is affected.",
                    TS_MD,
                    t.text
                ),
                row![
                    grow(),
                    btn(
                        &t,
                        "Cancel",
                        Btn::Default,
                        Some(msg(PrdAiMsg::DialogCancel))
                    ),
                    btn(
                        &t,
                        "Discard",
                        Btn::Danger,
                        Some(msg(PrdAiMsg::DiscardConfirm))
                    ),
                ]
                .spacing(SP_2),
            ]
            .spacing(SP_3)
            .into()
        } else if ai.ask.is_some() {
            column![
                bold("Review with AI", TS_LG, t.text),
                label(
                    "This PRD has unsaved edits. Which version should the reviewer read?",
                    TS_MD,
                    t.text
                ),
                row![
                    btn(
                        &t,
                        "Review my current draft",
                        Btn::Primary,
                        Some(msg(PrdAiMsg::ReviewSource(true)))
                    ),
                    btn(
                        &t,
                        "Review saved version",
                        Btn::Default,
                        Some(msg(PrdAiMsg::ReviewSource(false)))
                    ),
                    grow(),
                    btn(
                        &t,
                        "Cancel",
                        Btn::Default,
                        Some(msg(PrdAiMsg::DialogCancel))
                    ),
                ]
                .spacing(SP_2)
                .wrap(),
            ]
            .spacing(SP_3)
            .into()
        } else {
            column![].into()
        };
    container(body)
        .padding(SP_5)
        .width(Length::Fixed(W_DIALOG))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
        .into()
}

#[allow(dead_code)]
fn _keep(_: &text_editor::Content) {}
