//! S13 Plan (mockup: design/plan-board.html). `board.md` shown read only, rendered or as source.
//! Only the orchestrator (`lead`) writes it; the app reverts anyone else's edit and lists it
//! under "Refused edits". "Ask lead to change…" opens the message dialog to lead.

use iced::widget::{column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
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
    let side = container(scrollable(container(refused).padding(SP_3)))
        .width(Length::Fixed(280.0))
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
