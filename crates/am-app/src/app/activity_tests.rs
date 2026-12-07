//! The Activity tab end to end on the demo backend (M12-F01 to F03): load on open, watch and
//! unwatch, paging, filters, search of all history, the "n new" pill, partial and off states.

use super::*;
use crate::activity::*;

fn app_with_floor() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app
}

fn tick(app: &mut App, n: usize) {
    for _ in 0..n {
        let _ = app.update(Message::Tick);
    }
}

fn agent_where(app: &App, f: impl Fn(&AgentInfo) -> bool) -> String {
    app.floor
        .as_ref()
        .unwrap()
        .agents
        .iter()
        .find(|a| f(a))
        .expect("demo agent")
        .id
        .clone()
}

fn open_activity(app: &mut App, id: &str) {
    let _ = app.update(Message::OpenDetail(id.to_string()));
    let _ = app.update(Message::DetailTab(DetailTab::Activity));
    tick(app, 2);
}

fn state<'a>(app: &'a App, id: &str) -> &'a AgentActivity {
    app.activity_ui
        .get(&(app.active_floor_id().unwrap(), id.to_string()))
        .expect("activity state")
}

#[test]
fn opening_the_tab_loads_the_newest_page_and_watches_the_agent() {
    let mut app = app_with_floor();
    let id = agent_where(&app, |a| {
        a.kind == AgentKind::Agent && a.provider == Provider::ClaudeCode
    });
    assert!(app.activity_watch.is_none());
    open_activity(&mut app, &id);
    assert_eq!(
        app.activity_watch.as_ref().map(|w| w.1.as_str()),
        Some(id.as_str())
    );
    let st = state(&app, &id);
    assert!(st.loaded && !st.entries.is_empty());
    assert!(st.has_older, "the demo page is small");
    let _ = app.view(iced::window::Id::unique());
    // Leaving the tab unwatches.
    let _ = app.update(Message::DetailTab(DetailTab::Terminal));
    assert!(app.activity_watch.is_none());
}

#[test]
fn load_older_adds_a_page_and_the_oldest_is_reached() {
    let mut app = app_with_floor();
    let id = agent_where(&app, |a| {
        a.kind == AgentKind::Agent && a.provider == Provider::ClaudeCode
    });
    open_activity(&mut app, &id);
    let first = state(&app, &id).entries.len();
    let mut guard = 0;
    while state(&app, &id).has_older && guard < 20 {
        let _ = app.update(Message::Activity(ActivityMsg::LoadOlder));
        tick(&mut app, 2);
        guard += 1;
    }
    let st = state(&app, &id);
    assert!(!st.has_older && st.entries.len() > first);
    assert!(!st.loading_older);
    let _ = app.view(iced::window::Id::unique());
}

#[test]
fn filters_search_expand_and_files_draw_and_change_the_timeline() {
    let mut app = app_with_floor();
    let id = agent_where(&app, |a| {
        a.kind == AgentKind::Agent && a.provider == Provider::ClaudeCode
    });
    open_activity(&mut app, &id);
    let all = state(&app, &id).blocks().len();
    let _ = app.update(Message::Activity(ActivityMsg::Chip(Chip::Messages)));
    let _ = app.update(Message::Activity(ActivityMsg::FailedOnly(true)));
    assert!(state(&app, &id).blocks().len() < all);
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Activity(ActivityMsg::FailedOnly(false)));
    let _ = app.update(Message::Activity(ActivityMsg::Chip(Chip::Messages)));
    let _ = app.update(Message::Activity(ActivityMsg::Search("cargo".into())));
    assert!(state(&app, &id).blocks().len() <= all);
    let _ = app.update(Message::Activity(ActivityMsg::SearchAll));
    tick(&mut app, 2);
    assert!(
        state(&app, &id).found.is_some(),
        "search all history answers"
    );
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Activity(ActivityMsg::BackToTimeline));
    assert!(state(&app, &id).found.is_none());
    let _ = app.update(Message::Activity(ActivityMsg::Search(String::new())));
    // Expand the first turn and the first tool row; open Files changed.
    let (turn_n, tool_seq) = {
        let st = state(&app, &id);
        let n = st
            .entries
            .iter()
            .find_map(|e| match &e.detail {
                Detail::Turn { n, .. } => Some(*n),
                _ => None,
            })
            .unwrap();
        let s = st
            .entries
            .iter()
            .find(|e| matches!(e.detail, Detail::Tool { .. }))
            .unwrap()
            .seq;
        (n, s)
    };
    let _ = app.update(Message::Activity(ActivityMsg::ToggleTurn(turn_n)));
    let _ = app.update(Message::Activity(ActivityMsg::ToggleRow(tool_seq)));
    let _ = app.update(Message::Activity(ActivityMsg::FilesToggle));
    assert!(state(&app, &id).files_open);
    let _ = app.view(iced::window::Id::unique());
    // The choices survive a switch to another tab and back (F20.2b).
    let _ = app.update(Message::DetailTab(DetailTab::Queue));
    let _ = app.update(Message::DetailTab(DetailTab::Activity));
    tick(&mut app, 2);
    assert!(state(&app, &id).turn_open.contains_key(&turn_n));
    assert!(state(&app, &id).row_open.contains(&tool_seq));
}

