//! The suggestions window (milestone 11, M11-F05): UI state tests. Open and close, the place and
//! its reset, Lock, the capture switch and its mark, "Meeting ended", the level, Pin and Dismiss.
//! Criteria F19.4b-F19.4h, F19.7a, F19.7b (what needs the screen is for the manual test M11-T03).

use super::*;
use crate::app::Screen;
use crate::assist::*;
use crate::media::*;
use am_core::assist::{MarkState, SuggestionKind, SuggestionView};
use iced::window::Id;

const SCREEN: Rect = (0, 0, 1920, 1080);

fn sug(seq: u32, kind: SuggestionKind) -> SuggestionView {
    SuggestionView {
        seq,
        time: "00:01:00".into(),
        t: 60.0,
        kind,
        text: format!("suggestion {seq}"),
        cards: vec!["AMN-1".into()],
        agents: vec![],
        quote: String::new(),
        t0: 0.0,
        t1: 0.0,
        state: MarkState::New,
    }
}

/// A Realtime meeting that records, in an app whose main window has an id.
fn app() -> (App, Id) {
    let (mut a, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    let main = Id::unique();
    a.main_win = Some(main);
    a.media.assist = AssistPanel::begin(true);
    a.media.data.recording = Some(RecInfo::new("x", "Weekly", 30));
    (a, main)
}

fn detach(a: &mut App) {
    let _ = a.update(Message::Media(MediaMsg::AssistDetach));
}

fn tick(a: &mut App, n: u32) {
    for _ in 0..n {
        let _ = a.update(Message::Tick);
    }
}

/// The window is open and shown, as after the engine answered the open.
fn open_shown(a: &mut App) -> Id {
    detach(a);
    let id = a.overlay.win.expect("open");
    let _ = a.update(Message::Overlay(OverlayMsg::Shown));
    id
}

// ---- open and close (F19.4b, F19.4f) ----------------------------------------------------------

#[test]
fn detach_opens_the_window_once_and_clears_the_request() {
    let (mut a, _) = app();
    assert!(a.overlay.win.is_none());
    detach(&mut a);
    assert!(a.overlay.win.is_some());
    assert!(!a.media.assist.detach_asked, "the request is consumed");
    assert!(a.overlay.place.detached);
    let id = a.overlay.win;
    detach(&mut a);
    assert_eq!(a.overlay.win, id, "one window for the app");
}

#[test]
fn detach_does_nothing_without_a_realtime_recording() {
    let (mut a, _) = app();
    a.media.data.recording = None;
    detach(&mut a);
    assert!(a.overlay.win.is_none());
    assert!(!a.media.assist.detach_asked, "cleared all the same");
    let (mut a, _) = app();
    a.media.assist = AssistPanel::begin(false);
    detach(&mut a);
    assert!(
        a.overlay.win.is_none(),
        "an After finished meeting has no overlay"
    );
}

#[test]
fn attach_back_and_closing_return_to_the_panel_only() {
    let (mut a, main) = app();
    let id = open_shown(&mut a);
    let _ = a.update(Message::Overlay(OverlayMsg::AttachBack));
    assert!(a.overlay.win.is_none());
    assert!(a.media.data.recording.is_some(), "the recording goes on");
    assert!(a.modal.is_none());
    // The close request of the window itself does the same and never asks to quit.
    let id2 = open_shown(&mut a);
    assert_ne!(id, id2);
    let _ = a.update(Message::CloseRequested(id2));
    assert!(a.overlay.win.is_none());
    assert!(a.modal.is_none());
    // The main window still asks.
    let _ = a.update(Message::CloseRequested(main));
    assert!(a.modal.is_some());
}

#[test]
fn it_opens_by_itself_once_per_recording_when_the_setting_says_so() {
    let (mut a, _) = app();
    let _ = a.update(Message::Tick);
    assert!(a.overlay.win.is_none(), "off by default");
    a.media.data.settings.assist.overlay_auto_open = true;
    let _ = a.update(Message::Tick);
    assert!(a.overlay.win.is_some());
    let _ = a.update(Message::Overlay(OverlayMsg::AttachBack));
    let _ = a.update(Message::Tick);
    assert!(
        a.overlay.win.is_none(),
        "closed by the user: it does not come back during this recording"
    );
    a.media.data.recording = None;
    let _ = a.update(Message::Tick);
    a.media.data.recording = Some(RecInfo::new("x", "Next", 1));
    let _ = a.update(Message::Tick);
    assert!(a.overlay.win.is_some(), "a new recording opens it again");
}

#[test]
fn meeting_ended_stays_five_seconds_then_closes() {
    let (mut a, _) = app();
    open_shown(&mut a);
    tick(&mut a, 3);
    assert!(a.overlay.ended.is_none());
    a.media.data.recording = None;
    let _ = a.update(Message::Tick);
    assert!(a.overlay.ended.is_some());
    tick(&mut a, ENDED_TICKS - 3);
    assert!(a.overlay.win.is_some(), "still there before the 5 seconds");
    tick(&mut a, 3);
    assert!(a.overlay.win.is_none(), "closed after 5 seconds");
}

// ---- place (F19.4d) ---------------------------------------------------------------------------

fn at(x: i32, y: i32, w: u32, h: u32) -> OverlayState {
    OverlayState {
        x,
        y,
        width: w,
        height: h,
        ..OverlayState::default()
    }
}

#[test]
fn a_saved_place_on_a_screen_is_kept() {
    let p = at(300, 200, 400, 280);
    assert_eq!(fit_place(&p, &[SCREEN], None), p);
}

#[test]
fn a_place_on_no_screen_goes_to_the_top_right_of_the_main_screen() {
    let second: Rect = (1920, 0, 1280, 1024);
    let gone = at(5000, 400, 380, 260);
    let r = fit_place(&gone, &[SCREEN, second], Some((100, 100, 1360, 860)));
    assert_eq!((r.x, r.y), (1920 - 380 - MARGIN, MARGIN));
    // The main window on the second screen: the reset goes there.
    let r = fit_place(&gone, &[SCREEN, second], Some((2000, 100, 1100, 700)));
    assert_eq!((r.x, r.y), (1920 + 1280 - 380 - MARGIN, MARGIN));
    // Hanging by a few pixels is not a place on a screen.
    let edge = at(1915, 500, 380, 260);
    assert_eq!(fit_place(&edge, &[SCREEN], None).x, 1920 - 380 - MARGIN);
}

#[test]
fn a_place_that_was_never_saved_starts_top_right() {
    let r = fit_place(&OverlayState::default(), &[SCREEN], None);
    assert_eq!((r.x, r.y), (1920 - 380 - MARGIN, MARGIN));
}

#[test]
fn the_size_stays_inside_its_limits_and_no_screen_known_keeps_the_place() {
    let r = fit_place(&at(10, 10, 5000, 20), &[], None);
    assert_eq!((r.x, r.y, r.width, r.height), (10, 10, MAX_W, MIN_H));
}

#[test]
fn moving_and_sizing_update_the_place_after_it_is_shown() {
    let (mut a, _) = app();
    detach(&mut a);
    let id = a.overlay.win.unwrap();
    let _ = a.update(Message::Overlay(OverlayMsg::Moved(
        id,
        Point::new(40.0, 50.0),
    )));
    assert!(a.overlay.dirty.is_none(), "not before it is shown");
    let _ = a.update(Message::Overlay(OverlayMsg::Shown));
    let _ = a.update(Message::Overlay(OverlayMsg::Moved(
        id,
        Point::new(40.0, 50.0),
    )));
    let _ = a.update(Message::Overlay(OverlayMsg::Resized(
        id,
        Size::new(500.0, 300.0),
    )));
    let p = &a.overlay.place;
    assert_eq!((p.x, p.y, p.width, p.height), (40, 50, 500, 300));
    assert!(a.overlay.dirty.is_some());
    tick(&mut a, SAVE_AFTER_TICKS);
    assert!(a.overlay.dirty.is_none(), "written after a pause");
    // A minimised window reports a far place: not taken.
    let _ = a.update(Message::Overlay(OverlayMsg::Moved(
        id,
        Point::new(-32000.0, -32000.0),
    )));
    assert_eq!(a.overlay.place.x, 40);
}

#[test]
fn the_place_is_written_into_app_json_and_every_other_key_stays() {
    let dir = std::env::temp_dir().join(format!("am-overlay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.json");
    std::fs::write(&path, r#"{"windowState":{"w":1},"trustFolders":false}"#).unwrap();
    assert_eq!(load_place(&path), OverlayState::default());
    let o = OverlayState {
        detached: true,
        x: -1200,
        y: 80,
        width: 420,
        height: 300,
        locked: true,
    };
    save_place(&path, &o).unwrap();
    assert_eq!(load_place(&path), o);
    let back = AppState::load(&path).unwrap();
    assert_eq!(back.extra["windowState"]["w"], 1);
    assert_eq!(back.extra["trustFolders"], false);
    std::fs::write(&path, "{ broken").unwrap();
    assert_eq!(load_place(&path), OverlayState::default());
    std::fs::remove_dir_all(&dir).ok();
}

// ---- Lock (F19.4g) ----------------------------------------------------------------------------

#[test]
fn lock_is_undone_from_the_main_window_only() {
    let (mut a, _) = app();
    open_shown(&mut a);
    assert!(!a.overlay.is_locked());
    let _ = a.update(Message::Overlay(OverlayMsg::Lock));
    assert!(a.overlay.is_locked());
    assert!(a.overlay.place.locked);
    // Locked: the body does not drag and the grip does not size (nothing to send).
    let _ = a.update(Message::Overlay(OverlayMsg::Unlock));
    assert!(!a.overlay.is_locked());
}

#[test]
fn a_locked_place_is_still_locked_when_the_window_opens_again() {
    let (mut a, _) = app();
    open_shown(&mut a);
    let _ = a.update(Message::Overlay(OverlayMsg::Lock));
    let _ = a.update(Message::Overlay(OverlayMsg::AttachBack));
    assert!(!a.overlay.is_locked(), "no window, nothing is locked");
    assert!(a.overlay.place.locked, "but the choice is remembered");
    detach(&mut a);
    assert!(a.overlay.is_locked());
}

// ---- the capture switch (F19.7a, F19.7b) ------------------------------------------------------

#[test]
fn the_capture_switch_follows_the_setting_while_the_window_is_open() {
    let (mut a, _) = app();
    open_shown(&mut a);
    tick(&mut a, 1);
    assert_eq!(a.overlay.capture_applied, Some(false), "default: visible");
    assert!(!a.overlay.capture_hidden);
    a.media_edit(|s| s.assist.hide_overlay_from_capture = true);
    tick(&mut a, 1);
    assert_eq!(a.overlay.capture_applied, Some(true));
    assert!(a.overlay.capture_hidden);
    a.media_edit(|s| s.assist.hide_overlay_from_capture = false);
    tick(&mut a, 1);
    assert!(!a.overlay.capture_hidden);
}

#[test]
fn a_new_window_gets_the_switch_before_it_is_shown() {
    let (mut a, _) = app();
    a.media.data.settings.assist.hide_overlay_from_capture = true;
    detach(&mut a);
    assert_eq!(
        a.overlay.capture_applied, None,
        "the handle is not known yet"
    );
    let _ = a.update(Message::Overlay(OverlayMsg::Handle(0)));
    assert_eq!(a.overlay.capture_applied, Some(true));
    assert!(!a.overlay.shown, "applied while still hidden");
    let _ = a.update(Message::Overlay(OverlayMsg::Shown));
    assert!(a.overlay.shown);
}

#[test]
fn the_mark_says_which_is_true() {
    assert!(sharing_mark_text(false, false).contains("visible"));
    assert!(sharing_mark_text(true, true).contains("hidden from sharing"));
    assert!(
        sharing_mark_text(true, false).contains("cannot"),
        "asked but Windows did not confirm: not shown as hidden"
    );
}

fn sharing_mark_text(want: bool, hidden: bool) -> &'static str {
    crate::screens::overlay::sharing_mark(want, hidden).0
}

// ---- level, rows, marks -----------------------------------------------------------------------

#[test]
fn the_slider_shows_at_once_and_is_saved_when_let_go() {
    let (mut a, _) = app();
    open_shown(&mut a);
    assert_eq!(
        a.overlay
            .level(a.media.data.settings.assist.overlay_opacity),
        0.85
    );
    let _ = a.update(Message::Overlay(OverlayMsg::Opacity(55)));
    assert_eq!(a.overlay.level(85), 0.55);
    assert_eq!(
        a.media.data.settings.assist.overlay_opacity, 85,
        "not saved yet"
    );
    let _ = a.update(Message::Overlay(OverlayMsg::OpacityDone));
    assert_eq!(a.media.data.settings.assist.overlay_opacity, 55);
    assert!(a.overlay.level_live.is_none());
    let _ = a.update(Message::Overlay(OverlayMsg::Opacity(5)));
    assert_eq!(a.overlay.level(85), 0.4, "never below 40 %");
}

#[test]
fn pin_and_dismiss_in_the_window_send_the_marks() {
    let (mut a, _) = app();
    open_shown(&mut a);
    a.media
        .assist
        .apply(AssistEv::Suggestion(sug(1, SuggestionKind::Info)));
    a.media
        .assist
        .apply(AssistEv::Suggestion(sug(2, SuggestionKind::Warn)));
    let _ = a.update(Message::Media(MediaMsg::AssistPin(1)));
    let _ = a.update(Message::Media(MediaMsg::AssistDismiss(2)));
    let sent = &a.media.ui.sent;
    assert!(sent.iter().any(|c| matches!(
        c,
        MediaCmd::AssistMark {
            seq: 1,
            state: MarkState::Pinned
        }
    )));
    assert!(sent.iter().any(|c| matches!(
        c,
        MediaCmd::AssistMark {
            seq: 2,
            state: MarkState::Dismissed
        }
    )));
}

#[test]
fn every_state_of_the_window_draws() {
    let (mut a, _) = app();
    let id = open_shown(&mut a);
    for i in 1..=9 {
        a.media
            .assist
            .apply(AssistEv::Suggestion(sug(i, SuggestionKind::Suggest)));
    }
    a.media.assist.apply(AssistEv::Topic {
        text: "Invoice export".into(),
        t: 5.0,
    });
    a.media.data.settings.assist.overlay_live_line = true;
    a.media.data.settings.assist.hide_overlay_from_capture = true;
    let _ = a.view(id);
    let _ = a.update(Message::Overlay(OverlayMsg::Lock));
    let _ = a.view(id);
    let _ = a.update(Message::Overlay(OverlayMsg::Unlock));
    a.media.data.recording = None;
    let _ = a.update(Message::Tick);
    let _ = a.view(id);
    assert_eq!(a.title(id), "Suggestions · Agent Monitor");
}

#[test]
fn the_main_window_keeps_working_with_the_overlay_open() {
    let (mut a, main) = app();
    open_shown(&mut a);
    let _ = a.update(Message::Nav(Screen::Board));
    assert_eq!(a.screen, Screen::Board);
    let _ = a.update(Message::Nav(Screen::Chat));
    assert_eq!(a.screen, Screen::Chat);
    // The overlay's focus and size events never reach the main window's screens.
    let before = a.win_size;
    let id = a.overlay.win.unwrap();
    let _ = a.update(Message::WindowResizedIn(id, Size::new(300.0, 200.0)));
    assert_eq!(a.win_size, before);
    let _ = a.update(Message::WindowResizedIn(main, Size::new(1300.0, 800.0)));
    assert!(a.overlay.win.is_some());
}

// ---- the topic line ("Now ...") ---------------------------------------------------------------

#[test]
fn the_window_says_the_topic_the_meeting_is_on() {
    let (mut a, _) = app();
    open_shown(&mut a);
    assert_eq!(
        crate::screens::overlay::topic_line(&a),
        None,
        "no topic yet"
    );
    a.media.assist.apply(AssistEv::Topic {
        text: "Invoice export".into(),
        t: 5.0,
    });
    assert_eq!(
        crate::screens::overlay::topic_line(&a).as_deref(),
        Some("Invoice export")
    );
    a.media.assist.apply(AssistEv::Topic {
        text: "Release plan".into(),
        t: 60.0,
    });
    assert_eq!(
        crate::screens::overlay::topic_line(&a).as_deref(),
        Some("Release plan"),
        "the newest topic replaces the old one"
    );
    a.media.assist.apply(AssistEv::Topic {
        text: "  ".into(),
        t: 90.0,
    });
    assert_eq!(
        crate::screens::overlay::topic_line(&a),
        None,
        "a blank topic shows nothing"
    );
}
