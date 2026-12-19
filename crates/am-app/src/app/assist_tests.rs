//! Meeting assist, the start dialog and the settings group (milestone 11, M11-F03): UI state tests
//! on the demo backend. Criteria F19.1a to F19.1d, F19.6b, F19.7c.

use super::*;
use crate::assist::*;
use crate::media::*;

/// An app on the demo backend with the demo media data and its first model downloaded.
fn app() -> App {
    let (mut a, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    a.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = a.update(Message::Tick);
    }
    a.media.data.available = true;
    let mut d = crate::fake_media::DemoMedia::seed("invoice-service");
    for e in d.handle(1, &MediaCmd::Read) {
        a.apply_media(e);
    }
    a
}

fn start_cmd(a: &App) -> MediaCmd {
    a.media
        .ui
        .sent
        .iter()
        .rev()
        .find(|c| matches!(c, MediaCmd::MeetingStart { .. }))
        .cloned()
        .expect("a start was sent")
}

fn open(a: &mut App) {
    let _ = a.update_media(MediaMsg::StartOpen);
}

#[test]
fn the_dialog_offers_both_choices_and_proposes_after_finished_first() {
    let mut a = app();
    open(&mut a);
    let f = a.media.ui.dialog.clone().unwrap();
    assert_eq!(f.assist, Assist::After);
    assert!(realtime_refusal(&a.media.data).is_none());
    // both recording modes can take Realtime (F19.1a)
    for mode in [RecMode::Video, RecMode::Audio] {
        let _ = a.update_media(MediaMsg::DMode(mode));
        let _ = a.update_media(MediaMsg::DAssist(Assist::Realtime));
        assert_eq!(a.media.ui.dialog.as_ref().unwrap().assist, Assist::Realtime);
        let _ = crate::screens::meetings::start_dialog(&a).expect("it draws");
    }
}

#[test]
fn the_last_choice_is_remembered_for_the_next_start() {
    let mut a = app();
    open(&mut a);
    let _ = a.update_media(MediaMsg::DAssist(Assist::Realtime));
    let _ = a.update_media(MediaMsg::DStart);
    match start_cmd(&a) {
        MediaCmd::MeetingStart { assist, .. } => assert_eq!(assist, Assist::Realtime),
        _ => unreachable!(),
    }
    assert_eq!(a.media.data.settings.assist.propose, Assist::Realtime);
    open(&mut a);
    assert_eq!(a.media.ui.dialog.as_ref().unwrap().assist, Assist::Realtime);
    // and After finished is remembered the same way
    let _ = a.update_media(MediaMsg::DAssist(Assist::After));
    a.media.data.recording = None;
    let _ = a.update_media(MediaMsg::DStart);
    assert_eq!(a.media.data.settings.assist.propose, Assist::After);
}

#[test]
fn the_default_assistant_is_the_orchestrators_and_one_meeting_can_pick_another() {
    let mut a = app();
    open(&mut a);
    let _ = a.update_media(MediaMsg::DAssist(Assist::Realtime));
    let f = a.media.ui.dialog.clone().unwrap();
    assert_eq!(f.assistant, AssistantMode::Floor);
    let opts = a.assistant_options();
    assert_eq!(opts[0].mode, AssistantMode::Floor);
    let orch = orchestrator_of(a.floor.as_ref()).expect("the demo floor has an orchestrator");
    assert!(opts[0].label.contains(&orch.1), "{}", opts[0].label);
    // pick "None: live transcript only" for this meeting (F19.1c)
    let _ = a.update_media(MediaMsg::DAssistant(NONE_LABEL.into()));
    assert_eq!(
        a.media.ui.dialog.as_ref().unwrap().assistant,
        AssistantMode::None
    );
    let _ = a.update_media(MediaMsg::DStart);
    match start_cmd(&a) {
        MediaCmd::MeetingStart {
            assist, assistant, ..
        } => {
            assert_eq!(assist, Assist::Realtime);
            assert_eq!(assistant.mode, AssistantMode::None);
        }
        _ => unreachable!(),
    }
    // the saved default did not change: the next dialog preselects the orchestrator again
    assert_eq!(a.media.data.settings.assist.assistant, AssistantMode::Floor);
    a.media.data.recording = None;
    open(&mut a);
    assert_eq!(
        a.media.ui.dialog.as_ref().unwrap().assistant,
        AssistantMode::Floor
    );
}

