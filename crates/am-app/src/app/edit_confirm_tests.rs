//! Edit agent: Save of a running agent asks Cancel / Later / Restart now.

use super::*;
use crate::screens::form::FormState;

fn app_with_floor() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app
}

fn running(app: &App) -> AgentInfo {
    app.floor
        .as_ref()
        .unwrap()
        .agents
        .iter()
        .find(|a| !a.is_archived())
        .expect("a running agent")
        .clone()
}

fn open_edit(app: &mut App, a: &AgentInfo) {
    let mut f = FormState::edit_agent(a);
    f.cwd = std::env::temp_dir().display().to_string();
    f.model = "changed-model".into();
    f.goal = iced::widget::text_editor::Content::with_text("Do the work.");
    app.modal = Some(Modal::Form(Box::new(f)));
}

#[test]
fn name_only_edit_needs_no_restart() {
    let app = app_with_floor();
    let a = running(&app);
    let mut f = FormState::edit_agent(&a);
    f.set_name("Another name".into());
    assert!(f.restart_changes(&a, &app.skip, &app.providers).is_empty());
}

#[test]
fn each_restart_field_is_listed() {
    let app = app_with_floor();
    let a = running(&app);
    let mut f = FormState::edit_agent(&a);
    f.model = "other".into();
    f.role = "New role".into();
    f.permission = match a.permission {
        PermissionMode::Ask => PermissionMode::AcceptEdits,
        _ => PermissionMode::Ask,
    };
    let c = f.restart_changes(&a, &app.skip, &app.providers);
    assert!(c.contains(&"model") && c.contains(&"role") && c.contains(&"permission mode"));
}

#[test]
fn save_on_a_running_agent_asks_and_saves_nothing_yet() {
    let mut app = app_with_floor();
    let a = running(&app);
    open_edit(&mut app, &a);
    let _ = app.update(Message::Form(FormMsg::Submit));
    assert!(matches!(app.modal, Some(Modal::EditConfirm(_))));
    assert!(app.restart_pending.is_empty());
}

#[test]
fn cancel_returns_to_the_form_with_the_edit_intact() {
    let mut app = app_with_floor();
    let a = running(&app);
    open_edit(&mut app, &a);
    let _ = app.update(Message::Form(FormMsg::Submit));
    let _ = app.update(Message::Form(FormMsg::ConfirmBack));
    match &app.modal {
        Some(Modal::Form(f)) => assert_eq!(f.model, "changed-model"),
        _ => panic!("form should be back"),
    }
    assert!(app.restart_pending.is_empty());
}

#[test]
fn later_saves_and_marks_the_restart_pending() {
    let mut app = app_with_floor();
    let fid = app.active_floor_id().unwrap();
    let a = running(&app);
    open_edit(&mut app, &a);
    let _ = app.update(Message::Form(FormMsg::Submit));
    let _ = app.update(Message::Form(FormMsg::ConfirmLater));
    assert!(app.modal.is_none());
    assert!(app.restart_pending.contains(&(fid, a.id)));
}

#[test]
fn restart_now_saves_and_leaves_nothing_pending() {
    let mut app = app_with_floor();
    let fid = app.active_floor_id().unwrap();
    let a = running(&app);
    open_edit(&mut app, &a);
    let _ = app.update(Message::Form(FormMsg::Submit));
    let _ = app.update(Message::Form(FormMsg::ConfirmRestart));
    assert!(app.modal.is_none());
    assert!(!app.restart_pending.contains(&(fid, a.id)));
}

#[test]
fn a_manual_restart_clears_the_pending_note() {
    let mut app = app_with_floor();
    let fid = app.active_floor_id().unwrap();
    app.restart_pending.insert((fid, "x".into()));
    let _ = app.update(Message::Restart("x".into()));
    assert!(app.restart_pending.is_empty());
}

#[test]
fn cancel_button_discards_the_form() {
    let mut app = app_with_floor();
    let a = running(&app);
    open_edit(&mut app, &a);
    let _ = app.update(Message::CloseModal);
    assert!(app.modal.is_none());
}

