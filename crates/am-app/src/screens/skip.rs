//! Skip permissions (milestone 13, Feature 21): the "skip permissions" badge on agent rows and the
//! detail header, and the per-model switches on the Providers screen (plan-m13.md 2.6).

use iced::widget::{column, container, row, tooltip};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;

/// The skip flag (or skip environment override) a provider uses now (the user's own setting, else
/// the default).
pub fn flag_text(app: &App, p: Provider) -> String {
    let info = app.provider(p);
    let f = info
        .map(|i| i.cfg.skip_flag.trim().to_string())
        .unwrap_or_default();
    if !f.is_empty() {
        return f;
    }
    let def = p.default_flag();
    if !def.is_empty() {
        return def.to_string();
    }
    let env = info
        .map(|i| format_env_lines(&i.cfg.skip_env))
        .unwrap_or_default();
    if !env.is_empty() {
        return env.replace('\n', ", ");
    }
    format_env_lines(&p.default_skip_env()).replace('\n', ", ")
}

/// What the badge says for an agent, or `None` when it does not skip: `(text, tooltip)`.
pub fn badge_parts(a: &AgentInfo, flag: &str) -> Option<(String, String)> {
    let shown = a.skip_launched.unwrap_or(a.skip_effective);
    if !shown {
        return None;
    }
    let source = if a.skip_override.is_some() {
        "this agent"
    } else {
        "provider setting"
    };
    let flag = if flag.is_empty() {
        "the skip flag"
    } else {
        flag
    };
    let mut tip = format!("Runs with {flag}. Source: {source}");
    let mut text = "skip permissions".to_string();
    if a.skip_launched.is_some_and(|l| l != a.skip_effective) {
        text.push('*');
        tip.push_str(". Changes at the next start");
    }
    Some((text, tip))
}

/// Warning icon (no text) with its tooltip; nothing when the agent asks before using tools.
pub fn skip_badge<'a>(app: &'a App, a: &AgentInfo) -> Option<Element<'a, Message>> {
    let t = app.t;
    let (text, tip) = badge_parts(a, &flag_text(app, a.provider))?;
    let tip = format!("{text}. {tip}");
    let glyph = if text.ends_with('*') { "⚠*" } else { "⚠" };
    Some(
        tooltip(
            container(label(glyph, TS_MD, t.warn)),
            container(label(tip, TS_XS, t.text))
                .padding(Padding::from([4.0, SP_2]))
                .style(move |_| boxed(t.bg_raised, t.border, R_SM)),
            tooltip::Position::Bottom,
        )
        .into(),
    )
}

/// Small note on an agent row: a saved edit waits for a restart.
pub fn restart_note<'a>(app: &'a App, a: &AgentInfo) -> Option<Element<'a, Message>> {
    let t = app.t;
    let pending = app
        .active_floor_id()
        .is_some_and(|fid| app.restart_pending.contains(&(fid, a.id.clone())));
    (pending && !a.is_archived()).then(|| {
        tooltip(
            badge("restart pending", t.warn, t.state_paused_weak),
            container(label(
                "Saved edit applies at the next start. Use Restart to apply it now.",
                TS_XS,
                t.text,
            ))
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_| boxed(t.bg_raised, t.border, R_SM)),
            tooltip::Position::Bottom,
        )
        .into()
    })
}

/// Agents of the front floor on each model of `p` (agents with an empty model count under the
/// provider's default model).
fn agents_by_model(app: &App, p: Provider, default_model: &str) -> Vec<(String, u32)> {
    let mut v: Vec<(String, u32)> = Vec::new();
    let Some(f) = &app.floor else {
        return v;
    };
    for a in f
        .agents
        .iter()
        .filter(|a| a.provider == p && !a.is_archived())
    {
        let k = model_key(&a.model, default_model).to_string();
        match v.iter_mut().find(|(m, _)| *m == k) {
            Some(e) => e.1 += 1,
            None => v.push((k, 1)),
        }
    }
    v
}

/// The rows of the selected provider's skip section.
pub fn rows_for(app: &App, info: &ProviderInfo) -> Vec<String> {
    let p = info.cfg.provider;
    let used = agents_by_model(app, p, &info.cfg.default_model);
    let in_use: Vec<String> = used.into_iter().map(|(m, _)| m).collect();
    skip_rows(
        p,
        &info.models,
        &info.cfg.default_model,
        &app.skip.saved_models(p),
        &in_use,
    )
}

