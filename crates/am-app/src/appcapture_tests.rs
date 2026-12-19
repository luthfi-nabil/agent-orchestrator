//! "Hide the whole app from screen sharing" (M11R-3): UI state tests. No real window handle is
//! given unless a test needs Windows to say no.

use super::*;
use crate::app::Message;
use crate::assist::*;
use crate::media::*;

fn app() -> App {
    let (mut a, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    a.main_win = Some(iced::window::Id::unique());
    a
}

fn start_realtime(a: &mut App) {
    a.media.assist = AssistPanel::begin(true);
    a.media.data.recording = Some(RecInfo::new("x", "Weekly", 30));
}

fn on(a: &mut App, v: bool) {
    let _ = a.update(Message::Media(MediaMsg::AssistHideApp(v)));
}

#[test]
fn off_by_default_nothing_is_hidden_during_a_meeting() {
    let mut a = app();
    start_realtime(&mut a);
    let _ = a.update(Message::Tick);
    assert!(!a.app_capture_wanted());
    assert_eq!(a.app_capture.main.applied.map(|x| x.1), Some(false));
    assert!(!a.app_capture.main.hidden);
    assert!(!a.app_capture_refused());
}

#[test]
fn on_hides_the_window_while_a_realtime_meeting_records() {
    let mut a = app();
    on(&mut a, true);
    assert!(!a.app_capture_wanted(), "no recording yet: nothing to hide");
    assert!(!a.app_capture.main.hidden);
    start_realtime(&mut a);
    let _ = a.update(Message::Tick);
    assert!(a.app_capture_wanted());
    assert_eq!(a.app_capture.main.applied.map(|x| x.1), Some(true));
    assert!(a.app_capture.main.hidden);
}

#[test]
fn an_after_finished_meeting_is_not_hidden() {
    let mut a = app();
    on(&mut a, true);
    a.media.assist = AssistPanel::begin(false);
    a.media.data.recording = Some(RecInfo::new("x", "Weekly", 30));
    let _ = a.update(Message::Tick);
    assert!(!a.app_capture_wanted());
    assert!(!a.app_capture.main.hidden);
}

#[test]
fn the_end_of_the_recording_puts_the_window_back() {
    let mut a = app();
    on(&mut a, true);
    start_realtime(&mut a);
    let _ = a.update(Message::Tick);
    assert!(a.app_capture.main.hidden);
    a.media.data.recording = None;
    let _ = a.update(Message::Tick);
    assert_eq!(a.app_capture.main.applied.map(|x| x.1), Some(false));
    assert!(!a.app_capture.main.hidden);
    assert!(
        a.media.data.settings.assist.hide_app_from_capture,
        "the choice is kept"
    );
}

#[test]
fn turning_the_switch_during_a_recording_follows_at_once() {
    let mut a = app();
    start_realtime(&mut a);
    on(&mut a, true);
    assert!(
        a.app_capture.main.hidden,
        "on during the meeting: hidden now"
    );
    on(&mut a, false);
    assert!(
        !a.app_capture.main.hidden,
        "off during the meeting: back now"
    );
    assert_eq!(a.app_capture.main.applied.map(|x| x.1), Some(false));
    on(&mut a, true);
    assert!(a.app_capture.main.hidden);
}

#[test]
fn a_refusal_of_windows_is_shown_and_never_claimed_as_hidden() {
    let mut a = app();
    // Handle 0 is no window: Windows (and every other system here) says no.
    a.app_capture.main.hwnd = Some(0);
    start_realtime(&mut a);
    on(&mut a, true);
    assert!(!a.app_capture.main.hidden, "read back, not assumed");
    assert!(a.app_capture_refused());
    on(&mut a, false);
    assert!(!a.app_capture_refused(), "off again: nothing to refuse");
}

#[test]
fn the_terminal_window_gets_the_switch_too_and_forgets_its_handle_when_it_closes() {
    let mut a = app();
    on(&mut a, true);
    start_realtime(&mut a);
    a.popout = Some(crate::app::PopOut {
        win: iced::window::Id::unique(),
        floor: a.active_floor_id().unwrap_or_default(),
        agent: "a".into(),
        grid: (80, 24),
        focused: true,
        shown: true,
    });
    // `update` would dock a window of a floor this test does not have; sync directly.
    a.app_capture_sync();
    assert!(a.app_capture.pop.hidden);
    a.app_capture_pop_closed();
    assert!(a.app_capture.pop.applied.is_none());
}

#[test]
fn a_late_handle_is_applied_on_the_next_update() {
    let mut a = app();
    on(&mut a, true);
    start_realtime(&mut a);
    let _ = a.update(Message::Tick);
    assert!(
        a.app_capture.main.hidden,
        "no handle yet: nothing to ask Windows"
    );
    let _ = a.update(Message::AppHandle(AppWin::Main, 0));
    assert_eq!(a.app_capture.main.hwnd, Some(0));
    assert!(
        a.app_capture_refused(),
        "a handle that Windows refuses is reported"
    );
}

fn popout(a: &mut App, shown: bool) {
    a.popout = Some(crate::app::PopOut {
        win: iced::window::Id::unique(),
        floor: a.active_floor_id().unwrap_or_default(),
        agent: "a".into(),
        grid: (80, 24),
        focused: true,
        shown,
    });
}

#[test]
fn s12_a_terminal_window_opened_hidden_is_shown_after_its_handle_and_the_switch() {
    let mut a = app();
    on(&mut a, true);
    start_realtime(&mut a);
    popout(&mut a, false);
    assert!(a.app_capture.pop.applied.is_none(), "nothing applied yet");
    let _ = a.app_handle(AppWin::Pop, 0);
    let p = a.popout.as_ref().unwrap();
    assert!(p.shown, "shown after the handle came");
    assert_eq!(
        a.app_capture.pop.applied,
        Some((Some(0), true)),
        "the switch was applied before the window was shown"
    );
}

#[test]
fn s12_a_refusal_still_shows_the_terminal_window_with_the_warning() {
    let mut a = app();
    on(&mut a, true);
    start_realtime(&mut a);
    popout(&mut a, false);
    // Handle 0 is no window: Windows says no.
    let _ = a.app_handle(AppWin::Pop, 0);
    assert!(a.popout.as_ref().unwrap().shown, "never left invisible");
    assert!(!a.app_capture.pop.hidden);
    assert!(a.app_capture_refused(), "the warning is shown");
}

#[test]
fn s12_a_handle_that_comes_after_the_window_closed_shows_nothing() {
    let mut a = app();
    on(&mut a, true);
    start_realtime(&mut a);
    popout(&mut a, false);
    a.popout = None;
    let _ = a.app_handle(AppWin::Pop, 7);
    assert!(a.popout.is_none());
}

#[test]
fn s12_a_window_opened_with_the_switch_off_is_shown_at_once() {
    let mut a = app();
    popout(&mut a, true);
    let _ = a.app_handle(AppWin::Pop, 0);
    assert!(a.popout.as_ref().unwrap().shown);
    assert!(
        !a.app_capture_refused(),
        "the switch is off: nothing to refuse"
    );
}
