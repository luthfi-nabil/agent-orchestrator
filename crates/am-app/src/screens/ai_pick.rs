//! The provider + model picker shared by Workflow review, PRD review and AI PRD generation
//! (M27 F1, mockup `design/ai-review-m27.html`; plan-m27.md 1.9). Two dropdowns fed by the
//! Providers settings, a status line, and warning rows (not logged in, remembered choice gone,
//! usage window at 90% or more, stale or unknown usage).

use iced::widget::{column, container, pick_list, row, text};
use iced::{Element, Length, Padding};

use crate::ai_job::{AiJobMsg, AiUse, LIMIT_WARN_PCT};
use crate::app::{App, Message, Screen};
use crate::model::{LoginState, Provider, ProviderLimit};
use crate::theme::*;
use crate::ui::*;

#[derive(Debug, Clone)]
struct ProvOpt {
    provider: Provider,
    label: String,
}

impl PartialEq for ProvOpt {
    fn eq(&self, o: &Self) -> bool {
        self.provider == o.provider
    }
}

impl std::fmt::Display for ProvOpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone)]
struct ModelOpt {
    /// Empty for the "not in the list" placeholder row.
    model: String,
    label: String,
}

impl PartialEq for ModelOpt {
    fn eq(&self, o: &Self) -> bool {
        self.model == o.model
    }
}

impl std::fmt::Display for ModelOpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

fn provider_label(p: Provider, login: &LoginState) -> String {
    match login {
        LoginState::NotLoggedIn => format!("{} · not logged in", p.name()),
        LoginState::NotInstalled => format!("{} · not installed", p.name()),
        LoginState::Unverified => format!("{} · login not checked", p.name()),
        _ => p.name().to_owned(),
    }
}

