//! S15 Meetings (mockup `design/meetings.html`; plan-m10.md 2.2, 2.8, M10-F02): the list of this
//! folder's recordings with their states, and the "Start recording" dialog. One meeting's own page
//! and the recording bar are M10-F04 and M10-F03. Without the `media` feature the screen says so
//! (F18.10c). Criteria: F18.1a, F18.1e, F18.3a, F18.8b, F18.9b, F18.9d.

use iced::widget::{column, container, mouse_area, opaque, pick_list, row, scrollable, stack};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message};
use crate::media::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

fn m(x: MediaMsg) -> Message {
    Message::Media(x)
}

fn state_color(t: &Tokens, s: MeetingState) -> Color {
    match s {
        MeetingState::Recording => t.danger,
        MeetingState::Finishing | MeetingState::Transcribing | MeetingState::WritingNotes => {
            t.accent
        }
        MeetingState::Done => t.ok,
        MeetingState::Failed(_) => t.danger,
        MeetingState::Interrupted => t.warn,
    }
}

fn mark<'a>(t: &Tokens, word: &'static str, on: bool) -> El<'a> {
    tag(word, if on { t.ok } else { t.text_faint })
}

fn row_view<'a>(t: &Tokens, r: &'a MeetingRow) -> El<'a> {
    let recorded = if r.deleted {
        label("recording deleted", TS_XS, t.text_faint)
    } else if r.mode == RecMode::Video {
        label("▣ video + audio", TS_SM, t.text_muted)
    } else {
        label("♪ audio only", TS_SM, t.text_muted)
    };
    let notes: El<'a> = match r.notes {
        NotesMark::Done => mark(t, "notes", true),
        NotesMark::Off => mark(t, "no notes", false),
        NotesMark::Failed => mark(t, "notes failed", false),
        NotesMark::None => label("–", TS_XS, t.text_faint).into(),
    };
    let cards: El<'a> = match r.cards {
        Some((made, all)) if all > 0 => tag(
            format!("cards {made} of {all}"),
            if made > 0 { t.ok } else { t.text_faint },
        ),
        _ => label("–", TS_XS, t.text_faint).into(),
    };
    let len = if r.state == MeetingState::Recording {
        clock(r.seconds)
    } else {
        dur(r.seconds)
    };
    let size = if r.deleted || r.gb <= 0.0 {
        String::new()
    } else {
        format!("{} GB", r.gb)
    };
    row![
        mono(format!("{} {}", r.date, r.time), TS_SM, t.text_muted).width(Length::Fixed(150.0)),
        bold(ellipsize(&r.title, 44), TS_MD, t.text).width(Length::Fill),
        label(len, TS_SM, t.text).width(Length::Fixed(80.0)),
        container(recorded).width(Length::Fixed(130.0)),
        container(tag(r.state.word(), state_color(t, r.state))).width(Length::Fixed(150.0)),
        container(notes).width(Length::Fixed(100.0)),
        container(cards).width(Length::Fixed(130.0)),
        label(size, TS_XS, t.text_faint).width(Length::Fixed(60.0)),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .padding(Padding::from([SP_2, SP_4]))
    .into()
}

fn header_row<'a>(t: &Tokens) -> El<'a> {
    let h = |s: &'static str, w: f32| label(s, TS_XS, t.text_faint).width(Length::Fixed(w));
    row![
        h("DATE", 150.0),
        label("TITLE", TS_XS, t.text_faint).width(Length::Fill),
        h("LENGTH", 80.0),
        h("RECORDED", 130.0),
        h("STATE", 150.0),
        h("NOTES", 100.0),
        h("PROPOSED CARDS", 130.0),
        h("SIZE", 60.0),
    ]
    .spacing(SP_3)
    .padding(Padding::from([SP_2, SP_4]))
    .into()
}

