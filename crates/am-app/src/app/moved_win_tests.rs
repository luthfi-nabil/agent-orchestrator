//! M24b Step 2 (`M24b-F03`..`M24b-F05`) automated multi-window & isolation tests
//! covering all 13 scenarios from `plan-m24b.md` §9.2 (`M24b.1`–`M24b.8`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::text_editor;
use iced::window::Id;

use super::*;
use crate::appcapture::AppWin;
use crate::composer::{ComposerMsg, ComposerOrigin};
use crate::fake::FakeBackend;
use crate::media::{MediaCmd, MediaEvent, MediaMsg, ModelState, RecInfo};
use crate::moved_win::{
    FloorWinMsg, MovedModal, OpenInMainTarget, MOVED_DEFAULT_H, MOVED_DEFAULT_W, MOVED_MIN_W,
};
use crate::shortcuts::Shortcut;
use crate::term::{Cell, TermSnapshot};
use crate::voice::{Note, Stage, Via, VoiceEvent, VoiceMsg, VoiceTarget};

fn mk_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "am-m24b-fe2-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn snap_with_text(text: &str) -> TermSnapshot {
    let row: Vec<Cell> = text.chars().map(Cell::plain).collect();
    TermSnapshot {
        screen_rows: 1,
        lines: vec![row],
        ..Default::default()
    }
}

fn snap_text(s: &TermSnapshot) -> String {
    s.lines
        .first()
        .map(|r| r.iter().map(|c| c.ch).collect())
        .unwrap_or_default()
}

fn app_with_dirs(tags: &[&str]) -> (App, Id, Vec<PathBuf>) {
    let dirs: Vec<PathBuf> = tags.iter().map(|t| mk_dir(t)).collect();
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    let main = Id::unique();
    app.main_win = Some(main);
    app.win_save = false;
    for d in &dirs {
        app.open_path(d.clone());
    }
    for _ in 0..4 {
        let _ = app.update(Message::Tick);
    }
    (app, main, dirs)
}

fn cleanup_dirs(dirs: &[PathBuf]) {
    for d in dirs {
        let _ = std::fs::remove_dir_all(d);
    }
}

fn seed_voice_ready(app: &mut App) {
    app.media.data.available = true;
    let mut dm = crate::fake_media::DemoMedia::seed("voice");
    for e in dm.handle(1, &MediaCmd::Read) {
        app.apply_media(e);
    }
    let name = app.media.data.settings.model.clone();
    for m in &mut app.media.data.models {
        if m.name == name {
            m.state = ModelState::Have;
        }
    }
}

fn fake_mut(app: &mut App) -> &mut FakeBackend {
    app.backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
        .expect("FakeBackend")
}

#[test]
fn same_agent_id_lead_terminals_stay_isolated_across_two_floors() {
    let (mut app, _main, dirs) = app_with_dirs(&["iso-a", "iso-b", "iso-c"]);
    let key_b = app.tabs[1].key;
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();

    // Move tab B to its own window; activate tab A in main.
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).expect("moved window").win;
    assert!(app.is_floor_visible(fid_a));
    assert!(app.is_floor_visible(fid_b));

    // Both floors stream `"lead"` terminal snapshots simultaneously.
    app.terms
        .insert((fid_a, "lead".into()), snap_with_text("MAIN_LEAD_A"));
    app.terms
        .insert((fid_b, "lead".into()), snap_with_text("MOVED_LEAD_B"));

    // Switching main window between tab A and tab C does NOT wipe moved window B's `"lead"`.
    app.activate(2);
    assert_eq!(
        snap_text(app.term_snapshot(fid_b, "lead").unwrap()),
        "MOVED_LEAD_B"
    );
    assert_eq!(
        snap_text(app.term_snapshot(fid_a, "lead").unwrap()),
        "MAIN_LEAD_A"
    );
    let _ = app.view(win_b);

    // Closing moved folder B prunes ONLY `fid_b` snapshots, preserving `fid_a`.
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::CloseTabConfirmed));
    assert!(app.term_snapshot(fid_b, "lead").is_none());
    assert_eq!(
        snap_text(app.term_snapshot(fid_a, "lead").unwrap()),
        "MAIN_LEAD_A"
    );
    cleanup_dirs(&dirs);
}

