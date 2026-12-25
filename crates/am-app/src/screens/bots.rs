//! M28 §5, US-1 and US-2. App-wide settings, including when no project is open.
mod access;
pub(crate) mod control;
use crate::app::{App, Message, Screen};
use crate::bots::{Action, Bots};
use crate::bridge::*;
use crate::theme::*;
use crate::ui::*;
use iced::widget::{column, container, row, scrollable, Column};
use iced::{Alignment, Length};
use std::sync::Arc;

fn msg(a: Action) -> Message {
    Message::Bots(a)
}

fn action<'a>(t: &Tokens, name: impl Into<String>, kind: Btn, a: Action) -> El<'a> {
    control::button(t, name.into(), kind, Some(msg(a)))
}

fn time(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%d %b %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "Unknown time".into())
}

fn guide(p: Platform) -> &'static str {
    match p {
        Platform::Telegram=>"Create a bot with /newbot in BotFather. Use private chats only. No group permissions needed. Remove any webhook and stop other pollers. For phone verification, share your own contact with the bot and confirm the ID here.",
        Platform::Discord=>"Create a bot in the Discord Developer Portal. Copy the application ID and reset the bot token. Install with bot and applications.commands. Allow bot DMs and use Gateway for DM commands. Leave elevated permissions and privileged intents off.",
        Platform::Slack=>"Create a Slack app for one workspace. Enable Socket Mode, interactivity and app DMs. Give the app token connections:write and the bot commands, im:read, chat:write and users:read. Register /am and the slash commands. Install or reinstall after scope changes. Use /am help for command conflicts."
    }
}

fn state(c: &CardView, t: Tokens) -> (String, iced::Color) {
    match &c.state {
        BotState::Off => ("Off".into(), t.text_muted),
        BotState::Connecting => ("Connecting…".into(), t.warn),
        BotState::Connected => (
            format!("Connected · {}", c.identity.as_deref().unwrap_or("Bot")),
            t.ok,
        ),
        BotState::Error { reason, retry_at } => {
            let next = retry_at
                .map(|at| format!("Retry at {}", time(at)))
                .unwrap_or_else(|| "Check setup and credentials.".into());
            (format!("Error · {reason} · {next}"), t.danger)
        }
    }
}

fn field<'a>(t: Tokens, p: Platform, app: bool, secret: Option<&Arc<BotSecret>>) -> El<'a> {
    let name = if app { "App-level token" } else { "Bot token" };
    // Keep both paste and typing out of the undo recorder. Iced secure also disables copy/cut.
    column![
        label(name, TS_SM, t.text_muted),
        plain_input("bot credential", name, secret.map_or("", |s| s.expose()))
            .id(format!("bot-{}-{app}", p.label()))
            .secure(true)
            .on_input(move |v| msg(Action::Token(p, app, Arc::new(BotSecret::new(v)))))
            .style(move |_, s| input_style(&t, s, false))
            .size(TS_MD)
            .padding(SP_2)
    ]
    .spacing(SP_1)
    .into()
}

fn credentials<'a>(t: Tokens, b: &'a Bots, c: &CardView) -> El<'a> {
    let p = c.platform;
    if b.remove == Some(p) {
        return column![
            label(
                format!(
                    "Disconnect {} and delete saved credentials and access entries?",
                    p.label()
                ),
                TS_SM,
                t.danger
            ),
            row![
                action(&t, "Confirm removal", Btn::Danger, Action::ConfirmRemove(p)),
                action(&t, "Keep", Btn::Default, Action::Cancel)
            ]
            .spacing(SP_2)
            .wrap()
        ]
        .spacing(SP_2)
        .into();
    }
    if c.configured && b.editing != Some(p) {
        return row![
            tag("Saved", t.ok),
            action(&t, "Replace", Btn::Default, Action::Edit(p)),
            action(&t, "Remove", Btn::Danger, Action::Remove(p))
        ]
        .align_y(Alignment::Center)
        .spacing(SP_2)
        .wrap()
        .into();
    }
    let empty = crate::bots::Draft::default();
    let draft = if b.editing == Some(p) {
        &b.draft
    } else {
        &empty
    };
    let mut form = column![field(t, p, false, draft.token.as_ref())].spacing(SP_2);
    if p == Platform::Slack {
        form = form.push(field(t, p, true, draft.app_token.as_ref()));
    }
    if p == Platform::Discord {
        form = form
            .push(label("Application ID · public", TS_SM, t.text_muted))
            .push(
                plain_input(
                    "Discord application ID",
                    "Application ID",
                    &draft.application_id,
                )
                .on_input(move |v| msg(Action::Application(p, v)))
                .size(TS_MD)
                .padding(SP_2)
                .style(move |_, s| input_style(&t, s, false)),
            );
    }
    let mut buttons = row![control::button(
        &t,
        "Save".into(),
        Btn::Primary,
        draft.ready(p).then(|| msg(Action::Store(p)))
    )]
    .spacing(SP_2);
    if b.editing == Some(p) {
        buttons = buttons.push(action(&t, "Cancel", Btn::Ghost, Action::Cancel));
    }
    form.push(buttons).into()
}

