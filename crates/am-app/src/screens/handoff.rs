//! M23d Job Handoff modals (`Modal::HandoffLead`, `Modal::HandoffWorker`,
//! `Modal::StartHandedOffConfirm` and their `MovedFloorWin` counterparts,
//! matching `app/design/handoff-m23d.html`).
//!
//! Boundary: imports ZERO `am_core` or `am_engine` types.

use iced::widget::{button, column, container, pick_list, row, scrollable, tooltip};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::handoff::{
    candidate_limit_meter, candidate_limit_warning, lead_summary_disabled_reason,
    models_for_provider, worker_summary_disabled_reason, HandedOffStartConfirm, HandoffMsg,
    HandoffTargetCandidate, LeadHandoffModal, WorkerHandoffModal, WorkerHandoffTargetMode,
};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

#[derive(Debug, Clone, PartialEq, Eq)]
struct CandidateChoice {
    id: String,
    label: String,
}

impl std::fmt::Display for CandidateChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

fn checkbox_row<'a>(
    t: Tokens,
    checked: bool,
    title: String,
    sub: String,
    disabled_why: Option<&'static str>,
    on_toggle: Message,
) -> Element<'a, Message> {
    let box_fg = if checked {
        t.text_on_accent
    } else {
        t.text_faint
    };
    let box_bg = if checked { t.accent } else { t.bg_surface };
    let box_border = if checked { t.accent } else { t.border_strong };
    let mark = container(label(if checked { "✓" } else { "" }, TS_XS, box_fg).font(UI_BOLD))
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(18.0))
        .center_x(Length::Fixed(18.0))
        .center_y(Length::Fixed(18.0))
        .style(move |_| boxed(box_bg, box_border, R_SM));

    let body = column![
        bold(
            title,
            TS_SM,
            if disabled_why.is_some() {
                t.text_muted
            } else {
                t.text
            }
        ),
        label(sub, TS_XS, t.text_muted),
    ]
    .spacing(2)
    .width(Length::Fill);

    let row_el = row![mark, body].spacing(SP_2).align_y(Alignment::Start);
    let btn_el = button(row_el)
        .width(Length::Fill)
        .padding(Padding::from([SP_2, SP_3]))
        .style(move |_, s| {
            let mut st = button_style(&t, Btn::Row, s);
            st.background = Some(iced::Background::Color(t.bg_raised));
            st.border = iced::Border {
                color: t.border,
                width: 1.0,
                radius: iced::border::radius(R_MD),
            };
            st
        })
        .on_press_maybe(disabled_why.is_none().then_some(on_toggle));

    match disabled_why {
        Some(why) => tooltip(btn_el, label(why, TS_XS, t.text), tooltip::Position::Top)
            .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
            .padding(SP_1)
            .into(),
        None => btn_el.into(),
    }
}

pub fn lead_modal<'a>(app: &'a App, m: &'a LeadHandoffModal) -> Element<'a, Message> {
    lead_modal_with(app, m, Message::Handoff)
}

