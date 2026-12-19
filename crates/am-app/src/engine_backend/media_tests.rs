//! Mapping tests for the engine wire of milestone 10 (no engine, no window).

use super::*;
use am_engine::{DeviceView, DisplayView, WindowView};

fn dev(id: &str, name: &str, d: bool) -> DeviceView {
    DeviceView {
        id: id.into(),
        name: name.into(),
        is_default: d,
    }
}

fn sources() -> MediaSourcesView {
    MediaSourcesView {
        displays: vec![DisplayView {
            index: 0,
            name: "Display 1".into(),
            width: 2560,
            height: 1440,
            refresh_hz: 60,
            primary: true,
        }],
        windows: vec![WindowView {
            id: 7,
            title: "Zoom Meeting".into(),
            program: "zoom.exe".into(),
            width: 800,
            height: 600,
            minimized: false,
        }],
        microphones: vec![dev("m1", "Headset", true), dev("m2", "Webcam", false)],
        outputs: vec![dev("o1", "Speakers", true)],
        free_bytes: 50 * 1024 * 1024 * 1024,
        drive: "D:".into(),
        models_bytes: 3 * 1024 * 1024,
        note: None,
    }
}

fn view(state: cm::MeetingState, secs: u64) -> MeetingView {
    MeetingView {
        id: "m".into(),
        title: "Sync".into(),
        state,
        seconds: secs,
        mode: MeetingMode::Video,
        muted: false,
        assist: None,
    }
}

fn first(b: &mut MediaBridge, cmd: MediaCmd) -> Cmd {
    b.command(1, cmd).cmds.remove(0)
}

#[test]
fn simple_commands_map_one_to_one() {
    let mut b = MediaBridge::default();
    assert!(matches!(first(&mut b, MediaCmd::Read), Cmd::MediaSources));
    assert!(matches!(
        first(&mut b, MediaCmd::RefreshSources),
        Cmd::MediaSources
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::ModelGet("small".into())),
        Cmd::ModelDownload { name } if name == "small"
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::ModelCancel("small".into())),
        Cmd::ModelCancel
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::ModelDelete("small".into())),
        Cmd::ModelDelete { name } if name == "small"
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::ModelUseFile("a.bin".into())),
        Cmd::ModelUseFile { .. }
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::Test(true)),
        Cmd::MediaTest { on: true }
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::MeetingList),
        Cmd::MeetingList
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::MeetingStop),
        Cmd::MeetingStop
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::MeetingMute(true)),
        Cmd::MeetingMute { on: true }
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::MeetingStopStep("m".into())),
        Cmd::MeetingStopStep { .. }
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::MeetingRepair("m".into())),
        Cmd::MeetingRepair { .. }
    ));
    assert!(matches!(
        first(
            &mut b,
            MediaCmd::MeetingTranscribe {
                id: "m".into(),
                model: Some("small".into())
            }
        ),
        Cmd::MeetingTranscribe { model: Some(_), .. }
    ));
}

#[test]
fn delete_maps_what() {
    let mut b = MediaBridge::default();
    for (all, want) in [(true, DeleteWhat::All), (false, DeleteWhat::Recording)] {
        match first(
            &mut b,
            MediaCmd::MeetingDelete {
                id: "m".into(),
                all,
            },
        ) {
            Cmd::MeetingDelete { what, .. } => assert_eq!(what, want),
            _ => panic!("wrong command"),
        }
    }
}

#[test]
fn start_sends_after_assist_and_a_source_ref() {
    let mut b = MediaBridge::default();
    b.on_media(am_engine::MediaEvent::Sources(sources()));
    let c = first(
        &mut b,
        MediaCmd::MeetingStart {
            title: "Sync".into(),
            mode: RecMode::Video,
            source: Some("Window: Zoom Meeting".into()),
            notes: true,
            assist: Default::default(),
            assistant: Default::default(),
        },
    );
    match c {
        Cmd::MeetingStart {
            mode,
            assist,
            source,
            notes,
            ..
        } => {
            assert_eq!(mode, MeetingMode::Video);
            assert_eq!(assist, Assist::After);
            assert!(notes);
            let s = source.unwrap();
            assert_eq!(s.kind, "window");
            assert_eq!(s.name, "Zoom Meeting");
            assert_eq!(s.program.as_deref(), Some("zoom.exe"));
        }
        _ => panic!("wrong command"),
    }
    assert_eq!(b.rec_source, "Window: Zoom Meeting");
    let c = first(
        &mut b,
        MediaCmd::MeetingStart {
            title: "x".into(),
            mode: RecMode::Audio,
            source: None,
            notes: false,
            assist: Default::default(),
            assistant: Default::default(),
        },
    );
    assert!(matches!(c, Cmd::MeetingStart { source: None, .. }));
}

