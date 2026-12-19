use super::*;

fn running_app() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.modal = Some(Modal::Clear(Box::new(ClearState {
        agent: "ann".into(),
        name: "Ann".into(),
        phase: ClearPhase::Running {
            since: std::time::Instant::now(),
            ctx_before: Some(80),
            stage: ClearStep::Summary,
            result: None,
        },
    })));
    app
}

fn phase(app: &App) -> ClearPhase {
    match &app.modal {
        Some(Modal::Clear(c)) => c.phase.clone(),
        _ => panic!("no clear dialog"),
    }
}

/// M4-R3: no queue item, 4 seconds or not, makes the dialog say "Cleared": only the engine's
/// stage does.
#[test]
fn dialog_follows_the_engine_stage_and_does_not_finish_on_its_own() {
    let mut app = running_app();
    std::thread::sleep(std::time::Duration::from_millis(50));
    app.apply_clear("ann", ClearStep::Summary, None);
    assert!(matches!(
        phase(&app),
        ClearPhase::Running {
            stage: ClearStep::Summary,
            ..
        }
    ));
    app.apply_clear("ann", ClearStep::Reset, Some("summary timed out".into()));
    match phase(&app) {
        ClearPhase::Running { stage, result, .. } => {
            assert_eq!(stage, ClearStep::Reset);
            assert_eq!(result.as_deref(), Some("summary timed out"));
        }
        p => panic!("{p:?}"),
    }
    // a later stage without a result keeps the earlier outcome
    app.apply_clear("ann", ClearStep::Brief, None);
    match phase(&app) {
        ClearPhase::Running { stage, result, .. } => {
            assert_eq!(stage, ClearStep::Brief);
            assert_eq!(result.as_deref(), Some("summary timed out"));
        }
        p => panic!("{p:?}"),
    }
    app.apply_clear("ann", ClearStep::Done, None);
    match phase(&app) {
        ClearPhase::Done {
            ctx_before, result, ..
        } => {
            assert_eq!(ctx_before, Some(80));
            assert_eq!(result.as_deref(), Some("summary timed out"));
        }
        p => panic!("{p:?}"),
    }
}

#[test]
fn stage_of_another_agent_is_ignored() {
    let mut app = running_app();
    app.apply_clear("bob", ClearStep::Done, None);
    assert!(matches!(phase(&app), ClearPhase::Running { .. }));
}

#[test]
fn trust_toggle_reaches_the_backend() {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    assert!(app.trust_folders && app.backend.trust_folders());
    let _ = app.update(Message::TrustFolders(false));
    assert!(!app.trust_folders && !app.backend.trust_folders());
    let _ = app.update(Message::TrustFolders(true));
    assert!(app.backend.trust_folders());
}

fn app_with_floor() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app
}

/// Every M5 screen builds (no panic in layout code) with demo data, and the banner shows
/// only while the engine reports one.
#[test]
fn m5_screens_build_and_the_banner_follows_the_engine() {
    let mut app = app_with_floor();
    assert!(app.floor.is_some());
    for s in [
        Screen::Guardrails,
        Screen::Fleet,
        Screen::EventLog,
        Screen::Agents,
    ] {
        let _ = app.update(Message::Nav(s));
        let _ = app.view(iced::window::Id::unique());
    }
    assert!(screens::guard_m5::banner(&app).is_none());
    if let Some(f) = app.floor.as_mut() {
        f.guard.banner = Some(OrchBanner {
            reason: "budget".into(),
            card: Some("APP-31".into()),
            options: vec![
                "Resume until the window clears".into(),
                "Keep paused".into(),
            ],
        });
    }
    assert!(screens::guard_m5::banner(&app).is_some());
    let _ = app.view(iced::window::Id::unique());
}

#[test]
fn budget_boxes_keep_bad_input_and_apply_good_input() {
    use screens::guard_m5::GuardField;
    let mut app = app_with_floor();
    let f = GuardField::FloorLimit;
    let _ = app.update(Message::GuardDraft(f.clone(), "lots".into()));
    let _ = app.update(Message::GuardCommit(f.clone()));
    assert!(
        app.guard_ui.drafts.contains_key(&f),
        "bad input stays for correction"
    );
    let _ = app.update(Message::GuardDraft(f.clone(), "1.5M".into()));
    let _ = app.update(Message::GuardCommit(f.clone()));
    assert!(!app.guard_ui.drafts.contains_key(&f));
    let _ = app.update(Message::Tick);
    assert_eq!(
        app.floor.as_ref().unwrap().guard.floor_limit,
        Some(1_500_000)
    );

    let wf = GuardField::LimitWarn(Provider::ClaudeCode);
    let _ = app.update(Message::GuardDraft(wf.clone(), "85%".into()));
    let _ = app.update(Message::GuardCommit(wf));
    let _ = app.update(Message::GuardStep(RuleKey::RepeatTurns, 1));
    let _ = app.update(Message::Guard(GuardCmd::RefreshLimits(
        Provider::Antigravity,
    )));
    let _ = app.update(Message::Tick);
    let g = &app.floor.as_ref().unwrap().guard;
    assert_eq!(g.provider_limit(Provider::ClaudeCode).unwrap().warn_pct, 85);
    assert_eq!(g.rules.repeat_turns_n, 6);
    assert_eq!(
        g.provider_limit(Provider::Antigravity).unwrap().read_ago,
        Some(0)
    );
}

