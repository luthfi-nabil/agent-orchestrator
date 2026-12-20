# Code Review — M24b (Folder in Its Own Window)

- **Date:** 2026-12-20
- **Card:** `AMN-100` (`M24b-R01`)
- **Reviewer:** `m24b-review` (read-only code review; no product or test files modified; no commits)
- **Specs & Evidence Reviewed:**
  - `D:\Koding\AgentMonitor\app\docs\plan-m24b.md` (`M24b.1a`–`M24b.8a`, Risks `R1`–`R11`, Invariants 1–5)
  - `D:\Koding\AgentMonitor\app\docs\architecture.md`
  - `D:\Koding\AgentMonitor\app\docs\test-report-m24b.md` (`AMN-99`, Tester **PASS**: `fmt`, workspace / `am-engine --no-default-features` / `am-app --no-default-features` `clippy -D warnings`, `am-core` 358, `am-engine --lib` 375, `floors` 12, `engine_flow` 15, `am-app --bins` 552, `AM_DEMO=1` smoke check)
  - Backend: `am-core/src/appstate.rs`, `am-engine/src/engine.rs`, `am-engine/src/single_instance.rs`, `am-engine/tests/floors.rs`
  - Frontend: `am-app/src/{main,bridge,engine_backend,composer,voice,moved_win,appcapture,app}.rs`, `am-app/src/app/{state,view,m24b_step1_tests,moved_win_tests}.rs`, `am-app/src/app/update/{moved_win,composer,voice,popout,nav,terminal,tick,media,assist,shortcut,window,detail,floor}.rs`, `am-app/src/screens/{floor_win,tabs,floor,recbar,composer,popout}.rs`, `am-app/src/fake/{backend,sim_more}.rs`

## Verdict: **MERGE-READY** *(after `AMN-106`; initial review was BLOCKED)*

**All 4 must-fix findings (`M24bR-1`–`M24bR-4`) and all 5 should-fix findings (`S1`–`S5`) resolved and verified in Second Review below.**

The backend (`am-core`, `am-engine`) and core multi-window architecture (per-floor `(FloorId, String)` terminal snapshots, `MovedFloorWin` UI and strict zero-`am_core`/`am_engine` boundary in `screens/floor_win.rs`, `fit_moved_window` L-shaped monitor clamping, `lock_app_json()` persistence, `AppCapture::moved` S12 open-hidden flow, `VoiceTarget` isolation, and M24-HF1 Explorer spawn guards) are well-structured and clean. However, four concrete defects in `am-app` violate M24b invariants or introduce regressions in multi-window / `PopOut` flows and must be fixed before merge.

---

## 1. Focus-Area Verification

### 1.1 Backend (`am-core/src/appstate.rs`, `am-engine/src/engine.rs`, `am-engine/src/single_instance.rs`, `am-engine/tests/floors.rs`) — **CLEAN**
- **`MovedWinPlace` & `AppState.moved_windows`:** Uses `#[serde(default, rename = "movedWindows")]`, optional `x`/`y` (`skip_serializing_if = "Option::is_none"`), `#[serde(default)]` `maximized`, and `same_folder`-normalized `moved_window_for` / `set_moved_window` / `remove_moved_window`. Pre-M24b `app.json` loads with an empty map and preserves unknown `extra` keys.
- **`Cmd::StartFloor` & `TabStore::save`:** `Engine::start_floor` sends `Cmd::StartFloor(floor)` which removes the floor from `background` and calls `f.start_all()` without touching `AppState.active` or `app.json` (idempotent on already-started floors, safe on unknown floor IDs). `TabStore::save` acquires `lock_app_json()`, merges only engine-owned keys onto disk, and reads back `self.state.moved_windows = disk.moved_windows`.
- **`single_instance.rs`:** `each()` requires `IsWindowVisible(hwnd) != 0` and uses `title_matches_prefix(&buf[..n], &s.prefix)` (rejecting empty prefixes and substring-only titles). `main.rs` calls `focus_window("Agent Monitor")` matching main (`"Agent Monitor {ver} — {tab}"` / `"Agent Monitor {ver}"`) while rejecting moved (`"{tab} — Agent Monitor"`), pop-out, usage, and overlay titles. Non-Windows stubs compile cleanly.
- **Backend tests:** `appstate::tests::moved_windows_defaults_empty_and_roundtrips_with_same_folder`, `single_instance::tests::title_matches_prefix_matches_main_and_rejects_moved_popout_usage_overlay`, and `am-engine/tests/floors.rs::{start_floor_starts_background_floor_without_changing_saved_active_tab, tab_store_save_preserves_moved_windows}` genuinely exercise the real engine and disk state.

