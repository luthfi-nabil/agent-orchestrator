//! S3 New / edit agent dialog (mockup: design/agent-form.html).

use iced::widget::{button, column, container, pick_list, row, text_editor};
use iced::{border, Alignment, Background, Border, Element, Length, Padding};

use crate::app::{App, FormMsg, Message};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Id,
    Cwd,
    Role,
    Goal,
}

pub struct FormState {
    /// `Some(agent id)` when editing; the id is fixed then.
    pub editing: Option<String>,
    pub running: bool,
    pub name: String,
    pub id: String,
    pub id_touched: bool,
    pub cwd: String,
    pub provider: Provider,
    pub model: String,
    pub role: String,
    pub goal: text_editor::Content,
    pub permission: PermissionMode,
    /// `None` = "Use provider setting" (milestone 13).
    pub skip_override: Option<bool>,
    pub start_now: bool,
    pub show_errors: bool,
}

/// A saved edit of a running agent that needs a restart, held while the user chooses.
pub struct EditConfirm {
    pub form: FormState,
    pub spec: AgentSpec,
    /// What changed and only applies after a restart.
    pub changes: Vec<&'static str>,
}

const RESERVED_IDS: [&str; 3] = ["lead", "user", "broadcast"];

/// Lowercase, digits and dashes only; runs of anything else become one dash.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

impl FormState {
    pub fn new_agent(default_cwd: String, providers: &[ProviderInfo]) -> Self {
        let provider = Provider::ClaudeCode;
        Self {
            editing: None,
            running: false,
            name: String::new(),
            id: String::new(),
            id_touched: false,
            cwd: default_cwd,
            provider,
            model: default_model(provider, providers),
            role: String::new(),
            goal: text_editor::Content::new(),
            permission: PermissionMode::Ask,
            skip_override: None,
            start_now: true,
            show_errors: false,
        }
    }

    pub fn edit_agent(a: &AgentInfo) -> Self {
        Self {
            editing: Some(a.id.clone()),
            running: !a.is_archived(),
            name: a.name.clone(),
            id: a.id.clone(),
            id_touched: true,
            cwd: a.cwd.clone(),
            provider: a.provider,
            model: a.model.clone(),
            role: a.role.clone(),
            goal: text_editor::Content::with_text(&a.goal),
            permission: a.permission,
            skip_override: a.skip_override,
            start_now: false,
            show_errors: false,
        }
    }

    /// Picking a provider resets the model to that provider's default (Providers settings).
    pub fn set_provider(&mut self, p: Provider, providers: &[ProviderInfo]) {
        if self.provider != p {
            self.provider = p;
            self.model = default_model(p, providers);
        }
    }

    pub fn set_name(&mut self, s: String) {
        if self.editing.is_none() && !self.id_touched {
            self.id = slug(&s);
        }
        self.name = s;
    }

    pub fn set_id(&mut self, s: String) {
        self.id = s.to_lowercase();
        self.id_touched = true;
    }

    /// All current problems. `existing` = ids already in the floor.
    pub fn validate(&self, existing: &[String]) -> Vec<(Field, String)> {
        let mut e = Vec::new();
        if self.name.trim().is_empty() {
            e.push((Field::Name, "Give the agent a name.".to_string()));
        }
        if self.editing.is_none() {
            let id = self.id.trim();
            if id.is_empty() {
                e.push((Field::Id, "An id is required.".into()));
            } else if !id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                || id.starts_with('-')
                || id.ends_with('-')
            {
                e.push((
                    Field::Id,
                    "Use lowercase letters, digits and dashes only.".into(),
                ));
            } else if RESERVED_IDS.contains(&id) {
                e.push((Field::Id, format!("\"{id}\" is reserved.")));
            } else if existing.iter().any(|x| x == id) {
                e.push((
                    Field::Id,
                    format!("An agent with id \"{id}\" already exists."),
                ));
            }
        }
        let cwd = self.cwd.trim();
        if cwd.is_empty() {
            e.push((Field::Cwd, "Choose a working folder.".into()));
        } else if !std::path::Path::new(cwd).is_dir() {
            e.push((Field::Cwd, "This folder does not exist.".into()));
        }
        if self.role.trim().is_empty() {
            e.push((Field::Role, "Describe the role in one line.".into()));
        }
        if self.goal.text().trim().is_empty() {
            e.push((Field::Goal, "Write the goal the agent works toward.".into()));
        }
        e
    }