#[test]
fn key_shortcut_and_composer_in_window_b_never_reach_window_a() {
    let (mut app, main, dirs) = app_with_dirs(&["key-a", "key-b"]);
    let key_a = app.tabs[0].key;
    let key_b = app.tabs[1].key;
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;
    assert_eq!(app.active, 0);

    // Main-only shortcuts dispatched from win_b are ignored in main.
    let _ = app.update(Message::WindowCycleTab(win_b, true));
    let _ = app.update(Message::WindowOpenFolderShortcut(win_b));
    let _ = app.update(Message::WindowReopenLast(win_b));
    let _ = app.update(Message::WindowShortcut(
        win_b,
        Shortcut::Screen(Screen::Board),
    ));
    let _ = app.update(Message::WindowShortcut(win_b, Shortcut::Sheet));
    assert_eq!(app.screen, Screen::Agents);
    assert!(app.modal.is_none());
    assert_eq!(app.active, 0);

    // Terminal input, paste, find, and composer edit in win_b stay in win_b / (key_b, "lead").
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::TermFocus(true)));
    assert!(app.moved_windows[&win_b].term_focused);
    assert!(!app.term_focused);

    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::TermKey(b"echo hi\n".to_vec()),
    ));
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::TermPasteText(Some("pasted".into())),
    ));
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::TermFindOpen));
    assert!(app.moved_windows[&win_b].term_find.open);
    assert!(!app.term_find.open);

    // Esc in win_b closes win_b's find bar, never main's modal/drawer.
    app.modal = Some(Modal::Shortcuts);
    let _ = app.update(Message::WindowEscape(win_b));
    assert!(!app.moved_windows[&win_b].term_find.open);
    assert!(matches!(app.modal, Some(Modal::Shortcuts)));
    app.modal = None;

    // Composer edit & Send in win_b only modify (key_b, "lead") and send to fid_b.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Composer(
            "lead".into(),
            ComposerMsg::Edit(text_editor::Action::Edit(text_editor::Edit::Paste(
                Arc::new("prompt for B".into()),
            ))),
        ),
    ));
    assert_eq!(
        app.draft_mut_in(key_b, "lead").text_trimmed(),
        "prompt for B"
    );
    assert!(app.draft_mut_in(key_a, "lead").text_trimmed().is_empty());

    let _ = app.update(Message::ComposerIn(
        ComposerOrigin::Moved {
            win: win_b,
            tab_key: key_b,
            floor: fid_b,
        },
        "lead".into(),
        ComposerMsg::Send,
    ));
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    assert!(app.draft_mut_in(key_a, "lead").text_trimmed().is_empty());
    let has_in = |floor: FloorId, needle: &str| {
        app.floor_snapshot_by_id(floor)
            .and_then(|f| f.queues.get("lead"))
            .is_some_and(|q| {
                q.items
                    .iter()
                    .chain(q.now.iter())
                    .chain(q.history.iter())
                    .any(|i| i.text == needle)
            })
    };
    assert!(
        has_in(fid_b, "prompt for B"),
        "expected prompt for B in fid_b lead queue"
    );
    assert!(
        !has_in(fid_a, "prompt for B"),
        "fid_a lead queue must never receive prompt for B"
    );
    let _ = main;
    cleanup_dirs(&dirs);
}

#[test]
fn file_drop_and_hover_in_window_b_never_touch_window_a() {
    let (mut app, main, dirs) = app_with_dirs(&["drop-a", "drop-b"]);
    let key_a = app.tabs[0].key;
    let key_b = app.tabs[1].key;
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;

    let f = dirs[1].join("spec.txt");
    std::fs::write(&f, b"hello").unwrap();

    // Hovering over Window B highlights ONLY Window B.
    let _ = app.update(Message::WindowFileDragOver(win_b, true));
    assert!(app.composer.drag_in(Some(win_b)));
    assert!(!app.composer.drag_in(Some(main)));

    // Dropping on Window B attaches ONLY to Window B's selected agent draft.
    let _ = app.update(Message::WindowFileDropped(win_b, f.clone()));
    assert!(!app.composer.drag_in(Some(win_b)));
    assert_eq!(app.draft_mut_in(key_b, "lead").chips.len(), 1);
    assert!(app.draft_mut_in(key_a, "lead").chips.is_empty());

    // Hover/drop on Usage and Overlay windows are ignored.
    let usage = Id::unique();
    let overlay = Id::unique();
    app.usage_win = Some(usage);
    app.overlay.win = Some(overlay);
    let _ = app.update(Message::WindowFileDragOver(usage, true));
    let _ = app.update(Message::WindowFileDragOver(overlay, true));
    assert!(!app.composer.drag_in(Some(usage)));
    assert!(!app.composer.drag_in(Some(overlay)));
    let _ = app.update(Message::WindowFileDropped(usage, f.clone()));
    let _ = app.update(Message::WindowFileDropped(overlay, f));
    assert!(app.draft_mut_in(key_a, "lead").chips.is_empty());
    assert_eq!(app.draft_mut_in(key_b, "lead").chips.len(), 1);

    cleanup_dirs(&dirs);
}

