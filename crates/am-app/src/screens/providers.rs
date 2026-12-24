//! S12 Providers settings (mockup: design/providers.html). App-wide: one `app.json` for every
//! tab. Per provider: launch command, skip-permission flag, default model, extra arguments,
//! login check with "Test login", brief-delivery check with "Test brief", capability record.

use iced::widget::{button, column, container, pick_list, row, scrollable, text_editor};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message, ProvEnvKind, ProvField};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

/// Variables removed from the child's environment so the CLI uses the subscription login.
pub const STRIPPED_ENV: [&str; 5] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
];

fn login_color(t: &Tokens, l: &LoginState) -> Color {
    match l {
        LoginState::LoggedIn => t.ok,
        LoginState::NotLoggedIn => t.danger,
        LoginState::Unverified => t.warn,
        LoginState::NoCheck | LoginState::NotInstalled => t.text_faint,
    }
}

fn brief_text(b: &BriefResult) -> (&'static str, bool) {
    match b {
        BriefResult::Confirmed(_) => ("confirmed", true),
        BriefResult::Unconfirmed(_) => ("unconfirmed", false),
        BriefResult::NotRun => ("not run", true),
    }
}

fn adapter_color(t: &Tokens, a: AdapterLevel) -> Color {
    match a {
        AdapterLevel::Verified => t.ok,
        AdapterLevel::Partly => t.warn,
        AdapterLevel::DocsOnly | AdapterLevel::Generic => t.text_faint,
    }
}