#[test]
fn event_log_screen_reads_on_open_and_filters_to_guardrails() {
    let mut app = app_with_floor();
    let _ = app.update(Message::Nav(Screen::EventLog));
    let _ = app.update(Message::Tick);
    let fid = app.active_floor_id().unwrap();
    assert!(app
        .log_ui
        .floor(fid)
        .is_some_and(|f| f.loaded && !f.rows.is_empty()));
    let _ = app.update(Message::LogGuardrails);
    let _ = app.update(Message::Tick);
    assert!(app.log_ui.off.contains("spawn") && !app.log_ui.off.contains("breaker"));
}

#[test]
fn terminal_drawer_selects_the_agent_and_esc_closes_it() {
    let mut app = app_with_floor();
    let _ = app.update(Message::TermOpen("api-dev".into()));
    assert_eq!(app.drawer.as_deref(), Some("api-dev"));
    assert_eq!(app.selected.as_deref(), Some("api-dev"));
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::TermFindOpen);
    assert!(app.term_find.open);
    let _ = app.update(Message::Escape);
    assert!(
        !app.term_find.open && app.drawer.is_some(),
        "Esc closes the search first"
    );
    let _ = app.update(Message::Escape);
    assert!(app.drawer.is_none());
}

#[test]
fn skill_picker_fills_the_path_and_cancel_keeps_it() {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    let _ = app.update(Message::SkillPicked(Some(PathBuf::from("D:/skills/x"))));
    assert_eq!(app.mem_ui.skill_path, "D:/skills/x");
    let _ = app.update(Message::SkillPicked(None));
    assert_eq!(app.mem_ui.skill_path, "D:/skills/x");
}

#[test]
fn every_screen_and_every_m9_dialog_draws_with_demo_data() {
    let mut app = app_with_floor();
    for s in crate::shortcuts::SCREENS {
        let _ = app.update(Message::Nav(s));
        let _ = app.view(iced::window::Id::unique());
    }
    for s in [Screen::Messages, Screen::Connections, Screen::Providers] {
        let _ = app.update(Message::Nav(s));
        let _ = app.view(iced::window::Id::unique());
    }
    let _ = app.update(Message::OpenAbout);
    assert!(matches!(app.modal, Some(Modal::About)));
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::OpenDataFolder(0));
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Shortcut(crate::shortcuts::Shortcut::Sheet));
    assert!(matches!(app.modal, Some(Modal::Shortcuts)));
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Shortcut(crate::shortcuts::Shortcut::Sheet));
    assert!(app.modal.is_none(), "F1 again closes the sheet");
}

#[test]
fn shortcuts_switch_screens_but_leave_the_keys_of_a_focused_terminal() {
    use crate::shortcuts::Shortcut;
    let mut app = app_with_floor();
    let _ = app.update(Message::Shortcut(Shortcut::Screen(Screen::Board)));
    assert_eq!(app.screen, Screen::Board);
    // Terminal focus: Ctrl+N belongs to the CLI, Ctrl+3 still switches.
    app.term_focused = true;
    let _ = app.update(Message::Shortcut(Shortcut::NewAgent));
    assert!(app.modal.is_none());
    let _ = app.update(Message::Shortcut(Shortcut::Screen(Screen::Plan)));
    assert_eq!(app.screen, Screen::Plan);
    app.term_focused = false;
    let _ = app.update(Message::Shortcut(Shortcut::NewAgent));
    assert!(matches!(app.modal, Some(Modal::Form(_))));
    let _ = app.update(Message::Escape);
    // Ctrl+L goes to the composer, from any screen.
    let _ = app.update(Message::Shortcut(Shortcut::Composer));
    assert_eq!(app.screen, Screen::Agents);
}

#[test]
fn the_jump_box_opens_the_agent_by_name() {
    use crate::shortcuts::Shortcut;
    let mut app = app_with_floor();
    let _ = app.update(Message::Shortcut(Shortcut::Jump));
    assert!(matches!(app.modal, Some(Modal::Jump(_))));
    let name = app.floor.as_ref().unwrap().agents[0].name.clone();
    let id = app.floor.as_ref().unwrap().agents[0].id.clone();
    let _ = app.update(Message::JumpQuery(name));
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::JumpGo(id.clone()));
    assert!(app.modal.is_none());
    assert_eq!(app.screen, Screen::Detail(id));
}

fn fault(code: &str, agent: Option<&str>) -> crate::bridge::FaultView {
    crate::bridge::FaultView {
        code: code.into(),
        is_error: true,
        agent: agent.map(str::to_owned),
        text: "cannot add a prompt: queue is full".into(),
        time: "2026-11-17T10:00:00Z".into(),
    }
}

