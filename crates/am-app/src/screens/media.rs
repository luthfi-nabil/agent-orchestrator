//! S16 Recording and speech (mockup `design/media-settings.html`; plan-m10.md 2.9, M10-F01).
//! App-wide settings for meetings and voice input: the speech model list with download progress,
//! the graphics card line, video, sound with the level test, notes, the push-to-talk shortcut,
//! storage and the recording notice. Every change is saved at once (`MediaMsg` -> one
//! `MediaCmd::Set`). The five settings Feature 18 names carry a "Feature 18" mark.
//! Criteria: F18.2a to F18.2e, F18.4a, F18.4b, F18.9b, F18.10c.

use iced::widget::{column, container, pick_list, row, scrollable};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::media::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

fn m(x: MediaMsg) -> Message {
    Message::Media(x)
}

/// One settings row: the name (with hint and an optional Feature 18 mark) and the control.
fn setting<'a>(
    t: &Tokens,
    name: &'a str,
    hint: Option<&'a str>,
    f18: bool,
    control: impl Into<El<'a>>,
) -> El<'a> {
    let mut k = row![bold(name, TS_SM, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if f18 {
        k = k.push(tag("Feature 18", t.accent));
    }
    let mut left = column![k].spacing(2);
    if let Some(h) = hint {
        left = left.push(label(h, TS_XS, t.text_faint));
    }
    column![
        row![
            container(left).width(Length::Fixed(220.0)),
            container(control).width(Length::Fill)
        ]
        .spacing(SP_4)
        .padding(Padding::from([SP_3, SP_4])),
        hline(t)
    ]
    .into()
}

fn group<'a>(t: &Tokens, title: &'a str, note: &'a str, rows: Vec<El<'a>>) -> El<'a> {
    let head = row![
        section_title(t, title),
        grow(),
        label(note, TS_XS, t.text_faint)
    ]
    .align_y(Alignment::Center);
    let mut body = column![].spacing(0);
    for r in rows {
        body = body.push(r);
    }
    panel(
        t,
        column![
            container(head).padding(Padding::from([SP_3, SP_4])),
            hline(t),
            body
        ],
    )
}

fn picker<'a, V>(t: &Tokens, options: Vec<V>, current: V, on: impl Fn(V) -> Message + 'a) -> El<'a>
where
    V: ToString + PartialEq + Clone + 'a,
{
    let t = *t;
    pick_list(options, Some(current), on)
        .text_size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .width(Length::Fixed(420.0))
        .style(move |_, s| pick_style(&t, s))
        .menu_style(move |_| menu_style(&t))
        .into()
}

fn seg<'a, V: Copy + PartialEq + 'a>(
    t: &Tokens,
    items: Vec<(&str, V)>,
    cur: V,
    on: impl Fn(V) -> MediaMsg + 'a,
) -> El<'a> {
    segmented(
        t,
        items.into_iter().map(|(l, v)| (l.to_owned(), v)).collect(),
        cur,
        move |v| m(on(v)),
    )
}

fn stepper<'a>(t: &Tokens, value: u8, unit: &'a str, on: fn(i8) -> MediaMsg) -> El<'a> {
    row![
        btn_sm(t, "−", Btn::Default, Some(m(on(-1)))),
        container(bold(value.to_string(), TS_MD, t.text))
            .width(Length::Fixed(28.0))
            .center_x(Length::Fixed(28.0)),
        btn_sm(t, "+", Btn::Default, Some(m(on(1)))),
        label(unit, TS_SM, t.text_muted),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center)
    .into()
}

fn switch_row<'a>(
    t: &Tokens,
    on: bool,
    word: &'a str,
    f: impl Fn(bool) -> MediaMsg + 'a,
) -> El<'a> {
    row![switch(t, on, move |b| m(f(b))), label(word, TS_SM, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center)
        .into()
}

// ------------------------------------------------------------------------------ speech