/// "5 h 11% · weekly 19%", "usage stale", "limits n/a" or "usage unknown".
pub fn limit_text(limit: Option<&ProviderLimit>) -> String {
    let Some(l) = limit else {
        return "usage unknown".into();
    };
    if l.stale() {
        return "usage stale".into();
    }
    if l.windows.is_empty() {
        return "limits n/a".into();
    }
    l.windows
        .iter()
        .map(|w| format!("{} {}%", w.short_name(), w.used_pct))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// One warning line per usage window at or above `LIMIT_WARN_PCT` (90%); none below it.
pub fn limit_warning_lines(provider_name: &str, limit: &ProviderLimit) -> Vec<String> {
    limit
        .windows
        .iter()
        .filter(|w| w.used_pct >= LIMIT_WARN_PCT)
        .map(|w| {
            let reset = w
                .resets_at
                .as_ref()
                .map(|r| format!(" (resets {r})"))
                .unwrap_or_default();
            format!(
                "{provider_name} {} window at {}%{reset}. The job may stop at the limit.",
                w.short_name(),
                w.used_pct
            )
        })
        .collect()
}

fn limit_of(app: &App, provider: Provider) -> Option<&ProviderLimit> {
    app.floor
        .as_ref()
        .and_then(|f| f.guard.limits.iter().find(|l| l.provider == provider))
}

/// One picker. `title` (for example "Reviewer", "Writer") sits above the dropdowns.
pub fn picker<'a>(app: &'a App, which: AiUse, title: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let (provider, model) = app.ai_choice(which);
    let models = crate::handoff::models_for_provider(provider, &app.providers);
    let default_model = crate::handoff::default_model_for(provider, &app.providers);
    let info = app.providers.iter().find(|p| p.cfg.provider == provider);
    let login = info
        .map(|p| p.login.clone())
        .unwrap_or(LoginState::NotInstalled);

    let prov_opts: Vec<ProvOpt> = app
        .providers
        .iter()
        .map(|p| ProvOpt {
            provider: p.cfg.provider,
            label: provider_label(p.cfg.provider, &p.login),
        })
        .collect();
    let prov_sel = prov_opts.iter().find(|o| o.provider == provider).cloned();

    let in_list = models.iter().any(|m| m == &model);
    let mut model_opts: Vec<ModelOpt> = Vec::new();
    if !in_list && !model.is_empty() {
        model_opts.push(ModelOpt {
            model: String::new(),
            label: format!("{model} (not in the list)"),
        });
    }
    model_opts.extend(models.iter().map(|m| ModelOpt {
        model: m.clone(),
        label: if m == &default_model {
            format!("{m} (default)")
        } else {
            m.clone()
        },
    }));
    let model_sel = if in_list {
        model_opts.iter().find(|o| o.model == model).cloned()
    } else {
        model_opts.first().cloned()
    };

    let tc = t;
    let prov_pick = pick_list(prov_opts, prov_sel, move |o: ProvOpt| {
        Message::AiJob(AiJobMsg::PickProvider(which, o.provider))
    })
    .text_size(TS_MD)
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_, s| pick_style(&tc, s))
    .menu_style(move |_| menu_style(&tc));
    let model_pick = pick_list(model_opts, model_sel, move |o: ModelOpt| {
        // The placeholder row is not a choice.
        if o.model.is_empty() {
            Message::AiJob(AiJobMsg::Noop)
        } else {
            Message::AiJob(AiJobMsg::PickModel(which, o.model))
        }
    })
    .text_size(TS_MD)
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_, s| pick_style(&tc, s))
    .menu_style(move |_| menu_style(&tc));

    let mut col = column![].spacing(SP_2);
    if !title.is_empty() {
        col = col.push(bold(title, TS_SM, t.text));
    }
    col = col.push(
        row![
            column![label("Provider", TS_SM, t.text_muted), prov_pick]
                .spacing(SP_1)
                .width(Length::FillPortion(1)),
            column![label("Model", TS_SM, t.text_muted), model_pick]
                .spacing(SP_1)
                .width(Length::FillPortion(1)),
        ]
        .spacing(SP_3),
    );

    let (login_text, login_color) = match login {
        LoginState::LoggedIn => ("✓ logged in", t.ok),
        LoginState::NotLoggedIn => ("✕ not logged in", t.danger),
        LoginState::NotInstalled => ("✕ not installed", t.danger),
        _ => ("login not checked", t.text_muted),
    };
    let limit = limit_of(app, provider);
    col = col.push(
        row![
            label(login_text, TS_XS, login_color),
            label("·", TS_XS, t.text_faint),
            label(format!("default {default_model}"), TS_XS, t.text_muted),
            label("·", TS_XS, t.text_faint),
            label(limit_text(limit), TS_XS, t.text_muted),
        ]
        .spacing(SP_2),
    );

    if !in_list && app.ai_pick.get(which).is_some() {
        col = col.push(callout(
            &t,
            CalloutKind::Warn,
            "!",
            text(format!(
                "Your last choice, {} · {model}, is no longer in the model list. Nothing was swapped: pick a model.",
                provider.name()
            ))
            .size(TS_SM)
            .color(t.text),
        ));
    }
    match login {
        LoginState::NotLoggedIn => {
            col = col.push(callout(
                &t,
                CalloutKind::Danger,
                "✕",
                row![
                    bold(
                        format!("Not logged in to {}.", provider.name()),
                        TS_SM,
                        t.text
                    ),
                    label("Sign in from Providers, then try again.", TS_SM, t.text),
                    btn_sm(
                        &t,
                        "Open Providers",
                        Btn::Default,
                        Some(Message::Nav(Screen::Providers))
                    ),
                ]
                .spacing(SP_2)
                .wrap(),
            ));
        }
        LoginState::NotInstalled => {}
        _ => {}
    }
    if let Some(l) = limit {
        if l.stale() {
            col = col.push(callout(
                &t,
                CalloutKind::Warn,
                "!",
                text(format!(
                    "{} usage reading is stale. The job may hit a limit.",
                    provider.name()
                ))
                .size(TS_SM)
                .color(t.text),
            ));
        } else {
            for line in limit_warning_lines(provider.name(), l) {
                col = col.push(callout(
                    &t,
                    CalloutKind::Warn,
                    "!",
                    text(line).size(TS_SM).color(t.text),
                ));
            }
        }
    } else if matches!(login, LoginState::LoggedIn) {
        // No reading at all: nothing to warn about, the status line says "usage unknown".
    }
    container(col).width(Length::Fill).into()
}

/// The text under a disabled Run button, or `None` when the choice may run.
pub fn blocker(app: &App, which: AiUse) -> Option<String> {
    let (provider, model) = app.ai_choice(which);
    crate::ai_job::run_blocker(provider, &model, &app.providers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LimitStatus, LimitWindow};

    fn limit(pct: u8) -> ProviderLimit {
        ProviderLimit {
            provider: crate::model::Provider::ClaudeCode,
            status: LimitStatus::Ok,
            plan: None,
            read_ago: Some(5),
            source: None,
            warn_pct: 80,
            pause_pct: 95,
            windows: vec![LimitWindow {
                group: None,
                window: "5h".into(),
                used_pct: pct,
                resets_in: "1 h".into(),
                resets_at: Some("12:19".into()),
            }],
        }
    }

    #[test]
    fn a1_2_the_limit_warning_is_absent_at_89_percent_and_shown_at_90() {
        assert!(limit_warning_lines("Claude Code", &limit(89)).is_empty());
        let at_90 = limit_warning_lines("Claude Code", &limit(90));
        assert_eq!(at_90.len(), 1, "{at_90:?}");
        assert!(
            at_90[0].contains("90%") && at_90[0].contains("resets 12:19"),
            "{at_90:?}"
        );
        assert_eq!(limit_warning_lines("Claude Code", &limit(100)).len(), 1);
    }
}