#[test]
fn voice_dictation_in_window_b_lands_in_window_b_not_window_a() {
    let (mut app, main, dirs) = app_with_dirs(&["voice-a", "voice-b"]);
    seed_voice_ready(&mut app);
    let key_a = app.tabs[0].key;
    let key_b = app.tabs[1].key;
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    app.selected = Some("lead".into());
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;

    let space = Key::Named(Named::Space);
    let mods = Modifiers::CTRL | Modifiers::ALT;
    let _ = app.update(Message::Media(MediaMsg::RawKey {
        win: Some(win_b),
        key: space.clone(),
        modifiers: mods,
    }));
    assert!(matches!(
        &app.voice.stage,
        Stage::Held {
            target: VoiceTarget { win: Some(w), tab_key, floor, key },
            via: Via::Shortcut,
            ..
        } if *w == win_b && *tab_key == key_b && *floor == fid_b && key == "lead"
    ));

    // Unfocusing main window does NOT stop Window B's recording!
    let _ = app.update(Message::WindowFocusIn(main, false));
    assert!(matches!(app.voice.stage, Stage::Held { .. }));

    if let Stage::Held { since, .. } = &mut app.voice.stage {
        *since = Instant::now() - Duration::from_millis(800);
    }
    let _ = app.update(Message::Voice(VoiceMsg::KeyUp {
        win: Some(win_b),
        key: space,
        modifiers: mods,
    }));
    assert!(matches!(app.voice.stage, Stage::Busy { .. }));

    let audio = dirs[1].join("voice-b.wav");
    std::fs::write(&audio, b"RIFF").unwrap();
    app.apply_voice(VoiceEvent::Text {
        target: "lead".into(),
        text: "dictated into window B".into(),
        audio,
        size: 4,
        seconds: 2,
        langs: "en".into(),
    });
    assert_eq!(
        app.draft_mut_in(key_b, "lead").text_trimmed(),
        "dictated into window B"
    );
    assert!(app.draft_mut_in(key_a, "lead").text_trimmed().is_empty());
    assert!(matches!(
        app.voice.notes.get(&(key_b, "lead".into())),
        Some(Note::Added { secs: 2, .. })
    ));
    assert!(!app.voice.notes.contains_key(&(key_a, "lead".into())));

    // Also verify MouseDown mic button on Window B targets Window B.
    let _ = app.update(Message::Voice(VoiceMsg::MouseDown(VoiceTarget {
        win: Some(win_b),
        tab_key: key_b,
        floor: fid_b,
        key: "lead".into(),
    })));
    assert!(matches!(
        &app.voice.stage,
        Stage::Held { target: VoiceTarget { win: Some(w), tab_key, .. }, .. }
            if *w == win_b && *tab_key == key_b
    ));
    let _ = app.update(Message::WindowEscape(win_b));
    assert!(app.voice.stage.is_idle());

    cleanup_dirs(&dirs);
}

#[test]
fn move_to_new_window_disabled_and_refused_on_only_main_tab_plus_copy_and_guarded_explorer() {
    let (mut app, _main, dirs) = app_with_dirs(&["only-one", "second"]);
    let key1 = app.tabs[0].key;
    let key2 = app.tabs[1].key;

    // Move tab 2 out so only 1 tab remains visible in main.
    let _ = app.update(Message::MoveTabToWindow(key2));
    assert_eq!(app.main_visible_tab_count(), 1);

    // Attempting to move the last remaining main tab is refused.
    let _ = app.update(Message::MoveTabToWindow(key1));
    assert_eq!(app.moved_windows.len(), 1);
    assert!(!app.is_tab_moved(key1));
    let _ = screens::tabs::menu_layer(&app, TabMenu::Tab(key1));

    // Copy path + guarded Show in Explorer (zero explorer.exe spawned in cfg!(test)).
    let _ = app.update(Message::TabCopyPath(key1));
    assert_eq!(
        app.last_copied_path.as_deref(),
        Some(dirs[0].display().to_string().as_str())
    );
    app.error = None;
    let _ = app.update(Message::TabShowInExplorer(key1));
    assert!(app.error.is_none());

    cleanup_dirs(&dirs);
}

#[test]
fn moving_active_tab_switches_main_to_neighbour_and_moving_bg_tab_uses_start_floor() {
    let (mut app, _main, dirs) = app_with_dirs(&["act-0", "act-1", "act-2"]);
    let key0 = app.tabs[0].key;
    let key1 = app.tabs[1].key;
    let key2 = app.tabs[2].key;
    let fid0 = app.tabs[0].id.unwrap();
    let fid2 = app.tabs[2].id.unwrap();

    // Activate tab 0, clear tracking, then move active tab 0 -> main switches to neighbour (tab 1)
    // and activates tab 1 via `activate_floor`.
    app.activate(0);
    fake_mut(&mut app).activated_floors.clear();
    fake_mut(&mut app).started_floors.clear();
    let _ = app.update(Message::MoveTabToWindow(key0));
    assert!(app.is_tab_moved(key0));
    assert_eq!(app.active, 1);
    let fid1 = app.tabs[1].id.unwrap();
    assert_eq!(fake_mut(&mut app).activated_floors, vec![fid1]);
    assert!(fake_mut(&mut app).started_floors.is_empty());

    // Moving background tab 2 uses `start_floor(fid2)` without calling `activate_floor`.
    fake_mut(&mut app).activated_floors.clear();
    fake_mut(&mut app).started_floors.clear();
    let _ = app.update(Message::MoveTabToWindow(key2));
    assert!(app.is_tab_moved(key2));
    assert_eq!(app.active, 1);
    assert_eq!(fake_mut(&mut app).started_floors, vec![fid2]);
    assert!(fake_mut(&mut app).activated_floors.is_empty());
    let _ = (key1, fid0);

    cleanup_dirs(&dirs);
}

