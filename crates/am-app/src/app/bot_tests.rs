//! M28 §7. Exercise the desktop shell and widgets with the offline bot backend.
use super::{headless_ui::Headed, *};
use crate::bots::{Action, Kind};
use crate::bridge::{Access, BotSecret, BotState, Platform, Principal};
use std::sync::Arc;

fn desktop() -> App {
    crate::fake_bots::reset();
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    let _ = app.update(Message::Nav(Screen::Bots));
    app
}

fn act(app: &mut App, a: Action) {
    let _ = app.update(Message::Bots(a));
    let _ = app.update(Message::Tick);
}

fn visible(ui: &mut Headed, app: &App, s: &str) -> bool {
    ui.texts(app).iter().any(|line| line.contains(s))
}

#[test]
fn ac_1_1_welcome_three_cards_narrow_and_wide() {
    let mut app = desktop();
    assert!(app.tabs.is_empty());
    assert!(app.bots.header().is_none());
    assert!(app.bots.view.cards.iter().all(|c| !c.enabled));
    let mut ui = Headed::new(&mut app);
    for width in [740., 1580.] {
        app.win_size.width = width;
        ui.resize(width, 840.);
        ui.redraw(&mut app);
        for p in Platform::ALL {
            assert!(visible(&mut ui, &app, p.label()));
            act(&mut app, Action::Guide(p));
            assert!(visible(
                &mut ui,
                &app,
                match p {
                    Platform::Telegram => "BotFather",
                    Platform::Discord => "Developer Portal",
                    Platform::Slack => "connections:write",
                }
            ));
        }
        assert!(visible(&mut ui, &app, "Application ID"));
        assert!(visible(&mut ui, &app, "App-level token"));
        assert!(visible(&mut ui, &app, "Disable all"));
    }
}

#[test]
fn ac_1_2_test_never_enables_and_shows_safe_result() {
    let mut app = desktop();
    let mut ui = Headed::new(&mut app);
    let _ = app.update(Message::Bots(Action::Test(Platform::Telegram)));
    assert!(app.bots.testing(Platform::Telegram));
    let _ = app.update(Message::Tick);
    assert!(visible(&mut ui, &app, "Test passed"));
    assert!(visible(&mut ui, &app, "Demo Telegram"));
    act(
        &mut app,
        Action::Token(
            Platform::Slack,
            false,
            Arc::new(BotSecret::new("demo-scope".into())),
        ),
    );
    act(
        &mut app,
        Action::Token(
            Platform::Slack,
            true,
            Arc::new(BotSecret::new("other-marker".into())),
        ),
    );
    act(&mut app, Action::Test(Platform::Slack));
    assert!(visible(&mut ui, &app, "Missing scope"));
    assert!(app.bots.draft.token.is_none() && app.bots.draft.app_token.is_none());
    assert!(app.bots.view.cards.iter().all(|c| !c.enabled));
}

#[test]
fn ac_1_3_header_and_all_states_with_no_projects() {
    let mut app = desktop();
    let mut ui = Headed::new(&mut app);
    act(&mut app, Action::Enable(Platform::Telegram, true));
    assert_eq!(app.bots.header().as_deref(), Some("Bots 1/1"));
    app.bots.view.cards[1].enabled = true;
    app.bots.view.cards[1].state = BotState::Connecting;
    app.bots.view.cards[2].enabled = true;
    app.bots.view.cards[2].state = BotState::Error {
        reason: "Missing permission".into(),
        retry_at: Some(1),
    };
    assert_eq!(app.bots.header().as_deref(), Some("Bots 1/3 · 1 error"));
    for s in [
        "Connected",
        "Connecting",
        "Missing permission",
        "Retry at",
        "Cancel",
    ] {
        assert!(visible(&mut ui, &app, s), "missing {s}");
    }
    act(&mut app, Action::DisableAll);
    assert!(app.bots.header().is_none());
    assert!(visible(&mut ui, &app, "Off"));
    act(&mut app, Action::Remove(Platform::Telegram));
    assert!(visible(&mut ui, &app, "Confirm removal"));
    act(&mut app, Action::ConfirmRemove(Platform::Telegram));
    assert!(!app.bots.view.cards[0].configured);
}

#[test]
fn ac_2_5_confirmed_username_cannot_be_reassigned() {
    let mut app = desktop();
    let mut ui = Headed::new(&mut app);
    act(&mut app, Action::Access(Platform::Telegram));
    let mut observed = app.bots.view.candidates[0].clone();
    assert!(visible(&mut ui, &app, "Confirm ID"));
    act(&mut app, Action::Bind(observed.clone(), true));
    assert_eq!(app.bots.view.grants[0].bound_id.as_deref(), Some("42"));
    observed.observed_id = "500".into();
    app.bots.view.candidates.push(observed.clone());
    assert!(visible(&mut ui, &app, "Owner changed"));
    assert!(visible(&mut ui, &app, "Dismiss"));
    assert!(!visible(&mut ui, &app, "Confirm ID"));
    act(&mut app, Action::Bind(observed, true));
    assert_eq!(app.bots.view.grants[0].bound_id.as_deref(), Some("42"));
    app.bots.view.candidates[0].expires = 1;
    app.bots.view.grants[0].bound_id = None;
    assert!(visible(&mut ui, &app, "expired"));
    assert!(!visible(&mut ui, &app, "Confirm ID"));
}

