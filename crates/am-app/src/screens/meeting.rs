//! One meeting's page (mockup `meetings.html` "one meeting", `meetings-states.html`; plan-m10.md
//! 2.7, 2.8, M10-F04; criteria F18.6a, F18.7c to F18.7e, F18.8a, F18.8b): the steps and the panel of
//! each state, then Summary, Transcript and Notes. The list (`meetings.rs`) opens it on a row click.

use iced::widget::{
    column, container, mouse_area, opaque, pick_list, progress_bar, row, scrollable, stack,
};
use iced::{border, Alignment, Border, Color, Element, Length, Padding};

use crate::app::{App, Message, Screen};
use crate::assist::{kind_words, pieces, Piece};
use crate::media::*;
use crate::screens::assist::kind_color;
use crate::screens::md;
use crate::theme::*;
use crate::ui::*;

fn m(x: MediaMsg) -> Message {
    Message::Media(x)
}

fn mark_color(t: &Tokens, s: StepMark) -> Color {
    match s {
        StepMark::Ok => t.ok,
        StepMark::Run => t.accent,
        StepMark::Fail => t.danger,
        StepMark::Warn => t.warn,
        StepMark::Todo | StepMark::Skip => t.text_faint,
    }
}

fn state_color(t: &Tokens, s: MeetingState) -> Color {
    match s {
        MeetingState::Recording | MeetingState::Failed(_) => t.danger,
        MeetingState::Finishing | MeetingState::Transcribing | MeetingState::WritingNotes => {
            t.accent
        }
        MeetingState::Done => t.ok,
        MeetingState::Interrupted => t.warn,
    }
}

/// The four steps in a row (mockup `.mt-steps`).
fn steps_row<'a>(t: &Tokens, state: MeetingState, notes: NotesMark) -> El<'a> {
    let marks = steps(state, notes);
    let mut r = row![].spacing(SP_2).align_y(Alignment::Center);
    for (i, (name, mk)) in STEP_NAMES.iter().zip(marks).enumerate() {
        if i > 0 {
            r = r.push(
                container(iced::widget::Space::new())
                    .width(Length::Fixed(20.0))
                    .height(Length::Fixed(1.0))
                    .style({
                        let c = t.border_strong;
                        move |_| fill(c)
                    }),
            );
        }
        let c = mark_color(t, mk);
        let glyph = match mk {
            StepMark::Ok => "✓".to_owned(),
            StepMark::Fail => "!".to_owned(),
            _ => (i + 1).to_string(),
        };
        let dot = container(label(glyph, TS_XS, c).font(UI_BOLD))
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(20.0))
            .center_x(Length::Fixed(20.0))
            .center_y(Length::Fixed(20.0))
            .style(move |_| boxed(Color::TRANSPARENT, c, R_PILL));
        let txt = if mk == StepMark::Skip {
            label(format!("{name} (off)"), TS_SM, c)
        } else if matches!(mk, StepMark::Run | StepMark::Fail | StepMark::Warn) {
            bold(*name, TS_SM, c)
        } else {
            label(*name, TS_SM, c)
        };
        r = r.push(row![dot, txt].spacing(6).align_y(Alignment::Center));
    }
    r.into()
}