#[test]
fn rejoin_preserves_exact_original_tab_order_and_keeps_agents_running() {
    let (mut app, _main, dirs) = app_with_dirs(&["t0", "t1", "t2", "t3"]);
    let keys: Vec<TabKey> = app.tabs.iter().map(|t| t.key).collect();
    app.activate(0);

    // Move slot #1 and slot #3 out.
    let _ = app.update(Message::MoveTabToWindow(keys[1]));
    let _ = app.update(Message::MoveTabToWindow(keys[3]));
    assert_eq!(app.tabs.len(), 4);
    assert_eq!(app.main_visible_tab_count(), 2);

    let win1 = app.moved_win_of_tab(keys[1]).unwrap().win;
    let win3 = app.moved_win_of_tab(keys[3]).unwrap().win;

    // Select a different agent in win1 to verify selection preservation on rejoin.
    let second_agent = app.tabs[1].snap.as_ref().unwrap().agents[1].id.clone();
    let _ = app.update(Message::FloorWin(
        win1,
        FloorWinMsg::SelectAgent(second_agent.clone()),
    ));

    // Close moved window #1 via CloseRequested -> rejoins at exact index 1 with 2 s highlight.
    let _ = app.update(Message::CloseRequested(win1));
    assert!(!app.is_tab_moved(keys[1]));
    assert_eq!(app.active, 1);
    assert_eq!(app.tabs.iter().map(|t| t.key).collect::<Vec<_>>(), keys);
    assert!(app.is_rejoin_highlighted(keys[1]));
    assert_eq!(app.selected.as_deref(), Some(second_agent.as_str()));
    assert!(app.closed.is_empty(), "zero close_floor on rejoin");

    // Highlight expires on tick once deadline passes.
    app.rejoin_highlight = Some((keys[1], Instant::now() - Duration::from_secs(1)));
    let _ = app.update(Message::Tick);
    assert!(!app.is_rejoin_highlighted(keys[1]));

    // Close moved window #3 via MoveBack -> rejoins at exact index 3.
    let _ = app.update(Message::FloorWin(win3, FloorWinMsg::MoveBack));
    assert!(!app.is_tab_moved(keys[3]));
    assert_eq!(app.active, 3);
    assert_eq!(app.tabs.iter().map(|t| t.key).collect::<Vec<_>>(), keys);
    assert!(app.closed.is_empty());

    // Ctrl+Tab skips moved tabs when one is moved out.
    let _ = app.update(Message::MoveTabToWindow(keys[1]));
    app.activate(0);
    let _ = app.update(Message::CycleTab(true));
    assert_eq!(app.active, 2, "Ctrl+Tab must skip moved slot 1");

    cleanup_dirs(&dirs);
}

#[test]
fn ctrl_w_in_moved_window_confirms_and_closes_only_that_folder() {
    let (mut app, main, dirs) = app_with_dirs(&["cw-a", "cw-b"]);
    let key_b = app.tabs[1].key;
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;

    // Make an agent active in folder B so Ctrl+W asks inside win_b.
    if let Some(snap) = app.tabs[1].snap.as_mut() {
        snap.agents[0].state = AgentState::Active;
    }
    let _ = app.update(Message::WindowCloseTab(win_b));
    assert_eq!(app.moved_windows[&win_b].modal, Some(MovedModal::CloseTab));
    assert!(app.modal.is_none(), "main modal untouched");

    // Confirming closes only folder B.
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::CloseTabConfirmed));
    assert!(!app.moved_windows.contains_key(&win_b));
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.active, 0);
    assert_eq!(app.closed.len(), 1);

    // Recording variant: move a newly opened second tab, attach a recording to it, Ctrl+W asks CloseRecording.
    app.open_path(dirs[1].clone());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    let key_b2 = app.tabs[1].key;
    let fid_b2 = app.tabs[1].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b2));
    let win_b2 = app.moved_win_of_tab(key_b2).unwrap().win;

    let mut rec = RecInfo::new("cw-b", "Sync", 15);
    rec.floor = Some(fid_b2);
    app.apply_media(MediaEvent::Recording(Some(rec)));
    let _ = app.update(Message::WindowCloseTab(win_b2));
    assert_eq!(
        app.moved_windows[&win_b2].modal,
        Some(MovedModal::CloseRecording)
    );
    let _ = app.update(Message::FloorWin(win_b2, FloorWinMsg::CloseRecordingStop));
    assert!(!app.moved_windows.contains_key(&win_b2));
    assert_eq!(app.tabs.len(), 1);
    let _ = (fid_b, main);

    cleanup_dirs(&dirs);
}

#[test]
fn close_main_with_moved_windows_shows_one_quit_confirmation_and_recording_asks_first() {
    let (mut app, main, dirs) = app_with_dirs(&["q-a", "q-b", "q-c"]);
    let key_b = app.tabs[1].key;
    let key_c = app.tabs[2].key;
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let _ = app.update(Message::MoveTabToWindow(key_c));

    // Without recording: CloseRequested(main) opens Modal::QuitWithMoved once.
    let _ = app.update(Message::CloseRequested(main));
    assert!(matches!(app.modal, Some(Modal::QuitWithMoved)));
    let _ = screens::tabs::quit_with_moved_dialog(&app);

    // Cancel keeps everything open.
    let _ = app.update(Message::CloseModal);
    assert!(app.modal.is_none());
    assert_eq!(app.moved_windows.len(), 2);

    // Confirming QuitConfirmed clears modal cleanly.
    let _ = app.update(Message::CloseRequested(main));
    let _ = app.update(Message::QuitConfirmed);
    assert!(app.modal.is_none());

    // With active recording: CloseRequested(main) shows Modal::QuitRecording FIRST (M10-F03).
    let mut rec = RecInfo::new("q-b", "Design review", 42);
    rec.floor = app.tabs[1].id;
    app.apply_media(MediaEvent::Recording(Some(rec)));
    let _ = app.update(Message::CloseRequested(main));
    assert!(matches!(app.modal, Some(Modal::QuitRecording)));
    let _ = app.update(Message::Media(MediaMsg::QuitStop));
    assert!(app.media.ui.quit_after_stop);
    assert!(app.modal.is_none());

    cleanup_dirs(&dirs);
}