pub fn view<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let head = container(
        column![
            row![
                page_title(&t, "Providers"),
                label(
                    "Subscription CLIs the app runs in a terminal. No API keys. A per-agent command still overrides these defaults.",
                    TS_SM,
                    t.text_muted
                ),
            ]
            .spacing(SP_3)
            .align_y(Alignment::Center),
            label(
                "App-wide: saved in %APPDATA%\\AgentMonitor\\app.json, used by every tab.",
                TS_XS,
                t.text_faint
            ),
        ]
        .spacing(2),
    )
    .padding(Padding::from([SP_4, SP_6]));

    let checked = app
        .providers
        .iter()
        .map(|p| p.checked_at.clone())
        .max()
        .unwrap_or_default();
    let checking = app.providers.iter().any(|p| p.login_running);
    let refreshing = app.providers.iter().any(|p| p.models_refresh.running);
    let can_refresh_any = app.providers.iter().any(|p| p.can_refresh_models());

    // ---- overview table
    let th = |s: &'static str| label(s, TS_XS, t.text_faint).font(UI_BOLD);
    let hdr = row![
        container(th("PROVIDER")).width(Length::FillPortion(22)),
        container(th("COMMAND")).width(Length::FillPortion(18)),
        container(th("INSTALLED")).width(Length::FillPortion(14)),
        container(th("LOGIN")).width(Length::FillPortion(18)),
        container(th("BRIEF CHECK")).width(Length::FillPortion(14)),
        container(th("ADAPTER")).width(Length::FillPortion(16)),
        container(th("AGENTS")).width(Length::Fixed(60.0)),
    ]
    .spacing(SP_2)
    .padding(Padding::from([0.0, SP_3]))
    .height(Length::Fixed(28.0))
    .align_y(Alignment::Center);
    let mut rows = column![];
    for p in &app.providers {
        let sel = p.cfg.provider == app.prov_ui.selected;
        let name = p.cfg.provider.name();
        let cmd = if p.cfg.command.is_empty() {
            "set per agent".to_string()
        } else {
            p.cfg.command.clone()
        };
        let installed: Element<'_, Message> = match &p.version {
            Some(v) if v != "n/a" => label(format!("v{v}"), TS_SM, t.text).into(),
            Some(_) => label("n/a", TS_SM, t.text_faint).into(),
            None => label("not installed", TS_SM, t.text_faint).into(),
        };
        let login: Element<'_, Message> = if !p.installed() {
            label("—", TS_SM, t.text_faint).into()
        } else if p.login_running {
            label("checking…", TS_SM, t.accent).into()
        } else {
            label(p.login.label(), TS_SM, login_color(&t, &p.login)).into()
        };
        let brief: Element<'_, Message> = if !p.installed() {
            label("—", TS_SM, t.text_faint).into()
        } else if p.brief_running.is_some() {
            label("running…", TS_SM, t.accent).into()
        } else {
            let (s, ok) = brief_text(&p.brief);
            label(s, TS_SM, if ok { t.text_muted } else { t.danger }).into()
        };
        let cells = row![
            container(label(name, TS_SM, t.text)).width(Length::FillPortion(22)),
            container(mono(cmd, TS_SM, t.text_muted)).width(Length::FillPortion(18)),
            container(installed).width(Length::FillPortion(14)),
            container(login).width(Length::FillPortion(18)),
            container(brief).width(Length::FillPortion(14)),
            container(label(
                p.adapter.label(),
                TS_SM,
                adapter_color(&t, p.adapter)
            ))
            .width(Length::FillPortion(16)),
            container(label(p.agents.to_string(), TS_SM, t.text_muted)).width(Length::Fixed(60.0)),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center);
        let line = t.border;
        rows = rows.push(column![
            button(vcenter(cells))
                .width(Length::Fill)
                .height(Length::Fixed(36.0))
                .padding(Padding::from([0.0, SP_3]))
                .style(move |_, s| {
                    let mut st = button_style(&t, Btn::Row, s);
                    st.border.radius = 0.into();
                    st.border.width = 0.0;
                    if sel {
                        st.background = Some(iced::Background::Color(t.bg_selected));
                    }
                    st
                })
                .on_press(Message::ProvSelect(p.cfg.provider)),
            container(iced::widget::Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| fill(line)),
        ]);
    }
    let overview = panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Providers", TS_MD, t.text),
                    label(format!("last check {checked}"), TS_XS, t.text_faint),
                    grow(),
                    btn_sm(
                        &t,
                        if checking {
                            "↻ Checking…"
                        } else {
                            "↻ Check all"
                        },
                        Btn::Default,
                        (!checking).then_some(Message::Prov(ProviderCmd::CheckAll)),
                    ),
                    btn_sm(
                        &t,
                        if refreshing {
                            "↻ Refreshing models…"
                        } else {
                            "↻ Refresh all models"
                        },
                        Btn::Default,
                        (can_refresh_any && !refreshing)
                            .then_some(Message::Prov(ProviderCmd::RefreshAllModels)),
                    ),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center)
            ),
            hdr,
            hline(&t),
            rows,
        ],
    );

    let trust_text = if app.trust_folders {
        "On: the folder is marked trusted in Claude Code's own config before an agent starts, so no trust dialog appears."
    } else {
        "Off: the app does not touch Claude Code's config; the trust dialog is answered on screen."
    };
    let cont_text = if app.queue_continue_on_failure {
        "On: failed queue items stay marked Failed with Retry while subsequent queued items keep delivering."
    } else {
        "Off: a failed delivery pauses that agent's queue until retried or cancelled."
    };
    let trust = panel(
        &t,
        column![
            panel_head(&t, bold("Agent start & queue", TS_MD, t.text)),
            container(
                row![
                    switch(&t, app.trust_folders, Message::TrustFolders),
                    column![
                        label("Pre-trust agent folders (Claude Code)", TS_SM, t.text),
                        label(trust_text, TS_XS, t.text_muted),
                    ]
                    .spacing(2),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center)
            )
            .padding(Padding::from([SP_3, SP_4])),
            hline(&t),
            container(
                row![
                    switch(
                        &t,
                        app.queue_continue_on_failure,
                        Message::QueueContinueOnFailure
                    ),
                    column![
                        label("Continue queue on failed delivery", TS_SM, t.text),
                        label(cont_text, TS_XS, t.text_muted),
                    ]
                    .spacing(2),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center)
            )
            .padding(Padding::from([SP_3, SP_4])),
        ],
    );

    // ---- detail of the selected provider
    let Some(info) = app.provider(app.prov_ui.selected) else {
        return label("No provider.", TS_SM, t.text_faint).into();
    };
    let cfg = app
        .prov_ui
        .draft
        .clone()
        .unwrap_or_else(|| info.cfg.clone());
    let env_err = app.prov_ui.cli_env_err.is_some() || app.prov_ui.skip_env_err.is_some();
    let dirty = app.prov_ui.draft.as_ref().is_some_and(|d| *d != info.cfg) || env_err;
    let can_save = dirty && !env_err;
    let prov = info.cfg.provider;
    let is_custom = prov == Provider::Custom;

    let text = |ph: &'static str, v: &str, f: ProvField, mono_font: bool, on: bool| {
        let mut i = if on {
            undo_input(
                UndoKey::new("providers.field", format!("{prov:?}/{f:?}")),
                ph,
                v,
                move |s| Message::ProvEdit(f, s),
            )
        } else {
            plain_input("read-only field", ph, v)
        }
        .size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .style(move |_, s| input_style(&t, s, false));
        if mono_font {
            i = i.font(MONO);
        }
        i
    };
    let env_editor = |content: &'a text_editor::Content,
                      kind: ProvEnvKind,
                      ph: &'static str,
                      err: Option<&'a str>|
     -> Element<'a, Message> {
        let invalid = err.is_some();
        // The env editor can hold tokens: no undo history (plan-m27 4.2, Q7).
        let ed = plain_editor("provider environment can hold secrets", content)
            .placeholder(ph)
            .on_action(move |a| Message::ProvEnvEdit(kind, a))
            .font(MONO)
            .size(TS_MD)
            .height(Length::Fixed(72.0))
            .padding(Padding::from([SP_2, SP_3]))
            .style(move |_, s| editor_style(&t, s, invalid));
        if let Some(msg) = err {
            column![ed, label(msg.to_string(), TS_XS, t.danger)]
                .spacing(4)
                .into()
        } else {
            ed.into()
        }
    };
    let faint = |s: &'static str| -> Element<'_, Message> { label(s, TS_XS, t.text_faint).into() };

    let found = match (&info.path, is_custom) {
        (_, true) => "Command found on PATH: n/a (set per agent)".to_string(),
        (Some(p), _) => format!("Found on PATH: {p}"),
        (None, _) => "Not found on PATH".to_string(),
    };
    let model_pick = pick_list(
        info.models.clone(),
        info.models
            .iter()
            .find(|m| **m == cfg.default_model)
            .cloned(),
        |m| Message::ProvEdit(ProvField::Model, m),
    )
    .placeholder(if cfg.default_model.is_empty() {
        "Select model".to_string()
    } else if info.default_not_in_list() {
        format!("{} (not in latest list)", cfg.default_model)
    } else {
        cfg.default_model.clone()
    })
    .text_size(TS_MD)
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_, s| pick_style(&t, s))
    .menu_style(move |_| menu_style(&t));

    // HF-Model-Refresh: the button under the model list and the faint result line.
    let can_refresh = info.can_refresh_models();
    let refreshing_now = info.models_refresh.running;
    let refresh_note = if !can_refresh {
        ModelsRefresh::BUILT_IN_NOTE.to_string()
    } else if refreshing_now {
        "Refreshing…".to_string()
    } else {
        info.models_refresh.note.clone()
    };
    let refresh_note_color = if info.models_refresh.failed {
        t.danger
    } else {
        t.text_faint
    };
    let refresh_row = row![
        btn_sm(
            &t,
            if refreshing_now {
                "↻ Refreshing…"
            } else {
                "↻ Refresh models"
            },
            Btn::Default,
            (can_refresh && !refreshing_now)
                .then_some(Message::Prov(ProviderCmd::RefreshModels(cfg.provider))),
        ),
        label(refresh_note, TS_XS, refresh_note_color),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let mut env = row![].spacing(SP_1);
    for v in STRIPPED_ENV {
        env = env.push(
            container(mono(v, TS_XS, t.text_faint))
                .padding(Padding::from([1.0, 6.0]))
                .style(move |_| boxed(t.bg_raised, t.border, R_SM)),
        );
    }
    let launch = column![
        field(&t,
            "Command",
            Some(label(found, TS_XS, t.text_faint).into()),
            text(
                if is_custom { "e.g. my-agent --tty" } else { "" },
                &cfg.command,
                ProvField::Command,
                true,
                true
            )
            .into(),
        ),
        field(&t,
            "Skip-permission flag",
            Some(faint(
                "Added when an agent skips permissions (see the switches below, or the agent's own setting). Agents that do not skip ask, and the queue holds while a prompt waits."
            )),
            text("", &cfg.skip_flag, ProvField::Flag, true, true).into(),
        ),
        field(&t,
            "Skip-permission environment",
            Some(faint(
                "One KEY=VALUE per line (no shell quotes). Applied only when skipping permissions, e.g. OPENCODE_CONFIG_CONTENT={\"permission\":\"allow\"}."
            )),
            env_editor(
                &app.prov_ui.skip_env_editor,
                ProvEnvKind::Skip,
                "none",
                app.prov_ui.skip_env_err.as_deref(),
            ),
        ),
        field(
            &t,
            "Default model",
            None,
            column![model_pick, refresh_row].spacing(SP_1).into()
        ),
        field(&t,
            "Model arguments",
            Some(faint(
                "Argument template for the chosen model using $models (or $model), e.g. mini --model $models. Empty uses the provider's built-in flag."
            )),
            text("built-in flag", &cfg.model_args, ProvField::ModelArgs, true, true).into(),
        ),
        field(&t,
            "Brief at launch",
            Some(faint("Long briefs go in brief.md; the launch prompt points at it.")),
            text("", &info.brief_how, ProvField::Model, true, false).into(),
        ),
        field(&t,
            "Extra arguments",
            None,
            text("none", &cfg.extra_args, ProvField::ExtraArgs, true, true).into(),
        ),
        field(&t,
            "CLI environment variables",
            Some(faint(
                "One KEY=VALUE per line (no shell quotes; # comments allowed). Always applied; API key vars remain stripped unless allowed."
            )),
            env_editor(
                &app.prov_ui.cli_env_editor,
                ProvEnvKind::Cli,
                "none",
                app.prov_ui.cli_env_err.as_deref(),
            ),
        ),
        super::skip::section(app, info),
        steer_panel(&t, &cfg, prov, &text),
        cancel_panel(&t, &cfg, info, prov, &text),
        skills_field(&t, &cfg, &text),
        column![
            bold("Removed from the agent's environment", TS_SM, t.text),
            scrollable(env).direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(4).scroller_width(4)
            )),
            faint("So the CLI uses your subscription login. An agent can opt out in its own settings; an opt-out saved for this provider applies to every agent on it. Keys a CLI reads from its own files are not seen by the app."),
        ]
        .spacing(4),
        row![
            btn(&t, "Reset to defaults", Btn::Ghost, Some(Message::ProvReset)),
            grow(),
            btn(
                &t,
                "Discard",
                Btn::Default,
                dirty.then_some(Message::ProvDiscard)
            ),
            btn(&t, "Save", Btn::Primary, can_save.then_some(Message::ProvSave)),
        ]
        .spacing(SP_2),
    ]
    .spacing(SP_4);

    // login + brief checks
    let installed = info.installed();
    let result_box = |color: Color, head: String, detail: String| -> Element<'_, Message> {
        container(
            column![
                label(head, TS_SM, color).font(UI_BOLD),
                label(detail, TS_XS, t.text_muted)
            ]
            .spacing(2),
        )
        .padding(SP_3)
        .width(Length::Fill)
        .style(move |_| boxed(t.bg_raised, t.border, R_MD))
        .into()
    };
    let login_result: Element<'_, Message> = if !installed {
        result_box(
            t.text_faint,
            "Not installed".into(),
            format!(
                "{} was not found on PATH. Install it, then press ↻ Check all.",
                if cfg.command.is_empty() {
                    "The command"
                } else {
                    &cfg.command
                }
            ),
        )
    } else if info.login_running {
        result_box(t.accent, "Running login check…".into(), String::new())
    } else {
        result_box(
            login_color(&t, &info.login),
            info.login.label().to_string(),
            info.login_detail.clone(),
        )
    };
    let brief_result: Element<'_, Message> = if !installed {
        result_box(
            t.text_faint,
            "Not run".into(),
            "Install the CLI first.".into(),
        )
    } else if let Some(code) = &info.brief_running {
        result_box(
            t.accent,
            format!("Brief sent with code {code}"),
            "waiting for proof (up to 60 s, one retry)…".into(),
        )
    } else {
        match &info.brief {
            BriefResult::Confirmed(d) => result_box(t.ok, "Confirmed".into(), d.clone()),
            BriefResult::Unconfirmed(d) => result_box(t.danger, "Unconfirmed".into(), d.clone()),
            BriefResult::NotRun => result_box(
                t.text_faint,
                "Not run yet".into(),
                if info.login == LoginState::NotLoggedIn {
                    "Not run: log in first.".into()
                } else {
                    String::new()
                },
            ),
        }
    };
    let can_login_test = installed && !is_custom && !info.login_running;
    let can_brief_test = installed
        && info.login != LoginState::NotLoggedIn
        && info.brief_running.is_none()
        && !is_custom;
    let mut login_col = column![
        row![
            bold("Login check", TS_MD, t.text),
            grow(),
            btn_sm(
                &t,
                "Test login",
                Btn::Default,
                can_login_test.then_some(Message::Prov(ProviderCmd::TestLogin(prov)))
            ),
        ]
        .align_y(Alignment::Center),
        field(&t,
            "Check command",
            Some(faint(
                "Runs before an agent's first start and from this button; the result is kept 10 minutes. Not logged in: the agent is not started."
            )),
            text(
                "",
                &cfg.login_command,
                ProvField::LoginCommand,
                true,
                !is_custom
            )
            .into(),
        ),
        login_result,
    ]
    .spacing(SP_3);
    if info.login == LoginState::NotLoggedIn && installed {
        login_col = login_col.push(
            row![
                btn_sm(
                    &t,
                    "Log in…",
                    Btn::Primary,
                    Some(Message::Prov(ProviderCmd::LoginInTerminal(prov)))
                ),
                label(
                    format!(
                        "Opens {} in a terminal pane to finish the sign-in.",
                        cfg.command
                    ),
                    TS_XS,
                    t.text_faint
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        );
    }
    let brief_col = column![
        row![
            bold("Brief-delivery check", TS_MD, t.text),
            grow(),
            btn_sm(
                &t,
                "Test brief",
                Btn::Default,
                can_brief_test.then_some(Message::Prov(ProviderCmd::TestBrief(prov)))
            ),
        ]
        .align_y(Alignment::Center),
        faint(
            "Starts a throwaway agent in a temp folder, sends a brief with a one-time code and waits up to 60 s (one retry) for proof: the hook sees the prompt, the screen shows the turn started, or the agent writes the code to .ack. Uses a little of your subscription quota."
        ),
        brief_result,
    ]
    .spacing(SP_3);

    let mut caps = column![].spacing(0);
    for (k, v) in &info.caps {
        let (txt, col) = match v {
            Cap::Yes(n) => (format!("yes {n}"), t.ok),
            Cap::No(n) => (format!("no {n}"), t.text_faint),
            Cap::Unverified(n) => (format!("unverified {n}"), t.warn),
        };
        caps = caps.push(
            row![
                container(label(k.clone(), TS_SM, t.text_muted)).width(Length::FillPortion(44)),
                container(label(txt.trim().to_string(), TS_SM, col)).width(Length::FillPortion(56)),
            ]
            .height(Length::Fixed(28.0))
            .align_y(Alignment::Center),
        );
    }
    let caps_col = column![
        bold("Capabilities from spike M2-B08", TS_MD, t.text),
        caps,
        faint("Versions and model names are samples until the spike records the real ones."),
    ]
    .spacing(SP_2);

    let title_row = row![
        bold(prov.name(), TS_LG, t.text),
        label(
            match &info.version {
                Some(v) if v != "n/a" => format!("v{v}"),
                Some(_) => String::new(),
                None => "not installed".into(),
            },
            TS_SM,
            t.text_faint
        ),
        if dirty {
            tag("unsaved changes", t.warn)
        } else {
            tag(info.adapter.label(), adapter_color(&t, info.adapter))
        },
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let detail = row![
        container(panel(
            &t,
            column![panel_head(&t, title_row), container(launch).padding(SP_4)]
        ))
        .width(Length::FillPortion(1)),
        container(
            column![
                panel(&t, container(login_col).padding(SP_4)),
                panel(&t, container(brief_col).padding(SP_4)),
                panel(&t, container(caps_col).padding(SP_4)),
            ]
            .spacing(SP_4)
        )
        .width(Length::FillPortion(1)),
    ]
    .spacing(SP_4)
    .align_y(Alignment::Start);

    let bg = t.bg_app;
    container(scrollable(
        column![
            head,
            container(column![overview, super::usage::compact(app), trust, detail].spacing(SP_4))
                .padding(Padding {
                    top: 0.0,
                    right: SP_6,
                    bottom: SP_6,
                    left: SP_6
                }),
        ]
        .width(Length::Fill),
    ))
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| fill(bg))
    .into()
}

fn field<'a>(
    t: &Tokens,
    name: &'static str,
    hint: Option<Element<'a, Message>>,
    input: Element<'a, Message>,
) -> Element<'a, Message> {
    let mut c = column![bold(name, TS_SM, t.text), input].spacing(4);
    if let Some(h) = hint {
        c = c.push(h);
    }
    c.into()
}