fn progress<'a>(t: &Tokens, pct: u8, text: String) -> El<'a> {
    let (track, bar, line) = (t.bg_raised, t.accent, t.border);
    row![
        bold(format!("{pct} %"), TS_SM, t.text).width(Length::Fixed(48.0)),
        progress_bar(0.0..=100.0, pct as f32)
            .length(Length::Fill)
            .girth(Length::Fixed(8.0))
            .style(move |_| progress_bar::Style {
                background: iced::Background::Color(track),
                bar: iced::Background::Color(bar),
                border: Border {
                    color: line,
                    width: 1.0,
                    radius: border::radius(R_PILL)
                },
            }),
        label(text, TS_SM, t.text_muted),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .into()
}

fn kept<'a>(t: &Tokens, s: impl Into<String>) -> El<'a> {
    label(s.into(), TS_SM, t.text_muted).into()
}

fn why<'a>(t: &Tokens, reason: &Option<String>) -> El<'a> {
    callout(
        t,
        CalloutKind::Danger,
        "!",
        label(
            format!(
                "Reason: {}",
                reason.clone().unwrap_or_else(|| "not given".into())
            ),
            TS_SM,
            t.text,
        ),
    )
}

/// The panel of the state the meeting is in (mockup `statePanel`). `None` when the notes are done:
/// the page then goes straight to the tabs.
fn state_panel<'a>(app: &'a App, d: &'a MeetingDetail) -> Option<El<'a>> {
    let t = app.t;
    let r = &d.row;
    let mut col = column![steps_row(&t, r.state, r.notes)].spacing(SP_3);
    let mut line = t.border;
    let open_folder = btn(
        &t,
        "Open folder",
        Btn::Default,
        Some(m(MediaMsg::OpenFolder)),
    );
    match r.state {
        MeetingState::Recording => {
            line = t.danger;
            col = col
                .push(bold("Recording…", TS_LG, t.text))
                .push(kept(&t, "The sound is written to disk every 2 seconds, the video in pieces of 10 minutes. Stop with the red bar at the top, from any screen."))
                .push(row![btn(&t, "■ Stop", Btn::Danger, Some(m(MediaMsg::StopRecording))), btn(&t, "Mute microphone", Btn::Default, Some(m(MediaMsg::Mute))), label("No pause in this version: muting writes silence on your track.", TS_XS, t.text_faint)].spacing(SP_2).align_y(Alignment::Center));
        }
        MeetingState::Finishing => {
            col = col
                .push(bold("Saving the recording", TS_LG, t.text))
                .push(kept(
                &t,
                "Closing the files and finishing the last video piece. This takes a few seconds.",
            ));
        }
        MeetingState::Transcribing => {
            if let Some(Wait::Model { pct, text }) = &d.wait {
                col = col
                    .push(bold("Waiting for the speech model", TS_LG, t.text))
                    .push(progress(&t, *pct, text.clone()))
                    .push(kept(&t, "The recording is saved. Transcription starts by itself when the download is finished."))
                    .push(btn(&t, "Open the download", Btn::Default, Some(Message::Nav(Screen::Media))));
            } else {
                let (pct, left) = d
                    .progress
                    .as_ref()
                    .map_or((0, String::new()), |p| (p.pct, p.left.clone()));
                col = col
                    .push(bold("Transcribing on this PC", TS_LG, t.text))
                    .push(progress(&t, pct, left))
                    .push(kept(&t, "Nothing is sent anywhere. You can keep using the app; another recording cannot start until this is finished."))
                    .push(row![btn(&t, "Stop transcribing", Btn::Default, Some(m(MediaMsg::StopStep))), label("Stopping throws away what was transcribed so far. The recording is kept.", TS_XS, t.text_faint)].spacing(SP_2).align_y(Alignment::Center));
            }
        }
        MeetingState::WritingNotes => {
            if d.wait == Some(Wait::Paused) {
                col = col
                    .push(bold("Notes are waiting", TS_LG, t.text))
                    .push(callout(&t, CalloutKind::Warn, "▲", label("This floor is paused by its token budget, so the notes agent has not started. It starts when the floor resumes.", TS_SM, t.text)))
                    .push(kept(&t, "The transcript is ready: see the Transcript tab."))
                    .push(btn(&t, "Open Guardrails", Btn::Default, Some(Message::Nav(Screen::Guardrails))));
            } else {
                col = col
                    .push(bold("Writing notes", TS_LG, t.text))
                    .push(kept(&t, format!("A temp agent, Meeting notes, is reading the transcript ({} words) and the board · running for {} · stops by itself after 20 min.", d.words, dur_s(d.notes_secs))))
                    .push(row![btn(&t, "Stop writing notes", Btn::Default, Some(m(MediaMsg::StopStep))), label("It may read the board but cannot change it. Cards are only created when you click.", TS_XS, t.text_faint)].spacing(SP_2).align_y(Alignment::Center));
            }
        }
        MeetingState::Failed(FailedStep::Record) => {
            line = t.danger;
            col = col
                .push(bold("The recording stopped early", TS_LG, t.text))
                .push(why(&t, &d.reason))
                .push(kept(&t, format!("Kept: {}.", d.kept)))
                .push(
                    row![
                        btn(
                            &t,
                            "Transcribe what was recorded",
                            Btn::Primary,
                            Some(m(MediaMsg::Transcribe))
                        ),
                        open_folder
                    ]
                    .spacing(SP_2),
                );
        }
        MeetingState::Failed(FailedStep::Transcribe) => {
            line = t.danger;
            let opts: Vec<String> = app
                .media
                .data
                .models
                .iter()
                .filter(|x| x.state == ModelState::Have)
                .map(|x| x.name.clone())
                .collect();
            let sel = if app.media.page.redo_model.is_empty() {
                None
            } else {
                Some(app.media.page.redo_model.clone())
            };
            col = col
                .push(bold("The transcript could not be made", TS_LG, t.text))
                .push(why(&t, &d.reason))
                .push(kept(&t, "Kept: the whole recording. Tip: try the smaller model, or switch off \"Use the graphics card\"."))
                .push(
                    row![
                        btn(&t, "Transcribe again", Btn::Primary, Some(m(MediaMsg::Transcribe))),
                        label("with", TS_SM, t.text_muted),
                        pick_list(opts, sel, |s| m(MediaMsg::RedoModel(s))).placeholder(format!("{} (same)", app.media.data.settings.model)),
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                );
        }
        MeetingState::Failed(FailedStep::Notes) => {
            line = t.danger;
            col = col
                .push(bold("The notes could not be written", TS_LG, t.text))
                .push(why(&t, &d.reason))
                .push(kept(&t, "Kept: the recording and the transcript. A new temp agent is started when you try again."))
                .push(row![btn(&t, "Write notes again", Btn::Primary, Some(m(MediaMsg::WriteNotes))), btn(&t, "Open the event log", Btn::Default, Some(Message::Nav(Screen::EventLog)))].spacing(SP_2));
        }
        MeetingState::Interrupted => {
            line = t.warn;
            col = col
                .push(bold(format!("This recording was cut off at {}", d.cut_at), TS_LG, t.text))
                .push(kept(&t, "The app was closed or crashed while recording. The sound can be repaired (at most the last 2 seconds are missing). Finished video pieces are kept; the last piece is lost."))
                .push(row![btn(&t, "Repair and transcribe", Btn::Primary, Some(m(MediaMsg::Repair))), open_folder, btn(&t, "Delete…", Btn::Danger, Some(m(MediaMsg::DeleteOpen)))].spacing(SP_2));
        }
        MeetingState::Done if r.notes == NotesMark::Off => {
            col = col
                .push(bold("Done · transcript only", TS_LG, t.text))
                .push(kept(
                    &t,
                    "Notes were switched off for this meeting, so nothing left this PC.",
                ));
        }
        MeetingState::Done => return None,
    }
    let bg = t.bg_surface;
    Some(
        container(col)
            .padding(SP_4)
            .width(Length::Fill)
            .style(move |_| boxed(bg, line, R_LG))
            .into(),
    )
}

/// `1 min 12 s`
fn dur_s(s: u32) -> String {
    if s >= 60 {
        format!("{} min {:02} s", s / 60, s % 60)
    } else {
        format!("{s} s")
    }
}

fn tab_row<'a>(app: &'a App, d: &MeetingDetail) -> Option<(El<'a>, MTab)> {
    let t = app.t;
    let tabs = d.tabs();
    let cur = d.tab_or_first(app.media.page.tab)?;
    let mut r = row![].spacing(SP_1);
    for tab in tabs {
        r = r.push(btn(
            &t,
            tab.word(),
            if tab == cur {
                Btn::Selected
            } else {
                Btn::Ghost
            },
            Some(m(MediaMsg::Tab(tab))),
        ));
    }
    Some((r.into(), cur))
}

fn fact<'a>(t: &Tokens, k: &'static str, v: String) -> El<'a> {
    row![
        label(k, TS_XS, t.text_faint).width(Length::Fixed(96.0)),
        label(v, TS_SM, t.text).width(Length::Fill)
    ]
    .spacing(SP_2)
    .into()
}