    pub fn spec(&self) -> AgentSpec {
        AgentSpec {
            id: self
                .editing
                .clone()
                .unwrap_or_else(|| self.id.trim().to_string()),
            name: self.name.trim().to_string(),
            cwd: self.cwd.trim().to_string(),
            provider: self.provider,
            model: self.model.clone(),
            role: self.role.trim().to_string(),
            goal: self.goal.text().trim().to_string(),
            permission: self.permission,
            skip_override: self.skip_override,
            start_now: self.start_now,
        }
    }

    /// The edits that only take effect when the agent restarts, compared with the saved agent.
    /// Name does not need a restart; role and goal are in the brief, so they do.
    pub fn restart_changes(
        &self,
        a: &AgentInfo,
        skip: &SkipSettings,
        providers: &[ProviderInfo],
    ) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.provider != a.provider {
            v.push("provider");
        }
        if self.model != a.model {
            v.push("model");
        }
        if self.cwd.trim() != a.cwd {
            v.push("working folder");
        }
        if self.resolved_skip(skip, providers) != a.skip_launched.unwrap_or(a.skip_effective) {
            v.push("skip permissions");
        }
        if self.permission != a.permission {
            v.push("permission mode");
        }
        if self.role.trim() != a.role {
            v.push("role");
        }
        if self.goal.text().trim() != a.goal {
            v.push("goal");
        }
        v
    }

    /// The skip value this form resolves to now: the override, else the provider/model setting.
    pub fn resolved_skip(&self, skip: &SkipSettings, providers: &[ProviderInfo]) -> bool {
        let dm = providers
            .iter()
            .find(|i| i.cfg.provider == self.provider)
            .map(|i| i.cfg.default_model.as_str())
            .unwrap_or("");
        skip.effective(self.provider, &self.model, dm, self.skip_override)
    }

    /// Preview of the launch command (plan 3.1, 3.7); informational only. `skip_flag` is `Some`
    /// exactly when the form resolves to skip permissions (F21.3e).
    pub fn launch_preview(&self, providers: &[ProviderInfo], skip_flag: Option<&str>) -> String {
        let id = if self.id.is_empty() { "<id>" } else { &self.id };
        let info = providers.iter().find(|p| p.cfg.provider == self.provider);
        let cmd = info
            .map(|i| i.cfg.command.clone())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| self.provider.default_command().to_string());
        match self.provider {
            Provider::ClaudeCode => {
                let mode = match skip_flag {
                    Some(f) => f.to_string(),
                    None => format!("--permission-mode {}", self.permission.cli_flag()),
                };
                format!(
                    "{cmd} --model {} {mode} --settings {}\\.agentmonitor\\agents\\{id}\\provider-settings.json",
                    self.model,
                    self.cwd.trim_end_matches('\\'),
                )
            }
            Provider::Custom => {
                "<your command> (the brief goes in as the first queue item)".to_string()
            }
            _ => {
                let how = info.map(|i| i.brief_how.clone()).unwrap_or_default();
                let model_args = info
                    .map(|i| i.cfg.model_args.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| self.provider.default_model_args().to_string());
                let (env_prefix, skip) = match skip_flag {
                    Some(f)
                        if info.is_some_and(|i| i.cfg.skip_flag.trim().is_empty())
                            && self.provider.default_flag().is_empty() =>
                    {
                        (format!("{f} "), String::new())
                    }
                    Some(f) => (String::new(), format!("{f} ")),
                    None => (String::new(), String::new()),
                };
                let model_part = if !model_args.is_empty() {
                    let m = self.model.trim();
                    if m.is_empty() || m == "provider default" || m == "(set in the command)" {
                        model_args
                            .replace("--model=$models", "")
                            .replace("--model $models", "")
                            .replace("-m $models", "")
                            .replace("$models", "")
                            .replace("--model=$model", "")
                            .replace("--model $model", "")
                            .replace("-m $model", "")
                            .replace("$model", "")
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                    } else {
                        model_args.replace("$models", m).replace("$model", m)
                    }
                } else {
                    format!("--model {}", self.model)
                };
                if model_part.is_empty() {
                    format!(
                        "{env_prefix}{cmd} {skip}{how} \"Read .agentmonitor\\agents\\{id}\\brief.md\""
                    )
                } else {
                    format!(
                        "{env_prefix}{cmd} {model_part} {skip}{how} \"Read .agentmonitor\\agents\\{id}\\brief.md\""
                    )
                }
            }
        }
    }
}

