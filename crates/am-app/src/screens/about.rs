//! About dialog (M9-F05; mockup `design/states.html`, part 6): version, commit, build date and the
//! data folders, each with "Open". The commit and the build date are stamped by the release
//! build (`am_engine::version`); outside a checkout they read "unknown".

use std::path::{Path, PathBuf};

use iced::widget::{column, row};
use iced::{Alignment, Element};

use crate::app::{App, Message};
use crate::screens::tabs::dialog_frame;
use crate::theme::*;
use crate::ui::*;

/// One source for the version, the commit and the build date: `am_engine::version` (M9-3).
/// The stamp is set by `am-engine/build.rs`, which only that crate sees.
pub const VERSION: &str = am_engine::version::VERSION;

pub fn commit() -> &'static str {
    am_engine::version::COMMIT
}

pub fn build_date() -> &'static str {
    am_engine::version::BUILD_DATE
}

/// Title bar text: the version after the name (H4e).
pub fn title_version() -> String {
    format!("{VERSION} ({})", commit())
}

/// The three data places the user may want to open: (what, path).
pub fn data_folders(app: &App) -> Vec<(&'static str, PathBuf)> {
    let mut v: Vec<(&'static str, PathBuf)> = vec![];
    if let Some(f) = app.floor.as_ref() {
        v.push(("Floor of this folder", f.folder_path.join(".agentmonitor")));
    }
    if let Some(dir) = am_core::appstate::default_path().parent() {
        v.push(("App settings and state", dir.to_path_buf()));
        v.push(("Logs", dir.join("logs")));
    }
    v
}

/// Open a folder in the file manager. Returns the reason when it did not start.
pub fn open_folder(p: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let cmd = "explorer";
    #[cfg(not(windows))]
    let cmd = "xdg-open";
    if !p.exists() {
        return Err(format!("{} does not exist yet.", p.display()));
    }
    std::process::Command::new(cmd)
        .arg(p)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open {}: {e}", p.display()))
}

pub fn view<'a>(app: &'a App) -> Element<'a, Message> {
    let t = app.t;
    let kv = |k: &'static str, v: String| {
        row![
            label(k, TS_SM, t.text_muted).width(iced::Length::Fixed(90.0)),
            mono(v, TS_SM, t.text)
        ]
        .spacing(SP_3)
    };
    let mut body = column![
        bold("Agent Monitor", TS_XL, t.text),
        kv("Version", VERSION.to_string()),
        kv("Commit", commit().to_string()),
        kv("Built", build_date().to_string()),
        label(
            "Runs subscription CLIs in terminals. No API key is used or sent.",
            TS_SM,
            t.text_muted
        ),
        bold("Data folders", TS_MD, t.text),
    ]
    .spacing(SP_2);
    for (i, (what, p)) in data_folders(app).into_iter().enumerate() {
        body = body.push(
            row![
                column![
                    label(what, TS_SM, t.text),
                    mono(ellipsize(&p.display().to_string(), 64), TS_XS, t.text_faint)
                ]
                .spacing(2),
                grow(),
                btn_sm(&t, "Open", Btn::Default, Some(Message::OpenDataFolder(i))),
            ]
            .align_y(Alignment::Center),
        );
    }
    if let Some(n) = &app.about_note {
        body = body.push(label(n.clone(), TS_SM, t.danger));
    }
    dialog_frame(
        &t,
        "About",
        body.into(),
        row![
            label(
                "User guide: the docs folder next to the program.",
                TS_XS,
                t.text_faint
            ),
            grow(),
            btn(&t, "Close", Btn::Primary, Some(Message::CloseModal)),
        ]
        .align_y(Alignment::Center)
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::const_is_empty)]
    fn the_title_and_about_carry_the_engine_stamp() {
        assert!(!VERSION.is_empty());
        assert!(title_version().starts_with(VERSION));
        // M9-3: the same commit and date as `VERSION.txt` and the `app-start` event
        assert!(title_version().contains(am_engine::version::COMMIT));
        assert_eq!(commit(), am_engine::version::COMMIT);
        assert_eq!(build_date(), am_engine::version::BUILD_DATE);
        assert_ne!(commit(), "dev");
    }

    #[test]
    fn a_missing_folder_is_reported_not_opened() {
        let e = open_folder(Path::new("Z:/no/such/folder-xyz")).unwrap_err();
        assert!(e.contains("does not exist"));
    }
}