fn facts_panel<'a>(app: &'a App, d: &'a MeetingDetail) -> El<'a> {
    let t = app.t;
    let r = &d.row;
    let mut col = column![
        fact(&t, "Length", dur(r.seconds)),
        fact(&t, "Recorded", recorded_text(d)),
        fact(
            &t,
            "Speech model",
            format!(
                "{} · {}{}",
                d.model,
                if d.gpu { "graphics card" } else { "processor" },
                d.took_s
                    .map_or(String::new(), |s| format!(" · took {}", dur_s(s)))
            )
        ),
        fact(&t, "Language", d.language.clone()),
        fact(&t, "Folder", folder_line(r)),
    ]
    .spacing(SP_1);
    if !r.deleted {
        col = col.push(fact(&t, "Size", format!("{} GB", r.gb)));
    }
    let files = row![
        btn_sm(
            &t,
            "Open folder",
            Btn::Default,
            Some(m(MediaMsg::OpenFolder))
        ),
        btn_sm(
            &t,
            "Open notes",
            Btn::Default,
            d.has_notes().then(|| m(MediaMsg::OpenFile("notes.md")))
        ),
        btn_sm(
            &t,
            "Open transcript",
            Btn::Default,
            d.has_transcript()
                .then(|| m(MediaMsg::OpenFile("transcript.md")))
        ),
        btn_sm(
            &t,
            "▶ Play recording",
            Btn::Default,
            (!r.deleted).then(|| m(MediaMsg::OpenFile(d.play_file())))
        ),
    ]
    .spacing(SP_2);
    panel(
        &t,
        column![
            panel_head(&t, bold("This meeting", TS_MD, t.text)),
            container(column![col, files].spacing(SP_3)).padding(SP_4)
        ],
    )
}