#[test]
fn open_in_main_rejoins_folder_screens_and_keeps_moved_for_providers_plus_go_to_recording() {
    let (mut app, _main, dirs) = app_with_dirs(&["oim-a", "oim-b"]);
    let key_b = app.tabs[1].key;
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;

    // Settings & Providers keeps the moved window open and opens Screen::Providers in main.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::OpenInMain(OpenInMainTarget::Screen(Screen::Providers)),
    ));
    assert!(app.moved_windows.contains_key(&win_b));
    assert_eq!(app.screen, Screen::Providers);

    // Folder-scoped screen (Board) rejoins the moved folder to main and opens Screen::Board.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::OpenInMain(OpenInMainTarget::Screen(Screen::Board)),
    ));
    assert!(!app.moved_windows.contains_key(&win_b));
    assert_eq!(app.active, 1);
    assert_eq!(app.screen, Screen::Board);

    // Move B out again, attach a recording to B, and trigger GoToRecording -> rejoins B & opens Meetings.
    app.screen = Screen::Agents;
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let mut rec = RecInfo::new("oim-b", "Standup", 18);
    rec.floor = app.tabs[1].id;
    app.apply_media(MediaEvent::Recording(Some(rec)));
    let _ = app.update(Message::Media(MediaMsg::GoToRecording));
    assert!(!app.is_tab_moved(key_b));
    assert_eq!(app.active, 1);
    assert_eq!(app.screen, Screen::Meetings);
    assert!(app.media.data.recording.is_some());

    cleanup_dirs(&dirs);
}

#[test]
fn popout_stays_open_for_moved_floor_routes_input_to_popout_floor_and_is_popped_is_floor_scoped() {
    let (mut app, _main, dirs) = app_with_dirs(&["pop-a", "pop-b"]);
    let key_b = app.tabs[1].key;
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;

    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::PopOut("lead".into())));
    let p = app.popout.as_ref().expect("popout opened").clone();
    assert_eq!(p.floor, fid_b);
    assert!(screens::popout::is_popped(&app, fid_b, "lead"));
    assert!(!screens::popout::is_popped(&app, fid_a, "lead"));

    // Tick keeps popout open because `fid_b` is visible in `moved_windows`.
    let _ = app.update(Message::Tick);
    assert!(app.popout.is_some());

    let _ = app.update(Message::PopResized {
        cols: 144,
        rows: 44,
    });
    assert_eq!(app.popout.as_ref().unwrap().grid, (144, 44));
    assert_eq!(app.moved_windows[&win_b].term_grid, (120, 32));
    let _ = app.update(Message::PopKey(b"pwd\n".to_vec()));
    let _ = app.update(Message::PopPasteText(Some("ls".into())));
    let _ = app.view(p.win);

    // Dock back closes popout cleanly.
    let _ = app.update(Message::TermDockBack);
    assert!(app.popout.is_none());

    cleanup_dirs(&dirs);
}

#[test]
fn app_capture_hides_moved_floor_windows_and_opens_hidden_during_realtime_recording() {
    let (mut app, _main, dirs) = app_with_dirs(&["cap-a", "cap-b"]);
    let key_b = app.tabs[1].key;
    app.activate(0);

    app.media.assist = crate::assist::AssistPanel::begin(true);
    app.media.data.recording = Some(RecInfo::new("cap-a", "Realtime", 20));
    app.media.data.settings.assist.hide_app_from_capture = true;
    assert!(app.app_capture_wanted());

    // Moving a tab while Realtime + hide_app_from_capture is active opens hidden (`shown == false`)
    // and syncs `app_capture.moved` immediately.
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;
    assert!(!app.moved_windows[&win_b].shown);
    assert!(app.app_capture.moved.contains_key(&win_b));
    assert_eq!(app.app_capture.moved[&win_b].applied, Some((None, true)));
    assert!(app.app_capture.moved[&win_b].hidden);

    // Receiving handle `0` (refused by Windows in tests) still shows the window (S12: never left
    // invisible) and surfaces refusal via `app_capture_refused()`.
    let _ = app.update(Message::AppHandle(AppWin::Moved(win_b), 0));
    assert!(app.moved_windows[&win_b].shown);
    assert_eq!(app.app_capture.moved[&win_b].applied, Some((Some(0), true)));
    assert!(app.app_capture_refused());

    // Rejoining removes the moved entry from `app_capture.moved`.
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::MoveBack));
    assert!(!app.app_capture.moved.contains_key(&win_b));
    assert!(!app.app_capture_refused());

    cleanup_dirs(&dirs);
}

