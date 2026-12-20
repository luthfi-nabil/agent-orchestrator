//! The red recording bar and the questions around a running recording (milestone 10, M10-F03;
//! mockup `meetings.html` `.mt-recbar`; criteria F18.9a, F18.3c). The bar sits under the tab bar,
//! so it shows on every screen and every tab; it appears and goes with `MediaData::recording`.

use iced::widget::{column, container, row};
use iced::{Alignment, Length, Padding};

use crate::app::{App, Message};
use crate::media::*;
use crate::model::FloorId;
use crate::theme::*;
use crate::ui::*;

fn m(x: MediaMsg) -> Message {
    Message::Media(x)
}

/// Does the recording run in another tab than the one in front?
pub fn elsewhere(app: &App, r: &RecInfo) -> bool {
    match (r.floor, app.active_floor_id()) {
        (Some(f), Some(a)) => f != a,
        _ => r.tab != app.media_folder_name(),
    }
}

fn recording_matches_floor(app: &App, r: &RecInfo, floor: FloorId) -> bool {
    match r.floor {
        Some(f) => f == floor,
        None => app
            .tab_key_of_floor(floor)
            .and_then(|k| app.tabs.iter().find(|t| t.key == k))
            .is_some_and(|t| t.name == r.tab),
    }
}

fn level<'a>(t: &Tokens, who: &'static str, pct: u8, note: &'static str) -> El<'a> {
    let mut r = row![label(who, TS_XS, t.text_muted), meter(t, pct, 70.0)]
        .spacing(SP_1)
        .align_y(Alignment::Center);
    if !note.is_empty() {
        r = r.push(label(note, TS_XS, t.text_faint));
    }
    r.into()
}

fn render_bar<'a>(app: &'a App, r: &'a RecInfo, away: bool, wrap: bool) -> El<'a> {
    let t = app.t;
    let d = &app.media.data;
    let (you, others) = d.levels;
    let dot_on = app.ticks % 30 < 20;
    let dot = label("●", TS_MD, if dot_on { t.danger } else { t.danger_weak });
    let mut row_ = row![
        dot,
        bold("REC", TS_XS, t.danger),
        bold(ellipsize(&r.title, 32), TS_MD, t.text),
        label(r.what(), TS_SM, t.text_muted),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);
    if away {
        row_ = row_.push(tag(format!("in tab {}", r.tab), t.text_muted));
    }
    row_ = row_
        .push(mono(clock(r.seconds), TS_MD, t.text))
        .push(level(
            &t,
            "You",
            if r.muted { 0 } else { you },
            if r.muted { "muted" } else { "" },
        ))
        .push(level(&t, "Others", others, ""))
        .push(grow());
    if let Some(h) = &r.hint {
        let (bad, text) = h.text();
        let c = if bad { t.danger } else { t.warn };
        row_ = row_.push(tag(format!("{} {text}", if bad { "!" } else { "▲" }), c));
    }
    if app.app_capture_refused() {
        row_ = row_.push(tag("⚠ cannot hide this window from sharing", t.warn));
    }
    if away {
        row_ = row_.push(btn_sm(
            &t,
            "Go to the meeting",
            Btn::Default,
            Some(m(MediaMsg::GoToRecording)),
        ));
    }
    // Realtime with an assistant: the chip with what came since the user looked, and Detach.
    if app.media.assist.realtime && app.media.assist.assistant_on() {
        let n = app.assist_unseen();
        row_ = row_
            .push(btn_sm(
                &t,
                crate::assist::chip_text(n),
                if n > 0 { Btn::Primary } else { Btn::Default },
                Some(m(MediaMsg::AssistOpenPanel)),
            ))
            .push(if app.overlay.win.is_some() {
                btn_sm(
                    &t,
                    "Attach back",
                    Btn::Default,
                    Some(Message::Overlay(crate::overlay::OverlayMsg::AttachBack)),
                )
            } else {
                btn_sm(
                    &t,
                    "Detach ↗",
                    Btn::Default,
                    Some(m(MediaMsg::AssistDetach)),
                )
            });
        // The suggestions window is locked (clicks pass through it): it is unlocked from here.
        if app.overlay.is_locked() {
            row_ = row_.push(btn_sm(
                &t,
                "🔒 Unlock window",
                Btn::Default,
                Some(Message::Overlay(crate::overlay::OverlayMsg::Unlock)),
            ));
        }
    }
    row_ = row_
        .push(btn_sm(
            &t,
            if r.muted {
                "Microphone muted · Unmute"
            } else {
                "Mute microphone"
            },
            Btn::Default,
            Some(m(MediaMsg::Mute)),
        ))
        .push(btn_sm(
            &t,
            "■ Stop",
            Btn::Danger,
            Some(m(MediaMsg::StopRecording)),
        ));
    let (bg, line) = (t.danger_weak, t.danger);
    let content: El<'a> = if wrap {
        row_.wrap().vertical_spacing(SP_1).into()
    } else {
        row_.into()
    };
    container(content)
        .padding(Padding::from([SP_1, SP_4]))
        .width(Length::Fill)
        .style(move |_| boxed(bg, line, 0.0))
        .into()
}