fn prio_color(t: &Tokens, p: Prio) -> Color {
    match p {
        Prio::High => t.danger,
        Prio::Medium => t.warn,
        Prio::Low => t.text_muted,
    }
}

fn proposal_row<'a>(app: &'a App, p: &'a Proposal) -> El<'a> {
    let t = app.t;
    let who: El<'a> = if p.assignee.is_empty() {
        label("no assignee", TS_XS, t.text_faint).into()
    } else {
        row![
            label("for", TS_XS, t.text_faint),
            mono(p.assignee.clone(), TS_XS, t.text)
        ]
        .spacing(4)
        .into()
    };
    let mut meta = row![
        who,
        label(
            format!("● {}", p.priority.word()),
            TS_XS,
            prio_color(&t, p.priority)
        ),
        row![
            label("said at", TS_XS, t.text_faint),
            btn_sm(
                &t,
                p.at.clone(),
                Btn::Ghost,
                Some(m(MediaMsg::JumpTo(parse_hms(&p.at))))
            )
        ]
        .spacing(4)
        .align_y(Alignment::Center)
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);
    meta = meta.spacing(SP_3);
    let action: El<'a> = match &p.card {
        Some(key) => column![
            btn_sm(
                &t,
                format!("{key} ↗"),
                Btn::Ghost,
                Some(Message::Nav(Screen::Board))
            ),
            tag("card created", t.ok)
        ]
        .spacing(2)
        .align_x(Alignment::End)
        .into(),
        None => {
            let waiting = app.media.page.creating.contains(&p.index);
            btn_sm(
                &t,
                if waiting {
                    "Creating…"
                } else {
                    "＋ Create card"
                },
                Btn::Primary,
                (!waiting).then(|| m(MediaMsg::CreateCard(p.index))),
            )
        }
    };
    let (bg, line) = (
        if p.card.is_some() {
            t.bg_surface
        } else {
            t.bg_raised
        },
        t.border,
    );
    container(
        row![
            column![
                if p.card.is_some() {
                    bold(p.title.clone(), TS_SM, t.text_muted)
                } else {
                    bold(p.title.clone(), TS_SM, t.text)
                },
                label(p.detail.clone(), TS_SM, t.text_muted),
                meta,
            ]
            .spacing(4)
            .width(Length::Fill),
            action,
        ]
        .spacing(SP_3)
        .align_y(Alignment::Start),
    )
    .padding(SP_3)
    .width(Length::Fill)
    .style(move |_| boxed(bg, line, R_MD))
    .into()
}

fn proposals_panel<'a>(app: &'a App, d: &'a MeetingDetail) -> El<'a> {
    let t = app.t;
    let mut col = column![].spacing(SP_2);
    for p in &d.proposals {
        col = col.push(proposal_row(app, p));
    }
    if d.proposals.is_empty() {
        col = col.push(label(
            d.proposal_hint
                .clone()
                .unwrap_or_else(|| "The agent proposed no cards.".into()),
            TS_SM,
            t.text_faint,
        ));
    }
    col = col.push(label(
        "The agent only proposes. A card exists after your click.",
        TS_XS,
        t.text_faint,
    ));
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Proposed cards", TS_MD, t.text),
                    grow(),
                    label(
                        format!("{} of {} created", d.cards_made(), d.proposals.len()),
                        TS_XS,
                        t.text_faint
                    )
                ]
                .align_y(Alignment::Center)
            ),
            container(col).padding(SP_4)
        ],
    )
}