/// "Skip permissions" section of the Providers detail panel: one switch per model.
pub fn section<'a>(app: &'a App, info: &'a ProviderInfo) -> Element<'a, Message> {
    let t = app.t;
    let p = info.cfg.provider;
    let rows = rows_for(app, info);
    let counts = agents_by_model(app, p, &info.cfg.default_model);
    let flag = flag_text(app, p);
    let intro = if flag.is_empty() {
        "Agents on these models start with the skip flag and never ask before using tools. New models start on.".to_string()
    } else {
        format!("Agents on these models start with {flag} and never ask before using tools. New models start on.")
    };

    let mut list = column![].spacing(SP_1);
    for m in &rows {
        let name = if m.is_empty() {
            "(any model)"
        } else {
            m.as_str()
        };
        let n = counts
            .iter()
            .find(|(k, _)| k == m)
            .map(|(_, n)| *n)
            .unwrap_or(0);
        let count = if n == 0 {
            String::new()
        } else if n == 1 {
            "1 agent".to_string()
        } else {
            format!("{n} agents")
        };
        let on = app.skip.get(p, m);
        let ignore = app.ignore_limit.get(p, m);
        let key = m.clone();
        let ikey = m.clone();
        list = list.push(
            container(
                row![
                    mono(name.to_string(), TS_MD, t.text),
                    label(count, TS_XS, t.text_muted),
                    grow(),
                    label(if on { "skip" } else { "ask" }, TS_XS, t.text_faint),
                    switch(&t, on, move |v| Message::SkipToggle(p, key.clone(), v)),
                    label("ignore limit", TS_XS, t.text_faint),
                    switch(&t, ignore, move |v| {
                        Message::IgnoreLimitToggle(p, ikey.clone(), v)
                    }),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([4.0, SP_3]))
            .width(Length::Fill)
            .style(move |_| boxed(t.bg_raised, t.border, R_SM)),
        );
    }

    let mut col = column![
        row![
            bold("Skip permissions", TS_SM, t.text),
            grow(),
            btn_sm(&t, "All on", Btn::Ghost, Some(Message::SkipAll(p, true))),
            btn_sm(&t, "All off", Btn::Ghost, Some(Message::SkipAll(p, false))),
        ]
        .spacing(SP_1)
        .align_y(Alignment::Center),
        label(intro, TS_XS, t.text_muted),
        label(
            "Ignore limit: start agents on a model even when its usage limit is reached. Off by default; a refused start shows \"limit reached\".",
            TS_XS,
            t.text_muted,
        ),
        list,
    ]
    .spacing(SP_2);
    if app.prov_ui.skip_note {
        col = col.push(label(
            "Applies at the next start of each agent.",
            TS_XS,
            t.accent,
        ));
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(eff: bool, launched: Option<bool>, ov: Option<bool>) -> AgentInfo {
        AgentInfo {
            id: "a".into(),
            name: "A".into(),
            role: String::new(),
            goal: String::new(),
            kind: AgentKind::Agent,
            provider: Provider::ClaudeCode,
            model: "sonnet-5.5".into(),
            cwd: String::new(),
            permission: PermissionMode::Ask,
            skip_override: ov,
            skip_effective: eff,
            skip_launched: launched,
            assist: false,
            state: AgentState::Idle,
            state_age_min: None,
            last_tool: None,
            tokens: None,
            cost_usd: None,
            context_pct: None,
            branch: None,
            objective: None,
            from: None,
            inbox_waiting: 0,
            queue: QueueSummary::default(),
            health: Health::Ok,
            session_missing: false,
            cancelling: false,
            stopping: false,
            stop_reason: None,
            sleep_at: None,
            wake_failed: None,
            handed_off_to: None,
            handed_off_at: None,
            handed_off_from: None,
        }
    }

    #[test]
    fn no_badge_when_the_agent_asks() {
        assert!(badge_parts(&agent(false, None, None), "--x").is_none());
        assert!(badge_parts(&agent(false, Some(false), None), "--x").is_none());
    }

    #[test]
    fn badge_names_the_source_and_the_flag() {
        let (t, tip) = badge_parts(&agent(true, Some(true), None), "--x").unwrap();
        assert_eq!(t, "skip permissions");
        assert_eq!(tip, "Runs with --x. Source: provider setting");
        let (_, tip) = badge_parts(&agent(true, None, Some(true)), "--x").unwrap();
        assert!(tip.contains("Source: this agent"));
    }

    #[test]
    fn a_running_agent_with_a_changed_value_shows_a_star() {
        // running with skip, setting now off: the process still skips
        let (t, tip) = badge_parts(&agent(false, Some(true), None), "--x").unwrap();
        assert_eq!(t, "skip permissions*");
        assert!(tip.ends_with("Changes at the next start"));
        // running with ask, setting now on: nothing runs skipped yet, so no badge
        assert!(badge_parts(&agent(true, Some(false), None), "--x").is_none());
    }

    #[test]
    fn opencode_and_opencode_go_show_skip_env_in_flag_text_and_badge_tooltip() {
        let (app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
        for p in [Provider::OpenCode, Provider::OpenCodeGo] {
            let txt = flag_text(&app, p);
            assert_eq!(txt, r#"OPENCODE_CONFIG_CONTENT={"permission":"allow"}"#);
            let mut a = agent(true, Some(true), None);
            a.provider = p;
            let (_, tip) = badge_parts(&a, &txt).unwrap();
            assert!(tip.contains(r#"OPENCODE_CONFIG_CONTENT={"permission":"allow"}"#));
        }
    }
}