#[test]
fn source_names_round_trip() {
    let v = sources();
    let s = source_ref("Display 1", &v);
    assert_eq!((s.kind.as_str(), s.name.as_str()), ("screen", "Display 1"));
    assert_eq!(source_text(&s), "Display 1");
    let w = source_ref("Window: Zoom Meeting", &v);
    assert_eq!(source_text(&w), "Window: Zoom Meeting");
}

#[test]
fn notes_and_card_commands_map() {
    let mut b = MediaBridge::default();
    assert!(matches!(
        first(&mut b, MediaCmd::MeetingNotes("m".into())),
        Cmd::MeetingNotes { id } if id == "m"
    ));
    assert!(matches!(
        first(
            &mut b,
            MediaCmd::MeetingCreateCard {
                id: "m".into(),
                index: 2
            }
        ),
        Cmd::MeetingCreateCard { index: 2, .. }
    ));
}

#[test]
fn voice_commands_and_events_map() {
    let mut b = MediaBridge::default();
    assert!(matches!(
        first(&mut b, MediaCmd::VoiceStart { target: "t".into() }),
        Cmd::VoiceStart { target } if target == "t"
    ));
    assert!(matches!(first(&mut b, MediaCmd::VoiceStop), Cmd::VoiceStop));
    assert!(matches!(
        first(&mut b, MediaCmd::VoiceCancel),
        Cmd::VoiceCancel
    ));
    use crate::voice::VoiceEvent as V;
    use am_engine::VoiceEvent as E;
    match MediaBridge::on_voice(E::Text {
        target: "t".into(),
        text: "halo".into(),
        audio: "a.wav".into(),
        size: 9,
        seconds: 3,
        langs: "id".into(),
    }) {
        MediaEvent::Voice(V::Text {
            target,
            text,
            size,
            seconds,
            langs,
            ..
        }) => assert_eq!(
            (
                target.as_str(),
                text.as_str(),
                size,
                seconds,
                langs.as_str()
            ),
            ("t", "halo", 9, 3, "id")
        ),
        _ => panic!("wrong event"),
    }
    assert!(matches!(
        MediaBridge::on_voice(E::Recording {
            level: 5,
            seconds: 1
        }),
        MediaEvent::Voice(V::Recording {
            level: 5,
            seconds: 1
        })
    ));
    assert!(matches!(
        MediaBridge::on_voice(E::Failed { reason: "x".into() }),
        MediaEvent::Voice(V::Failed { .. })
    ));
    assert!(matches!(
        MediaBridge::on_voice(E::Nothing { seconds: 1 }),
        MediaEvent::Voice(V::Nothing { seconds: 1 })
    ));
    assert!(matches!(
        MediaBridge::on_voice(E::Loading),
        MediaEvent::Voice(V::Loading)
    ));
}

fn busy_settings() -> cmedia::MediaSettings {
    cmedia::MediaSettings {
        microphone: Some("m2".into()),
        hint_words: vec!["Kubernetes".into(), "Anya".into()],
        notes_provider: Some("claude".into()),
        notes_model: Some("claude-sonnet-5-5".into()),
        model_files: vec![cmedia::ModelFile {
            name: "mine".into(),
            path: "x.bin".into(),
        }],
        last_source: Some(SourceRef {
            kind: "window".into(),
            name: "Zoom Meeting".into(),
            program: Some("zoom.exe".into()),
        }),
        ..Default::default()
    }
}

#[test]
fn settings_round_trip_keeps_hidden_fields() {
    let v = sources();
    let base = busy_settings();
    let ui = settings_from(&base, &v);
    assert_eq!(ui.mic.as_deref(), Some("Webcam"));
    assert_eq!(ui.hints, "Kubernetes, Anya");
    assert_eq!(ui.notes_agent.as_deref(), Some("Claude Code · Sonnet 5.5"));
    assert_eq!(ui.last_source.as_deref(), Some("Window: Zoom Meeting"));
    assert_eq!(ui.voice_max_min, 2);
    assert_eq!(ui.max_hours, 4);
    let back = settings_to(&ui, &base, &v);
    assert_eq!(back, base);
}

/// M10-3: every pick-list entry saves real provider and model ids and reads back as itself.
#[test]
fn notes_agent_picker_round_trips_every_entry() {
    let v = sources();
    let base = cmedia::MediaSettings::default();
    for label in crate::media::NOTES_AGENTS {
        let mut ui = settings_from(&base, &v);
        ui.notes_agent = (label != crate::media::NOTES_DEFAULT).then(|| label.to_owned());
        let s = settings_to(&ui, &base, &v);
        if ui.notes_agent.is_some() {
            assert!(
                !s.notes_provider.as_deref().unwrap().contains('·'),
                "{label}"
            );
            assert!(s.notes_model.is_some(), "{label}");
        } else {
            assert_eq!(s.notes_provider, None);
        }
        assert_eq!(settings_from(&s, &v).notes_agent, ui.notes_agent, "{label}");
    }
}

