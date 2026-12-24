//! S17 PRD Creator & Editor screen, modals, catalog picker, preview, and conflict compare
//! (M25-F02; mockup `design/prd-editor-m25.html`).
//!
//! Boundary: imports ONLY `crate::app`, `crate::model`, `crate::prd`, `crate::screens::md`,
//! `crate::theme`, `crate::ui`, and `crate::workflow` — NEVER `am_core` or `am_engine`.

use iced::widget::{
    button, column, container, pick_list, row, scrollable, text_editor, tooltip, Space,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::prd::{
    prd_catalog_items, PrdConflict, PrdCreateState, PrdDeleteState, PrdMsg, PrdStage, PrdStatus,
    PrdStatusFilter, PrdSummary, PrdUi,
};
use crate::screens::md;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;
use crate::workflow::{
    can_convert_to_list, can_move_section_down, can_move_section_up, count_doc_placeholders,
    count_section_placeholders, doc_diff_hunks, format_clock, has_placeholder,
    parent_section_index, short_hash, ContentKind, DiffHunk, DiffKind, EditorMode, ListStyle,
    SectionBody, WorkflowDoc,
};

const KEPT_TOOLTIP: &str = "This section has content the editor does not model (table, code, sub-headings, nested lists). It is saved byte-for-byte as you leave it.";
const LIST_DISABLED_TIP: &str = "Text has more than list items";

fn msg(m: PrdMsg) -> Message {
    Message::Prd(m)
}

pub(crate) fn status_color(t: &Tokens, s: PrdStatus) -> Color {
    match s {
        PrdStatus::Draft => t.warn,
        PrdStatus::Active => t.accent,
        PrdStatus::Done => t.ok,
        PrdStatus::Archived => t.text_faint,
    }
}

pub(crate) fn status_bg(t: &Tokens, s: PrdStatus) -> Color {
    match s {
        PrdStatus::Draft => t.state_paused_weak,
        PrdStatus::Active => t.accent_weak,
        PrdStatus::Done => t.state_active_weak,
        PrdStatus::Archived => t.bg_raised,
    }
}

pub(crate) fn prd_key_chip<'a>(
    t: &Tokens,
    id: &str,
    status: Option<PrdStatus>,
) -> Element<'a, Message> {
    let t = *t;
    let (fg, bg) = match status {
        Some(s) => (status_color(&t, s), status_bg(&t, s)),
        None => (t.text_faint, t.bg_raised),
    };
    let label_txt = if status.is_none() {
        format!("{id} (missing)")
    } else {
        id.to_owned()
    };
    container(mono(label_txt, TS_XS, fg).font(UI_BOLD))
        .padding(Padding::from([2.0, 6.0]))
        .style(move |_| boxed(bg, fg, R_SM))
        .into()
}

pub(crate) fn prd_status_pill<'a>(t: &Tokens, status: PrdStatus) -> Element<'a, Message> {
    let t = *t;
    let fg = status_color(&t, status);
    let bg = status_bg(&t, status);
    container(
        row![
            label("●", 7.0, fg),
            label(status.label(), TS_XS, fg).font(UI_BOLD)
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([2.0, 7.0]))
    .style(move |_| boxed(bg, fg, R_PILL))
    .into()
}

pub(crate) fn prd_progress_stats(cards: &[CardView], prd_id: &str) -> (usize, usize, usize, usize) {
    let mut total = 0usize;
    let mut done = 0usize;
    let mut doing = 0usize;
    let mut blocked = 0usize;
    for c in cards {
        if c.prd.as_deref() == Some(prd_id) {
            total += 1;
            match c.status {
                CardStatus::Done => done += 1,
                CardStatus::Doing => doing += 1,
                CardStatus::Blocked => blocked += 1,
                CardStatus::Todo => {}
            }
        }
    }
    (done, total, doing, blocked)
}

pub(crate) fn progress_bar<'a>(
    t: &Tokens,
    done: usize,
    total: usize,
    blocked: usize,
    bar_w: f32,
) -> Element<'a, Message> {
    let t = *t;
    let ratio = if total == 0 {
        0.0
    } else {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    };
    let fill_color = if total > 0 && done == total {
        t.ok
    } else if blocked > 0 {
        t.warn
    } else {
        t.accent
    };
    let fill_w = (bar_w * ratio).round();
    let track = container(
        container(Space::new())
            .width(Length::Fixed(fill_w))
            .height(Length::Fixed(6.0))
            .style(move |_| fill(fill_color)),
    )
    .width(Length::Fixed(bar_w))
    .height(Length::Fixed(6.0))
    .style(move |_| boxed(t.bg_sunken, t.border, R_PILL));
    let mut r = row![
        track,
        label(format!("{done}/{total} done"), TS_XS, t.text_muted),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if blocked > 0 {
        r = r.push(label(format!("· {blocked} blk"), TS_XS, t.warn).font(UI_BOLD));
    }
    r.into()
}

pub fn view<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let Some(floor) = app.floor.as_ref() else {
        return container(label("Starting…", TS_MD, t.text_faint))
            .center(Length::Fill)
            .into();
    };
    let ai = app.active_floor_id().and_then(|f| app.prd_ai.get(&f));
    let editing = app
        .prd_ui_active()
        .is_some_and(|u| matches!(u.stage, PrdStage::Editing));
    let content: Element<'a, Message> = match app.prd_ui_active() {
        _ if ai.is_some_and(|a| a.preview.is_some()) => crate::screens::prd_ai::preview_page(app),
        _ if ai.is_some_and(|a| a.gen.is_some()) => crate::screens::prd_ai::generate_page(app),
        Some(ui) if editing && ai.is_some_and(|a| a.review.is_some()) => {
            crate::screens::prd_ai::review_panel(app, ui)
        }
        None => list_view(app, floor, None),
        Some(ui) if ui.extended.manage_templates => crate::screens::prd_templates::view(app, ui),
        Some(ui) => match &ui.stage {
            PrdStage::List => list_view(app, floor, Some(ui)),
            PrdStage::Editing => editor_view(app, floor, ui),
            PrdStage::Refused { id, path, reason } => refused_view(&t, id, path, reason),
        },
    };

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| fill(t.bg_app))
        .into()
}

// ---- List & Empty State --------------------------------------------------------------------