/// A suggestion's text with its card keys as links (`pieces`, plan 2.7).
fn sug_text<'a>(t: &Tokens, s: &PastSug) -> El<'a> {
    let spans: Vec<iced::widget::text::Span<'a, String>> = pieces(&s.text, &s.cards)
        .into_iter()
        .map(|p| match p {
            Piece::Text(x) => iced::widget::span(x).color(t.text).size(TS_SM),
            Piece::Card(k) => iced::widget::span(k.clone())
                .color(t.accent)
                .size(TS_SM)
                .underline(true)
                .link(k),
        })
        .collect();
    iced::widget::rich_text(spans)
        .on_link_click(|k: String| m(MediaMsg::AssistCard(k)))
        .font(UI)
        .width(Length::Fill)
        .into()
}

/// "Kept from the live suggestions": the ones the user pinned (mockup `A.kept`). Only a Realtime
/// meeting, or one with pinned suggestions, has it.
fn kept_panel<'a>(app: &'a App, d: &'a MeetingDetail) -> El<'a> {
    let t = app.t;
    let pinned = d.pinned();
    if !d.realtime && pinned.is_empty() {
        return iced::widget::Space::new().into();
    }
    let mut col = column![].spacing(SP_2);
    for s in &pinned {
        col = col.push(
            row![sug_text(&t, s), mono(clock(s.t), TS_XS, t.text_faint)]
                .spacing(SP_2)
                .align_y(Alignment::Start),
        );
    }
    if pinned.is_empty() {
        col = col.push(label(
            "You pinned no suggestion in this meeting.",
            TS_SM,
            t.text_muted,
        ));
    }
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Kept from the live suggestions", TS_MD, t.text),
                    grow(),
                    label(format!("{} pinned", pinned.len()), TS_XS, t.text_faint)
                ]
                .align_y(Alignment::Center)
            ),
            container(col).padding(SP_4)
        ],
    )
}

/// The Suggestions tab: every suggestion with its time; a click shows the transcript at that
/// time (F19.5b; mockup `A.past`).
fn suggestions_tab<'a>(app: &'a App, d: &'a MeetingDetail) -> El<'a> {
    let t = app.t;
    if d.suggestions.is_empty() {
        return panel(
            &t,
            container(
                column![
                    bold("No suggestions", TS_MD, t.text),
                    label(
                        "This meeting ran without an assistant, or the assistant had nothing to say.",
                        TS_SM,
                        t.text_muted
                    )
                ]
                .spacing(SP_1),
            )
            .padding(SP_4),
        );
    }
    let mut col = column![].spacing(0);
    if let Some(topic) = &d.topic {
        col = col.push(
            container(
                row![
                    label("Last topic", TS_XS, t.text_faint),
                    label(topic.clone(), TS_SM, t.text)
                ]
                .spacing(SP_2),
            )
            .padding(Padding::from([SP_2, SP_4])),
        );
        col = col.push(hline(&t));
    }
    for s in &d.suggestions {
        let (mark, name) = kind_words(s.kind);
        let c = kind_color(&t, s.kind);
        let mut body = column![sug_text(&t, s)].spacing(2);
        if !s.quote.is_empty() {
            body = body.push(label(format!("heard: “{}”", s.quote), TS_XS, t.text_faint));
        }
        let state: El<'a> = if s.pinned {
            bold("★ pinned", TS_XS, t.warn).into()
        } else if s.dismissed {
            label("dismissed", TS_XS, t.text_faint).into()
        } else {
            iced::widget::Space::new().into()
        };
        let line = row![
            mono(clock(s.t), TS_XS, t.text_faint).width(Length::Fixed(70.0)),
            container(
                row![bold(mark, TS_MD, c), bold(name, TS_XS, c)]
                    .spacing(SP_1)
                    .align_y(Alignment::Center)
            )
            .width(Length::Fixed(130.0)),
            container(body).width(Length::Fill),
            container(state).width(Length::Fixed(80.0)),
            btn_sm(
                &t,
                "Show in the transcript",
                Btn::Ghost,
                d.has_transcript().then(|| m(MediaMsg::JumpTo(s.jump)))
            ),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Start);
        col = col.push(container(line).padding(Padding::from([SP_2, SP_4])));
        col = col.push(hline(&t));
    }
    panel(&t, col)
}