pub fn lead_modal_with<'a>(
    app: &'a App,
    m: &'a LeadHandoffModal,
    wrap: impl Fn(HandoffMsg) -> Message + Copy + Send + Sync + 'static,
) -> Element<'a, Message> {
    let t = app.t;
    let snap = app.floor_snapshot_by_id(m.floor);
    let empty_guard = GuardData::default();
    let guard = snap.map(|f| &f.guard).unwrap_or(&empty_guard);
    let cur_lead = snap.and_then(|f| f.agents.iter().find(|a| a.kind == AgentKind::Lead));
    let cur_label = cur_lead
        .map(|l| format!("current: {} / {}", l.provider.id(), l.model))
        .unwrap_or_else(|| "current: lead".to_string());

    // Build quick candidate list: AGENTS.md backups first, then non-current available defaults.
    let mut quick: Vec<(Provider, String, bool)> = Vec::new();
    for b in &guard.lead_backup_models {
        let same_as_cur = cur_lead
            .is_some_and(|l| l.provider == b.provider && l.model.eq_ignore_ascii_case(&b.model));
        if !same_as_cur {
            quick.push((b.provider, b.model.clone(), true));
        }
    }
    for p in Provider::ALL {
        if p == Provider::Custom {
            continue;
        }
        let dm = crate::handoff::default_model_for(p, &app.providers);
        if dm.trim().is_empty() {
            continue;
        }
        let same_as_cur =
            cur_lead.is_some_and(|l| l.provider == p && l.model.eq_ignore_ascii_case(&dm));
        let already = quick
            .iter()
            .any(|(qp, qm, _)| *qp == p && qm.eq_ignore_ascii_case(&dm));
        if !same_as_cur && !already {
            quick.push((p, dm, false));
        }
    }

    let mut cand_col = column![].spacing(SP_1);
    for (p, model, from_agents_md) in quick.into_iter().take(5) {
        let selected = m.provider == p && m.model.eq_ignore_ascii_case(&model);
        let warn = candidate_limit_warning(guard, &app.providers, p, &model);
        let meter_info = candidate_limit_meter(guard, p, &model);
        let mut left = row![
            bold(
                if selected { "◉" } else { "○" },
                TS_SM,
                if selected { t.accent } else { t.text_faint }
            ),
            mono(format!("{} / {model}", p.id()), TS_SM, t.text),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center);
        if from_agents_md {
            left = left.push(tag("AGENTS.md backup", t.state_handoff));
        }
        let mut right = row![].spacing(SP_2).align_y(Alignment::Center);
        if let Some((pct, _, at_limit, meter_lbl)) = meter_info {
            let color = if at_limit {
                t.danger
            } else if pct >= 80 {
                t.warn
            } else {
                t.ok
            };
            right = right.push(tag(meter_lbl, color));
        } else {
            right = right.push(label("n/a", TS_XS, t.text_faint));
        }
        let status_tag = if warn.is_some() {
            tag("blocked", t.danger)
        } else {
            tag("available", t.ok)
        };
        right = right.push(status_tag);

        let border_c = if warn.is_some() && selected {
            t.danger
        } else if selected {
            t.accent
        } else {
            t.border_strong
        };
        let bg_c = if warn.is_some() && selected {
            t.danger_weak
        } else if selected {
            t.accent_weak
        } else {
            t.bg_raised
        };
        cand_col = cand_col.push(
            button(
                row![left, grow(), right]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([SP_2, SP_3]))
            .style(move |_, _| button::Style {
                background: Some(iced::Background::Color(bg_c)),
                text_color: t.text,
                border: iced::Border {
                    color: border_c,
                    width: 1.0,
                    radius: iced::border::radius(R_MD),
                },
                ..Default::default()
            })
            .on_press(wrap(HandoffMsg::LeadSelectCandidate(p, model))),
        );
    }

    // Direct provider + model pickers so any provider/model can be chosen.
    let prov_pick = pick_list(Provider::ALL.as_slice(), Some(m.provider), move |p| {
        wrap(HandoffMsg::LeadProvider(p))
    })
    .text_size(TS_SM)
    .padding(Padding::from([5.0, SP_2]))
    .width(Length::FillPortion(1))
    .style(move |_, s| pick_style(&t, s))
    .menu_style(move |_| menu_style(&t));

    let models = models_for_provider(m.provider, &app.providers);
    let model_ctl: Element<'a, Message> = if m.provider == Provider::Custom || models.is_empty() {
        undo_input(
            UndoKey::new("handoff.lead_model", app.undo_scope("")),
            "model name",
            &m.model,
            move |s| wrap(HandoffMsg::LeadModel(s)),
        )
        .size(TS_SM)
        .padding(Padding::from([5.0, SP_2]))
        .width(Length::FillPortion(1))
        .style(move |_, s| input_style(&t, s, m.model.trim().is_empty()))
        .into()
    } else {
        let cur_model = models
            .iter()
            .find(|x| x.eq_ignore_ascii_case(&m.model))
            .cloned()
            .or_else(|| Some(m.model.clone()));
        pick_list(models, cur_model, move |s| wrap(HandoffMsg::LeadModel(s)))
            .text_size(TS_SM)
            .padding(Padding::from([5.0, SP_2]))
            .width(Length::FillPortion(1))
            .style(move |_, s| pick_style(&t, s))
            .menu_style(move |_| menu_style(&t))
            .into()
    };

    let selected_meter = match candidate_limit_meter(guard, m.provider, &m.model) {
        Some((pct, _, at_limit, lbl)) => {
            let color = if at_limit {
                t.danger
            } else if pct >= 80 {
                t.warn
            } else {
                t.ok
            };
            tag(lbl, color)
        }
        None => tag("limits n/a", t.text_faint),
    };

    let mut body = column![
        row![
            tag("lead", t.kind_lead),
            label(cur_label, TS_XS, t.text_faint),
            grow(),
            selected_meter,
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
        column![
            bold("Choose target provider & model", TS_SM, t.text),
            cand_col,
            row![prov_pick, model_ctl].spacing(SP_2),
        ]
        .spacing(SP_2),
    ]
    .spacing(SP_3);

    if let Some(warn) = candidate_limit_warning(guard, &app.providers, m.provider, &m.model) {
        body = body.push(callout(
            &t,
            CalloutKind::Danger,
            "✕",
            label(
                format!(
                    "Cannot switch to {} / {}: {warn}",
                    m.provider.name(),
                    m.model
                ),
                TS_SM,
                t.text,
            ),
        ));
    }

    if let Some(err) = &m.error {
        body = body.push(callout(
            &t,
            CalloutKind::Danger,
            "⚠",
            label(err.clone(), TS_SM, t.text),
        ));
    }

    let sum_disabled = lead_summary_disabled_reason(snap);
    body = body.push(checkbox_row(
        t,
        m.summarize && sum_disabled.is_none(),
        "Ask current orchestrator for a summary first (45s cap)".to_string(),
        sum_disabled
            .unwrap_or("Requests a quick handoff.md update before stopping lead.")
            .to_string(),
        sum_disabled,
        wrap(HandoffMsg::LeadSummarize(!m.summarize)),
    ));

    body = body.push(
        column![
            bold("Optional continuation note", TS_SM, t.text),
            undo_input(
                UndoKey::new("handoff.lead_note", app.undo_scope("")),
                "Add context or priority instructions for the resumed orchestrator…",
                &m.note,
                move |s| wrap(HandoffMsg::LeadNote(s))
            )
            .size(TS_SM)
            .padding(Padding::from([6.0, SP_2]))
            .style(move |_, s| input_style(&t, s, false)),
        ]
        .spacing(SP_1),
    );

    let stays_box = container(
        column![
            bold("STAYS INTACT", TS_XS, t.ok),
            label("• ID stays lead & folder agents/lead/", TS_XS, t.text_muted),
            label("• memory.md, handoff.md, queue, inbox", TS_XS, t.text_muted),
            label(
                "• board.md rights, open cards & running temps",
                TS_XS,
                t.text_muted
            ),
            label("• User & Budget pauses preserved", TS_XS, t.text_muted),
        ]
        .spacing(2),
    )
    .padding(SP_3)
    .width(Length::FillPortion(1))
    .style(move |_| boxed(t.bg_surface, t.state_active, R_MD));

    let resets_box = container(
        column![
            bold("RESETS / CLEARS", TS_XS, t.text_muted),
            label(
                "• Fresh CLI session with handoff-brief.md",
                TS_XS,
                t.text_muted
            ),
            label("• Clears Limit & BreakerStop pauses", TS_XS, t.text_muted),
            label(
                "• Enforces new provider limit rules at once",
                TS_XS,
                t.text_muted
            ),
        ]
        .spacing(2),
    )
    .padding(SP_3)
    .width(Length::FillPortion(1))
    .style(move |_| boxed(t.bg_raised, t.border, R_MD));

    body = body.push(row![stays_box, resets_box].spacing(SP_2));

    let can_submit = !m.submitting && !m.model.trim().is_empty();
    let foot = row![
        label(
            "Non-blocking stop · zero lost queue/inbox items",
            TS_XS,
            t.text_faint
        ),
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(wrap(HandoffMsg::Close))),
        btn(
            &t,
            if m.submitting {
                "Switching…"
            } else {
                "↗ Switch & continue"
            },
            Btn::Primary,
            can_submit.then(|| wrap(HandoffMsg::LeadSubmit)),
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    crate::screens::tabs::scrollable_dialog_frame(
        &t,
        "Continue on another model",
        scrollable(body).height(Length::Shrink).into(),
        foot.into(),
        660.0,
    )
}

pub fn worker_modal<'a>(app: &'a App, m: &'a WorkerHandoffModal) -> Element<'a, Message> {
    worker_modal_with(app, m, Message::Handoff)
}

pub fn worker_modal_with<'a>(
    app: &'a App,
    m: &'a WorkerHandoffModal,
    wrap: impl Fn(HandoffMsg) -> Message + Copy + Send + Sync + 'static,
) -> Element<'a, Message> {
    let t = app.t;
    let snap = app.floor_snapshot_by_id(m.floor);
    let preview = m.preview.as_ref();

    let mut body = column![].spacing(SP_3);

    if m.loading && preview.is_none() {
        body = body.push(label(
            "Inspecting queue, inbox, open cards, and automations…",
            TS_SM,
            t.text_muted,
        ));
    }

    if let Some(p) = preview {
        if p.is_temp {
            body = body.push(callout(
                &t,
                CalloutKind::Info,
                "⎇",
                label(
                    "Temp handoff (before done): target preserves parent reporting (and git worktree if created as a new temp).",
                    TS_SM,
                    t.text,
                ),
            ));
        }
    }

    // Target mode segmented selector
    body = body.push(
        row![
            bold("Hand off to", TS_SM, t.text),
            grow(),
            segmented(
                &t,
                vec![
                    (
                        "Existing agent".to_string(),
                        WorkerHandoffTargetMode::Existing
                    ),
                    ("New agent".to_string(), WorkerHandoffTargetMode::New),
                ],
                m.target_mode,
                move |mode| wrap(HandoffMsg::WorkerTargetMode(mode)),
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    );

    let candidates: &[HandoffTargetCandidate] =
        preview.map(|p| p.candidates.as_slice()).unwrap_or(&[]);

    match m.target_mode {
        WorkerHandoffTargetMode::Existing => {
            if candidates.is_empty() {
                body = body.push(label(
                    "No eligible existing target agents on this floor — switch to New agent.",
                    TS_SM,
                    t.warn,
                ));
            } else {
                let choices: Vec<CandidateChoice> = candidates
                    .iter()
                    .map(|c| {
                        let st = if c.sleeping {
                            "sleeping"
                        } else if c.running {
                            "running"
                        } else {
                            "stopped"
                        };
                        CandidateChoice {
                            id: c.id.clone(),
                            label: format!(
                                "{} ({} · {} · {st})",
                                c.name,
                                c.provider.name(),
                                c.model
                            ),
                        }
                    })
                    .collect();
                let selected = m
                    .existing_target
                    .as_deref()
                    .and_then(|id| choices.iter().find(|c| c.id == id).cloned());
                let pl = pick_list(choices, selected, move |c| {
                    wrap(HandoffMsg::WorkerExistingTarget(c.id))
                })
                .placeholder("Select target agent (incl. lead)…")
                .text_size(TS_SM)
                .padding(Padding::from([5.0, SP_2]))
                .width(Length::Fill)
                .style(move |_, s| pick_style(&t, s))
                .menu_style(move |_| menu_style(&t));
                body = body.push(
                    column![
                        bold("Existing target agent (includes lead)", TS_SM, t.text),
                        pl,
                    ]
                    .spacing(SP_1),
                );
            }
        }
        WorkerHandoffTargetMode::New => {
            let prov_pick = pick_list(Provider::ALL.as_slice(), Some(m.new_provider), move |p| {
                wrap(HandoffMsg::WorkerNewProvider(p))
            })
            .text_size(TS_SM)
            .padding(Padding::from([5.0, SP_2]))
            .width(Length::FillPortion(1))
            .style(move |_, s| pick_style(&t, s))
            .menu_style(move |_| menu_style(&t));

            let models = models_for_provider(m.new_provider, &app.providers);
            let model_ctl: Element<'a, Message> =
                if m.new_provider == Provider::Custom || models.is_empty() {
                    undo_input(
                        UndoKey::new("handoff.worker_model", app.undo_scope("")),
                        "model",
                        &m.new_model,
                        move |s| wrap(HandoffMsg::WorkerNewModel(s)),
                    )
                    .size(TS_SM)
                    .padding(Padding::from([5.0, SP_2]))
                    .width(Length::FillPortion(1))
                    .style(move |_, s| input_style(&t, s, m.new_model.trim().is_empty()))
                    .into()
                } else {
                    let cur = models
                        .iter()
                        .find(|x| x.eq_ignore_ascii_case(&m.new_model))
                        .cloned()
                        .or_else(|| Some(m.new_model.clone()));
                    pick_list(models, cur, move |s| wrap(HandoffMsg::WorkerNewModel(s)))
                        .text_size(TS_SM)
                        .padding(Padding::from([5.0, SP_2]))
                        .width(Length::FillPortion(1))
                        .style(move |_, s| pick_style(&t, s))
                        .menu_style(move |_| menu_style(&t))
                        .into()
                };

            body = body.push(
                column![
                    row![
                        column![
                            bold("Name", TS_XS, t.text_muted),
                            undo_input(
                                UndoKey::new("handoff.worker_name", app.undo_scope("")),
                                "agent name",
                                &m.new_name,
                                move |s| wrap(HandoffMsg::WorkerNewName(s))
                            )
                            .size(TS_SM)
                            .padding(Padding::from([5.0, SP_2]))
                            .style(move |_, s| input_style(
                                &t,
                                s,
                                m.new_name.trim().is_empty()
                            )),
                        ]
                        .spacing(2)
                        .width(Length::FillPortion(1)),
                        column![
                            bold("Role", TS_XS, t.text_muted),
                            undo_input(
                                UndoKey::new("handoff.worker_role", app.undo_scope("")),
                                "role",
                                &m.new_role,
                                move |s| wrap(HandoffMsg::WorkerNewRole(s))
                            )
                            .size(TS_SM)
                            .padding(Padding::from([5.0, SP_2]))
                            .style(move |_, s| input_style(&t, s, false)),
                        ]
                        .spacing(2)
                        .width(Length::FillPortion(1)),
                    ]
                    .spacing(SP_2),
                    row![
                        column![bold("Provider", TS_XS, t.text_muted), prov_pick]
                            .spacing(2)
                            .width(Length::FillPortion(1)),
                        column![bold("Model", TS_XS, t.text_muted), model_ctl]
                            .spacing(2)
                            .width(Length::FillPortion(1)),
                    ]
                    .spacing(SP_2),
                    column![
                        bold("Goal", TS_XS, t.text_muted),
                        undo_input(
                            UndoKey::new("handoff.worker_goal", app.undo_scope("")),
                            "goal",
                            &m.new_goal,
                            move |s| wrap(HandoffMsg::WorkerNewGoal(s))
                        )
                        .size(TS_SM)
                        .padding(Padding::from([5.0, SP_2]))
                        .style(move |_, s| input_style(&t, s, false)),
                    ]
                    .spacing(2),
                ]
                .spacing(SP_2),
            );
        }
    }

    // Carry-over toggles
    let q_n = preview.map_or(0, |p| p.eligible_queue_count + p.eligible_inbox_count);
    let q_detail = preview.map_or_else(
        || "Moves eligible queued prompts, inbox messages & attachments.".to_string(),
        |p| {
            format!(
                "{} queued prompt(s), {} inbox message(s). In-flight Delivering, Brief, Clear & Meeting items are never moved.",
                p.eligible_queue_count, p.eligible_inbox_count
            )
        },
    );
    let cards_n = preview.map_or(0, |p| p.open_cards_count);
    let asks_n = preview.map_or(0, |p| p.open_asks_count);
    let sum_disabled = worker_summary_disabled_reason(snap, &m.source, preview);

    body = body.push(
        column![
            bold("Carry over", TS_SM, t.text),
            checkbox_row(
                t,
                m.carry_queue,
                format!("Queue & inbox ({q_n} items)"),
                q_detail,
                None,
                wrap(HandoffMsg::WorkerCarryQueue(!m.carry_queue)),
            ),
            checkbox_row(
                t,
                m.carry_cards,
                format!("Open cards & questions ({cards_n} cards, {asks_n} asks)"),
                format!(
                    "Reassigns open cards & routes future humanQA answers to target. Completed done cards keep {} as assignee.",
                    m.source_name
                ),
                None,
                wrap(HandoffMsg::WorkerCarryCards(!m.carry_cards)),
            ),
            checkbox_row(
                t,
                m.summarize && sum_disabled.is_none(),
                "Ask source for summary first (45s cap)".to_string(),
                sum_disabled
                    .unwrap_or("Requests a quick handoff.md update before stopping source.")
                    .to_string(),
                sum_disabled,
                wrap(HandoffMsg::WorkerSummarize(!m.summarize)),
            ),
        ]
        .spacing(SP_1),
    );

    // Missions & webhooks warning callout
    if let Some(p) = preview {
        if !p.automations.is_empty() {
            let mut auto_list = column![bold(
                format!(
                    "Missions & webhooks still targeting {} ({})",
                    m.source_name,
                    p.automations.len()
                ),
                TS_SM,
                t.text,
            )]
            .spacing(SP_1);
            for a in &p.automations {
                let st = if a.enabled { "enabled" } else { "disabled" };
                auto_list = auto_list.push(
                    row![
                        tag(a.kind.clone(), t.warn),
                        bold(a.label.clone(), TS_XS, t.text),
                        label(format!("({st})"), TS_XS, t.text_faint),
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                );
            }
            auto_list = auto_list.push(label(
                "Handoff stops and marks this agent handed off; update these automations on the Automations screen if needed.",
                TS_XS,
                t.text_muted,
            ));
            body = body.push(callout(&t, CalloutKind::Warn, "⚠", auto_list));
        }
    }

    // Sleep interaction note
    let src_sleeping = preview.is_some_and(|p| p.sleeping);
    let tgt_sleeping = m.target_mode == WorkerHandoffTargetMode::Existing
        && m.existing_target
            .as_deref()
            .and_then(|id| candidates.iter().find(|c| c.id == id))
            .is_some_and(|c| c.sleeping);
    let mut sleep_lines = column![].spacing(2);
    if src_sleeping {
        sleep_lines = sleep_lines.push(label(
            format!(
                "Sleeping source stays asleep: {} will NOT be woken (summary skipped).",
                m.source_name
            ),
            TS_XS,
            t.text,
        ));
    }
    if tgt_sleeping {
        let tname = m
            .existing_target
            .as_deref()
            .and_then(|id| candidates.iter().find(|c| c.id == id))
            .map(|c| c.name.as_str())
            .unwrap_or("target");
        sleep_lines = sleep_lines.push(label(
            format!("Sleeping target wakes automatically: {tname} will be woken to take over."),
            TS_XS,
            t.text,
        ));
    }
    if !src_sleeping && !tgt_sleeping {
        sleep_lines = sleep_lines.push(label(
            "Sleep interaction: a sleeping source stays asleep; a sleeping target wakes automatically on handoff.",
            TS_XS,
            t.text,
        ));
    }
    body = body.push(
        container(
            row![label("☽", TS_SM, t.state_sleep), sleep_lines]
                .spacing(SP_2)
                .align_y(Alignment::Start),
        )
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| boxed(t.state_sleep_weak, t.state_sleep_border, R_MD)),
    );

    body = body.push(
        column![
            bold("Optional continuation note", TS_SM, t.text),
            undo_input(
                UndoKey::new("handoff.worker_note", app.undo_scope("")),
                "Optional note for the target agent…",
                &m.note,
                move |s| wrap(HandoffMsg::WorkerNote(s))
            )
            .size(TS_SM)
            .padding(Padding::from([6.0, SP_2]))
            .style(move |_, s| input_style(&t, s, false)),
        ]
        .spacing(SP_1),
    );

    if let Some(err) = &m.error {
        body = body.push(callout(
            &t,
            CalloutKind::Danger,
            "⚠",
            label(err.clone(), TS_SM, t.text),
        ));
    }

    let target_ok = match m.target_mode {
        WorkerHandoffTargetMode::Existing => m
            .existing_target
            .as_ref()
            .is_some_and(|s| !s.trim().is_empty()),
        WorkerHandoffTargetMode::New => !m.new_name.trim().is_empty(),
    };
    let refused = preview.is_some_and(|p| p.refusal.is_some());
    let can_submit = !m.loading && !m.submitting && !refused && target_ok;

    let foot = row![
        label(
            "Source stops & is marked handed off (not archived).",
            TS_XS,
            t.text_faint
        ),
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(wrap(HandoffMsg::Close))),
        btn(
            &t,
            if m.submitting {
                "Handing off…"
            } else {
                "↗ Hand off job"
            },
            Btn::Primary,
            can_submit.then(|| wrap(HandoffMsg::WorkerSubmit)),
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    crate::screens::tabs::scrollable_dialog_frame(
        &t,
        &format!("Hand off {}", m.source_name),
        scrollable(body).height(Length::Shrink).into(),
        foot.into(),
        680.0,
    )
}

pub fn start_handed_off_modal<'a>(
    app: &'a App,
    c: &'a HandedOffStartConfirm,
) -> Element<'a, Message> {
    start_handed_off_modal_with(
        app.t,
        c,
        Message::CloseModal,
        Message::StartHandedOffConfirmGo,
    )
}

pub fn start_handed_off_modal_with<'a>(
    t: Tokens,
    c: &'a HandedOffStartConfirm,
    on_cancel: Message,
    on_confirm: Message,
) -> Element<'a, Message> {
    let target = c.handed_off_to.as_deref().unwrap_or("the target agent");
    let body = column![
        callout(
            &t,
            CalloutKind::Warn,
            "⚠",
            label(
                format!(
                    "Starting {} clears its handed-off mark (handedOffTo: {target}) — continue? Only proceed if you want both agents able to run without duplicating work.",
                    c.agent_name
                ),
                TS_SM,
                t.text,
            ),
        ),
        label(
            format!(
                "Already transferred inbox items, queued prompts, and open cards stay with {target}."
            ),
            TS_SM,
            t.text_muted,
        ),
    ]
    .spacing(SP_3);

    let foot = row![
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(on_cancel)),
        btn(&t, "▶ Start & clear mark", Btn::Primary, Some(on_confirm)),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    crate::screens::tabs::dialog_frame(
        &t,
        &format!("Start {}?", c.agent_name),
        body.into(),
        foot.into(),
    )
}