### 1.2 Cross-Window Terminal & Input Isolation — **ISSUES FOUND (`M24bR-2`, `M24bR-3`)**
- **`App::terms` & streaming:** Keyed by `(FloorId, String)`, never wiped on tab switch (`reset_view` / `restore_view`), pruned strictly by `floor` on `close_tab`, and `update_tick` accepts snapshots for any visible floor (`is_floor_visible`). `engine_backend.rs::Open::history` is keyed per agent and pruned to active `watched` / `watched_extra` IDs; `fake/sim_more.rs` checks both `watched` and `watched_extra`.
- **Subscriptions & widget IDs:** Every event in `app/view.rs::subscription` carries `win: iced::window::Id`. Moved floor windows use distinct `composer-box-{tab_key}` and `term-find-{tab_key}` widget IDs; `PopOut` uses `composer-box-pop-{floor}`.
- **Voice & async composer tasks:** `VoiceUi.notes` is keyed by `(TabKey, String)`, `VoiceTarget` stores `(win, tab_key, floor, key)`, `WindowFocusIn` / `KeyUp` / `WindowEscape` check window ownership, and `ComposerOrigin` is threaded through every spawned async task (`PickFiles`, `PickFolder`, `PasteKey`, `PastedImage`).
- **Blocking gaps found in `PopOut` routing:**
  - `WindowDragEnd(win)` ignores `PopOut`, permanently sticking `app.composer_drag` on mouse release (**`M24bR-2`**).
  - `screens/popout.rs::window` does not map composer notice buttons (`Restore`, `Restart`, `StartFresh`, `QueuePauseToggle`) to `p.floor`, leaking them to Main's active floor when `PopOut` belongs to a moved floor; and `WindowEscape(pop_win)` fails to close `PopOut`'s prompt-history popover (**`M24bR-3`**).

### 1.3 Moved Window Lifecycle, UI, Persistence & Boundaries — **ISSUES FOUND (`M24bR-1`, `M24bR-4`)**
- **UI boundary & guards:** Static scan confirms `screens/floor_win.rs` has **zero** `am_core` or `am_engine` imports. `TabShowInExplorer` (`app/update/nav.rs`) and `OpenDataFolder` (`app/update/window.rs`) both enforce the M24-HF1 `open_folder_with(..., &|_| Ok(()))` guard under `cfg!(test) || AM_DEMO`. Post-M24-HF2 intentional removal of workflow flags from folder tabs (`screens/tabs.rs`) is preserved, with the workflow flag pill properly rendered in `screens/floor_win.rs::floor_header` and sidebar `Workflow`.
- **Geometry clamping & persistence:** `fit_moved_window` clamps minimums `(460, 420)`, caps to screen bounds, and checks `>= 100 × 40 px` title-strip visibility per monitor rect in `win::monitors()` (correctly resetting L-shaped dead corners and unplugged monitors to `Centered`). `save_moved_place` holds `lock_app_json()`, guards `win_save && !cfg!(test)` and minimized coordinates (`<= -20000.0`), debounces on tick, and flushes on rejoin/close/quit.
- **Move / rejoin / quit / `AppCapture`:** Moving the last visible main tab is disabled in UI and guarded in `move_tab_to_window`; moving active switches main to a non-moved neighbor; moving background calls `start_floor`; rejoin restores exact slot with 2 s highlight without stopping agents/recordings; `GoToRecording` and `AssistOpenPanel` rejoin moved recording folders cleanly; `CloseRequested(main)` shows `QuitRecording` before `QuitWithMoved`; `AppCapture` covers `AppWin::Moved` with S12 hidden open and cleanup on close.
- **Blocking gaps found in lifecycle:**
  - Closing the active main tab while moved windows are open (`app.rs::remove_tab_silently` / `close_tab`) can activate a moved tab in Main (dual ownership), empty Main's visible tab bar, or leave zombie moved windows (**`M24bR-1`**).
  - `Open in main window ▸` -> `"Memory & Skills"` (`app/update/moved_win.rs`) sets `Screen::Detail` + `DetailTab::Memory` without triggering `EngineCommand::ReadMemory` (**`M24bR-4`**).