#[test]
fn settings_edit_changes_only_that_field() {
    let v = sources();
    let base = cmedia::MediaSettings::default();
    let mut ui = settings_from(&base, &v);
    ui.mic = Some("Headset".into());
    ui.fps = 30;
    ui.max_hours = 2;
    ui.hints = "a, b\nc".into();
    ui.notes_agent = Some("codex".into());
    let s = settings_to(&ui, &base, &v);
    assert_eq!(s.microphone.as_deref(), Some("m1"));
    assert_eq!(s.fps, 30);
    assert_eq!(s.longest_recording_seconds, 7200);
    assert_eq!(s.hint_words, vec!["a", "b", "c"]);
    assert_eq!(s.notes_provider.as_deref(), Some("codex"));
    assert_eq!(s.notes_model, None);
    assert_eq!(s.speech_model, base.speech_model);
}

#[test]
fn set_command_uses_engine_settings_as_base() {
    let mut b = MediaBridge::default();
    b.on_media(am_engine::MediaEvent::Sources(sources()));
    b.on_media(am_engine::MediaEvent::Settings(Box::new(busy_settings())));
    let mut ui = settings_from(&b.core, &b.sources);
    ui.gpu = false;
    match first(&mut b, MediaCmd::Set(Box::new(ui))) {
        Cmd::MediaSet(s) => {
            assert!(!s.use_gpu);
            assert_eq!(s.model_files.len(), 1);
        }
        _ => panic!("wrong command"),
    }
}

#[test]
fn model_states_map() {
    assert_eq!(model_state(&ModelStateView::Missing), ModelState::None);
    assert_eq!(
        model_state(&ModelStateView::Partial { percent: 40 }),
        ModelState::Stopped(40)
    );
    assert_eq!(
        model_state(&ModelStateView::Downloading { percent: 7 }),
        ModelState::Loading(7)
    );
    assert_eq!(model_state(&ModelStateView::Ready), ModelState::Have);
    assert_eq!(
        model_state(&ModelStateView::Bad { reason: "x".into() }),
        ModelState::Bad
    );
    let r = model_row(&am_engine::ModelRowView {
        name: "small".into(),
        bytes: 466 * 1024 * 1024,
        note: "fast".into(),
        state: ModelStateView::Ready,
        user_file: false,
    });
    assert_eq!((r.mb, r.note.as_str()), (466, "fast"));
}

#[test]
fn sources_map_with_defaults_and_detail() {
    let s = sources_from(&sources());
    assert_eq!(s.displays[0].detail, "2560×1440 · 60 Hz · main");
    assert_eq!(s.windows[0].program, "zoom.exe");
    assert_eq!(s.mics, vec!["Headset", "Webcam"]);
    assert_eq!(s.default_mic, "Headset");
    assert_eq!(s.default_output, "Speakers");
    assert_eq!(s.source_name(1).as_deref(), Some("Window: Zoom Meeting"));
}

#[test]
fn gpu_states() {
    assert_eq!(
        gpu_from("RTX", true, 8 * 1024 * 1024 * 1024, &None),
        GpuState::InUse {
            name: "RTX".into(),
            memory_gb: 8,
        }
    );
    assert_eq!(
        gpu_from("RTX 4060", true, 7956 * 1024 * 1024, &None),
        GpuState::InUse {
            name: "RTX 4060".into(),
            memory_gb: 8,
        }
    );
    assert_eq!(gpu_from("", false, 0, &Some("none".into())), GpuState::None);
    assert!(matches!(
        gpu_from("RTX", false, 8 * 1024 * 1024 * 1024, &Some("off".into())),
        GpuState::NotUsable { reason, .. } if reason == "off"
    ));
}

#[test]
fn data_arrives_once_everything_is_known() {
    let mut b = MediaBridge::default();
    let e = b.on_media(am_engine::MediaEvent::Settings(Box::default()));
    assert!(!e.iter().any(|e| matches!(e, MediaEvent::Data(_))));
    let e = b.on_media(am_engine::MediaEvent::Models(vec![]));
    assert!(!e.iter().any(|e| matches!(e, MediaEvent::Data(_))));
    b.testing = true;
    let e = b.on_media(am_engine::MediaEvent::Sources(sources()));
    let d = e
        .iter()
        .find_map(|e| match e {
            MediaEvent::Data(d) => Some(d),
            _ => None,
        })
        .expect("data");
    assert!(d.loaded && d.available && d.testing);
    assert_eq!(d.free_mb, 51_200);
    assert_eq!(d.drive, "D:");
    assert_eq!(d.model_dir_mb, 3);
}