fn list_view<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let rows = app.meetings();
    if rows.is_empty() {
        return panel(
            &t,
            empty_state(
                &t,
                "No meetings yet",
                "Record a meeting: your screen or one app window, the sound of this PC and your microphone. It is saved in <folder>\\meetings\\. When you stop, it is transcribed on this PC and an agent can write notes and propose cards for the board.",
                Some(("● Start recording", m(MediaMsg::StartOpen))),
            ),
        );
    }
    let mut body = column![header_row(&t), hline(&t)].spacing(0);
    for r in rows {
        let click = mouse_area(row_view(&t, r)).on_press(m(MediaMsg::OpenMeeting(r.id.clone())));
        body = body.push(click).push(hline(&t));
    }
    column![
        panel(&t, body),
        label(
            "Nothing is deleted by itself. Recordings (.wav, .mp4) are kept out of git; the transcript and notes (.md) are not.",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_2)
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let d = &app.media.data;
    if !d.available {
        return container(empty_state(
            &t,
            "Recording is not part of this build",
            "This copy of Agent Monitor was built without the recording feature. Every other screen works as usual.",
            None,
        ))
        .padding(SP_5)
        .into();
    }
    if app.media.page.open.is_some() {
        return crate::screens::meeting::view(app);
    }
    let folder = app.media_folder_name();
    let recording = d.recording.is_some();
    let start = if recording {
        btn(
            &t,
            "■ Stop recording",
            Btn::Danger,
            Some(m(MediaMsg::StopRecording)),
        )
    } else {
        btn(
            &t,
            "● Start recording",
            Btn::Danger,
            Some(m(MediaMsg::StartOpen)),
        )
    };
    let head = row![
        column![
            page_title(&t, "Meetings"),
            label(format!("Recordings of this folder, with their transcripts and notes. For {folder} only."), TS_SM, t.text_muted),
        ]
        .spacing(SP_1),
        grow(),
        btn(&t, "⚙ Recording and speech", Btn::Default, Some(Message::Nav(crate::app::Screen::Media))),
        start,
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let mut page = column![head].spacing(SP_4);
    if let Some(why) = &d.refusal {
        page = page.push(callout(
            &t,
            CalloutKind::Danger,
            "!",
            label(why.clone(), TS_SM, t.text),
        ));
    }
    page = page.push(scrollable(list_view(app)).height(Length::Fill));
    let base: Element<'_, Message> = container(page)
        .padding(SP_5)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    match start_dialog(app) {
        Some(dlg) => {
            let scrim = t.scrim;
            stack![
                base,
                opaque(
                    mouse_area(
                        container(opaque(dlg))
                            .center(Length::Fill)
                            .padding(SP_6)
                            .style(move |_| fill(scrim))
                    )
                    .on_press(m(MediaMsg::StartClose))
                )
            ]
            .into()
        }
        None => base,
    }
}

// ------------------------------------------------------------------------------ start dialog

fn radio_card<'a>(
    t: &Tokens,
    title: &'a str,
    text: &'a str,
    checked: bool,
    on: Option<Message>,
    extra: Option<&'static str>,
) -> El<'a> {
    let (bg, line) = if checked {
        (t.accent_weak, t.accent)
    } else {
        (Color::TRANSPARENT, t.border)
    };
    let mut head = row![
        label(
            if checked { "◉" } else { "○" },
            TS_MD,
            if checked { t.accent } else { t.text_muted }
        ),
        bold(title, TS_SM, t.text)
    ]
    .spacing(SP_2);
    if let Some(x) = extra {
        head = head.push(tag(x, t.text_muted));
    }
    let body = container(column![head, label(text, TS_XS, t.text_muted)].spacing(SP_1))
        .padding(SP_3)
        .width(Length::Fill)
        .style(move |_| boxed(bg, line, R_MD));
    match on {
        Some(msg) => mouse_area(body).on_press(msg).into(),
        None => body.into(),
    }
}

fn source_item<'a>(
    t: &Tokens,
    i: usize,
    name: &'a str,
    detail: String,
    on: bool,
    last: bool,
) -> El<'a> {
    let bg = if on {
        t.accent_weak
    } else {
        Color::TRANSPARENT
    };
    let mut r = row![
        label(
            if on { "◉" } else { "○" },
            TS_SM,
            if on { t.accent } else { t.text_muted }
        ),
        label(name, TS_SM, t.text),
        label(detail, TS_XS, t.text_faint),
        grow(),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if last {
        r = r.push(tag("last used", t.text_muted));
    }
    mouse_area(
        container(r)
            .padding(Padding::from([SP_1 + 2.0, SP_3]))
            .width(Length::Fill)
            .style(move |_| fill(bg)),
    )
    .on_press(m(MediaMsg::DSource(i)))
    .into()
}

