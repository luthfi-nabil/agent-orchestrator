//! Error toast, error drawer, engine-stopped banner and recovery notice (M9-F03, M9-F05;
//! mockup `design/states.html`). State is in `crate::faults`.

use iced::widget::{column, container, row, scrollable, Space};
use iced::{Alignment, Length, Padding};

use crate::app::{App, Message};
use crate::faults::{details_line, Fault, FaultMsg};
use crate::theme::*;
use crate::ui::*;

fn who(app: &App, f: &Fault) -> String {
    match &f.view.agent {
        Some(id) => app
            .agent(id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| id.clone()),
        None => "App".into(),
    }
}

/// Red banner at the top of every screen after an engine panic. Cannot be dismissed.
pub fn stopped_banner(app: &App) -> Option<El<'_>> {
    let t = app.t;
    let m = app.faults.stopped.as_ref()?;
    Some(
        container(
            label(
                format!("The engine stopped: {m}. Restart the app."),
                TS_SM,
                t.text_on_accent,
            )
            .font(UI_BOLD),
        )
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| boxed(t.danger, t.danger, 0.0))
        .into(),
    )
}

/// One dismissible line after a start that recovered something.
pub fn recovery_notice(app: &App) -> Option<El<'_>> {
    let t = app.t;
    let s = app.faults.recovery.as_ref()?;
    Some(
        container(
            row![
                label(s.clone(), TS_SM, t.text),
                grow(),
                btn_sm(
                    &t,
                    "Show",
                    Btn::Default,
                    Some(Message::Fault(FaultMsg::ShowRecovery))
                ),
                btn_sm(
                    &t,
                    "Dismiss",
                    Btn::Ghost,
                    Some(Message::Fault(FaultMsg::DismissRecovery))
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_raised, t.border, 0.0))
        .into(),
    )
}

/// Bottom strip: the newest error as a toast (agent and text, "Details") and the count badge that
/// opens the drawer. Absent while the floor has no error.
pub fn strip(app: &App) -> Option<El<'_>> {
    let t = app.t;
    let floor = app.active_floor_id();
    let n = app.faults.count(floor);
    if n == 0 {
        return None;
    }
    let mut r = row![].spacing(SP_2).align_y(Alignment::Center);
    let mut col = column![].spacing(SP_1);
    if let Some(f) = app.faults.toast.as_ref().filter(|f| Some(f.floor) == floor) {
        let c = if f.view.is_error { t.danger } else { t.warn };
        r = r
            .push(label(if f.view.is_error { "⚠" } else { "•" }, TS_SM, c))
            .push(bold(who(app, f), TS_SM, t.text))
            .push(label(ellipsize(&f.view.text, 140), TS_SM, t.text_muted))
            .push(grow())
            .push(btn_sm(
                &t,
                "Details",
                Btn::Ghost,
                Some(Message::Fault(FaultMsg::ToggleDetails)),
            ))
            .push(btn_sm(
                &t,
                "Dismiss",
                Btn::Ghost,
                Some(Message::Fault(FaultMsg::DismissToast)),
            ));
        col = col.push(r);
        if app.faults.details {
            col = col.push(mono(details_line(&f.view), TS_XS, t.text_faint));
        }
        r = row![].spacing(SP_2).align_y(Alignment::Center);
    }
    let badge = btn_sm(
        &t,
        format!("⚠ {n} error{}", if n == 1 { "" } else { "s" }),
        if app.faults.drawer {
            Btn::Selected
        } else {
            Btn::Default
        },
        Some(Message::Fault(FaultMsg::ToggleDrawer)),
    );
    r = r.push(grow()).push(badge);
    col = col.push(r);
    Some(
        container(col)
            .padding(Padding::from([SP_1, SP_4]))
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_raised, t.border, 0.0))
            .into(),
    )
}

/// The newest 50 errors of this floor, opened from the strip.
pub fn drawer(app: &App) -> El<'_> {
    let t = app.t;
    let floor = app.active_floor_id();
    let list = app.faults.of(floor);
    let mut rows = column![].spacing(SP_1);
    if list.is_empty() {
        rows = rows.push(label("No errors on this folder.", TS_SM, t.text_muted));
    }
    for f in list {
        let c = if f.view.is_error { t.danger } else { t.warn };
        rows = rows.push(
            container(
                column![
                    row![
                        label(if f.view.is_error { "error" } else { "warn" }, TS_XS, c)
                            .font(UI_BOLD),
                        bold(who(app, f), TS_SM, t.text),
                        grow(),
                        mono(f.view.time.clone(), TS_XS, t.text_faint),
                    ]
                    .spacing(SP_2),
                    label(f.view.text.clone(), TS_SM, t.text),
                    mono(f.view.code.clone(), TS_XS, t.text_faint),
                ]
                .spacing(2),
            )
            .padding(SP_2)
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_app, t.border, R_SM)),
        );
    }
    let panel = container(
        column![
            row![
                bold("Errors", TS_MD, t.text),
                grow(),
                btn_sm(
                    &t,
                    "Clear",
                    Btn::Ghost,
                    Some(Message::Fault(FaultMsg::ClearAll))
                ),
                btn_sm(
                    &t,
                    "Close",
                    Btn::Default,
                    Some(Message::Fault(FaultMsg::CloseDrawer))
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
            scrollable(rows).height(Length::Fill),
        ]
        .spacing(SP_2),
    )
    .padding(SP_3)
    .width(Length::Fixed(480.0))
    .height(Length::Fixed(420.0))
    .style(move |_| boxed(t.bg_raised, t.border_strong, R_LG));
    container(column![Space::new().height(Length::Fill), panel])
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .padding(Padding::from([SP_8, SP_4]))
        .into()
}