#[test]
fn all_moved_window_states_draw_without_panic_at_wide_and_narrow_460px() {
    let (mut app, main, dirs) = app_with_dirs(&["draw-a", "draw-b", "draw-c"]);
    let key_b = app.tabs[1].key;
    let key_c = app.tabs[2].key;
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let _ = app.update(Message::MoveTabToWindow(key_c));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;
    let win_c = app.moved_win_of_tab(key_c).unwrap().win;

    assert_eq!(
        app.title(win_b),
        format!("{} — Agent Monitor", app.tabs[1].name)
    );
    assert!(!app.title(win_b).starts_with("Agent Monitor"));

    // Starting placeholder (`!ready`) on win_c.
    app.tabs[2].ready = false;
    let _ = app.view(win_c);

    // Wide (1040 px) + Narrow (460 px) + Workflow flag + Recording bar + Open-in-main menu + Modals.
    if let Some(snap) = app.tabs[1].snap.as_mut() {
        snap.workflow.has_any_file = false;
        snap.workflow.flagged = true;
    }
    let mut rec = RecInfo::new("draw-b", "Architecture sync", 125);
    rec.floor = Some(fid_b);
    app.apply_media(MediaEvent::Recording(Some(rec)));

    for mode in [Mode::Dark, Mode::Light] {
        app.mode = mode;
        app.t = Tokens::for_mode(mode);
        for width in [MOVED_DEFAULT_W, MOVED_MIN_W] {
            let _ = app.update(Message::WindowResizedIn(
                win_b,
                iced::Size::new(width, MOVED_DEFAULT_H),
            ));
            let _ = app.view(win_b);

            if let Some(mw) = app.moved_windows.get_mut(&win_b) {
                mw.open_in_main_open = true;
            }
            let _ = app.view(win_b);
            if let Some(mw) = app.moved_windows.get_mut(&win_b) {
                mw.open_in_main_open = false;
                mw.modal = Some(MovedModal::CloseTab);
            }
            let _ = app.view(win_b);
            if let Some(mw) = app.moved_windows.get_mut(&win_b) {
                mw.modal = Some(MovedModal::CloseRecording);
            }
            let _ = app.view(win_b);
            if let Some(mw) = app.moved_windows.get_mut(&win_b) {
                mw.modal = None;
            }
        }
        // Main window titlebar chip, TabMenu::Moved, TabMenu::More, Modal::QuitWithMoved, open_dialog.
        app.tab_menu = Some(TabMenu::Moved);
        let _ = app.view(main);
        app.tab_menu = Some(TabMenu::More);
        let _ = app.view(main);
        app.tab_menu = None;
        app.modal = Some(Modal::QuitWithMoved);
        let _ = app.view(main);
        app.modal = Some(Modal::OpenFolder(String::new()));
        let _ = app.view(main);
        app.modal = None;
    }

    cleanup_dirs(&dirs);
}

#[test]
fn closing_active_main_tab_with_moved_windows_activates_remaining_main_or_rejoins() {
    // Case 1: [A(active), B(moved), C(main)] -> closing A activates C, keeps B moved.
    let (mut app, _main, dirs) = app_with_dirs(&["cls-a", "cls-b", "cls-c"]);
    let key_a = app.tabs[0].key;
    let key_b = app.tabs[1].key;
    let fid_c = app.tabs[2].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    fake_mut(&mut app).activated_floors.clear();

    let _ = app.update(Message::CloseTabConfirmed(key_a));
    assert_eq!(app.tabs.len(), 2);
    assert!(app.is_tab_moved(key_b));
    assert_eq!(app.main_visible_tab_count(), 1);
    assert_eq!(app.active_floor_id(), Some(fid_c));
    assert_eq!(
        app.floor.as_ref().map(|f| f.folder_name.as_str()),
        Some(app.tabs[app.active].name.as_str())
    );
    assert_eq!(fake_mut(&mut app).activated_floors, vec![fid_c]);
    cleanup_dirs(&dirs);

    // Case 2: [A(active), B(moved)] -> closing A auto-rejoins B into Main.
    let (mut app, _main, dirs) = app_with_dirs(&["last-a", "last-b"]);
    let key_a = app.tabs[0].key;
    let key_b = app.tabs[1].key;
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::SelectAgent("api-dev".into()),
    ));
    fake_mut(&mut app).activated_floors.clear();

    let _ = app.update(Message::CloseTabConfirmed(key_a));
    assert!(app.moved_windows.is_empty());
    assert!(!app.app_capture.moved.contains_key(&win_b));
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.main_visible_tab_count(), 1);
    assert_eq!(app.active, 0);
    assert_eq!(app.active_floor_id(), Some(fid_b));
    assert_eq!(app.selected.as_deref(), Some("api-dev"));
    assert_eq!(
        app.floor.as_ref().map(|f| f.folder_name.as_str()),
        Some(app.tabs[0].name.as_str())
    );
    assert_eq!(fake_mut(&mut app).activated_floors, vec![fid_b]);

    // Defensive check: calling close_tab on a moved key delegates to close_moved_tab.
    let d3 = mk_dir("def-c");
    app.open_path(d3.clone());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    let key_c = app.tabs[1].key;
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_c));
    let win_c = app.moved_win_of_tab(key_c).unwrap().win;
    let _ = app.close_tab(key_c);
    assert!(!app.moved_windows.contains_key(&win_c));
    assert_eq!(app.tabs.len(), 1);
    cleanup_dirs(&dirs);
    cleanup_dirs(&[d3]);
}

#[test]
fn popout_composer_resize_drag_end_clears_drag() {
    let (mut app, _main, dirs) = app_with_dirs(&["drag-a", "drag-b"]);
    let key_b = app.tabs[1].key;
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;

    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::PopOut("lead".into())));
    let pop_win = app.popout.as_ref().expect("popout opened").win;

    let _ = app.update(Message::ComposerResizeStart);
    assert!(app.composer_drag.is_some());
    let _ = app.update(Message::ComposerResizeMove(120.0));
    let _ = app.update(Message::WindowDragEnd(pop_win));
    assert!(app.composer_drag.is_none());

    cleanup_dirs(&dirs);
}