### 1.4 Test Quality (`moved_win_tests.rs`, `m24b_step1_tests.rs`, `moved_win.rs`)
- Overall strong coverage of the 13 `plan-m24b.md` §9.2 scenarios using `FakeBackend` and real temp dirs/files rather than vacuous mocks.
- Gaps aligned with findings: no test currently covers closing an active main tab while a moved window is open (`M24bR-1`), resizing/escaping/clicking composer notice actions inside a `PopOut` of a moved floor (`M24bR-2`, `M24bR-3`), opening `"Memory & Skills"` via `OpenInMainTarget::DetailTab` (`M24bR-4`), or asserting queue delivery on `fid_b` vs non-delivery on `fid_a` (`S4`).

---

## 2. Must-Fix Findings (Blocking)

### `M24bR-1` — Closing an active main tab while moved floor windows are open violates the single-owner-per-floor invariant
- **Files & functions:** `crates/am-app/src/app.rs` (`App::remove_tab_silently`, `App::close_tab`), `crates/am-app/src/app/update/nav.rs` (`TabClose`, `CloseTabConfirmed`, `CloseActiveTab`), `crates/am-app/src/app/update/media.rs` (`CloseTabStop`).
- **Problem:**
  1. When tabs are `[A (active = 0), B (moved), C (main)]` and the user closes `A` in Main (`✕` or `Ctrl+W`), `close_tab` calls `remove_tab_silently`, which blindly computes `self.active = i.min(self.tabs.len() - 1)` = `0` — selecting `B` (currently in `self.moved_windows`!). It then takes `B`'s snapshot into `self.floor` and calls `restore_view(0)` (re-watching and resizing `B`'s terminal for Main) while `B` remains open in its own moved floor window. In addition, `Engine::close_floor` fell back `AppState.active` on disk to `B`, and `remove_tab_silently` never calls `self.backend.activate_floor` for `C`. This violates `plan-m24b.md` §2 Invariants 2 & 3 (disjoint ownership per floor; `AppState.active` never a moved folder).
  2. When tabs are `[A (active = 0), B (moved)]` and the user closes `A` (the last tab in Main), `self.tabs` is non-empty (`[B]`), so `self.active` becomes `0` (`B`, moved). Main renders `B`'s floor with **zero tabs in the tab bar** (`main_visible_tab_count() == 0`) while `B`'s moved floor window also stays open. A subsequent `Ctrl+W` in Main then deletes `B` from `self.tabs` without removing `B` from `self.moved_windows` or closing `B`'s window, leaving a zombie moved window referencing a deleted `TabKey` and closed `FloorId`.