fn card<'a>(t: Tokens, b: &'a Bots, c: &'a CardView) -> El<'a> {
    let p = c.platform;
    let (status, color) = state(c, t);
    let mut body = column![
        row![
            bold(p.label(), TS_LG, t.text),
            grow(),
            control::button(
                &t,
                if c.enabled {
                    if c.state == BotState::Connecting {
                        "Cancel"
                    } else {
                        "Disable"
                    }
                } else {
                    "Enable"
                }
                .into(),
                if c.enabled {
                    Btn::Default
                } else {
                    Btn::Primary
                },
                (c.configured || c.enabled).then(|| msg(Action::Enable(p, !c.enabled)))
            )
        ]
        .align_y(Alignment::Center),
        bold(status, TS_SM, color),
        label(
            match p {
                Platform::Telegram => "Long polling",
                Platform::Discord => "Gateway · Slash commands",
                Platform::Slack => "Socket Mode · Slash commands",
            },
            TS_XS,
            t.text_muted
        ),
    ]
    .spacing(SP_2);
    if !c.scopes.is_empty() {
        body = body.push(label(c.scopes.join(" · "), TS_XS, t.text_muted));
    }
    body = body.push(action(
        &t,
        if b.guide == Some(p) {
            "Hide guide"
        } else {
            "Setup guide"
        },
        Btn::Ghost,
        Action::Guide(p),
    ));
    if b.guide == Some(p) {
        body=body.push(label(guide(p),TS_SM,t.text))
            .push(label("Paste credentials below. Test, then re-enter to save. Enable and send /help by DM to discover your ID. Add that ID under Manage access, then send /help again.",TS_SM,t.text_muted));
    }
    body = body.push(hline(&t)).push(credentials(t, b, c));
    let ready = if b.editing == Some(p) {
        b.draft.ready(p)
    } else {
        c.configured
    };
    body = body.push(
        row![
            control::button(
                &t,
                if b.testing(p) {
                    "Testing…"
                } else {
                    "Test connection"
                }
                .into(),
                Btn::Default,
                (ready && !b.testing(p)).then(|| msg(Action::Test(p)))
            ),
            action(&t, "Manage access →", Btn::Ghost, Action::Access(p))
        ]
        .spacing(SP_2)
        .wrap(),
    );
    if let Some(result) = b.tests.get(&p) {
        let (s, color) = match result {
            Ok(name) => (format!("Test passed · {name}"), t.ok),
            Err(e) => (format!("Test failed · {e}"), t.danger),
        };
        body = body.push(label(s, TS_SM, color));
    }
    let count = b.view.grants.iter().filter(|g| g.platform == p).count();
    if count == 0 {
        body = body.push(label(
            "Empty allow list. All commands are rejected.",
            TS_SM,
            t.warn,
        ));
    } else {
        body = body.push(label(format!("{count} on allow list"), TS_SM, t.text_muted));
    }
    panel(&t, container(body).padding(SP_4).width(Length::Fill))
}