#[test]
fn a_provider_and_model_can_be_picked_for_one_meeting() {
    let mut a = app();
    open(&mut a);
    let _ = a.update_media(MediaMsg::DAssist(Assist::Realtime));
    let pick = a
        .assistant_options()
        .into_iter()
        .find(|o| o.mode == AssistantMode::Pick)
        .expect("an installed provider is listed");
    let _ = a.update_media(MediaMsg::DAssistant(pick.label.clone()));
    let f = a.media.ui.dialog.clone().unwrap();
    assert_eq!(f.assistant, AssistantMode::Pick);
    assert_eq!(f.pick, pick.pick);
    let _ = a.update_media(MediaMsg::DStart);
    match start_cmd(&a) {
        MediaCmd::MeetingStart { assistant, .. } => assert_eq!(assistant.pick, pick.pick),
        _ => unreachable!(),
    }
}

#[test]
fn realtime_cannot_be_chosen_without_the_model_and_the_reason_shows() {
    let mut a = app();
    for m in &mut a.media.data.models {
        m.state = ModelState::None;
    }
    // the last choice was Realtime, but it cannot be proposed
    a.media.data.settings.assist.propose = Assist::Realtime;
    open(&mut a);
    assert_eq!(a.media.ui.dialog.as_ref().unwrap().assist, Assist::After);
    let _ = a.update_media(MediaMsg::DAssist(Assist::Realtime));
    assert_eq!(a.media.ui.dialog.as_ref().unwrap().assist, Assist::After);
    assert!(matches!(
        realtime_refusal(&a.media.data),
        Some(RealtimeRefusal::NoModel(_))
    ));
    let _ = crate::screens::meetings::start_dialog(&a).expect("it draws with the reason");
    // a start still records, as After finished
    let _ = a.update_media(MediaMsg::DStart);
    match start_cmd(&a) {
        MediaCmd::MeetingStart { assist, .. } => assert_eq!(assist, Assist::After),
        _ => unreachable!(),
    }
}

#[test]
fn realtime_cannot_be_chosen_on_the_processor_or_without_recording() {
    let mut a = app();
    a.media.data.settings.gpu = false;
    assert!(matches!(
        realtime_refusal(&a.media.data),
        Some(RealtimeRefusal::CpuModel(_))
    ));
    a.media.data.settings.gpu = true;
    a.media.data.available = false;
    assert_eq!(
        realtime_refusal(&a.media.data),
        Some(RealtimeRefusal::NoMedia)
    );
}

#[test]
fn the_dialog_names_the_provider_and_the_limit_note_comes_from_80_percent() {
    let mut a = app();
    open(&mut a);
    let _ = a.update_media(MediaMsg::DAssist(Assist::Realtime));
    let orch = orchestrator_of(a.floor.as_ref());
    let line = provider_line(resolve(AssistantMode::Floor, None, orch.as_ref()).as_ref());
    assert!(line.contains("text of the meeting goes to"), "{line}");
    assert!(line.contains("sound and the video do not"), "{line}");
    let provider = a
        .floor
        .as_ref()
        .unwrap()
        .agents
        .iter()
        .find(|x| x.kind == crate::model::AgentKind::Lead)
        .unwrap()
        .provider;
    let snap = a.floor.as_mut().unwrap();
    snap.guard.limits = vec![crate::fake_assist::demo_limit(provider, 79)];
    assert_eq!(limit_line(a.floor.as_ref(), orch.as_ref()), None);
    let snap = a.floor.as_mut().unwrap();
    snap.guard.limits = vec![crate::fake_assist::demo_limit(provider, 84)];
    let n = limit_line(a.floor.as_ref(), orch.as_ref()).expect("a note at 84 %");
    assert!(n.contains("84%"), "{n}");
    let _ = crate::screens::meetings::start_dialog(&a).expect("it draws with the note");
}