- **Required fix:**
  1. Make `close_tab` / `remove_tab_silently` return `Task<Message>` (wiring callers in `nav.rs`, `media.rs`, and `moved_win.rs`).
  2. In `remove_tab_silently` when `was_active && !self.tabs.is_empty()`:
     - Search for the nearest remaining **non-moved** tab (at/after `i`, else before `i`). If found, activate it (`self.active = next`, `self.floor = self.tabs[next].snap.take()`, `self.restore_view(next)`) and call `self.backend.activate_floor(fid)` so `AppState.active` on disk stays on a non-moved main tab.
     - If **no** non-moved tab remains in Main (last visible main tab closed while 1+ moved windows exist): automatically rejoin the nearest moved window back into Main (removing it from `self.moved_windows`, flushing its placement, clearing `app_capture.moved`/`drag_win`/`focused_win`/voice, transferring `mw.selected`, setting `self.active`, calling `restore_view` + `backend.activate_floor`, and returning `iced::window::close(mw.win)`).
  3. Defensively check in `close_tab(key)`: if `key` is currently moved (`moved_win_of_tab(key)`), delegate to `close_moved_tab(win)` so a moved window is never orphaned.
  4. Add tests in `moved_win_tests.rs` for both `[A(active), B(moved), C(main)] -> close A` and `[A(active), B(moved)] -> close A`.

### `M24bR-2` — Releasing the composer resize grip in `PopOut` leaves `app.composer_drag` stuck permanently
- **Files & functions:** `crates/am-app/src/app.rs` (`App::update_main`, `Message::WindowDragEnd`), `crates/am-app/src/screens/popout.rs` (`window`).
- **Problem:**
  - `screens/popout.rs::window` renders `screens::composer::view_ctx` with `composer_drag: app.composer_drag.is_some()` and pushes `screens::composer::drag_overlay(app)` onto its stack. Dragging the resize handle emits `Message::ComposerResizeStart`, setting `self.composer_drag = Some(...)`.
  - Under M24b, mouse-up emits `Message::WindowDragEnd(win)` instead of untagged `Message::DragEnd`. In `app.rs::update_main`, `Message::WindowDragEnd(win)` only checks `self.is_main_win(win)` and `self.moved_windows.contains_key(&win)` — ignoring `PopOut`!
  - Releasing the left mouse button in `PopOut` therefore never calls `self.composer_drag_end()`, leaving the full-window transparent `drag_overlay` permanently capturing pointer events over both `PopOut` and Main.
- **Required fix:**
  - In `Message::WindowDragEnd(win)`, also match `self.popout.as_ref().is_some_and(|p| p.win == win)` and call `self.composer_drag_end()` (or give `PopOut` its own window-local `composer_drag` field like `MovedFloorWin` so dragging in `PopOut` never overlays Main either).
  - Add a test verifying `ComposerResizeStart` + `WindowDragEnd(pop_win)` clears `composer_drag`.

### `M24bR-3` — `PopOut` composer notice buttons and `Esc` history-popover close are not routed to `p.floor` / `p.win`
- **Files & functions:** `crates/am-app/src/screens/popout.rs` (`window`), `crates/am-app/src/screens/composer.rs` (`notices`, `view_ctx`), `crates/am-app/src/app.rs` (`App::update_main`, `Message::WindowEscape`).
- **Problem:**
  1. `screens/composer.rs::notices` emits bare `Message::Restore`, `Message::Restart`, `Message::StartFresh`, and `Message::QueuePauseToggle`. While `screens/floor_win.rs::terminal_pane` explicitly `.map()`s all four into `FloorWinMsg::*` targeting `mw.floor`, `screens/popout.rs::window` passes `view_ctx(...)` through unmapped. When `PopOut` shows an agent from a moved floor (`p.floor != active_floor_id()`), clicking `Restore`, `Restart`, `Start fresh`, or `Resume queue` inside `PopOut` executes the engine command against Main's active floor instead of `p.floor` — violating `plan-m24b.md` §1.3 #7, §5.5, `M24b.7d`, and Risk `R1`.
  2. `screens/composer.rs::view_ctx` binds `Escape` (when `history_open`) to `Message::WindowEscape(pop_win)`, but `Message::WindowEscape(win)` in `app.rs` only cancels voice for `PopOut` and never closes `self.composer.close_history_popovers(pop_tab_key)`.
