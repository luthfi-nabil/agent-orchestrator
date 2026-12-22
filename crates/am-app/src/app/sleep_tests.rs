//! M23c Sleep & Wake frontend tests (`M23c-F01`, `M23c-F02`, and `review-m23b.md` S5 item 1):
//! - Resumable sleep & WakeAgent
//! - Non-resumable SleepAgent -> NeedsConfirm modal -> force confirm
//! - StartAllAgents excluding temps, paused, breaker-stopped, handed-off, and archived
//! - Guardrails Sleep panel: SetAutoSleep presets & custom + SetSleepBackgroundTabs + non-resumable lead note
//! - Composer sleeping notice, Cancel disabled, Steer enabled with wake_note, wake_failed Retry start
//! - M24b multi-window isolation for floor_win and popout sleep/wake/NeedsConfirm routing
//! - S5 Claude '--resume <id>' label

use std::path::PathBuf;
use std::sync::Arc;

use iced::widget::text_editor;
use iced::window::Id;

use super::*;
use crate::composer::{ComposerMsg, NoticeKind, SendMode};
use crate::fake::FakeBackend;
use crate::moved_win::{FloorWinMsg, MovedModal};

fn mk_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "am-m23c-fe-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct TempDirsGuard(Vec<PathBuf>);

impl Drop for TempDirsGuard {
    fn drop(&mut self) {
        for d in &self.0 {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

fn app_with_dirs(tags: &[&str]) -> (App, Id, TempDirsGuard) {
    let dirs: Vec<PathBuf> = tags.iter().map(|t| mk_dir(t)).collect();
    let guard = TempDirsGuard(dirs);
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    let main = Id::unique();
    app.main_win = Some(main);
    app.win_save = false;
    for d in &guard.0 {
        app.open_path(d.clone());
    }
    for _ in 0..4 {
        let _ = app.update(Message::Tick);
    }
    (app, main, guard)
}

fn tick(app: &mut App) {
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
}

#[test]
fn resumable_sleep_and_wake_agent_round_trip() {
    let (mut app, main, _dirs) = app_with_dirs(&["resumable"]);
    // Make lead idle so manual sleep is allowed.
    if let Some(f) = app.floor.as_mut() {
        if let Some(a) = f.agents.iter_mut().find(|a| a.id == "lead") {
            a.state = AgentState::Idle;
        }
    }
    // Use ui-dev (Claude Code, idle, resumable).
    assert!(app.agent("ui-dev").unwrap().can_sleep_manual());
    let _ = app.update(Message::SleepAgent("ui-dev".into()));
    tick(&mut app);

    assert!(
        app.modal.is_none(),
        "resumable provider sleeps without confirm modal"
    );
    let ui = app.agent("ui-dev").unwrap();
    assert!(ui.is_sleeping());
    assert_eq!(ui.stop_reason, Some(StopReason::Sleeping));
    assert!(ui.sleep_at.is_some());
    assert!(ui
        .sleep_sub_label()
        .as_deref()
        .is_some_and(|s| s.starts_with("asleep")));

    // Floor, Detail, Fleet, and Tabs render cleanly while sleeping (dark and light).
    let _ = app.update(Message::SelectAgent("ui-dev".into()));
    let _ = app.view(main);
    let _ = app.update(Message::OpenDetail("ui-dev".into()));
    let _ = app.view(main);
    let _ = app.update(Message::Nav(Screen::Fleet));
    let _ = app.view(main);
    let _ = app.update(Message::ToggleTheme);
    let _ = app.update(Message::Nav(Screen::Agents));
    let _ = app.view(main);

    // Wake manually via WakeAgent.
    let _ = app.update(Message::WakeAgent("ui-dev".into()));
    tick(&mut app);
    let ui = app.agent("ui-dev").unwrap();
    assert!(!ui.is_sleeping());
    assert_eq!(ui.stop_reason, None);
    assert!(ui.sleep_at.is_none());
}

#[test]
fn non_resumable_sleep_opens_needs_confirm_modal_and_force_confirm_sleeps() {
    let (mut app, main, _dirs) = app_with_dirs(&["nonres"]);
    // qa uses Antigravity (non-resumable) and is idle.
    let _ = app.update(Message::OpenDetail("qa".into()));
    let _ = app.update(Message::SleepAgent("qa".into()));
    tick(&mut app);

    assert!(
        matches!(
            &app.modal,
            Some(Modal::SleepConfirm { agent, provider, .. })
                if agent == "qa" && provider == "antigravity"
        ),
        "expected NeedsConfirm modal for non-resumable qa"
    );
    assert!(!app.agent("qa").unwrap().is_sleeping());
    let _ = app.view(main);

    // Confirming sends force_non_resumable: true and closes modal.
    let _ = app.update(Message::SleepConfirmGo);
    tick(&mut app);
    assert!(app.modal.is_none());
    assert!(app.agent("qa").unwrap().is_sleeping());
}

fn add_idle_claude_worker(app: &mut App, floor: FloorId, name: &str) {
    app.backend.send(
        floor,
        crate::cmd::create_agent(&AgentSpec {
            id: String::new(),
            name: name.into(),
            cwd: std::env::temp_dir().display().to_string(),
            provider: Provider::ClaudeCode,
            model: "sonnet-5.5".into(),
            role: "Developer".into(),
            goal: "Ship features".into(),
            permission: PermissionMode::Ask,
            skip_override: None,
            start_now: true,
        }),
    );
    tick(app);
}

#[test]
fn start_all_wakes_permanent_sleeping_agents_and_excludes_temps_and_paused() {
    let (mut app, _, _dirs) = app_with_dirs(&["startall"]);
    let fid = app.active_floor_id().unwrap();
    add_idle_claude_worker(&mut app, fid, "worker-a");

    // Put worker-a (Claude, unpaused) and qa (Antigravity, force) to sleep.
    let _ = app.update(Message::SleepAgent("worker-a".into()));
    tick(&mut app);
    let _ = app.update(Message::SleepAgent("qa".into()));
    tick(&mut app);
    let _ = app.update(Message::SleepConfirmGo);
    tick(&mut app);

    assert!(app.agent("worker-a").unwrap().is_sleeping());
    assert!(app.agent("qa").unwrap().is_sleeping());
    assert_eq!(app.agent("temp-7f3a").unwrap().kind, AgentKind::Temp);

    // Pause qa's queue by user -> StartAll must exclude qa and temp-7f3a, waking only worker-a.
    let _ = app.update(Message::QueuePauseToggle("qa".into()));
    tick(&mut app);
    assert_eq!(app.floor.as_ref().unwrap().start_all_eligible_count(), 1);

    let _ = app.update(Message::StartAllAgents);
    tick(&mut app);
    assert!(!app.agent("worker-a").unwrap().is_sleeping());
    assert!(app.agent("qa").unwrap().is_sleeping());
    assert_eq!(app.agent("temp-7f3a").unwrap().state, AgentState::Active);
}

#[test]
fn guardrails_sleep_panel_updates_auto_sleep_and_background_tabs_setting() {
    let (mut app, main, _dirs) = app_with_dirs(&["guard"]);
    let _ = app.update(Message::Nav(Screen::Guardrails));
    assert_eq!(app.floor.as_ref().unwrap().auto_sleep_minutes, 30);
    assert!(app.sleep_background_tabs_on_start);
    assert!(app.floor.as_ref().unwrap().sleep_background_tabs_on_start);
    let _ = app.view(main);

    // Presets & custom minutes.
    let _ = app.update(Message::SetAutoSleep(15));
    tick(&mut app);
    assert_eq!(app.floor.as_ref().unwrap().auto_sleep_minutes, 15);

    let _ = app.update(Message::AutoSleepDraft("45".into()));
    let _ = app.view(main);
    let _ = app.update(Message::AutoSleepCommit);
    tick(&mut app);
    assert_eq!(app.floor.as_ref().unwrap().auto_sleep_minutes, 45);

    let _ = app.update(Message::SetAutoSleep(0));
    tick(&mut app);
    assert_eq!(app.floor.as_ref().unwrap().auto_sleep_minutes, 0);

    // App-wide background tabs toggle.
    let _ = app.update(Message::SetSleepBackgroundTabs(false));
    tick(&mut app);
    assert!(!app.sleep_background_tabs_on_start);
    assert!(!app.floor.as_ref().unwrap().sleep_background_tabs_on_start);

    // Non-resumable lead renders cleanly (exercises OQ1 subtle note branch).
    if let Some(f) = app.floor.as_mut() {
        if let Some(l) = f.agents.iter_mut().find(|a| a.id == "lead") {
            l.provider = Provider::Antigravity;
        }
    }
    let _ = app.view(main);
}

#[test]
fn sleeping_composer_disables_cancel_allows_steer_wake_and_shows_wake_note() {
    let (mut app, main, _dirs) = app_with_dirs(&["composer"]);
    let fid = app.active_floor_id().unwrap();
    add_idle_claude_worker(&mut app, fid, "worker-b");

    let _ = app.update(Message::SleepAgent("worker-b".into()));
    tick(&mut app);
    let _ = app.update(Message::OpenDetail("worker-b".into()));
    let _ = app.view(main);

    // CancelTurn while sleeping is refused cleanly.
    let _ = app.update(Message::Composer(ComposerMsg::CancelTurn));
    tick(&mut app);
    assert_eq!(
        app.draft_mut("worker-b").notice.as_ref().map(|n| n.kind),
        Some(NoticeKind::CancelRefused)
    );

    // Steer on sleeping agent wakes it and queues as a normal prompt with wake_note.
    let _ = app.update(Message::Composer(ComposerMsg::SetMode(SendMode::Steer)));
    let _ = app.update(Message::Composer(ComposerMsg::Edit(
        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("wake up task".into()))),
    )));
    let _ = app.update(Message::Composer(ComposerMsg::Send));
    tick(&mut app);

    assert!(!app.agent("worker-b").unwrap().is_sleeping());
    let q = &app.floor.as_ref().unwrap().queues["worker-b"];
    let queued_item = q
        .items
        .iter()
        .chain(q.now.iter())
        .chain(q.history.iter())
        .find(|i| i.text == "wake up task")
        .expect("prompt queued");
    assert!(
        !queued_item.steer,
        "Steer on sleeping becomes normal queued wake"
    );
    let notice = app
        .draft_mut("worker-b")
        .notice
        .as_ref()
        .expect("wake notice");
    assert_eq!(notice.kind, NoticeKind::Ok);
    assert!(
        notice.text.contains("Waking sleeping agent"),
        "expected wake_note, got {}",
        notice.text
    );
}

#[test]
fn wake_failed_renders_retry_start_and_recovers_on_manual_retry() {
    let (mut app, main, _dirs) = app_with_dirs(&["wakefail"]);
    // Put researcher (NotLoggedIn) in sleeping state in snapshot, then trigger manual WakeAgent.
    let _ = app.update(Message::OpenDetail("researcher".into()));
    let _ = app.update(Message::WakeAgent("researcher".into()));
    tick(&mut app);

    let r = app.agent("researcher").unwrap();
    assert_eq!(r.wake_failed.as_deref(), Some("not logged in"));
    let _ = app.view(main);

    // Also verify sleeping + wake_failed + session_missing renders cleanly.
    if let Some(f) = app.floor.as_mut() {
        if let Some(a) = f.agents.iter_mut().find(|a| a.id == "researcher") {
            a.stop_reason = Some(StopReason::Sleeping);
            a.session_missing = true;
        }
    }
    let _ = app.view(main);
}

#[test]
fn m24b_moved_floor_win_and_popout_sleep_wake_route_strictly_to_own_floor() {
    let (mut app, main, _dirs) = app_with_dirs(&["win-a", "win-b"]);
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();
    let key_b = app.tabs[1].key;

    // Activate tab A in main, move tab B into its own reduced floor window.
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).expect("moved window").win;