#[test]
fn popout_escape_closes_popover_and_notice_actions_target_popout_floor_only() {
    let (mut app, _main, dirs) = app_with_dirs(&["popesc-a", "popesc-b"]);
    let key_a = app.tabs[0].key;
    let key_b = app.tabs[1].key;
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;

    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::PopOut("lead".into())));
    let pop_win = app.popout.as_ref().expect("popout opened").win;

    // WindowEscape(pop_win) closes (key_b, "lead") history popover without touching (key_a, "lead").
    app.draft_mut_in(key_a, "lead").history_open = true;
    app.draft_mut_in(key_b, "lead").history_open = true;
    let _ = app.update(Message::WindowEscape(pop_win));
    assert!(!app.draft_mut_in(key_b, "lead").history_open);
    assert!(app.draft_mut_in(key_a, "lead").history_open);

    // Put both floors' "lead" into paused + session_missing + paused queue; PopOut actions affect fid_b only.
    for fid in [fid_a, fid_b] {
        app.backend
            .send(fid, crate::bridge::EngineCommand::QueuePause("lead".into()));
    }
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    if let Some(a) = app
        .floor
        .as_mut()
        .and_then(|f| f.agents.iter_mut().find(|a| a.id == "lead"))
    {
        a.state = AgentState::Paused;
        a.session_missing = true;
    }
    if let Some(a) = app.tabs[1]
        .snap
        .as_mut()
        .and_then(|f| f.agents.iter_mut().find(|a| a.id == "lead"))
    {
        a.state = AgentState::Paused;
        a.session_missing = true;
    }
    let _ = app.view(pop_win);

    // Restart + StartFresh + QueuePauseToggle target fid_b only.
    let _ = app.update(Message::PopRestart("lead".into()));
    let _ = app.update(Message::PopStartFresh("lead".into()));
    let _ = app.update(Message::PopQueuePauseToggle("lead".into()));
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }

    let lead_a = app.agent_in_floor(fid_a, "lead").unwrap();
    let lead_b = app.agent_in_floor(fid_b, "lead").unwrap();
    assert_eq!(lead_b.state, AgentState::Idle);
    assert!(!lead_b.session_missing);
    assert!(!lead_b.queue.pause.is_paused());
    assert_eq!(lead_a.state, AgentState::Paused);
    assert!(lead_a.session_missing);
    assert!(lead_a.queue.pause.is_paused());

    // Restore also targets fid_b only.
    app.backend.send(
        fid_a,
        crate::bridge::EngineCommand::ArchiveAgent("lead".into()),
    );
    app.backend.send(
        fid_b,
        crate::bridge::EngineCommand::ArchiveAgent("lead".into()),
    );
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    let _ = app.update(Message::PopRestore("lead".into()));
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    assert_eq!(
        app.agent_in_floor(fid_b, "lead").unwrap().state,
        AgentState::Idle
    );
    assert_eq!(
        app.agent_in_floor(fid_a, "lead").unwrap().state,
        AgentState::Archived
    );

    cleanup_dirs(&dirs);
}

#[test]
fn open_in_main_detail_tab_memory_loads_memory_data() {
    let (mut app, _main, dirs) = app_with_dirs(&["mem-a", "mem-b"]);
    let key_b = app.tabs[1].key;
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;
    app.mem_ui.data.clear();

    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::OpenInMain(OpenInMainTarget::DetailTab {
            agent: "lead".into(),
            tab: DetailTab::Memory,
        }),
    ));
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    assert!(!app.moved_windows.contains_key(&win_b));
    assert_eq!(app.screen, Screen::Detail("lead".into()));
    assert_eq!(app.detail_tab, DetailTab::Memory);
    assert!(
        app.mem_ui.data.contains_key(&(fid_b, "lead".into())),
        "opening DetailTab::Memory from moved window must trigger ReadMemory"
    );

    cleanup_dirs(&dirs);
}

#[test]
fn rejoin_with_popped_out_agent_preserves_popout_grid_size() {
    let (mut app, _main, dirs) = app_with_dirs(&["s1-a", "s1-b"]);
    let key_b = app.tabs[1].key;
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);
    app.term_grid = (100, 28);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;

    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::PopOut("lead".into())));
    let _ = app.update(Message::PopResized {
        cols: 148,
        rows: 46,
    });
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }

    // Rejoin calls restore_view; popped-out agent's PTY grid must NOT be overwritten to app.term_grid.
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::MoveBack));
    for _ in 0..2 {
        let _ = app.update(Message::Tick);
    }
    assert_eq!(app.popout.as_ref().unwrap().grid, (148, 46));
    assert_eq!(app.term_snapshot(fid_b, "lead").unwrap().screen_rows, 46);

    cleanup_dirs(&dirs);
}