- **Required fix:**
  - Route `Restore`, `Restart`, `StartFresh`, and `QueuePauseToggle` emitted from `screens/popout.rs::window` to `p.floor` (via mapped `PopOut` messages or floor-targeted helper, matching `FloorWinMsg`), and close `self.composer.close_history_popovers(pop_tab_key)` in `Message::WindowEscape(win)` for `PopOut`.
  - Add a test with `PopOut` open on a moved floor (`fid_b`, while Main is on `fid_a`) verifying `WindowEscape(pop_win)` closes `(key_b, agent)`'s history popover without touching Main, and notice actions (`Restart` / `StartFresh` / `QueuePauseToggle`) target `fid_b` only.

### `M24bR-4` — `"Open in main window ▸"` -> `"Memory & Skills"` never triggers `ReadMemory` on the engine
- **Files & functions:** `crates/am-app/src/app/update/moved_win.rs` (`App::update_moved_win`, `FloorWinMsg::OpenInMain(OpenInMainTarget::DetailTab { .. })`).
- **Problem:**
  - Clicking `"Memory & Skills"` in a moved floor window's `Open in main window ▸` menu rejoins the folder and sets `self.detail_tab = tab; self.screen = Screen::Detail(agent);` directly, bypassing `App::update_detail(Message::DetailTab(tab))` (`crates/am-app/src/app/update/detail.rs`).
  - Unlike `App::update_floor` (`Message::ClearOpenHandoff`), it never sends `EngineCommand::ReadMemory(agent)` (or `ListSkills(agent)` for `DetailTab::Skills`). On the real engine, `mem_ui.data` for `(floor, agent)` is never loaded, so the Memory tab opens empty until the user manually clicks Refresh or switches detail tabs.
- **Required fix:**
  - After setting `self.screen = Screen::Detail(agent)` in `OpenInMainTarget::DetailTab`, dispatch `self.update_detail(Message::DetailTab(tab))` (or send `EngineCommand::ReadMemory` / `ListSkills` for `DetailTab::Memory` / `DetailTab::Skills`), and assert in `moved_win_tests.rs` that opening `DetailTab::Memory` loads `mem_ui.data` for `(fid_b, agent)` after `Tick`.

---

## 3. Should-Fix Findings (Non-Blocking)

1. **`S1` — `App::restore_view` overwrites a popped-out agent's PTY grid size (`crates/am-app/src/app.rs::restore_view`)**
   - `App::select` and `move_tab_to_window` both check `screens::popout::is_popped` before calling `term_resize`, but `App::restore_view` calls `self.backend.term_resize(id, &agent, self.term_grid.0, self.term_grid.1)` unconditionally. Rejoining a moved folder whose selected agent is popped out briefly shrinks/expands the popped-out PTY to Main's `term_grid`. Mirror `select()`'s `is_popped` check in `restore_view`.

2. **`S2` — `MovedWinPlace.maximized` is never updated when a moved window is maximized/unmaximized (`crates/am-app/src/app/update/moved_win.rs::moved_win_resize`, `crates/am-app/src/app/update/tick.rs`)**
   - `MovedWinPlace` persists `maximized` and `move_tab_to_window` passes `maximized: place.maximized` to `window::open`, but `moved_win_resize` / `update_tick` never poll `iced::window::is_maximized(mw.win)` to update `mw.place.maximized` (and `app_handle` always calls `Mode::Windowed` when unhiding).

3. **`S3` — `App::restart_pending` is keyed by bare `String` instead of `(FloorId, String)` (`crates/am-app/src/app/state.rs`, `crates/am-app/src/app/update/moved_win.rs`)**
   - `FloorWinMsg::StartFresh` and `FloorWinMsg::Restart` call `self.restart_pending.remove(&id)`, which can clear a pending-restart mark for a same-ID agent (e.g., `"lead"`) in another open folder.

