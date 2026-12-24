//! S15 Project workflow file creator, editor, conflict compare, and Save Review modal
//! (M24a-F03 & M24a-F04; mockups: `workflow-creator-m24.html`, `workflow-editor-m24.html`).
//!
//! Boundary (M24a.2f): imports ONLY `crate::app`, `crate::workflow`, `crate::model`,
//! `crate::theme`, `crate::ui`, and `crate::screens::md` — never `am_core` or `am_engine`.

use iced::widget::{button, column, container, row, scrollable, tooltip, Space};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message};
use crate::screens::md;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;
use crate::workflow::{
    can_convert_to_list, can_move_section_down, can_move_section_up, compute_post_save_reach,
    count_doc_placeholders, count_section_placeholders, doc_diff_hunks, doc_has_placeholder,
    doc_render, format_clock, has_placeholder, parent_section_index, short_hash, ContentKind,
    DiffHunk, DiffKind, EditorMode, ListStyle, ProviderReach, ReachState, ReplicaAction,
    SectionBody, WorkflowMsg, WorkflowStage, WorkflowTarget, WorkflowUi,
};

const KEPT_TOOLTIP: &str = "This section has content the editor does not model (table, code, sub-headings, nested lists). It is saved exactly as you leave it.";
const LIST_DISABLED_TIP: &str = "Text has more than list items";

/// Inline `"Read by: Claude ✓ · agy ✗"` reach strip shared by floor banner, editor footer, and picker.
pub(crate) fn reach_strip<'a>(t: &Tokens, reach: &[ProviderReach]) -> Element<'a, Message> {
    let t = *t;
    let mut r = row![label("Read by:", TS_XS, t.text_faint).font(UI_BOLD)]
        .spacing(SP_1)
        .align_y(Alignment::Center);
    if reach.is_empty() {
        r = r.push(label("no active agents on this floor", TS_XS, t.text_muted));
        return r.wrap().vertical_spacing(2.0).into();
    }
    for (idx, item) in reach.iter().enumerate() {
        if idx > 0 {
            r = r.push(label("·", TS_XS, t.text_faint));
        }
        let (sym, color) = match item.state {
            ReachState::Reads | ReachState::ViaBrief => ("✓", t.ok),
            ReachState::NotRead => ("✗", t.danger),
            ReachState::Unverified => ("?", t.warn),
        };
        r = r.push(label(format!("{} {sym}", item.label), TS_XS, color).font(UI_BOLD));
    }
    r.wrap().vertical_spacing(2.0).into()
}

fn meta_chip<'a>(
    t: &Tokens,
    text_: impl Into<String>,
    tone: Option<Color>,
) -> Element<'a, Message> {
    let t = *t;
    let (fg, border, bg) = match tone {
        Some(c) if c == t.warn => (t.warn, t.warn, t.state_paused_weak),
        Some(c) if c == t.ok => (t.ok, t.ok, t.state_active_weak),
        Some(c) if c == t.accent => (t.accent, t.accent, t.accent_weak),
        Some(c) => (c, c, t.bg_app),
        None => (t.text_muted, t.border, t.bg_app),
    };
    container(mono(text_.into(), TS_XS, fg).wrapping(iced::widget::text::Wrapping::None))
        .padding(Padding::from([2.0, 7.0]))
        .style(move |_| boxed(bg, border, R_SM))
        .into()
}

fn tick_row<'a>(
    t: &Tokens,
    checked: bool,
    title: impl Into<String>,
    sub: impl Into<String>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let t = *t;
    let enabled = on_press.is_some();
    let box_el =
        container(label(if checked { "✓" } else { "" }, 11.0, t.text_on_accent).font(UI_BOLD))
            .width(Length::Fixed(18.0))
            .height(Length::Fixed(18.0))
            .center_x(Length::Fixed(18.0))
            .center_y(Length::Fixed(18.0))
            .style(move |_| {
                boxed(
                    if checked {
                        if enabled {
                            t.accent
                        } else {
                            t.text_faint
                        }
                    } else {
                        t.bg_raised
                    },
                    if checked {
                        if enabled {
                            t.accent
                        } else {
                            t.text_faint
                        }
                    } else {
                        t.border_strong
                    },
                    R_SM,
                )
            });
    let body = column![
        bold(
            title.into(),
            TS_SM,
            if enabled { t.text } else { t.text_muted }
        ),
        label(sub.into(), TS_XS, t.text_muted),
    ]
    .spacing(2);
    button(row![box_el, body].spacing(SP_2).align_y(Alignment::Start))
        .padding(Padding::from([SP_1, SP_2]))
        .width(Length::Fill)
        .style(move |_, s| {
            let mut st = button_style(&t, Btn::Row, s);
            st.border.width = 0.0;
            st
        })
        .on_press_maybe(on_press)
        .into()
}

/// The review job the toolbar strip shows after Close: the one this editor started, if it is
/// known to the floor. The strip itself is drawn only while it has not finished.
pub(crate) fn toolbar_job<'a>(
    app: &'a App,
    ui: &'a crate::workflow::WorkflowUi,
) -> Option<&'a crate::ai_job::AiJobEvent> {
    ui.review_run
        .as_deref()
        .zip(app.active_floor_id())
        .and_then(|(id, f)| app.ai_ui.get(&f)?.jobs.get(id))
}

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let Some(ui) = app.workflow_ui_active() else {
        return container(label("Loading workflow…", TS_MD, t.text_faint))
            .center(Length::Fill)
            .into();
    };

    let top = if ui.review_open
        || ui.drift_preview.is_some()
        || ui.drift_pending.is_some()
        || ui.drift_resolving
    {
        container(bold("Workflow", TS_MD, t.text))
            .padding(SP_3)
            .into()
    } else {
        top_bar(app, ui)
    };
    let mut page = column![top, hline(&t)].height(Length::Fill);
    if ui.review_open {
        return container(
            page.push(
                container(review_panel(app, ui))
                    .padding(SP_4)
                    .height(Length::Fill),
            ),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }
    let job = toolbar_job(app, ui);
    let mut review_row = row![
        btn_sm(
            &t,
            "Review with AI",
            Btn::Default,
            Some(Message::Workflow(WorkflowMsg::OpenReview))
        ),
        label(
            if ui.is_dirty() && ui.target == Some(WorkflowTarget::SavedConfigMd) {
                "Unsaved master changes are ready for review"
            } else if ui.status.master_changed {
                "Saved master changed - review recommended"
            } else {
                "Review workflow rules"
            },
            TS_XS,
            t.text_muted
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    // The job keeps running after Close: its strip stays in the toolbar (plan 1.10).
    if let Some(j) = job.filter(|j| !j.phase.is_final()) {
        review_row = review_row.push(crate::screens::ai_job::strip(
            app,
            j,
            crate::screens::ai_job::StripActions {
                compact: true,
                ..Default::default()
            },
        ));
        review_row = review_row.push(btn_sm(
            &t,
            "Show review",
            Btn::Default,
            Some(Message::Workflow(WorkflowMsg::OpenReview)),
        ));
    }
    page = page.push(container(review_row).padding(SP_2));
    if ui.drift_preview.is_some() || ui.drift_pending.is_some() || ui.drift_resolving {
        return container(page.push(scrollable(drift_panel(&t, ui)).height(Length::Fill)))
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }
    // Everything that can come and go sits in one slot, so the editor below keeps its focus and
    // scroll offset.
    let mut above = column![];
    if !ui.status.drift.is_empty()
        || ui.drift_preview.is_some()
        || ui.drift_result.is_some()
        || ui.drift_error.is_some()
    {
        above = above.push(drift_panel(&t, ui));
    }
    if ui.can_undo_rewrite() {
        above = above.push(btn_sm(
            &t,
            "Undo suggested rewrite",
            Btn::Default,
            Some(Message::Workflow(WorkflowMsg::UndoRewrite)),
        ));
    }
    if let Some(conflict) = &ui.conflict {
        above = above.push(conflict_banner(&t, conflict));
    }
    if let Some(err) = &ui.save_error {
        above = above.push(save_error_banner(&t, err));
    }
    page = page.push(above);

    let body: Element<'_, Message> = match &ui.stage {
        WorkflowStage::Idle => container(label("Checking workflow files…", TS_MD, t.text_faint))
            .center(Length::Fill)
            .into(),
        WorkflowStage::PickFile => file_picker(app, ui),
        WorkflowStage::CreateChoice { target, path, .. } => create_choice(&t, *target, path),
        WorkflowStage::Refused {
            target,
            path,
            reason,
        } => refused_view(&t, ui, *target, path, reason),
        WorkflowStage::Editing => {
            if ui.compare_open {
                if let Some(conflict) = &ui.conflict {
                    compare_view(&t, ui, conflict)
                } else {
                    editor_body(&t, &app.undo_scope(""), ui)
                }
            } else if ui.mode == EditorMode::Preview {
                preview_pane(&t, ui)
            } else {
                editor_body(&t, &app.undo_scope(""), ui)
            }
        }
    };
    page = page.push(container(body).width(Length::Fill).height(Length::Fill));

    if let Some(toast) = &ui.toast {
        page = page.push(toast_bar(&t, toast));
    }
    if matches!(ui.stage, WorkflowStage::Editing) {
        page = page.push(hline(&t)).push(footer_bar(&t, ui));
    }

    container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| fill(t.bg_app))
        .into()
}