fn list_view<'a>(
    app: &'a App,
    floor: &'a FloorSnapshot,
    ui: Option<&'a PrdUi>,
) -> Element<'a, Message> {
    let t = app.t;
    let status_filter = ui.map_or(PrdStatusFilter::All, |u| u.status_filter);
    let search = ui.map_or("", |u| u.search.as_str());
    let head = row![
        page_title(&t, "PRDs"),
        btn_sm(
            &t,
            "Manage templates",
            Btn::Default,
            Some(msg(PrdMsg::ManageTemplates))
        ),
        mono(".agentmonitor\\prds\\", TS_XS, t.text_faint),
        grow(),
        btn_sm(
            &t,
            "✦ AI Assisted PRD Generation",
            Btn::Default,
            Some(Message::PrdAi(crate::prd_ai::PrdAiMsg::GenOpen)),
        ),
        btn(
            &t,
            "+ New PRD",
            Btn::Primary,
            Some(msg(PrdMsg::OpenCreateModal(true))),
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let mut page = column![
        container(head).padding(Padding::from([SP_3, SP_4])),
        hline(&t)
    ];

    // Everything that can come and go sits in one slot, so what follows keeps its focus and
    // scroll offset.
    let mut notices = column![];
    if let Some(toast) = ui.and_then(|u| u.toast.as_deref()) {
        notices = notices.push(toast_bar(&t, toast));
    }
    if let Some(err) = ui.and_then(|u| u.save_error.as_deref()) {
        notices = notices.push(save_error_banner(&t, err));
    }

    if let Some(n) = app
        .active_floor_id()
        .and_then(|f| app.prd_ai.get(&f))
        .and_then(|a| a.notice.as_deref())
    {
        notices = notices.push(toast_bar(&t, n));
    }
    if let Some(strip) = crate::screens::prd_ai::drafts_strip(app) {
        notices = notices.push(container(strip).padding(Padding::from([SP_3, SP_4])));
    }

    page = page.push(notices);

    if floor.prds.items.is_empty() {
        page = page.push(empty_prds_view(&t));
        return page.height(Length::Fill).into();
    }

    let filter_items: Vec<(String, PrdStatusFilter)> = PrdStatusFilter::ALL
        .iter()
        .map(|&f| {
            let n = floor
                .prds
                .items
                .iter()
                .filter(|p| f.matches(p.status))
                .count();
            (format!("{} {n}", f.label()), f)
        })
        .collect();

    let toolbar = container(
        row![
            segmented(&t, filter_items, status_filter, |f| msg(
                PrdMsg::StatusFilter(f)
            )),
            grow(),
            undo_input(
                UndoKey::new("prd.search", app.undo_scope("")),
                "Search PRD-N, title, owner, milestone…",
                search,
                |s| msg(PrdMsg::Search(s)),
            )
            .size(TS_SM)
            .width(Length::Fixed(280.0))
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| input_style(&t, s, false)),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(SP_2),
    )
    .padding(Padding::from([SP_2, SP_4]))
    .width(Length::Fill)
    .style(move |_| fill(t.bg_surface));

    page = page.push(toolbar).push(hline(&t));

    let q = search.trim().to_ascii_lowercase();
    let visible: Vec<&PrdSummary> = floor
        .prds
        .items
        .iter()
        .filter(|p| status_filter.matches(p.status))
        .filter(|p| {
            q.is_empty()
                || p.id.to_ascii_lowercase().contains(&q)
                || p.title.to_ascii_lowercase().contains(&q)
                || p.owner.to_ascii_lowercase().contains(&q)
                || p.target_milestone.to_ascii_lowercase().contains(&q)
        })
        .collect();

    if visible.is_empty() {
        page = page.push(
            container(
                column![
                    bold("No matching PRDs", TS_MD, t.text),
                    label(
                        "Try clearing the search box or switching status filter.",
                        TS_SM,
                        t.text_muted
                    ),
                    btn_sm(
                        &t,
                        "Show all PRDs",
                        Btn::Default,
                        Some(msg(PrdMsg::StatusFilter(PrdStatusFilter::All))),
                    ),
                ]
                .spacing(SP_2)
                .align_x(Alignment::Center),
            )
            .center(Length::Fill),
        );
        return page.height(Length::Fill).into();
    }

    let mut list = column![].spacing(SP_2).padding(SP_4).width(Length::Fill);
    for prd in visible {
        list = list.push(prd_row(&t, &floor.board.cards, prd));
    }
    page = page.push(scrollable(list).height(Length::Fill).width(Length::Fill));
    page.height(Length::Fill).into()
}

fn empty_prds_view<'a>(t: &Tokens) -> Element<'a, Message> {
    let t = *t;
    let choice_card = |badge_txt: &'static str,
                       primary: bool,
                       title: &'static str,
                       desc: &'static str,
                       hint: &'static str,
                       on_press: Message|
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
            .height(Length::Fixed(175.0)),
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
        .on_press(on_press)
        .into()
    };

    container(
        column![
            label("◫", TS_2XL, t.accent),
            bold("No PRDs in this folder yet", TS_XL, t.text),
            label(
                "Author Product Requirements Documents here, inject them into agent prompts via Composer PRD Dev Mode, and track epic progress across Board & Plan.",
                TS_SM,
                t.text_muted,
            ),
            vgap(SP_4),
            row![
                choice_card(
                    "Recommended",
                    true,
                    "Create from template",
                    "Starts pre-filled with 12 industry best-practice sections including Executive Summary, Goals, Scope (In/Out), User Stories, NFRs, Risks, and Milestones.",
                    "12 sections + Scope ### sub-sections",
                    msg(PrdMsg::OpenCreateModal(true)),
                ),
                choice_card(
                    "Blank",
                    false,
                    "Start blank",
                    "Starts with the PRD metadata header only so you can pick from the 12-section catalog or add custom List/Description sections.",
                    "Build your own structure",
                    msg(PrdMsg::OpenCreateModal(false)),
                ),
            ]
            .spacing(SP_4)
            .wrap()
            .vertical_spacing(SP_3),
        ]
        .spacing(SP_2)
        .align_x(Alignment::Center)
        .max_width(680.0),
    )
    .center(Length::Fill)
    .padding(SP_6)
    .into()
}

