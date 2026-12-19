# Milestone 24b: Folder in Its Own Window (Detailed Build Plan)

Card `AMN-95`. Written 2026-12-19 by the Planner (`m24b-plan`).
Scope: `am-core`, `am-engine`, `am-app` (no `web-app` parity; zero scope creep into M23b–d sleep/wake/handoff).
Evidence base:
- `D:\Koding\AgentMonitor\CLAUDE.md` and `.agentmonitor\board.md` (`## M24`, `### M24b`, Decisions 1–11)
- `app\docs\architecture.md`
- `app\docs\review-m24-scope.md` (especially G3, G8, §4.4, §5)
- `app\docs\plan-m24.md` (M24a structure, §9 M24b outline, user approval 2026-12-19 incl. OQ4)
- `app\design\window-move-m24.html` and `app\design\window-move-m24.js` (already-built mockups)
- Direct source inspection of the live codebase after M23a + M24a + M24-HF1 (all file paths, types, and line references verified against the current tree)

**Review gate:** User review of this detailed M24b plan (mockups `window-move-m24.html` + `window-move-m24.js` and Decisions D1–D3, D6, D9, OQ4 were already approved on 2026-12-19; confirm §11 open questions if any overrides are wanted) before starting M24b code.

---

## 1. Goal, Settled Decisions, and Verified Codebase Reality

### 1.1 Goal

