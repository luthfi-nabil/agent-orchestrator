//! S11 Connections (mockup `design/connections.html`; plan-m8.md M8-F03). Machine wide, shared by
//! every open folder: the saved secrets by name (a value is write-only), the helper command that
//! passes one to a command without printing it, and the webhook listener with its port box.
//! No Slack part: it is not in version 1.

use iced::widget::{column, container, opaque, row, scrollable, stack};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::automations::*;
use crate::screens::automations::{field, input};
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

fn m(a: AutoMsg) -> Message {
    Message::Auto(a)
}

fn secret_row<'a>(t: &Tokens, s: &SecretRow) -> El<'a> {
    let mut name = row![mono(s.name.clone(), TS_SM, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if s.warning.is_some() {
        name = name.push(tag("API-key name", t.warn));
    }
    let mut c = column![name].spacing(2);
    if let Some(w) = &s.warning {
        c = c.push(label(w.clone(), TS_XS, t.warn));
    }
    container(
        row![
            container(c).width(Length::Fill),
            btn_sm(
                t,
                "Replace",
                Btn::Default,
                Some(m(AutoMsg::SecretReplace(s.name.clone())))
            ),
            btn_sm(
                t,
                "Delete",
                Btn::Danger,
                Some(m(AutoMsg::SecretDeleteAsk(s.name.clone())))
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_4]))
    .into()
}

fn secrets_panel<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let conn = &app.auto.conn;
    let mut list = column![].spacing(0);
    if conn.secrets.is_empty() {
        list = list.push(
            empty_state(
                &t,
                "No secrets saved yet",
                "A secret is passed to a command without being printed. Add one, then use the helper below.",
                Some(("Add secret", Message::Auto(AutoMsg::SecretAdd))),
            ),
        );
    }
    for s in &conn.secrets {
        list = list.push(secret_row(&t, s)).push(hline(&t));
    }
    let head = row![
        column![
            section_title(&t, "Secrets"),
            label("Saved in Windows Credential Manager. The list shows names only; a value is never shown again.", TS_XS, t.text_muted),
        ]
        .spacing(2),
        grow(),
        btn(&t, "＋ Add secret", Btn::Primary, Some(m(AutoMsg::SecretAdd))),
    ]
    .align_y(Alignment::Center)
    .spacing(SP_3);
    let help = column![
        label("Pass a secret to a command without printing it:", TS_SM, t.text),
        mono(
            format!("{} secret run GITHUB_TOKEN -- gh pr list", am_engine::helper::secret_command()),
            TS_SM,
            t.text_muted
        ),
        label(
            "Every agent can use every secret; each use is written to the event log by name. The value is masked wherever the app writes text, but a program that prints its own environment still shows it.",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_1);
    panel(
        &t,
        column![
            container(head).padding(SP_4),
            hline(&t),
            list,
            container(help).padding(SP_4)
        ],
    )
}

fn listener_panel<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let conn = &app.auto.conn;
    let ui = &app.auto.ui;
    let (color, word) = match &conn.listener {
        Listener::Listening(_) => (t.ok, "listening"),
        Listener::Failed { .. } => (t.danger, "cannot listen"),
        Listener::Off => (t.text_faint, "off"),
    };
    let t2 = t;
    let port_box = undo_input(
        UndoKey::new("connections.port", ""),
        "4319",
        &ui.port_text,
        |s| m(AutoMsg::PortText(s)),
    )
    .on_submit(m(AutoMsg::PortApply))
    .font(MONO)
    .size(TS_MD)
    .width(Length::Fixed(110.0))
    .padding(Padding::from([6.0, SP_3]))
    .style(move |_, s| input_style(&t2, s, ui.port_error.is_some()));
    let changed = ui.port_text.trim() != conn.port.to_string();
    let mut body = column![
        row![tag(word, color), label(listener_text(&conn.listener), TS_SM, t.text)]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        field(
            &t,
            "Port",
            row![port_box, btn(&t, "Apply", Btn::Default, changed.then(|| m(AutoMsg::PortApply)))]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            Some("1024 to 65535. The listener restarts on a new port within a few seconds.".into()),
            ui.port_error.clone(),
        ),
        label(
            "It listens on 127.0.0.1 only, while at least one webhook is switched on in any open folder. The app never picks another port by itself. To reach it from outside, run your own tunnel to this port.",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_3);
    if let Some(n) = &ui.notice {
        body = body.push(label(n.clone(), TS_SM, t.ok));
    }
    if let Listener::Failed { port, reason } = &conn.listener {
        body = body.push(callout(
            &t,
            CalloutKind::Danger,
            "!",
            label(
                format!("Port {port} could not be used ({reason}). Webhooks answer nothing until it is free or you pick another port."),
                TS_SM,
                t.text,
            ),
        ));
    }
    panel(
        &t,
        column![
            container(
                column![
                    section_title(&t, "Webhook listener"),
                    label(
                        "Receives the calls that start webhook work.",
                        TS_XS,
                        t.text_muted
                    )
                ]
                .spacing(2)
            )
            .padding(SP_4),
            hline(&t),
            container(body).padding(SP_4)
        ],
    )
}

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let page = column![
        column![
            page_title(&t, "Connections"),
            label(
                "Secrets for commands, and the listener that receives webhook calls. Both are for this PC, shared by every open folder.",
                TS_SM,
                t.text_muted
            ),
        ]
        .spacing(SP_1),
        scrollable(column![secrets_panel(app), listener_panel(app)].spacing(SP_4)).height(Length::Fill),
    ]
    .spacing(SP_4);
    let base: Element<'_, Message> = container(page)
        .padding(SP_5)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    match crate::screens::automations::dialog(app) {
        Some(dlg) => {
            let scrim = t.scrim;
            stack![
                base,
                opaque(
                    container(dlg)
                        .center(Length::Fill)
                        .padding(SP_6)
                        .style(move |_| fill(scrim))
                )
            ]
            .into()
        }
        None => base,
    }
}

pub fn secret_dialog<'a>(app: &'a App, f: &'a SecretForm) -> El<'a> {
    let t = app.t;
    let title = if f.replace {
        "Replace secret"
    } else {
        "Add secret"
    };
    let name: El<'_> = if f.replace {
        mono(f.name.clone(), TS_MD, t.text).into()
    } else {
        input(
            &t,
            app.undo_scope(""),
            &f.name,
            "GITHUB_TOKEN",
            AutoMsg::SecretName,
            f.tried && f.name_error().is_some(),
        )
    };
    let t2 = t;
    let invalid = f.tried && f.value_error().is_some();
    // A secret: no undo history, and Ctrl+Z does nothing in it.
    let value = plain_input("secret value", "the value", &f.value)
        .on_input(|s| m(AutoMsg::SecretValue(s)))
        .on_submit(m(AutoMsg::FSave))
        .secure(true)
        .size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .style(move |_, s| input_style(&t2, s, invalid));
    let mut body = column![
        field(
            &t,
            "Name",
            name,
            Some("Letters, digits and underscores; this is the variable the command sees.".into()),
            if f.tried { f.name_error() } else { None },
        ),
        field(
            &t,
            "Value",
            value,
            Some("At least 8 characters. It is written once and never shown again.".into()),
            if f.tried { f.value_error() } else { None },
        ),
    ]
    .spacing(SP_3);
    if let Some(w) = f.warning() {
        body = body.push(callout(&t, CalloutKind::Warn, "!", label(w, TS_SM, t.text)));
    }
    let (bg, line) = (t.bg_surface, t.border_strong);
    container(
        column![
            bold(title, TS_LG, t.text),
            body,
            row![
                grow(),
                btn(&t, "Cancel", Btn::Default, Some(m(AutoMsg::Close))),
                btn(&t, "Save", Btn::Primary, Some(m(AutoMsg::FSave))),
            ]
            .spacing(SP_2),
        ]
        .spacing(SP_3),
    )
    .padding(SP_5)
    .width(Length::Fixed(500.0))
    .style(move |_| boxed(bg, line, R_LG))
    .into()
}