fn prd_row<'a>(t: &Tokens, cards: &[CardView], p: &'a PrdSummary) -> Element<'a, Message> {
    let t = *t;
    let (done, total, _, blocked) = prd_progress_stats(cards, &p.id);
    let mut top = row![
        prd_key_chip(&t, &p.id, Some(p.status)),
        bold(p.title.clone(), TS_MD, t.text),
        prd_status_pill(&t, p.status),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if p.file_missing {
        top = top.push(tag("file missing", t.danger));
    }

    let mut meta = row![].spacing(SP_3).align_y(Alignment::Center);
    if !p.owner.trim().is_empty() {
        meta = meta.push(label(format!("Owner: {}", p.owner), TS_XS, t.text_muted));
    }
    if !p.target_milestone.trim().is_empty() {
        meta = meta.push(label(
            format!("Milestone: {}", p.target_milestone),
            TS_XS,
            t.text_muted,
        ));
    }
    meta = meta.push(label(
        format!("Updated {}", format_clock(Some(&p.updated_at))),
        TS_XS,
        t.text_faint,
    ));

    let pid_status = p.id.clone();
    let status_pick = pick_list(PrdStatus::ALL, Some(p.status), move |s| {
        msg(PrdMsg::SetStatus(pid_status.clone(), s))
    })
    .text_size(TS_XS)
    .padding(Padding::from([3.0, SP_2]))
    .width(Length::Fixed(104.0))
    .style(move |_, s| pick_style(&t, s))
    .menu_style(move |_| menu_style(&t));

    let mut acts = row![
        status_pick,
        btn_sm(
            &t,
            "Edit",
            Btn::Primary,
            Some(msg(PrdMsg::Open(p.id.clone()))),
        ),
        btn_sm(
            &t,
            "Cards",
            Btn::Default,
            Some(msg(PrdMsg::ViewCards(p.id.clone()))),
        ),
        btn_sm(
            &t,
            "Review with AI",
            Btn::Default,
            (!p.file_missing)
                .then(|| Message::PrdAi(crate::prd_ai::PrdAiMsg::ReviewRow(p.id.clone()))),
        ),
    ]
    .spacing(SP_1)
    .align_y(Alignment::Center);

    acts = acts.push(btn_sm(
        &t,
        "Duplicate",
        Btn::Default,
        Some(msg(PrdMsg::Duplicate(p.id.clone()))),
    ));
    if p.status.is_targetable() {
        acts = acts.push(btn_sm(
            &t,
            "Develop",
            Btn::Default,
            Some(msg(PrdMsg::DevelopWithLead(p.id.clone()))),
        ));
    }
    if p.status == PrdStatus::Archived {
        acts = acts.push(btn_sm(
            &t,
            "Restore",
            Btn::Ghost,
            Some(msg(PrdMsg::SetStatus(p.id.clone(), PrdStatus::Active))),
        ));
    } else {
        acts = acts.push(btn_sm(
            &t,
            "Archive",
            Btn::Ghost,
            Some(msg(PrdMsg::SetStatus(p.id.clone(), PrdStatus::Archived))),
        ));
    }
    acts = acts.push(btn_sm(
        &t,
        "Delete",
        Btn::Danger,
        Some(msg(PrdMsg::OpenDeleteModal(p.id.clone()))),
    ));

    let bg = t.bg_surface;
    let border = if p.status == PrdStatus::Active {
        t.border_strong
    } else {
        t.border
    };
    container(
        row![
            column![top.wrap(), meta].spacing(4).width(Length::Fill),
            container(progress_bar(&t, done, total, blocked, 96.0))
                .padding(Padding::from([0.0, SP_3])),
            acts,
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_3, SP_4]))
    .width(Length::Fill)
    .style(move |_| boxed(bg, border, R_LG))
    .into()
}

// ---- Structured Editor ---------------------------------------------------------------------