fn top_bar<'a>(app: &'a App, ui: &'a WorkflowUi) -> Element<'a, Message> {
    let t = app.t;
    let mut left = row![].spacing(SP_2).align_y(Alignment::Center);

    if ui.is_new {
        let chip_name = ui
            .target
            .map(WorkflowTarget::default_name)
            .unwrap_or(".agentmonitor/savedconfig.md");
        left = left.push(meta_chip(&t, chip_name, Some(t.accent)));
        if let Some(path) = &ui.path {
            left = left.push(mono(
                ellipsize(&path.display().to_string(), 46),
                TS_XS,
                t.text_faint,
            ));
        }
        left = left.push(meta_chip(&t, "New file", None));
    } else if ui.status.files.len() > 1 {
        for f in &ui.status.files {
            let active =
                ui.target == Some(f.target) && !matches!(ui.stage, WorkflowStage::PickFile);
            let kind = if active { Btn::Selected } else { Btn::Default };
            left = left.push(btn_sm(
                &t,
                f.name.clone(),
                kind,
                Some(Message::Workflow(WorkflowMsg::OpenTarget(f.target))),
            ));
        }
        if !ui
            .status
            .files
            .iter()
            .any(|f| f.target == WorkflowTarget::SavedConfigMd)
        {
            left = left.push(btn_sm(
                &t,
                "+ savedconfig.md",
                Btn::Ghost,
                Some(Message::Workflow(WorkflowMsg::OpenTarget(
                    WorkflowTarget::SavedConfigMd,
                ))),
            ));
        }
    } else {
        let pill_name = ui
            .target
            .map(WorkflowTarget::default_name)
            .or(ui.status.summary.primary_name.as_deref())
            .unwrap_or(".agentmonitor/savedconfig.md");
        left = left.push(meta_chip(&t, pill_name, Some(t.accent)));
        if let Some(path) = &ui.path {
            left = left.push(mono(
                ellipsize(&path.display().to_string(), 46),
                TS_XS,
                t.text_faint,
            ));
        }
    }

    if let Some(doc) = &ui.doc {
        left = left.push(meta_chip(&t, doc.eol.label(), None));
        let dc = ui.dirty_section_count();
        if ui.is_new {
            let ph = count_doc_placeholders(doc);
            if ph > 0 {
                left = left.push(meta_chip(
                    &t,
                    format!("{ph} placeholder{} left", if ph == 1 { "" } else { "s" }),
                    Some(t.warn),
                ));
            } else {
                left = left.push(meta_chip(&t, "All placeholders filled", Some(t.ok)));
            }
        } else if dc > 0 || ui.structure_dirty {
            left = left.push(meta_chip(&t, "Unsaved changes", Some(t.warn)));
        } else {
            left = left.push(meta_chip(&t, "Clean · byte-exact", Some(t.ok)));
        }
    }

    let mut right = row![].spacing(SP_2).align_y(Alignment::Center);
    if matches!(ui.stage, WorkflowStage::Editing) {
        right = right.push(segmented(
            &t,
            vec![
                ("Edit".to_owned(), EditorMode::Edit),
                ("Preview".to_owned(), EditorMode::Preview),
            ],
            ui.mode,
            |m| Message::Workflow(WorkflowMsg::SetMode(m)),
        ));
        if !ui.is_new {
            right = right.push(btn_sm(
                &t,
                "↻ Reload",
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::Reload)),
            ));
        }
        let open_ext_msg = if ui.is_new {
            None
        } else {
            Some(Message::Workflow(WorkflowMsg::OpenExternal))
        };
        right = right.push(btn_sm(&t, "Open in editor ↗", Btn::Default, open_ext_msg));
    }
    right = right.push(btn_sm(
        &t,
        "Cancel",
        Btn::Ghost,
        Some(Message::Workflow(WorkflowMsg::CancelEdit)),
    ));
    if matches!(ui.stage, WorkflowStage::Editing) {
        right = right.push(btn_sm(
            &t,
            "Review and save",
            Btn::Primary,
            ui.can_save()
                .then_some(Message::Workflow(WorkflowMsg::OpenSaveReview)),
        ));
    }

    container(
        row![left.wrap().vertical_spacing(SP_1), grow(), right]
            .spacing(SP_3)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_4]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface))
    .into()
}

fn conflict_banner<'a>(
    t: &Tokens,
    conflict: &crate::workflow::WorkflowConflict,
) -> Element<'a, Message> {
    let t = *t;
    let name = conflict
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| conflict.target.default_name().to_owned());
    let when = format_clock(conflict.disk_modified.as_deref());
    let msg = format!("{name} changed on disk at {when} since you opened it. Saving is off.");
    column![
        container(
            row![
                label("⚠", TS_MD, t.danger).font(UI_BOLD),
                label(msg, TS_SM, t.text),
                grow(),
                btn_sm(
                    &t,
                    "Reload (lose edits)",
                    Btn::Default,
                    Some(Message::Workflow(WorkflowMsg::Reload)),
                ),
                btn_sm(
                    &t,
                    "Compare",
                    Btn::Primary,
                    Some(Message::Workflow(WorkflowMsg::ToggleCompare)),
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(SP_1),
        )
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| fill(t.danger_weak)),
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| fill(t.danger)),
    ]
    .into()
}

fn save_error_banner<'a>(t: &Tokens, err: &str) -> Element<'a, Message> {
    let t = *t;
    column![
        container(
            row![
                label("⚠", TS_MD, t.danger).font(UI_BOLD),
                label(err.to_owned(), TS_SM, t.text),
                grow(),
                btn_sm(
                    &t,
                    "Dismiss",
                    Btn::Ghost,
                    Some(Message::Workflow(WorkflowMsg::DismissSaveError)),
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| fill(t.danger_weak)),
        hline(&t),
    ]
    .into()
}

fn toast_bar<'a>(t: &Tokens, toast: &str) -> Element<'a, Message> {
    let t = *t;
    column![
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| fill(t.ok)),
        container(
            row![
                label("✓", TS_MD, t.ok).font(UI_BOLD),
                bold(toast.to_owned(), TS_SM, t.text),
                grow(),
                btn_sm(
                    &t,
                    "✕",
                    Btn::Ghost,
                    Some(Message::Workflow(WorkflowMsg::DismissToast)),
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| fill(t.state_active_weak)),
    ]
    .into()
}

fn footer_bar<'a>(t: &Tokens, ui: &'a WorkflowUi) -> Element<'a, Message> {
    let t = *t;
    container(
        row![
            reach_strip(&t, &ui.status.summary.reach),
            grow(),
            btn(
                &t,
                "Cancel",
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::CancelEdit)),
            ),
            btn(
                &t,
                "Review and save",
                Btn::Primary,
                ui.can_save()
                    .then_some(Message::Workflow(WorkflowMsg::OpenSaveReview)),
            ),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_4]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface))
    .into()
}