/// M10-2: `MediaService::refresh` emits Sources, Settings, Models, Gpu in that order.
#[test]
fn data_arrives_in_the_engines_real_refresh_order() {
    let mut b = MediaBridge::default();
    let mut all = vec![];
    all.extend(b.on_media(am_engine::MediaEvent::Sources(sources())));
    all.extend(b.on_media(am_engine::MediaEvent::Settings(Box::default())));
    all.extend(b.on_media(am_engine::MediaEvent::Models(vec![])));
    let n = all
        .iter()
        .filter(|e| matches!(e, MediaEvent::Data(_)))
        .count();
    assert_eq!(n, 1, "exactly one Data once the last piece is in");
    let d = all
        .iter()
        .find_map(|e| match e {
            MediaEvent::Data(d) => Some(d),
            _ => None,
        })
        .unwrap();
    assert!(d.loaded);
    assert_eq!(d.drive, "D:");
}

#[test]
fn model_progress_updates_one_row() {
    let mut b = MediaBridge::default();
    b.on_media(am_engine::MediaEvent::Models(vec![
        am_engine::ModelRowView {
            name: "small".into(),
            bytes: 1 << 20,
            note: String::new(),
            state: ModelStateView::Missing,
            user_file: false,
        },
    ]));
    let e = b.on_media(am_engine::MediaEvent::Model {
        name: "small".into(),
        state: ModelStateView::Downloading { percent: 30 },
    });
    match &e[0] {
        MediaEvent::Models(v) => assert_eq!(v[0].state, ModelState::Loading(30)),
        _ => panic!("wrong event"),
    }
}

#[test]
fn app_wide_levels_and_refusals() {
    let mut b = MediaBridge::default();
    assert!(matches!(
        b.on_media(am_engine::MediaEvent::Levels { you: 3, others: 9 })[0],
        MediaEvent::Levels { you: 3, others: 9 }
    ));
    assert!(matches!(
        &b.on_media(am_engine::MediaEvent::Refused {
            reason: "no".into()
        })[0],
        MediaEvent::Refused(r) if r == "no"
    ));
}

#[test]
fn red_bar_follows_the_floor_view_on_any_tab() {
    let mut b = MediaBridge {
        rec_source: "Display 1".into(),
        ..Default::default()
    };
    let e = b
        .view(2, "docs", Some(&view(cm::MeetingState::Recording, 5)))
        .unwrap();
    match e {
        MediaEvent::Recording(Some(r)) => {
            assert_eq!((r.floor, r.tab.as_str(), r.seconds), (Some(2), "docs", 5));
            assert_eq!(r.mode, RecMode::Video);
            assert_eq!(r.source, "Display 1");
        }
        _ => panic!("wrong event"),
    }
    // The same view again is no news; a later second is.
    assert!(b
        .view(2, "docs", Some(&view(cm::MeetingState::Recording, 5)))
        .is_none());
    assert!(b
        .view(2, "docs", Some(&view(cm::MeetingState::Recording, 6)))
        .is_some());
    // Another floor with no meeting does not take the bar down.
    assert!(b.view(1, "app", None).is_none());
    assert!(b.rec.is_some());
    // Finishing (the <2s file-close phase) still holds the bar until it transitions.
    assert!(b
        .view(2, "docs", Some(&view(cm::MeetingState::Finishing, 7)))
        .is_some());
    assert!(b.rec.is_some());
    // Transcribing and WritingNotes are not recordings (plan-m10.md 2.2, F18.9a): the bar goes.
    let e = b
        .view(2, "docs", Some(&view(cm::MeetingState::Transcribing, 60)))
        .unwrap();
    assert!(matches!(e, MediaEvent::Recording(None)));
    assert!(b.rec.is_none());
    assert!(b
        .view(2, "docs", Some(&view(cm::MeetingState::WritingNotes, 60)))
        .is_none());
    assert!(b.rec.is_none());
}