fn editor_view<'a>(app: &'a App, floor: &'a FloorSnapshot, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = app.t;
    let mut page = column![editor_top_bar(app, ui), hline(&t)].height(Length::Fill);

    // Everything that can come and go sits in one slot, so what follows keeps its focus and
    // scroll offset.
    let mut above = column![];
    if let Some(fid) = app.active_floor_id() {
        let target = crate::undo::DocTarget::Prd(fid);
        if ui.can_undo_rewrite() && app.can_undo_doc(target) {
            above = above.push(
                container(btn_sm(
                    &t,
                    "Undo suggested rewrite",
                    Btn::Default,
                    Some(Message::Undo(crate::undo::UndoMsg::DocUndo(target))),
                ))
                .padding(Padding::from([SP_2, SP_4])),
            );
        }
    }
    if ui.confirm_back {
        above = above.push(
            container(callout(
                &t,
                CalloutKind::Warn,
                "!",
                row![
                    label(
                        "You have unsaved changes in this PRD. Discard them and return to the list?",
                        TS_SM,
                        t.text
                    ),
                    grow(),
                    btn_sm(
                        &t,
                        "Keep editing",
                        Btn::Default,
                        Some(msg(PrdMsg::CancelDiscardBack)),
                    ),
                    btn_sm(
                        &t,
                        "Discard & leave",
                        Btn::Danger,
                        Some(msg(PrdMsg::ConfirmDiscardBack)),
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            ))
            .padding(Padding::from([SP_2, SP_4])),
        );
    }

    if ui.extended.duplicate.is_some() && ui.is_dirty() {
        above = above.push(
            row![
                label("Duplicate this PRD", TS_SM, t.text),
                btn_sm(
                    &t,
                    "Save & duplicate",
                    Btn::Primary,
                    ui.can_save().then_some(msg(PrdMsg::DuplicateAfterSave))
                ),
                btn_sm(
                    &t,
                    "Duplicate saved version",
                    Btn::Default,
                    Some(msg(PrdMsg::DuplicateSaved))
                ),
                btn_sm(
                    &t,
                    "Cancel",
                    Btn::Default,
                    Some(msg(PrdMsg::CancelDuplicate))
                ),
            ]
            .spacing(SP_2)
            .wrap(),
        );
    }
    if let Some(inventory) = ui
        .extended
        .inventory
        .as_ref()
        .filter(|i| ui.open_id.as_ref() == Some(&i.id))
    {
        let mut gallery = column![row![
            label("Reference images", TS_SM, t.text),
            btn_sm(&t, "Import", Btn::Default, Some(msg(PrdMsg::PickImages))),
            btn_sm(
                &t,
                "Refresh",
                Btn::Default,
                Some(msg(PrdMsg::RefreshAssets))
            )
        ]
        .spacing(SP_2)];
        let total = inventory
            .assets
            .iter()
            .map(|asset| asset.bytes)
            .sum::<u64>();
        gallery = gallery.push(label(format!("{} images ? {:.1} MB of 100 MB ? 25 MB per image ? Drop here or paste into an editor", inventory.assets.len(), total as f64 / 1_000_000.0), TS_XS, t.text_muted));
        for asset in &inventory.assets {
            let thumbnail: Element<'a, Message> = match ui.extended.thumbnails.get(&asset.key) {
                Some(handle) => iced::widget::image(handle.clone())
                    .width(Length::Fixed(36.0))
                    .height(Length::Fixed(36.0))
                    .into(),
                None => label("Image", TS_XS, t.text_faint).into(),
            };
            gallery = gallery.push(
                row![
                    thumbnail,
                    label(asset.alt.clone(), TS_SM, t.text),
                    btn_sm(
                        &t,
                        "Open",
                        Btn::Default,
                        Some(msg(PrdMsg::OpenImage(asset.key.clone())))
                    ),
                    btn_sm(
                        &t,
                        "Copy Markdown",
                        Btn::Default,
                        Some(msg(PrdMsg::CopyImage(asset.key.clone())))
                    ),
                    btn_sm(
                        &t,
                        "Rename alt",
                        Btn::Default,
                        Some(msg(PrdMsg::RenameImage(
                            asset.key.clone(),
                            asset.alt.clone()
                        )))
                    ),
                    btn_sm(
                        &t,
                        "Delete",
                        Btn::Danger,
                        Some(msg(PrdMsg::DeleteImage(asset.key.clone())))
                    ),
                    btn_sm(
                        &t,
                        "Insert",
                        Btn::Default,
                        (matches!(
                            ui.selected_section().map(|s| &s.body),
                            Some(SectionBody::Description { .. })
                        ) || ui.list_focus.is_some())
                        .then_some(msg(PrdMsg::InsertImage(asset.key.clone())))
                    )
                ]
                .spacing(SP_2)
                .wrap(),
            );
        }
        if let Some((key, alt)) = &ui.extended.rename_image {
            let key = key.clone();
            gallery = gallery.push(row![
                undo_input(
                    UndoKey::new(
                        "prd.alt",
                        app.undo_scope(&format!("{}{key}", doc_scope_rest(ui)))
                    ),
                    "Alt text",
                    alt,
                    {
                        let key = key.clone();
                        move |alt| msg(PrdMsg::RenameImage(key.clone(), alt))
                    },
                ),
                btn_sm(
                    &t,
                    "Save alt",
                    Btn::Primary,
                    Some(msg(PrdMsg::CommitImageAlt))
                )
            ]);
        }
        if let Some(key) = &ui.extended.delete_image {
            let count = ui
                .rendered_preview()
                .matches(&format!("assets/{}/{key}", inventory.id))
                .count();
            gallery = gallery.push(
                row![
                    label(
                        format!("Delete image? {count} references in the draft may break."),
                        TS_SM,
                        t.danger
                    ),
                    btn_sm(
                        &t,
                        "Delete image",
                        Btn::Danger,
                        Some(msg(PrdMsg::ConfirmDeleteImage))
                    ),
                    btn_sm(
                        &t,
                        "Cancel",
                        Btn::Default,
                        Some(msg(PrdMsg::CancelDeleteImage))
                    )
                ]
                .wrap(),
            );
        }
        above = above.push(scrollable(gallery).height(Length::Fixed(130.0)));
    } else {
        above = above.push(
            row![
                label("Reference images", TS_SM, t.text),
                btn_sm(
                    &t,
                    "Refresh",
                    Btn::Default,
                    Some(msg(PrdMsg::RefreshAssets))
                ),
                btn_sm(&t, "Import", Btn::Default, Some(msg(PrdMsg::PickImages))),
            ]
            .spacing(SP_2),
        );
    }
    if let Some(handle) = &ui.extended.image {
        above = above.push(column![
            btn_sm(
                &t,
                "Close image",
                Btn::Default,
                Some(msg(PrdMsg::CloseImage))
            ),
            iced::widget::image(handle.clone()).height(Length::Fixed(240.0))
        ]);
    }
    if let Some(conflict) = &ui.conflict {
        above = above.push(conflict_banner(&t, conflict));
    }
    if let Some(err) = &ui.save_error {
        above = above.push(save_error_banner(&t, err));
    }

    page = page.push(above);

    page = page
        .push(metadata_bar(
            &t,
            &doc_scope(app, ui),
            &floor.board.cards,
            ui,
        ))
        .push(hline(&t));

    let body: Element<'a, Message> = if ui.compare_open {
        if let Some(conflict) = &ui.conflict {
            compare_view(&t, ui, conflict)
        } else {
            editor_split(&t, &doc_scope(app, ui), ui)
        }
    } else if ui.mode == EditorMode::Preview {
        preview_pane(&t, ui)
    } else {
        editor_split(&t, &doc_scope(app, ui), ui)
    };

    page = page.push(container(body).width(Length::Fill).height(Length::Fill));

    if let Some(toast) = &ui.toast {
        page = page.push(toast_bar(&t, toast));
    }
    if let Some(copy) = &ui.extended.copied_id {
        page = page.push(row![
            label(format!("Duplicate {copy}"), TS_SM, t.text),
            btn_sm(
                &t,
                "Open copy",
                Btn::Default,
                (!ui.is_dirty()).then_some(msg(PrdMsg::Open(copy.clone())))
            )
        ]);
    }
    page = page.push(hline(&t)).push(editor_footer(&t, ui));
    page.into()
}