4. **`S4` — Strengthen composer isolation assertion in `moved_win_tests.rs` (`crates/am-app/src/app/moved_win_tests.rs::key_shortcut_and_composer_in_window_b_never_reach_window_a`)**
   - After sending `"prompt for B"` via `ComposerOrigin::Moved` on `fid_b`, the test checks that `draft_mut_in(key_a, "lead")` is empty (`fid_a` is unused via `let _ = (fid_a, main)`). Assert explicitly that `app.floor_snapshot_by_id(fid_b)`'s `"lead"` queue contains `"prompt for B"` and `app.floor_snapshot_by_id(fid_a)`'s `"lead"` queue does not.

5. **`S5` — Guard stale `AppHandle(AppWin::Moved(id), hwnd)` before inserting into `app_capture.moved` (`crates/am-app/src/appcapture.rs::app_handle`)**
   - If `AppHandle(AppWin::Moved(id), hwnd)` arrives after `id` was already closed, `win_mut` re-inserts `id` and `apply(want)` calls Win32 `set_exclude_from_capture` on the stale HWND before `moved_windows.get_mut(&id)` returns `None` (cleaned up on the subsequent `app_capture_sync`). Return early when `!self.moved_windows.contains_key(&id)`.

---

## Second Review (After AMN-106)

- **Date:** 2026-12-20
- **Card:** `AMN-107` (focused re-review of `AMN-106` fixes by `m24b-fix`)
- **Reviewer:** `m24b-review2` (read-only code review; no product or test source modified; no commits)
- **Checks run:** `cargo fmt --all -- --check` (exit 0), `screens/floor_win.rs` zero `am_core`/`am_engine` import check (clean), `%TEMP%\.agentmonitor` absence check (clean), plus prior `AMN-106` verification (558/558 `am-app --bins`, 0 workspace & `--no-default-features` clippy warnings).

### Final Verdict: **MERGE-READY**

**0 must-fix findings · 0 open should-fix findings.** All four blocking defects (`M24bR-1`–`M24bR-4`) and all five should-fix items (`S1`–`S5`) are cleanly resolved with genuine regression tests.

### Verification Summary