fn file_picker<'a>(app: &'a App, ui: &'a WorkflowUi) -> Element<'a, Message> {
    let t = app.t;
    let has_saved = ui
        .status
        .files
        .iter()
        .any(|f| f.target == WorkflowTarget::SavedConfigMd);
    let mut list = column![].spacing(SP_2).max_width(680.0);
    for f in &ui.status.files {
        let is_saved = f.target == WorkflowTarget::SavedConfigMd;
        let is_agents = f.target == WorkflowTarget::AgentsMd;
        let is_primary = is_saved || (!has_saved && is_agents);
        let mut head = row![mono(f.name.clone(), TS_MD, t.text).font(MONO_BOLD)]
            .spacing(SP_2)
            .align_y(Alignment::Center);
        if is_saved {
            head = head.push(tag("Master config", t.accent));
        } else if is_agents {
            head = head.push(tag(
                "Shared across agents",
                if is_primary { t.accent } else { t.text_muted },
            ));
        }
        list = list.push(
            container(
                row![
                    column![
                        head,
                        mono(f.path.display().to_string(), TS_XS, t.text_muted)
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    btn_sm(
                        &t,
                        "Edit",
                        if is_primary {
                            Btn::Primary
                        } else {
                            Btn::Default
                        },
                        Some(Message::Workflow(WorkflowMsg::OpenTarget(f.target))),
                    ),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([SP_3, SP_4]))
            .width(Length::Fill)
            .style(move |_| {
                boxed(
                    t.bg_surface,
                    if is_primary {
                        t.accent
                    } else {
                        t.border_strong
                    },
                    R_MD,
                )
            }),
        );
    }
    if !has_saved {
        list = list.push(
            container(
                row![
                    column![
                        bold("Create .agentmonitor/savedconfig.md", TS_MD, t.text),
                        label(
                            "Master workflow config; replicates to needed provider files (AGENTS.md, CLAUDE.md, plus GEMINI.md if needed).",
                            TS_XS,
                            t.text_muted
                        ),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    btn_sm(
                        &t,
                        "Create",
                        Btn::Primary,
                        Some(Message::Workflow(WorkflowMsg::OpenTarget(
                            WorkflowTarget::SavedConfigMd
                        ))),
                    ),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([SP_3, SP_4]))
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_surface, t.border_strong, R_MD)),
        );
    }

    let content = column![
        bold("Choose workflow file", TS_XL, t.text),
        label(
            "Lists .agentmonitor/savedconfig.md (master config) and root AGENTS.md, CLAUDE.md, and .claude\\CLAUDE.md.",
            TS_SM,
            t.text_muted
        ),
        vgap(SP_2),
        list,
    ]
    .spacing(SP_2)
    .align_x(Alignment::Center)
    .width(Length::Fill);

    container(content).center(Length::Fill).padding(SP_6).into()
}

fn create_choice<'a>(
    t: &Tokens,
    target: WorkflowTarget,
    path: &std::path::Path,
) -> Element<'a, Message> {
    let t = *t;
    let card = |badge_txt: &'static str,
                primary: bool,
                title: &'static str,
                desc: &'static str,
                hint: &'static str,
                msg: Message|
     -> Element<'a, Message> {
        button(
            column![
                tag(badge_txt, if primary { t.accent } else { t.text_muted }),
                bold(title, TS_LG, t.text),
                label(desc, TS_SM, t.text_muted),
                Space::new().height(Length::Fill),
                label(hint, TS_XS, t.text_muted),
            ]
            .spacing(SP_2)
            .height(Length::Fixed(180.0)),
        )
        .width(Length::Fixed(310.0))
        .padding(SP_4)
        .style(move |_, s| {
            let mut st = button_style(&t, Btn::Default, s);
            if primary {
                st.background = Some(iced::Background::Color(t.accent_weak));
                st.border.color = t.accent;
            }
            st.border.radius = iced::border::radius(R_LG);
            st
        })
        .on_press(msg)
        .into()
    };

    let subtitle = if target == WorkflowTarget::SavedConfigMd {
        format!(
            "Saves master config in {} and replicates to needed provider files (AGENTS.md, CLAUDE.md, plus GEMINI.md if needed).",
            path.display()
        )
    } else {
        format!(
            "Creates {} at the project root so every agent on this floor shares the same rules.",
            path.display()
        )
    };
    let col = column![
        bold(
            format!("Create {}", target.default_name()),
            TS_XL,
            t.text
        ),
        label(subtitle, TS_SM, t.text_muted),
        vgap(SP_4),
        row![
            card(
                "Recommended",
                true,
                "From template",
                "Starts with 5 generic sections — Rules, Agents, Work queue, Features and acceptance criteria, and Specs — with placeholders to fill in.",
                "Generic multi-agent template · no model names",
                Message::Workflow(WorkflowMsg::StartFromTemplate),
            ),
            card(
                "Blank",
                false,
                "Empty",
                "Starts with just a project title and intro so you can build your own sections with List or Description blocks.",
                "Add as many sections as you want",
                Message::Workflow(WorkflowMsg::StartEmpty),
            ),
        ]
        .spacing(SP_4)
        .wrap()
        .vertical_spacing(SP_3),
    ]
    .spacing(SP_2)
    .align_x(Alignment::Center);

    container(col).center(Length::Fill).padding(SP_6).into()
}

fn refused_view<'a>(
    t: &Tokens,
    ui: &'a WorkflowUi,
    target: WorkflowTarget,
    path: &std::path::Path,
    reason: &'a str,
) -> Element<'a, Message> {
    let t = *t;
    let mut actions = row![grow()].spacing(SP_2).align_y(Alignment::Center);
    if ui.status.files.len() > 1 {
        actions = actions.push(btn(
            &t,
            "Choose another file",
            Btn::Default,
            Some(Message::Workflow(WorkflowMsg::ShowPicker)),
        ));
    }
    actions = actions.push(btn(
        &t,
        "Open in editor ↗",
        Btn::Primary,
        Some(Message::Workflow(WorkflowMsg::OpenExternal)),
    ));

    let card = container(
        column![
            row![
                label("⚠", TS_LG, t.danger).font(UI_BOLD),
                bold(
                    format!(
                        "Cannot open {} in the workflow editor",
                        target.default_name()
                    ),
                    TS_LG,
                    t.text
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
            callout(
                &t,
                CalloutKind::Danger,
                "✕",
                label(reason.to_owned(), TS_SM, t.text)
            ),
            mono(
                format!("Path: {} · Nothing on disk was changed.", path.display()),
                TS_XS,
                t.text_muted
            ),
            actions,
        ]
        .spacing(SP_3),
    )
    .padding(SP_5)
    .max_width(560.0)
    .style(move |_| boxed(t.bg_surface, t.danger, R_LG));

    container(card).center(Length::Fill).padding(SP_6).into()
}

fn editor_body<'a>(t: &Tokens, sc: &str, ui: &'a WorkflowUi) -> Element<'a, Message> {
    let t = *t;
    let Some(doc) = &ui.doc else {
        return container(label("No document loaded.", TS_SM, t.text_faint))
            .center(Length::Fill)
            .into();
    };
    row![
        section_nav(&t, ui, doc),
        container(Space::new())
            .width(Length::Fixed(1.0))
            .height(Length::Fill)
            .style(move |_| fill(t.border)),
        section_editor(&t, sc, ui, doc),
    ]
    .height(Length::Fill)
    .into()
}