#[test]
fn a_name_only_edit_of_a_running_agent_saves_without_asking() {
    let mut app = app_with_floor();
    // the demo agents have an empty goal, which the form refuses: give the running one a goal
    let id = running(&app).id;
    let floor = app.floor.as_mut().unwrap();
    let a = floor.agents.iter_mut().find(|a| a.id == id).unwrap();
    a.goal = "Do the work.".into();
    a.cwd = std::env::temp_dir().display().to_string();
    let a = a.clone();
    let mut f = FormState::edit_agent(&a);
    f.set_name("Another name".into());
    assert!(f.validate(&[]).is_empty(), "{:?}", f.validate(&[]));
    app.modal = Some(Modal::Form(Box::new(f)));
    let _ = app.update(Message::Form(FormMsg::Submit));
    assert!(
        !matches!(app.modal, Some(Modal::EditConfirm(_))),
        "no Cancel/Later/Restart now for a name change"
    );
    assert!(
        app.modal.is_none(),
        "the edit was saved and the form closed"
    );
    assert!(app.restart_pending.is_empty());
}

#[test]
fn cancel_then_later_still_works_from_the_form_that_came_back() {
    let mut app = app_with_floor();
    let fid = app.active_floor_id().unwrap();
    let a = running(&app);
    open_edit(&mut app, &a);
    let _ = app.update(Message::Form(FormMsg::Submit));
    let _ = app.update(Message::Form(FormMsg::ConfirmBack));
    assert!(matches!(app.modal, Some(Modal::Form(_))));
    let _ = app.update(Message::Form(FormMsg::Submit));
    assert!(matches!(app.modal, Some(Modal::EditConfirm(_))));
    let _ = app.update(Message::Form(FormMsg::ConfirmLater));
    assert!(app.modal.is_none());
    assert!(app.restart_pending.contains(&(fid, a.id)));
}

#[test]
fn restart_now_clears_an_older_pending_note() {
    let mut app = app_with_floor();
    let fid = app.active_floor_id().unwrap();
    let a = running(&app);
    app.restart_pending.insert((fid, a.id.clone()));
    open_edit(&mut app, &a);
    let _ = app.update(Message::Form(FormMsg::Submit));
    let _ = app.update(Message::Form(FormMsg::ConfirmRestart));
    assert!(!app.restart_pending.contains(&(fid, a.id)));
}

#[test]
fn confirm_messages_without_a_dialog_change_nothing() {
    let mut app = app_with_floor();
    for m in [
        FormMsg::ConfirmBack,
        FormMsg::ConfirmLater,
        FormMsg::ConfirmRestart,
    ] {
        let _ = app.update(Message::Form(m));
        assert!(app.modal.is_none());
        assert!(app.restart_pending.is_empty());
    }
}

#[test]
fn scrolling_dialogs_draw_at_small_and_large_window_heights() {
    let mut app = app_with_floor();
    let a = running(&app);
    for h in [600.0, 1080.0] {
        let _ = app.update(Message::WindowResized(iced::Size::new(1200.0, h)));
        assert_eq!(app.win_size.height, h);

        // Edit agent form
        open_edit(&mut app, &a);
        let _ = app.view(iced::window::Id::unique());

        // Restart confirm dialog
        let _ = app.update(Message::Form(FormMsg::Submit));
        let _ = app.view(iced::window::Id::unique());

        // Create agent form
        app.modal = Some(Modal::Form(Box::new(FormState::new_agent(
            std::env::temp_dir().display().to_string(),
            &app.providers,
        ))));
        let _ = app.view(iced::window::Id::unique());

        // Shortcuts sheet and fleet.json dialog
        app.modal = Some(Modal::Shortcuts);
        let _ = app.view(iced::window::Id::unique());
        app.modal = Some(Modal::FleetJson);
        let _ = app.view(iced::window::Id::unique());
        app.modal = None;

        // Automations mission and webhook forms
        let _ = app.update(Message::Nav(Screen::Automations));
        let _ = app.update(Message::Auto(crate::automations::AutoMsg::NewMission));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Auto(crate::automations::AutoMsg::NewWebhook));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Auto(crate::automations::AutoMsg::Close));

        // Meetings start dialog
        let _ = app.update(Message::Nav(Screen::Meetings));
        let _ = app.update(Message::Media(crate::media::MediaMsg::StartOpen));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Media(crate::media::MediaMsg::StartClose));
    }
}

#[test]
fn start_fresh_message_is_handled_and_banner_shows_only_when_missing() {
    let mut app = app_with_floor();
    let mut a = running(&app);
    assert!(!crate::screens::floor::needs_recovery(&a));
    a.session_missing = true;
    assert!(crate::screens::floor::needs_recovery(&a));
    a.state = AgentState::Archived;
    assert!(!crate::screens::floor::needs_recovery(&a));
    let _ = app.update(Message::StartFresh(running(&app).id));
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    assert!(!running(&app).session_missing);
}