fn source_list<'a>(app: &'a App, f: &StartForm) -> El<'a> {
    let t = app.t;
    let d = &app.media.data;
    let last = d.settings.last_source.as_deref();
    let mut col = column![label("Whole screen", TS_XS, t.text_faint)].spacing(0);
    for (i, s) in d.sources.displays.iter().enumerate() {
        col = col.push(source_item(
            &t,
            i,
            &s.name,
            s.detail.clone(),
            f.source == Some(i),
            last == Some(s.name.as_str()),
        ));
    }
    col = col
        .push(vgap(SP_2))
        .push(label("One app window", TS_XS, t.text_faint));
    let n = d.sources.displays.len();
    for (j, w) in d.sources.windows.iter().enumerate() {
        let on = f.source == Some(n + j);
        let was = last.is_some_and(|l| l == format!("Window: {}", w.title));
        col = col.push(source_item(&t, n + j, &w.title, w.program.clone(), on, was));
    }
    let (bg, line) = (t.bg_sunken, t.border);
    container(scrollable(col).height(Length::Fixed(150.0)))
        .padding(SP_2)
        .style(move |_| boxed(bg, line, R_MD))
        .into()
}

fn gate_boxes<'a>(t: &Tokens, g: &StartGate) -> Vec<El<'a>> {
    let mut v: Vec<El<'a>> = Vec::new();
    match &g.refusal {
        Some(Refusal::Busy { tab, title, seconds }) => v.push(callout(
            t,
            CalloutKind::Danger,
            "!",
            label(format!("Another recording is running. The tab {tab} is recording \"{title}\" ({}). Only one recording can run at a time: there is one microphone and one graphics card. Stop it first.", clock(*seconds)), TS_SM, t.text),
        )),
        Some(Refusal::NoSpace { free_mb, drive }) => v.push(callout(
            t,
            CalloutKind::Danger,
            "!",
            label(format!("Not enough space to start. {free_mb} MB free on {drive}. At least {REFUSE_BELOW_MB} MB is needed. Free some space or delete an old recording."), TS_SM, t.text),
        )),
        Some(Refusal::NoMic) => v.push(callout(
            t,
            CalloutKind::Danger,
            "!",
            label("No microphone found. Plug one in, then press Refresh.", TS_SM, t.text),
        )),
        Some(Refusal::NoSource) => v.push(callout(t, CalloutKind::Danger, "!", label("Pick a screen or an app window to record, or choose Audio only.", TS_SM, t.text))),
        None => {}
    }
    for w in &g.warnings {
        v.push(match w {
            Warning::LowSpace { gb_per_hour, free_mb, hours, drive } => callout(
                t,
                CalloutKind::Warn,
                "▲",
                label(format!("Little space left. About {gb_per_hour:.2} GB per hour (estimate) · {} free on {drive} · room for about {}. The recording stops by itself when less than 300 MB is left.", size_mb(*free_mb as f32), dur((*hours * 3600.0) as u32)), TS_SM, t.text),
            ),
            Warning::NoModel => callout(
                t,
                CalloutKind::Warn,
                "▲",
                row![
                    label("The speech model is not downloaded yet. You can record now; the transcript is made when the download is finished (large-v3-turbo, 1.5 GB, one time).", TS_SM, t.text).width(Length::Fill),
                    btn_sm(t, "Download…", Btn::Default, Some(m(MediaMsg::GoSettings))),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            ),
        });
    }
    v
}

fn device_line<'a>(t: &Tokens, who: &'a str, name: String, pct: u8, bad: bool) -> El<'a> {
    row![
        label(who, TS_XS, t.text_faint).width(Length::Fixed(170.0)),
        label(name, TS_SM, if bad { t.danger } else { t.text }).width(Length::Fill),
        if bad {
            label("plug one in, then ↻", TS_XS, t.text_faint).into()
        } else {
            meter(t, pct, 100.0)
        },
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center)
    .into()
}