#[test]
fn live_entries_follow_at_the_bottom_and_make_a_pill_when_scrolled_up() {
    let mut app = app_with_floor();
    let id = agent_where(&app, |a| {
        a.kind == AgentKind::Agent && a.provider == Provider::ClaudeCode
    });
    open_activity(&mut app, &id);
    let _ = app.update(Message::Activity(ActivityMsg::Scrolled(false)));
    let before = state(&app, &id).entries.len();
    // The demo adds a call about every 5 seconds (75 ticks).
    tick(&mut app, 80);
    let st = state(&app, &id);
    assert!(st.entries.len() > before, "a new call arrived");
    assert!(st.pill >= 1, "scrolled up: the pill counts it");
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Activity(ActivityMsg::JumpBottom));
    assert_eq!(state(&app, &id).pill, 0);
}

#[test]
fn a_partial_agent_says_so_and_an_off_log_shows_the_switch() {
    let mut app = app_with_floor();
    let id = agent_where(&app, |a| {
        a.provider != Provider::ClaudeCode && a.kind != AgentKind::Lead && !a.is_archived()
    });
    open_activity(&mut app, &id);
    let st = state(&app, &id);
    assert!(st.partial && !st.chip_on(Chip::Tools));
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Activity(ActivityMsg::SetOn(false)));
    assert!(!state(&app, &id).on);
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Activity(ActivityMsg::SetOn(true)));
    tick(&mut app, 2);
    assert!(state(&app, &id).on);
}

#[test]
fn the_orchestrator_and_an_empty_agent_have_the_tab_too() {
    let mut app = app_with_floor();
    let lead = agent_where(&app, |a| a.kind == AgentKind::Lead);
    open_activity(&mut app, &lead);
    assert!(!state(&app, &lead).entries.is_empty());
    let _ = app.view(iced::window::Id::unique());
    if let Some(old) = app
        .floor
        .as_ref()
        .unwrap()
        .agents
        .iter()
        .find(|a| a.is_archived())
        .map(|a| a.id.clone())
    {
        open_activity(&mut app, &old);
        assert!(state(&app, &old).entries.is_empty());
        let _ = app.view(iced::window::Id::unique());
    }
}

#[test]
fn a_message_row_opens_the_messages_tab_at_that_message() {
    let mut app = app_with_floor();
    let id = agent_where(&app, |a| {
        a.kind == AgentKind::Agent && a.provider == Provider::ClaudeCode
    });
    open_activity(&mut app, &id);
    let _ = app.update(Message::Activity(ActivityMsg::OpenMessage("m-1".into())));
    assert_eq!(app.detail_tab, DetailTab::Messages);
    assert_eq!(app.msg_ui.selected.as_deref(), Some("m-1"));
    assert!(
        app.activity_watch.is_none(),
        "the Activity tab is no longer open"
    );
}

#[test]
fn the_slash_key_focuses_the_search_only_on_the_activity_tab() {
    let mut app = app_with_floor();
    let id = agent_where(&app, |a| a.kind == AgentKind::Agent);
    let _ = app.update(Message::OpenDetail(id));
    let _ = app.update(Message::Shortcut(
        crate::shortcuts::Shortcut::ActivitySearch,
    ));
    let _ = app.update(Message::DetailTab(DetailTab::Activity));
    let _ = app.update(Message::Shortcut(
        crate::shortcuts::Shortcut::ActivitySearch,
    ));
    // No panic and no screen change either way.
    assert_eq!(app.detail_tab, DetailTab::Activity);
}