/// The bar, or `None` when nothing records (or the build has no recording).
pub fn bar(app: &App) -> Option<El<'_>> {
    let r = app.media.data.recording.as_ref()?;
    let away = elsewhere(app, r);
    Some(render_bar(app, r, away, false))
}

/// The recording bar inside a moved floor window when `floor` owns the active recording (M24b).
pub fn bar_for_floor(app: &App, floor: FloorId) -> Option<El<'_>> {
    let r = app.media.data.recording.as_ref()?;
    recording_matches_floor(app, r, floor).then(|| render_bar(app, r, false, true))
}

/// Closing a tab that records: stop and save first, or keep recording.
pub fn close_dialog(app: &App, key: crate::app::TabKey) -> El<'_> {
    let t = app.t;
    let name = app
        .tabs
        .iter()
        .find(|x| x.key == key)
        .map_or(String::new(), |x| x.name.clone());
    let (title, secs) = app
        .media
        .data
        .recording
        .as_ref()
        .map_or((String::new(), 0), |r| (r.title.clone(), r.seconds));
    let body = column![
        label(format!("The tab {name} is recording \"{title}\" ({}).", clock(secs)), TS_MD, t.text),
        label("• Stop and close: the recording is saved. The transcript is made when you open this folder again.", TS_SM, t.text_muted),
        label("• Keep recording: the tab stays open.", TS_SM, t.text_muted),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(
            &t,
            "Keep recording",
            Btn::Default,
            Some(Message::CloseModal)
        ),
        btn(
            &t,
            "Stop recording and close",
            Btn::Danger,
            Some(m(MediaMsg::CloseTabStop(key)))
        ),
    ]
    .spacing(SP_2);
    crate::screens::tabs::dialog_frame(&t, &format!("Close {name}?"), body.into(), foot.into())
}

/// Closing the window while a recording runs.
pub fn quit_dialog(app: &App) -> El<'_> {
    let t = app.t;
    let (title, secs) = app
        .media
        .data
        .recording
        .as_ref()
        .map_or((String::new(), 0), |r| (r.title.clone(), r.seconds));
    let body = column![
        label(format!("A recording is running: \"{title}\" ({}).", clock(secs)), TS_MD, t.text),
        label("• Stop and quit: the recording is saved. The transcript is made the next time you start the app.", TS_SM, t.text_muted),
        label("• Keep recording: the window stays open.", TS_SM, t.text_muted),
    ]
    .spacing(SP_2);
    let foot = row![
        grow(),
        btn(
            &t,
            "Keep recording",
            Btn::Default,
            Some(Message::CloseModal)
        ),
        btn(
            &t,
            "Stop recording and quit",
            Btn::Danger,
            Some(m(MediaMsg::QuitStop))
        ),
    ]
    .spacing(SP_2);
    crate::screens::tabs::dialog_frame(&t, "Quit Agent Monitor?", body.into(), foot.into())
}
