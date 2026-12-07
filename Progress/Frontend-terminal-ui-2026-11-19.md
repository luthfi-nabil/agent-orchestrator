# Frontend (terminal and UI polish) - 2026-11-19

Crate am-app only. Not committed. `cargo test -p am-app -- --test-threads=1`: 322 passed; clippy `-D warnings` and `fmt --check` clean. Demo build (AM_DEMO=1) starts and stays up. I could not see the screen: visual checks below.

## Done

1. **Terminal scroll** (`term.rs`): wheel (already existed), new scrollbar on the right edge (draggable thumb, click on track jumps), clickable "Bottom" pill while scrolled back, Shift+PageUp/PageDown/Home/End. Pure helpers `thumb` and `scroll_for_thumb` have unit tests.
2. **Dock** (`uiprefs.rs`, `app.rs::build_panes`, `screens/popout.rs`): "Bottom | Right" switch in the terminal bar of the agent view; the split axis changes (Horizontal / Vertical). Saved in `%APPDATA%\AgentMonitor\ui.json` key `term_dock` (UI-owned file, other keys kept; not written by tests or the demo).
3. **Pop-out and dock back** - design chosen:
   - `main.rs` uses `iced::daemon` (not `application`); it opens the main window itself and stores `App.main_win`. Quit still goes through `iced::exit()` after the recording check.
   - `App.popout: Option<PopOut { win, floor, agent, grid, focused }>`. `TermPopOut(agent)` opens a second window (or re-points the open one); `TermDockBack` or closing the window closes it.
   - The PTY stays owned by the engine. New `Backend::watch_terminal_extra` (default no-op; implemented in `engine_backend.rs` and the fake) makes the adapter stream a second agent's screen. The window only draws the snapshot and sends keys via `PopKey` -> `Backend::term_input`.
   - The popped canvas has its own messages (`PopKey`, `PopFocus`, `PopResized`, `PopPaste`) so keys, size and focus never mix with the main window's terminal. Own grid size kept (`select()` uses it).
   - While popped, the agent view, detail Terminal tab and drawer show a "Dock back" panel instead of the terminal.
   - A window event now carries its window id (`WindowResizedIn`, `WindowFocusIn`, `CloseRequested`). Main-window position/maximised polling uses `main_win`.
   - Another tab in front, or the agent gone: the window closes (`popout_sync`, run after every update).
   - Not remembered across restarts (only the dock is). Find (Ctrl+Shift+F) is not offered in the window.
4. **Menu button text centred** and **5. button alignment**: Iced buttons put content at the top; `ui::vcenter` now wraps content of every fixed-height button (btn, btn_sm, btn_lg, segmented, sidebar items, tab menu items, provider rows, composer and chat send/add buttons). The "⋯ n" and "+" tab-bar buttons use btn_sm.
6. **No overflow**: agent row cells clip and the name is cut at 24 chars; terminal bars (pane, drawer, detail, window) put identity in a clipped Fill area and the buttons in a thin horizontal scroller; detail header name block clipped (name 40 chars, subline 110).

## Tests added
`app/popout_tests.rs` (dock axis, pop out / switch / dock back, close request, own size and focus, tab change closes, views in both windows), `uiprefs` (3), `term` (2).

## Visual checks for the user
- Agents screen: terminal bar shows "⬓ Bottom / ◧ Right / ⧉ Pop out"; Right puts the terminal beside the list; restart keeps the side.
- Pop out: second window opens with that agent's live screen; typing works; composer works; "Dock back" or the X returns it; the agent view shows the Dock back panel meanwhile; resizing the window resizes the CLI.
- Terminal with long output: scrollbar appears, drag it, wheel, "Bottom" pill, Shift+PageUp.
- Buttons (Find, Clear, "⋯ n", "+", sidebar items, Send): label vertically centred.
- Shrink the window to 1100 px, Right dock, long agent names/roles: nothing draws over neighbours.
- Closing the main window with a terminal window open still quits (recording prompt unchanged).

## Not done / notes
- Hardcoded files other agents edit (am-engine, am-media) untouched.
- Detail screen tab bar buttons (own `button(column![..])`) were already centred by a fixed container.
