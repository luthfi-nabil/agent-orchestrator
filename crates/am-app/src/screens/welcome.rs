//! S1 Welcome / open folder (mockup: design/welcome.html).

use iced::widget::{button, column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::theme::*;
use crate::ui::*;

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let hero = row![
        container(label("AM", TS_XS, t.text_on_accent).font(UI_BOLD))
            .width(Length::Fixed(36.0))
            .height(Length::Fixed(36.0))
            .center_x(Length::Fixed(36.0))
            .center_y(Length::Fixed(36.0))
            .style(move |_| boxed(t.accent, t.accent, R_MD)),
        column![
            bold("Agent Monitor", TS_2XL, t.text),
            label(
                "Run and supervise a team of coding agents in one project folder.",
                TS_MD,
                t.text_muted
            ),
        ]
        .spacing(SP_1),
        grow(),
        btn_sm(
            &t,
            app.bots.header().unwrap_or_else(|| "Connections".into()),
            Btn::Default,
            Some(Message::Nav(crate::app::Screen::Bots))
        ),
        btn_sm(&t, "◐ Theme", Btn::Ghost, Some(Message::ToggleTheme)),
    ]
    .spacing(SP_4)
    .align_y(Alignment::Center);

    let drop = container(
        row![
            column![
                section_title(&t, "Open a project folder"),
                row![
                    label("The app creates ", TS_SM, t.text_muted),
                    mono(".agentmonitor\\", TS_SM, t.text_muted),
                    label(
                        " inside it (the floor) and starts an orchestrator named ",
                        TS_SM,
                        t.text_muted
                    ),
                    mono("lead", TS_SM, t.text_muted),
                    label(".", TS_SM, t.text_muted),
                ],
            ]
            .spacing(SP_1)
            .width(Length::Fill),
            btn_lg(&t, "Open folder…", Btn::Primary, Some(Message::PickFolder)),
        ]
        .spacing(SP_4)
        .align_y(Alignment::Center),
    )
    .padding(SP_5)
    .width(Length::Fill)
    .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG));

    // recent folders
    let mut recent = column![];
    if app.recent.is_empty() {
        recent = recent.push(
            container(label(
                "No folders opened yet. Open one to start a floor.",
                TS_SM,
                t.text_faint,
            ))
            .padding(SP_4),
        );
    }
    for r in &app.recent {
        let initials: String = r.name.chars().take(3).collect::<String>().to_uppercase();
        let path = r.path.display().to_string();
        let right: Element<'_, Message> = if r.exists {
            label(r.summary.clone(), TS_XS, t.text_faint).into()
        } else {
            btn_sm(
                &t,
                "Remove",
                Btn::Ghost,
                Some(Message::ForgetRecent(r.path.clone())),
            )
        };
        let name_color = if r.exists { t.text } else { t.text_faint };
        let path_color = if r.exists { t.text_faint } else { t.danger };
        let path_txt = if r.exists {
            ellipsize(&path, 44)
        } else {
            format!("{} — folder not found", ellipsize(&path, 30))
        };
        let body = row![
            avatar_text(
                &t,
                &initials,
                if r.exists { Some(t.kind_lead) } else { None },
                36.0
            ),
            column![
                label(r.name.clone(), TS_MD, name_color),
                mono(path_txt, TS_XS, path_color)
            ]
            .spacing(2)
            .width(Length::Fill),
            right,
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center);
        let item = button(body)
            .width(Length::Fill)
            .padding(Padding::from([SP_3, SP_4]))
            .style(move |_, s| {
                let mut st = button_style(&t, Btn::Row, s);
                st.border.radius = 0.into();
                st
            })
            .on_press_maybe(r.exists.then(|| Message::OpenRecent(r.path.clone())));
        recent = recent.push(item).push(hline(&t));
    }
    let recent_panel = panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Recent folders", TS_MD, t.text),
                    grow(),
                    label(app.recent.len().to_string(), TS_XS, t.text_faint)
                ]
            ),
            scrollable(recent).height(Length::Shrink),
        ],
    );

    // provider check
    let mut checks = column![];
    for c in &app.checks {
        let dot = if c.ok { t.ok } else { t.warn };
        checks = checks
            .push(
                container(
                    row![
                        label("●", TS_MD, dot),
                        column![
                            label(c.name.clone(), TS_MD, t.text),
                            label(c.detail.clone(), TS_XS, t.text_faint)
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                    ]
                    .spacing(SP_3),
                )
                .padding(Padding::from([SP_3, SP_4])),
            )
            .push(hline(&t));
    }
    let check_panel = panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Provider check", TS_MD, t.text),
                    grow(),
                    btn_sm(&t, "Re-check", Btn::Ghost, Some(Message::Recheck))
                ]
                .align_y(Alignment::Center)
            ),
            checks,
        ],
    );

    let cols = row![
        container(recent_panel).width(Length::FillPortion(1)),
        container(check_panel).width(Length::FillPortion(1)),
    ]
    .spacing(SP_4);

    let foot = row![
        label(
            "No API key is used. Each agent runs your installed CLI in its own terminal.",
            TS_XS,
            t.text_faint
        ),
        grow(),
        label(concat!("v", env!("CARGO_PKG_VERSION")), TS_XS, t.text_faint),
    ];

    let inner = column![hero, drop, cols, foot].spacing(SP_6).max_width(960);
    let bg = t.bg_app;
    scrollable(
        container(inner)
            .width(Length::Fill)
            .padding(SP_8)
            .center_x(Length::Fill)
            .style(move |_| fill(bg)),
    )
    .height(Length::Fill)
    .into()
}