fn first_lines<'a>(app: &'a App, d: &'a MeetingDetail) -> El<'a> {
    let t = app.t;
    let mut col = column![].spacing(SP_1);
    for l in d
        .lines
        .iter()
        .filter_map(|l| {
            if let TrLine::Seg(s) = l {
                Some(s)
            } else {
                None
            }
        })
        .take(4)
    {
        col = col.push(
            row![
                bold(l.speaker.word(), TS_SM, speaker_color(&t, l.speaker)),
                label(l.text.clone(), TS_SM, t.text)
            ]
            .spacing(SP_2),
        );
    }
    col = col.push(vgap(SP_2)).push(row![btn(&t, "Write notes", Btn::Primary, Some(m(MediaMsg::WriteNotes))), label("Starts a temp agent. The transcript text is sent to its provider (Claude Code, Anthropic).", TS_XS, t.text_muted)].spacing(SP_2).align_y(Alignment::Center));
    panel(
        &t,
        column![
            panel_head(
                &t,
                row![
                    bold("Start of the transcript", TS_MD, t.text),
                    grow(),
                    label("no notes for this meeting", TS_XS, t.text_faint)
                ]
                .align_y(Alignment::Center)
            ),
            container(col).padding(SP_4)
        ],
    )
}

fn summary_tab<'a>(app: &'a App, d: &'a MeetingDetail) -> El<'a> {
    let t = app.t;
    if d.has_notes() {
        let left = panel(
            &t,
            column![
                panel_head(
                    &t,
                    row![
                        bold("Summary", TS_MD, t.text),
                        grow(),
                        label(
                            "from notes.md · written by the temp \"Meeting notes\"",
                            TS_XS,
                            t.text_faint
                        )
                    ]
                    .align_y(Alignment::Center)
                ),
                container(md::view(&t, &summary_markdown(d))).padding(SP_4),
            ],
        );
        row![
            container(left).width(Length::FillPortion(3)),
            column![
                kept_panel(app, d),
                proposals_panel(app, d),
                facts_panel(app, d)
            ]
            .spacing(SP_4)
            .width(Length::FillPortion(2))
        ]
        .spacing(SP_4)
        .align_y(Alignment::Start)
        .into()
    } else {
        row![
            container(first_lines(app, d)).width(Length::FillPortion(3)),
            column![kept_panel(app, d), facts_panel(app, d)]
                .spacing(SP_4)
                .width(Length::FillPortion(2))
        ]
        .spacing(SP_4)
        .align_y(Alignment::Start)
        .into()
    }
}

fn speaker_color(t: &Tokens, s: Speaker) -> Color {
    match s {
        Speaker::You => t.accent,
        Speaker::Others => t.kind_temp,
    }
}