fn editor_top_bar<'a>(app: &'a App, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = app.t;
    let id_str = ui.open_id.as_deref().unwrap_or("PRD");
    let mut left = row![
        btn_sm(
            &t,
            "← All PRDs",
            Btn::Default,
            Some(msg(PrdMsg::BackToList)),
        ),
        prd_key_chip(&t, id_str, Some(ui.status_draft)),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    if let Some(doc) = &ui.doc {
        let dc = ui.dirty_section_count();
        if ui.is_dirty() {
            left = left.push(tag(
                if dc > 0 {
                    format!("{dc} section{} edited", if dc == 1 { "" } else { "s" })
                } else {
                    "unsaved".to_owned()
                },
                t.accent,
            ));
        } else {
            left = left.push(label(doc.eol.label(), TS_XS, t.text_faint));
        }
    }

    let mode_toggle = segmented(
        &t,
        vec![
            ("Edit".to_owned(), EditorMode::Edit),
            ("Preview".to_owned(), EditorMode::Preview),
        ],
        ui.mode,
        |m| msg(PrdMsg::SetMode(m)),
    );

    let save_label = if ui.saving { "Saving…" } else { "Save" };
    let right = row![
        btn_sm(
            &t,
            "Review with AI",
            Btn::Default,
            (ui.open_id.is_some() && ui.hash.is_some())
                .then(|| Message::PrdAi(crate::prd_ai::PrdAiMsg::ReviewAsk)),
        ),
        btn_sm(
            &t,
            "Save as template",
            Btn::Default,
            Some(msg(PrdMsg::TemplateFromPrd))
        ),
        btn_sm(
            &t,
            "Duplicate",
            Btn::Default,
            ui.open_id.clone().map(|id| msg(PrdMsg::Duplicate(id)))
        ),
        mode_toggle,
        btn_sm(
            &t,
            "Open in editor",
            Btn::Ghost,
            ui.path.is_some().then_some(msg(PrdMsg::OpenExternal)),
        ),
        btn_sm(&t, "Reload", Btn::Default, Some(msg(PrdMsg::Reload))),
        btn(
            &t,
            save_label,
            Btn::Primary,
            ui.can_save().then_some(msg(PrdMsg::Save)),
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let bar = row![left, grow(), right]
        .spacing(SP_3)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(SP_1);
    // The review keeps running after Close: this PRD's own job stays in the toolbar (plan 1.10).
    let job = app
        .active_floor_id()
        .zip(ui.open_id.as_deref())
        .and_then(|(f, id)| app.prd_review_job(f, id))
        .filter(|j| !j.phase.is_final());
    let mut strip = column![];
    if let Some(j) = job {
        strip = strip.push(
            row![
                crate::screens::ai_job::strip(
                    app,
                    j,
                    crate::screens::ai_job::StripActions {
                        compact: true,
                        ..Default::default()
                    },
                ),
                btn_sm(
                    &t,
                    "Show",
                    Btn::Default,
                    Some(Message::PrdAi(crate::prd_ai::PrdAiMsg::ReviewShow)),
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        );
    }

    container(column![bar, strip].spacing(SP_1))
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| fill(t.bg_surface))
        .into()
}

fn metadata_bar<'a>(
    t: &Tokens,
    sc: &str,
    cards: &[CardView],
    ui: &'a PrdUi,
) -> Element<'a, Message> {
    let t = *t;
    let id = ui.open_id.as_deref().unwrap_or("");
    let (done, total, _, _) = prd_progress_stats(cards, id);
    let cards_btn = btn_sm(
        &t,
        format!("{done}/{total} cards done · View on Board"),
        Btn::Default,
        (!id.is_empty()).then(|| msg(PrdMsg::ViewCards(id.to_owned()))),
    );

    let r = row![
        row![
            label("Title", TS_XS, t.text_faint),
            undo_input(
                UndoKey::new("prd.title", sc),
                "PRD title",
                &ui.title_draft,
                |s| msg(PrdMsg::MetaTitle(s)),
            )
            .size(TS_SM)
            .width(Length::FillPortion(2))
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| input_style(&t, s, ui.title_draft.trim().is_empty())),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(2)),
        row![
            label("Status", TS_XS, t.text_faint),
            pick_list(PrdStatus::ALL, Some(ui.status_draft), |s| msg(
                PrdMsg::MetaStatus(s)
            ))
            .text_size(TS_SM)
            .padding(Padding::from([4.0, SP_2]))
            .width(Length::Fixed(104.0))
            .style(move |_, s| pick_style(&t, s))
            .menu_style(move |_| menu_style(&t)),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center),
        row![
            label("Owner", TS_XS, t.text_faint),
            undo_input(
                UndoKey::new("prd.owner", sc),
                "lead",
                &ui.owner_draft,
                |s| msg(PrdMsg::MetaOwner(s)),
            )
            .size(TS_SM)
            .width(Length::Fixed(110.0))
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| input_style(&t, s, false)),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center),
        row![
            label("Milestone", TS_XS, t.text_faint),
            undo_input(
                UndoKey::new("prd.milestone", sc),
                "M26",
                &ui.milestone_draft,
                |s| msg(PrdMsg::MetaMilestone(s)),
            )
            .size(TS_SM)
            .width(Length::Fixed(110.0))
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| input_style(&t, s, false)),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center),
        cards_btn,
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(SP_2);

    container(r)
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| fill(t.bg_raised))
        .into()
}

/// The undo scope of the open PRD's own text boxes: it ends when that PRD is closed.
fn doc_scope(app: &App, ui: &PrdUi) -> String {
    app.undo_scope(&doc_scope_rest(ui))
}

fn doc_scope_rest(ui: &PrdUi) -> String {
    format!("prd:{}/", ui.open_id.as_deref().unwrap_or("-"))
}

fn editor_split<'a>(t: &Tokens, sc: &str, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = *t;
    let Some(doc) = &ui.doc else {
        return container(label("No PRD document loaded.", TS_SM, t.text_faint))
            .center(Length::Fill)
            .into();
    };
    row![
        section_nav(&t, sc, ui, doc),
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
    sc: &str,
    ui: &'a PrdUi,
    doc: &'a WorkflowDoc,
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
        let is_header = sec.level == 0 || (idx == 0 && sec.level == 1);
        let is_sub = sec.level == 3;
        let display_name = if sec.level == 0 {
            "Intro".to_owned()
        } else if sec.level == 1 {
            format!(
                "# {}",
                if sec.title.is_empty() {
                    "Header"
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

        let kind_tag: Element<'a, Message> = if is_header {
            tag("# Meta", t.text_faint)
        } else if is_sub {
            tag("###", t.accent)
        } else {
            match &sec.body {
                SectionBody::List { style, .. } => {
                    tag(if style.is_numbered() { "1." } else { "•" }, t.text_faint)
                }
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
                ellipsize(&display_name, if is_sub { 15 } else { 19 }),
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
            .padding(Padding::from([5.0, SP_2]))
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
            .on_press(msg(PrdMsg::SelectSection(sec.id.clone())));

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
                        .then_some(msg(PrdMsg::MoveSectionUp(idx))),
                ))
                .push(btn_sm(
                    &t,
                    "↓",
                    Btn::Ghost,
                    can_move_section_down(&doc.sections, idx, min_movable)
                        .then_some(msg(PrdMsg::MoveSectionDown(idx))),
                ))
                .push(btn_sm(
                    &t,
                    "×",
                    Btn::Ghost,
                    Some(msg(PrdMsg::RemoveSection(idx))),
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
                can_add_sub.then_some(msg(PrdMsg::AddSubSection)),
            ),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_3]))
    .style(move |_| fill(t.bg_surface));

    let mut bottom_box = column![row![
        btn_sm(
            &t,
            "+ Recommended section",
            if ui.catalog_open {
                Btn::Selected
            } else {
                Btn::Default
            },
            Some(msg(PrdMsg::ToggleCatalog)),
        ),
        btn_sm(
            &t,
            "+ Custom section",
            if ui.custom_open {
                Btn::Selected
            } else {
                Btn::Default
            },
            Some(msg(PrdMsg::ToggleCustomForm)),
        ),
    ]
    .spacing(SP_1)
    .wrap(),]
    .spacing(SP_2)
    .padding(Padding::from([SP_2, SP_2]))
    .width(Length::Fill);

    if ui.catalog_open {
        bottom_box = bottom_box.push(catalog_picker(&t, ui));
    }
    if ui.custom_open {
        bottom_box = bottom_box.push(custom_section_form(&t, sc, ui));
    }

    container(column![
        head,
        hline(&t),
        scrollable(list).height(Length::Fill).width(Length::Fill),
        hline(&t),
        container(bottom_box)
            .width(Length::Fill)
            .style(move |_| fill(t.bg_surface)),
    ])
    .width(Length::Fixed(316.0))
    .height(Length::Fill)
    .style(move |_| fill(t.bg_app))
    .into()
}