fn setup(app: &App) -> El<'_> {
    let t = app.t;
    let b = &app.bots;
    let mut cards = Column::new().spacing(SP_3);
    let wide = app.win_size.width >= W_SIDEBAR + 1010.0;
    if wide {
        let mut line = row![].spacing(SP_3);
        for c in &b.view.cards {
            line = line.push(container(card(t, b, c)).width(Length::FillPortion(1)));
        }
        cards = cards.push(line);
    } else {
        for c in &b.view.cards {
            cards = cards.push(card(t, b, c));
        }
    }
    column![
        label("Across all projects · Direct messages only · Keep this PC awake and Agent Monitor open.",TS_SM,t.text_muted),
        panel(&t,container(column![
            bold("Before you connect",TS_MD,t.warn),
            label("Programs running under the same Windows account can read saved tokens in Credential Manager. Platform servers can see project names, card titles and agent answers. Telegram bot chats lack end-to-end encryption.",TS_SM,t.text),
            label("Operators can prompt agents that skip permission checks. With an empty allow list, you can enable a bot to discover your ID.",TS_SM,t.text),
        ].spacing(SP_1)).padding(SP_3)),
        cards,
        label("Test checks identity without enabling the bot or registering commands. Testing clears new input. Tab and Shift+Tab move focus. Enter activates a control. Esc cancels editing.",TS_SM,t.text_muted),
    ].spacing(SP_3).into()
}

pub fn view(app: &App) -> El<'_> {
    let t = app.t;
    let b = &app.bots;
    let mut header = row![
        page_title(&t, "Connections"),
        grow(),
        action(&t, "Refresh", Btn::Default, Action::Refresh),
        action(&t, "Disable all", Btn::Danger, Action::DisableAll)
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if app.tabs.is_empty() {
        header = header.push(btn_sm(
            &t,
            "Welcome",
            Btn::Ghost,
            Some(Message::Nav(Screen::Agents)),
        ));
    }
    let mut lines = column![header.wrap()].spacing(SP_2);
    let mut links = row![action(
        &t,
        "Bots",
        if b.access.is_none() {
            Btn::Selected
        } else {
            Btn::Default
        },
        Action::Home
    )]
    .spacing(SP_2);
    if let Some(p) = b.access {
        for v in Platform::ALL {
            links = links.push(action(
                &t,
                format!("{} access", v.label()),
                if v == p { Btn::Selected } else { Btn::Default },
                Action::Access(v),
            ));
        }
    } else {
        links = links.push(action(&t, "Bot events", Btn::Ghost, Action::Audit(true)));
        if app.floor.is_some() {
            links = links.push(btn_sm(
                &t,
                "Secrets & webhooks",
                Btn::Ghost,
                Some(Message::Nav(Screen::Connections)),
            ));
        }
    }
    lines = lines.push(links.wrap());
    if let Some(note) = &b.notice {
        lines = lines.push(bold(note.clone(), TS_SM, t.warn));
    }
    let body = if let Some(p) = b.access {
        access::view(app, p)
    } else {
        setup(app)
    };
    column![
        container(lines).padding(SP_3),
        hline(&t),
        scrollable(container(body).width(Length::Fill).padding(SP_3))
            .id("bot-scroll")
            .height(Length::Fill)
    ]
    .width(Length::Fill)
    .into()
}

pub fn audit(app: &App) -> El<'_> {
    let t = app.t;
    let mut head = row![
        page_title(&t, "Event log"),
        tag("Bots · all projects", t.accent),
        grow(),
        control::button(
            &t,
            "Connections".into(),
            Btn::Default,
            Some(Message::Nav(Screen::Bots))
        )
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if !app.tabs.is_empty() {
        head = head.push(action(
            &t,
            "Project events",
            Btn::Default,
            Action::Audit(false),
        ));
    }
    let mut rows = column![].spacing(SP_2);
    if app.bots.view.audit.is_empty() {
        rows = rows.push(label("No bot events.", TS_SM, t.text_muted));
    }
    for event in &app.bots.view.audit {
        let sender = event.platform.queue_label(&event.sender_id);
        let verb = format!("{:?}", event.verb).to_lowercase();
        let item = event.item_id.as_deref().unwrap_or("");
        rows = rows.push(
            column![
                mono(
                    format!(
                        "{}   {sender}   /{}   {:?}   {}",
                        time(event.time),
                        verb,
                        event.outcome,
                        event.reason
                    ),
                    TS_SM,
                    t.text
                ),
                label(
                    format!("{}   {item}", event.agent_id.as_deref().unwrap_or("")),
                    TS_XS,
                    t.text_muted
                ),
                hline(&t)
            ]
            .spacing(SP_1),
        );
    }
    column![head.wrap(), scrollable(rows).height(Length::Fill)]
        .spacing(SP_3)
        .padding(SP_4)
        .width(Length::Fill)
        .into()
}