Allow the user to move any open folder tab out of the main window into its own **reduced floor window** (showing that folder's status, workflow flag, agent list, live terminal, composer, recording bar when recording, **Move back to main window**, and **Open in main window ▸**), and rejoin it back to the main window in its exact original tab slot when closed — while keeping all agents and recordings running uninterrupted and guaranteeing strict input and terminal isolation across windows.

### 1.2 Settled User Decisions (Approved 2026-12-19)

| # | Decision | Settled choice |
|---|---|---|
| **D1** | Closing a moved window | Returns the folder to the main tab bar in its exact original slot and brings it to front; agents and recordings keep running uninterrupted. |
| **D2** | Restoring moved windows after restart | No; after an app restart all folders reopen as tabs in one main window in the saved order. |
| **D3** | Moved window size and position | Remembered per folder in `app.json` (`movedWindows`, clamped to current screens, preserved across `TabStore::save`) and reused the next time that folder is moved. |
| **D6** | Moved window content | Reduced floor window (folder header, agents list, selected agent's live terminal & composer, recording bar if recording in this folder, **Move back**, **Open in main window ▸**). Full multi-tab main-window clones are out of scope. |
| **D9** | Closing main window while moved windows are open | Quit everything after ONE confirmation modal (if a meeting recording is running, the M10-F03 recording quit modal asks first). |
| **OQ4** | Second app launch focus (`single_instance.rs`) | Always focus the **main** window, never a moved floor window (requires main window title prefix `"Agent Monitor"` + prefix match in `single_instance::focus_window`). |

### 1.3 Verified Codebase Catches (Post M23a + M24a + M24-HF1)

Direct inspection of the current source revealed **9 concrete constraints** that the plan explicitly resolves so no subtle multi-window bugs slip through:

1. **Main window title currently does NOT start with `"Agent Monitor"` (`am-app/src/app.rs:249-256`):**
   - Today `App::title` formats `"{t.name} — Agent Monitor {ver}"` when a tab is open and `"Agent Monitor {ver}"` only when empty. That is why `am-engine/src/single_instance.rs:72` uses a **substring** match (`windows(s.prefix.len()).any(...)`).
   - Switching `single_instance.rs` to prefix match without updating `App::title` would break second-launch focusing whenever any tab is open.
   - **Fix:** Main window title becomes `"Agent Monitor {ver} — {t.name}"` (when a tab is open) and `"Agent Monitor {ver}"` (when empty) — still contains both `"Agent Monitor"` and `t.name` (`window_tests::the_main_window_is_titled_with_the_tab_and_the_version` continues to pass). Moved floor window title is `"{t.name} — Agent Monitor"` (exact match to `window-move-m24.js:204`), which never starts with `"Agent Monitor"`. Usage, Overlay, and PopOut titles likewise never start with `"Agent Monitor"`. `single_instance::focus_window` switches to prefix match (`buf[..n].starts_with(&s.prefix)`) with `IsWindowVisible(hwnd) != 0`.
2. **`App::terms` is keyed by bare `AgentId` AND cleared on every tab switch (`app/state.rs:753`, `app.rs:393,409`, `app/update/tick.rs:30-38`):**
   - Two open floors both have `"lead"` and collide. Worse, `reset_view()` and `restore_view()` call `self.terms.clear()`, which would wipe every moved window's live terminal snapshot whenever the user switches tabs in the main window.
   - **Fix:** Key `App::terms` by `(FloorId, String)`. Never call `self.terms.clear()` on tab switch; instead only prune `self.terms.retain(|(f, _), _| *f != fid)` when a floor is closed (`close_tab`). `update_tick` accepts `EngineEvent::Terminal` for any watched/visible floor (main active, moved floor window, or pop-out).
3. **Scrollback history cache & FakeBackend `watched_extra` (`engine_backend.rs:54,441-453`, `fake/sim_more.rs:1131`):**
   - `engine_backend.rs::Open` already tracks per-floor `watched` and `watched_extra` and streams every dirty `Open` in `poll()`, which naturally supports N moved windows + main + pop-out. However, `Open::history` is a single `Option<(HistoryKey, Vec<Vec<Cell>>)>`, which thrashes when `watched` and `watched_extra` are both active on the same floor. Change to `HashMap<String, ((usize, u16), Vec<Vec<Cell>>)>` (at most 2 entries per floor).
   - `fake/sim_more.rs:1131` only sets `self.term_dirty = true` when `self.watched == Some(agent)`, omitting `self.watched_extra`; check both.
4. **Subscription events drop `win: iced::window::Id` (`app/view.rs:9-71`):**
   - `Shortcut`, `Escape`, `CycleTab`, `OpenFolderDialog`, `ReopenLast`, `CloseActiveTab`, `raw_key`, `VoiceMsg::KeyUp`, `DragEnd`, `FileDropped`, `FileHovered`, `FilesHoveredLeft` all ignore `win`. Typing, pressing shortcuts, dropping files, or releasing push-to-talk in Window B would hit Window A.
   - **Fix:** Tag every window-originated subscription event with `win: iced::window::Id` and route strictly to the owning window.
5. **Voice state & async composer tasks are untagged (`voice.rs:27-83`, `app/update/voice.rs:38-180`, `app/update/composer.rs:154-194`):**
   - `VoiceUi` stores bare `target: String` in `Stage` and `notes: HashMap<String, Note>`, and `apply_voice(VoiceEvent::Text)` calls `self.draft_mut(&target)` — which always writes into the **main window's active tab**! Dictating to `lead` in Window B would paste text into Window A's `lead`.
   - Async `ComposerMsg::{PickFiles, PickFolder, PasteKey, PastedImage(None)}` spawn `Task::perform` / `iced::clipboard::read()` returning bare `Message::Composer(...)` without window/floor origin — pasting or picking files in Window B would land in Window A.
   - **Fix:** Key `VoiceUi.notes` by `(TabKey, String)`, store `VoiceTarget { win, tab_key, floor, key }` on `Stage` (or `VoiceUi`), and thread `ComposerOrigin` (`Main` / `Moved(win)` / `Popout(win)`) through `update_composer_in` and every spawned async `Task`.
6. **Global widget IDs (`screens/composer.rs:51`, `screens/floor.rs:876`):**
   - `COMPOSER_ID = "composer-box"` and `TERM_FIND_ID = "term-find"` would collide across windows in Iced's widget tree, causing `Ctrl+L` or `Ctrl+Shift+F` in Window B to focus Window A.
   - **Fix:** Derive per-window widget IDs for moved floor windows (`format!("composer-box-{tab_key}")`, `format!("term-find-{tab_key}")`) while keeping main's existing constants unchanged.
7. **`PopOut` currently checks bare `agent` and routes keys to `active_floor_id()` (`screens/popout.rs:21-23,116,153`, `app/update/popout.rs:80-101,227-232`):**
   - `is_popped(app, &a.id)` would falsely mark Floor B's `lead` as popped when Floor A's `lead` is popped. `PopKey`, `PopResized`, and `PopPasteText` call `self.term_input(agent, ...)` which sends to `self.active_floor_id()` instead of `p.floor`. `popout_sync()` closes `PopOut` whenever `active_floor_id() != Some(p.floor)` instead of checking whether `p.floor` is shown in **any** window (main or moved).
   - **Fix:** Check `(p.floor, &p.agent)`, route all `PopOut` input/resize/composer actions to `p.floor`, and keep `PopOut` open while `p.floor` is shown in either main or any moved floor window.
8. **`GoToRecording` / `AssistOpenPanel` when a recording runs in a moved folder (`app/update/media.rs:469-474`, `app/update/assist.rs:179-194`):**
   - Both call `self.activate(i); self.screen = Screen::Meetings;`. If tab `i` is moved to its own window, `Meetings` only exists in the main window — calling `self.activate(i)` without rejoining would violate the single-window-per-floor invariant.
   - **Fix:** Both rejoin tab `i` to the main window (keeping the recording running uninterrupted), switch main to `Screen::Meetings`, and focus `main_win`.
9. **M24-HF1 File Explorer guard (`screens/about.rs:47-70`, `app/update/window.rs:46-57`):**
   - The new per-tab menu's **"Show in Explorer"** action MUST use the exact M24-HF1 pattern: `screens::about::open_folder_with(&path, &|_| Ok(()))` when `cfg!(test) || std::env::var_os("AM_DEMO").is_some()`, and real `screens::about::open_folder(&path)` in production. Never spawn real `explorer.exe` in tests or `AM_DEMO`.

### 1.4 Alignment with Mockups (`window-move-m24.html` & `window-move-m24.js`) and Minor Mockup Gaps

All 9 states of `window-move-m24.html` / `window-move-m24.js` and the single-tab disabled state (§2 of `window-move-m24.html`) are preserved verbatim in controls, labels, disabled states, tooltips, and dialogs. Four minor discrepancies between the static HTML mockup and the current real app are noted and resolved here:

| # | Mockup detail (`window-move-m24.*`) | Real codebase reality & plan alignment |
|---|---|---|
| **G-M1** | `window-move-m24.js:315` (State 5 diagram note) says `Saved place & size in window.json under D:\Koding\docs-site`. | Per Decisions D3 & brief, moved-window geometry is persisted per folder in **`app.json`** under key `movedWindows` (same `lock_app_json()` + `TabStore::save` preservation model as M11 `overlay` and M24a `workflowFlagDismissed`; `window.json` remains dedicated to the main window). |
| **G-M2** | `window-move-m24.js:173-183` ("Open in main window ▸" menu) lists Board, Ask me, Shared chat, Memory & Skills, Guardrails & Limits, Meetings, Settings & Providers — omitting **Plan** and **Workflow** (M24a landed in parallel). | Add **Plan** and **Workflow** to the **Open in main window ▸** dropdown so every floor screen (including M24a Workflow) is directly reachable from a moved window. |
| **G-M3** | `window-move-m24.js:246-257` shows the reduced floor window composer without the `◉ Voice` mic button. | Reuse `screens/composer.rs` directly via `ComposerCtx`, so `◉ Voice` (push-to-talk + mic button) works inside moved windows when built with `media` (and hides automatically without `media`), with full M23a Cancel / Send / Steer / History / attachments parity. |
| **G-M4** | `window-move-m24.js:119-128` draws the `"1 folder in another window"` chip inside the OS window title bar. | Iced uses OS decorations for the window frame and renders `App::titlebar()` as the top bar inside the window (`app/view.rs:229-346`). Place the `"1 folder in another window"` / `"N folders in other windows"` chip in `App::titlebar()` right after the active folder pill, toggling `TabMenu::Moved` underneath it. |

---

## 2. Architecture & Ownership Model

Per `app/docs/architecture.md` §1 & §6:
- **Zero business logic or floor-file I/O in `am-app`.** Moved-window placement persistence in `app.json` uses `am_core::appstate::{AppState, MovedWinPlace, lock_app_json}` (same approved exception as `overlay.rs::save_place`).
- **Keep large files from growing (`floor.rs`, `app.rs`, `engine_backend.rs`, `fake.rs`, `model.rs`):** Put all new moved-window state, lifecycle, update handlers, and persistence helpers into dedicated new modules:
  - `am-app/src/moved_win.rs` — `MovedFloorWin`, `MovedModal`, `FloorWinMsg`, `OpenInMainTarget`, `app.json` load/save helpers, `fit_moved_window` clamping.
  - `am-app/src/app/update/moved_win.rs` — all `impl App` lifecycle & event routing for moved floor windows (move out, rejoin, close moved, close main with moved, open-in-main, focus, move/resize persistence, tick expiry of 2 s rejoin highlight).
  - `am-app/src/screens/floor_win.rs` — reduced floor window view (recording bar, floor header, Open-in-main menu, compact agent list, terminal pane, composer, window-local close modals).
  - `am-app/src/app/moved_win_tests.rs` — comprehensive FakeBackend & multi-window unit/isolation test suite.
- **`screens/floor_win.rs` imports zero `am_core` or `am_engine` types** (strictly `crate::app`, `crate::moved_win`, `crate::composer`, `crate::model`, `crate::screens::*`, `crate::term`, `crate::theme`, `crate::ui`).

### Single Source of Truth Invariants

1. **Tab list & order (`Engine` / `app.json` `tabs`):** `App::tabs` always holds ALL open folders (both main-bar and moved) in the exact engine order. Moving a folder NEVER removes it from `App::tabs` or `AppState.tabs`; it only inserts a `MovedFloorWin` in `App::moved_windows`.
2. **Disjoint ownership of every open tab:** Every `Tab` in `App::tabs` is in **exactly one** place at any moment:
   - **Active in main window** (`i == self.active`, snapshot in `self.floor`, NOT in `self.moved_windows`).
   - **Background tab in main window** (`i != self.active`, snapshot in `self.tabs[i].snap`, NOT in `self.moved_windows`).
   - **Moved to its own floor window** (`i != self.active`, snapshot in `self.tabs[i].snap`, present in `self.moved_windows` under its `window::Id`).
3. **Saved front tab (`AppState.active`):** Whenever the active main tab is moved out, the main window immediately activates a remaining non-moved tab and notifies `backend.activate_floor(next_fid)`. Moving a background tab calls `backend.start_floor(fid)` (which never touches `AppState.active`). Therefore `AppState.active` is **never** a moved folder, and after restart all folders reopen as tabs in one main window with a valid main tab in front.
4. **Main window never empties via move:** `"Move to new window"` is disabled (and guarded in `update`) whenever the number of non-moved tabs in the main window is `<= 1`.
5. **Each window sees only its own inputs:** Every keyboard shortcut, terminal key, Escape, `Ctrl+W`, `Ctrl+Tab`, file drop/hover, voice shortcut/click, composer async picker/paste, and resize/move/focus event carries its originating `window::Id` (or `FloorWinMsg`) and is dispatched exclusively to that window's `(TabKey, FloorId, selected)`.

---

## 3. Backend Design (`am-core` and `am-engine`)

### 3.1 Per-Folder Moved Window Geometry (`am-core/src/appstate.rs`)

Add `MovedWinPlace` and `AppState.moved_windows` with `#[serde(default)]` so pre-M24b `app.json` files load with an empty map and round-trip cleanly:

```rust
/// Saved geometry of a folder's moved floor window (M24b, Decision D3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MovedWinPlace {
    pub w: f32,
    pub h: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(default)]
    pub maximized: bool,
}
```

On `AppState` (`am-core/src/appstate.rs:23-61`):
```rust
/// M24b: remembered moved-window size & position per project folder.
#[serde(default, rename = "movedWindows")]
pub moved_windows: std::collections::BTreeMap<String, MovedWinPlace>,
```

Add `same_folder`-aware helper methods on `AppState` (exact same pattern as `approval_for` / `set_approval` at lines 180–194):
- `pub fn moved_window_for(&self, folder: &str) -> Option<MovedWinPlace>`: finds entry matching `same_folder(k, folder)`.
- `pub fn set_moved_window(&mut self, folder: &str, place: MovedWinPlace)`: retains `!same_folder(k, folder)`, inserts `(folder.to_owned(), place)`. (Optional hygiene cap: keep up to 64 entries if map grows unboundedly, or keep all — folders are bounded in practice, no silent eviction of active folders.)
- `pub fn remove_moved_window(&mut self, folder: &str)` (if needed for cleanup/tests).

Unit tests in `am-core/src/appstate.rs`:
- Pre-M24b `app.json` without `movedWindows` loads with `moved_windows.is_empty()`.
- `set_moved_window` / `moved_window_for` round-trip with `same_folder` Windows path normalization (`D:\Proj\A`, `d:/proj/a/`, `\\?\D:\Proj\A`) and preserve all unknown keys in `extra`.

### 3.2 Engine `StartFloor` and `TabStore::save` Preservation (`am-engine/src/engine.rs`)

1. **Preserve `moved_windows` across `TabStore::save` (`am-engine/src/engine.rs:100-124`):**
   - `TabStore::save` already holds `lock_app_json()`, loads `disk = AppState::load(p)`, overwrites only engine-owned keys (`tabs`, `active`, `recently_closed`, `recent_folders`, `max_tabs`, `webhook_port`, `queue_continue_on_failure`, changed `extra`), writes `disk`, and reads back floor/UI-owned typed fields.
   - Add one line at line 122 right after `self.state.workflow_flag_dismissed = disk.workflow_flag_dismissed;`:
     ```rust
     self.state.moved_windows = disk.moved_windows;
     ```
   - Because `disk` is loaded fresh under `lock_app_json()` and `disk.moved_windows` is untouched by `TabStore::save`, any moved-window geometry written by the UI thread is 100% preserved across tab opens, closes, reorders, activates, and provider saves.

2. **Add non-activating `Cmd::StartFloor(FloorId)` & `Engine::start_floor(&self, floor: &str)` (`am-engine/src/engine.rs`):**
   - Add `StartFloor(FloorId)` variant to `enum Cmd` (line 36, right next to `Activate(FloorId)`):
     ```rust
     /// Start this floor's sessions now (e.g. moved to its own window, M24b) without changing
     /// the saved active tab in `app.json`.
     StartFloor(FloorId),
     ```
   - In the engine thread loop (line 454):
     ```rust
     Cmd::Activate(floor) | Cmd::StartFloor(floor) => {
         background.retain(|b| b != &floor);
         if let Some((_, f)) = floors.iter_mut().find(|(i, _)| i == &floor) {
             f.start_all();
         }
     }
     ```
   - Add public method on `Engine` (right after `activate` at line 726):
     ```rust
     /// Start a background-restored floor's sessions immediately without changing the saved
     /// front tab in `app.json` (M24b: moving an unstarted background tab to its own window).
     pub fn start_floor(&self, floor: &str) {
         // harmless: the receiver is gone, so nobody is waiting for it
         let _ = self.tx.send(Cmd::StartFloor(floor.to_owned()));
     }
     ```
   - Behavior:
     - If floor is unstarted (`background` queue), removes it from `background`, runs `f.start_all()` (which starts all non-archived agents and calls `f.emit_view(true)`), and leaves `self.tabs` (`AppState.active`) and `app.json` completely untouched.
     - If floor is already started (`f.started == true`), `f.start_all()` is an idempotent no-op.
     - If floor id is unknown, silently ignored (safe on races with close).

### 3.3 Single-Instance Window Focus Prefix Match (`am-engine/src/single_instance.rs`)

In `am-engine/src/single_instance.rs:67-77`:
- Update `each()` to match **title prefix** instead of substring AND require a visible window (`IsWindowVisible(hwnd) != 0`), so a second app launch always brings the main window (`"Agent Monitor 0.1.0 (...) — <tab>"` or `"Agent Monitor 0.1.0 (...)"`) to front and NEVER focuses a moved floor window (`"<folder> — Agent Monitor"`), terminal pop-out, usage window, or hidden overlay:
  ```rust
  /// Pure helper for matching a window title against the expected main-window prefix.
  pub(crate) fn title_matches_prefix(title: &[u16], prefix: &[u16]) -> bool {
      !prefix.is_empty() && title.len() >= prefix.len() && &title[..prefix.len()] == prefix
  }
  ```
- In `each`: check `IsWindowVisible(hwnd) != 0` and `title_matches_prefix(&buf[..n], &s.prefix)`.
- Add unit tests in `single_instance.rs`:
  - `"Agent Monitor 0.1.0 (abc) — mobile-app"` matches prefix `"Agent Monitor"`.
  - `"Agent Monitor 0.1.0 (abc)"` matches prefix `"Agent Monitor"`.
  - `"invoice-service — Agent Monitor"` does **NOT** match prefix `"Agent Monitor"`.
  - `"lead — terminal · Agent Monitor"`, `"Usage · Agent Monitor"`, `"Suggestions · Agent Monitor"` do **NOT** match.

---

## 4. Step 1 — Structural Refactor (No Visible Behavior Change) (`am-app`)

Step 1 is landed and verified **first** with zero new windows open yet (aside from the new per-tab menu with `"Move to new window"` wired cleanly once Step 2 lands, or disabled/no-op stub during Step 1 if built in two PR-sized commits/tasks). Every existing test in `am-app` continues to pass.

### 4.1 Key Terminal State by `(FloorId, String)`

- **`app/state.rs:753`:**
  - Change `pub terms: HashMap<String, TermSnapshot>` -> `pub terms: HashMap<(FloorId, String), TermSnapshot>`.
- **`app.rs`:**
  - Add helper `pub fn term_snapshot(&self, floor: FloorId, agent: &str) -> Option<&TermSnapshot>`:
    looks up `self.terms.get(&(floor, agent.to_owned()))`.
  - Update `term_matches(&self)` (line 337) to use `(self.active_floor_id()?, self.selected.as_ref()?)`.
  - **Fix `reset_view` (line 393) & `restore_view` (line 409):** Remove `self.terms.clear()`!
    - On `save_view()` (line 399): if the outgoing main tab has `fid` and is NOT moved (which is always true for main's active tab), call `self.backend.watch_terminal(fid, None)` so hidden background tabs stop streaming terminal snapshots.
    - On `close_tab()` (line 499): prune closed floor's snapshots via `self.terms.retain(|(f, _), _| *f != id)`.
  - **`app/update/tick.rs:30-38`:**
    ```rust
    EngineEvent::Terminal { floor, agent, snapshot } => {
        if self.is_floor_visible(floor) {
            self.terms.insert((floor, agent), *snapshot);
        }
    }
    ```
    where `self.is_floor_visible(floor)` is `Some(floor) == active_id || self.moved_windows.values().any(|w| w.floor == floor) || self.popout.as_ref().is_some_and(|p| p.floor == floor)`.
  - **`screens/floor.rs:886`:** read `app.active_floor_id().and_then(|fid| app.term_snapshot(fid, &a.id))` (then generalized via `FloorViewCtx` in Step 2).
  - **`screens/popout.rs:153`:** read `app.term_snapshot(p.floor, &a.id)`.
- **`engine_backend.rs` & `fake/sim_more.rs` & `bridge.rs`:**
  - Add `fn start_floor(&mut self, _floor: FloorId) {}` to `Backend` (`bridge.rs`), implemented in `EngineBackend` (calling `self.engine.start_floor(&o.fid)`) and `FakeBackend` (tracking `started_floors: Vec<FloorId>` and `activated_floors: Vec<FloorId>` for assertions).
  - In `engine_backend.rs::Open`: change `history: Option<(HistoryKey, Vec<Vec<Cell>>)>` to `history: HashMap<String, ((usize, u16), Vec<Vec<Cell>>)>` (retain only currently watched agents so memory stays bounded to at most 2 agents per floor).
  - In `fake/sim_more.rs:1131`: set `self.term_dirty = true` when `self.watched.as_deref() == Some(id) || self.watched_extra.as_deref() == Some(id)`.

### 4.2 Tag All Window-Scoped Input Events with `iced::window::Id`

#### A. Subscription events (`app/view.rs:9-71`)

Change `iced::event::listen_with(|event, status, win| ...)` so **every** event carries `win`:

| Iced Event | New Message | Routing Rule |
|---|---|---|
| `KeyPressed` -> `shortcuts::parse` | `Message::WindowShortcut(win, s)` | Main: existing `update_shortcut`. MovedFloorWin: only window-valid shortcuts (`Shortcut::Composer` focuses THAT window's composer; `Shortcut::Focus(fwd)` cycles focus; `Shortcut::Screen(sc)` / `NewAgent` / `Jump` / `Sheet` / `Errors` ignored in moved window so keys never mutate main!). PopOut / Usage / Overlay: ignored. |
| `KeyPressed` -> `Escape` (`free`) | `Message::WindowEscape(win)` | Main: existing `Escape` stack. MovedFloorWin: closes THAT window's active voice hold (if owned by `win`), `mw.modal`, `mw.open_in_main_open`, `mw.term_find.open`, or history popovers on `mw.tab_key` — NEVER touches main's `app.modal`/`drawer`/`tab_menu`. PopOut / Usage / Overlay: ignored (except voice cancel if PopOut owns voice). |
| `KeyPressed` -> `Ctrl+Tab` / `Ctrl+Shift+Tab` | `Message::WindowCycleTab(win, forward)` | Main only (cycles among non-moved tabs!). Ignored in all other windows. |
| `KeyPressed` -> `Ctrl+T` / `Ctrl+Shift+T` | `Message::WindowOpenFolderShortcut(win)` / `Message::WindowReopenLast(win)` | Main only. Ignored in all other windows. |
| `KeyPressed` -> `Ctrl+W` | `Message::WindowCloseTab(win)` | Main: `request_close` active main tab. MovedFloorWin: opens close-tab / close-recording confirmation modal **inside that moved window** (or closes immediately if no active agents and not recording). PopOut / Usage / Overlay: ignored. |
| `KeyPressed` -> fallback `raw_key` | `Message::Media(MediaMsg::RawKey { win: Some(win), key, modifiers })` | Shortcut recorder (`listening_key`) accepts keys ONLY when `win` is `main_win` (or `None` in legacy tests). Otherwise forwards to `VoiceMsg::KeyDown { win: Some(win), key, modifiers }`. |
| `KeyReleased` | `Message::Voice(VoiceMsg::KeyUp { win: Some(win), key, modifiers })` | Stops active `Via::Shortcut` recording ONLY if the held recording's `win` matches `win` (or `None` in legacy tests). |
| `Mouse(ButtonReleased(Left))` | `Message::WindowDragEnd(win)` | Main: existing tab drag-end + main composer resize drag-end. MovedFloorWin: ends that moved window's composer resize drag ONLY. |
| `Window(Moved(p))` | `Message::WindowMovedIn(win, p)` | Overlay: `OverlayMsg::Moved`. Main: updates `overlay.main_pos`. MovedFloorWin: updates `mw.place.x/y` (guarding `shown && p.x > -20000.0 && p.y > -20000.0`) and sets `mw.place_dirty = Some(0)`. |
| `Window(Resized(size))` | `Message::WindowResizedIn(win, size)` (already tagged!) | Overlay: `OverlayMsg::Resized`. Main: `WindowResized`. MovedFloorWin: updates `mw.win_size`, `mw.window_w`, `mw.place.w/h`, sets `mw.place_dirty = Some(0)`. |
| `Window(Focused / Unfocused)` | `Message::WindowFocusIn(win, on)` (already tagged!) | Tracks `app.focused_win`. Main: existing `WindowFocus(on)` (stops voice ONLY if main owns the active voice hold!). MovedFloorWin: on `!on`, stops voice ONLY if `win` owns the active voice hold, and clears `mw.term_focused = false`. PopOut: on `!on`, stops voice ONLY if `win` owns it. Overlay: no-op. |
| `Window(FileDropped(p))` | `Message::WindowFileDropped(win, p)` | Main: attaches to main's active tab composer (Chat or `self.selected`). MovedFloorWin: attaches strictly to `(mw.tab_key, mw.selected)`. PopOut: attaches strictly to `(pop_tab_key, p.agent)`. Usage / Overlay: ignored. Clears `composer.drag_win`. |
| `Window(FileHovered(_))` | `Message::WindowFileDragOver(win, true)` | Sets `composer.drag_win = Some(win)` (for Main, MovedFloorWin, or PopOut only; ignored on Usage/Overlay). |
| `Window(FilesHoveredLeft)` | `Message::WindowFileDragOver(win, false)` | Clears `composer.drag_win` if it matches `Some(win)`. |

*Compatibility note:* Keep existing `Message::Shortcut(s)`, `Message::Escape`, `Message::CycleTab(b)`, `Message::CloseActiveTab`, `Message::DragEnd` variants forwarding to main-window semantics so all 529 existing tests and main-window UI buttons (like titlebar `ⓘ` and sidebar `Close tab`) compile and pass unchanged!

#### B. Window-Scoped Composer, Voice, and PopOut Routing

1. **Composer (`composer.rs`, `app/update/composer.rs`):**
   - Replace `pub drag: bool` on `ComposerUi` with `pub drag_win: Option<iced::window::Id>` plus `pub fn drag_in(&self, win: Option<iced::window::Id>) -> bool` (in unit tests where `main_win == None`, `drag_win` still matches when `ComposerMsg::DragOver(true)` is dispatched directly).
   - Introduce:
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq)]
     pub(crate) enum ComposerOrigin {
         Main { tab_key: TabKey, floor: FloorId },
         Moved { win: iced::window::Id, tab_key: TabKey, floor: FloorId },
         Popout { win: iced::window::Id, tab_key: TabKey, floor: FloorId },
     }
     ```
   - Refactor `update_composer_for` into `update_composer_in(origin: ComposerOrigin, agent: String, m: ComposerMsg) -> Task<Message>`:
     - Uses `origin.tab_key()` for `self.composer.drafts.entry((tab_key, agent))` and `self.voice.notes.remove(&(tab_key, agent))`.
     - Uses `origin.floor()` for `self.backend.send(floor, ...)`, `self.floor_snapshot_by_id(floor)`, `self.agent_in_floor(floor, &agent)`, and `self.composer.history.get(&(floor, hist_target))`.
     - Wraps EVERY async `Task` (`PickFiles`, `PickFolder`, `PasteKey`, `PastedImage(None)`) with `origin.wrap(msg)` so callbacks ALWAYS land back in the originating window and floor!
   - Also generalize `ensure_prompt_history_for(&mut self, floor: FloorId, target: &str)` so moved windows lazy-load prompt history for their own floor without touching `self.active`.
2. **Voice (`voice.rs`, `app/update/voice.rs`):**
   - Add `VoiceTarget`:
     ```rust
     #[derive(Debug, Clone, PartialEq, Eq)]
     pub struct VoiceTarget {
         pub win: Option<iced::window::Id>,
         pub tab_key: TabKey,
         pub floor: FloorId,
         pub key: String,
     }
     ```
   - Change `VoiceUi.notes` from `HashMap<String, Note>` to `HashMap<(TabKey, String), Note>`.
   - Store `target: VoiceTarget` on `Stage::Held`, `Stage::Loading`, `Stage::Busy` (helper `Stage::matches(&self, tab_key: TabKey, key: &str) -> bool` and `Stage::matches_win(&self, win: Option<iced::window::Id>) -> bool`).
   - Add `win: Option<iced::window::Id>` to `VoiceMsg::KeyDown` and `VoiceMsg::KeyUp`, and `VoiceTarget` (or `(Option<window::Id>, TabKey, FloorId, String)`) to `VoiceMsg::MouseDown`.
   - When `VoiceMsg::KeyDown { win, .. }` fires:
     - Resolve target strictly from `win`: if `win` is a `MovedFloorWin`, target is `(Some(win), mw.tab_key, mw.floor, mw.selected?)`; if `win` is `PopOut`, target is `(Some(win), pop_tab_key, p.floor, p.agent)`; if `win` is `main_win` (or `None`), target is main's Chat or `self.selected`; if `win` is `Usage`/`Overlay`, returns `None` (ignored!).
   - When `VoiceEvent::Text` arrives in `apply_voice`:
     - Uses the `VoiceTarget` saved in `self.voice.stage` (NOT `self.active`!) to paste text & attach WAV chip into `self.composer.drafts.entry((vt.tab_key, vt.key))` and record `self.voice.notes.insert((vt.tab_key, vt.key), ...)`.
   - When `VoiceMsg::MouseDown` hits `Off::NoModel` from a moved window: focuses `main_win` and opens `Screen::Media` in the main window.
3. **PopOut (`app/update/popout.rs`, `screens/popout.rs`):**
   - `PopKey`, `PopResized`, `PopPasteText` route directly to `self.backend.term_input(p.floor, &p.agent, ...)` and `self.backend.term_resize(p.floor, &p.agent, cols, rows)`.
   - `screens/popout.rs::is_popped(app, floor: FloorId, agent: &str) -> bool` checks `p.floor == floor && p.agent == agent`.
   - `screens/popout.rs::window` renders `app.agent_in_floor(p.floor, &p.agent)`, `app.term_snapshot(p.floor, &p.agent)`, and composer via `ComposerCtx::popout(app, p, a)` mapped to `Message::PopComposer(...)` (calling `update_composer_in(ComposerOrigin::Popout { .. }, p.agent, m)`).
   - `pop_out(floor: FloorId, agent: String)` accepts explicit `floor` (main calls with `active_floor_id()`, moved window calls with `mw.floor`).

### 4.3 Per-Tab Menu (`TabMenu::Tab(TabKey)`) (`screens/tabs.rs`, `app.rs`, `app/state.rs`, `app/update/nav.rs`)

Per `window-move-m24.html` (§1 State 1, §2 Single-tab disabled) & `window-move-m24.js:73-98`:

1. **Enum extension (`app/state.rs:499`):**
   ```rust
   #[derive(Debug, Clone, Copy, PartialEq, Eq)]
   pub enum TabMenu {
       More,
       Add,
       /// M24b: per-tab context menu (right-click or `⋯` button on a tab).
       Tab(TabKey),
       /// M24b: title-bar dropdown listing folders open in other windows.
       Moved,
   }
   ```
2. **Triggers (`app.rs:1028`, `screens/tabs.rs:418-466`):**
   - In `app.rs::tab_area(content, key)`: add `.on_right_press(Message::TabMenu(Some(TabMenu::Tab(key))))` on `mouse_area`.
   - In `screens/tabs.rs::bar`: add a compact `⋯` button (`DOTS_W = 20.0`, height `22.0`, tooltip `"Tab menu (or right-click)"`) immediately before the `✕` close button (`CLOSE_W = 22.0`), sending `Message::TabMenu(Some(TabMenu::Tab(key)))`.
   - Adjust `tab_title_max_chars_with_workflow` (`screens/tabs.rs:118-134`) by −2 chars (e.g. `12 / 9 / 8 / 6 / 8` for ready/wf/notify/both/starting) so `⋯` and `✕` NEVER clip at `TAB_W = 214.0` even with 20 tabs, M23.6 `● working`, M24a `⚑`, and M17 combined badge.
3. **Menu contents (`screens/tabs.rs::menu_layer` for `TabMenu::Tab(key)`):**
   - Header label: `tab.name` (folder name).
   - **`Move to new window`** with right glyph `⧉`:
     - Enabled iff `app.main_visible_tab_count() > 1` (at least 2 tabs currently in the main window).
     - When enabled: `Some(Message::MoveTabToWindow(key))`.
     - When disabled (`<= 1` visible tab in main): `None` (`on_press_maybe(None)`) wrapped in a `tooltip` reading `"Only tab open — open another folder to move one out"` (matching `window-move-m24.html:76`).
   - **`Close tab`** with right shortcut hint `Ctrl+W` -> `Some(Message::TabClose(key))`.
   - Horizontal divider (`hline(&t)`).
   - **`Copy folder path`** -> `Some(Message::TabCopyPath(key))` (copies `tab.path.display().to_string()` via `iced::clipboard::write`, closes menu; stores `app.last_copied_path: Option<String>` in `#[cfg(test)]` for deterministic unit tests).
   - **`Show in Explorer`** -> `Some(Message::TabShowInExplorer(key))`:
     - Closes menu.
     - **M24-HF1 guard (mandatory):**
       ```rust
       let res = if cfg!(test) || std::env::var_os("AM_DEMO").is_some() {
           screens::about::open_folder_with(&path, &|_| Ok(()))
       } else {
           screens::about::open_folder(&path)
       };
       if let Err(e) = res {
           self.error = Some(e);
       }
       ```
     - Never spawns real `explorer.exe` in `cargo test` or `AM_DEMO=1`!

---

## 5. Step 2 — Reduced Floor Window & Rejoin Lifecycle (`am-app`)

### 5.1 Data Structures (`am-app/src/moved_win.rs`)

```rust
/// Minimum and default dimensions for a reduced floor window (no sidebar, no tab bar).
/// Matches mockup State 4 narrow width (460 px).
pub const MOVED_MIN_W: f32 = 460.0;
pub const MOVED_MIN_H: f32 = 420.0;
pub const MOVED_DEFAULT_W: f32 = 1040.0;
pub const MOVED_DEFAULT_H: f32 = 760.0;
/// Width below which the compact agent list hides the "Provider · Model" column (State 4).
pub const MOVED_NARROW_W: f32 = 620.0;
/// Debounce ticks (~530 ms at 66 ms/tick) before writing geometry changes to `app.json`.
pub const SAVE_AFTER_TICKS: u32 = 8;
/// Duration of the accent highlight on a rejoined tab (State 6).
pub const REJOIN_HIGHLIGHT_SECS: u64 = 2;

/// Window-local modal inside a moved floor window (G8: only close-folder dialogs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovedModal {
    CloseTab,
    CloseRecording,
}

/// Target chosen from the floor window's "Open in main window ▸" menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenInMainTarget {
    Screen(crate::app::Screen),
    DetailTab { agent: String, tab: crate::app::DetailTab },
}

/// Runtime UI state of one folder currently shown in its own reduced floor window.
pub struct MovedFloorWin {
    pub win: iced::window::Id,
    pub tab_key: TabKey,
    pub floor: FloorId,
    /// Selected agent in THIS floor window (completely independent of `App::selected`).
    pub selected: Option<String>,
    /// Own split pane (List + Terminal) so resizing panes in Window B never alters Window A.
    pub panes: pane_grid::State<PaneKind>,
    pub term_focused: bool,
    pub term_grid: (u16, u16),
    pub term_find: TermFindState,
    pub open_in_main_open: bool,
    pub modal: Option<MovedModal>,
    /// Window size and persisted geometry (clamped via `winstate` / `win::monitors`).
    pub win_size: iced::Size,
    pub window_w: f32,
    pub place: am_core::appstate::MovedWinPlace,
    pub place_dirty: Option<u32>,
    /// Composer height drag scoped to this window.
    pub composer_drag: Option<(Option<f32>, f32)>,
    /// False while opened hidden waiting for HWND to apply `WDA_EXCLUDEFROMCAPTURE` (S12).
    pub shown: bool,
}
```

On `App` (`app/state.rs`):
```rust
/// M24b: folders currently detached into their own reduced floor windows (UI-only runtime state).
pub moved_windows: HashMap<iced::window::Id, crate::moved_win::MovedFloorWin>,
/// M24b: which window currently has OS focus (for voice and shortcut scoping).
pub focused_win: Option<iced::window::Id>,
/// M24b: recently rejoined tab highlighted for 2 s in the main tab bar (State 6).
pub rejoin_highlight: Option<(TabKey, std::time::Instant)>,
```

And in `Modal` (`app/state.rs:504`):
```rust
/// M24b: closing the main window while one or more folders are open in other windows (D9, G8).
QuitWithMoved,
```

### 5.2 Geometry Persistence & Screen Clamping (`am-app/src/moved_win.rs` & `winstate.rs`)

- **Load / Save in `app.json`:**
  - `load_moved_place(path: &Path, folder: &str) -> Option<MovedWinPlace>`: reads `AppState::load(path)` and returns `st.moved_window_for(folder)`.
  - `save_moved_place(path: &Path, folder: &str, place: MovedWinPlace) -> Result<(), String>`: takes `am_core::appstate::lock_app_json()`, loads `AppState::load(path).unwrap_or_default()`, calls `st.set_moved_window(folder, place)`, and saves via `st.save(path)`. Never called when `!self.win_save || cfg!(test)`.
- **Clamping (`fit_moved_window`):**
  - Pure function `pub fn fit_moved_window(saved: Option<MovedWinPlace>, monitors: &[win::Rect], vscreen: Option<winstate::Screen>) -> MovedWinPlace`:
    1. Defaults to `(MOVED_DEFAULT_W, MOVED_DEFAULT_H, None, None, false)` if `None` or non-finite width/height.
    2. Clamps `w >= MOVED_MIN_W` (`460.0`) and `h >= MOVED_MIN_H` (`420.0`).
    3. Caps `w` and `h` to the virtual screen (or target monitor) bounds when known, never below `(MOVED_MIN_W, MOVED_MIN_H)`.
    4. Checks `(x, y)` visibility:
       - If `!monitors.is_empty()`: keeps `(x, y)` iff at least `100 x 40 px` of the window's top title strip `(x, y, w, 60)` overlaps at least one connected monitor in `monitors` (prevents placing a window in an empty quadrant of an L-shaped multi-monitor virtual screen!).
       - Else if `vscreen.is_some()`: uses `WinState::position_on(vscreen)` logic (`>= 100 x 40 px` visible).
       - If off-screen (unplugged monitor) or `None`: clears `(x, y)` to `None` -> opens with `window::Position::Centered`.
- **When saved:**
  - Debounced ~530 ms (`SAVE_AFTER_TICKS = 8`) after `WindowMovedIn` or `WindowResizedIn` (same cadence as `overlay.rs`).
  - Flushed immediately on **Move back / Close moved window** and on **QuitConfirmed** / **QuitStop** so the last drag before closing is never lost.
  - Minimized coordinates (`x <= -20000.0 || y <= -20000.0`) are ignored (same guard as `overlay.rs:302`).

### 5.3 Reduced Floor Window Layout (`screens/floor_win.rs` & Context Refactor)

To avoid duplicating 600+ lines of composer/terminal/agent rendering while keeping `screens/floor.rs` and `screens/composer.rs` clean:

1. **Refactor `screens/composer.rs`:**
   - Extract `pub struct ComposerCtx<'a>`:
     ```rust
     pub struct ComposerCtx<'a> {
         pub win: Option<iced::window::Id>,
         pub tab_key: TabKey,
         pub floor: FloorId,
         pub agent: &'a AgentInfo,
         pub queue: &'a QueueView,
         pub win_h: f32,
         pub composer_drag: bool,
         pub editor_id: iced::widget::Id,
     }
     ```
   - `pub fn view_ctx<'a>(app: &'a App, ctx: ComposerCtx<'a>) -> Element<'a, Message>` renders the composer using ONLY `ctx` (for draft lookup `(ctx.tab_key, ctx.agent.id)`, history lookup `(ctx.floor, ctx.agent.id)`, drag highlight `app.composer.drag_in(ctx.win)`, voice stage/note lookup `(ctx.tab_key, ctx.agent.id)`, and `ctx.editor_id`).
   - `pub fn view<'a>(app: &'a App, a: &'a AgentInfo) -> Element<'a, Message>` becomes a thin 10-line wrapper constructing `ComposerCtx` from main's active tab — zero visual or behavior change in main!
   - `screens/floor_win.rs` calls `screens::composer::view_ctx(app, ctx).map(move |m| map_composer_msg_to_floor_win(win, m))`!
   - `screens/popout.rs` calls `screens::composer::view_ctx(app, ctx).map(move |m| map_composer_msg_to_popout(m))`!
2. **Refactor `screens/floor.rs` terminal canvas & recovery banner:**
   - Expose `pub fn terminal_canvas_ctx<'a>(...) -> Element<'a, Message>` taking explicit `(snapshot: Option<&'a TermSnapshot>, focused: bool, find: Option<&'a TermFindState>, find_id: iced::widget::Id, a: &'a AgentInfo, t: Tokens)` so both main (`screens/floor.rs`) and moved windows (`screens/floor_win.rs`) share the exact same `TermCanvas`, search bar, and placeholder behavior without touching `app.floor` or `app.selected`.
   - Expose `pub fn state_cell_with<'a>(t: Tokens, guard: Option<&'a GuardData>, a: &'a AgentInfo) -> Element<'a, Message>` and `pub fn recovery_banner_with<'a>(t: Tokens, a: &'a AgentInfo, on_start_fresh: Message) -> Element<'a, Message>`.
3. **Refactor `screens/recbar.rs`:**
   - Add `pub fn bar_for_floor(app: &App, floor: FloorId) -> Option<El<'_>>`: returns `Some(...)` only when `app.media.data.recording` is running **in `floor`**, rendering REC dot, title, timer, You/Others meters, hints, capture-refused tag, Realtime suggestions chip + Detach/Attach/Unlock, Mute, and Stop — wrapping cleanly on narrow floor windows.
4. **New `screens/floor_win.rs::window(app: &App, mw: &MovedFloorWin) -> Element<'_, Message>`:**
   - Looks up `tab` by `mw.tab_key` and `floor_snap` from `tab.snap.as_ref()`.
   - If `!tab.ready` or `floor_snap.is_none()`: shows header + `"Starting <folder>…"` centered placeholder (no panic while background-restored floor boots!).
   - Top stack:
     1. Optional recording bar (`screens::recbar::bar_for_floor(app, mw.floor)`) + `hline` (State 9).
     2. **Floor header** (wraps cleanly at narrow `460 px`, State 3 & State 4):
        - Folder name (`bold`, `TS_MD`), optional muted path (`mw.window_w >= MOVED_NARROW_W`), M23.6 status pill (`● working` / `idle`), M24a workflow flag pill (`⚑ No workflow` when `wf.flagged`, clickable -> `OpenInMain(Screen::Workflow)`).
        - `↙ Move back to main window` button with tooltip `"Move back to main window: the folder returns to the tab bar; agents keep running."` -> `FloorWinMsg::MoveBack`.
        - `Open in main window ▸` button -> `FloorWinMsg::ToggleOpenInMain`.
     3. **`pane_grid::PaneGrid::new(&mw.panes, ...)`:**
        - `PaneKind::List`: compact agent table (Orchestrator, Agents, Temps; columns: Agent, optional Provider · Model when `mw.window_w >= MOVED_NARROW_W`, State, Queue; clicking row -> `FloorWinMsg::SelectAgent(id)`, clicking queue pill -> `FloorWinMsg::OpenInMain(DetailTab { agent, tab: Queue })`).
        - `PaneKind::Terminal`:
          - Terminal bar: selected agent avatar, name, state badge, skip/assist badge, provider/cwd, `cols×rows`, `⧉ Pop out` (`FloorWinMsg::PopOut(id)`), `Find` (`FloorWinMsg::TermFindOpen`), or `popped_panel` when `is_popped(app, mw.floor, &a.id)`.
          - Recovery banner (if `a.session_missing && !a.is_archived()` -> `FloorWinMsg::StartFresh(id)`).
          - Live `TermCanvas` mapped to `FloorWinMsg::{TermKey, TermFocus, TermResized, TermPaste, TermCopy, TermFindOpen}`.
          - Terminal footer (`● Focused — keys go to <name>` / `○ Click the terminal to type into it`).
          - Full M23a composer (`screens::composer::view_ctx` mapped to `FloorWinMsg`).
     4. Overlay stack layers (inside this window only):
        - `Open in main window ▸` dropdown layer when `mw.open_in_main_open` (catcher `on_press(CloseOpenInMain)` + right-aligned menu with Task board, Plan, Workflow, Ask me `(N open)`, Shared chat `(N unread)`, Memory & Skills, Guardrails & Limits, Meetings, divider, Settings & Providers).
        - Composer resize `drag_overlay` when `mw.composer_drag.is_some()`.
        - Window-local `MovedModal::CloseTab` / `MovedModal::CloseRecording` scrim & dialog when `mw.modal.is_some()`.

### 5.4 Main Window Updates (`app/view.rs`, `screens/tabs.rs`, `app/update/moved_win.rs`)

1. **Tab bar (`screens/tabs.rs`):**
   - Renders only tabs where `!app.is_tab_moved(tab.key)`.
   - Total width / overflow / `visible()` / `hidden()` compute over non-moved tabs.
   - Right-hand counter STILL reads `format!("{} of {} tabs", app.tabs.len(), MAX_TABS)` (unchanged when tabs move out, per State 2!).
   - Tab border/top accent: if `app.is_rejoin_highlighted(tab.key)` (within 2 s of rejoin), draws accent border (`t.accent`) around the rejoined tab (`rejoin-hl` in State 6). Expired automatically on `Message::Tick`.
   - `TabMenu::More` ("All open tabs"): lists all tabs in engine order; moved tabs display a muted `"in own window ↗"` tag and clicking sends `Message::FocusMovedTab(tab.key)`.
2. **Main title bar (`app/view.rs:229-346`):**
   - When `!self.moved_windows.is_empty()`: right after the active folder pill, show the accent-tinted chip:
     - `1` moved folder: `"● 1 folder in another window"`
     - `N > 1`: `"● {N} folders in other windows"`
   - Clicking toggles `TabMenu::Moved`, whose dropdown (`screens/tabs.rs::menu_layer`) lists each moved folder in `app.tabs` order with its M23.6 working/idle pill and `"Focus ↗"` (clicking sends `Message::FocusMovedTab(tab.key)` -> `window::gain_focus(mw.win)` and closes the menu).
3. **Already-open folder check (`app.rs::open_path` & `screens/tabs.rs::open_dialog`):**
   - If the user picks/opens a folder that is already open AND currently moved to its own window: instead of calling `self.activate(i)` (which would break the invariant!), focus its moved window (`window::gain_focus(mw.win)`).
   - `open_dialog` recent list shows `"in own window"` + `"Focus window"` for moved folders.
4. **Main window quit confirmation modal (`Modal::QuitWithMoved`, `screens/tabs.rs::quit_with_moved_dialog`):**
   - Triggered on `CloseRequested(main_win)` when `self.media.data.recording.is_none()` and `!self.moved_windows.is_empty()`.
   - Exact copy per `window-move-m24.js:372-386` and `review-m24-scope.md` G8:
     - Title: `"Quit Agent Monitor?"`
     - Body:
       - Singular (`n == 1`): `"Quit Agent Monitor? 1 folder is open in another window. Its agents stop, and the folder comes back as a tab next time."`
       - Plural (`n > 1`): `"Quit Agent Monitor? {n} folders are open in other windows. Their agents stop, and the folders come back as tabs next time."`
     - Compact box `"OPEN IN OTHER WINDOWS"` listing each moved folder's name, M23.6 status pill (`● working` / `idle`), and active agent count.
     - Footer: **`Cancel`** (`Message::CloseModal`) and **`Quit`** (`Btn::Danger`, `Message::QuitConfirmed`).
   - If a recording IS running when `CloseRequested(main_win)` fires: `Modal::QuitRecording` shows first (exact M10-F03 rule); confirming `QuitStop` flushes moved-window geometries and exits once recording finishes stopping (no second modal).

### 5.5 Interaction with All Existing Secondary Windows & `AppCapture`

| Existing Secondary Window | M24b Behavior & Invariants |
|---|---|
| **Terminal Pop-Out (`PopOut`)** | One app-wide pop-out can be opened from Main OR from any `MovedFloorWin`. Stays open while `p.floor` is shown in **either** Main OR any `MovedFloorWin` (and agent still exists). All `PopKey` / `PopResized` / `PopPasteText` / composer actions route strictly to `(p.floor, p.agent)`. `is_popped(app, floor, agent)` checks both `floor` and `agent`. Docking back resizes the agent to whichever window hosts `p.floor`. |
| **Usage window (`usage_win`)** | Independent; `CloseRequested` closes only `usage_win`; keyboard/drop/voice events on `usage_win` are ignored. |
| **Meeting Assist Overlay (`overlay`)** | Independent; `CloseRequested` closes only `overlay`; `WindowMovedIn` / `WindowResizedIn` continue routing to `OverlayMsg`. |
| **Screen-Share Hiding (`AppCapture`)** | Extend `AppWin` (`appcapture.rs:17`) with `AppWin::Moved(iced::window::Id)` and `AppCapture` with `pub moved: HashMap<iced::window::Id, CaptureWin>`. Every `MovedFloorWin` opens hidden when `app_capture_wanted()` is true (S12 zero-leak pattern), requests `raw_id`, applies `WDA_EXCLUDEFROMCAPTURE` in `app_handle`, and shows only after applying. `app_capture_sync()` syncs Main, PopOut, and all open MovedFloorWins; `refused()` checks all of them; closing a moved window removes its entry from `app_capture.moved`. |
| **Active Meeting Recording** | Recording bar shows in the main window (as today) AND inside the moved floor window that owns the recording. Closing a moved window while recording returns the folder to the main tab bar while the recording continues uninterrupted. Pressing `Ctrl+W` in that moved window opens `MovedModal::CloseRecording` inside that window. Clicking `"Go to the meeting"` or the Realtime suggestions chip rejoins the moved folder to main, opens `Screen::Meetings`, and focuses main. Closing main while recording shows `Modal::QuitRecording` first. |

---

## 6. Risks & Edge Cases

| # | Risk / Edge Case | Concrete Mitigation |
|---|---|---|
| **R1** | **Cross-window input leak** (key, shortcut, file drop, paste, voice in Window B hits Window A's agent or tab). | Every subscription event in `app/view.rs` carries `win`; every widget inside `floor_win.rs` maps into `Message::FloorWin(win, ...)`; every async composer `Task` carries `ComposerOrigin`; `VoiceTarget` carries `(win, tab_key, floor, key)`. Enforced by dedicated FakeBackend isolation tests. |
| **R2** | **Same-ID (`lead`) terminal collision** across two open folders or `self.terms.clear()` wiping moved windows on main tab switch. | `App::terms` keyed by `(FloorId, String)`; `reset_view`/`restore_view` never clear other floors; `is_popped` checks `(floor, agent)`; `Open.history` keyed by agent inside each floor. |
| **R3** | **Unstarted background tab moved before `background` queue reaches it.** | `MoveTabToWindow` calls `Engine::start_floor(fid)` (`Cmd::StartFloor`) without changing `AppState.active`. Floor window gracefully renders `"Starting <name>…"` until the first `Floor` event arrives, then auto-selects `lead` and watches its terminal. |
| **R4** | **`TabStore::save` clobbering `movedWindows` in `app.json`** (race between UI thread saving moved-window place and engine thread saving tabs). | Both sides hold `am_core::appstate::lock_app_json()` from load to atomic save; `TabStore::save` leaves `disk.moved_windows` untouched and reads it back into `self.state.moved_windows`. Proven by unit/integration test. |
| **R5** | **Second app launch focusing a moved window instead of main** (or failing to find main). | Main window title starts with `"Agent Monitor"` (`"Agent Monitor {ver} — {tab}"`); moved window title is `"{tab} — Agent Monitor"`; `single_instance::focus_window` uses prefix match + `IsWindowVisible`. |
| **R6** | **Monitor unplugged / L-shaped multi-monitor dead corner** leaving a reopened moved window off-screen. | `fit_moved_window` checks `>= 100 x 40 px` title-strip overlap against `win::monitors()` (individual monitor rects), falling back to `winstate::virtual_screen()`, else `window::Position::Centered`. |
| **R7** | **Moving the last remaining tab in main window** (emptying main). | Disabled in per-tab menu with tooltip AND rejected in `move_tab_to_window` guard whenever `main_visible_tab_count() <= 1`. |
| **R8** | **Closing a moved folder via `Ctrl+W` vs closing the moved window via `X`.** | `X` / `CloseRequested(win)` = **rejoin** (agents keep running). `Ctrl+W` = **close folder** (shows `MovedModal::CloseTab` / `CloseRecording` inside that window; confirming calls `close_floor`, removes tab, closes window). Distinct handlers, explicitly tested. |
| **R9** | **Stale `Open in main window` or `PopOut` or `Voice` referencing a just-closed moved window.** | Every handler looks up `self.moved_windows.get(&win)` and returns `Task::none()` safely if absent (stale Iced events after `window::close` are harmless no-ops). Closing a moved folder also cleans up `app_capture.moved`, `terms`, `popout` (via `popout_sync`), and cancels/keeps voice cleanly. |
| **R10** | **`Show in Explorer` spawning real `explorer.exe` in tests or demo mode (M24-HF1 regression).** | Uses `screens::about::open_folder_with(&path, &|_| Ok(()))` under `cfg!(test) || AM_DEMO`; explicitly asserted in unit tests. |
| **R11** | **Non-Windows / `--no-default-features` build breakage.** | `win::monitors()`, `single_instance`, and `winstate::virtual_screen()` already have `#[cfg(not(windows))]` stubs; all M24b code compiles cleanly without `media` feature and off Windows. |

---

## 7. Disjoint File Ownership and Execution Order

Backend owns ONLY `am-core/**` and `am-engine/**`. Frontend owns ONLY `am-app/**`. Zero files overlap.

| Owner | Owned Files (Exact) |
|---|---|
| **Backend (`am-core`, `am-engine`)** | `app/crates/am-core/src/appstate.rs` (`MovedWinPlace`, `AppState.moved_windows`, `moved_window_for`, `set_moved_window`, unit tests)<br>`app/crates/am-engine/src/engine.rs` (`Cmd::StartFloor`, `Engine::start_floor`, `TabStore::save` preserving `moved_windows`, unit tests)<br>`app/crates/am-engine/src/single_instance.rs` (prefix match `title_matches_prefix` + `IsWindowVisible`, unit tests)<br>`app/crates/am-engine/tests/floors.rs` (add `start_floor` non-activating & `moved_windows` preservation flow tests) |
| **Frontend (`am-app`)** | **New files:**<br>`app/crates/am-app/src/moved_win.rs` (types, `fit_moved_window`, `app.json` load/save helpers)<br>`app/crates/am-app/src/app/update/moved_win.rs` (move/rejoin/close/quit/open-in-main/input-routing handlers)<br>`app/crates/am-app/src/screens/floor_win.rs` (reduced floor window UI + `Open in main window ▸` menu + local close modals)<br>`app/crates/am-app/src/app/moved_win_tests.rs` (automated multi-window isolation & lifecycle tests)<br>**Modified files:**<br>`app/crates/am-app/src/main.rs` (`mod moved_win`)<br>`app/crates/am-app/src/bridge.rs` (`Backend::start_floor`)<br>`app/crates/am-app/src/engine_backend.rs` (`start_floor`, per-agent `Open.history`)<br>`app/crates/am-app/src/fake.rs`, `fake/backend.rs`, `fake/sim_more.rs` (`start_floor` tracking, `watched_extra` dirty fix)<br>`app/crates/am-app/src/app.rs` (`title` prefix, `(FloorId, String)` `terms` helpers, `save_view`/`restore_view`/`close_tab`/`apply_floor`/`open_path`, `tab_area` right-press, minimal dispatch)<br>`app/crates/am-app/src/app/state.rs` (`terms` key, `TabMenu::{Tab, Moved}`, `Modal::QuitWithMoved`, `moved_windows`, `focused_win`, `rejoin_highlight`, window-scoped `Message` variants)<br>`app/crates/am-app/src/app/view.rs` (window-tagged subscriptions, `view(win)` dispatch for `moved_windows`, titlebar moved-folders chip, `QuitWithMoved` modal arm)<br>`app/crates/am-app/src/app/update/mod.rs` (`mod moved_win`)<br>`app/crates/am-app/src/app/update/tick.rs` (`(FloorId, String)` terminal insert, rejoin highlight expiry, moved-window debounced geometry save)<br>`app/crates/am-app/src/app/update/nav.rs`, `shortcut.rs`, `popout.rs`, `terminal.rs`, `composer.rs`, `voice.rs`, `media.rs`, `assist.rs` (window-scoped routing, `ComposerOrigin`, `VoiceTarget`, `PopOut` floor scoping, `GoToRecording`/`AssistOpenPanel` rejoin)<br>`app/crates/am-app/src/composer.rs`, `voice.rs`, `appcapture.rs` (`drag_win`, `(TabKey, String)` voice notes + `VoiceTarget`, `AppWin::Moved` + `AppCapture.moved`)<br>`app/crates/am-app/src/screens/mod.rs`, `tabs.rs`, `floor.rs`, `composer.rs`, `popout.rs`, `recbar.rs` (per-tab menu + `⋯` trigger + `QuitWithMoved` dialog + `TabMenu::Moved` + rejoin highlight; `ComposerCtx` / `terminal_canvas_ctx` / `bar_for_floor` refactors) |

### Execution Order (Single Uncommitted Tree, Separate `CARGO_TARGET_DIR`)

1. **Stage 1 — Backend (`M24b-B01`..`M24b-B03`, `CARGO_TARGET_DIR=app\target-m24b-be`):**
   - Lands `MovedWinPlace` + `AppState.moved_windows`, `Engine::start_floor` + `TabStore::save` read-back, `single_instance` prefix match, and unit/flow tests.
   - Verifies `cargo test -p am-core`, `cargo test -p am-engine --test floors -- --test-threads=1`, `cargo clippy --workspace --all-targets -- -D warnings`, and `--no-default-features` check. Deletes `app\target-m24b-be`.
2. **Stage 2 — Frontend Step 1 (`M24b-F01`..`M24b-F02`, `CARGO_TARGET_DIR=app\target-m24b-fe1`):**
   - Lands structural refactor (no visible behavior change except the new per-tab menu): `(FloorId, String)` `terms`, window-scoped subscription/composer/voice/popout routing, `App::title` prefix, `Backend::start_floor` wiring, and `TabMenu::Tab(TabKey)` (with M24-HF1 Explorer guard).
   - Verifies all existing `am-app` tests + new Step 1 tests pass and clippy is clean.
3. **Stage 3 — Frontend Step 2 (`M24b-F03`..`M24b-F05`, `CARGO_TARGET_DIR=app\target-m24b-fe2`):**
   - Lands `moved_win.rs`, `screens/floor_win.rs`, context-driven `screens/floor.rs`/`composer.rs`/`recbar.rs`, `AppCapture` moved-window support, close/rejoin/quit lifecycle, title-bar moved chip, `QuitWithMoved` modal, and comprehensive `moved_win_tests.rs`.
   - Verifies full `cargo test -p am-app`, `cargo fmt --check`, and workspace clippy. Deletes `app\target-m24b-fe*`.
   - *(Note: Frontend Stages 2 & 3 can be executed sequentially by one Frontend Developer temp in two verified checkpoints, or split cleanly across two temps.)*
4. **Stage 4 — Verification (`M24b-T01`..`M24b-T02`, `M24b-R01`):**
   - Tester runs full automated suites + multi-window smoke verification & screenshots -> `app/docs/test-report-m24b.md`.
   - Reviewer audits all changes against `plan-m24b.md`, `architecture.md`, and `M24b.*` criteria -> `app/docs/review-m24b.md`.
   - On Tester PASS + Reviewer MERGE-READY: build Vulkan installer (`app\scripts\package.ps1` with `CARGO_TARGET_DIR=app\target-pkg`, then delete `target-pkg`).

---

## 8. Detailed Task Breakdown

### Backend Tasks (`am-core`, `am-engine`)

| ID | Owner | Task | Acceptance Criteria |
|---|---|---|---|
| **M24b-B01** | BE | `am-core/src/appstate.rs`: Add `MovedWinPlace`, `AppState.moved_windows` (`#[serde(default, rename = "movedWindows")]`), `moved_window_for`, `set_moved_window`, and unit tests for pre-M24b backwards compatibility, `same_folder` matching, and unknown-key preservation. | M24b.7a |
| **M24b-B02** | BE | `am-engine/src/engine.rs`: Add `Cmd::StartFloor(FloorId)` and `Engine::start_floor(&self, floor: &str)` (removes floor from `background` and calls `f.start_all()` without touching `AppState.active` or `app.json`); update `TabStore::save` to read back `self.state.moved_windows = disk.moved_windows`. Add flow tests in `am-engine/tests/floors.rs` proving `start_floor` starts a background-restored floor without changing `active` in `app.json`, and `TabStore::save` preserves `movedWindows`. | M24b.4b, M24b.7b |
| **M24b-B03** | BE | `am-engine/src/single_instance.rs`: Extract `title_matches_prefix` and update `each()` to require `IsWindowVisible(hwnd) != 0` and prefix match (`starts_with`) instead of substring match. Add unit tests verifying `"Agent Monitor ..."` matches while `"<folder> — Agent Monitor"`, `"lead — terminal · Agent Monitor"`, `"Usage · Agent Monitor"`, and `"Suggestions · Agent Monitor"` do not. | M24b.8a |

### Frontend Tasks (`am-app`)

| ID | Owner | Task | Acceptance Criteria |
|---|---|---|---|
| **M24b-F01** | FE | **Step 1a — Terminal & Input Isolation Refactor (no visible change):** Key `App::terms` by `(FloorId, String)` (never wipe other floors in `reset_view`/`restore_view`; prune closed floor in `close_tab`; unwatch hidden tab in `save_view`); per-agent `Open.history` in `engine_backend.rs`; `watched_extra` dirty fix in `fake/sim_more.rs`; wire `Backend::start_floor` in `bridge.rs`, `engine_backend.rs`, and `fake/backend.rs`. Tag all subscription events in `app/view.rs` with `window::Id`; introduce `ComposerOrigin`, `composer.drag_win`, `VoiceTarget`, and `(TabKey, String)` voice notes; fix `PopOut` to check `(p.floor, &p.agent)` and route input/resize/composer to `p.floor`; update main window `App::title` to `"Agent Monitor {ver} — {tab}"` (prefix `"Agent Monitor"`). | M24b.1a, M24b.1b, M24b.2a, M24b.2b, M24b.2c, M24b.8a |
| **M24b-F02** | FE | **Step 1b — Per-Tab Menu (`TabMenu::Tab(TabKey)`):** Add `on_right_press` in `app.rs::tab_area` and compact `⋯` trigger button in `screens/tabs.rs::bar` (adjusting `tab_title_max_chars_with_workflow` so `⋯` and `✕` never clip at 20 tabs). Render `TabMenu::Tab(key)` with `"Move to new window"` (disabled + tooltip when `main_visible_tab_count() <= 1`), `"Close tab · Ctrl+W"`, divider, `"Copy folder path"`, `"Show in Explorer"` (with M24-HF1 `open_folder_with` guard in `cfg!(test)` / `AM_DEMO`). | M24b.3a, M24b.3b, M24b.3c |
| **M24b-F03** | FE | **Step 2a — Reduced Floor Window UI & Context Refactor:** Create `moved_win.rs` (`MovedFloorWin`, `MovedModal`, `FloorWinMsg`, `OpenInMainTarget`, `fit_moved_window` using `win::monitors()` + `winstate::virtual_screen()`, `app.json` load/save under `lock_app_json()`). Refactor `screens/composer.rs` (`ComposerCtx` + `view_ctx`), `screens/floor.rs` (`terminal_canvas_ctx`, `state_cell_with`, `recovery_banner_with`), and `screens/recbar.rs` (`bar_for_floor`). Build `screens/floor_win.rs` per `window-move-m24.html` (wide + 460 px narrow, recording bar, floor header with working/idle & workflow flag, `↙ Move back`, `Open in main window ▸` menu, compact agent list, live terminal with per-window Find & PopOut, full M23a composer, window-local close modals). | M24b.4a, M24b.4c, M24b.7a, M24b.7c |
| **M24b-F04** | FE | **Step 2b — Move, Rejoin, Quit & Secondary-Window Lifecycle:** Create `app/update/moved_win.rs` and wire `App::view(win)`, `App::title(win)`, `App::update`, `App::apply_floor`, `appcapture.rs` (`AppWin::Moved` + S12 hidden open), `screens/tabs.rs` (hide moved tabs from strip, keep `N of 20 tabs`, 2 s rejoin highlight, `TabMenu::Moved` chip dropdown, `TabMenu::More` moved indicator, `QuitWithMoved` modal), `app/view.rs` (title-bar moved-folders chip), `popout.rs` (`popout_sync` visible-in-any-window), and `media.rs`/`assist.rs` (`GoToRecording`/`AssistOpenPanel` rejoin). Ensure moving active tab activates a remaining main tab; moving background tab calls `start_floor`; closing moved window rejoins in original slot; `Ctrl+W` closes folder with local confirmation; closing main shows `QuitRecording` first else `QuitWithMoved` once, then flushes places & exits. | M24b.4a, M24b.4b, M24b.5a, M24b.5b, M24b.5c, M24b.6a, M24b.6b, M24b.6c, M24b.7d |
| **M24b-F05** | FE | **Step 2c — Multi-Window & Isolation Automated Tests (`app/moved_win_tests.rs`):** Full FakeBackend & unit test suite covering all automated criteria in §9. | M24b.1–M24b.8 |

### Verification Tasks (Tester & Reviewer)

| ID | Owner | Task | Acceptance Criteria |
|---|---|---|---|
| **M24b-T01** | TST | Automated suite: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy -p am-engine --no-default-features --all-targets -- -D warnings`, `cargo test -p am-core`, `cargo test -p am-engine --test floors -- --test-threads=1` + engine regression tests, `cargo test -p am-app --bins` (verify zero `explorer.exe` launches!). | All automated `M24b.*` |
| **M24b-T02** | TST | Multi-window smoke verification (`AM_DEMO=1` and/or real engine with 2+ temp folders): right-click & `⋯` per-tab menu (enabled & single-tab disabled), move 1 & 2 folders out, verify title-bar chip, narrow 460 px floor window, typing/composer in moved window vs main window, close moved window -> exact slot rejoin + 2 s highlight, `Ctrl+W` inside moved window, close main with moved windows -> Quit dialog, restart -> all tabs back in main in order, remembered geometry on re-move. Write `app/docs/test-report-m24b.md`. | M24b.3–M24b.8 (visual & live Iced daemon) |
| **M24b-R01** | REV | Code review against `app/docs/plan-m24b.md`, `app/docs/architecture.md`, and `M24b.*` acceptance criteria (including static check: zero `am_core`/`am_engine` imports in `screens/floor_win.rs`, zero unguarded `explorer.exe` spawns, zero cross-window input paths, `TabStore::save` lock hygiene, non-Windows / `--no-default-features` safety). Write `app/docs/review-m24b.md`. | All `M24b.*` |

---

## 9. Acceptance Criteria & Test Matrix

### 9.1 Acceptance Criteria (`M24b.*`)

| Code | Criterion | How Verified |
|---|---|---|
| **M24b.1a** | `App::terms` is keyed by `(FloorId, String)`; two open floors both containing `"lead"` display independent terminal snapshots simultaneously without overwriting each other. | `moved_win_tests.rs` (`same_agent_id_lead_terminals_stay_isolated_across_two_floors`) |
| **M24b.1b** | Switching tabs in the main window does NOT clear terminal snapshots of open moved floor windows; closing a floor prunes only that floor's snapshots. | `moved_win_tests.rs` |
| **M24b.2a** | Keyboard typing, terminal paste, shortcuts (`Ctrl+L`, `Ctrl+W`, `Ctrl+Tab`, `Ctrl+T`, `Ctrl+1..9`, `Esc`), and composer Edit/Send/Steer/Cancel/Paste/Pick in Window B NEVER reach Window A's agent, composer, modals, or tabs (and vice versa). | `moved_win_tests.rs` (`key_shortcut_and_composer_in_window_b_never_reach_window_a`) |
| **M24b.2b** | File/folder drag-over highlight and `FileDropped` in Window B highlight and attach ONLY to Window B's selected agent draft, never Window A's (and drops on Usage/Overlay are ignored). | `moved_win_tests.rs` (`file_drop_and_hover_in_window_b_never_touch_window_a`) |
| **M24b.2c** | Voice dictation (`KeyDown`/`KeyUp`/`MouseDown`/unfocus/`VoiceEvent::Text`) initiated in Window B targets Window B's `(TabKey, selected)` draft and note only — even when Window A has an agent with the same id (`lead`) selected; unfocusing Window A does not abort Window B's recording. | `moved_win_tests.rs` (`voice_dictation_in_window_b_lands_in_window_b_not_window_a`) |
| **M24b.3a** | Per-tab menu opens on right-click (`on_right_press`) OR clicking the tab's `⋯` button, showing `"Move to new window"`, `"Close tab · Ctrl+W"`, `"Copy folder path"`, and `"Show in Explorer"`. At 20 tabs with M23.6 + M24a + M17 badges, `⋯` and `✕` do not clip. | `screens/tabs.rs` + `moved_win_tests.rs` + `M24b-T02` |
| **M24b.3b** | When only 1 tab is visible in the main window, `"Move to new window"` is disabled with tooltip `"Only tab open — open another folder to move one out"`, and dispatching `MoveTabToWindow` is a safe no-op. | `moved_win_tests.rs` (`move_to_new_window_disabled_and_refused_on_only_main_tab`) |
| **M24b.3c** | `"Copy folder path"` copies the exact folder path; `"Show in Explorer"` validates existence and is guarded in `cfg!(test)` / `AM_DEMO` (zero real `explorer.exe` spawns during tests/demo, real File Explorer in production). | `moved_win_tests.rs` (`tab_menu_copy_path_and_guarded_show_in_explorer`) |
| **M24b.4a** | Moving a tab opens a reduced floor window titled `"<folder> — Agent Monitor"` (no tab bar, no sidebar) with folder status pill, M24a workflow flag, **Move back to main window**, **Open in main window ▸**, compact agent list (responsive at 460 px), live terminal, full M23a composer, and recording bar when recording in that folder. | `moved_win_tests.rs` (render wide + 460 px narrow + recording) + `M24b-T02` |
| **M24b.4b** | Moving an unstarted background-restored tab calls `Engine::start_floor` (starting its agents) without changing `AppState.active` in `app.json`. Moving the active main tab immediately activates a remaining non-moved main tab so `AppState.active` is never a moved folder. | `am-engine/tests/floors.rs` + `moved_win_tests.rs` |
| **M24b.4c** | Main window hides moved tabs from the tab strip, keeps `"N of 20 tabs"` unchanged, displays `"1 folder in another window"` / `"N folders in other windows"` chip with focus dropdown, skips moved tabs on `Ctrl+Tab`, and focuses the moved window if that folder is re-opened via `OpenFolderGo`. | `moved_win_tests.rs` |
| **M24b.5a** | Closing a moved floor window (`CloseRequested(win)` or **Move back**) returns the folder to its **exact original index** in the main tab bar (e.g. slot 1 of 4), brings it to front with a 2 s accent highlight, preserves the selected agent, and leaves all agents and any running recording uninterrupted (zero `close_floor`, zero `MeetingStop`). | `moved_win_tests.rs` (`rejoin_preserves_exact_original_tab_order_and_keeps_agents_running`) |
| **M24b.5b** | Clicking a folder-scoped item in **Open in main window ▸** (Board, Plan, Workflow, Ask me, Chat, Memory & Skills, Guardrails, Meetings) rejoins that folder to main, switches to the requested screen/tab, and focuses main; clicking **Settings & Providers** opens `Screen::Providers` in main and focuses main without closing the moved window. | `moved_win_tests.rs` |
| **M24b.5c** | Pressing `Ctrl+W` inside a moved floor window triggers close-folder confirmation (`MovedModal::CloseTab` or `MovedModal::CloseRecording`) rendered inside THAT window; confirming closes that folder and window without affecting main's active tab or modals. | `moved_win_tests.rs` |
| **M24b.6a** | Closing the main window (`CloseRequested(main_win)`) while moved windows are open shows `Modal::QuitWithMoved` listing the moved folders and active counts; Cancel keeps everything open; Quit flushes geometries and exits cleanly. | `moved_win_tests.rs` (`close_main_with_moved_windows_shows_one_quit_confirmation`) |
| **M24b.6b** | If a meeting recording is running when closing the main window with moved windows open, `Modal::QuitRecording` asks first (M10-F03), and confirming `QuitStop` quits cleanly once the recording stops without a second dialog. | `moved_win_tests.rs` |
| **M24b.6c** | After an app restart, all folders reopen as tabs in ONE main window in the exact saved order with a non-moved front tab (no detached-window restore on restart). | `am-engine/tests/floors.rs` + `moved_win_tests.rs` |
| **M24b.7a** | Moved window size and position are remembered per folder in `app.json` (`movedWindows`, case/separator-insensitive via `same_folder`) and reused the next time that folder is moved; pre-M24b `app.json` loads cleanly. | `am-core/src/appstate.rs` + `moved_win.rs` tests |
| **M24b.7b** | Engine `TabStore::save` preserves `movedWindows` in `app.json` under `lock_app_json()`. | `am-engine/tests/floors.rs` (`tab_store_save_preserves_moved_windows`) |
| **M24b.7c** | Saved moved-window geometry is clamped to `(MOVED_MIN_W=460, MOVED_MIN_H=420)`..screen size, and off-screen coordinates (unplugged monitor / L-shaped multi-monitor dead corner) reset position to `None` (Centered) using `win::monitors()` / `winstate::virtual_screen()`. | `moved_win.rs` unit tests |
| **M24b.7d** | `AppCapture` (`hide_app_from_capture`) covers all open moved floor windows (including S12 open-hidden-until-HWND when a Realtime recording is active), and `PopOut` stays open while its floor is visible in main OR any moved window (with floor-scoped `is_popped` and input routing). | `moved_win_tests.rs` + `popout_tests.rs` |
| **M24b.8a** | Second launch of Agent Monitor focuses the main window (`"Agent Monitor ..."`), never a moved floor window (`"<folder> — Agent Monitor"`), pop-out, usage, or overlay window. | `single_instance.rs` unit tests + `window_tests.rs` |

### 9.2 Automated & Manual Test Plan

| Layer | File | Concrete Tests |
|---|---|---|
| **`am-core` unit** | `appstate.rs` | `moved_windows_defaults_empty_and_roundtrips_with_same_folder`; pre-M24b JSON compatibility; unknown `extra` keys preserved. |
| **`am-engine` unit** | `single_instance.rs` | `title_matches_prefix_matches_main_and_rejects_moved_popout_usage_overlay`. |
| **`am-engine` flow** | `tests/floors.rs` | `start_floor_starts_background_floor_without_changing_saved_active_tab`; `tab_store_save_preserves_moved_windows_in_app_json`. |
| **`am-app` unit** | `moved_win.rs` | `fit_moved_window_clamps_minimums_maximums_and_drops_offscreen_on_unplugged_or_l_shaped_monitors`; `save_and_load_moved_place_roundtrip_preserves_other_app_json_keys`. |
| **`am-app` UI / FakeBackend** | `app/moved_win_tests.rs` | 1. `same_agent_id_lead_terminals_stay_isolated_across_two_floors` (two floors both streaming `"lead"` simultaneously; main tab switch does not wipe moved window's `"lead"`).<br>2. `key_shortcut_and_composer_in_window_b_never_reach_window_a` (terminal key, paste, composer edit/send/cancel, `Ctrl+Tab`, `Ctrl+T`, `Ctrl+L`, `Esc`, `Ctrl+W` in Window B never touch Window A).<br>3. `file_drop_and_hover_in_window_b_never_touch_window_a` (hover & drop in Window B attach only to Window B's draft; drops on Usage/Overlay ignored).<br>4. `voice_dictation_in_window_b_lands_in_window_b_not_window_a` (shortcut & mic button in Window B with both windows on `"lead"`; unfocusing Window A does not stop Window B's voice; `VoiceEvent::Text` lands strictly in Window B).<br>5. `move_to_new_window_disabled_and_refused_on_only_main_tab` + `tab_menu_copy_path_and_guarded_show_in_explorer`.<br>6. `moving_active_tab_switches_main_to_neighbour_and_moving_bg_tab_uses_start_floor` (asserts `FakeBackend::started_floors` vs `activated_floors`).<br>7. `rejoin_preserves_exact_original_tab_order_and_keeps_agents_running` (4 tabs `[0,1,2,3]`; move #1 and #3; close #1 -> back at index 1 with 2 s highlight; close #3 -> back at index 3; zero `close_floor`).<br>8. `ctrl_w_in_moved_window_confirms_and_closes_only_that_folder` (active agents + recording variants).<br>9. `close_main_with_moved_windows_shows_one_quit_confirmation` + `close_main_with_recording_and_moved_windows_asks_recording_first`.<br>10. `open_in_main_rejoins_folder_screens_and_keeps_moved_for_providers` + `go_to_recording_rejoins_moved_recording_folder`.<br>11. `popout_stays_open_for_moved_floor_routes_input_to_popout_floor_and_is_popped_is_floor_scoped`.<br>12. `app_capture_hides_moved_floor_windows_and_opens_hidden_during_realtime_recording`.<br>13. `all_moved_window_states_draw_without_panic_at_wide_and_narrow_460px` (starting, wide, 460 px narrow, Open-in-main menu open, recording bar, local modals, main titlebar chip + `TabMenu::Moved` + `Modal::QuitWithMoved`). |
| **Manual / Live Iced Smoke** | `M24b-T02` | Launch `AM_DEMO=1` (and real engine on 2 temp folders): exercise real OS windows, drag/resize moved window -> close -> re-move to verify remembered placement, verify taskbar icon & titles, verify single-instance second launch focuses main window, capture dark/light screenshots for `test-report-m24b.md`. |

---

## 10. Non-Goals (Zero Scope Creep)

Explicitly **out of scope** for M24b:
- M23b / M23c / M23d (agent sleep/wake, session resume spikes, job handoff, orchestrator auto-switch).
- Full multi-tab secondary windows (own tab bar, own sidebar, dragging tabs between windows).
- Restoring detached windows across app restarts (settled NO in Decision D2).
- `web-app` multi-window parity.

---

## 11. Open Questions (with Recommended Defaults)

All major decisions (D1–D3, D6, D9, OQ4) are already settled. Only **two small UX details** remain; unless you ask to change them, implementation proceeds on the recommended defaults:

| # | Question | Recommended Default |
|---|---|---|
| **M24b-OQ1** | **Clicking a folder-scoped screen in `Open in main window ▸` (e.g. Board, Chat, Workflow, Guardrails):** Should it **rejoin** the folder back to the main window, focus main, and open that screen (so a folder is never open in two windows at once), or try to display the folder in both windows simultaneously? | **Rejoin + focus main + open screen** (app-wide **Settings & Providers** keeps the moved window open and simply focuses main on `Screen::Providers`). Keeps single-owner-per-floor invariants airtight with zero state divergence. |
| **M24b-OQ2** | **Per-tab `⋯` trigger visibility:** Show the small `⋯` button on every main tab (matching `window-move-m24.js` State 1) in addition to right-click anywhere on the tab, or right-click only? | **Both right-click and compact `⋯` button** (matches the approved mockup `window-move-m24.html` & makes "Move to new window" discoverable without guessing right-click, while keeping `✕` unclipped at 20 tabs). |