fn model_row<'a>(t: &Tokens, d: &MediaData, r: &'a ModelRow) -> El<'a> {
    let in_use = d.settings.model == r.name;
    let name = r.name.clone();
    let (state, mut acts): (El<'a>, Vec<El<'a>>) = match &r.state {
        ModelState::Have => (
            tag(
                if in_use {
                    "downloaded · in use"
                } else {
                    "downloaded"
                },
                t.ok,
            ),
            {
                let mut v = Vec::new();
                if !in_use {
                    v.push(btn_sm(
                        t,
                        "Use this model",
                        Btn::Default,
                        Some(m(MediaMsg::ModelUse(name.clone()))),
                    ));
                }
                v.push(btn_sm(
                    t,
                    "Delete",
                    Btn::Danger,
                    Some(m(MediaMsg::ModelDelete(name.clone()))),
                ));
                v
            },
        ),
        ModelState::Loading(p) => (
            progress(
                t,
                *p,
                format!(
                    "{p} % · {} of {}",
                    size_mb(r.mb as f32 * *p as f32 / 100.0),
                    r.size_text()
                ),
            ),
            vec![btn_sm(
                t,
                "Cancel",
                Btn::Default,
                Some(m(MediaMsg::ModelCancel(name.clone()))),
            )],
        ),
        ModelState::Stopped(p) => (
            progress(t, *p, format!("stopped at {p} %")),
            vec![
                btn_sm(
                    t,
                    "Continue download",
                    Btn::Primary,
                    Some(m(MediaMsg::ModelGet(name.clone()))),
                ),
                btn_sm(
                    t,
                    "Remove",
                    Btn::Danger,
                    Some(m(MediaMsg::ModelDelete(name.clone()))),
                ),
            ],
        ),
        ModelState::Bad => (
            tag("check failed · file not used", t.danger),
            vec![btn_sm(
                t,
                "Download again",
                Btn::Primary,
                Some(m(MediaMsg::ModelGet(name.clone()))),
            )],
        ),
        ModelState::None => (
            label("not downloaded", TS_XS, t.text_faint).into(),
            vec![btn_sm(
                t,
                format!("Download · {}", r.size_text()),
                if in_use { Btn::Primary } else { Btn::Default },
                Some(m(MediaMsg::ModelGet(name.clone()))),
            )],
        ),
    };
    let mut title = row![mono(r.name.clone(), TS_SM, t.text)].spacing(SP_2);
    if r.name == "large-v3-turbo" {
        title = title.push(tag("default", t.text_muted));
    }
    let mut actions = row![].spacing(SP_2).align_y(Alignment::Center);
    for a in acts.drain(..) {
        actions = actions.push(a);
    }
    container(
        row![
            column![title, label(r.note.clone(), TS_XS, t.text_muted)]
                .spacing(2)
                .width(Length::Fill),
            label(r.size_text(), TS_SM, t.text_muted).width(Length::Fixed(64.0)),
            container(state).width(Length::Fixed(200.0)),
            actions,
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_3]))
    .into()
}

fn progress<'a>(t: &Tokens, pct: u8, text: String) -> El<'a> {
    column![meter_plain(t, pct), label(text, TS_XS, t.text_muted)]
        .spacing(2)
        .into()
}

fn meter_plain<'a>(t: &Tokens, pct: u8) -> El<'a> {
    let (track, bar) = (t.bg_raised, t.accent);
    iced::widget::progress_bar(0.0..=100.0, pct as f32)
        .length(Length::Fixed(160.0))
        .girth(Length::Fixed(6.0))
        .style(move |_| iced::widget::progress_bar::Style {
            background: iced::Background::Color(track),
            bar: iced::Background::Color(bar),
            border: iced::Border {
                radius: iced::border::radius(R_PILL),
                ..Default::default()
            },
        })
        .into()
}