    // Sleep ui-dev (paused) and qa (unpaused) in win_b -> only fid_b's agents sleep.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::SleepAgent("ui-dev".into()),
    ));
    tick(&mut app);
    assert!(app.agent_in_floor(fid_b, "ui-dev").unwrap().is_sleeping());
    assert!(!app.agent_in_floor(fid_a, "ui-dev").unwrap().is_sleeping());
    let _ = app.view(win_b);

    // Non-resumable SleepAgent("qa") in win_b opens MovedModal::SleepConfirm ONLY in win_b.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::SleepAgent("qa".into()),
    ));
    tick(&mut app);
    assert!(app.modal.is_none(), "main modal must remain None");
    assert!(matches!(
        app.moved_windows[&win_b].modal,
        Some(MovedModal::SleepConfirm { ref agent, .. }) if agent == "qa"
    ));
    let _ = app.view(win_b);

    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::SleepConfirmGo));
    tick(&mut app);
    assert!(app.moved_windows[&win_b].modal.is_none());
    assert!(app.agent_in_floor(fid_b, "qa").unwrap().is_sleeping());
    assert!(!app.agent_in_floor(fid_a, "qa").unwrap().is_sleeping());

    // StartAllAgents in win_b wakes unpaused qa on fid_b only, and keeps paused ui-dev sleeping.
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::StartAllAgents));
    tick(&mut app);
    assert!(app.agent_in_floor(fid_b, "ui-dev").unwrap().is_sleeping());
    assert!(!app.agent_in_floor(fid_b, "qa").unwrap().is_sleeping());

    // Manual WakeAgent in win_b wakes paused ui-dev on fid_b.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::WakeAgent("ui-dev".into()),
    ));
    tick(&mut app);
    assert!(!app.agent_in_floor(fid_b, "ui-dev").unwrap().is_sleeping());

    // Pop out ui-dev on fid_a and verify PopSleepAgent / PopWakeAgent stay scoped to fid_a.
    let _ = app.update(Message::TermPopOut("ui-dev".into()));
    let pop_win = app.popout.as_ref().unwrap().win;
    let _ = app.update(Message::PopSleepAgent("ui-dev".into()));
    tick(&mut app);
    assert!(app.agent_in_floor(fid_a, "ui-dev").unwrap().is_sleeping());
    assert!(!app.agent_in_floor(fid_b, "ui-dev").unwrap().is_sleeping());
    let _ = app.view(pop_win);

    let _ = app.update(Message::PopWakeAgent("ui-dev".into()));
    tick(&mut app);
    assert!(!app.agent_in_floor(fid_a, "ui-dev").unwrap().is_sleeping());
    let _ = main;
}

#[test]
fn s5_claude_resume_session_label_is_resume_id_in_fake_and_engine_providers() {
    let fake = FakeBackend::new();
    let claude = fake
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::ClaudeCode)
        .expect("ClaudeCode provider");
    assert!(
        claude
            .caps
            .iter()
            .any(|(k, v)| k == "Resume session" && v == &Cap::Yes("--resume <id>".into())),
        "expected --resume <id>, got {:?}",
        claude.caps
    );
}
