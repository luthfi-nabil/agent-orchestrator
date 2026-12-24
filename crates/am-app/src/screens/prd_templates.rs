//! Manage templates page (M27 F4; mockup `design/prd-templates-m27.html`; plan-m27.md section 2).
//! Moved out of `screens/prd.rs`. A header row with **Delete template** sits at the top of an
//! opened custom template; subsections (`###`) show indented under their `##` parent; the
//! built-in template opens read-only without Delete.
//!
//! Boundary: imports only `crate::app`, `crate::prd`, `crate::theme`, `crate::ui`, `crate::workflow`.

use iced::widget::{column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::prd::{ExtendedPrdUi, PrdMsg, PrdUi};
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;
use crate::workflow::{can_move_section_down, can_move_section_up, section_subtree_range};

fn msg(m: PrdMsg) -> Message {
    Message::Prd(m)
}

/// The part of the undo scope that names the template in the builder.
pub fn template_scope(ext: &ExtendedPrdUi) -> String {
    format!("tpl{}/", ext.template_serial)
}

/// "5 sections · 7 subsections".
pub fn counts_text(section_count: usize, subsection_count: usize) -> String {
    let sub = subsection_count.min(section_count);
    format!(
        "{} section{} · {sub} subsection{}",
        section_count - sub,
        if section_count - sub == 1 { "" } else { "s" },
        if sub == 1 { "" } else { "s" },
    )
}

pub fn view<'a>(app: &'a App, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = app.t;
    let ext = &ui.extended;
    let header = row![
        page_title(&t, "Manage templates"),
        grow(),
        btn_sm(
            &t,
            "New template",
            Btn::Primary,
            Some(msg(PrdMsg::TemplateNew))
        ),
        btn_sm(
            &t,
            "Refresh",
            Btn::Default,
            Some(msg(PrdMsg::ManageTemplates))
        ),
        btn_sm(&t, "Close", Btn::Default, Some(msg(PrdMsg::TemplateClose))),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    // ---- left: the list ----
    let outline = crate::prd::builtin_template_outline();
    let builtin_subs = outline.iter().filter(|(l, _)| *l >= 3).count();
    let mut list = column![entry_card(
        &t,
        "Built-in",
        counts_text(outline.len(), builtin_subs),
        true,
        ext.template_builtin,
        "View",
        msg(PrdMsg::TemplateOpenBuiltin),
    )]
    .spacing(SP_2);
    for e in &ext.templates {
        let selected = ext
            .template
            .as_ref()
            .is_some_and(|c| c.entry.id == e.id && !ext.template_builtin);
        list = list.push(entry_card(
            &t,
            &e.name,
            counts_text(e.section_count, e.subsection_count),
            false,
            selected,
            "Open",
            msg(PrdMsg::TemplateOpen(e.id.clone())),
        ));
    }

    // ---- right: the opened template ----
    let right: Element<'a, Message> = if ext.template_builtin {
        builtin_detail(&t, &outline)
    } else if ext.template_doc.is_some() {
        editor(app, ui)
    } else {
        container(label(
            "Open a template, or make a new one.",
            TS_SM,
            t.text_muted,
        ))
        .padding(SP_4)
        .into()
    };

    let mut body = column![
        header,
        label(
            "Templates are shared across projects. Generated metadata and image references are removed.",
            TS_SM,
            t.text_muted,
        ),
    ]
    .spacing(SP_3);
    if let Some(error) = &ext.template_delete_error {
        body = body.push(callout(
            &t,
            CalloutKind::Warn,
            "!",
            label(error.clone(), TS_SM, t.text),
        ));
    }
    if let Some(error) = &ui.save_error {
        body = body.push(label(error.clone(), TS_SM, t.danger));
    }
    // Wide: the list beside the opened template. Narrow: stacked.
    let cols: Element<'a, Message> = if app.window_w >= 1000.0 {
        row![
            container(list).width(Length::Fixed(300.0)),
            container(right).width(Length::Fill),
        ]
        .spacing(SP_4)
        .into()
    } else {
        column![list, right].spacing(SP_4).into()
    };
    scrollable(body.push(cols).padding(SP_4)).into()
}

fn entry_card<'a>(
    t: &Tokens,
    name: &str,
    counts: String,
    builtin: bool,
    selected: bool,
    action: &'a str,
    on: Message,
) -> Element<'a, Message> {
    let t = *t;
    let mut title = row![bold(name.to_owned(), TS_MD, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if builtin {
        title = title.push(grow());
        title = title.push(tag("built-in", t.text_muted));
    }
    let line = row![
        column![title, label(counts, TS_XS, t.text_muted)]
            .spacing(2)
            .width(Length::Fill),
        btn_sm(&t, action, Btn::Default, Some(on)),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let line_color = if selected { t.accent } else { t.border };
    container(line)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_surface, line_color, R_MD))
        .into()
}

