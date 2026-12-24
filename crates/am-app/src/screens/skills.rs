//! S4 Agent detail, Skills tab (mockup: design/agent-detail.html, `#skills`): installed skills of
//! one agent, install from a folder, remove with a confirmation.

use std::path::Path;

use iced::widget::{button, column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::*;
use crate::screens::tabs::dialog_frame;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

/// Can this folder be installed? Returns the skill name (the folder name) or the reason not.
pub fn check_source(p: &Path) -> Result<String, String> {
    if p.as_os_str().is_empty() {
        return Err("Type or paste the path of a skill folder.".into());
    }
    if !p.is_dir() {
        return Err("That is not a folder.".into());
    }
    if !p.join("SKILL.md").is_file() {
        return Err("No SKILL.md in that folder, so it is not a skill.".into());
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    // The one rule of the engine, so the screen never accepts a name the install refuses (M4-R7).
    let ok = am_core::skills::valid_name(&name);
    if ok {
        Ok(name)
    } else {
        Err(
            "The folder name may only have letters, digits, - _ and . (not first), up to 64 characters: it becomes the skill name."
                .into(),
        )
    }
}

pub fn view<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message> {
    let t = app.t;
    let data = app
        .active_floor_id()
        .and_then(|f| app.mem_ui.skills.get(&(f, a.id.clone())));
    let Some(d) = data else {
        return container(label("Reading the skills…", TS_MD, t.text_muted))
            .center(Length::Fill)
            .into();
    };

    // ---- install bar
    let path = app.mem_ui.skill_path.trim().trim_matches('"').to_string();
    let verdict = if path.is_empty() {
        None
    } else {
        Some(check_source(Path::new(&path)))
    };
    let taken = verdict
        .as_ref()
        .and_then(|v| v.as_ref().ok())
        .is_some_and(|n| d.skills.iter().any(|s| &s.name == n));
    let skill_ph = "Folder with SKILL.md, for example D:\\skills\\my-skill";
    let input = if d.install_allowed {
        undo_input(
            UndoKey::new("skills.path", app.undo_scope(&a.id)),
            skill_ph,
            &app.mem_ui.skill_path,
            Message::SkillPath,
        )
    } else {
        // Install is not allowed: a read-only box with no history.
        plain_input("install not allowed", skill_ph, &app.mem_ui.skill_path)
    }
    .on_submit_maybe(d.install_allowed.then_some(Message::SkillInstall(false)))
    .font(MONO)
    .size(TS_SM)
    .padding(Padding::from([6.0, SP_3]))
    .width(Length::Fill)
    .style(move |_, s| input_style(&t, s, verdict_err(&path).is_some()));
    let can = matches!(&verdict, Some(Ok(_))) && !taken && d.install_allowed;
    let mut install = row![
        input,
        btn(
            &t,
            "Browse…",
            Btn::Default,
            d.install_allowed.then_some(Message::SkillBrowse)
        ),
        btn(
            &t,
            "Install",
            Btn::Primary,
            can.then_some(Message::SkillInstall(false))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if taken && d.install_allowed {
        install = install.push(btn(
            &t,
            "Replace installed",
            Btn::Danger,
            Some(Message::SkillInstall(true)),
        ));
    }
    let hint: Element<'a, Message> = match &verdict {
        _ if !d.install_allowed => label(
            if d.note.is_empty() {
                format!("{} does not load skills from the agent folder.", a.provider.name())
            } else {
                d.note.clone()
            },
            TS_XS,
            t.warn,
        )
        .into(),
        None => label(
            "The folder is copied into the agent. Pick a folder with a SKILL.md, or paste its path.",
            TS_XS,
            t.text_faint,
        )
        .into(),
        Some(Err(e)) => label(e.clone(), TS_XS, t.danger).into(),
        Some(Ok(n)) if taken => label(
            format!("A skill named {n} is already installed. Replace it, or rename the folder."),
            TS_XS,
            t.warn,
        )
        .into(),
        Some(Ok(n)) => label(format!("Ready: installs as {n}."), TS_XS, t.ok).into(),
    };
    let mut top = column![
        row![
            bold("Skills", TS_LG, t.text),
            label(format!("{} installed", d.skills.len()), TS_SM, t.text_muted),
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
        install,
        hint,
    ]
    .spacing(SP_2);
    if !d.dir.is_empty() {
        top = top.push(label(
            format!(
                "Skills folder: {} · {}",
                d.dir,
                if d.verified {
                    "verified"
                } else {
                    "not verified"
                }
            ),
            TS_XS,
            t.text_faint,
        ));
    }
    if !d.verified && d.install_allowed {
        top = top.push(callout(
            &t,
            CalloutKind::Warn,
            "!",
            label(
                format!(
                    "Skills are stored for {}, but its CLI may not read this folder. Only Claude Code is confirmed to.",
                    a.provider.name()
                ),
                TS_SM,
                t.text,
            ),
        ));
    }

    // ---- list and detail
    let sel = app
        .mem_ui
        .skill_selected
        .as_ref()
        .filter(|n| d.skills.iter().any(|s| &s.name == *n))
        .cloned()
        .or_else(|| d.skills.first().map(|s| s.name.clone()));
    let mut list = column![].spacing(SP_1);
    if d.skills.is_empty() {
        list = list.push(empty_state(
            &t,
            "No skills installed",
            "A skill is a folder with a SKILL.md that the agent can use.",
            d.install_allowed
                .then_some(("Browse…", Message::SkillBrowse)),
        ));
    }
    for s in &d.skills {
        let on = sel.as_deref() == Some(s.name.as_str());
        let (bg, fg) = if on {
            (t.bg_selected, t.text)
        } else {
            (iced::Color::TRANSPARENT, t.text_muted)
        };
        list = list.push(
            button(
                column![
                    mono(s.name.clone(), TS_SM, fg),
                    label(
                        if d.not_loaded {
                            "not loaded by this CLI".to_string()
                        } else {
                            ellipsize(&s.description, 44)
                        },
                        TS_XS,
                        if d.not_loaded { t.warn } else { t.text_faint },
                    ),
                ]
                .spacing(2),
            )
            .width(Length::Fill)
            .padding(Padding::from([SP_2, SP_3]))
            .style(move |_, _| button::Style {
                background: Some(iced::Background::Color(bg)),
                text_color: fg,
                border: iced::Border {
                    radius: R_MD.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .on_press(Message::SkillSelect(s.name.clone())),
        );
    }
    let detail: Element<'a, Message> = match sel.and_then(|n| d.skills.iter().find(|s| s.name == n))
    {
        None => label("Select a skill to see its details.", TS_MD, t.text_faint).into(),
        Some(s) => column![
            row![
                bold(s.name.clone(), TS_LG, t.text),
                tag("installed", t.ok),
                grow(),
                btn(
                    &t,
                    "Remove",
                    Btn::Danger,
                    Some(Message::SkillRemoveAsk(s.name.clone()))
                ),
            ]
            .spacing(SP_3)
            .align_y(Alignment::Center),
            label(
                if s.description.is_empty() {
                    "No description in SKILL.md.".to_string()
                } else {
                    s.description.clone()
                },
                TS_MD,
                t.text
            ),
            row![
                label("Folder", TS_XS, t.text_faint),
                mono(s.path.clone(), TS_SM, t.text)
            ]
            .spacing(SP_3),
            row![
                label("Size", TS_XS, t.text_faint),
                label(fmt_bytes(s.bytes), TS_SM, t.text)
            ]
            .spacing(SP_3),
            label(
                "Removing deletes the skill folder from this agent.",
                TS_XS,
                t.text_faint,
            ),
        ]
        .spacing(SP_3)
        .into(),
    };
    column![
        container(top)
            .padding(SP_4)
            .width(Length::Fill)
            .style(move |_| fill(t.bg_surface)),
        hline(&t),
        row![
            container(scrollable(list).height(Length::Fill))
                .padding(SP_3)
                .width(Length::Fixed(300.0))
                .height(Length::Fill)
                .style(move |_| fill(t.bg_surface)),
            vsep(&t),
            container(detail).padding(SP_5).width(Length::Fill),
        ]
        .height(Length::Fill),
    ]
    .into()
}

fn verdict_err(path: &str) -> Option<String> {
    if path.is_empty() {
        None
    } else {
        check_source(Path::new(path)).err()
    }
}

pub fn remove_dialog<'a>(app: &'a App, name: &'a str) -> Element<'a, Message> {
    let t = app.t;
    let body = column![
        label(
            format!("Remove the skill {name} from this agent?"),
            TS_MD,
            t.text
        ),
        label(
            "Its folder is deleted from the agent. A running session keeps what it already loaded until its next start or clear.",
            TS_SM,
            t.text_muted
        ),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(Message::CloseModal)),
        btn(
            &t,
            "Remove skill",
            Btn::Danger,
            Some(Message::SkillRemove(name.to_string()))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    dialog_frame(&t, "Remove skill", body.into(), foot.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_checks() {
        assert!(check_source(Path::new("")).is_err());
        assert!(check_source(Path::new("Z:/does/not/exist")).is_err());
        let dir = std::env::temp_dir().join(format!("am-skill-check-{}", std::process::id()));
        let skill = dir.join("good-skill");
        std::fs::create_dir_all(&skill).unwrap();
        assert!(check_source(&skill).unwrap_err().contains("SKILL.md"));
        std::fs::write(skill.join("SKILL.md"), "---\nname: good-skill\n---\n").unwrap();
        assert_eq!(check_source(&skill).unwrap(), "good-skill");
        let bad = dir.join("bad name");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("SKILL.md"), "x").unwrap();
        assert!(check_source(&bad).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