fn models_view<'a>(t: &Tokens, d: &'a MediaData) -> El<'a> {
    let mut list = column![].spacing(0);
    if d.no_model_at_all() {
        list = list.push(callout(
            t,
            CalloutKind::Warn,
            "▲",
            label(
                "No speech model on this PC yet. You can record a meeting now; the transcript is made when a model is downloaded. Voice input needs a model.",
                TS_SM,
                t.text,
            ),
        ));
    }
    let mut rows = column![].spacing(0);
    for (i, r) in d.models.iter().enumerate() {
        if i > 0 {
            rows = rows.push(hline(t));
        }
        rows = rows.push(model_row(t, d, r));
    }
    list = list.push(panel(t, rows));
    column![
        list,
        row![
            btn_sm(t, "Use a file I already have…", Btn::Default, Some(m(MediaMsg::UseFile))),
            label("For a PC with no internet: pick a ggml-*.bin file from disk.", TS_XS, t.text_faint),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
        label(
            "Downloads come from the public whisper.cpp model store (huggingface.co). Each file is checked after the download; a damaged file is not used.",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_2)
    .into()
}

fn gpu_view<'a>(t: &Tokens, d: &'a MediaData) -> El<'a> {
    let on = d.settings.gpu;
    let line: El<'a> = if !on {
        row![
            tag("switched off", t.warn),
            label(
                "Speech runs on the processor. Expect it to be several times slower.",
                TS_SM,
                t.text
            )
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center)
        .into()
    } else {
        match &d.gpu {
            GpuState::InUse { name, memory_gb } => row![
                tag("in use", t.ok),
                bold(name.clone(), TS_SM, t.text),
                label(format!("{memory_gb} GB video memory · through Vulkan · the model uses about 2 GB (estimate)"), TS_SM, t.text_muted),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center)
            .into(),
            GpuState::NotUsable { name, reason } => column![
                row![tag("not usable", t.danger), bold(name.clone(), TS_SM, t.text)].spacing(SP_2),
                label(format!("{reason} Until then speech runs on the processor (slower)."), TS_SM, t.text_muted),
            ]
            .spacing(SP_1)
            .into(),
            GpuState::None => column![
                row![tag("none found", t.warn), label("No graphics card that can run the model. Speech runs on the processor.", TS_SM, t.text)].spacing(SP_2),
                label("Suggested: the small model.", TS_SM, t.text_muted),
            ]
            .spacing(SP_1)
            .into(),
            GpuState::Unknown => label("Looking for a graphics card…", TS_SM, t.text_faint).into(),
        }
    };
    column![
        switch_row(t, on, if on { "On" } else { "Off" }, MediaMsg::GpuSwitch),
        line
    ]
    .spacing(SP_2)
    .into()
}

fn speech_panel<'a>(t: &Tokens, d: &'a MediaData, hints: &'a str) -> El<'a> {
    let note = column![
        bold("Mixed Indonesian and English speech", TS_SM, t.text),
        label("The meeting is cut at silences into short pieces, and each piece is written in one language. So a meeting can switch language from sentence to sentence.", TS_SM, t.text),
        label("A sentence that mixes both languages inside itself is written in the language picked for its piece. English words inside Indonesian speech are usually kept, not always. This is a limit of the model.", TS_SM, t.text),
        label("\"Indonesian or English\" keeps the model from mistaking Indonesian for Malay. Choose \"any language\" only when a meeting uses another language.", TS_XS, t.text_faint),
    ]
    .spacing(SP_1);
    let lang = column![
        picker(t, Language::ALL.to_vec(), d.settings.language, |l| m(
            MediaMsg::Language(l)
        )),
        callout(t, CalloutKind::Info, "ⓘ", note),
    ]
    .spacing(SP_2);
    let tt = *t;
    let hint_box: El<'a> = column![
        undo_input(UndoKey::new("media.hints", ""), "Names and terms, separated by commas", hints, |s| m(MediaMsg::HintsEdit(s)))
            .on_submit(m(MediaMsg::HintsSave))
            .size(TS_MD)
            .width(Length::Fixed(420.0))
            .padding(Padding::from([6.0, SP_3]))
            .style(move |_, s| input_style(&tt, s, false)),
        label(format!("{} words · press Enter to save. Added by the app: the folder name, agent names and the titles of open cards. 200 words at most.", hint_words(hints).len()), TS_XS, t.text_faint),
    ]
    .spacing(SP_1)
    .into();
    group(
        t,
        "Speech to text",
        "runs on this PC · no key, no account · the sound never leaves this PC",
        vec![
            setting(
                t,
                "Speech model",
                Some("Downloaded once. Used for meetings and for voice input."),
                true,
                models_view(t, d),
            ),
            setting(
                t,
                "Use the graphics card",
                Some("Much faster than the processor."),
                false,
                gpu_view(t, d),
            ),
            setting(t, "Language", None, false, lang),
            setting(
                t,
                "Extra hint words",
                Some("Names and terms the model should expect."),
                false,
                hint_box,
            ),
        ],
    )
}

