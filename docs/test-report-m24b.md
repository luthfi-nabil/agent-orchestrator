# Test report M24b (Folder in Its Own Window), 2026-12-20, card AMN-99

Tester: `m24b-test`. Build dir: `D:\Koding\AgentMonitor\app\target-m24b-test` (deleted on completion).
No product or test files were modified.

## Result: PASS

All static and boundary checks (`fmt`, workspace and `--no-default-features` clippy, `screens/floor_win.rs` boundary, `explorer.exe` test/demo guards), all automated test suites (`am-core`, `am-engine` `--lib`, `floors`, `engine_flow`, and `am-app --bins`), all `M24b.1a`..`M24b.8a` test assertion audits, the `AM_DEMO=1` live daemon startup smoke check, and hygiene checks (`%TEMP%\.agentmonitor` absent, `explorer.exe` PIDs unchanged, `target-m24b-test` removed) passed.

> [!NOTE]
> Interactive desktop GUI click-through / OS drag-resize / multi-monitor screenshot checks (`M24b-T02` interactive items) are marked **Manual / Not Run** to avoid stealing focus or cursor control from the active user session; all non-destructive startup behavior and UI/isolation/layout logic were verified via the live `AM_DEMO=1` daemon startup check plus unit and `FakeBackend` integration suites.

---

## 1. Static & Boundary Checks