#[test]
fn hints_ride_on_the_recording() {
    let mut b = MediaBridge::default();
    b.view(1, "app", Some(&view(cm::MeetingState::Recording, 1)));
    let o = b.on_meeting(1, "app", MeetingEvent::Hint(MeetingHint::NoMic));
    match &o.events[0] {
        MediaEvent::Recording(Some(r)) => assert_eq!(r.hint, Some(RecHint::NoMic)),
        _ => panic!("wrong event"),
    }
    // The next second keeps the hint.
    match b
        .view(1, "app", Some(&view(cm::MeetingState::Recording, 2)))
        .unwrap()
    {
        MediaEvent::Recording(Some(r)) => assert_eq!(r.hint, Some(RecHint::NoMic)),
        _ => panic!("wrong event"),
    }
    let o = b.on_meeting(
        1,
        "app",
        MeetingEvent::Hint(MeetingHint::DiskLow {
            free_bytes: 640 * 1024 * 1024,
        }),
    );
    assert!(matches!(
        &o.events[0],
        MediaEvent::Recording(Some(r)) if r.hint == Some(RecHint::Disk { free_mb: 640 })
    ));
    let o = b.on_meeting(
        1,
        "app",
        MeetingEvent::Hint(MeetingHint::DeviceLost {
            you: true,
            now: "Microphone Array (Realtek)".into(),
        }),
    );
    assert!(matches!(
        &o.events[0],
        MediaEvent::Recording(Some(r))
            if r.hint == Some(RecHint::Device { now: "Microphone Array (Realtek)".into() })
    ));
    let o = b.on_meeting(
        1,
        "app",
        MeetingEvent::Hint(MeetingHint::DeviceLost {
            you: true,
            now: String::new(),
        }),
    );
    assert!(matches!(
        &o.events[0],
        MediaEvent::Recording(Some(r))
            if r.hint == Some(RecHint::Device { now: "the Windows default".into() })
    ));
    let o = b.on_meeting(
        1,
        "app",
        MeetingEvent::Hint(MeetingHint::OpenFailed {
            you: true,
            reason: "busy".into(),
        }),
    );
    assert!(matches!(&o.events[0], MediaEvent::Refused(r) if r == "busy"));
}

#[test]
fn state_change_asks_for_a_fresh_list_and_page() {
    let mut b = MediaBridge::default();
    b.command(1, MediaCmd::MeetingOpen("m".into()));
    let o = b.on_meeting(
        1,
        "app",
        MeetingEvent::State(view(cm::MeetingState::Recording, 1)),
    );
    assert!(o.cmds.iter().any(|c| matches!(c, Cmd::MeetingList)));
    assert!(o
        .cmds
        .iter()
        .any(|c| matches!(c, Cmd::MeetingOpen { id } if id == "m")));
    // The same state again asks for nothing.
    let o = b.on_meeting(
        1,
        "app",
        MeetingEvent::State(view(cm::MeetingState::Recording, 2)),
    );
    assert!(o.cmds.is_empty());
}

#[test]
fn list_rows_map() {
    let r = cm::MeetingRow {
        id: "2026-11-16_10-00_sync".into(),
        title: "Sync".into(),
        started_at: "garbage".into(),
        seconds: 125,
        mode: MeetingMode::Audio,
        state: cm::MeetingState::Failed,
        failed_step: Some(cm::FailedStep::Transcribe),
        notes: cm::NotesState::None,
        notes_wanted: false,
        cards_created: 1,
        cards_proposed: 3,
        recording_bytes: 2 * 1024 * 1024 * 1024,
        recording_deleted: true,
        newer_version: false,
    };
    let o = MediaBridge::default().on_meeting(3, "x", MeetingEvent::List(vec![r]));
    match &o.events[0] {
        MediaEvent::Meetings { floor, rows } => {
            assert_eq!(*floor, 3);
            assert_eq!(rows[0].state, MeetingState::Failed(FailedStep::Transcribe));
            assert_eq!(rows[0].seconds, 125);
            assert_eq!(rows[0].mode, RecMode::Audio);
            assert_eq!(rows[0].notes, NotesMark::Off);
            assert_eq!(rows[0].cards, Some((1, 3)));
            assert!((rows[0].gb - 2.0).abs() < 0.01);
            assert!(rows[0].deleted);
        }
        _ => panic!("wrong event"),
    }
    let (d, t) = date_time("2026-11-16T10:00:00");
    assert_eq!((d.as_str(), t.as_str()), ("2026-11-16", "10:00"));
}

fn seg(seq: u32, t0: f64, who: cm::Speaker) -> cm::SegmentView {
    cm::SegmentView {
        seq,
        t0,
        t1: t0 + 1.0,
        speaker: who,
        lang: "en".into(),
        text: format!("line {seq}"),
        pass: cm::Pass::Final,
    }
}

fn page(from: usize, segs: Vec<cm::SegmentView>, total: usize) -> am_engine::MeetingDetail {
    let mut file = cm::MeetingFile {
        id: "m".into(),
        title: "Sync".into(),
        state: cm::MeetingState::Done,
        seconds: 600,
        ..Default::default()
    };
    file.notes.wanted = true;
    file.notes.state = cm::NotesState::Done;
    file.mutes = vec![cm::MuteSpan { from: 1.5, to: 3.0 }];
    am_engine::MeetingDetail {
        file,
        dir: std::path::PathBuf::from("Z:/does-not-exist"),
        segments: segs,
        from,
        total_lines: total,
        words: 4,
        notes_md: None,
        recording_deleted: false,
        recording_bytes: 1 << 30,
        wait: None,
        progress: None,
        notes_seconds: 0,
        suggestions: vec![],
        topic: None,
    }
}

