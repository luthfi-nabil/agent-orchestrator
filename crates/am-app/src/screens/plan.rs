//! S13 Plan (mockup: design/plan-board.html & board-plan-prd-m25.html). `board.md` shown read only,
//! rendered or as source. Only the orchestrator (`lead`) writes it; the app reverts anyone else's
//! edit and lists it under "Refused edits". When PRDs exist, surfaces PRDs in a 320 px right rail
//! above Refused edits with progress, matched `board.md` milestones, and quick actions (M25.3).

use iced::widget::{column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::prd::{find_plan_milestones, PrdMsg};
use crate::theme::*;
use crate::ui::*;

#[derive(Default)]
pub struct PlanUi {
    /// Show the raw markdown instead of the rendered plan.
    pub source: bool,
}

pub fn view<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let Some(floor) = app.floor.as_ref() else {
        return label("No folder open.", TS_SM, t.text_faint).into();
    };
    let plan = &floor.plan;
    let has_prds = !floor.prds.items.is_empty();
    let lead = floor
        .agents
        .iter()
        .find(|a| a.kind == AgentKind::Lead && !a.is_archived());
    let head = row![
        page_title(&t, "Plan"),
        mono("board.md", TS_XS, t.text_faint),
        grow(),
        segmented(
            &t,
            vec![("Rendered".into(), false), ("Source".into(), true)],
            app.plan_ui.source,
            Message::PlanSource
        ),
        btn(
            &t,
            "Ask lead to change…",
            Btn::Default,
            lead.map(|l| Message::OpenCompose(l.id.clone()))
        ),
        btn(
            &t,
            "◫ PRDs",
            Btn::Default,
            Some(Message::Nav(crate::app::Screen::Prds))
        ),
        btn(
            &t,
            "☰ Board",
            Btn::Default,
            Some(Message::Nav(crate::app::Screen::Board))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let who = lead.map_or("lead".to_string(), |l| l.id.clone());
    let banner = callout(
        &t,
        CalloutKind::Info,
        "ⓘ",
        column![
            label(
                format!("Read only. {who} is the only writer of board.md."),
                TS_SM,
                t.text
            ),
            label(
                "Anyone else who writes it is reverted by the app and the attempt is logged.",
                TS_XS,
                t.text_muted
            ),
        ]
        .spacing(2),
    );

    let doc: Element<'a, Message> = if plan.text.trim().is_empty() {
        container(
            column![
                label("¶", TS_2XL, t.text_faint),
                bold("No plan yet", TS_MD, t.text),
                label(
                    if lead.is_some() {
                        format!("{who} has not written board.md on this floor. It usually does so after the first request.")
                    } else {
                        "This floor has no orchestrator, so nobody can write board.md. Create one from the Agents screen.".to_string()
                    },
                    TS_SM,
                    t.text_muted
                ),
            ]
            .spacing(SP_2)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .into()
    } else if app.plan_ui.source {
        let (bg, line) = (t.bg_sunken, t.border);
        container(mono(plan.text.clone(), TS_SM, t.term_fg))
            .padding(SP_4)
            .width(Length::Fill)
            .style(move |_| boxed(bg, line, R_MD))
            .into()
    } else {
        super::md::view(&t, &plan.text)
    };
    let (bg, line) = (t.bg_surface, t.border);
    let doc_panel = container(scrollable(container(doc).padding(SP_4).width(Length::Fill)))
        .width(Length::FillPortion(3))
        .height(Length::Fill)
        .style(move |_| boxed(bg, line, R_LG));

    // Right rail: PRDs panel (when PRDs exist, or quiet CTA when empty) + Refused edits
    let mut rail = column![].spacing(SP_3);
    if has_prds {
        let mut prds_col = column![row![
            bold("PRDS", TS_XS, t.text_faint),
            grow(),
            btn_sm(
                &t,
                "+ New PRD",
                Btn::Ghost,
                Some(Message::Prd(PrdMsg::OpenCreateModal(true))),
            ),
        ]
        .align_y(Alignment::Center)]
        .spacing(SP_2);

        for p in &floor.prds.items {
            let (done, total, doing, blocked) =
                super::prd::prd_progress_stats(&floor.board.cards, &p.id);
            let milestones = find_plan_milestones(&plan.text, &p.id);
            let mut card = column![
                row![
                    super::prd::prd_key_chip(&t, &p.id, Some(p.status)),
                    super::prd::prd_status_pill(&t, p.status),
                ]
                .spacing(SP_1)
                .align_y(Alignment::Center),
                bold(p.title.clone(), TS_SM, t.text),
                super::prd::progress_bar(&t, done, total, blocked, 110.0),
                label(
                    format!("{done}/{total} done · {doing} doing · {blocked} blocked"),
                    TS_XS,
                    t.text_faint
                ),
            ]
            .spacing(4);

            if milestones.is_empty() {
                card = card.push(label("Not referenced in board.md yet", TS_XS, t.text_faint));
            } else {
                for m in milestones {
                    card = card.push(label(format!("¶ {m}"), TS_XS, t.accent));
                }
            }

            let mut acts = row![
                btn_sm(
                    &t,
                    "Open / Edit",
                    Btn::Default,
                    Some(Message::Prd(PrdMsg::Open(p.id.clone()))),
                ),
                btn_sm(
                    &t,
                    "Cards",
                    Btn::Default,
                    Some(Message::Prd(PrdMsg::ViewCards(p.id.clone()))),
                ),
            ]
            .spacing(SP_1);
            if p.status.is_targetable() && lead.is_some() {
                acts = acts.push(btn_sm(
                    &t,
                    "Develop with lead",
                    Btn::Primary,
                    Some(Message::PlanDevelopWithLead(p.id.clone())),
                ));
            }
            card = card.push(acts.wrap().vertical_spacing(4.0));

            let (pb, pl) = (t.bg_sunken, t.border);
            prds_col = prds_col.push(
                container(card)
                    .padding(SP_2)
                    .width(Length::Fill)
                    .style(move |_| boxed(pb, pl, R_MD)),
            );
        }
        rail = rail.push(prds_col).push(hline(&t));
    } else {
        rail = rail
            .push(
                row![
                    label("No PRDs yet", TS_XS, t.text_faint),
                    grow(),
                    btn_sm(
                        &t,
                        "Create PRD",
                        Btn::Ghost,
                        Some(Message::Nav(crate::app::Screen::Prds)),
                    ),
                ]
                .align_y(Alignment::Center),
            )
            .push(hline(&t));
    }

    // Refused edits
    let mut refused = column![row![
        bold("REFUSED EDITS", TS_XS, t.text_faint),
        grow(),
        label(plan.reverts.len().to_string(), TS_XS, t.text_faint)
    ]]
    .spacing(SP_2);
    if plan.reverts.is_empty() {
        refused = refused.push(label("None.", TS_SM, t.text_faint));
    }
    for r in plan.reverts.iter().rev() {
        let mut item = column![row![
            label(r.time.clone(), TS_SM, t.text),
            label(
                r.agent.clone().unwrap_or_else(|| "unknown writer".into()),
                TS_SM,
                t.text_muted
            ),
        ]
        .spacing(SP_2)]
        .spacing(2);
        item = item.push(label("reverted · logged", TS_XS, t.danger));
        if let Some(k) = &r.kept_at {
            item = item.push(mono(format!("kept at {k}"), TS_XS, t.text_faint));
        }
        let (rb, rl) = (t.bg_sunken, t.border);
        refused = refused.push(
            container(item)
                .padding(SP_2)
                .width(Length::Fill)
                .style(move |_| boxed(rb, rl, R_MD)),
        );
    }
    rail = rail.push(refused);

    let rail_w = if has_prds { 320.0 } else { 280.0 };
    let side = container(scrollable(container(rail).padding(SP_3)))
        .width(Length::Fixed(rail_w))
        .height(Length::Fill)
        .style(move |_| boxed(bg, line, R_LG));

    column![
        container(head).padding(Padding::from([SP_3, SP_4])),
        container(banner).padding(Padding::from([0.0, SP_4])),
        container(row![doc_panel, side].spacing(SP_3).height(Length::Fill))
            .padding(SP_4)
            .height(Length::Fill),
    ]
    .into()
}