fn transcript_tab<'a>(app: &'a App, d: &'a MeetingDetail) -> El<'a> {
    let t = app.t;
    let head = row![
        bold("You", TS_XS, t.accent),
        label("= your microphone", TS_XS, t.text_faint),
        bold("Others", TS_XS, t.kind_temp),
        label("= the sound of this PC", TS_XS, t.text_faint),
        grow(),
        label(
            format!("{} lines · {} dropped", d.total_lines, d.dropped),
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let mut col = column![
        container(head).padding(Padding::from([SP_2, SP_4])),
        hline(&t)
    ]
    .spacing(0);
    let (mut last_lang, mut last_who): (Option<&str>, Option<Speaker>) = (None, None);
    for (i, l) in d.lines.iter().enumerate() {
        let hit = app.media.page.hit == Some(i);
        let hit_bg = if hit {
            t.accent_weak
        } else {
            Color::TRANSPARENT
        };
        match l {
            TrLine::Muted { from, to } => {
                col = col.push(
                    container(label(
                        format!("microphone muted {} to {}", clock(*from), clock(*to)),
                        TS_XS,
                        t.text_faint,
                    ))
                    .padding(Padding::from([SP_1, SP_4]))
                    .width(Length::Fill)
                    .style(move |_| fill(hit_bg)),
                );
                last_who = None;
            }
            TrLine::Seg(s) => {
                let who = if last_who != Some(s.speaker) {
                    bold(s.speaker.word(), TS_SM, speaker_color(&t, s.speaker))
                } else {
                    bold("", TS_SM, t.text)
                };
                let lang = if last_lang != Some(s.lang.as_str()) {
                    label(s.lang.clone(), TS_XS, t.text_muted)
                } else {
                    label("", TS_XS, t.text_muted)
                };
                let top = if last_who != Some(s.speaker) {
                    SP_2
                } else {
                    0.0
                };
                col = col.push(
                    container(
                        row![
                            mono(clock(s.t), TS_XS, t.text_faint).width(Length::Fixed(70.0)),
                            container(who).width(Length::Fixed(56.0)),
                            container(lang).width(Length::Fixed(26.0)),
                            label(s.text.clone(), TS_SM, t.text).width(Length::Fill),
                        ]
                        .spacing(SP_2),
                    )
                    .padding(Padding {
                        top: top + 4.0,
                        bottom: 4.0,
                        left: SP_4,
                        right: SP_4,
                    })
                    .width(Length::Fill)
                    .style(move |_| fill(hit_bg)),
                );
                last_lang = Some(s.lang.as_str());
                last_who = Some(s.speaker);
            }
        }
    }
    if d.more_lines() {
        let n = (d.total_lines as usize - d.lines.len()).min(PAGE_LINES);
        col = col.push(
            container(
                row![
                    btn_sm(
                        &t,
                        format!("Load {n} more lines"),
                        Btn::Default,
                        Some(m(MediaMsg::MoreLines))
                    ),
                    label(
                        format!("showing {} of {}", d.lines.len(), d.total_lines),
                        TS_XS,
                        t.text_faint
                    )
                ]
                .spacing(SP_3)
                .align_y(Alignment::Center),
            )
            .padding(SP_4),
        );
    }
    panel(&t, col)
}

fn notes_tab<'a>(app: &'a App, d: &'a MeetingDetail) -> El<'a> {
    let t = app.t;
    let made: Vec<&Proposal> = d.proposals.iter().filter(|p| p.card.is_some()).collect();
    let mut cards = String::from("\n## Cards created\n\n");
    if made.is_empty() {
        cards.push_str("None\n");
    }
    for p in made {
        cards.push_str(&format!(
            "- `{}`: {}\n",
            p.card.clone().unwrap_or_default(),
            p.title
        ));
    }
    // The app adds the "Cards created" part; the agent's own text may already end with it.
    let text = if d.notes_md.contains("## Cards created") {
        d.notes_md.clone()
    } else {
        format!("{}{cards}", d.notes_md)
    };
    panel(
        &t,
        column![
            panel_head(&t, row![mono("notes.md", TS_MD, t.text), label("read only here · written by the temp \"Meeting notes\", then only the app adds \"Cards created\"", TS_XS, t.text_faint), grow(), btn_sm(&t, "Open in editor ↗", Btn::Default, Some(m(MediaMsg::OpenFile("notes.md"))))].spacing(SP_3).align_y(Alignment::Center)),
            container(column![md::view(&t, &text), proposals_panel(app, d)].spacing(SP_4)).padding(SP_4),
        ],
    )
}

fn delete_dialog<'a>(app: &'a App, d: &'a MeetingDetail) -> Option<El<'a>> {
    let step = app.media.page.delete?;
    let t = app.t;
    let r = &d.row;
    let radio = |title: &'static str, text: String, on: bool, w: DelWhat| -> El<'a> {
        let (bg, line) = if on {
            (t.accent_weak, t.accent)
        } else {
            (Color::TRANSPARENT, t.border)
        };
        mouse_area(
            container(
                column![
                    row![
                        label(
                            if on { "◉" } else { "○" },
                            TS_MD,
                            if on { t.accent } else { t.text_muted }
                        ),
                        bold(title, TS_SM, t.text)
                    ]
                    .spacing(SP_2),
                    label(text, TS_XS, t.text_muted)
                ]
                .spacing(SP_1),
            )
            .padding(SP_3)
            .width(Length::Fill)
            .style(move |_| boxed(bg, line, R_MD)),
        )
        .on_press(m(MediaMsg::DeleteWhat(w)))
        .into()
    };
    let (head, body, foot): (String, El<'a>, El<'a>) = match step {
        DelStep::Choose(w) => (
            format!("Delete \"{}\"", r.title),
            column![
                radio("Delete the recording, keep the notes", format!("Removes audio.wav and the video pieces ({} GB). The transcript and the notes stay. \"Transcribe again\" is no longer possible.", r.gb), w == DelWhat::Recording, DelWhat::Recording),
                radio("Delete everything", "Removes the whole meeting folder: recording, transcript and notes. Cards already created stay on the board.".into(), w == DelWhat::All, DelWhat::All),
            ]
            .spacing(SP_2)
            .into(),
            row![grow(), btn(&t, "Cancel", Btn::Default, Some(m(MediaMsg::DeleteCancel))), btn(&t, "Continue…", Btn::Danger, Some(m(MediaMsg::DeleteNext)))].spacing(SP_2).into(),
        ),
        DelStep::Sure(DelWhat::All) => (
            format!("Delete everything of \"{}\"?", r.title),
            callout(&t, CalloutKind::Danger, "!", label(format!("The folder {} is removed with all {} files ({} GB). This cannot be undone.", folder_line(r), d.files, r.gb), TS_SM, t.text)),
            row![grow(), btn(&t, "Keep it", Btn::Default, Some(m(MediaMsg::DeleteCancel))), btn(&t, "Delete everything", Btn::Danger, Some(m(MediaMsg::DeleteGo)))].spacing(SP_2).into(),
        ),
        DelStep::Sure(DelWhat::Recording) => (
            format!("Delete the recording of \"{}\"?", r.title),
            callout(&t, CalloutKind::Warn, "▲", label(format!("audio.wav and {} video pieces are removed ({} GB). transcript.md and notes.md stay. This cannot be undone.", d.video_pieces, r.gb), TS_SM, t.text)),
            row![grow(), btn(&t, "Keep it", Btn::Default, Some(m(MediaMsg::DeleteCancel))), btn(&t, "Delete the recording", Btn::Danger, Some(m(MediaMsg::DeleteGo)))].spacing(SP_2).into(),
        ),
    };
    Some(crate::screens::tabs::dialog_frame(&t, &head, body, foot))
}

/// The page of the open meeting.
pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let Some(d) = app.media.detail.as_ref() else {
        return container(label("Opening the meeting…", TS_SM, t.text_faint))
            .padding(SP_5)
            .into();
    };
    let r = &d.row;
    let head = row![
        btn(&t, "← Meetings", Btn::Ghost, Some(m(MediaMsg::BackToList))),
        page_title(&t, &r.title),
        tag(r.state.word(), state_color(&t, r.state)),
        if r.state == MeetingState::Recording && app.media.assist.realtime {
            tag(
                if app.media.assist.assistant_on() {
                    "Realtime"
                } else {
                    "Realtime · live transcript only"
                },
                t.accent,
            )
        } else {
            label("", TS_XS, t.text).into()
        },
        label(
            format!(
                "{} {} · {}",
                r.date,
                r.time,
                if r.mode == RecMode::Video {
                    "▣ video + audio"
                } else {
                    "♪ audio only"
                }
            ),
            TS_SM,
            t.text_muted
        ),
        grow(),
        btn(
            &t,
            "Delete…",
            Btn::Ghost,
            (r.state != MeetingState::Recording).then(|| m(MediaMsg::DeleteOpen))
        ),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);
    let mut page = column![head].spacing(SP_4);
    if r.state == MeetingState::Recording && app.media.assist.realtime {
        // Realtime: the live panel takes the place of "Recording…" (milestone 11, F19.4a).
        page = page.push(crate::screens::assist::panel_view(app));
    } else if let Some(p) = state_panel(app, d) {
        page = page.push(p);
    }
    if let Some((tabs, cur)) = tab_row(app, d) {
        page = page.push(tabs).push(match cur {
            MTab::Summary => summary_tab(app, d),
            MTab::Transcript => transcript_tab(app, d),
            MTab::Notes => notes_tab(app, d),
            MTab::Suggestions => suggestions_tab(app, d),
        });
    }
    let base: Element<'_, Message> = container(
        scrollable(container(page).padding(Padding {
            right: SP_3,
            ..Padding::ZERO
        }))
        .height(Length::Fill),
    )
    .padding(SP_5)
    .width(Length::Fill)
    .height(Length::Fill)
    .into();
    match delete_dialog(app, d) {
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
                    .on_press(m(MediaMsg::DeleteCancel))
                )
            ]
            .into()
        }
        None => base,
    }
}