#[test]
fn an_engine_error_shows_a_toast_a_badge_and_a_drawer() {
    let mut app = app_with_floor();
    let fid = app.active_floor_id().unwrap();
    assert!(screens::faults::strip(&app).is_none());
    app.faults.push(fid, fault("queue.full", Some("api-dev")));
    assert!(screens::faults::strip(&app).is_some());
    let _ = app.update(Message::Fault(crate::faults::FaultMsg::ToggleDetails));
    let _ = app.update(Message::Fault(crate::faults::FaultMsg::ToggleDrawer));
    assert!(app.faults.drawer);
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Shortcut(crate::shortcuts::Shortcut::Errors));
    assert!(!app.faults.drawer, "Ctrl+Shift+E toggles the drawer");
}

#[test]
fn the_engine_stopped_banner_and_recovery_line_show_until_dismissed() {
    let mut app = app_with_floor();
    assert!(screens::faults::stopped_banner(&app).is_none());
    app.faults.stopped = Some("index out of bounds".into());
    assert!(screens::faults::stopped_banner(&app).is_some());
    app.faults.recovery = Some("Recovered after the last close: 1 temp repaired".into());
    assert!(screens::faults::recovery_notice(&app).is_some());
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::Fault(crate::faults::FaultMsg::ShowRecovery));
    assert_eq!(app.screen, Screen::EventLog);
    assert!(screens::faults::recovery_notice(&app).is_none());
}

#[test]
fn a_changed_question_is_refused_and_reported_as_an_error() {
    let mut app = app_with_floor();
    let ask = app
        .floor
        .as_ref()
        .unwrap()
        .board
        .asks
        .iter()
        .find(|a| a.is_open())
        .unwrap()
        .clone();
    app.backend.send(
        app.active_floor_id().unwrap(),
        EngineCommand::AnswerAskChecked {
            card: ask.card.clone(),
            index: ask.index,
            text: "yes".into(),
            chosen: vec![],
            asked_at: "1999-01-01T00:00:00Z".into(),
        },
    );
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    assert_eq!(app.faults.count(app.active_floor_id()), 1);
    let still = app
        .floor
        .as_ref()
        .unwrap()
        .board
        .asks
        .iter()
        .find(|a| a.card == ask.card && a.index == ask.index)
        .unwrap();
    assert!(still.is_open(), "the answer was not saved");
}

#[test]
fn remove_archived_agent_modal_flow() {
    let mut app = app_with_floor();
    let id = "ui-dev".to_string();
    // Active agent: Remove does nothing.
    let _ = app.update(Message::Remove(id.clone()));
    assert!(app.modal.is_none());
    app.send(EngineCommand::ArchiveAgent(id.clone()));
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app.select(Some(id.clone()));
    app.screen = Screen::Detail(id.clone());
    let _ = app.update(Message::Remove(id.clone()));
    assert!(matches!(&app.modal, Some(Modal::RemoveAgent { id: i, .. }) if *i == id));
    // Cancel leaves the agent.
    let _ = app.update(Message::CloseModal);
    assert!(app.modal.is_none() && app.agent(&id).is_some());
    // Confirm removes it and leaves Detail.
    let _ = app.update(Message::Remove(id.clone()));
    let _ = app.update(Message::RemoveGo);
    assert!(app.modal.is_none());
    assert_ne!(app.selected.as_deref(), Some(id.as_str()));
    assert_eq!(app.screen, Screen::Agents);
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    assert!(app.agent(&id).is_none());
    let _ = app.view(iced::window::Id::unique());
}

#[test]
fn open_data_folder_validates_path_without_launching_explorer() {
    let base = std::env::temp_dir().join(format!("am-open-data-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let floor_dir = base.join(".agentmonitor");
    std::fs::create_dir_all(&floor_dir).unwrap();

    // Injecting an opener checks path existence without spawning explorer.exe.
    let called = std::cell::RefCell::new(None);
    screens::about::open_folder_with(&floor_dir, &|p| {
        *called.borrow_mut() = Some(p.to_path_buf());
        Ok(())
    })
    .unwrap();
    assert_eq!(called.borrow().as_deref(), Some(floor_dir.as_path()));

    // Message::OpenDataFolder(0) succeeds cleanly even when .agentmonitor exists on disk.
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(base.clone());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    let _ = app.update(Message::OpenAbout);
    let _ = app.update(Message::OpenDataFolder(0));
    assert!(
        app.about_note.is_none(),
        "unexpected about_note: {:?}",
        app.about_note
    );

    // When .agentmonitor is missing, OpenDataFolder(0) reports the missing folder via about_note.
    std::fs::remove_dir_all(&floor_dir).unwrap();
    let _ = app.update(Message::OpenDataFolder(0));
    assert!(
        app.about_note
            .as_deref()
            .is_some_and(|n| n.contains("does not exist")),
        "expected missing-folder note, got {:?}",
        app.about_note
    );

    let _ = std::fs::remove_dir_all(&base);
}