// ------------------------------------------------------------------------------ the rest

fn video_panel<'a>(t: &Tokens, d: &'a MediaData) -> El<'a> {
    let s = &d.settings;
    let est = gb_per_hour(RecMode::Video, s, 1440);
    let res = column![
        picker(t, Resolution::ALL.to_vec(), s.resolution, |r| m(MediaMsg::Resolution(r))),
        label(format!("About {est:.1} GB per hour for a 2560 × 1440 screen (estimate)."), TS_XS, t.text_faint),
        label("1080p and 720p depend on the first technical test. If the encoder cannot scale down, only \"Same as the source\" is offered.", TS_XS, t.text_faint),
    ]
    .spacing(SP_1);
    let last = s.last_source.clone().unwrap_or_else(|| "none yet".into());
    group(
        t,
        "Video",
        "used by \"Video + audio\" recordings",
        vec![
            setting(t, "Resolution", None, true, res),
            setting(
                t,
                "Pictures per second",
                None,
                false,
                row![
                    seg(t, vec![("15", 15u8), ("30", 30u8)], s.fps, MediaMsg::Fps),
                    label("15 is enough for slides and shared screens.", TS_XS, t.text_faint)
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            ),
            setting(
                t,
                "Quality",
                None,
                false,
                row![
                    seg(t, Quality::ALL.iter().map(|q| (q.word(), *q)).collect(), s.quality, MediaMsg::Quality),
                    label("Higher quality makes larger files.", TS_XS, t.text_faint)
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            ),
            setting(
                t,
                "Which screen or app",
                None,
                true,
                column![
                    label("Asked each time you start a recording. Your last choice is first in the list.", TS_SM, t.text),
                    label(format!("Last used: {last}"), TS_XS, t.text_faint),
                ]
                .spacing(SP_1),
            ),
        ],
    )
}

fn level_row<'a>(t: &Tokens, name: &'a str, pct: u8, on: bool) -> El<'a> {
    let shown = if on { pct } else { 0 };
    row![
        label(name, TS_SM, t.text_muted).width(Length::Fixed(190.0)),
        meter(t, shown, 160.0)
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center)
    .into()
}

fn sound_panel<'a>(t: &Tokens, d: &'a MediaData) -> El<'a> {
    let s = &d.settings;
    let cur = |sel: &Option<String>, def: &str, devices: &[String]| {
        let opts = device_options(def, devices);
        let current = sel
            .clone()
            .filter(|n| devices.contains(n))
            .unwrap_or_else(|| opts[0].clone());
        (opts, current)
    };
    let (out_opts, out_cur) = cur(&s.output, &d.sources.default_output, &d.sources.outputs);
    let (mic_opts, mic_cur) = cur(&s.mic, &d.sources.default_mic, &d.sources.mics);
    let out = column![
        picker(t, out_opts, out_cur, |l| m(MediaMsg::Output(l))),
        label("Everything played on this device is recorded, not one app only. Sound played on another device is not recorded.", TS_XS, t.text_faint),
    ]
    .spacing(SP_1);
    let test = column![
        row![
            btn_sm(t, if d.testing { "Stop test" } else { "Start test" }, Btn::Default, Some(m(MediaMsg::TestToggle))),
            column![
                level_row(t, "You · microphone", d.levels.0, d.testing),
                level_row(t, "Others · sound of this PC", d.levels.1, d.testing),
            ]
            .spacing(SP_1),
        ]
        .spacing(SP_4)
        .align_y(Alignment::Center),
        label(
            if d.testing { "Listening on both devices. Nothing is saved." } else { "Speak, and play any sound on the PC: both meters should move." },
            TS_XS,
            t.text_faint
        ),
        label("Use headphones in meetings. With speakers your microphone also hears the others, and their words can show up twice.", TS_XS, t.text_faint),
    ]
    .spacing(SP_2);
    group(
        t,
        "Sound",
        "",
        vec![
            setting(
                t,
                "Audio output to record",
                Some("What the others say. Shown as \"Others\"."),
                true,
                out,
            ),
            setting(
                t,
                "Microphone",
                Some("Your own voice. Shown as \"You\"."),
                true,
                picker(t, mic_opts, mic_cur, |l| m(MediaMsg::Mic(l))),
            ),
            setting(t, "Test", None, false, test),
        ],
    )
}

