//! M24b Step 1 (`M24b-F01` and `M24b-F02`) unit tests:
//! - `(FloorId, String)` terminal isolation across floors and tab switches
//! - `PopOut` floor scoping for `is_popped`, input/resize/paste/composer
//! - Window-tagged subscription & `VoiceTarget` / `(TabKey, String)` voice isolation
//! - `Backend::start_floor` and `FakeBackend::watched_extra`
//! - Main window title prefix `"Agent Monitor"`
//! - `TabMenu::Tab(TabKey)` (20-tab layout width, disabled single-tab Move, Copy/Explorer guard)

use std::path::PathBuf;
use std::sync::Arc;

use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::text_editor;
use iced::window::Id;

use super::*;
use crate::bridge::Backend;
use crate::composer::{ComposerMsg, ComposerOrigin};
use crate::fake::FakeBackend;
use crate::media::{MediaCmd, ModelState};
use crate::term::{Cell, TermSnapshot};
use crate::voice::{Note, Stage, Via, VoiceEvent, VoiceMsg, VoiceTarget};

fn mk_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "am-m24b-fe1-{tag}-{}-{}",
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

fn two_floor_app() -> (App, Id, PathBuf, PathBuf) {
    let d1 = mk_dir("alpha");
    let d2 = mk_dir("beta");
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    let main = Id::unique();
    app.main_win = Some(main);
    app.open_path(d1.clone());
    app.open_path(d2.clone());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    (app, main, d1, d2)
}