/// "During a turn (Steer)": how a Steer reaches a busy agent of this provider (plan 3.10, M6-F03;
/// mockup `design/providers.html`, panel "steer"). What was verified comes from `docs/spike-steer.md`.
fn steer_panel<'a, F>(
    t: &Tokens,
    cfg: &ProviderConfig,
    prov: Provider,
    text: &F,
) -> Element<'a, Message>
where
    F: Fn(&'static str, &str, ProvField, bool, bool) -> iced::widget::TextInput<'a, Message>,
{
    let t = *t;
    let (mark, ok) = match prov {
        Provider::ClaudeCode => ("verified · v2.1.325", true),
        Provider::Antigravity => ("verified · v1.5.9", true),
        Provider::Custom => ("your setting", false),
        _ => ("unverified · not tried on this PC", false),
    };
    let join = cfg.mid_turn == MidTurn::Join;
    let hint = if join {
        "Typed into the running turn. Some CLIs hold the text until the step ends: then set a key that sends it (Antigravity: Alt+M, sent one second after Enter)."
    } else {
        "Esc stops the running step, then the text is typed (waits up to 10 s for idle)."
    };
    let seg = segmented(
        &t,
        vec![
            (MidTurn::Join.label().to_string(), true),
            ("Interrupt first".to_string(), false),
        ],
        join,
        |j| {
            Message::ProvEdit(
                ProvField::MidTurn,
                if j { "join" } else { "interrupt" }.to_string(),
            )
        },
    );
    let mut body = column![seg, label(hint, TS_XS, t.text_faint)].spacing(SP_2);
    if join {
        body = body.push(
            column![
                label("Key sent after Enter", TS_SM, t.text),
                text("none", &cfg.send_key, ProvField::SendKey, true, true),
                label(
                    "alt+m, esc, or literal text. Empty sends nothing.",
                    TS_XS,
                    t.text_faint
                ),
            ]
            .spacing(4),
        );
    }
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("During a turn (Steer)", TS_MD, t.text),
                    grow(),
                    label(mark, TS_XS, if ok { t.ok } else { t.warn }),
                ]
                .align_y(Alignment::Center)
            ),
            container(body).padding(Padding::from([SP_3, SP_4])),
            container(label(
                "Used when you or the orchestrator Steer a busy agent. An idle agent gets the text at once. Saved with the provider (Save).",
                TS_XS,
                t.text_faint
            ))
            .padding(Padding::from([0.0, SP_4]))
            .padding(Padding { bottom: SP_3, ..Padding::ZERO }),
        ],
    )
}