fn section_nav<'a>(
    t: &Tokens,
    ui: &'a WorkflowUi,
    doc: &'a crate::workflow::WorkflowDoc,
) -> Element<'a, Message> {
    let t = *t;
    let min_movable = if doc.sections.first().is_some_and(|s| s.level <= 1) {
        1
    } else {
        0
    };

    let mut list = column![].spacing(3).padding(SP_2);
    for (idx, sec) in doc.sections.iter().enumerate() {
        let selected = ui.selected_sec.as_deref() == Some(sec.id.as_str());
        let is_intro = sec.level == 0 || (idx == 0 && sec.level == 1);
        let is_sub = sec.level == 3;
        let display_name = if sec.level == 0 {
            "Intro".to_owned()
        } else if sec.level == 1 {
            format!(
                "# {}",
                if sec.title.is_empty() {
                    "Intro"
                } else {
                    &sec.title
                }
            )
        } else if is_sub {
            format!(
                "↳ {}",
                if sec.title.is_empty() {
                    "Untitled"
                } else {
                    &sec.title
                }
            )
        } else if sec.title.is_empty() {
            "Untitled".to_owned()
        } else {
            sec.title.clone()
        };

        let kind_tag: Element<'a, Message> = if is_intro {
            tag("Intro", t.text_faint)
        } else if is_sub {
            tag("### Desc", t.text_faint)
        } else {
            match &sec.body {
                SectionBody::List { style, .. } => tag(
                    if style.is_numbered() {
                        "1. List"
                    } else {
                        "• List"
                    },
                    t.text_faint,
                ),
                SectionBody::Description {
                    kept_verbatim: true,
                    ..
                } => tag("Kept", t.warn),
                SectionBody::Description { .. } => tag("Desc", t.text_faint),
            }
        };

        let mut row_content = row![].spacing(SP_1).align_y(Alignment::Center);
        if sec.is_dirty() {
            row_content = row_content.push(label("●", 9.0, t.accent));
        }
        row_content = row_content.push(
            label(
                ellipsize(&display_name, if is_sub { 15 } else { 18 }),
                TS_SM,
                if selected { t.text } else { t.text_muted },
            )
            .font(if selected { UI_BOLD } else { UI })
            .wrapping(iced::widget::text::Wrapping::None)
            .width(Length::Fill),
        );
        if count_section_placeholders(sec) > 0 {
            row_content = row_content.push(tag("<…>", t.accent));
        }
        row_content = row_content.push(kind_tag);

        let nav_btn = button(row_content)
            .padding(Padding::from([6.0, SP_2]))
            .width(Length::Fill)
            .style(move |_, s| {
                let mut st = button_style(&t, if selected { Btn::Selected } else { Btn::Row }, s);
                st.border.color = if selected {
                    t.accent
                } else {
                    Color::TRANSPARENT
                };
                st
            })
            .on_press(Message::Workflow(WorkflowMsg::SelectSection(
                sec.id.clone(),
            )));
        let nav_cell = container(nav_btn)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: if is_sub { 14.0 } else { 0.0 },
            })
            .width(Length::Fill);

        let mut item_row = row![nav_cell].spacing(2).align_y(Alignment::Center);

        if idx >= min_movable {
            item_row = item_row
                .push(btn_sm(
                    &t,
                    "↑",
                    Btn::Ghost,
                    can_move_section_up(&doc.sections, idx, min_movable)
                        .then_some(Message::Workflow(WorkflowMsg::MoveSectionUp(idx))),
                ))
                .push(btn_sm(
                    &t,
                    "↓",
                    Btn::Ghost,
                    can_move_section_down(&doc.sections, idx, min_movable)
                        .then_some(Message::Workflow(WorkflowMsg::MoveSectionDown(idx))),
                ))
                .push(btn_sm(
                    &t,
                    "×",
                    Btn::Ghost,
                    Some(Message::Workflow(WorkflowMsg::RemoveSection(idx))),
                ));
        }
        list = list.push(item_row);
    }

    let can_add_sub = ui
        .selected_section()
        .is_some_and(|s| s.level == 2 || s.level == 3);
    let head = container(
        row![
            bold(
                format!("SECTIONS ({})", doc.sections.len()),
                TS_XS,
                t.text_faint
            ),
            grow(),
            btn_sm(
                &t,
                "+ Sub",
                Btn::Default,
                can_add_sub.then_some(Message::Workflow(WorkflowMsg::AddSubSection)),
            ),
            btn_sm(
                &t,
                "+ Section",
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::AddSection)),
            ),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_3]))
    .style(move |_| fill(t.bg_surface));

    let foot = container(
        label(
            "Unedited sections stay byte-for-byte identical on save.",
            TS_XS,
            t.text_muted,
        )
        .wrapping(iced::widget::text::Wrapping::Word),
    )
    .padding(Padding::from([SP_2, SP_3]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface));

    container(column![
        head,
        hline(&t),
        scrollable(list).height(Length::Fill).width(Length::Fill),
        hline(&t),
        foot,
    ])
    .width(Length::Fixed(288.0))
    .height(Length::Fill)
    .style(move |_| fill(t.bg_app))
    .into()
}

fn section_editor<'a>(
    t: &Tokens,
    sc: &str,
    ui: &'a WorkflowUi,
    doc: &'a crate::workflow::WorkflowDoc,
) -> Element<'a, Message> {
    let t = *t;
    let Some(sec) = ui.selected_section().or_else(|| doc.sections.first()) else {
        return container(empty_state(
            &t,
            "No sections yet",
            "Click + Section on the left to add one.",
            Some(("+ Section", Message::Workflow(WorkflowMsg::AddSection))),
        ))
        .center(Length::Fill)
        .into();
    };

    let mut body = column![].spacing(SP_4).padding(SP_5).width(Length::Fill);

    if sec.level == 0 {
        body = body.push(
            row![
                section_title(&t, "Intro preamble (before first heading)"),
                grow(),
                meta_chip(&t, "Level 0 · no heading", None),
            ]
            .align_y(Alignment::Center),
        );
    } else if sec.level == 3 {
        let sec_idx = doc.sections.iter().position(|s| s.id == sec.id);
        let parent_title = sec_idx
            .and_then(|i| parent_section_index(&doc.sections, i))
            .map(|pi| {
                let pt = &doc.sections[pi].title;
                format!("Under ## {}", if pt.is_empty() { "Untitled" } else { pt })
            });
        let mut title_col = column![].spacing(4).width(Length::Fill);
        if let Some(bc) = parent_title {
            title_col = title_col.push(label(bc, TS_XS, t.accent).font(UI_BOLD));
        }
        title_col = title_col
            .push(label("Sub-section title (### ...)", TS_XS, t.text_muted))
            .push(
                undo_input(
                    UndoKey::new("workflow.subsection_title", format!("{sc}{}", sec.id)),
                    "e.g. Model reference",
                    &sec.title,
                    |s| Message::Workflow(WorkflowMsg::SectionTitle(s)),
                )
                .size(TS_MD)
                .padding(Padding::from([6.0, SP_3]))
                .style(move |_, s| input_style(&t, s, false)),
            );
        body = body.push(
            row![title_col, meta_chip(&t, "### Description", None)]
                .spacing(SP_3)
                .align_y(Alignment::End),
        );
    } else {
        let cur_kind = match &sec.body {
            SectionBody::List { .. } => ContentKind::List,
            SectionBody::Description { .. } => ContentKind::Description,
        };
        let can_list = match &sec.body {
            SectionBody::List { .. } => true,
            SectionBody::Description { text, .. } => can_convert_to_list(text).is_some(),
        };
        let is_kept = matches!(
            &sec.body,
            SectionBody::Description {
                kept_verbatim: true,
                ..
            }
        );

        let list_btn_raw = button(vcenter(label("List", TS_SM, t.text)))
            .height(Length::Fixed(28.0))
            .padding(Padding::from([0.0, SP_3]))
            .style(move |_, s| {
                let kind = if cur_kind == ContentKind::List {
                    Btn::Selected
                } else {
                    Btn::Default
                };
                let mut st = button_style(&t, kind, s);
                st.border.radius = iced::border::radius(0.0);
                st.border.color = t.border_strong;
                st.border.width = 1.0;
                st
            })
            .on_press_maybe((can_list && cur_kind != ContentKind::List).then_some(
                Message::Workflow(WorkflowMsg::SetContentKind(ContentKind::List)),
            ));

        let list_btn: Element<'_, Message> = if can_list {
            list_btn_raw.into()
        } else {
            tooltip(
                list_btn_raw,
                label(LIST_DISABLED_TIP, TS_XS, t.text),
                tooltip::Position::Bottom,
            )
            .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
            .padding(SP_1)
            .into()
        };

        let desc_btn =
            button(vcenter(label("Description", TS_SM, t.text)))
                .height(Length::Fixed(28.0))
                .padding(Padding::from([0.0, SP_3]))
                .style(move |_, s| {
                    let kind = if cur_kind == ContentKind::Description {
                        Btn::Selected
                    } else {
                        Btn::Default
                    };
                    let mut st = button_style(&t, kind, s);
                    st.border.radius = iced::border::radius(0.0);
                    st.border.color = t.border_strong;
                    st.border.width = 1.0;
                    st
                })
                .on_press_maybe((cur_kind != ContentKind::Description).then_some(
                    Message::Workflow(WorkflowMsg::SetContentKind(ContentKind::Description)),
                ));

        let mut header_row = row![column![
            label(
                if sec.level == 1 {
                    "Title (# ...)"
                } else {
                    "Section title (## ...)"
                },
                TS_XS,
                t.text_muted
            ),
            undo_input(
                UndoKey::new("workflow.section_title", format!("{sc}{}", sec.id)),
                "e.g. Rules, Agents, Work queue",
                &sec.title,
                |s| Message::Workflow(WorkflowMsg::SectionTitle(s)),
            )
            .size(TS_MD)
            .padding(Padding::from([6.0, SP_3]))
            .style(move |_, s| input_style(&t, s, false)),
        ]
        .spacing(4)
        .width(Length::Fill),]
        .spacing(SP_3)
        .align_y(Alignment::End);

        if is_kept {
            let chip = container(label("Kept as written", TS_XS, t.warn).font(UI_BOLD))
                .padding(Padding::from([4.0, SP_2]))
                .style(move |_| boxed(t.state_paused_weak, t.warn, R_SM));
            header_row = header_row.push(
                tooltip(
                    chip,
                    container(
                        label(KEPT_TOOLTIP, TS_XS, t.text)
                            .wrapping(iced::widget::text::Wrapping::Word),
                    )
                    .max_width(320.0),
                    tooltip::Position::Bottom,
                )
                .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
                .padding(SP_2),
            );
        }

        header_row = header_row.push(
            column![
                label("Content type", TS_XS, t.text_muted),
                row![list_btn, desc_btn].spacing(0),
            ]
            .spacing(4),
        );

        body = body.push(header_row);
    }

    let ph_count = count_section_placeholders(sec);
    if ph_count > 0 {
        body = body.push(callout(
            &t,
            CalloutKind::Warn,
            "✎",
            label(
                format!(
                    "{ph_count} placeholder{} in <angle brackets> — replace with your project details before saving.",
                    if ph_count == 1 { "" } else { "s" }
                ),
                TS_SM,
                t.text,
            ),
        ));
    }

    if sec.body.is_empty() {
        body = body.push(callout(
            &t,
            CalloutKind::Warn,
            "⚠",
            label(
                "Section has no content; it will be saved as a heading only.",
                TS_SM,
                t.text,
            ),
        ));
    }

    match &sec.body {
        SectionBody::List { style, items } => {
            let active_style = *style;
            let style_toggle = segmented(
                &t,
                vec![
                    ("• Bullets".to_owned(), false),
                    ("1. Numbered".to_owned(), true),
                ],
                active_style.is_numbered(),
                move |numbered| {
                    let target = if numbered {
                        ListStyle::Numbered
                    } else if active_style == ListStyle::Asterisk {
                        ListStyle::Asterisk
                    } else {
                        ListStyle::Dash
                    };
                    Message::Workflow(WorkflowMsg::SetListStyle(target))
                },
            );
            body = body.push(
                row![
                    bold("Items", TS_SM, t.text),
                    label(
                        if active_style.is_numbered() {
                            "Numbered lines (1. )"
                        } else {
                            "Bullet lines (- )"
                        },
                        TS_XS,
                        t.text_muted
                    ),
                    grow(),
                    style_toggle,
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            );

            let mut rows_col = column![].spacing(SP_2);
            for (idx, item) in items.iter().enumerate() {
                let item_has_ph = has_placeholder(item);
                rows_col = rows_col.push(
                    row![
                        container(mono(active_style.marker(idx), TS_SM, t.text_faint))
                            .width(Length::Fixed(26.0))
                            .align_x(iced::alignment::Horizontal::Right),
                        undo_input(
                            UndoKey::new("workflow.list_item", format!("{sc}{}/{idx}", sec.id)),
                            "Type an item…",
                            item,
                            move |s| Message::Workflow(WorkflowMsg::ListItemEdit(idx, s)),
                        )
                        .size(TS_SM)
                        .padding(Padding::from([5.0, SP_3]))
                        .width(Length::Fill)
                        .style(move |_, s| input_style(&t, s, item_has_ph)),
                        btn_sm(
                            &t,
                            "↑",
                            Btn::Ghost,
                            (idx > 0)
                                .then_some(Message::Workflow(WorkflowMsg::ListItemMoveUp(idx))),
                        ),
                        btn_sm(
                            &t,
                            "↓",
                            Btn::Ghost,
                            (idx + 1 < items.len())
                                .then_some(Message::Workflow(WorkflowMsg::ListItemMoveDown(idx))),
                        ),
                        btn_sm(
                            &t,
                            "×",
                            Btn::Ghost,
                            Some(Message::Workflow(WorkflowMsg::ListItemRemove(idx))),
                        ),
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                );
            }
            body = body.push(rows_col);
            body = body.push(btn_sm(
                &t,
                "+ Add item",
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::ListItemAdd)),
            ));
        }
        SectionBody::Description { text, .. } => {
            let desc_has_ph = has_placeholder(text);
            body = body.push(
                column![
                    row![
                        label("Description (Markdown, kept verbatim)", TS_SM, t.text_muted),
                        grow(),
                        mono("Cascadia Mono", TS_XS, t.text_faint),
                    ]
                    .align_y(Alignment::Center),
                    undo_editor(
                        UndoKey::new("workflow.desc", format!("{sc}{}", sec.id)),
                        &ui.desc_editor,
                        |a| Message::Workflow(WorkflowMsg::DescAction(a)),
                    )
                        .placeholder("Write Markdown text, nested lists, tables, or code blocks…")
                        .font(MONO)
                        .size(TS_SM)
                        .height(Length::Fixed(280.0))
                        .style(move |_, s| editor_style(&t, s, desc_has_ph)),
                    label(
                        "Unedited bytes are preserved 1:1 (CRLF, spacing, tables, code fences, sub-headings).",
                        TS_XS,
                        t.text_muted
                    ),
                ]
                .spacing(SP_2),
            );
        }
    }

    container(scrollable(body).height(Length::Fill).width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| fill(t.bg_surface))
        .into()
}