#[test]
fn a_past_realtime_meeting_gets_its_suggestions_and_topic() {
    use am_core::assist::{MarkState, SuggestionKind, SuggestionView};
    let sv = |seq: u32, t: f64, t0: f64, state| SuggestionView {
        seq,
        time: "2026-12-16T10:00:00+07:00".into(),
        t,
        kind: SuggestionKind::Warn,
        text: format!("AMN-{seq} is blocked"),
        cards: vec![format!("AMN-{seq}")],
        agents: vec![],
        quote: "said it".into(),
        t0,
        t1: t,
        state,
    };
    let mut p = page(0, vec![seg(0, 0.0, cm::Speaker::You)], 1);
    p.suggestions = vec![
        sv(1, 754.4, 741.0, MarkState::Pinned),
        sv(2, 800.0, 0.0, MarkState::Dismissed),
        sv(3, 810.0, 801.0, MarkState::New),
    ];
    p.topic = Some("Planning the release.".into());
    p.file.live = Some(Default::default());
    let d = detail_from(&p, vec![]);
    assert!(d.realtime);
    assert_eq!(d.topic.as_deref(), Some("Planning the release."));
    assert_eq!(d.suggestions.len(), 3);
    assert_eq!((d.suggestions[0].t, d.suggestions[0].jump), (754, 741));
    assert!(d.suggestions[0].pinned && !d.suggestions[0].dismissed);
    // No speech start recorded: the jump goes to the arrival time.
    assert_eq!((d.suggestions[1].t, d.suggestions[1].jump), (800, 800));
    assert!(d.suggestions[1].dismissed && !d.suggestions[2].pinned);
    assert_eq!(d.pinned().len(), 1);
    assert!(d.tabs().contains(&MTab::Suggestions));
}

#[test]
fn a_meeting_made_before_milestone_11_maps_without_suggestions() {
    let p = page(0, vec![seg(0, 0.0, cm::Speaker::You)], 1);
    let d = detail_from(&p, vec![]);
    assert!(!d.realtime && d.suggestions.is_empty() && d.topic.is_none());
    assert!(!d.tabs().contains(&MTab::Suggestions));
}

#[test]
fn transcript_pages_add_up_and_mutes_sit_in_time_order() {
    let mut b = MediaBridge::default();
    b.command(1, MediaCmd::MeetingOpen("m".into()));
    let p1 = page(
        0,
        vec![
            seg(0, 0.0, cm::Speaker::You),
            seg(1, 2.0, cm::Speaker::Others),
        ],
        3,
    );
    let o = b.on_meeting(1, "x", MeetingEvent::Detail(Box::new(p1)));
    let MediaEvent::Detail(d) = &o.events[0] else {
        panic!("wrong event")
    };
    assert_eq!(d.lines.len(), 3, "two lines and the mute");
    assert_eq!(d.total_lines, 3);
    // The UI asks from its own line count; the engine is asked from the segments it has sent.
    match first(
        &mut b,
        MediaCmd::MeetingMore {
            id: "m".into(),
            from: 99,
        },
    ) {
        Cmd::MeetingMore { from, .. } => assert_eq!(from, 2),
        _ => panic!("wrong command"),
    }
    let p2 = page(2, vec![seg(2, 5.0, cm::Speaker::You)], 3);
    let o = b.on_meeting(1, "x", MeetingEvent::Detail(Box::new(p2)));
    let MediaEvent::Detail(d) = &o.events[0] else {
        panic!("wrong event")
    };
    let times: Vec<u32> = d.lines.iter().map(TrLine::at).collect();
    assert_eq!(times, vec![0, 1, 2, 5]);
    assert!(matches!(d.lines[1], TrLine::Muted { from: 1, to: 3 }));
}

#[test]
fn detail_of_another_meeting_is_dropped() {
    let mut b = MediaBridge::default();
    b.command(1, MediaCmd::MeetingOpen("other".into()));
    let o = b.on_meeting(1, "x", MeetingEvent::Detail(Box::new(page(0, vec![], 0))));
    assert!(o.events.is_empty());
}