#[test]
fn the_meeting_assistant_settings_keep_what_the_user_sets_and_default_hidden_to_off() {
    let mut a = app();
    let s = &a.media.data.settings.assist;
    assert!(
        !s.hide_overlay_from_capture,
        "default off (user, 2026-11-16)"
    );
    assert!(!s.hide_app_from_capture);
    assert_eq!((s.overlay_opacity, s.overlay_rows), (85, 4));
    assert_eq!(s.pace, AssistPace::Fast);
    let _ = a.update_media(MediaMsg::AssistPropose(Assist::Realtime));
    let _ = a.update_media(MediaMsg::AssistPace(AssistPace::Calm));
    let _ = a.update_media(MediaMsg::AssistHideOverlay(true));
    let _ = a.update_media(MediaMsg::AssistHideApp(true));
    let _ = a.update_media(MediaMsg::AssistLiveLine(true));
    let _ = a.update_media(MediaMsg::AssistAutoOpen(true));
    let s = &a.media.data.settings.assist;
    assert_eq!(s.propose, Assist::Realtime);
    assert_eq!(s.pace, AssistPace::Calm);
    assert!(s.hide_overlay_from_capture && s.hide_app_from_capture);
    assert!(s.overlay_live_line && s.overlay_auto_open);
    // every change went out as one Set
    assert!(a
        .media
        .ui
        .sent
        .iter()
        .any(|c| matches!(c, MediaCmd::Set(m) if m.assist.hide_overlay_from_capture)));
}

#[test]
fn opacity_and_rows_stay_in_range_and_kinds_toggle() {
    let mut a = app();
    for _ in 0..30 {
        let _ = a.update_media(MediaMsg::AssistOpacity(1));
        let _ = a.update_media(MediaMsg::AssistRows(1));
    }
    assert_eq!(a.media.data.settings.assist.overlay_opacity, 100);
    assert_eq!(a.media.data.settings.assist.overlay_rows, 8);
    for _ in 0..30 {
        let _ = a.update_media(MediaMsg::AssistOpacity(-1));
        let _ = a.update_media(MediaMsg::AssistRows(-1));
    }
    assert_eq!(a.media.data.settings.assist.overlay_opacity, 40);
    assert_eq!(a.media.data.settings.assist.overlay_rows, 1);
    let _ = a.update_media(MediaMsg::AssistKind(SuggestionKind::Warn, false));
    assert!(!a.media.data.settings.assist.shows(SuggestionKind::Warn));
    // an answer is always shown
    assert!(a.media.data.settings.assist.shows(SuggestionKind::Answer));
    let _ = a.update_media(MediaMsg::AssistKind(SuggestionKind::Warn, true));
    assert!(a.media.data.settings.assist.shows(SuggestionKind::Warn));
}

#[test]
fn the_assistant_and_the_backup_are_picked_from_the_lists() {
    let mut a = app();
    let pick = a
        .assistant_options()
        .into_iter()
        .find(|o| o.mode == AssistantMode::Pick)
        .unwrap();
    let _ = a.update_media(MediaMsg::AssistAssistant(pick.label.clone()));
    let s = &a.media.data.settings.assist;
    assert_eq!(s.assistant, AssistantMode::Pick);
    assert_eq!(saved_pick(s), pick.pick);
    let _ = a.update_media(MediaMsg::AssistAssistant(NONE_LABEL.into()));
    assert_eq!(a.media.data.settings.assist.assistant, AssistantMode::None);
    let b = backup_options(&a.providers, None)
        .into_iter()
        .find(|o| o.pick.is_some())
        .unwrap();
    let _ = a.update_media(MediaMsg::AssistBackup(b.label.clone()));
    assert!(a.media.data.settings.assist.backup().is_some());
    let _ = a.update_media(MediaMsg::AssistBackup(NO_BACKUP_LABEL.into()));
    assert!(a.media.data.settings.assist.backup().is_none());
}

#[test]
fn the_settings_screen_draws_with_the_group_and_no_cost_or_token_text() {
    let a = app();
    let _ = crate::screens::media::view(&a);
    // The labels the dialog and settings are built from carry no token, cost or turn wording.
    for s in [
        NONE_LABEL,
        NO_BACKUP_LABEL,
        &floor_label(None),
        &provider_line(None),
        &provider_line(Some(&("claude".into(), "claude-opus-5-5".into()))),
        &RealtimeRefusal::NoMedia.text(),
        &RealtimeRefusal::NoModel("large-v3-turbo".into()).text(),
        &RealtimeRefusal::CpuModel("large-v3".into()).text(),
    ] {
        let l = s.to_lowercase();
        for bad in ["token", "cost", "turn", "budget"] {
            assert!(!l.contains(bad), "{bad} in {s}");
        }
    }
}