fn preview_pane<'a>(t: &Tokens, ui: &'a WorkflowUi) -> Element<'a, Message> {
    let t = *t;
    let Some(doc) = &ui.doc else {
        return container(label("Nothing to preview.", TS_SM, t.text_faint))
            .center(Length::Fill)
            .into();
    };
    let rendered = doc_render(doc);
    let line_count = rendered.lines().count();
    let eol = doc.eol.label();

    let rendered_doc = container(
        scrollable(
            container(md::view(&t, &rendered))
                .padding(SP_5)
                .width(Length::Fill),
        )
        .height(Length::Fill),
    )
    .width(Length::FillPortion(3))
    .height(Length::Fill)
    .style(move |_| boxed(t.bg_app, t.border, R_LG));

    let raw_col = container(
        column![
            row![
                bold("GENERATED MARKDOWN", TS_XS, t.text_faint),
                grow(),
                mono(format!("{line_count} lines · {eol}"), TS_XS, t.text_faint),
            ]
            .align_y(Alignment::Center),
            container(scrollable(mono(rendered, TS_XS, t.term_fg)).height(Length::Fill),)
                .padding(SP_3)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| boxed(t.bg_sunken, t.border, R_MD)),
        ]
        .spacing(SP_2),
    )
    .width(Length::FillPortion(2))
    .height(Length::Fill);

    container(
        row![rendered_doc, raw_col]
            .spacing(SP_4)
            .height(Length::Fill),
    )
    .padding(SP_5)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| fill(t.bg_surface))
    .into()
}

fn diff_hunks_view<'a>(t: &Tokens, hunks: &[DiffHunk]) -> Element<'a, Message> {
    let t = *t;
    let mut col = column![].spacing(1).width(Length::Fill);
    if hunks.is_empty() {
        col = col.push(container(label("No line differences.", TS_XS, t.text_muted)).padding(SP_3));
    }
    for hunk in hunks {
        col = col.push(
            container(mono(hunk.header.clone(), TS_XS, t.accent))
                .padding(Padding::from([3.0, SP_3]))
                .width(Length::Fill)
                .style(move |_| fill(t.bg_raised)),
        );
        for line in &hunk.lines {
            let (prefix, fg, bg) = match line.kind {
                DiffKind::Added => ("+ ", t.state_active, t.state_active_weak),
                DiffKind::Removed => ("- ", t.danger, t.danger_weak),
                DiffKind::Context => ("  ", t.text_muted, t.bg_sunken),
            };
            col = col.push(
                container(mono(format!("{prefix}{}", line.text), TS_XS, fg))
                    .padding(Padding::from([1.0, SP_3]))
                    .width(Length::Fill)
                    .style(move |_| fill(bg)),
            );
        }
    }
    container(col)
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_sunken, t.border, R_MD))
        .into()
}

fn compare_view<'a>(
    t: &Tokens,
    ui: &'a WorkflowUi,
    conflict: &'a crate::workflow::WorkflowConflict,
) -> Element<'a, Message> {
    let t = *t;
    let mine = ui.doc.as_ref().map(doc_render).unwrap_or_default();
    let disk = conflict.disk_text.as_deref().unwrap_or("");
    let hunks = doc_diff_hunks(disk, &mine, 3);
    let when = format_clock(conflict.disk_modified.as_deref());
    let disk_sha = conflict
        .disk_hash
        .as_deref()
        .map(short_hash)
        .unwrap_or_else(|| "deleted".to_owned());
    let mine_sha = ui
        .hash
        .as_deref()
        .map(short_hash)
        .unwrap_or_else(|| "new".to_owned());

    let col = column![
        row![
            bold(format!("Compare: Disk ({when}) vs Mine"), TS_LG, t.text),
            grow(),
            btn_sm(
                &t,
                "Reload (lose edits)",
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::Reload)),
            ),
            btn_sm(
                &t,
                "Close compare",
                Btn::Ghost,
                Some(Message::Workflow(WorkflowMsg::ToggleCompare)),
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
        row![
            meta_chip(&t, format!("Disk: sha256 {disk_sha}"), Some(t.danger)),
            meta_chip(&t, format!("Opened from: sha256 {mine_sha}"), None),
        ]
        .spacing(SP_2),
        scrollable(diff_hunks_view(&t, &hunks))
            .height(Length::Fill)
            .width(Length::Fill),
        label(
            "Copy any lines you want to keep, then Reload or resolve in your external editor.",
            TS_XS,
            t.text_muted
        ),
    ]
    .spacing(SP_3)
    .padding(SP_5)
    .height(Length::Fill);

    container(col)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| fill(t.bg_surface))
        .into()
}