#[derive(Clone, Copy)]
enum CancelNoteTone {
    Ok,
    Warn,
    Faint,
}

fn cancel_panel_copy(
    cfg: &ProviderConfig,
    info: &ProviderInfo,
    prov: Provider,
) -> (String, CancelNoteTone, String, CancelNoteTone) {
    let dirty_key = cfg.cancel_key != info.cfg.cancel_key;
    let key_valid = ProviderConfig::cancel_key_valid(&cfg.cancel_key);
    let explicitly_disabled = {
        let k = info.cfg.cancel_key.trim();
        k.eq_ignore_ascii_case("none") || k.eq_ignore_ascii_case("off")
    };
    let (mark, mark_tone) = if dirty_key {
        ("unsaved · changed by you".to_string(), CancelNoteTone::Warn)
    } else if info.cancel_verified {
        ("verified".to_string(), CancelNoteTone::Ok)
    } else if info.cancel_enabled {
        (
            "unverified · enabled by you".to_string(),
            CancelNoteTone::Warn,
        )
    } else if prov == Provider::Custom {
        ("off".to_string(), CancelNoteTone::Faint)
    } else if prov.cancel_verified_builtin() || explicitly_disabled {
        ("off · disabled by you".to_string(), CancelNoteTone::Faint)
    } else {
        (
            "unverified · button off by default".to_string(),
            CancelNoteTone::Warn,
        )
    };

    let (note, note_tone) = if prov == Provider::Antigravity && info.cancel_verified && !dirty_key {
        (
            "Pressed once only (two Esc at idle open Rewind Conversation).".to_string(),
            CancelNoteTone::Faint,
        )
    } else if prov == Provider::Codex && info.cancel_verified && !dirty_key {
        (
            "Pressed once only (two Esc at idle open Browsing transcript · ↵ rewind).".to_string(),
            CancelNoteTone::Faint,
        )
    } else if !info.cancel_verified && (key_valid || info.cancel_enabled) {
        (
            "Marked unverified — Cancel button is enabled using your saved key.".to_string(),
            CancelNoteTone::Warn,
        )
    } else if !info.cancel_enabled && !key_valid {
        let candidate = prov.default_cancel_key();
        let msg = if prov.cancel_verified_builtin() || explicitly_disabled {
            format!(
                "Cancel button is disabled for {} until you save a key (built-in: {candidate}).",
                prov.name()
            )
        } else if candidate.is_empty() {
            "Cancel button is off until you save a key (e.g. esc or ctrl+c).".to_string()
        } else {
            format!(
                "Cancel button is off for {} until verified or you save a key (candidate: {candidate}).",
                prov.name()
            )
        };
        (msg, CancelNoteTone::Warn)
    } else if cfg.cancel_key.trim().eq_ignore_ascii_case("esc+esc") {
        (
            "Stops a running turn on click (sends Esc twice, checking the screen before the second Esc)."
                .to_string(),
            CancelNoteTone::Faint,
        )
    } else {
        (
            "Stops a running turn on click. Never pressed twice automatically.".to_string(),
            CancelNoteTone::Faint,
        )
    };
    (mark, mark_tone, note, note_tone)
}

