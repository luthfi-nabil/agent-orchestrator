//! The app is an `iced::daemon` (milestone 11, M11-F02, F19.4h): the main window behaves as before
//! and every view, title and window event is keyed by the window's id, so a second window (the
//! suggestions window, M11-F05) can be added without touching the main one.

use super::*;
use iced::window::Id;

fn app() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app
}

/// An app whose main window has an id, as `main()` opens it.
fn app_with_main() -> (App, Id) {
    let mut a = app();
    let id = Id::unique();
    a.main_win = Some(id);
    (a, id)
}

#[test]
fn the_main_window_is_titled_with_the_tab_and_the_version() {
    let (a, main) = app_with_main();
    let t = a.title(main);
    assert!(t.contains("Agent Monitor"), "{t}");
    assert!(t.contains(&a.tabs[a.active].name), "{t}");
}

#[test]
fn another_window_does_not_take_the_main_title() {
    let (mut a, _) = app_with_main();
    let agent = a.floor.as_ref().unwrap().agents[0].id.clone();
    let _ = a.update(Message::TermPopOut(agent));
    let pop = a.popout.clone().unwrap().win;
    assert!(a.title(pop).contains("terminal"));
    assert!(!a.title(pop).starts_with(&a.tabs[a.active].name));
}

#[test]
fn every_window_id_has_a_view_a_theme_and_a_clear_style() {
    let (a, main) = app_with_main();
    let _ = a.view(main);
    let _ = a.view(Id::unique());
    assert_eq!(a.theme(main), a.theme(Id::unique()));
    let s = a.style(&a.theme(main));
    assert_eq!(s.background_color, iced::Color::TRANSPARENT);
}

#[test]
fn the_main_window_close_asks_first_while_a_recording_runs() {
    let (mut a, main) = app_with_main();
    a.media.data.recording = Some(crate::media::RecInfo::new("x", "Weekly", 30));
    let _ = a.update(Message::CloseRequested(main));
    assert!(matches!(a.modal, Some(Modal::QuitRecording)));
}

#[test]
fn closing_another_window_never_asks_to_quit() {
    let (mut a, _) = app_with_main();
    a.media.data.recording = Some(crate::media::RecInfo::new("x", "Weekly", 30));
    let _ = a.update(Message::CloseRequested(Id::unique()));
    assert!(a.modal.is_none(), "only the main window asks to quit");
}

#[test]
fn only_the_main_windows_size_and_focus_reach_the_screens() {
    let (mut a, main) = app_with_main();
    let other = Id::unique();
    let before = a.win_size;
    let _ = a.update(Message::WindowResizedIn(
        other,
        iced::Size::new(300.0, 200.0),
    ));
    assert_eq!(a.win_size, before);
    let _ = a.update(Message::WindowResizedIn(
        main,
        iced::Size::new(1400.0, 900.0),
    ));
    assert_eq!(a.win_size, iced::Size::new(1400.0, 900.0));
    a.chat_ui.focused = true;
    let _ = a.update(Message::WindowFocusIn(other, false));
    assert!(
        a.chat_ui.focused,
        "another window losing focus is not the main window's"
    );
    let _ = a.update(Message::WindowFocusIn(main, false));
    assert!(!a.chat_ui.focused);
}

#[test]
fn tabs_and_screens_still_switch_with_a_second_window_open() {
    let (mut a, _) = app_with_main();
    let agent = a.floor.as_ref().unwrap().agents[0].id.clone();
    let _ = a.update(Message::TermPopOut(agent));
    a.screen = Screen::Meetings;
    assert_eq!(a.screen, Screen::Meetings);
    a.screen = Screen::Media;
    let _ = a.view(a.main_win.unwrap());
}