fn builtin_detail<'a>(t: &Tokens, outline: &[(u8, String)]) -> Element<'a, Message> {
    let t = *t;
    let subs = outline.iter().filter(|(l, _)| *l >= 3).count();
    let head = container(
        row![
            bold("Built-in", TS_LG, t.text),
            tag("built-in · read-only", t.text_muted),
            label(counts_text(outline.len(), subs), TS_SM, t.text_muted),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(SP_3)
    .width(Length::Fill)
    .style(move |_| boxed(t.bg_surface, t.border, R_MD));
    let mut rows = column![].spacing(SP_2);
    for (level, title) in outline {
        rows = rows.push(if *level >= 3 {
            row![
                iced::widget::Space::new().width(SP_4),
                bold(title.clone(), TS_SM, t.text_muted)
            ]
        } else {
            row![bold(title.clone(), TS_MD, t.text)]
        });
    }
    column![
        head,
        callout(
            &t,
            CalloutKind::Info,
            "i",
            label(
                "The built-in template cannot be changed or deleted. Use New template to make your own.",
                TS_SM,
                t.text,
            ),
        ),
        container(rows)
            .padding(SP_4)
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_surface, t.border, R_MD)),
    ]
    .spacing(SP_3)
    .into()
}

fn editor<'a>(app: &'a App, ui: &'a PrdUi) -> Element<'a, Message> {
    let t = app.t;
    let ext = &ui.extended;
    let Some(doc) = &ext.template_doc else {
        return column![].into();
    };
    let saved = ext.template.as_ref();
    // Header row: the name, counts and, for a saved custom template, Rename and Delete.
    let sub_count = doc.sections.iter().filter(|s| s.level >= 3).count();
    let all = doc.sections.iter().filter(|s| s.level >= 1).count();
    let mut head = row![bold(
        if ext.template_name.trim().is_empty() {
            "New template".to_owned()
        } else {
            ext.template_name.clone()
        },
        TS_LG,
        t.text
    )]
    .spacing(SP_3)
    .align_y(Alignment::Center);
    head = head.push(grow());
    head = head.push(label(counts_text(all, sub_count), TS_SM, t.text_muted));
    if saved.is_some() {
        head = head.push(btn_sm(
            &t,
            "Rename…",
            Btn::Default,
            (!ext.template_name.trim().is_empty()).then_some(msg(PrdMsg::TemplateRename)),
        ));
        head = head.push(btn_sm(
            &t,
            "Delete template",
            Btn::Danger,
            Some(msg(PrdMsg::TemplateDelete)),
        ));
    }
    let head = container(head)
        .padding(SP_3)
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_surface, t.border, R_MD));

    // Section tree: subsections indented under their parent.
    let mut tree = column![].spacing(2);
    for (index, s) in doc.sections.iter().enumerate() {
        if s.level < 1 {
            continue;
        }
        let selected = ext.template_section == Some(index);
        let indent = if s.level >= 3 { 24.0 } else { 0.0 };
        let marker = if s.level >= 3 { "###" } else { "##" };
        let title = if s.title.trim().is_empty() {
            "(untitled)".to_owned()
        } else {
            s.title.clone()
        };
        let cell = row![
            iced::widget::Space::new().width(indent),
            mono(
                marker,
                TS_XS,
                if s.level >= 3 { t.accent } else { t.text_faint }
            ),
            label(
                title,
                TS_SM,
                if s.level >= 3 { t.text_muted } else { t.text }
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center);
        tree = tree.push(
            iced::widget::button(cell)
                .width(Length::Fill)
                .padding(Padding::from([SP_1 + 2.0, SP_2]))
                .style(move |_, st| {
                    button_style(&t, if selected { Btn::Selected } else { Btn::Row }, st)
                })
                .on_press(msg(PrdMsg::TemplateSelectSection(index))),
        );
    }
    let sel = ext.template_section;
    let sel_level = sel.and_then(|i| doc.sections.get(i)).map(|s| s.level);
    let can_up = sel.is_some_and(|i| can_move_section_up(&doc.sections, i, 0));
    let can_down = sel.is_some_and(|i| can_move_section_down(&doc.sections, i, 0));
    let tools = row![
        btn_sm(
            &t,
            "+ Add section",
            Btn::Default,
            Some(msg(PrdMsg::TemplateAddSection))
        ),
        btn_sm(
            &t,
            "+ Add subsection",
            Btn::Default,
            sel_level
                .is_some_and(|l| l >= 2)
                .then_some(msg(PrdMsg::TemplateAddSubsection)),
        ),
        btn_sm(
            &t,
            "↑",
            Btn::Ghost,
            can_up.then_some(msg(PrdMsg::TemplateMoveUp))
        ),
        btn_sm(
            &t,
            "↓",
            Btn::Ghost,
            can_down.then_some(msg(PrdMsg::TemplateMoveDown))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center)
    .wrap();
    let left = column![
        label("Template name", TS_SM, t.text_muted),
        undo_input(
            UndoKey::new("prd.template.name", app.undo_scope(&template_scope(ext))),
            "Template name",
            &ext.template_name,
            |name| msg(PrdMsg::TemplateName(name)),
        )
        .padding(SP_2),
        label("Sections", TS_SM, t.text_muted),
        container(tree)
            .padding(SP_2)
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_sunken, t.border, R_MD)),
        tools,
    ]
    .spacing(SP_2);

    // Section editor.
    let mut right = column![label("SECTION", TS_XS, t.text_muted)].spacing(SP_2);
    if let Some(section) = sel.and_then(|i| doc.sections.get(i)) {
        right = right.push(label("Section title", TS_SM, t.text_muted));
        right = right.push(
            undo_input(
                UndoKey::new(
                    "prd.template.section_title",
                    app.undo_scope(&format!("{}{}", template_scope(ext), sel.unwrap_or(0))),
                ),
                "Section title",
                &section.title,
                |title| msg(PrdMsg::TemplateSectionTitle(title)),
            )
            .padding(SP_2),
        );
        right = right.push(label("Body (hint text)", TS_SM, t.text_muted));
        right = right.push(
            undo_editor(
                UndoKey::new(
                    "prd.template.body",
                    app.undo_scope(&format!("{}{}", template_scope(ext), sel.unwrap_or(0))),
                ),
                &ext.template_body,
                |action| msg(PrdMsg::TemplateSectionBody(action)),
            )
            .height(Length::Fixed(110.0)),
        );
        let children = sel
            .map(|i| {
                section_subtree_range(&doc.sections, i)
                    .len()
                    .saturating_sub(1)
            })
            .unwrap_or(0);
        if ext.template_remove_confirm {
            right = right.push(callout(
                &t,
                CalloutKind::Warn,
                "!",
                column![
                    label(
                        format!(
                            "Remove \"{}\" and its {children} subsection{}?",
                            section.title,
                            if children == 1 { "" } else { "s" }
                        ),
                        TS_SM,
                        t.text,
                    ),
                    row![
                        btn_sm(
                            &t,
                            "Remove",
                            Btn::Danger,
                            Some(msg(PrdMsg::TemplateRemoveConfirm))
                        ),
                        btn_sm(
                            &t,
                            "Cancel",
                            Btn::Default,
                            Some(msg(PrdMsg::TemplateRemoveCancel))
                        ),
                    ]
                    .spacing(SP_2),
                ]
                .spacing(SP_2),
            ));
        } else {
            right = right.push(btn_sm(
                &t,
                "Remove section",
                Btn::Danger,
                Some(msg(PrdMsg::TemplateRemoveSection)),
            ));
        }
    } else {
        right = right.push(label("Select a section.", TS_SM, t.text_muted));
    }
    right = right.push(label("Template Markdown", TS_SM, t.text_muted));
    right = right.push(
        undo_editor(
            UndoKey::new(
                "prd.template.markdown",
                app.undo_scope(&template_scope(ext)),
            ),
            &ext.template_text,
            |action| msg(PrdMsg::TemplateEdit(action)),
        )
        .height(Length::Fixed(130.0)),
    );
    let mut actions = row![btn_sm(
        &t,
        "Preview",
        Btn::Default,
        Some(msg(PrdMsg::TemplatePreview))
    )]
    .spacing(SP_2);
    actions = actions.push(btn_sm(
        &t,
        "Save template",
        Btn::Primary,
        (ext.template_preview.is_some() && !ext.template_name.trim().is_empty())
            .then_some(msg(PrdMsg::TemplateSave)),
    ));
    right = right.push(actions);
    if let Some(preview) = &ext.template_preview {
        right = right.push(label(
            format!("Removed {} image references", preview.removed_images),
            TS_SM,
            t.text_muted,
        ));
        right = right.push(label(preview.text.clone(), TS_SM, t.text));
    }

    let split: Element<'a, Message> = if app.window_w >= 1000.0 {
        row![
            container(left).width(Length::FillPortion(1)),
            container(right).width(Length::FillPortion(1)),
        ]
        .spacing(SP_4)
        .into()
    } else {
        column![left, right].spacing(SP_4).into()
    };
    column![head, split].spacing(SP_3).into()
}

/// The Delete confirmation (a modal; plan 2.3).
pub fn delete_modal<'a>(app: &'a App, name: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let body = column![
        bold(format!("Delete template “{name}”?"), TS_LG, t.danger),
        label(
            "It is removed for every project on this PC. PRDs made from it stay.",
            TS_MD,
            t.text,
        ),
        row![
            grow(),
            btn(
                &t,
                "Cancel",
                Btn::Default,
                Some(msg(PrdMsg::TemplateCancelDelete))
            ),
            btn(
                &t,
                "Delete",
                Btn::Danger,
                Some(msg(PrdMsg::TemplateConfirmDelete))
            ),
        ]
        .spacing(SP_2),
    ]
    .spacing(SP_4);
    container(body)
        .padding(SP_5)
        .width(Length::Fixed(W_DIALOG))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG))
        .into()
}
