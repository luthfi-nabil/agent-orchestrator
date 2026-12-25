//! M28 allow list. A handle may locate a candidate. Only a confirmed platform ID grants access.
use super::*;
use crate::bots::{Editor, Kind};
use iced::widget::column;

fn phone_hint(p: Platform) -> &'static str {
    match p {
        Platform::Telegram => {
            "Share your own contact in a private chat, then verify the observed ID here."
        }
        Platform::Discord => "Phone unavailable. Discord bots cannot read phone numbers.",
        Platform::Slack => "Phone unavailable. A profile phone does not prove ownership.",
    }
}

fn identity(g: &Grant) -> String {
    match &g.identity {
        Principal::UserId(s) => format!("User ID {s}"),
        Principal::Username(s) => format!("@{s}"),
        Principal::Phone(hint) => format!("Phone {hint}"),
    }
}

fn editor<'a>(t: Tokens, b: &'a Bots, p: Platform, e: &'a Editor) -> El<'a> {
    let mut form = column![bold(
        if e.original.is_some() {
            "Edit access"
        } else {
            "New entry"
        },
        TS_LG,
        t.text
    )]
    .spacing(SP_2);
    if let Some(grant) = &e.original {
        form = form.push(label(identity(grant), TS_MD, t.text)).push(label(
            "To change the identity, revoke this entry and add a new one.",
            TS_SM,
            t.text_muted,
        ));
    } else {
        let mut types = row![].spacing(SP_2);
        for (kind, title) in [
            (Kind::Id, "User ID"),
            (Kind::Username, "Username"),
            (Kind::Phone, "Phone"),
        ] {
            types = types.push(control::button(
                &t,
                title.into(),
                if e.kind == kind {
                    Btn::Selected
                } else {
                    Btn::Default
                },
                (kind != Kind::Phone || p == Platform::Telegram).then(|| msg(Action::Kind(kind))),
            ));
        }
        let hint = match e.kind {
            Kind::Id => "User ID (recommended)",
            Kind::Username => "Exact username",
            Kind::Phone => "+ and country code, then number",
        };
        form = form
            .push(types.wrap())
            .push(label(hint, TS_SM, t.text_muted))
            .push(
                plain_input("may hold Telegram contact", hint, &e.value)
                    .secure(e.kind == Kind::Phone)
                    .id("bot-principal")
                    .on_input(|v| msg(Action::Identity(Arc::new(BotSecret::new(v)))))
                    .size(TS_MD)
                    .style(move |_, s| input_style(&t, s, false))
                    .padding(SP_2),
            );
        if e.kind == Kind::Username {
            form = form.push(label(
                "The username will be locked to the first ID you confirm.",
                TS_SM,
                t.warn,
            ));
        }
    }
    form = form.push(label(phone_hint(p), TS_SM, t.text_muted)).push(
        row![
            action(
                &t,
                "View",
                if e.access == Access::View {
                    Btn::Selected
                } else {
                    Btn::Default
                },
                Action::Role(Access::View)
            ),
            action(
                &t,
                "Operator",
                if e.access == Access::Operator {
                    Btn::Selected
                } else {
                    Btn::Default
                },
                Action::Role(Access::Operator)
            )
        ]
        .spacing(SP_2),
    );
    if e.access == Access::Operator {
        form=form.push(label("Can send prompts and request summaries. Agents may skip permission checks and act without further approval.",TS_SM,t.warn))
            .push(check(t,"I accept this risk",e.risk,Action::Risk));
    } else {
        form = form.push(label(
            "Can view project status, agents, usage and queues.",
            TS_SM,
            t.text_muted,
        ));
    }
    form = form
        .push(hline(&t))
        .push(bold("Projects", TS_MD, t.text))
        .push(check(
            t,
            "All open projects, including future ones",
            e.all,
            Action::All,
        ));
    if !e.all {
        if b.view.projects.is_empty() {
            form = form.push(label(
                "No projects open. Open a folder to select it.",
                TS_SM,
                t.text_muted,
            ));
        }
        for project in &b.view.projects {
            form = form.push(check(
                t,
                &project.label,
                e.projects.contains(&project.opaque_id),
                Action::Project(project.opaque_id.clone()),
            ));
        }
        for id in &e.projects {
            if !b.view.projects.iter().any(|v| v.opaque_id == *id) {
                form = form.push(check(
                    t,
                    &format!("Closed project · {id}"),
                    true,
                    Action::Project(id.clone()),
                ));
            }
        }
        if e.projects.is_empty() {
            form = form.push(label(
                "No selection gives access to zero projects.",
                TS_SM,
                t.warn,
            ));
        }
    }
    let valid = e.grant(p);
    if let Err(reason) = valid.as_ref() {
        form = form.push(label(*reason, TS_SM, t.warn));
    }
    form = form.push(
        row![
            control::button(
                &t,
                "Save entry".into(),
                Btn::Primary,
                valid.is_ok().then(|| msg(Action::Save))
            ),
            action(&t, "Cancel", Btn::Default, Action::Cancel)
        ]
        .spacing(SP_2),
    );
    panel(&t, container(form).padding(SP_4))
}

fn check<'a>(t: Tokens, name: &str, on: bool, a: Action) -> El<'a> {
    action(
        &t,
        format!("{} {name}", if on { "☑" } else { "☐" }),
        if on { Btn::Selected } else { Btn::Default },
        a,
    )
}