#[test]
fn moved_window_maximized_state_and_stale_app_handle_guard() {
    let (mut app, _main, dirs) = app_with_dirs(&["s2-a", "s2-b"]);
    let key_b = app.tabs[1].key;
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();
    app.activate(0);

    // S5: stale AppHandle(Moved(unknown)) returns early without inserting into app_capture.moved.
    let stale = Id::unique();
    let _ = app.update(Message::AppHandle(AppWin::Moved(stale), 9999));
    assert!(!app.app_capture.moved.contains_key(&stale));

    // S2: track maximized state & skip non-maximized w/h overwrite while maximized.
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).unwrap().win;
    let _ = app.update(Message::WindowResizedIn(
        win_b,
        iced::Size::new(900.0, 680.0),
    ));
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::Maximized(false)));
    assert_eq!(app.moved_windows[&win_b].place.w, 900.0);
    assert_eq!(app.moved_windows[&win_b].place.h, 680.0);

    // Maximizing saves pre-maximized normal_size and preserves it across maximized resize.
    let _ = app.update(Message::WindowResizedIn(
        win_b,
        iced::Size::new(1920.0, 1080.0),
    ));
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::Maximized(true)));
    assert!(app.moved_windows[&win_b].place.maximized);
    assert_eq!(app.moved_windows[&win_b].place.w, 900.0);
    assert_eq!(app.moved_windows[&win_b].place.h, 680.0);

    // Moving/resizing while maximized does not overwrite normal w/h/x/y.
    let _ = app.update(Message::WindowMovedIn(win_b, iced::Point::new(0.0, 0.0)));
    assert_eq!(app.moved_windows[&win_b].place.x, None);

    // Unmaximizing updates place.maximized and w/h.
    let _ = app.update(Message::WindowResizedIn(
        win_b,
        iced::Size::new(820.0, 600.0),
    ));
    let _ = app.update(Message::FloorWin(win_b, FloorWinMsg::Maximized(false)));
    assert!(!app.moved_windows[&win_b].place.maximized);
    assert_eq!(app.moved_windows[&win_b].place.w, 820.0);
    assert_eq!(app.moved_windows[&win_b].place.h, 600.0);

    // S3: restart_pending is keyed by (FloorId, String).
    app.restart_pending.insert((fid_a, "lead".into()));
    app.restart_pending.insert((fid_b, "lead".into()));
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Restart("lead".into()),
    ));
    assert!(!app.restart_pending.contains(&(fid_b, "lead".into())));
    assert!(app.restart_pending.contains(&(fid_a, "lead".into())));

    cleanup_dirs(&dirs);
}

/// M27 F6 (AMN-183): below its minimum width a moved window's list keeps the agent names pinned and
/// scrolls the rest sideways; each window has its own scroll state and widget ids.
#[test]
fn m27_fe3_moved_window_list_has_pinned_names_and_its_own_scroll_state() {
    use crate::agents_scroll::AgentsScrollMsg;
    let (mut app, _main, dirs) = app_with_dirs(&["pin-a", "pin-b", "pin-c"]);
    let (key_b, key_c) = (app.tabs[1].key, app.tabs[2].key);
    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let _ = app.update(Message::MoveTabToWindow(key_c));
    let win_b = app.moved_win_of_tab(key_b).expect("moved b").win;
    let win_c = app.moved_win_of_tab(key_c).expect("moved c").win;

    // The pinned layout builds for both widths, with the rows of that floor.
    for win in [win_b, win_c] {
        let mw = &app.moved_windows[&win];
        let floor = app.floor_snapshot_by_id(mw.floor).expect("floor snapshot");
        for narrow in [true, false] {
            let _ = crate::screens::floor_win::pinned_table(&app, mw, floor, narrow);
        }
    }

    // Own state: scrolling window B moves neither window C nor the main list.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::AgentsScroll(AgentsScrollMsg::Scrolled {
            win: win_b,
            x: 120.0,
            y: 30.0,
        }),
    ));
    let b = &app.moved_windows[&win_b].scroll;
    assert_eq!((b.x, b.y), (120.0, 30.0));
    let c = &app.moved_windows[&win_c].scroll;
    assert_eq!((c.x, c.y), (0.0, 0.0));
    assert_eq!((app.agents_scroll.x, app.agents_scroll.y), (0.0, 0.0));

    // The names pane (wheel over it) and the header pass their offset on to the same state.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::AgentsScroll(AgentsScrollMsg::Names { y: 60.0 }),
    ));
    assert_eq!(app.moved_windows[&win_b].scroll.y, 60.0);
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::AgentsScroll(AgentsScrollMsg::Header { x: 40.0 }),
    ));
    assert_eq!(app.moved_windows[&win_b].scroll.x, 40.0);
    let _ = app.update(Message::FloorWin(
        win_c,
        FloorWinMsg::AgentsScroll(AgentsScrollMsg::Hover(Some("lead".into()))),
    ));
    assert_eq!(
        app.moved_windows[&win_c].scroll.hover.as_deref(),
        Some("lead")
    );
    assert!(app.moved_windows[&win_b].scroll.hover.is_none());

    // Own widget ids per window, none shared with the main list.
    let ids = |w: iced::window::Id| {
        let s = &app.moved_windows[&w].scroll;
        [s.body(), s.names(), s.header()]
    };
    let main = [
        crate::agents_scroll::body_id(),
        crate::agents_scroll::names_id(),
        crate::agents_scroll::header_id(),
    ];
    for (i, id) in ids(win_b).iter().enumerate() {
        assert_ne!(id, &ids(win_c)[i]);
        assert_ne!(id, &main[i]);
    }
    cleanup_dirs(&dirs);
}