fn notes_panel<'a>(t: &Tokens, d: &'a MediaData) -> El<'a> {
    let s = &d.settings;
    let on = column![
        switch_row(t, s.notes, if s.notes { "On · you can still untick it for one meeting" } else { "Off" }, MediaMsg::NotesSwitch),
        label("A temp agent reads the transcript and writes the summary, decisions, action items and proposed cards. The transcript text is sent to that agent's provider. The sound and the video never leave this PC.", TS_XS, t.text_faint),
    ]
    .spacing(SP_1);
    let opts: Vec<String> = NOTES_AGENTS.iter().map(|s| (*s).to_owned()).collect();
    let cur = s
        .notes_agent
        .clone()
        .filter(|a| opts.contains(a))
        .unwrap_or_else(|| NOTES_DEFAULT.to_owned());
    let agent = column![
        picker(t, opts, cur, |l| m(MediaMsg::NotesAgent(l))),
        label("It may read the board. It cannot change it: cards are only created when you click \"Create card\".", TS_XS, t.text_faint),
    ]
    .spacing(SP_1);
    group(
        t,
        "Notes",
        "",
        vec![
            setting(
                t,
                "Write notes with an agent after a meeting",
                Some("The starting value of the tick box in the start dialog."),
                false,
                on,
            ),
            setting(
                t,
                "Agent that writes the notes",
                Some("Uses your subscription: about one short session per meeting."),
                false,
                agent,
            ),
        ],
    )
}

/// The "Meeting assistant" group (plan-m11.md 2.10; mockup `media-settings.html`). No turn cap, no
/// budget and no cost setting exists, by decision (F19.6b).
fn assist_panel<'a>(t: &Tokens, app: &'a App) -> El<'a> {
    use crate::assist::*;
    let a = &app.media.data.settings.assist;
    let orch = orchestrator_of(app.floor.as_ref());
    let opts = app.assistant_options();
    let labels: Vec<String> = opts.iter().map(|o| o.label.clone()).collect();
    let cur = current_label(&opts, a.assistant, saved_pick(a).as_ref());
    let target = resolve(a.assistant, saved_pick(a).as_ref(), orch.as_ref());
    let assistant = column![
        picker(t, labels, cur, |l| m(MediaMsg::AssistAssistant(l))),
        label(provider_line(target.as_ref()), TS_XS, t.text_faint),
    ]
    .spacing(SP_1);
    let bopts = backup_options(
        &app.providers,
        a.backup_provider
            .as_deref()
            .map(|p| (p, a.backup_model.as_deref().unwrap_or(""))),
    );
    let bcur = match &a.backup_provider {
        Some(p) => current_label(
            &bopts,
            AssistantMode::Pick,
            Some(&(p.clone(), a.backup_model.clone().unwrap_or_default())),
        ),
        None => NO_BACKUP_LABEL.to_owned(),
    };
    let backup = column![
        picker(
            t,
            bopts.iter().map(|o| o.label.clone()).collect(),
            bcur,
            |l| m(MediaMsg::AssistBackup(l))
        ),
        label(
            "Takes over once when the assistant stops at its provider's usage limit.",
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_1);
    let kind = |k: SuggestionKind, word: &'static str| -> El<'a> {
        switch_row(t, a.shows(k), word, move |on| MediaMsg::AssistKind(k, on))
    };
    let kinds = column![
        kind(
            SuggestionKind::Info,
            "Info: a fact from the board that answers what was said"
        ),
        kind(SuggestionKind::Suggest, "Suggest: something to say or ask"),
        kind(
            SuggestionKind::Warn,
            "Warn: what was said does not match the board"
        ),
        kind(SuggestionKind::Action, "Action: a follow-up for the notes"),
    ]
    .spacing(SP_1);
    group(
        t,
        "Meeting assistant",
        "Realtime meetings",
        vec![
            setting(
                t,
                "At the start of a recording, propose",
                Some("The last choice in the start dialog is remembered."),
                false,
                seg(
                    t,
                    vec![
                        ("After finished", Assist::After),
                        ("Realtime", Assist::Realtime),
                    ],
                    a.propose,
                    MediaMsg::AssistPropose,
                ),
            ),
            setting(
                t,
                "Assistant",
                Some("Default of the start dialog. The text of the meeting goes to its provider."),
                false,
                assistant,
            ),
            setting(t, "Backup assistant", None, false, backup),
            setting(
                t,
                "Pace",
                Some("How often the assistant reads along."),
                false,
                seg(
                    t,
                    vec![
                        ("Fast: at every pause", AssistPace::Fast),
                        ("Calm: once a minute", AssistPace::Calm),
                    ],
                    a.pace,
                    MediaMsg::AssistPace,
                ),
            ),
            setting(
                t,
                "Kinds shown",
                Some("Answers to your questions are always shown."),
                false,
                kinds,
            ),
            setting(
                t,
                "Hide the suggestions window from screen sharing and recordings",
                Some("Off by default: the window can be seen when you share your screen."),
                false,
                switch_row(
                    t,
                    a.hide_overlay_from_capture,
                    if a.hide_overlay_from_capture {
                        "On"
                    } else {
                        "Off"
                    },
                    MediaMsg::AssistHideOverlay,
                ),
            ),
            setting(
                t,
                "Hide the whole Agent Monitor window while a Realtime meeting runs",
                Some(if app.app_capture_refused() {
                    "⚠ Windows refused: this window can still be seen when you share your screen."
                } else {
                    "Also the terminal window. Put back when the meeting ends."
                }),
                false,
                switch_row(
                    t,
                    a.hide_app_from_capture,
                    if a.hide_app_from_capture { "On" } else { "Off" },
                    MediaMsg::AssistHideApp,
                ),
            ),
            setting(
                t,
                "Suggestions window: see-through level",
                Some("40 to 100 %. Text stays solid."),
                false,
                stepper(t, a.overlay_opacity as u8, "%", MediaMsg::AssistOpacity),
            ),
            setting(
                t,
                "Suggestions window: how many it shows",
                Some("1 to 8."),
                false,
                stepper(t, a.overlay_rows as u8, "suggestions", MediaMsg::AssistRows),
            ),
            setting(
                t,
                "Suggestions window: also show the last line of live text",
                None,
                false,
                switch_row(
                    t,
                    a.overlay_live_line,
                    if a.overlay_live_line { "On" } else { "Off" },
                    MediaMsg::AssistLiveLine,
                ),
            ),
            setting(
                t,
                "Suggestions window: open by itself when a Realtime recording starts",
                None,
                false,
                switch_row(
                    t,
                    a.overlay_auto_open,
                    if a.overlay_auto_open { "On" } else { "Off" },
                    MediaMsg::AssistAutoOpen,
                ),
            ),
        ],
    )
}