fn binding<'a>(t: Tokens, g: &Grant, c: &Candidate) -> El<'a> {
    let expired = c.expires <= chrono::Utc::now().timestamp();
    let mismatch = g.bound_id.as_ref().is_some_and(|id| id != &c.observed_id);
    let mut buttons = row![].spacing(SP_2);
    let desc = if mismatch {
        format!("Owner changed · Access denied. Expected ID {}, observed {}. The original ID keeps access.",g.bound_id.as_deref().unwrap_or_default(),c.observed_id)
    } else if expired {
        "Verification expired. Send another command.".into()
    } else {
        if g.bound_id.is_none() {
            buttons = buttons.push(action(
                &t,
                "Confirm ID",
                Btn::Primary,
                Action::Bind(c.clone(), true),
            ));
        }
        format!("Verify ID {} on this PC by {}. The first command was rejected. Send it again after confirmation.",c.observed_id,time(c.expires))
    };
    if !expired {
        buttons = buttons.push(action(
            &t,
            if mismatch { "Dismiss" } else { "Reject" },
            Btn::Default,
            Action::Bind(c.clone(), false),
        ));
    }
    column![
        bold(desc, TS_SM, if mismatch { t.danger } else { t.warn }),
        buttons.wrap()
    ]
    .spacing(SP_2)
    .into()
}

fn entry<'a>(t: Tokens, b: &Bots, g: &Grant) -> El<'a> {
    let mut details = column![bold(identity(g), TS_MD, t.text)].spacing(SP_2);
    if let Some(id) = &g.bound_id {
        details = details.push(mono(format!("Verified ID {id}"), TS_SM, t.ok));
    } else if !matches!(&g.identity, Principal::UserId(_)) {
        details = details.push(label(
            "Pending identity check · Access denied",
            TS_SM,
            t.warn,
        ));
    }
    let scope = if g.all {
        "All projects, including future ones".to_string()
    } else if g.projects.is_empty() {
        "No projects".into()
    } else {
        g.projects
            .iter()
            .map(|id| {
                b.view
                    .projects
                    .iter()
                    .find(|v| v.opaque_id == *id)
                    .map_or("Closed project", |p| p.label.as_str())
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    details = details.push(label(
        format!("{:?} · {scope}", g.access),
        TS_SM,
        t.text_muted,
    ));
    for c in b
        .view
        .candidates
        .iter()
        .filter(|c| c.platform == g.platform && c.id == g.id)
    {
        details = details.push(binding(t, g, c));
    }
    if b.revoke.as_ref() == Some(&g.id) {
        details = details
            .push(label(
                "Block the next command and cancel pending confirmations?",
                TS_SM,
                t.warn,
            ))
            .push(
                row![
                    action(
                        &t,
                        "Confirm revoke",
                        Btn::Danger,
                        Action::ConfirmRevoke(g.id.clone())
                    ),
                    action(&t, "Keep", Btn::Default, Action::Cancel)
                ]
                .spacing(SP_2)
                .wrap(),
            );
    } else {
        details = details.push(
            row![
                action(&t, "Edit", Btn::Default, Action::EditGrant(g.clone())),
                action(&t, "Revoke", Btn::Danger, Action::Revoke(g.id.clone()))
            ]
            .spacing(SP_2)
            .wrap(),
        );
    }
    details.into()
}

pub(super) fn view(app: &App, p: Platform) -> El<'_> {
    let t = app.t;
    let b = &app.bots;
    let mut list=column![
        row![bold("Allow list",TS_LG,t.text),grow(),action(&t,"New entry",Btn::Primary,Action::New(String::new()))].align_y(Alignment::Center),
        label("Only verified IDs can run commands in DMs. Verify a matching username or Telegram contact within five minutes.",TS_SM,t.text_muted),
    ].spacing(SP_3);
    if !b.view.grants.iter().any(|g| g.platform == p) {
        list = list.push(label(
            "Empty allow list. Every command is rejected.",
            TS_SM,
            t.warn,
        ));
    }
    for g in b.view.grants.iter().filter(|g| g.platform == p) {
        list = list.push(hline(&t)).push(entry(t, b, g));
    }
    let mut denied=column![bold("Rejected attempts",TS_LG,t.text),label("An unknown user gets their ID at most once per hour. Check it with the person before adding it.",TS_SM,t.text_muted)].spacing(SP_2);
    if !b.view.attempts.iter().any(|a| a.platform == p) {
        denied = denied.push(label("No recent attempts.", TS_SM, t.text_muted));
    }
    for a in b.view.attempts.iter().filter(|a| a.platform == p) {
        denied = denied
            .push(hline(&t))
            .push(label(
                format!("{} · {}", time(a.time), a.reason),
                TS_SM,
                t.text_muted,
            ))
            .push(mono(a.id.clone(), TS_SM, t.text))
            .push(action(
                &t,
                "Add this ID",
                Btn::Default,
                Action::New(a.id.clone()),
            ));
    }
    let body = column![
        panel(&t, container(list).padding(SP_4)),
        panel(&t, container(denied).padding(SP_4))
    ]
    .spacing(SP_3);
    if let Some(e) = &b.editor {
        if app.win_size.width > W_SIDEBAR + 780. {
            return row![
                container(body).width(Length::FillPortion(1)),
                container(editor(t, b, p, e)).width(Length::FillPortion(1))
            ]
            .spacing(SP_3)
            .into();
        }
        column![editor(t, b, p, e), body].spacing(SP_3).into()
    } else {
        body.into()
    }
}