fn catalog_picker<'a>(t: &Tokens, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = *t;
    let items = prd_catalog_items();
    let mut col = column![
        row![
            bold("Recommended PRD Sections (12)", TS_XS, t.text),
            grow(),
            btn_sm(&t, "✕", Btn::Ghost, Some(msg(PrdMsg::ToggleCatalog))),
        ]
        .align_y(Alignment::Center),
        hline(&t),
    ]
    .spacing(3);

    for item in items {
        let added = ui.has_catalog_section(item.title);
        let key = item.key.to_owned();
        col = col.push(
            button(
                row![
                    container(
                        label(
                            if added { "✓" } else { "+" },
                            TS_XS,
                            if added { t.ok } else { t.accent }
                        )
                        .font(UI_BOLD)
                    )
                    .width(Length::Fixed(18.0))
                    .center_x(Length::Fixed(18.0)),
                    column![
                        row![
                            label(item.title, TS_XS, t.text).font(UI_BOLD),
                            grow(),
                            tag(if item.is_list { "List" } else { "Desc" }, t.text_faint),
                        ]
                        .spacing(SP_1)
                        .align_y(Alignment::Center),
                        label(item.summary, 10.0, t.text_muted),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                ]
                .spacing(SP_1)
                .align_y(Alignment::Start),
            )
            .width(Length::Fill)
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| {
                let mut st = button_style(&t, if added { Btn::Default } else { Btn::Row }, s);
                st.border.width = 0.0;
                st
            })
            .on_press(msg(PrdMsg::AddCatalogSection(key))),
        );
    }

    container(scrollable(col).height(Length::Fixed(240.0)))
        .padding(SP_2)
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_MD))
        .into()
}

fn custom_section_form<'a>(t: &Tokens, sc: &str, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = *t;
    container(
        column![
            row![
                bold("Add custom section", TS_XS, t.text),
                grow(),
                btn_sm(&t, "✕", Btn::Ghost, Some(msg(PrdMsg::ToggleCustomForm))),
            ]
            .align_y(Alignment::Center),
            undo_input(
                UndoKey::new("prd.custom_title", sc),
                "Section title…",
                &ui.custom_title,
                |s| msg(PrdMsg::CustomTitle(s)),
            )
            .on_submit(msg(PrdMsg::AddCustomSection))
            .size(TS_SM)
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| input_style(&t, s, false)),
            row![
                segmented(
                    &t,
                    vec![("List".to_owned(), true), ("Description".to_owned(), false)],
                    ui.custom_as_list,
                    |b| msg(PrdMsg::CustomKind(b)),
                ),
                grow(),
                btn_sm(&t, "Add", Btn::Primary, Some(msg(PrdMsg::AddCustomSection))),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        ]
        .spacing(SP_2),
    )
    .padding(SP_2)
    .width(Length::Fill)
    .style(move |_| boxed(t.bg_raised, t.accent, R_MD))
    .into()
}