fn sound_section<'a>(app: &'a App) -> El<'a> {
    let t = app.t;
    let d = &app.media.data;
    let s = &d.settings;
    let mic = s
        .mic
        .clone()
        .unwrap_or_else(|| d.sources.default_mic.clone());
    let out = s
        .output
        .clone()
        .unwrap_or_else(|| d.sources.default_output.clone());
    let no_mic = d.sources.mics.is_empty();
    column![
        row![label("Sound", TS_SM, t.text_muted), grow(), btn_sm(&t, "Change devices", Btn::Ghost, Some(m(MediaMsg::GoSettings)))].align_y(Alignment::Center),
        device_line(&t, "Microphone (You)", if no_mic { "No microphone found".into() } else { mic }, d.levels.0, no_mic),
        device_line(&t, "Sound of this PC (Others)", out, d.levels.1, false),
        label("Both devices were opened as a test. Use headphones: with speakers your microphone also hears the others, and their words can show up twice.", TS_XS, t.text_faint),
    ]
    .spacing(SP_1)
    .into()
}

fn notes_tick<'a>(t: &Tokens, on: bool) -> El<'a> {
    let msg = m(MediaMsg::DNotes(!on));
    mouse_area(
        row![
            label(if on { "☑" } else { "☐" }, TS_LG, if on { t.accent } else { t.text_muted }),
            column![
                bold("Write notes with an agent", TS_SM, t.text),
                label("A temp agent reads the transcript and writes the summary, decisions, action items and proposed cards. The transcript text is sent to that agent's provider (Claude Code, Anthropic). The sound and the video never leave this PC. Without the tick, everything stays on this PC and you get the transcript only.", TS_XS, t.text_muted),
            ]
            .spacing(2),
        ]
        .spacing(SP_3),
    )
    .on_press(msg)
    .into()
}

/// Under the two cards: why Realtime cannot be chosen, or the assistant pick and its two lines
/// (F19.1b, F19.1c, F19.1d, F19.7c).
fn assist_details<'a>(
    app: &'a App,
    f: &StartForm,
    refusal: Option<&crate::assist::RealtimeRefusal>,
    realtime: bool,
) -> El<'a> {
    use crate::assist::*;
    let t = app.t;
    if let Some(r) = refusal {
        return callout(&t, CalloutKind::Warn, "▲", label(r.text(), TS_SM, t.text));
    }
    if !realtime {
        return column![].into();
    }
    let orch = orchestrator_of(app.floor.as_ref());
    let opts = app.assistant_options();
    let cur = current_label(&opts, f.assistant, f.pick.as_ref());
    let target = resolve(f.assistant, f.pick.as_ref(), orch.as_ref());
    let labels: Vec<String> = opts.iter().map(|o| o.label.clone()).collect();
    let tt = t;
    let mut v = column![
        label("Which AI helps in this meeting", TS_SM, t.text_muted),
        pick_list(labels, Some(cur), |l| m(MediaMsg::DAssistant(l)))
            .text_size(TS_MD)
            .padding(Padding::from([6.0, SP_3]))
            .width(Length::Fill)
            .style(move |_, s| pick_style(&tt, s))
            .menu_style(move |_| menu_style(&tt)),
        label(provider_line(target.as_ref()), TS_XS, t.text_muted),
    ]
    .spacing(SP_1);
    if let Some(n) = limit_line(app.floor.as_ref(), target.as_ref()) {
        v = v.push(callout(&t, CalloutKind::Warn, "▲", label(n, TS_XS, t.text)));
    }
    v.into()
}