fn default_model(p: Provider, providers: &[ProviderInfo]) -> String {
    providers
        .iter()
        .find(|i| i.cfg.provider == p)
        .and_then(|i| {
            let d = i.cfg.default_model.trim();
            let stale_codex = p == Provider::Codex
                && d == "gpt-5.1-codex"
                && !i.models.is_empty()
                && !i
                    .models
                    .iter()
                    .any(|m| m.eq_ignore_ascii_case("gpt-5.1-codex"));
            if !d.is_empty() && !stale_codex {
                Some(d.to_owned())
            } else {
                i.models.first().cloned()
            }
        })
        .or_else(|| p.default_models().into_iter().next())
        .unwrap_or_default()
}

pub fn view<'a>(app: &'a App, f: &'a FormState) -> Element<'a, Message> {
    let t = app.t;
    let existing: Vec<String> = app
        .floor
        .as_ref()
        .map(|fl| fl.agents.iter().map(|a| a.id.clone()).collect())
        .unwrap_or_default();
    let errors = if f.show_errors {
        f.validate(&existing)
    } else {
        Vec::new()
    };
    let err_for = |fld: Field| {
        errors
            .iter()
            .find(|(x, _)| *x == fld)
            .map(|(_, m)| m.clone())
    };
    let editing = f.editing.is_some();

    let field = |name: &'static str,
                 input: Element<'a, Message>,
                 hint: Option<Element<'a, Message>>,
                 err: Option<String>| {
        let mut c = column![bold(name, TS_SM, t.text), input].spacing(6);
        if let Some(h) = hint {
            c = c.push(h);
        }
        if let Some(e) = err {
            c = c.push(label(e, TS_SM, t.danger));
        }
        c
    };
    let hint = |s: &'static str| -> Element<'a, Message> { label(s, TS_SM, t.text_faint).into() };
    let input = |ph: &'static str,
                 v: &'a str,
                 invalid: bool,
                 on: fn(String) -> FormMsg,
                 mono_font: bool|
     -> Element<'a, Message> {
        let mut i = undo_input(
            UndoKey::new("form.field", app.undo_scope(ph)),
            ph,
            v,
            move |s| Message::Form(on(s)),
        )
        .size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .style(move |_, s| input_style(&t, s, invalid));
        if mono_font {
            i = i.font(MONO);
        }
        i.into()
    };

    let mut body = column![].spacing(SP_4);
    if editing && f.running {
        body = body.push(callout(
            &t,
            CalloutKind::Warn,
            "⚠",
            label(
                format!(
                    "{} is running. Changes to provider, model, working folder or permission mode apply after a restart. Name, role and goal update identity.md at once.",
                    f.name
                ),
                TS_SM,
                t.text,
            ),
        ));
    }

    let id_field: Element<'a, Message> = if editing {
        field(
            "Agent id",
            container(mono(f.id.clone(), TS_MD, t.text_muted))
                .padding(Padding::from([6.0, SP_3]))
                .width(Length::Fill)
                .style(move |_| boxed(t.bg_raised, t.border_strong, R_MD))
                .into(),
            Some(hint("Fixed after creation.")),
            None,
        )
        .into()
    } else {
        field(
            "Agent id",
            input(
                "ui-dev",
                &f.id,
                err_for(Field::Id).is_some(),
                FormMsg::Id,
                true,
            ),
            Some(hint(
                "Its message address and folder name. Lowercase, digits, dashes.",
            )),
            err_for(Field::Id),
        )
        .into()
    };
    body = body.push(
        row![
            field(
                "Name",
                input(
                    "UI Developer",
                    &f.name,
                    err_for(Field::Name).is_some(),
                    FormMsg::Name,
                    false
                ),
                None,
                err_for(Field::Name)
            )
            .width(Length::FillPortion(1)),
            container(id_field).width(Length::FillPortion(1)),
        ]
        .spacing(SP_4),
    );

    body = body.push(field(
        "Working folder",
        row![
            input(
                "D:\\Projects\\my-project",
                &f.cwd,
                err_for(Field::Cwd).is_some(),
                FormMsg::Cwd,
                true
            ),
            btn(
                &t,
                "Browse…",
                Btn::Default,
                Some(Message::Form(FormMsg::Browse))
            ),
        ]
        .spacing(SP_2)
        .into(),
        Some(
            row![
                label(
                    "Where the CLI runs. Its own files live in ",
                    TS_SM,
                    t.text_faint
                ),
                mono(
                    format!(
                        ".agentmonitor\\agents\\{}\\",
                        if f.id.is_empty() { "<id>" } else { &f.id }
                    ),
                    TS_SM,
                    t.text_faint
                ),
            ]
            .into(),
        ),
        err_for(Field::Cwd),
    ));

    // ---- provider picker: one row per provider with installed / login / adapter state
    let info_of = |p: Provider| app.provider(p);
    let checked = app
        .providers
        .iter()
        .map(|p| p.checked_at.clone())
        .max()
        .unwrap_or_default();
    let mut picker = column![row![
        bold("Provider", TS_SM, t.text),
        label(format!("checked {checked}"), TS_XS, t.text_faint),
        grow(),
        btn_sm(
            &t,
            "↻ Check again",
            Btn::Ghost,
            Some(Message::Form(FormMsg::Recheck))
        ),
        btn_sm(
            &t,
            "Settings ↗",
            Btn::Ghost,
            Some(Message::Form(FormMsg::OpenProviders))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center)]
    .spacing(6);
    for p in Provider::ALL {
        let info = info_of(p);
        let installed = info.is_none_or(|i| i.installed());
        let on = f.provider == p;
        let (bg, line) = if on {
            (t.accent_weak, t.accent)
        } else {
            (t.bg_raised, t.border_strong)
        };
        let mut status = row![].spacing(SP_2).align_y(Alignment::Center);
        if let Some(i) = info {
            if !i.installed() {
                status = status.push(label("not installed", TS_XS, t.text_faint));
            } else {
                if p != Provider::Custom {
                    status = status.push(label("installed", TS_XS, t.ok));
                }
                let (txt, col) = match i.login {
                    LoginState::LoggedIn => ("logged in", t.ok),
                    LoginState::NotLoggedIn => ("not logged in", t.danger),
                    LoginState::Unverified => ("login unverified", t.warn),
                    LoginState::NoCheck => ("no login check", t.text_faint),
                    LoginState::NotInstalled => ("", t.text_faint),
                };
                status = status.push(label(txt, TS_XS, col));
                if let Some(v) = &i.version {
                    if v != "n/a" {
                        status = status.push(label(format!("v{v}"), TS_XS, t.text_faint));
                    }
                }
            }
        }
        let tail: Element<'a, Message> = if installed {
            label(info.map_or("", |i| i.adapter.label()), TS_XS, t.text_faint).into()
        } else {
            btn_sm(
                &t,
                "How to install",
                Btn::Ghost,
                Some(Message::Form(FormMsg::OpenProviders)),
            )
        };
        let name_col = if installed { t.text } else { t.text_faint };
        picker = picker.push(
            button(
                row![
                    label(
                        if on { "◉" } else { "○" },
                        TS_SM,
                        if on { t.accent } else { t.text_muted }
                    ),
                    container(bold(p.name(), TS_MD, name_col)).width(Length::Fixed(130.0)),
                    container(status).width(Length::Fill),
                    tail,
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([SP_1, SP_3]))
            .style(move |_, _| button::Style {
                background: Some(Background::Color(bg)),
                text_color: t.text,
                border: Border {
                    color: line,
                    width: 1.0,
                    radius: border::radius(R_MD),
                },
                ..Default::default()
            })
            .on_press_maybe(installed.then_some(Message::Form(FormMsg::Provider(p)))),
        );
    }
    let sel_info = app.provider(f.provider);
    match sel_info.map(|i| &i.login) {
        Some(LoginState::NotLoggedIn) => {
            picker = picker.push(callout(
                &t,
                CalloutKind::Danger,
                "!",
                row![
                    label(
                        format!(
                            "{} is not logged in. The agent is saved but not started until the login check passes.",
                            f.provider.name()
                        ),
                        TS_SM,
                        t.text
                    )
                    .width(Length::Fill),
                    btn_sm(
                        &t,
                        "Log in…",
                        Btn::Primary,
                        Some(Message::Form(FormMsg::LoginTerminal(f.provider)))
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            ));
        }
        Some(LoginState::Unverified) => {
            picker = picker.push(callout(
                &t,
                CalloutKind::Warn,
                "⚠",
                label(
                    format!(
                        "The login state of {} could not be read. The app starts it and shows \"brief unconfirmed\" if the brief does not arrive.",
                        f.provider.name()
                    ),
                    TS_SM,
                    t.text,
                ),
            ));
        }
        _ => {
            if let Some(i) = sel_info {
                picker = picker.push(callout(
                    &t,
                    CalloutKind::Info,
                    "ⓘ",
                    label(
                        format!(
                            "Brief: {}. The agent counts as ready only after proof it arrived. {}",
                            if i.brief_how.is_empty() {
                                "first queue item"
                            } else {
                                &i.brief_how
                            },
                            f.provider.hint()
                        ),
                        TS_SM,
                        t.text,
                    ),
                ));
            }
        }
    }
    body = body.push(picker);

    let models: Vec<String> = sel_info
        .map(|i| i.models.clone())
        .unwrap_or_else(|| f.provider.default_models());
    let model = pick_list(
        models.clone(),
        models.iter().find(|m| **m == f.model).cloned(),
        |m| Message::Form(FormMsg::Model(m)),
    )
    .placeholder(if f.model.is_empty() {
        "Select model".to_string()
    } else {
        f.model.clone()
    })
    .text_size(TS_MD)
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_, s| pick_style(&t, s))
    .menu_style(move |_| menu_style(&t));
    body = body.push(field(
        "Model",
        model.into(),
        Some(hint(
            "Default comes from Providers settings. Uses your signed-in subscription, no API key.",
        )),
        None,
    ));

    body = body.push(field(
        "Role",
        input(
            "Frontend developer",
            &f.role,
            err_for(Field::Role).is_some(),
            FormMsg::Role,
            false,
        ),
        Some(hint(
            "One line. Shown under the name on the floor and written to identity.md.",
        )),
        err_for(Field::Role),
    ));

    let goal_invalid = err_for(Field::Goal).is_some();
    let goal = undo_editor(
        UndoKey::new("form.goal", app.undo_scope("")),
        &f.goal,
        |a| Message::Form(FormMsg::Goal(a)),
    )
    .placeholder(
        "What should this agent achieve? Mention the folders, mockups and who it reports to.",
    )
    .size(TS_MD)
    .height(Length::Fixed(96.0))
    .padding(Padding::from([SP_2, SP_3]))
    .style(move |_, status| {
        let line = match status {
            text_editor::Status::Focused { .. } => t.focus,
            _ if goal_invalid => t.danger,
            _ => t.border_strong,
        };
        text_editor::Style {
            background: Background::Color(t.bg_raised),
            border: Border {
                color: line,
                width: 1.0,
                radius: border::radius(R_MD),
            },
            placeholder: t.text_faint,
            value: t.text,
            selection: tint(t.accent, 0.35),
        }
    });
    body = body.push(field("Goal", goal.into(), None, err_for(Field::Goal)));

    // skip permissions (milestone 13): three cards, then the mode used when not skipped
    let dm = app
        .provider(f.provider)
        .map(|i| i.cfg.default_model.as_str())
        .unwrap_or("");
    let provider_now = app.skip.get(f.provider, model_key(&f.model, dm));
    let resolved = f.resolved_skip(&app.skip, &app.providers);
    let flag = super::skip::flag_text(app, f.provider);
    let card = |on: bool,
                dim: bool,
                title: &'static str,
                desc: String,
                msg: FormMsg|
     -> Element<'a, Message> {
        let (bg, line) = if on {
            (t.accent_weak, if dim { t.border_strong } else { t.accent })
        } else {
            (t.bg_raised, t.border_strong)
        };
        let fg = if dim { t.text_muted } else { t.text };
        let sub = if dim { t.text_faint } else { t.text_muted };
        button(
            column![
                row![
                    label(
                        if on { "◉" } else { "○" },
                        TS_SM,
                        if on && !dim { t.accent } else { sub }
                    ),
                    bold(title, TS_MD, fg)
                ]
                .spacing(SP_2),
                label(desc, TS_SM, sub),
            ]
            .spacing(2),
        )
        .width(Length::Fill)
        .padding(Padding::from([SP_2, SP_3]))
        .style(move |_, _| button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: line,
                width: 1.0,
                radius: border::radius(R_MD),
            },
            ..Default::default()
        })
        .on_press(Message::Form(msg))
        .into()
    };
    body = body.push(
        column![
            bold("Skip permissions", TS_SM, t.text),
            row![
                card(
                    f.skip_override.is_none(),
                    false,
                    "Use provider setting",
                    format!("Now: {}", if provider_now { "skip" } else { "ask" }),
                    FormMsg::SkipOverride(None)
                ),
                card(
                    f.skip_override == Some(true),
                    false,
                    "Always skip",
                    "Starts with the skip flag, never asks.".to_string(),
                    FormMsg::SkipOverride(Some(true))
                ),
                card(
                    f.skip_override == Some(false),
                    false,
                    "Never skip",
                    "Uses the mode below.".to_string(),
                    FormMsg::SkipOverride(Some(false))
                ),
            ]
            .spacing(SP_2),
        ]
        .spacing(6),
    );
    body = body.push(
        column![
            bold("When not skipped", TS_SM, t.text),
            row![
                card(
                    f.permission == PermissionMode::Ask,
                    resolved,
                    "Ask",
                    "You approve tool use in its terminal. Default.".to_string(),
                    FormMsg::Permission(PermissionMode::Ask)
                ),
                card(
                    f.permission == PermissionMode::AcceptEdits,
                    resolved,
                    "Accept edits",
                    "File edits allowed; commands still ask.".to_string(),
                    FormMsg::Permission(PermissionMode::AcceptEdits)
                ),
            ]
            .spacing(SP_2),
        ]
        .spacing(6),
    );

    body = body.push(
        column![
            label("Launch command preview", TS_SM, t.text_muted),
            container(mono(
                f.launch_preview(&app.providers, resolved.then_some(flag.as_str())),
                TS_XS,
                t.text_muted
            ))
            .padding(SP_2)
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_sunken, t.border, R_MD)),
        ]
        .spacing(6),
    );

    let blocked = app.provider(f.provider).is_some_and(|i| !i.can_start());
    if !editing {
        let on = f.start_now && !blocked;
        body = body.push(
            button(
                row![
                    container(label(if on { "✓" } else { "" }, 11.0, t.text_on_accent))
                        .width(Length::Fixed(16.0))
                        .height(Length::Fixed(16.0))
                        .center_x(Length::Fixed(16.0))
                        .center_y(Length::Fixed(16.0))
                        .style(move |_| boxed(
                            if on { t.accent } else { t.bg_raised },
                            if on { t.accent } else { t.border_strong },
                            R_SM
                        )),
                    label(
                        if blocked {
                            format!(
                                "Start the agent now (blocked: {})",
                                app.provider(f.provider)
                                    .map_or("not ready", |i| i.login.label())
                            )
                        } else {
                            "Start the agent now".to_string()
                        },
                        TS_MD,
                        if blocked { t.text_faint } else { t.text },
                    ),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            )
            .padding(0)
            .style(move |_, _| button::Style {
                text_color: t.text,
                ..Default::default()
            })
            .on_press_maybe((!blocked).then_some(Message::Form(FormMsg::StartNow(!on)))),
        );
    }

    let title = if editing {
        format!("Edit agent · {}", f.id)
    } else {
        "New agent".to_string()
    };

    let mut foot = row![].spacing(SP_2).align_y(Alignment::Center);
    if editing {
        foot = foot.push(btn(
            &t,
            "Archive agent",
            Btn::Danger,
            Some(Message::Form(FormMsg::ArchiveAgent)),
        ));
    } else {
        foot = foot.push(label(
            "Saved to registry.json; the list survives a restart.",
            TS_XS,
            t.text_faint,
        ));
    }
    foot = foot
        .push(grow())
        .push(btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)))
        .push(btn(
            &t,
            if editing { "Save" } else { "Create agent" },
            Btn::Primary,
            Some(Message::Form(FormMsg::Submit)),
        ));

    super::tabs::scrollable_dialog_frame(
        &t,
        &title,
        body.into(),
        foot.into(),
        modal_height(app.win_size.height, 760.0),
    )
}