fn section_editor<'a>(
    t: &Tokens,
    sc: &str,
    ui: &'a PrdUi,
    doc: &'a WorkflowDoc,
) -> Element<'a, Message> {
    let t = *t;
    let Some(sec) = ui.selected_section().or_else(|| doc.sections.first()) else {
        return container(empty_state(
            &t,
            "No sections yet",
            "Add a section from the 12-item Recommended catalog or create a Custom section.",
            Some(("+ Recommended section", msg(PrdMsg::ToggleCatalog))),
        ))
        .center(Length::Fill)
        .into();
    };

    let mut body = column![].spacing(SP_4).padding(SP_5).width(Length::Fill);

    if sec.level == 0 {
        body = body.push(bold("Intro preamble (before first heading)", TS_MD, t.text));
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
                    UndoKey::new("prd.section_title", format!("{sc}{}", sec.id)),
                    "e.g. In Scope (MVP)",
                    &sec.title,
                    |s| msg(PrdMsg::SectionTitle(s)),
                )
                .size(TS_MD)
                .padding(Padding::from([6.0, SP_3]))
                .style(move |_, s| input_style(&t, s, false)),
            );
        body = body.push(
            row![title_col, tag("### Description", t.accent)]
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
            .on_press_maybe(
                (can_list && cur_kind != ContentKind::List)
                    .then_some(msg(PrdMsg::SetContentKind(ContentKind::List))),
            );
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
        let desc_btn = button(vcenter(label("Description", TS_SM, t.text)))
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
            .on_press_maybe(
                (cur_kind != ContentKind::Description)
                    .then_some(msg(PrdMsg::SetContentKind(ContentKind::Description))),
            );

        let mut header_row = row![column![
            label(
                if sec.level == 1 {
                    "Document Header (# ...)"
                } else {
                    "Section title (## ...)"
                },
                TS_XS,
                t.text_muted
            ),
            undo_input(
                UndoKey::new("prd.section_title", format!("{sc}{}", sec.id)),
                "Section heading",
                &sec.title,
                |s| msg(PrdMsg::SectionTitle(s)),
            )
            .size(TS_MD)
            .padding(Padding::from([6.0, SP_3]))
            .style(move |_, s| input_style(&t, s, false)),
        ]
        .spacing(4)
        .width(Length::Fill)]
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
                    "{ph_count} placeholder{} in <angle brackets> — replace with your PRD details.",
                    if ph_count == 1 { "" } else { "s" }
                ),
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
                    msg(PrdMsg::SetListStyle(target))
                },
            );
            body = body.push(
                row![bold("Items", TS_SM, t.text), grow(), style_toggle,]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
            );
            let mut rows_col = column![].spacing(SP_2);
            for (idx, item) in items.iter().enumerate() {
                let ph = has_placeholder(item);
                let item_key = UndoKey::new("prd.list_item", format!("{sc}{}/{idx}", sec.id));
                rows_col = rows_col.push(
                    row![
                        container(mono(active_style.marker(idx), TS_SM, t.text_faint))
                            .width(Length::Fixed(26.0))
                            .align_x(iced::alignment::Horizontal::Right),
                        text_editor(&ui.list_editors[idx]) // undo-wired: undo_on_action + undo_key_binding below
                            .id(iced::widget::Id::from(item_key.id()))
                            .on_action(undo_on_action(
                                &item_key,
                                &ui.list_editors[idx],
                                move |action| msg(PrdMsg::ListAction(idx, action)),
                            ))
                            .key_binding(move |kp| {
                                if let Some(b) =
                                    undo_key_binding(&item_key, &ui.list_editors[idx], &kp)
                                {
                                    Some(b)
                                } else if kp.modifiers.command()
                                    && matches!(
                                        kp.key.as_ref(),
                                        iced::keyboard::Key::Character("v")
                                    )
                                    && crate::attach::clipboard_has_image()
                                {
                                    Some(text_editor::Binding::Custom(msg(PrdMsg::PasteImage)))
                                } else if matches!(
                                    kp.key.as_ref(),
                                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter)
                                ) {
                                    None
                                } else {
                                    text_editor::Binding::from_key_press(kp)
                                }
                            })
                            .size(TS_SM)
                            .height(Length::Fixed(34.0))
                            .padding(Padding::from([5.0, SP_3]))
                            .style(move |_, s| editor_style(&t, s, ph)),
                        btn_sm(
                            &t,
                            "↑",
                            Btn::Ghost,
                            (idx > 0).then_some(msg(PrdMsg::ListItemMoveUp(idx))),
                        ),
                        btn_sm(
                            &t,
                            "↓",
                            Btn::Ghost,
                            (idx + 1 < items.len()).then_some(msg(PrdMsg::ListItemMoveDown(idx))),
                        ),
                        btn_sm(&t, "×", Btn::Ghost, Some(msg(PrdMsg::ListItemRemove(idx)))),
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
                Some(msg(PrdMsg::ListItemAdd)),
            ));
        }
        SectionBody::Description { text, .. } => {
            let ph = has_placeholder(text);
            let desc_key = UndoKey::new("prd.desc", format!("{sc}{}", sec.id));
            body =
                body.push(
                    column![
                    row![
                        label("Description (Markdown, kept verbatim)", TS_SM, t.text_muted),
                        grow(),
                        mono("Cascadia Mono", TS_XS, t.text_faint),
                    ]
                    .align_y(Alignment::Center),
                    text_editor(&ui.desc_editor) // undo-wired: undo_on_action + undo_key_binding below
                        .id(iced::widget::Id::from(desc_key.id()))
                        .key_binding({
                            let desc_key = desc_key.clone();
                            move |kp| {
                            if let Some(b) = undo_key_binding(&desc_key, &ui.desc_editor, &kp) {
                                Some(b)
                            } else if kp.modifiers.command()
                                && matches!(kp.key.as_ref(), iced::keyboard::Key::Character("v"))
                                && crate::attach::clipboard_has_image()
                            {
                                Some(text_editor::Binding::Custom(msg(PrdMsg::PasteImage)))
                            } else {
                                text_editor::Binding::from_key_press(kp)
                            }
                            }
                        })
                        .placeholder(
                            "Write Markdown requirements, tables, code fences, or nested lists…"
                        )
                        .on_action(undo_on_action(&desc_key, &ui.desc_editor, |a| {
                            msg(PrdMsg::DescAction(a))
                        }))
                        .font(MONO)
                        .size(TS_SM)
                        .height(Length::Fixed(280.0))
                        .style(move |_, s| editor_style(&t, s, ph)),
                    label(
                        "Untouched sections stay byte-for-byte identical on save.",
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

fn preview_pane<'a>(t: &Tokens, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = *t;
    let rendered = ui.rendered_preview();
    let line_count = rendered.lines().count();
    let eol = ui.doc.as_ref().map_or("LF", |d| d.eol.label());

    let rendered_doc = container(
        scrollable(
            container(md::prd_view(&t, &rendered, ui))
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
            container(scrollable(mono(rendered, TS_XS, t.term_fg)).height(Length::Fill))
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

fn conflict_banner<'a>(t: &Tokens, conflict: &'a PrdConflict) -> Element<'a, Message> {
    let t = *t;
    let when = format_clock(conflict.disk_modified.as_deref());
    container(callout(
        &t,
        CalloutKind::Danger,
        "!",
        row![
            label(
                format!(
                    "{}.md changed on disk at {when}. Saving is paused.",
                    conflict.id
                ),
                TS_SM,
                t.text
            ),
            grow(),
            btn_sm(
                &t,
                "Reload (lose edits)",
                Btn::Default,
                Some(msg(PrdMsg::Reload)),
            ),
            btn_sm(
                &t,
                "Compare",
                Btn::Default,
                Some(msg(PrdMsg::ToggleCompare)),
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    ))
    .padding(Padding::from([SP_2, SP_4]))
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

fn compare_view<'a>(t: &Tokens, ui: &'a PrdUi, conflict: &'a PrdConflict) -> Element<'a, Message> {
    let t = *t;
    let mine = ui.rendered_preview();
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
                Some(msg(PrdMsg::Reload))
            ),
            btn_sm(
                &t,
                "Close compare",
                Btn::Ghost,
                Some(msg(PrdMsg::ToggleCompare))
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
        row![
            tag(format!("Disk: sha256 {disk_sha}"), t.danger),
            tag(format!("Mine: sha256 {mine_sha}"), t.accent),
        ]
        .spacing(SP_2),
        scrollable(diff_hunks_view(&t, &hunks))
            .height(Length::Fill)
            .width(Length::Fill),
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

fn refused_view<'a>(
    t: &Tokens,
    id: &'a str,
    path: &'a std::path::Path,
    reason: &'a str,
) -> Element<'a, Message> {
    let t = *t;
    container(
        container(
            column![
                row![
                    label("⚠", TS_LG, t.danger).font(UI_BOLD),
                    bold(format!("Cannot open {id} in the PRD editor"), TS_LG, t.text),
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
                row![
                    btn(
                        &t,
                        "← All PRDs",
                        Btn::Default,
                        Some(msg(PrdMsg::BackToList))
                    ),
                    grow(),
                    btn(
                        &t,
                        "Open in editor ↗",
                        Btn::Primary,
                        Some(msg(PrdMsg::OpenExternal))
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            ]
            .spacing(SP_3),
        )
        .padding(SP_5)
        .max_width(560.0)
        .style(move |_| boxed(t.bg_surface, t.danger, R_LG)),
    )
    .center(Length::Fill)
    .padding(SP_6)
    .into()
}

fn save_error_banner<'a>(t: &Tokens, err: &'a str) -> Element<'a, Message> {
    let t = *t;
    container(callout(
        &t,
        CalloutKind::Danger,
        "!",
        row![
            label(err.to_owned(), TS_SM, t.text),
            grow(),
            btn_sm(
                &t,
                "Dismiss",
                Btn::Ghost,
                Some(msg(PrdMsg::DismissSaveError))
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    ))
    .padding(Padding::from([SP_2, SP_4]))
    .into()
}

fn toast_bar<'a>(t: &Tokens, text_: &'a str) -> Element<'a, Message> {
    let t = *t;
    container(
        row![
            label("✓", TS_SM, t.ok).font(UI_BOLD),
            label(text_.to_owned(), TS_SM, t.text),
            grow(),
            btn_sm(&t, "✕", Btn::Ghost, Some(msg(PrdMsg::DismissToast))),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_4]))
    .width(Length::Fill)
    .style(move |_| boxed(t.state_active_weak, t.ok, 0.0))
    .into()
}

fn editor_footer<'a>(t: &Tokens, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = *t;
    let kept = ui.kept_exact_count();
    let ph_total = ui.doc.as_ref().map_or(0, count_doc_placeholders);
    let mut r = row![label(
        if kept > 0 {
            format!(
                "{kept} unedited section{} kept byte-for-byte",
                if kept == 1 { "" } else { "s" }
            )
        } else {
            "Changes save atomically via engine".to_owned()
        },
        TS_XS,
        t.text_muted
    )]
    .spacing(SP_3)
    .align_y(Alignment::Center);
    if ph_total > 0 {
        r = r.push(label(
            format!("· {ph_total} <placeholder> remaining"),
            TS_XS,
            t.warn,
        ));
    }
    r = r.push(grow()).push(label(
        if ui.is_dirty() {
            "Unsaved changes"
        } else {
            "All changes saved"
        },
        TS_XS,
        if ui.is_dirty() {
            t.accent
        } else {
            t.text_faint
        },
    ));
    container(r)
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| fill(t.bg_surface))
        .into()
}

// ---- Modals --------------------------------------------------------------------------------

pub fn create_modal<'a>(app: &'a App, state: &'a PrdCreateState) -> Element<'a, Message> {
    let t = app.t;
    let title_bad = state.show_errors && state.title.trim().is_empty();
    let mode_toggle = segmented(
        &t,
        vec![
            ("Built-in template (12 sections)".to_owned(), true),
            ("Blank PRD".to_owned(), false),
        ],
        state.from_template,
        |b| msg(PrdMsg::CreateMode(b)),
    );

    let mut body = column![
        row![
            bold("New PRD", TS_LG, t.text),
            grow(),
            label("Stored in .agentmonitor\\prds\\", TS_XS, t.text_faint),
        ]
        .align_y(Alignment::Center),
        column![
            label("Starting structure", TS_SM, t.text_muted),
            mode_toggle,
            label(
                if state.from_template {
                    "Pre-fills all 12 best-practice sections (including Scope In/Out sub-sections)."
                } else {
                    "Starts with the header only — add from the 12-section catalog or custom sections."
                },
                TS_XS,
                t.text_faint
            ),
        ]
        .spacing(SP_1),
        column![
            label("Title", TS_SM, t.text_muted),
            undo_input(
                UndoKey::new("prd.create.title", app.undo_scope("")),
                "e.g. User Authentication & SSO",
                &state.title,
                |s| msg(PrdMsg::CreateTitle(s)),
            )
                .on_submit(msg(PrdMsg::CreateSubmit))
                .size(TS_MD)
                .padding(Padding::from([6.0, SP_3]))
                .style(move |_, s| input_style(&t, s, title_bad)),
        ]
        .spacing(SP_1),
        row![
            column![
                label("Owner (optional)", TS_SM, t.text_muted),
                undo_input(
                    UndoKey::new("prd.create.owner", app.undo_scope("")),
                    "lead",
                    &state.owner,
                    |s| msg(PrdMsg::CreateOwner(s)),
                )
                    .size(TS_MD)
                    .padding(Padding::from([6.0, SP_3]))
                    .style(move |_, s| input_style(&t, s, false)),
            ]
            .spacing(SP_1)
            .width(Length::Fill),
            column![
                label("Target Milestone (optional)", TS_SM, t.text_muted),
                undo_input(
                    UndoKey::new("prd.create.milestone", app.undo_scope("")),
                    "M26",
                    &state.target_milestone,
                    |s| msg(PrdMsg::CreateMilestone(s)),
                )
                    .size(TS_MD)
                    .padding(Padding::from([6.0, SP_3]))
                    .style(move |_, s| input_style(&t, s, false)),
            ]
            .spacing(SP_1)
            .width(Length::Fill),
        ]
        .spacing(SP_3),
    ]
    .spacing(SP_3);

    if let Some(ui) = app.prd_ui_active() {
        body = body.push(label("Custom templates", TS_SM, t.text_muted));
        if ui.extended.templates.is_empty() {
            body = body.push(label("No saved templates available", TS_XS, t.text_faint));
        }
        for entry in &ui.extended.templates {
            body = body.push(btn_sm(
                &t,
                format!("{} ({} sections)", entry.name, entry.section_count),
                Btn::Default,
                Some(msg(PrdMsg::CreateCustom(entry.id.clone()))),
            ));
        }
    }
    if let Some(custom) = &state.custom {
        body = body.push(label(
            format!("Custom template: {}", custom.entry.name),
            TS_SM,
            t.text,
        ));
        body = body.push(
            scrollable(label(custom.text.clone(), TS_SM, t.text)).height(Length::Fixed(140.0)),
        );
    }
    if let Some(error) = &state.error {
        body = body.push(label(error.clone(), TS_SM, t.danger));
    }
    if title_bad {
        body = body.push(label("A PRD needs a title.", TS_SM, t.danger));
    }

    body = body.push(
        row![
            grow(),
            btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
            btn(
                &t,
                "Create PRD",
                Btn::Primary,
                (!state.pending_custom
                    && !app
                        .prd_ui_active()
                        .is_some_and(|u| u.extended.loading_custom))
                .then_some(msg(PrdMsg::CreateSubmit)),
            ),
        ]
        .spacing(SP_2),
    );

    container(body)
        .padding(SP_5)
        .width(Length::Fixed(W_DIALOG))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
        .into()
}

pub fn delete_modal<'a>(app: &'a App, state: &'a PrdDeleteState) -> Element<'a, Message> {
    let t = app.t;
    let warn_text = if state.linked_cards > 0 {
        format!(
            "{} card{} on the Board {} linked to {}. Deleting removes {}.md and clears their PRD link. Archive instead to keep card history.",
            state.linked_cards,
            if state.linked_cards == 1 { "" } else { "s" },
            if state.linked_cards == 1 { "is" } else { "are" },
            state.id,
            state.id,
        )
    } else {
        format!(
            "Deleting removes {}.md and resets any composer preference referencing it. Archive instead to keep it for reference.",
            state.id
        )
    };

    let status = app
        .floor
        .as_ref()
        .and_then(|f| f.prds.find(&state.id))
        .map(|p| p.status);
    let body = column![
        row![
            bold(format!("Delete {}?", state.id), TS_LG, t.text),
            grow(),
            prd_key_chip(&t, &state.id, status),
        ]
        .align_y(Alignment::Center),
        label(state.title.clone(), TS_MD, t.text_muted),
        callout(&t, CalloutKind::Warn, "!", label(warn_text, TS_SM, t.text)),
        row![
            btn(
                &t,
                "Archive instead",
                Btn::Default,
                Some(msg(PrdMsg::DeleteArchiveInstead(state.id.clone()))),
            ),
            grow(),
            btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
            btn(
                &t,
                "Delete PRD",
                Btn::Danger,
                Some(msg(PrdMsg::DeleteConfirm(state.id.clone()))),
            ),
        ]
        .spacing(SP_2),
    ]
    .spacing(SP_3);

    container(body)
        .padding(SP_5)
        .width(Length::Fixed(W_DIALOG))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
        .into()
}