Commands ran in `D:\Koding\AgentMonitor\app` with `PATH` prepended with `C:\msys64\mingw64\bin` and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m24b-test`:

| Check | Command / Inspection | Verdict | Notes |
|---|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **PASS** | Exited 0 |
| Workspace lints | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| Engine `--no-default-features` lints | `cargo clippy -p am-engine --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| App `--no-default-features` lints | `cargo clippy -p am-app --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| `screens/floor_win.rs` boundary | Inspection of `crates/am-app/src/screens/floor_win.rs:1-40` + `Select-String` for `am_core\|am_engine` | **PASS** | Zero `am_core` or `am_engine` imports (comment-only mention on line 5) |
| Explorer spawn guard (`M24-HF1`) | `Select-String` across `crates/am-app/src` + inspection of `app/update/nav.rs:224-237` and `app/update/window.rs:46-57` | **PASS** | Both `TabShowInExplorer` and `OpenDataFolder` use `screens::about::open_folder_with(..., &\|_\| Ok(()))` under `cfg!(test) \|\| std::env::var_os("AM_DEMO").is_some()` (zero unguarded `explorer.exe` spawns) |

---

## 2. Automated Workspace Test Suites

Environment before & after: `%TEMP%\.agentmonitor` absent (`False`); `explorer.exe` PIDs unchanged (`12708,27812` before and after).

| Suite | Command | Verdict | Counts |
|---|---|---|---|
| `am-core` | `cargo test -p am-core` | **PASS** | **358 passed, 0 failed** (316 unit + 2 `activity_m12` [1 pre-existing ignored] + 8 `assist_m11` + 22 `core_contract` + 9 `meeting_m10` + 1 `smoke`) |
| `am-engine` unit | `cargo test -p am-engine --lib -- --test-threads=1` | **PASS** | **375 passed, 0 failed, 0 ignored** |
| `am-engine` floors flow | `cargo test -p am-engine --test floors -- --test-threads=1` | **PASS** | **12 passed, 0 failed, 0 ignored** |
| `am-engine` engine flow | `cargo test -p am-engine --test engine_flow -- --test-threads=1` | **PASS** | **15 passed, 0 failed, 0 ignored** |
| `am-app` unit/UI | `cargo test -p am-app --bins` | **PASS** | **552 passed, 0 failed, 0 ignored** |

---

## 3. Acceptance Criteria Matrix (`plan-m24b.md` §9.1 `M24b.1a`..`M24b.8a`)

| Code | Criterion | Verdict | Verified Evidence & Assertions |
|---|---|---|---|
| **M24b.1a** | `App::terms` keyed by `(FloorId, String)`; two open floors with `"lead"` stream isolated terminal snapshots | **PASS** | `m24b_step1_tests::same_agent_id_lead_terminals_stay_isolated_across_two_floors` and `moved_win_tests::same_agent_id_lead_terminals_stay_isolated_across_two_floors` insert distinct `(fid_a, "lead")` / `(fid_b, "lead")` snapshots, verify independent reads, and render both views. |
| **M24b.1b** | Main tab switch does not clear moved floor snapshots; closing a floor prunes only that floor | **PASS** | Both `same_agent_id_lead_terminals_stay_isolated_across_two_floors` tests call `app.activate(...)` across tabs, assert moved/popout `"lead"` snapshot stays intact, then close one floor and verify only its `(FloorId, "lead")` entry is pruned. |
| **M24b.2a** | Keys, paste, shortcuts, and composer actions in Window B never leak to Window A | **PASS** | `moved_win_tests::key_shortcut_and_composer_in_window_b_never_reach_window_a` + `m24b_step1_tests::window_tagged_shortcuts_and_voice_target_never_cross_windows`: verifies `WindowCycleTab`, `WindowOpenFolderShortcut`, `WindowReopenLast`, `WindowShortcut` (`Screen`/`Sheet`), `TermFocus`, `TermKey`, `TermPasteText`, `TermFindOpen`, `WindowEscape` (leaves main `Modal::Shortcuts` open), and `ComposerMsg::Edit`/`Send` remain scoped to Window B. |
| **M24b.2b** | File drag-over highlight and `FileDropped` in Window B target Window B only; Usage/Overlay drops ignored | **PASS** | `moved_win_tests::file_drop_and_hover_in_window_b_never_touch_window_a` + `m24b_step1_tests::popout_is_floor_scoped_and_routes_input_resize_paste_composer_to_popout_floor`: asserts `composer.drag_in(Some(win_b))` vs `!drag_in(Some(main))`, attachment only to `(key_b, "lead")`, and ignored hover/drop on Usage and Overlay windows. |
| **M24b.2c** | Voice dictation (`KeyDown`/`KeyUp`/`MouseDown`/unfocus/`VoiceEvent::Text`) in Window B targets `(key_b, selected)` only | **PASS** | `moved_win_tests::voice_dictation_in_window_b_lands_in_window_b_not_window_a` + `m24b_step1_tests::window_tagged_shortcuts_and_voice_target_never_cross_windows`: verifies `VoiceTarget` holds `win_b`/`key_b`/`fid_b`, `WindowFocusIn(main, false)` does not cancel `win_b`'s hold, `VoiceEvent::Text` updates `(key_b, "lead")` draft/notes only, and `VoiceMsg::MouseDown` + `WindowEscape(win_b)` work locally. |
| **M24b.3a** | Per-tab menu opens on `on_right_press` or `⋯`, lists all 4 actions; `⋯` and `✕` do not clip at 20 tabs with badges | **PASS** | `app.rs:1321` (`on_right_press`) and `screens/tabs.rs:346-381` (`DOTS_W = 20.0`, `CLOSE_W = 22.0`, `menu_layer` `TabMenu::Tab` lines 570-646) verified alongside `m24b_step1_tests::per_tab_menu_handles_20_tabs_single_tab_disable_copy_and_guarded_explorer` and `tabs::tests::scrollable_tab_bar_handles_20_tabs_and_temp_cap_reaches_15`. Note (post-M24-HF2): folder tabs intentionally omit workflow marks; workflow flag pill lives in `screens/floor_win.rs` header and sidebar `Workflow` item. |
| **M24b.3b** | Single remaining main tab disables `"Move to new window"` with tooltip and `MoveTabToWindow` is a no-op | **PASS** | `screens/tabs.rs:596-618` renders disabled row + `"Only tab open — open another folder to move one out"` tooltip when `main_visible_tab_count() <= 1`; `m24b_step1_tests` & `moved_win_tests::move_to_new_window_disabled_and_refused_on_only_main_tab_plus_copy_and_guarded_explorer` assert `MoveTabToWindow(key1)` leaves `key1` unmoved. |
| **M24b.3c** | `"Copy folder path"` copies exact path; `"Show in Explorer"` validates path with `cfg!(test)` / `AM_DEMO` guard | **PASS** | `m24b_step1_tests` (validates `last_copied_path`, valid path no error, missing path error, zero `explorer.exe` spawn) + `moved_win_tests` + `app/update/nav.rs:224-237` (`open_folder_with` guard) + unchanged `explorer.exe` PIDs (`12708,27812`). |
| **M24b.4a** | Reduced floor window (`"<folder> — Agent Monitor"`) has header, status pill, M24a/HF2 workflow pill, Move back, Open in main window, compact list, live terminal, composer, recording bar | **PASS** | `screens/floor_win.rs` verified + `moved_win_tests::all_moved_window_states_draw_without_panic_at_wide_and_narrow_460px` verifies title format, `!starts_with("Agent Monitor")`, `!ready` placeholder, Dark & Light modes, `MOVED_DEFAULT_W` (1040) & `MOVED_MIN_W` (460), workflow flag, recording bar, `open_in_main_open`, and local `MovedModal` draws. |
| **M24b.4b** | Moving unstarted background tab calls `Engine::start_floor` without changing `AppState.active`; moving active tab activates a remaining main tab | **PASS** | `am-engine/tests/floors.rs::start_floor_starts_background_floor_without_changing_saved_active_tab` proves `start_floor` boots background floor while `AppState.active` stays on the main tab; `moved_win_tests::moving_active_tab_switches_main_to_neighbour_and_moving_bg_tab_uses_start_floor` asserts `activated_floors` vs `started_floors`. |
| **M24b.4c** | Main window hides moved tabs, keeps `"N of 20 tabs"`, shows moved chip + dropdown, skips moved tabs on `Ctrl+Tab`, focuses moved window on reopen | **PASS** | `screens/tabs.rs`, `app/view.rs:288-319`, `moved_win_tests::rejoin_preserves_exact_original_tab_order_and_keeps_agents_running` (`CycleTab` skips moved slot 1), and `moved_win_tests::all_moved_window_states_draw_without_panic_at_wide_and_narrow_460px` (`TabMenu::Moved`, `TabMenu::More`, `Modal::OpenFolder`). |
| **M24b.5a** | Closing moved window (`CloseRequested` or `MoveBack`) rejoins exact original index with 2 s highlight, preserves selected agent, keeps agents/recording running | **PASS** | `moved_win_tests::rejoin_preserves_exact_original_tab_order_and_keeps_agents_running` moves slots 1 and 3 of 4, changes `win1` selected agent, verifies `CloseRequested` + `MoveBack` restore indices 1 and 3 in exact order, set 2 s `rejoin_highlight` (expired on tick), preserve `selected`, and assert `app.closed.is_empty()`. |
| **M24b.5b** | `Open in main window ▸` folder items rejoin + open screen; `Providers` focuses main without closing moved window; `GoToRecording` rejoins | **PASS** | `moved_win_tests::open_in_main_rejoins_folder_screens_and_keeps_moved_for_providers_plus_go_to_recording` asserts `Providers` keeps `win_b` open, `Board` rejoins & activates slot 1, and `MediaMsg::GoToRecording` rejoins moved recording folder and opens `Screen::Meetings`. |
| **M24b.5c** | `Ctrl+W` in moved window opens local `MovedModal::CloseTab` / `CloseRecording` without touching main; confirming closes only that folder | **PASS** | `moved_win_tests::ctrl_w_in_moved_window_confirms_and_closes_only_that_folder` verifies both active-agent (`CloseTab` + `CloseTabConfirmed`) and recording (`CloseRecording` + `CloseRecordingStop`) variants close only the moved folder while `app.modal` stays `None`. |
| **M24b.6a** | Closing main with moved windows open shows `Modal::QuitWithMoved`; Cancel keeps open; Quit flushes & exits | **PASS** | `moved_win_tests::close_main_with_moved_windows_shows_one_quit_confirmation_and_recording_asks_first` tests `CloseRequested(main)` -> `Modal::QuitWithMoved`, `quit_with_moved_dialog(&app)` render, `CloseModal`, and `QuitConfirmed`. |
| **M24b.6b** | Closing main with recording + moved windows shows `Modal::QuitRecording` first; `QuitStop` sets `quit_after_stop` | **PASS** | Same test (`close_main_with_moved_windows_shows_one_quit_confirmation_and_recording_asks_first`) verifies `Modal::QuitRecording` appears first and `MediaMsg::QuitStop` sets `quit_after_stop` without a second dialog. |
| **M24b.6c** | Restart restores all folders as tabs in one main window in saved order with non-moved front tab | **PASS** | Verified by `am-engine/tests/floors.rs::start_floor_starts_background_floor_without_changing_saved_active_tab` (`AppState.tabs` order & `active` untouched by `start_floor`) + `app.rs` single-window startup (`moved_windows` is runtime-only, never auto-opened on restore). |
| **M24b.7a** | Per-folder `movedWindows` persisted in `app.json` with `same_folder` matching; pre-M24b `app.json` loads cleanly | **PASS** | `am-core/src/appstate.rs::tests::moved_windows_defaults_empty_and_roundtrips_with_same_folder` and `moved_win.rs::tests::save_and_load_moved_place_roundtrip_preserves_other_app_json_keys`. |
| **M24b.7b** | Engine `TabStore::save` preserves `movedWindows` under `lock_app_json()` | **PASS** | `am-engine/tests/floors.rs::tab_store_save_preserves_moved_windows` writes `movedWindows`, performs `activate` / `move_floor` / `close_floor`, and asserts `moved_window_for` is preserved. |
| **M24b.7c** | Saved geometry clamped to `(460, 420)`..screen; unplugged monitor / L-shaped dead corner resets position to `None` | **PASS** | `moved_win.rs::tests::fit_moved_window_clamps_minimums_maximums_and_drops_offscreen_on_unplugged_or_l_shaped_monitors` tests min/max clamping, unplugged monitor, L-shaped dual-monitor dead quadrant -> `(None, None)`, and valid second-monitor preservation. |
| **M24b.7d** | `AppCapture` covers moved floor windows (S12 hidden open + refusal); `PopOut` stays open & floor-scoped across moved floors | **PASS** | `moved_win_tests::app_capture_hides_moved_floor_windows_and_opens_hidden_during_realtime_recording` and `moved_win_tests::popout_stays_open_for_moved_floor_routes_input_to_popout_floor_and_is_popped_is_floor_scoped` + `popout_tests.rs`. |
| **M24b.8a** | Second launch focuses main window (`"Agent Monitor ..."`), rejecting moved, pop-out, usage, and overlay titles | **PASS** | `am-engine/src/single_instance.rs::tests::title_matches_prefix_matches_main_and_rejects_moved_popout_usage_overlay`, `m24b_step1_tests::main_window_title_starts_with_agent_monitor_and_secondary_windows_do_not`, and `window_tests.rs`. |

---

## 4. `M24b-T02` Smoke Check (`AM_DEMO=1`)

- Launched freshly built `D:\Koding\AgentMonitor\app\target-m24b-test\debug\agent-monitor.exe` with `AM_DEMO=1` and `PATH` prefixed with `C:\msys64\mingw64\bin`:
  - Child PID: `46228`
  - Daemon stayed alive cleanly (`HasExited = False`)
  - Main window title observed: `Agent Monitor 0.1.0 (08664fe)` (starts with `"Agent Monitor"` prefix)
  - `explorer.exe` PIDs unchanged before/after (`12708,27812`)
  - `%TEMP%\.agentmonitor` stayed absent (`False`)
  - Stopped child PID `46228` cleanly (`Stopped_Exited = True`; host `agent-monitor.exe` untouched).
- Interactive GUI click-through / OS window drag-resize / multi-monitor & dark/light screenshot capture: **Manual / Not Run** (deferred to avoid stealing user cursor/focus; covered structurally via `moved_win_tests.rs`, `m24b_step1_tests.rs`, and `moved_win.rs`).

---

## 5. Hygiene

- `%TEMP%\.agentmonitor`: **Absent** (`False`) before tests, after tests, and after `AM_DEMO=1` smoke check.
- `D:\Koding\AgentMonitor\app\target-m24b-test`: **Deleted** (`Test-Path` = `False`).
- Working tree: zero commits, stashes, or reverts; zero edits to product or test files.