#[test]
fn same_agent_id_lead_terminals_stay_isolated_across_two_floors() {
    let (mut app, _main, d1, d2) = two_floor_app();
    let f1 = app.tabs[0].id.unwrap();
    let f2 = app.tabs[1].id.unwrap();
    assert_eq!(app.active, 1);

    // Pop out f1's `lead` so both f1 (via popout) and f2 (active) are visible.
    app.activate(0);
    let _ = app.update(Message::TermPopOut("lead".into()));
    let pop_win = app.popout.as_ref().unwrap().win;
    assert_eq!(app.popout.as_ref().unwrap().floor, f1);

    // Insert distinct terminal snapshots for `(f1, "lead")` and `(f2, "lead")`.
    app.terms
        .insert((f1, "lead".into()), snap_with_text("FLOOR_ONE"));
    app.terms
        .insert((f2, "lead".into()), snap_with_text("FLOOR_TWO"));

    assert_eq!(
        snap_text(app.term_snapshot(f1, "lead").unwrap()),
        "FLOOR_ONE"
    );
    assert_eq!(
        snap_text(app.term_snapshot(f2, "lead").unwrap()),
        "FLOOR_TWO"
    );

    // Switching tabs in main does NOT clear `f1` or `f2` snapshots.
    app.activate(1);
    assert_eq!(
        snap_text(app.term_snapshot(f1, "lead").unwrap()),
        "FLOOR_ONE"
    );
    assert_eq!(
        snap_text(app.term_snapshot(f2, "lead").unwrap()),
        "FLOOR_TWO"
    );
    let _ = app.view(pop_win);

    // Closing tab 0 (`f1`) prunes ONLY `f1`'s snapshots, keeping `f2`'s intact.
    let key0 = app.tabs[0].key;
    app.close_tab(key0);
    assert!(app.term_snapshot(f1, "lead").is_none());
    assert_eq!(
        snap_text(app.term_snapshot(f2, "lead").unwrap()),
        "FLOOR_TWO"
    );

    let _ = std::fs::remove_dir_all(&d1);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn popout_is_floor_scoped_and_routes_input_resize_paste_composer_to_popout_floor() {
    let (mut app, main, d1, d2) = two_floor_app();
    let f1 = app.tabs[0].id.unwrap();
    let f2 = app.tabs[1].id.unwrap();
    let tk1 = app.tabs[0].key;
    let tk2 = app.tabs[1].key;

    // Pop out `lead` from floor 1.
    app.activate(0);
    let _ = app.update(Message::TermPopOut("lead".into()));
    let pop_win = app.popout.as_ref().unwrap().win;

    assert!(screens::popout::is_popped(&app, f1, "lead"));
    assert!(!screens::popout::is_popped(&app, f2, "lead"));

    // Route PopResized and PopKey / PopPasteText strictly to `p.floor` (`f1`).
    let _ = app.update(Message::PopResized {
        cols: 132,
        rows: 40,
    });
    assert_eq!(app.popout.as_ref().unwrap().grid, (132, 40));
    let _ = app.update(Message::PopKey(b"ls\n".to_vec()));
    let _ = app.update(Message::PopPasteText(Some("hello".into())));

    // Composer action and file drop in `pop_win` target `(tk1, "lead")` on `f1`, not `(tk2, "lead")`.
    let origin = ComposerOrigin::Popout {
        win: pop_win,
        tab_key: tk1,
        floor: f1,
    };
    let _ = app.update(Message::ComposerIn(
        origin,
        "lead".into(),
        ComposerMsg::Edit(text_editor::Action::Edit(text_editor::Edit::Paste(
            Arc::new("popout draft".into()),
        ))),
    ));
    let drop_file = d1.join("attached.txt");
    std::fs::write(&drop_file, b"ok").unwrap();
    let _ = app.update(Message::WindowFileDragOver(pop_win, true));
    assert!(app.composer.drag_in(Some(pop_win)));
    assert!(!app.composer.drag_in(Some(main)));
    let _ = app.update(Message::WindowFileDropped(pop_win, drop_file.clone()));
    assert!(!app.composer.drag_in(Some(pop_win)));

    assert_eq!(app.draft_mut_in(tk1, "lead").text_trimmed(), "popout draft");
    assert_eq!(app.draft_mut_in(tk1, "lead").chips.len(), 1);
    assert!(app.draft_mut_in(tk2, "lead").text_trimmed().is_empty());
    assert!(app.draft_mut_in(tk2, "lead").chips.is_empty());

    // Drag over usage/overlay windows is ignored.
    let usage = Id::unique();
    let overlay = Id::unique();
    app.usage_win = Some(usage);
    app.overlay.win = Some(overlay);
    let _ = app.update(Message::WindowFileDragOver(usage, true));
    let _ = app.update(Message::WindowFileDragOver(overlay, true));
    assert!(!app.composer.drag_in(Some(usage)));
    assert!(!app.composer.drag_in(Some(overlay)));
    let _ = app.update(Message::WindowFileDropped(usage, drop_file));
    assert!(app.draft_mut_in(tk2, "lead").chips.is_empty());

    let _ = std::fs::remove_dir_all(&d1);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn window_tagged_shortcuts_and_voice_target_never_cross_windows() {
    let (mut app, main, d1, d2) = two_floor_app();
    app.media.data.available = true;
    let mut dm = crate::fake_media::DemoMedia::seed("alpha");
    for e in dm.handle(1, &MediaCmd::Read) {
        app.apply_media(e);
    }
    let model_name = app.media.data.settings.model.clone();
    for m in &mut app.media.data.models {
        if m.name == model_name {
            m.state = ModelState::Have;
        }
    }

    let f1 = app.tabs[0].id.unwrap();
    let tk1 = app.tabs[0].key;
    let tk2 = app.tabs[1].key;
    app.activate(0);
    let _ = app.update(Message::TermPopOut("lead".into()));
    let pop_win = app.popout.as_ref().unwrap().win;

    // Non-main shortcuts (CycleTab, CloseTab, OpenFolderShortcut, Shortcut) are ignored.
    let active_before = app.active;
    let _ = app.update(Message::WindowCycleTab(pop_win, true));
    let _ = app.update(Message::WindowOpenFolderShortcut(pop_win));
    let _ = app.update(Message::WindowCloseTab(pop_win));
    let _ = app.update(Message::WindowShortcut(
        pop_win,
        crate::shortcuts::Shortcut::Sheet,
    ));
    assert_eq!(app.active, active_before);
    assert!(app.modal.is_none());

    // Start voice via KeyDown in `pop_win` targeting `(tk1, f1, "lead")`.
    let space = Key::Named(Named::Space);
    let mods = Modifiers::CTRL | Modifiers::ALT;
    let _ = app.update(Message::Media(crate::media::MediaMsg::RawKey {
        win: Some(pop_win),
        key: space.clone(),
        modifiers: mods,
    }));
    assert!(matches!(
        &app.voice.stage,
        Stage::Held {
            target: VoiceTarget { win: Some(w), tab_key, floor, key },
            via: Via::Shortcut,
            ..
        } if *w == pop_win && *tab_key == tk1 && *floor == f1 && key == "lead"
    ));

    // Unfocusing `main` or KeyUp from `main` must NOT stop `pop_win`'s voice hold!
    let _ = app.update(Message::WindowFocusIn(main, false));
    let _ = app.update(Message::Voice(VoiceMsg::KeyUp {
        win: Some(main),
        key: space.clone(),
        modifiers: mods,
    }));
    assert!(matches!(app.voice.stage, Stage::Held { .. }));

    // Age hold > 300 ms and release in `pop_win` -> Busy, then VoiceEvent::Text lands in `(tk1, "lead")`.
    if let Stage::Held { since, .. } = &mut app.voice.stage {
        *since = std::time::Instant::now() - std::time::Duration::from_millis(800);
    }
    let _ = app.update(Message::Voice(VoiceMsg::KeyUp {
        win: Some(pop_win),
        key: space,
        modifiers: mods,
    }));
    assert!(matches!(app.voice.stage, Stage::Busy { .. }));

    let audio = d1.join("voice-test.wav");
    std::fs::write(&audio, b"RIFF").unwrap();
    app.apply_voice(VoiceEvent::Text {
        target: "lead".into(),
        text: "dictated in popout".into(),
        audio,
        size: 4,
        seconds: 2,
        langs: "en".into(),
    });
    assert_eq!(
        app.draft_mut_in(tk1, "lead").text_trimmed(),
        "dictated in popout"
    );
    assert!(app.draft_mut_in(tk2, "lead").text_trimmed().is_empty());
    assert!(matches!(
        app.voice.notes.get(&(tk1, "lead".into())),
        Some(Note::Added { secs: 2, .. })
    ));
    assert!(!app.voice.notes.contains_key(&(tk2, "lead".into())));

    let _ = std::fs::remove_dir_all(&d1);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn backend_start_floor_and_watched_extra_work_independently_of_activate() {
    let d1 = mk_dir("bg1");
    let d2 = mk_dir("bg2");
    let mut fake = FakeBackend::new();
    let f1 = fake.open_floor(d1.clone()).unwrap();
    let f2 = fake.open_floor(d2.clone()).unwrap();
    fake.activate_floor(f1);
    fake.start_floor(f2);
    assert_eq!(fake.activated_floors, vec![f1]);
    assert_eq!(fake.started_floors, vec![f2]);

    // Watching an extra agent streams its terminal snapshots too.
    fake.watch_terminal_extra(f2, Some("api-dev".into()));
    let evs = fake.poll();
    assert!(evs.iter().any(|e| matches!(
        e,
        EngineEvent::Terminal { floor, agent, .. } if *floor == f2 && agent == "api-dev"
    )));

    let _ = std::fs::remove_dir_all(&d1);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn main_window_title_starts_with_agent_monitor_and_secondary_windows_do_not() {
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    let main = Id::unique();
    app.main_win = Some(main);
    let empty_title = app.title(main);
    assert!(
        empty_title.starts_with("Agent Monitor"),
        "expected prefix on empty main title: {empty_title}"
    );

    let d1 = mk_dir("proj");
    app.open_path(d1.clone());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    let with_tab = app.title(main);
    assert!(
        with_tab.starts_with("Agent Monitor"),
        "expected prefix on main title with tab: {with_tab}"
    );
    assert!(with_tab.contains(&app.tabs[app.active].name));

    let agent = app.floor.as_ref().unwrap().agents[0].id.clone();
    let _ = app.update(Message::TermPopOut(agent));
    let pop = app.popout.as_ref().unwrap().win;
    assert!(!app.title(pop).starts_with("Agent Monitor"));

    let usage = Id::unique();
    app.usage_win = Some(usage);
    assert!(!app.title(usage).starts_with("Agent Monitor"));

    let overlay = Id::unique();
    app.overlay.win = Some(overlay);
    assert!(!app.title(overlay).starts_with("Agent Monitor"));

    let _ = std::fs::remove_dir_all(&d1);
}

#[test]
fn per_tab_menu_handles_20_tabs_single_tab_disable_copy_and_guarded_explorer() {
    let d1 = mk_dir("single");
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    app.open_path(d1.clone());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    let key1 = app.tabs[0].key;
    assert_eq!(app.main_visible_tab_count(), 1);

    // Open per-tab menu and verify single-tab MoveTabToWindow is a safe no-op.
    let _ = app.update(Message::TabMenu(Some(TabMenu::Tab(key1))));
    assert_eq!(app.tab_menu, Some(TabMenu::Tab(key1)));
    let _ = screens::tabs::menu_layer(&app, TabMenu::Tab(key1));
    let _ = app.update(Message::MoveTabToWindow(key1));
    assert!(app.tab_menu.is_none());
    assert_eq!(app.main_visible_tab_count(), 1);

    // Copy folder path sets `last_copied_path` cleanly.
    let _ = app.update(Message::TabCopyPath(key1));
    assert_eq!(
        app.last_copied_path.as_deref(),
        Some(d1.display().to_string().as_str())
    );

    // Show in Explorer validates existing path without spawning explorer.exe (M24-HF1 guard).
    app.error = None;
    let _ = app.update(Message::TabShowInExplorer(key1));
    assert!(app.error.is_none(), "unexpected error: {:?}", app.error);

    // When the folder does not exist, Show in Explorer reports the missing path via app.error.
    std::fs::remove_dir_all(&d1).unwrap();
    let _ = app.update(Message::TabShowInExplorer(key1));
    assert!(
        app.error
            .as_deref()
            .is_some_and(|e| e.contains("does not exist")),
        "expected missing-folder error, got {:?}",
        app.error
    );

    // 20 tabs with working + workflow flag + combined notifications + `⋯` + `✕` render without panic.
    app.tabs = (0..MAX_TABS)
        .map(|i| {
            let mut t = Tab::new(
                (i + 10) as TabKey,
                PathBuf::from(format!("very-long-workspace-folder-{i}")),
            );
            t.id = Some((i + 10) as FloorId);
            t.ready = true;
            t.working_now = true;
            t
        })
        .collect();
    app.active = 0;
    assert_eq!(app.main_visible_tab_count(), MAX_TABS);
    let _ = screens::tabs::bar(&app);
    let _ = screens::tabs::menu_layer(&app, TabMenu::Tab(10));
}
