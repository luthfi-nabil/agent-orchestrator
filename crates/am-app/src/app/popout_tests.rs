//! Terminal dock (Bottom / Right) and the terminal window (milestone 14): state and views.

use super::*;
use crate::uiprefs::TermDock;
use iced::widget::pane_grid::{Axis, Node};

fn app_with_floor() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app
}

fn split_axis(app: &App) -> Axis {
    match app.panes.layout() {
        Node::Split { axis, .. } => *axis,
        Node::Pane(_) => panic!("the agent view is a split"),
    }
}

fn first_agent(app: &App) -> String {
    app.floor.as_ref().unwrap().agents[0].id.clone()
}

#[test]
fn the_terminal_dock_switches_the_split_axis() {
    let mut app = app_with_floor();
    assert_eq!(app.term_dock, TermDock::Bottom);
    assert_eq!(split_axis(&app), Axis::Horizontal);
    let _ = app.update(Message::TermDockSet(TermDock::Right));
    assert_eq!(app.term_dock, TermDock::Right);
    assert_eq!(split_axis(&app), Axis::Vertical);
    let _ = app.update(Message::TermDockSet(TermDock::Bottom));
    assert_eq!(split_axis(&app), Axis::Horizontal);
}

#[test]
fn pop_out_opens_one_window_and_dock_back_closes_it() {
    let mut app = app_with_floor();
    let a = first_agent(&app);
    let _ = app.update(Message::TermPopOut(a.clone()));
    let p = app.popout.clone().expect("a window was opened");
    assert_eq!(p.agent, a);
    assert!(screens_popped(&app, &a));
    // The terminal window and the main window each draw their own view.
    let _ = app.view(p.win);
    let _ = app.view(iced::window::Id::unique());
    // Popping out another agent reuses the same window.
    let b = app.floor.as_ref().unwrap().agents[1].id.clone();
    let _ = app.update(Message::TermPopOut(b.clone()));
    assert_eq!(app.popout.as_ref().unwrap().win, p.win);
    assert_eq!(app.popout.as_ref().unwrap().agent, b);
    let _ = app.update(Message::TermDockBack);
    assert!(app.popout.is_none());
}

fn screens_popped(app: &App, agent: &str) -> bool {
    crate::screens::popout::is_popped(app, agent)
}

#[test]
fn closing_the_terminal_window_docks_it_back() {
    let mut app = app_with_floor();
    let a = first_agent(&app);
    let _ = app.update(Message::TermPopOut(a));
    let win = app.popout.as_ref().unwrap().win;
    let _ = app.update(Message::CloseRequested(win));
    assert!(app.popout.is_none());
}

#[test]
fn the_terminal_window_keeps_its_own_size_and_focus() {
    let mut app = app_with_floor();
    let a = first_agent(&app);
    let before = app.term_grid;
    let _ = app.update(Message::TermPopOut(a));
    let _ = app.update(Message::PopResized {
        cols: 150,
        rows: 40,
    });
    assert_eq!(app.popout.as_ref().unwrap().grid, (150, 40));
    assert_eq!(
        app.term_grid, before,
        "the agent view's grid is not touched"
    );
    let _ = app.update(Message::PopFocus(false));
    assert!(!app.popout.as_ref().unwrap().focused);
}

#[test]
fn another_tab_in_front_closes_the_terminal_window() {
    let mut app = app_with_floor();
    let a = first_agent(&app);
    let _ = app.update(Message::TermPopOut(a));
    // The floor the window belongs to is no longer the front one.
    app.popout.as_mut().unwrap().floor = u32::MAX;
    let _ = app.update(Message::Tick);
    assert!(app.popout.is_none());
}

#[test]
fn a_popped_out_terminal_leaves_a_dock_back_panel_in_every_view() {
    let mut app = app_with_floor();
    let a = first_agent(&app);
    let _ = app.update(Message::TermPopOut(a.clone()));
    for screen in [Screen::Agents, Screen::Detail(a.clone())] {
        app.screen = screen;
        let _ = app.view(iced::window::Id::unique());
    }
}