#[test]
fn detail_reads_notes_cards_and_flags() {
    let mut d = page(0, vec![], 0);
    d.notes_md = Some(
        "## Summary\n- Shipped it\n\n## Decisions\n- Use A\n\n## Action items\n- You: test\n\n## Proposed cards\n\n```proposed-cards\n[{\"title\":\"Fix X\",\"priority\":\"high\",\"at\":\"00:01:02\"},{\"title\":\"Do Y\"}]\n```\n"
            .into(),
    );
    d.file.proposals = vec![cm::Proposal {
        index: 0,
        title: "Fix X".into(),
        card: Some("AMN-31".into()),
    }];
    d.progress = Some((40, Some(125)));
    d.notes_seconds = 74;
    d.wait = Some(am_engine::MeetingWait::Model {
        name: "small".into(),
        percent: Some(12),
    });
    let u = detail_from(&d, vec![]);
    assert_eq!(u.notes_secs, 74);
    assert_eq!(u.summary, vec!["Shipped it"]);
    assert_eq!(u.decisions, vec!["Use A"]);
    assert_eq!(u.actions, vec!["You: test"]);
    assert_eq!(u.proposals.len(), 2);
    assert_eq!(u.proposals[0].card.as_deref(), Some("AMN-31"));
    assert_eq!(u.proposals[0].priority, Prio::High);
    assert_eq!(u.proposals[1].priority, Prio::Medium);
    assert_eq!(u.row.cards, Some((1, 2)));
    assert_eq!(u.row.notes, NotesMark::Done);
    assert!((u.row.gb - 1.0).abs() < 0.01);
    assert_eq!(u.progress.as_ref().unwrap().left, "about 3 min left");
    assert!(matches!(u.wait, Some(Wait::Model { pct: 12, .. })));
    d.wait = Some(am_engine::MeetingWait::Paused {
        reason: "budget".into(),
    });
    assert_eq!(detail_from(&d, vec![]).wait, Some(Wait::Paused));
    assert!(u.has_notes());
    assert_eq!(u.kept, "audio.wav (10 min)");
}

#[test]
fn deleted_recording_and_notes_off() {
    let mut d = page(0, vec![], 0);
    d.recording_deleted = true;
    d.file.notes.wanted = false;
    d.file.notes.state = cm::NotesState::None;
    let u = detail_from(&d, vec![]);
    assert!(u.row.deleted);
    assert_eq!(u.row.notes, NotesMark::Off);
    assert!(u.kept.is_empty());
}

#[test]
fn progress_event_updates_the_open_transcribing_page() {
    let mut b = MediaBridge::default();
    b.command(1, MediaCmd::MeetingOpen("m".into()));
    let mut d = page(0, vec![], 0);
    d.file.state = cm::MeetingState::Transcribing;
    b.on_meeting(1, "x", MeetingEvent::Detail(Box::new(d)));
    let o = b.on_meeting(
        1,
        "x",
        MeetingEvent::Progress {
            percent: 55,
            seconds_left: Some(30),
        },
    );
    let MediaEvent::Detail(d) = &o.events[0] else {
        panic!("wrong event")
    };
    let p = d.progress.as_ref().unwrap();
    assert_eq!((p.pct, p.left.as_str()), (55, "under 1 min left"));
}

#[test]
fn engine_levels_and_refusals_come_through_a_floor() {
    let mut b = MediaBridge::default();
    let o = b.on_meeting(1, "x", MeetingEvent::Levels { you: 1, others: 2 });
    assert!(matches!(
        o.events[0],
        MediaEvent::Levels { you: 1, others: 2 }
    ));
    let o = b.on_meeting(
        1,
        "x",
        MeetingEvent::Refused {
            reason: "built without recording".into(),
        },
    );
    assert!(matches!(&o.events[0], MediaEvent::Refused(r) if r.contains("without")));
}

#[test]
fn closing_the_recording_floor_takes_the_red_bar_down() {
    let mut b = MediaBridge {
        rec_source: "Display 1".into(),
        ..Default::default()
    };
    b.view(2, "docs", Some(&view(cm::MeetingState::Recording, 5)));
    assert!(b.rec.is_some());
    // Another floor closing leaves the bar alone.
    assert!(b.floor_closed(1).is_none());
    assert!(b.rec.is_some());
    // The recording floor closing (the floor is gone before Finishing is polled) clears it.
    assert!(matches!(
        b.floor_closed(2),
        Some(MediaEvent::Recording(None))
    ));
    assert!(b.rec.is_none());
    assert!(b.rec_source.is_empty());
    assert!(b.floor_closed(2).is_none());
}

fn realtime_start(pick: crate::assist::AssistPick) -> MediaCmd {
    MediaCmd::MeetingStart {
        title: "Sync".into(),
        mode: RecMode::Audio,
        source: None,
        notes: false,
        assist: crate::assist::Assist::Realtime,
        assistant: pick,
    }
}