#[test]
fn ac_2_7_attempt_prefill_phone_scope_and_risk() {
    let mut app = desktop();
    let mut ui = Headed::new(&mut app);
    for (p, why) in [
        (Platform::Discord, "cannot read phone"),
        (Platform::Slack, "does not prove ownership"),
    ] {
        act(&mut app, Action::Access(p));
        act(&mut app, Action::New(String::new()));
        act(&mut app, Action::Kind(Kind::Phone));
        assert_eq!(app.bots.editor.as_ref().unwrap().kind, Kind::Id);
        assert!(visible(&mut ui, &app, why));
    }
    act(&mut app, Action::Access(Platform::Discord));
    act(&mut app, Action::New("123".into()));
    let form = app.bots.editor.as_ref().unwrap();
    assert_eq!(form.value, "123");
    assert_eq!(form.access, Access::View);
    assert!(!form.all && form.projects.is_empty());
    act(&mut app, Action::Role(Access::Operator));
    act(&mut app, Action::Save);
    assert!(app
        .bots
        .view
        .grants
        .iter()
        .all(|g| g.access == Access::View));
    act(&mut app, Action::Risk);
    act(&mut app, Action::Project("demo".into()));
    act(&mut app, Action::Save);
    let g = app.bots.view.grants.last().unwrap();
    assert_eq!(g.projects, ["demo"]);
    assert_eq!(g.access, Access::Operator);
    assert_eq!(g.identity, Principal::UserId("123".into()));
    let id = g.id.clone();
    act(&mut app, Action::Revoke(id.clone()));
    act(&mut app, Action::ConfirmRevoke(id.clone()));
    assert!(!app.bots.view.grants.iter().any(|g| g.id == id));
    act(&mut app, Action::Access(Platform::Telegram));
    act(&mut app, Action::New(String::new()));
    act(&mut app, Action::Kind(Kind::Phone));
    assert_eq!(app.bots.editor.as_ref().unwrap().kind, Kind::Phone);
}

#[test]
fn secure_input_excludes_undo_and_redacts_messages() {
    let mut app = desktop();
    let mut ui = Headed::new(&mut app);
    ui.resize(1600., 1100.);
    app.win_size.width = 1600.;
    ui.click_box(&mut app, "bot-Discord-false");
    ui.type_text(&mut app, "maskcheck");
    let before = app.undo.total_bytes();
    assert_eq!(before, 0);
    ui.undo(&mut app, false);
    assert!(app
        .bots
        .draft
        .token
        .as_ref()
        .is_some_and(|s| s.expose() == "maskcheck"));
    let action = Action::Token(
        Platform::Slack,
        true,
        Arc::new(BotSecret::new("maskcheck".into())),
    );
    assert!(!format!("{:?}", Message::Bots(action)).contains("maskcheck"));
    assert!(!visible(&mut ui, &app, "maskcheck"));
    ui.undo(&mut app, true);
    assert_eq!(app.undo.total_bytes(), before);
    let _ = app.update(Message::Escape);
    assert!(app.bots.draft.token.is_none());
}

#[test]
fn ac_5_10_matching_audit_and_history_without_prompt_in_log() {
    let mut app = desktop();
    let mut ui = Headed::new(&mut app);
    act(&mut app, Action::Audit(true));
    assert!(visible(&mut ui, &app, "[Telegram user 72]"));
    assert!(visible(&mut ui, &app, "h4"));
    assert!(!visible(&mut ui, &app, "invoice totals"));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    let history = &app.floor.as_ref().unwrap().queues["api-dev"].history;
    let remote = history.iter().find(|i| i.id == "h4").unwrap();
    assert_eq!(
        remote.bot.as_ref().unwrap().to_string(),
        "[Telegram user 72]"
    );
    assert!(!remote.editable());
}

fn named(ui: &mut Headed, app: &mut App, key: iced::keyboard::key::Named) {
    use iced::keyboard::{self, Key};
    ui.press_key(app, Key::Named(key), keyboard::Modifiers::default());
}

#[test]
fn keyboard_tab_enter_escape_and_focus_reveal() {
    use iced::keyboard::key::Named;
    let mut app = desktop();
    let mut ui = Headed::new(&mut app);
    ui.resize(810., 620.);
    app.win_size.width = 810.;
    ui.redraw(&mut app);
    ui.unfocus(&mut app);
    // Refresh, Disable all, Bots, Bot events, Enable, Setup guide.
    for _ in 0..6 {
        named(&mut ui, &mut app, Named::Tab);
    }
    assert_eq!(ui.focused(&app), Some(5));
    named(&mut ui, &mut app, Named::Enter);
    assert_eq!(app.bots.guide, Some(Platform::Telegram));
    for _ in 0..8 {
        named(&mut ui, &mut app, Named::Tab);
    }
    assert!(ui.offset(&app, "bot-scroll").y > 0.);
    act(&mut app, Action::Edit(Platform::Discord));
    named(&mut ui, &mut app, Named::Escape);
    assert!(app.bots.editing.is_none());
}