pub fn start_dialog(app: &App) -> Option<El<'_>> {
    let f = app.media.ui.dialog.as_ref()?;
    let t = app.t;
    let d = &app.media.data;
    let gate = start_gate(d, f);
    let video = f.mode == RecMode::Video;
    let tt = t;
    let title = column![
        label("Title", TS_SM, t.text_muted),
        undo_input(
            UndoKey::new("meetings.title", app.undo_scope("")),
            "meeting",
            &f.title,
            |s| m(MediaMsg::DTitle(s))
        )
        .on_submit(m(MediaMsg::DStart))
        .size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .style(move |_, s| input_style(&tt, s, false)),
        label(
            format!("Folder: {}", folder_preview(&f.date, &f.time, &f.title)),
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_1);
    let mode = row![
        radio_card(
            &t,
            "Video + audio",
            "The screen or one app window, the sound of this PC and your microphone.",
            video,
            Some(m(MediaMsg::DMode(RecMode::Video))),
            None
        ),
        radio_card(
            &t,
            "Audio only",
            "The sound of this PC and your microphone. The screen is never captured.",
            !video,
            Some(m(MediaMsg::DMode(RecMode::Audio))),
            None
        ),
    ]
    .spacing(SP_3);
    let refusal = crate::assist::realtime_refusal(d);
    let realtime = f.assist == crate::assist::Assist::Realtime && refusal.is_none();
    let assist = row![
        radio_card(
            &t,
            "After finished",
            "Transcript and summary when the recording stops.",
            !realtime,
            Some(m(MediaMsg::DAssist(crate::assist::Assist::After))),
            None
        ),
        radio_card(
            &t,
            "Realtime",
            "Live transcript and suggestions during the meeting, from this folder's board, inbox and agents.",
            realtime,
            refusal
                .is_none()
                .then(|| m(MediaMsg::DAssist(crate::assist::Assist::Realtime))),
            refusal.is_some().then_some("not available")
        ),
    ]
    .spacing(SP_3);
    let assist_more = assist_details(app, f, refusal.as_ref(), realtime);
    let mut body = column![].spacing(SP_3);
    if !d.settings.notice_seen {
        body = body.push(callout(
            &t,
            CalloutKind::Info,
            "ⓘ",
            crate::screens::media::notice_text(&t),
        ));
    }
    for b in gate_boxes(&t, &gate) {
        body = body.push(b);
    }
    body = body
        .push(title)
        .push(column![label("What to record", TS_SM, t.text_muted), mode].spacing(SP_1));
    if video {
        body = body.push(
            column![
                row![label("Which screen or app", TS_SM, t.text_muted), grow(), btn_sm(&t, "↻ Refresh the list", Btn::Ghost, Some(m(MediaMsg::DRefresh)))].align_y(Alignment::Center),
                source_list(app, f),
                label(format!("{} pictures per second, {}. A window that is closed ends the video; the sound keeps recording.", d.settings.fps, d.settings.resolution.to_string().to_lowercase()), TS_XS, t.text_faint),
            ]
            .spacing(SP_1),
        );
    }
    let est = gb_per_hour(f.mode, &d.settings, 1440);
    body = body
        .push(
            column![label("When to show the result", TS_SM, t.text_muted), assist]
                .push(assist_more)
                .spacing(SP_1),
        )
        .push(notes_tick(&t, f.notes))
        .push(sound_section(app))
        .push(label(
            format!("About {est:.2} GB per hour (estimate) · {} free on {} · stops by itself after {} hours", size_mb(d.free_mb as f32), d.drive, d.settings.max_hours),
            TS_XS,
            t.text_muted,
        ));
    let model_line = if d.model_ready() {
        format!("Speech model: {} · on this PC", d.settings.model)
    } else {
        format!("Speech model: {} · not downloaded", d.settings.model)
    };
    let foot_note = if gate.can_start() {
        model_line
    } else {
        "Start is not possible: see the red box above.".to_owned()
    };
    let foot = row![
        label(foot_note, TS_XS, t.text_faint),
        grow(),
        btn(&t, "Cancel", Btn::Default, Some(m(MediaMsg::StartClose))),
        btn(
            &t,
            "● Start recording",
            Btn::Danger,
            gate.can_start().then(|| m(MediaMsg::DStart))
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let (bg, line) = (t.bg_surface, t.border_strong);
    Some(
        container(
            column![
                row![
                    bold("Start recording", TS_LG, t.text),
                    grow(),
                    label("saved in <folder>\\meetings\\", TS_XS, t.text_faint)
                ]
                .align_y(Alignment::Center),
                scrollable(
                    container(body)
                        .padding(Padding {
                            right: SP_3,
                            ..Padding::ZERO
                        })
                        .width(Length::Fill)
                )
                .width(Length::Fill)
                .height(Length::Fill),
                foot,
            ]
            .spacing(SP_3)
            .height(Length::Fill),
        )
        .padding(SP_5)
        .width(Length::Fixed(640.0))
        .height(Length::Fixed(modal_height(app.win_size.height, 720.0)))
        .style(move |_| boxed(bg, line, R_LG))
        .into(),
    )
}