/// "Cancel a running turn": per-provider cancel key and verification status (M23.7).
fn cancel_panel<'a, F>(
    t: &Tokens,
    cfg: &ProviderConfig,
    info: &ProviderInfo,
    prov: Provider,
    text: &F,
) -> Element<'a, Message>
where
    F: Fn(&'static str, &str, ProvField, bool, bool) -> iced::widget::TextInput<'a, Message>,
{
    let t = *t;
    let tone_color = |tone: CancelNoteTone| match tone {
        CancelNoteTone::Ok => t.ok,
        CancelNoteTone::Warn => t.warn,
        CancelNoteTone::Faint => t.text_faint,
    };
    let (mark, mark_tone, note_text, note_tone) = cancel_panel_copy(cfg, info, prov);
    let mark_color = tone_color(mark_tone);
    let quick = |lbl: &'static str, val: &'static str| {
        btn_sm(
            &t,
            lbl,
            Btn::Default,
            Some(Message::ProvEdit(ProvField::CancelKey, val.into())),
        )
    };
    let note = label(note_text, TS_XS, tone_color(note_tone));
    let body = column![
        label("Cancel key", TS_SM, t.text),
        row![
            container(text("none", &cfg.cancel_key, ProvField::CancelKey, true, true))
                .width(Length::Fixed(220.0)),
            quick("esc", "esc"),
            quick("esc+esc", "esc+esc"),
            quick("ctrl+c", "ctrl+c"),
            btn_sm(
                &t,
                "Clear",
                Btn::Ghost,
                Some(Message::ProvEdit(ProvField::CancelKey, String::new())),
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
        label(
            "Key sent to cancel a running turn: esc, esc+esc, ctrl+c, alt+k, or none to disable. Saved with the provider (Save).",
            TS_XS,
            t.text_faint
        ),
        note,
    ]
    .spacing(SP_2);
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Cancel a running turn", TS_MD, t.text),
                    grow(),
                    label(mark, TS_XS, mark_color),
                ]
                .align_y(Alignment::Center)
            ),
            container(body).padding(Padding::from([SP_3, SP_4])),
        ],
    )
}