pub fn save_review_modal(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let Some(ui) = app.workflow_ui_active() else {
        return container(label("Nothing to review.", TS_SM, t.text_faint)).into();
    };
    let (Some(target), Some(doc), Some(sr)) = (ui.target, &ui.doc, &ui.save_review) else {
        return container(label("Nothing to review.", TS_SM, t.text_faint)).into();
    };

    let rendered = doc_render(doc);
    let path_str = ui
        .path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| target.default_name().to_owned());

    let mut body = column![].spacing(SP_3);

    // Path & summary chips
    let mut meta_row = row![mono(path_str, TS_XS, t.text_muted), grow()]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if ui.is_new {
        let lines = rendered.lines().count();
        meta_row = meta_row.push(meta_chip(
            &t,
            format!("+{lines} lines · new file"),
            Some(t.ok),
        ));
    } else {
        let kept = ui.kept_exact_count();
        if kept > 0 {
            meta_row = meta_row.push(meta_chip(
                &t,
                format!(
                    "{kept} unedited section{} kept byte-for-byte",
                    if kept == 1 { "" } else { "s" }
                ),
                Some(t.ok),
            ));
        }
        meta_row = meta_row.push(meta_chip(
            &t,
            format!("{} preserved", doc.eol.label()),
            None,
        ));
    }
    body = body.push(meta_row);

    // Preview or diff hunks
    let diff_box: Element<'_, Message> = if ui.is_new {
        let mut lines_col = column![].spacing(1).width(Length::Fill);
        for line in rendered.lines() {
            lines_col = lines_col.push(
                container(mono(format!("+ {line}"), TS_XS, t.state_active))
                    .padding(Padding::from([1.0, SP_3]))
                    .width(Length::Fill)
                    .style(move |_| fill(t.state_active_weak)),
            );
        }
        container(scrollable(lines_col).height(Length::Fixed(200.0)))
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_sunken, t.border, R_MD))
            .into()
    } else {
        let hunks = doc_diff_hunks(&ui.raw_text, &rendered, 3);
        container(scrollable(diff_hunks_view(&t, &hunks)).height(Length::Fixed(200.0)))
            .width(Length::Fill)
            .into()
    };
    body = body.push(diff_box);

    // Placeholder soft warning (D-Q2)
    if doc_has_placeholder(doc) {
        body = body.push(callout(
            &t,
            CalloutKind::Warn,
            "⚠",
            label(
                "Some <angle-bracket> placeholders are still unfilled. You can save now and edit them later.",
                TS_SM,
                t.text,
            ),
        ));
    }

    // Replicate to provider files checklist
    if !sr.replicas.is_empty() {
        let mut rep_col = column![
            container(bold("REPLICATE TO PROVIDER FILES", TS_XS, t.text_faint))
                .padding(Padding::from([SP_2, SP_3])),
            hline(&t),
        ];
        for choice in &sr.replicas {
            let status_txt = match choice.plan.action {
                ReplicaAction::Create => "Will create",
                ReplicaAction::Update => "Will update",
                ReplicaAction::UpToDate => "Already identical",
                ReplicaAction::SkipDiverged => "Differs on disk — check to overwrite",
            };
            let on_press =
                (choice.plan.action != ReplicaAction::UpToDate).then_some(Message::Workflow(
                    WorkflowMsg::ToggleReplica(choice.plan.target, !choice.checked),
                ));
            rep_col = rep_col.push(tick_row(
                &t,
                choice.checked,
                choice.plan.file_name.clone(),
                status_txt,
                on_press,
            ));
        }
        body = body.push(
            container(rep_col)
                .width(Length::Fill)
                .style(move |_| boxed(t.bg_app, t.border, R_MD)),
        );
    }

    // Running agents tick box (D5, S01a)
    if ui.running_agents > 0 {
        let n = ui.running_agents;
        body = body.push(tick_row(
            &t,
            sr.notify_running,
            format!(
                "Tell the {n} running agent{} to re-read it",
                if n == 1 { "" } else { "s" }
            ),
            "Queued note when idle; no restart. Claude also re-reads on --resume and /clear.",
            Some(Message::Workflow(WorkflowMsg::ToggleNotifyRunning(
                !sr.notify_running,
            ))),
        ));
    }

    // Dynamic "Read by:" reach table (D7)
    let post_reach = compute_post_save_reach(target, doc, &ui.status, &sr.replicas);
    let mut reach_rows = column![
        container(
            row![bold("READ BY (AFTER SAVE)", TS_XS, t.text_faint), grow(),]
                .align_y(Alignment::Center),
        )
        .padding(Padding::from([SP_2, SP_3])),
        hline(&t),
    ];
    if post_reach.is_empty() {
        reach_rows = reach_rows.push(
            container(label(
                "No active agents on this floor yet.",
                TS_XS,
                t.text_muted,
            ))
            .padding(Padding::from([SP_2, SP_3])),
        );
    } else {
        for r in &post_reach {
            let (badge_txt, badge_color) = match r.state {
                ReachState::Reads => ("✓ Yes", t.ok),
                ReachState::NotRead => ("✗ No", t.danger),
                ReachState::ViaBrief => ("✓ Brief", t.ok),
                ReachState::Unverified => ("? Unverified", t.warn),
            };
            reach_rows = reach_rows.push(
                container(
                    row![
                        container(bold(r.label.clone(), TS_XS, t.text)).width(Length::Fixed(96.0)),
                        container(bold(badge_txt, TS_XS, badge_color)).width(Length::Fixed(92.0)),
                        label(r.detail.clone(), TS_XS, t.text_muted).width(Length::Fill),
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([6.0, SP_3])),
            );
        }
    }
    body = body.push(
        container(reach_rows)
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_app, t.border, R_MD)),
    );

    // Inline danger error on SaveFailed
    if let Some(err) = &sr.error {
        body = body.push(callout(
            &t,
            CalloutKind::Danger,
            "⚠",
            label(err.clone(), TS_SM, t.text),
        ));
    }

    let foot = row![
        label(
            if ui.is_new {
                if target == WorkflowTarget::SavedConfigMd {
                    "Atomic write · saves master config and replicates to selected provider files"
                } else {
                    "Atomic write · replicates to selected provider files"
                }
            } else {
                "Atomic write · refuses if file changed on disk"
            },
            TS_XS,
            t.text_muted
        ),
        grow(),
        btn(
            &t,
            "Back",
            Btn::Default,
            Some(Message::Workflow(WorkflowMsg::CloseSaveReview)),
        ),
        btn(
            &t,
            if sr.saving { "Saving…" } else { "Save" },
            Btn::Primary,
            (!sr.saving).then_some(Message::Workflow(WorkflowMsg::ConfirmSave)),
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let title = format!("Review and save {}", target.default_name());
    let h = crate::ui::modal_height(app.win_size.height, 740.0);
    let head = container(
        row![
            bold(title, TS_LG, t.text),
            grow(),
            btn_sm(
                &t,
                "✕",
                Btn::Ghost,
                Some(Message::Workflow(WorkflowMsg::CloseSaveReview)),
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_4, SP_6]));

    container(
        column![
            head,
            hline(&t),
            scrollable(container(body).padding(SP_5).width(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill),
            hline(&t),
            container(foot).padding(Padding::from([SP_3, SP_6])),
        ]
        .height(Length::Fill),
    )
    .width(Length::Fixed(680.0))
    .height(Length::Fixed(h))
    .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
    .into()
}

fn drift_panel<'a>(t: &Tokens, ui: &'a WorkflowUi) -> Element<'a, Message> {
    use crate::workflow::WorkflowResolveAction as Action;
    let mut panel = column![bold("Newer workflow files", TS_MD, t.warn)].spacing(SP_2);
    for drift in &ui.status.drift {
        panel = panel.push(btn_sm(
            t,
            format!(
                "Compare {} ? {}",
                drift.name,
                drift
                    .root
                    .modified
                    .map(|v| chrono::DateTime::<chrono::Local>::from(v)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string())
                    .unwrap_or_default()
            ),
            Btn::Default,
            Some(Message::Workflow(WorkflowMsg::PreviewDrift(drift.clone()))),
        ));
    }
    if let Some(p) = &ui.drift_preview {
        panel = panel.push(label(
            format!(
                "savedconfig.md vs {} ? {} running agents",
                p.drift.name, p.running_agents
            ),
            TS_SM,
            t.text,
        ));
        panel = panel.push(label(
            format!(
                "Master EOL: {} ? Root EOL: {}",
                if p.master_text.contains("\r\n") {
                    "CRLF"
                } else {
                    "LF"
                },
                if p.root_text.contains("\r\n") {
                    "CRLF"
                } else {
                    "LF"
                }
            ),
            TS_XS,
            t.text_muted,
        ));
        panel = panel.push(side_by_side(
            t,
            &crate::workflow::diff_from_core(p.hunks.clone()),
        ));
        for (action, title) in [
            (Action::UseNew, "Use new file"),
            (Action::Resync, "Keep old & re-sync selected file"),
            (Action::Dismiss, "Keep old, leave selected file untouched"),
        ] {
            panel = panel.push(btn_sm(
                t,
                title,
                if ui.drift_action == Some(action) {
                    Btn::Selected
                } else {
                    Btn::Default
                },
                Some(Message::Workflow(WorkflowMsg::ChooseDriftAction(action))),
            ));
        }
        if let Some(action) = ui.drift_action {
            for revision in &p.expected {
                let target = WorkflowTarget::from_core(revision.target);
                if target == WorkflowTarget::SavedConfigMd
                    || revision.target == p.drift.target
                    || revision.hash.is_none()
                    || (action != Action::UseNew
                        && !ui.status.drift.iter().any(|d| d.root == *revision))
                {
                    continue;
                }
                if let Some(sibling) = ui.drift_siblings.iter().find(|s| s.drift.root == *revision)
                {
                    let selected = ui.drift_selected.contains(&revision.target);
                    panel = panel.push(btn_sm(
                        t,
                        format!(
                            "{} {}",
                            if selected { "[x]" } else { "[ ]" },
                            target.default_name()
                        ),
                        if selected {
                            Btn::Selected
                        } else {
                            Btn::Default
                        },
                        Some(Message::Workflow(WorkflowMsg::ToggleDriftSibling(
                            revision.target,
                        ))),
                    ));
                    let new_text = if action == Action::UseNew {
                        &p.root_text
                    } else {
                        &p.master_text
                    };
                    panel = panel.push(side_by_side(
                        t,
                        &doc_diff_hunks(&sibling.root_text, new_text, 3),
                    ));
                } else {
                    panel = panel.push(btn_sm(
                        t,
                        format!("Preview sibling {}", target.default_name()),
                        Btn::Default,
                        ui.drift_pending.is_none().then(|| {
                            Message::Workflow(WorkflowMsg::PreviewSibling(revision.clone()))
                        }),
                    ));
                }
            }
            panel = panel.push(label(
                format!("Confirm {:?} for {}", action, p.drift.name),
                TS_SM,
                t.warn,
            ));
            if ui.is_dirty() && action != Action::Dismiss {
                panel = panel.push(label(
                    "Unsaved edits must be saved or discarded before applying a resolution.",
                    TS_SM,
                    t.warn,
                ));
                panel = panel.push(
                    row![
                        btn_sm(
                            t,
                            "Save draft & refresh comparison",
                            Btn::Default,
                            ui.can_save()
                                .then_some(Message::Workflow(WorkflowMsg::SaveDraftForDrift))
                        ),
                        btn_sm(
                            t,
                            "Discard draft & refresh files",
                            Btn::Danger,
                            Some(Message::Workflow(WorkflowMsg::DiscardDraftForDrift))
                        )
                    ]
                    .spacing(SP_2),
                );
            }
            panel = panel.push(btn_sm(
                t,
                "Confirm",
                Btn::Primary,
                (!ui.is_dirty() || action == Action::Dismiss)
                    .then_some(())
                    .filter(|_| ui.drift_pending.is_none())
                    .map(|_| Message::Workflow(WorkflowMsg::ConfirmDrift)),
            ));
        }
    }
    if let Some(result) = &ui.drift_result {
        if let Some(error) = &result.error {
            panel = panel.push(label(error.clone(), TS_SM, t.warn));
        }
        for outcome in &result.outcomes {
            panel = panel.push(label(
                format!(
                    "{:?}: {}",
                    outcome.target,
                    outcome.error.as_deref().unwrap_or("Done")
                ),
                TS_SM,
                t.text,
            ));
        }
        for drift in &result.remaining {
            panel = panel.push(btn_sm(
                t,
                format!("Retry {}", drift.name),
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::PreviewDrift(drift.clone()))),
            ));
        }
    }
    if let Some(error) = &ui.drift_error {
        panel = panel.push(label(error.clone(), TS_SM, t.warn));
    }
    if ui.drift_pending.is_some() || ui.drift_resolving {
        panel = panel.push(label("Waiting for workflow result...", TS_SM, t.text_muted));
    }
    panel
        .push(btn_sm(
            t,
            "Close comparison",
            Btn::Ghost,
            Some(Message::Workflow(WorkflowMsg::CloseDrift)),
        ))
        .into()
}