fn key_field<'a>(t: &Tokens, app: &'a App) -> El<'a> {
    let ui = &app.media.ui;
    let (bg, line) = (
        t.bg_sunken,
        if ui.listening_key {
            t.accent
        } else {
            t.border_strong
        },
    );
    let inner: El<'a> = if ui.listening_key {
        row![
            label("Press the keys…", TS_SM, t.accent),
            label("Esc cancels", TS_XS, t.text_faint)
        ]
        .spacing(SP_2)
        .into()
    } else {
        row![
            label("hold", TS_XS, t.text_faint),
            mono(
                app.media.data.settings.ptt.replace('+', " + "),
                TS_SM,
                t.text
            )
        ]
        .spacing(SP_2)
        .into()
    };
    let field = iced::widget::button(container(inner).padding(Padding::from([5.0, SP_3])))
        .padding(0)
        .style(move |_, _| iced::widget::button::Style {
            background: Some(iced::Background::Color(bg)),
            border: iced::Border {
                color: line,
                width: 1.0,
                radius: iced::border::radius(R_MD),
            },
            ..Default::default()
        })
        .on_press(m(MediaMsg::KeyListen));
    let note = ui.key_note.clone().unwrap_or_else(|| {
        "Click the box, then press the keys. Works only while Agent Monitor is the window in front; no system-wide shortcut is set.".into()
    });
    let bad = ui
        .key_note
        .as_deref()
        .is_some_and(|n| n.contains("Ctrl, Alt or Shift"));
    column![
        row![
            field,
            btn_sm(
                t,
                "Reset to default",
                Btn::Ghost,
                Some(m(MediaMsg::KeyReset))
            )
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
        label(note, TS_XS, if bad { t.danger } else { t.text_faint }),
    ]
    .spacing(SP_1)
    .into()
}