#[test]
fn a_realtime_start_with_the_saved_assistant_is_one_command() {
    let mut b = MediaBridge::default();
    let cmds = b
        .command(1, realtime_start(crate::assist::AssistPick::default()))
        .cmds;
    assert_eq!(cmds.len(), 1);
    assert!(matches!(
        cmds[0],
        Cmd::MeetingStart {
            assist: Assist::Realtime,
            assistant: None,
            ..
        }
    ));
}

#[test]
fn an_assistant_picked_for_one_meeting_goes_with_the_start() {
    use am_core::assist::AssistantMode;
    let mut b = MediaBridge::default();
    let cmds = b
        .command(
            1,
            realtime_start(crate::assist::AssistPick {
                mode: AssistantMode::Pick,
                pick: Some(("antigravity".into(), "claude-sonnet-5-5-medium".into())),
            }),
        )
        .cmds;
    assert_eq!(cmds.len(), 1, "one command: no set and put back");
    match &cmds[0] {
        Cmd::MeetingStart {
            assistant: Some(a), ..
        } => {
            assert_eq!(a.assistant, AssistantMode::Pick);
            assert_eq!(a.provider.as_deref(), Some("antigravity"));
            assert_eq!(a.model.as_deref(), Some("claude-sonnet-5-5-medium"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        b.core.assist.assistant,
        AssistantMode::Floor,
        "the saved default stays"
    );
    // live transcript only for one meeting
    let cmds = b
        .command(
            1,
            realtime_start(crate::assist::AssistPick {
                mode: AssistantMode::None,
                pick: None,
            }),
        )
        .cmds;
    assert!(matches!(
        &cmds[0],
        Cmd::MeetingStart { assistant: Some(a), .. } if a.assistant == AssistantMode::None
    ));
}

#[test]
fn the_assist_group_round_trips_through_the_settings_mapping() {
    let v = sources();
    let base = cmedia::MediaSettings::default();
    let mut ui = settings_from(&base, &v);
    assert!(!ui.assist.hide_overlay_from_capture);
    ui.assist.hide_overlay_from_capture = true;
    ui.assist.overlay_opacity = 60;
    ui.assist.overlay_rows = 99;
    let back = settings_to(&ui, &base, &v);
    assert!(back.assist.hide_overlay_from_capture);
    assert_eq!(back.assist.overlay_opacity, 60);
    assert_eq!(
        back.assist.overlay_rows, 8,
        "out of range is put back in range"
    );
    assert_eq!(settings_from(&back, &v).assist, back.assist);
}

// ---- the live panel's wire (milestone 11, M11-F04) ----

#[test]
fn live_segments_and_assist_news_reach_the_panel() {
    let mut b = MediaBridge::default();
    let o = b.on_meeting(
        1,
        "app",
        MeetingEvent::Segment(seg(3, 12.6, cm::Speaker::Others)),
    );
    match &o.events[0] {
        MediaEvent::LiveLine { line, t1 } => {
            assert_eq!((line.t, *t1), (12, 13));
            assert_eq!(line.speaker, Speaker::Others);
            assert_eq!(line.lang, "en");
        }
        e => panic!("not a live line: {e:?}"),
    }
    use crate::assist::AssistEv;
    use am_engine::AssistEvent as E;
    let ev = |e| match MediaBridge::on_assist(e) {
        MediaEvent::Assist(a) => a,
        e => panic!("{e:?}"),
    };
    assert_eq!(ev(E::Behind { seconds: 25 }), AssistEv::Behind(25));
    assert_eq!(
        ev(E::Refused {
            reason: "the meeting assistant is not built yet".into()
        }),
        AssistEv::Refused("the meeting assistant is not built yet".into())
    );
    assert!(matches!(
        ev(E::Topic {
            text: "x".into(),
            t: 1.0
        }),
        AssistEv::Topic { .. }
    ));
}

#[test]
fn panel_commands_name_the_meeting_that_records() {
    let mut b = MediaBridge::default();
    // No meeting known yet: nothing is sent.
    assert!(b.command(1, MediaCmd::AssistClear).cmds.is_empty());
    b.on_meeting(
        1,
        "app",
        MeetingEvent::State(view(cm::MeetingState::Recording, 1)),
    );
    use crate::assist::MarkState;
    assert!(matches!(
        first(&mut b, MediaCmd::AssistMark { seq: 4, state: MarkState::Pinned }),
        Cmd::AssistMark { meeting, seq: 4, state: MarkState::Pinned } if meeting == "m"
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::AssistClear),
        Cmd::AssistClear { meeting } if meeting == "m"
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::AssistAsk("is login done?".into())),
        Cmd::AssistAsk { meeting, text } if meeting == "m" && text == "is login done?"
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::AssistPause(true)),
        Cmd::AssistPause { on: true }
    ));
    assert!(matches!(
        first(&mut b, MediaCmd::AssistRestart),
        Cmd::AssistRestart
    ));
}