| Finding | Status | Verified Implementation & Evidence |
|---|---|---|
| **`M24bR-1`** | **RESOLVED** | `request_close`, `close_tab`, and `remove_tab_silently` (`app.rs`) return `Task<Message>`, and every caller (`app/update/nav.rs::{TabClose, CloseTabConfirmed, CloseActiveTab}`, `app/update/media.rs::CloseTabStop`, `app/update/moved_win.rs::close_moved_tab`) returns/batches the task without dropping window-close tasks. Tracing `[A(active), B(moved), C(main)] -> close A` activates `C` and calls `backend.activate_floor(C)` while leaving `B` untouched. Tracing `[A(active), B(moved)] -> close A` calls `rejoin_moved_after_active_closed(win)` (without running `save_view` on closed tab `A`), cleanly detaching `B`, flushing placement, cleaning `app_capture.moved`/`drag_win`/`focused_win`/voice, transferring `mw.selected`, restoring view, calling `backend.activate_floor(B)`, and returning `window::close(win)` + `gain_focus(main)`. Defensive `close_tab(moved_key)` delegates to `close_moved_tab(win)` with no zombie window or double-removal. |
| **`M24bR-2`** | **RESOLVED** | `app.rs::update_main` (`Message::WindowDragEnd(win)`) now checks `self.popout.as_ref().is_some_and(|p| p.win == win)` and calls `self.composer_drag_end()`, clearing `app.composer_drag` and removing the resize `drag_overlay` on mouse release in `PopOut`. |
| **`M24bR-3`** | **RESOLVED** | `screens/popout.rs::window` maps `Restore`, `Restart`, `StartFresh`, and `QueuePauseToggle` from `screens::composer::view_ctx` to `Message::{PopRestore, PopRestart, PopStartFresh, PopQueuePauseToggle}`, routed in `app/update/popout.rs` strictly to `p.floor` via `restart_agent_in`, `start_fresh_in`, and `toggle_queue_pause_in` (updating `(p.floor, id)` in `restart_pending` and inspecting `agent_in_floor(p.floor, &agent)`). `Message::WindowEscape(pop_win)` in `app.rs` cancels PopOut voice if active, otherwise closes `self.composer.close_history_popovers(pop_tab_key)` without touching Main. |
| **`M24bR-4`** | **RESOLVED** | `app/update/moved_win.rs` (`OpenInMainTarget::DetailTab`) rejoins the moved folder, selects `agent`, sets `Screen::Detail(agent)`, and dispatches `self.update_detail(Message::DetailTab(tab))`, immediately issuing `EngineCommand::ReadMemory` / `ListSkills` against the rejoined active floor. |
| **`S1`** | **RESOLVED** | `app.rs::restore_view` guards `backend.term_resize` with `!screens::popout::is_popped(self, id, &agent)`, preserving the popped-out PTY grid size across rejoin/tab switches. |
| **`S2`** | **RESOLVED** | `MovedFloorWin` adds `normal_size` and `FloorWinMsg::Maximized(bool)`; `moved_win_resize` and `update_tick` poll `iced::window::is_maximized`; `moved_win_resize` / `moved_win_move` skip normal `w/h/x/y` overwrites while maximized; `appcapture.rs::app_handle` batches `window::maximize(id, true)` when unhiding a hidden maximized window. |
| **`S3`** | **RESOLVED** | `App::restart_pending` is keyed by `(FloorId, String)` across all sites (`app/state.rs`, `app.rs`, `app/update/{floor,moved_win,popout}.rs`, `screens/skip.rs`, `edit_confirm_tests.rs`) and pruned on floor close in `close_tab`. |
| **`S4`** | **RESOLVED** | `moved_win_tests.rs::key_shortcut_and_composer_in_window_b_never_reach_window_a` explicitly asserts `"prompt for B"` appears in `fid_b`'s `"lead"` queue and does not appear in `fid_a`'s `"lead"` queue. |
| **`S5`** | **RESOLVED** | `appcapture.rs::app_handle` returns early on stale `AppWin::Moved(id)` when `!self.moved_windows.contains_key(&id)` before touching `app_capture.win_mut` or Win32 APIs. |

### Regression Tests Inspected (`crates/am-app/src/app/moved_win_tests.rs`)
All 6 new/updated tests contain genuine, non-vacuous assertions matching the exact defect scenarios:
1. `key_shortcut_and_composer_in_window_b_never_reach_window_a` (updated — `S4` queue delivery vs non-delivery on `fid_b` vs `fid_a`).
2. `closing_active_main_tab_with_moved_windows_activates_remaining_main_or_rejoins` (`M24bR-1`: `[A, B(moved), C]`, `[A, B(moved)]` auto-rejoin with selected agent + `app_capture.moved` cleanup, and defensive `close_tab(moved_key)`).
3. `popout_composer_resize_drag_end_clears_drag` (`M24bR-2`).
4. `popout_escape_closes_popover_and_notice_actions_target_popout_floor_only` (`M24bR-3`: `WindowEscape(pop_win)` popover isolation + `PopRestart`/`PopStartFresh`/`PopQueuePauseToggle`/`PopRestore` targeting `fid_b` only).
5. `open_in_main_detail_tab_memory_loads_memory_data` (`M24bR-4`: asserts `mem_ui.data.contains_key(&(fid_b, "lead"))`).
6. `rejoin_with_popped_out_agent_preserves_popout_grid_size` (`S1`: asserts `popout.grid == (148, 46)` and `term_snapshot(fid_b, "lead").screen_rows == 46` after rejoin).
7. `moved_window_maximized_state_and_stale_app_handle_guard` (`S2`, `S3`, `S5`: stale `AppHandle` guard, maximize/move/unmaximize `normal_size` preservation, and `(FloorId, String)` `restart_pending` isolation).