fn voice_panel<'a>(t: &Tokens, app: &'a App) -> El<'a> {
    let s = &app.media.data.settings;
    group(
        t,
        "Voice input",
        "the Voice button in every message box",
        vec![
            setting(t, "Push-to-talk shortcut", Some("Hold to talk, release to finish."), false, key_field(t, app)),
            setting(t, "Longest voice input", None, false, stepper(t, s.voice_max_min, "minutes, then it stops and the text is made", MediaMsg::VoiceMax)),
            setting(
                t,
                "The sound file",
                None,
                false,
                label("Kept with the message, for you only, as a chip \"voice 0:07\". The agent gets the text, never the sound. It is removed when the message's attachments are removed.", TS_SM, t.text),
            ),
        ],
    )
}

fn storage_panel<'a>(t: &Tokens, d: &'a MediaData) -> El<'a> {
    let s = &d.settings;
    group(
        t,
        "Storage",
        "",
        vec![
            setting(t, "Longest recording", None, false, stepper(t, s.max_hours, "hours, then the recording stops by itself and says so", MediaMsg::MaxHours)),
            setting(
                t,
                "Where recordings go",
                None,
                false,
                column![
                    mono("<folder>\\meetings\\<date_time>_<title>\\", TS_SM, t.text),
                    label("In the folder of the tab where you start the recording. Old recordings are never deleted by themselves. Sound and video files are kept out of git.", TS_XS, t.text_faint),
                ]
                .spacing(SP_1),
            ),
            setting(
                t,
                "Model folder",
                None,
                false,
                row![
                    mono("%LOCALAPPDATA%\\AgentMonitor\\models\\", TS_SM, t.text),
                    label(format!("· {}", size_mb(d.model_dir_mb as f32)), TS_SM, t.text_faint),
                    btn_sm(t, "Open folder", Btn::Default, Some(m(MediaMsg::OpenModelDir))),
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            ),
        ],
    )
}

/// The recording notice (F18.9b): the dialog shows it before the first recording; this is the
/// copy to read again.
pub fn notice_text<'a>(t: &Tokens) -> El<'a> {
    column![
        bold("Tell the others that you are recording", TS_SM, t.text),
        label("The app records your screen, the sound of this PC and your microphone. In many places the people in a meeting must be told, or must agree, before they are recorded. A red bar stays on screen for as long as a recording runs.", TS_SM, t.text),
        label("A recording starts only when you press \"Start recording\". No agent, mission or webhook can start one.", TS_XS, t.text_faint),
    ]
    .spacing(SP_1)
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
    let hints = app
        .media
        .ui
        .hints_draft
        .as_deref()
        .unwrap_or(d.settings.hints.as_str());
    let say = app
        .media
        .ui
        .say
        .clone()
        .unwrap_or_else(|| "Changes are saved at once.".into());
    let head = row![
        column![
            page_title(&t, "Recording and speech"),
            label("How meetings are recorded and turned into text, and voice input in the message box. For this PC, shared by every open folder.", TS_SM, t.text_muted),
        ]
        .spacing(SP_1),
        grow(),
        label(say, TS_SM, t.text_muted),
    ]
    .align_y(Alignment::Center);
    let notice = panel(
        &t,
        container(callout(&t, CalloutKind::Info, "ⓘ", notice_text(&t))).padding(SP_3),
    );
    let body = column![
        speech_panel(&t, d, hints),
        video_panel(&t, d),
        sound_panel(&t, d),
        notes_panel(&t, d),
        assist_panel(&t, app),
        voice_panel(&t, app),
        storage_panel(&t, d),
        row![
            section_title(&t, "Recording notice"),
            label(
                "shown once, before your first recording",
                TS_XS,
                t.text_faint
            )
        ]
        .spacing(SP_3)
        .align_y(Alignment::Center),
        notice,
    ]
    .spacing(SP_4)
    .padding(Padding {
        right: SP_3,
        ..Padding::ZERO
    });
    container(column![head, scrollable(body).height(Length::Fill)].spacing(SP_4))
        .padding(SP_5)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