pub(crate) fn side_by_side<'a>(t: &Tokens, hunks: &[DiffHunk]) -> Element<'a, Message> {
    let mut rows = column![].spacing(1);
    for hunk in hunks {
        rows = rows.push(mono(hunk.header.clone(), TS_XS, t.accent));
        for line in &hunk.lines {
            let left = line
                .old_line
                .map(|n| format!("{n:4} {}", line.text))
                .unwrap_or_default();
            let right = line
                .new_line
                .map(|n| format!("{n:4} {}", line.text))
                .unwrap_or_default();
            rows = rows.push(
                row![
                    container(mono(
                        left,
                        TS_XS,
                        if line.kind == DiffKind::Removed {
                            t.danger
                        } else {
                            t.text_muted
                        }
                    ))
                    .width(Length::FillPortion(1)),
                    container(mono(
                        right,
                        TS_XS,
                        if line.kind == DiffKind::Added {
                            t.ok
                        } else {
                            t.text_muted
                        }
                    ))
                    .width(Length::FillPortion(1))
                ]
                .spacing(SP_2),
            );
        }
    }
    rows.into()
}

/// Review output is untrusted. Reuse Markdown parsing while drawing only inert text.
pub(crate) fn inert_review_report<'a>(t: &Tokens, markdown: &str) -> Element<'a, Message> {
    use crate::screens::md::Block;
    let plain = |runs: Vec<crate::screens::md::Inline>| -> String {
        runs.into_iter().map(|run| run.text).collect()
    };
    let mut content = column![].spacing(SP_2);
    for block in crate::screens::md::parse(markdown) {
        let element: Element<'a, Message> = match block {
            Block::Heading(_, text) => bold(text, TS_MD, t.text).into(),
            Block::Para(runs) | Block::Quote(runs) => label(plain(runs), TS_SM, t.text).into(),
            Block::Bullet(runs) => label(format!("• {}", plain(runs)), TS_SM, t.text).into(),
            Block::Numbered(number, runs) => {
                label(format!("{number} {}", plain(runs)), TS_SM, t.text).into()
            }
            Block::Code(text) => mono(text, TS_SM, t.text).into(),
        };
        content = content.push(element);
    }
    content.into()
}
fn review_panel<'a>(app: &'a App, ui: &'a WorkflowUi) -> Element<'a, Message> {
    let t = app.t;
    let head = container(
        row![
            bold("Review with AI", TS_MD, t.text),
            grow(),
            btn_sm(
                &t,
                "Close",
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::CloseReview))
            ),
        ]
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_4]));
    let body = iced::widget::responsive(move |size| {
        let left = review_left(app, ui);
        let right = review_right(app, ui);
        if size.width >= 820.0 {
            scrollable(
                row![
                    container(left).width(Length::FillPortion(1)),
                    container(right).width(Length::FillPortion(1)),
                ]
                .spacing(SP_5)
                .padding(SP_4),
            )
            .height(Length::Fill)
            .into()
        } else {
            scrollable(column![left, right].spacing(SP_4).padding(SP_4))
                .height(Length::Fill)
                .into()
        }
    });
    let t2 = t;
    container(column![head, hline(&t), body])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| boxed(t2.bg_surface, t2.border, R_LG))
        .into()
}

fn step_title<'a>(t: &Tokens, s: &'a str) -> Element<'a, Message> {
    label(s, TS_XS, t.text_muted).into()
}