/// "Skills folder": where this CLI reads skills, with the support mark and the date of the check
/// (M9-F06; mockup `design/providers.html`). Editable; empty means what the app found.
fn skills_field<'a, F>(t: &Tokens, cfg: &ProviderConfig, text: &F) -> Element<'a, Message>
where
    F: Fn(&'static str, &str, ProvField, bool, bool) -> iced::widget::TextInput<'a, Message>,
{
    use am_core::skills::SkillSupport;
    let plan = cfg.skills_plan();
    let (mark, color) = match plan.support {
        SkillSupport::Verified => ("Verified", t.ok),
        SkillSupport::Unverified => ("Unverified", t.warn),
        SkillSupport::NotLoaded => ("Not supported", t.danger),
    };
    field(
        t,
        "Skills folder",
        Some(
            column![
                row![
                    label(mark, TS_XS, color).font(UI_BOLD),
                    label(
                        if plan.dir.is_empty() {
                            "no folder".to_string()
                        } else {
                            format!("in use: {}", plan.dir)
                        },
                        TS_XS,
                        t.text_faint
                    )
                ]
                .spacing(SP_2),
                label(plan.note, TS_XS, t.text_faint),
            ]
            .spacing(2)
            .into(),
        ),
        text(
            "built-in for this CLI",
            &cfg.skills_dir,
            ProvField::SkillsDir,
            true,
            true,
        )
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::fake::FakeBackend;

    #[test]
    fn cancel_panel_copy_covers_codex_rewind_opencode_esc_esc_and_disabled_verified() {
        let (app, _) = App::new(Box::new(FakeBackend::new()));

        let codex = app.provider(Provider::Codex).unwrap();
        let (mark, _, note, _) = cancel_panel_copy(&codex.cfg, codex, Provider::Codex);
        assert_eq!(mark, "verified");
        assert!(note.contains("Browsing transcript · ↵ rewind"), "{note}");

        let agy = app.provider(Provider::Antigravity).unwrap();
        let (_, _, note_agy, _) = cancel_panel_copy(&agy.cfg, agy, Provider::Antigravity);
        assert!(note_agy.contains("Rewind Conversation"), "{note_agy}");

        let opencode = app.provider(Provider::OpenCode).unwrap();
        let (mark_op, _, note_op, _) =
            cancel_panel_copy(&opencode.cfg, opencode, Provider::OpenCode);
        assert_eq!(mark_op, "verified");
        assert!(note_op.contains("Esc twice"), "{note_op}");
        assert!(!note_op.contains("Never pressed twice"), "{note_op}");

        let claude = app.provider(Provider::ClaudeCode).unwrap();
        let (_, _, note_cl, _) = cancel_panel_copy(&claude.cfg, claude, Provider::ClaudeCode);
        assert!(note_cl.contains("Never pressed twice"), "{note_cl}");

        let mut claude_none = claude.clone();
        claude_none.cfg.cancel_key = "none".into();
        claude_none.sync_cancel();
        let (mark_dis, _, note_dis, _) =
            cancel_panel_copy(&claude_none.cfg, &claude_none, Provider::ClaudeCode);
        assert_eq!(mark_dis, "off · disabled by you");
        assert!(note_dis.contains("disabled for Claude Code"), "{note_dis}");
    }
}