/// Save of a running agent: what the edit changes and the three ways out.
pub fn confirm_dialog<'a>(app: &'a App, c: &'a EditConfirm) -> Element<'a, Message> {
    let t = app.t;
    let body = column![
        label(format!("{} is running.", c.form.name), TS_MD, t.text),
        label(
            format!(
                "These changes apply after a restart: {}.",
                c.changes.join(", ")
            ),
            TS_SM,
            t.text_muted
        ),
        label(
            "• Later: saves now; the new values apply at the next start.",
            TS_SM,
            t.text_muted
        ),
        label(
            "• Restart now: saves, then restarts the agent.",
            TS_SM,
            t.text_muted
        ),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(
            &t,
            "Cancel",
            Btn::Default,
            Some(Message::Form(FormMsg::ConfirmBack))
        ),
        btn(
            &t,
            "Later",
            Btn::Default,
            Some(Message::Form(FormMsg::ConfirmLater))
        ),
        btn(
            &t,
            "Restart now",
            Btn::Primary,
            Some(Message::Form(FormMsg::ConfirmRestart))
        ),
    ]
    .spacing(SP_2);
    super::tabs::dialog_frame(&t, "Restart to apply?", body.into(), foot.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid(dir: &str) -> FormState {
        let mut f = FormState::new_agent(dir.to_string(), &[]);
        f.set_name("UI Developer".into());
        f.role = "Frontend developer".into();
        f.goal = text_editor::Content::with_text("Build the UI.");
        f
    }

    #[test]
    fn slug_rules() {
        assert_eq!(slug("UI Developer"), "ui-developer");
        assert_eq!(slug("  API -- Dev!  "), "api-dev");
        assert_eq!(slug("***"), "");
    }

    #[test]
    fn id_follows_name_until_touched() {
        let mut f = FormState::new_agent(String::new(), &[]);
        f.set_name("Api Dev".into());
        assert_eq!(f.id, "api-dev");
        f.set_id("Backend".into());
        f.set_name("Something else".into());
        assert_eq!(f.id, "backend");
    }

    #[test]
    fn valid_form_has_no_errors() {
        let dir = std::env::temp_dir();
        let f = valid(&dir.display().to_string());
        assert!(f.validate(&[]).is_empty(), "{:?}", f.validate(&[]));
    }

    #[test]
    fn every_required_field_is_checked() {
        let f = FormState::new_agent(String::new(), &[]);
        let fields: Vec<Field> = f.validate(&[]).into_iter().map(|(x, _)| x).collect();
        assert_eq!(
            fields,
            vec![Field::Name, Field::Id, Field::Cwd, Field::Role, Field::Goal]
        );
    }

    #[test]
    fn duplicate_and_reserved_ids_are_refused() {
        let dir = std::env::temp_dir().display().to_string();
        let mut f = valid(&dir);
        assert!(f
            .validate(&["ui-developer".into()])
            .iter()
            .any(|(x, _)| *x == Field::Id));
        f.set_id("lead".into());
        assert!(f.validate(&[]).iter().any(|(x, _)| *x == Field::Id));
        f.set_id("bad id".into());
        assert!(f.validate(&[]).iter().any(|(x, _)| *x == Field::Id));
    }

    #[test]
    fn missing_folder_is_refused() {
        let f = valid("Z:\\definitely\\not\\here");
        assert!(f.validate(&[]).iter().any(|(x, _)| *x == Field::Cwd));
    }

    #[test]
    fn switching_to_codex_uses_resolved_default_or_top_live_model() {
        let mut codex = ProviderInfo {
            cfg: ProviderConfig::defaults(Provider::Codex),
            version: Some("0.179.0".into()),
            path: Some("codex".into()),
            login: LoginState::LoggedIn,
            login_detail: "ok".into(),
            brief: BriefResult::NotRun,
            adapter: AdapterLevel::DocsOnly,
            agents: 0,
            models: vec!["gpt-6.3-astra".into(), "gpt-6-luna".into()],
            caps: Vec::new(),
            brief_how: "positional prompt".into(),
            login_running: false,
            brief_running: None,
            checked_at: "10:00".into(),
            cancel_verified: true,
            cancel_enabled: true,
            resume_by_id: false,
            models_refresh: Default::default(),
        };
        codex.cfg.default_model = "gpt-6-luna".into();
        let mut f = FormState::new_agent(String::new(), &[codex.clone()]);
        f.set_provider(Provider::Codex, &[codex.clone()]);
        assert_eq!(f.model, "gpt-6-luna");

        // Even if default_model is empty, prefers top live model over stale built-in.
        codex.cfg.default_model.clear();
        f.provider = Provider::ClaudeCode;
        f.set_provider(Provider::Codex, &[codex.clone()]);
        assert_eq!(f.model, "gpt-6.3-astra");

        // Stale "gpt-5.1-codex" default is ignored when live models exclude it.
        codex.cfg.default_model = "gpt-5.1-codex".into();
        f.provider = Provider::ClaudeCode;
        f.set_provider(Provider::Codex, &[codex.clone()]);
        assert_eq!(f.model, "gpt-6.3-astra");

        // If "gpt-5.1-codex" is in models, it is preserved.
        codex.models.push("gpt-5.1-codex".into());
        f.provider = Provider::ClaudeCode;
        f.set_provider(Provider::Codex, &[codex]);
        assert_eq!(f.model, "gpt-5.1-codex");
    }
}