/// Column 1: what to review, and the exact input.
fn review_left<'a>(app: &'a App, ui: &'a WorkflowUi) -> Element<'a, Message> {
    let t = app.t;
    use crate::workflow::WorkflowReviewTarget as Target;
    let mut panel = column![step_title(&t, "1 · WHAT TO REVIEW"),].spacing(SP_2);
    let mut targets = row![].spacing(SP_2);
    for file in &ui.status.files {
        if file.target == WorkflowTarget::GeminiMd {
            continue;
        }
        let target = Target::File(file.target.to_core());
        targets = targets.push(btn_sm(
            &t,
            file.name.clone(),
            if ui.review_target == Some(target) {
                Btn::Selected
            } else {
                Btn::Default
            },
            ui.review_file_pending
                .is_none()
                .then_some(Message::Workflow(WorkflowMsg::SelectReviewFile(
                    file.target,
                ))),
        ));
    }
    if ui.is_dirty() && ui.target == Some(WorkflowTarget::SavedConfigMd) {
        targets = targets.push(btn_sm(
            &t,
            "Unsaved master diff",
            if ui.review_target == Some(Target::Draft) {
                Btn::Selected
            } else {
                Btn::Default
            },
            Some(Message::Workflow(WorkflowMsg::SelectReviewTarget(
                Target::Draft,
            ))),
        ));
    }
    if let Some(preview) = &ui.drift_preview {
        let target = Target::Drift(preview.drift.target);
        targets = targets.push(btn_sm(
            &t,
            "Current drift diff",
            if ui.review_target == Some(target) {
                Btn::Selected
            } else {
                Btn::Default
            },
            Some(Message::Workflow(WorkflowMsg::SelectReviewTarget(target))),
        ));
    }
    panel = panel.push(targets.wrap());
    panel = panel.push(label(
        "Exact input the AI agent gets (input.md)",
        TS_SM,
        t.text_muted,
    ));
    if ui.review_target == Some(Target::File(WorkflowTarget::SavedConfigMd.to_core())) {
        if let (Some(base), Some(file)) = (&ui.previous_master_text, &ui.review_file) {
            panel = panel.push(label(
                "Previous master comparison (full file selected for review)",
                TS_XS,
                t.text_muted,
            ));
            panel = panel.push(side_by_side(&t, &doc_diff_hunks(base, &file.text, 3)));
        } else {
            panel = panel.push(label(
                "Full-file review; no previous master baseline available",
                TS_XS,
                t.text_muted,
            ));
        }
    }
    match ui.review_target {
        Some(Target::Draft) => {
            panel = panel.push(side_by_side(
                &t,
                &doc_diff_hunks(
                    &ui.raw_text,
                    &ui.doc.as_ref().map(doc_render).unwrap_or_default(),
                    3,
                ),
            ))
        }
        Some(Target::Drift(_)) => {
            if let Some(p) = &ui.drift_preview {
                panel = panel.push(side_by_side(
                    &t,
                    &doc_diff_hunks(&p.master_text, &p.root_text, 3),
                ));
            }
        }
        _ => {
            let t2 = t;
            panel = panel.push(
                container(
                    scrollable(mono(
                        ui.review_file
                            .as_ref()
                            .map(|f| f.text.clone())
                            .unwrap_or_default(),
                        TS_SM,
                        t.text,
                    ))
                    .height(190),
                )
                .padding(SP_3)
                .width(Length::Fill)
                .style(move |_| boxed(t2.bg_sunken, t2.border, R_MD)),
            )
        }
    }
    if ui.review_outbound_text().is_none() && ui.review_input().is_some() {
        panel = panel.push(label("Review input exceeds the size limit", TS_SM, t.warn));
    }
    if ui.review_target.is_some() && ui.review_file_pending.is_none() && ui.review_input().is_none()
    {
        panel = panel.push(label("Selected source changed or its current revision is unavailable. Select it again after refreshing the workflow.", TS_SM, t.warn));
    }
    if let Some(error) = &ui.review_input_error {
        panel = panel.push(label(error.clone(), TS_SM, t.warn));
    }
    if ui.review_file_pending.is_some() {
        panel = panel.push(label(
            "Loading selected workflow file...",
            TS_SM,
            t.text_muted,
        ));
    }
    panel = panel.push(label(
        "Context copies: board.md, tasks.json. The agent works in .agentmonitor/ai-jobs/, not in your project.",
        TS_XS,
        t.text_faint,
    ));
    panel = panel.push(reach_strip(&t, &ui.status.summary.reach));
    panel.into()
}

/// Columns 2 and 3: who reviews, the job strip and the report.
fn review_right<'a>(app: &'a App, ui: &'a WorkflowUi) -> Element<'a, Message> {
    let t = app.t;
    use crate::workflow::WorkflowReviewTarget as Target;
    let which = crate::ai_job::AiUse::WorkflowReview;
    let fid = app.active_floor_id();
    let job = ui
        .review_run
        .as_deref()
        .zip(fid)
        .and_then(|(id, f)| app.ai_ui.get(&f)?.jobs.get(id));
    let running = job.is_some_and(|j| !j.phase.is_final());
    let blocker = crate::screens::ai_pick::blocker(app, which);
    let can_run = blocker.is_none() && !running && ui.review_outbound_text().is_some();

    let mut col = column![
        step_title(&t, "2 · WHO REVIEWS"),
        crate::screens::ai_pick::picker(app, which, ""),
    ]
    .spacing(SP_2);
    let hint: String = if running {
        "A review is running.".to_owned()
    } else if let Some(b) = &blocker {
        b.clone()
    } else {
        "Starts a temp. It reports only and edits no file.".to_owned()
    };
    col = col.push(
        row![
            btn(
                &t,
                "Review",
                Btn::Primary,
                can_run.then_some(Message::Workflow(WorkflowMsg::StartReview))
            ),
            label(
                hint,
                TS_SM,
                if blocker.is_some() {
                    t.warn
                } else {
                    t.text_muted
                }
            ),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    );
    if let Some(j) = job {
        col = col.push(crate::screens::ai_job::strip(
            app,
            j,
            crate::screens::ai_job::StripActions {
                again: can_run.then_some(Message::Workflow(WorkflowMsg::StartReview)),
                ..Default::default()
            },
        ));
        if !j.warnings.is_empty() {
            col = col.push(crate::screens::ai_job::warnings(&t, &j.warnings));
        }
    }
    col = col.push(step_title(&t, "3 · REPORT"));
    if let Some(report) = &ui.review_report {
        col = col.push(bold(
            format!(
                "Last successful review · {} · {} · {}",
                report.provider, report.model, report.time
            ),
            TS_SM,
            t.text,
        ));
        col = col.push(label(
            "Reports can quote private workflow text.",
            TS_XS,
            t.text_muted,
        ));
        col = col.push(crate::screens::ai_job::report(&t, &report.markdown));
        if let Target::Drift(root) = report.target {
            col = col.push(label(
                "Select rewrite destination opened in the editor",
                TS_SM,
                t.text,
            ));
            for target in [
                WorkflowTarget::SavedConfigMd,
                WorkflowTarget::from_core(root),
            ] {
                col = col.push(btn_sm(
                    &t,
                    target.default_name(),
                    if ui.review_rewrite_destination == Some(target) {
                        Btn::Selected
                    } else {
                        Btn::Default
                    },
                    (ui.target == Some(target)).then_some(Message::Workflow(
                        WorkflowMsg::SelectRewriteDestination(target),
                    )),
                ));
            }
        }
        if !ui.review_matches_editor(report) {
            col = col.push(crate::screens::ai_job::stale_note(&t));
        }
        if crate::workflow::extract_rewrite(&report.markdown).is_none() {
            col = col.push(label(
                "No single valid workflow rewrite was returned.",
                TS_SM,
                t.text_muted,
            ));
        }
        if let Some(rewrite) = ui.suggested_rewrite() {
            col = col.push(btn_sm(
                &t,
                "Apply suggested rewrite to draft",
                Btn::Default,
                Some(Message::Workflow(WorkflowMsg::PreviewRewrite)),
            ));
            if ui.review_rewrite_open {
                col = col.push(label("Confirm replacing the current editor draft. Changes are saved only via Review and save.", TS_SM, t.warn));
                col = col.push(crate::screens::ai_job::rewrite_diff(
                    &t,
                    &ui.doc.as_ref().map(doc_render).unwrap_or_default(),
                    &rewrite,
                ));
                col = col.push(btn_sm(
                    &t,
                    "Confirm rewrite",
                    Btn::Primary,
                    ui.review_rewrite_pending
                        .is_none()
                        .then_some(Message::Workflow(WorkflowMsg::ConfirmRewrite)),
                ));
            }
        }
    } else {
        let t2 = t;
        col = col.push(
            container(label(
                "No report yet. Pick what to review and who reviews it, then Review.",
                TS_SM,
                t.text_muted,
            ))
            .padding(SP_4)
            .width(Length::Fill)
            .style(move |_| boxed(t2.bg_surface, t2.border, R_MD)),
        );
    }
    col.into()
}
