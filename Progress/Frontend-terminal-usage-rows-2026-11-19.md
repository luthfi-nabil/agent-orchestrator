# Frontend (UI fixes: dialogs, skip icon, terminal scroll, composer, rows, Usage) - 2026-11-19

Agent: Frontend Developer (UI fixes), temp. Crate am-app only; am-engine / am-core / am-term not changed. Not committed.
Build folder `app\target-fe-usage` (deleted at the end).

## Done

1. **Edit agent: Save / Cancel not visible.** Root cause as diagnosed: the dialog was one `container.max_height(760)` with a shrink-height scrollable, so the footer was pushed off a short window. Now `tabs::scrollable_dialog_frame` (fixed outer height from `ui::modal_height(window height, cap)`, header and footer outside, body in a `Fill` scrollable) is used by the New/Edit agent form, the shortcut sheet, the Automations forms, the meeting start dialog and the fleet.json dialog. (Most of this was already in the working tree from an earlier pass; I checked every dialog, the other ones are short and fixed.) I looked at the real window at 900 px: header, body scroll and footer (Cancel, Create agent) all show.
2. **Skip permissions icon.** `skip::skip_badge` now draws only a warning icon (`⚠`, `⚠*` while a changed setting waits for a restart) with a tooltip ("skip permissions. Runs with <flag>. Source: ..."). No icon and no text when the agent does not skip. Used on agent rows, the terminal bar and the detail header.
3. **No "orchestrator" / "temp" label** on agent rows, the detail header or the fleet table (a temp's row still says `objective · from <who>` in the sub line; the Orchestrator group heading stays).
4. **Row highlight covers the full row.** The row is now a `stack`: the select button spans the whole row width (the cells have a right padding of the action column), the Open / Archive / Stop buttons sit on top at the right. Hover and selected highlight reach the right edge; the buttons still take their own clicks.
5. **Terminal scrolling.** What I verified: (a) the real PTY path works: a new engine test (`engine_backend::tests::a_real_terminal_snapshot_carries_scrollback_the_ui_can_scroll`) runs 150 lines in a real PTY and the snapshot the UI gets holds the history; real Claude Code (haiku) in a PTY also keeps its scrollback (97 lines after 120 numbers, normal screen, not alt screen). (b) In the demo build (AM_DEMO) the wheel scrolled, the "Bottom · N back" pill and the thumb showed. Root causes found and fixed in `term.rs`:
   - **Shift+PageUp / PageDown could never go further than one page.** Pressing the Shift key on its own reset the view to the bottom (`state.scroll = 0` ran before the key was checked for the CLI). Now only a key that is sent to the CLI snaps back.
   - **Small wheel steps were lost** (a touchpad or smooth wheel gives fractions of a line; they rounded to 0). A remainder is kept now (`wheel_steps`).
   - **A full-screen CLI (alternate screen: no scrollback in the emulator, e.g. Gemini, Antigravity, OpenCode, Codex)** gave nothing to scroll at all. `TermSnapshot` has a new field `alt_screen` (from `am_term::Snapshot::alt_screen`, already there). On the alternate screen the wheel is sent to the CLI as arrow keys (3 per notch), like other terminals' "alternate scroll".
   - I could **not** run the real engine in the app window: the app allows one instance and the user's own copy is running (a second start exits). So the real-window result is for the user to confirm (list below).
   - Tests that would have failed before: `term::tests::shift_page_up_walks_back_page_by_page_and_a_bare_shift_does_not_reset`, `small_wheel_deltas_add_up_instead_of_rounding_away`, `on_the_alternate_screen_the_wheel_goes_to_the_cli_as_arrow_keys`; plus wheel, scrollbar track/thumb and Bottom pill tests that feed real iced events to the canvas.
6. **Composer box resizable.** A grip (thin bar) above the text box: drag up to grow, down to shrink, double click goes back to growing with the text. Min 30 px, max 420 px and half of the window. The text scrolls inside the box. The height is saved in `%APPDATA%\AgentMonitor\ui.json` key `composer_h` (not written by tests or the demo). While the grip is held a transparent layer covers the window so the drag follows the pointer anywhere (also in the terminal window).
7. **Usage window.** New `screens/usage.rs`. Providers screen: a compact "Usage" panel (one line per provider: state chip live / stale / no reading / n/a, and its fullest window "5 hour: 52% used · 48% left (fullest of N windows)") and a **Usage** button. The button opens (or focuses) a separate window (`usage_win`, same multi-window machinery as the terminal pop-out) with one block per provider: plan, state, per window (and per Antigravity model group) a meter, used %, remaining %, reset time (`resets in ... · wall clock`), stale ("read N min ago"), n/a with the reason (not logged in, not installed, read failed, reports no limits), and for providers whose agents report tokens the tokens and cost labelled "est." (sum over the front folder's agents of that provider; "no token figures" when none). It reads the same state as the Guardrails limits, so it stays live with the floor updates. No engine change.
8. **Tags no longer wrap** into tall boxes (`ui::tag` is one line; the cell clips it). Fixes the "5h 52%" tag that wrapped in the provider cell.
9. **Test isolation:** `App::new` no longer reads the user's `ui.json` in tests (one dock test failed on this PC because the user's saved dock is Right).

## Tests
`cargo test -p am-app -- --test-threads=1`, clippy `-D warnings`, `fmt --check`: see the last line of this file.
New: `app/usage_tests.rs` (usage window open/focus/close, collect with live / stale / error / over 100 %, composer drag and limits, dialog never taller than the window, rows and detail draw with and without skip), `term.rs` (6 event-level tests), `uiprefs` (composer height), `engine_backend` (real PTY scrollback).

## Visual checks for the user (I could see the demo build only)
- Real agent with long output (Claude Code): wheel over the terminal, drag the scrollbar on the right edge, Shift+PageUp several times in a row (it must go further each time), the "Bottom" pill, typing snaps back to the bottom.
- An agent on a full-screen CLI (Gemini, Antigravity, OpenCode, Codex): the wheel moves its own list or screen.
- Edit agent on a short window (about 600 px high): Save and Cancel always visible, the body scrolls.
- Agent rows: hover and select cover the Open button area; a skipping agent shows only the warning icon; no "orchestrator" / "temp" words.
- Composer: drag the grip, close and reopen the app, the height is kept; double click on the grip resets.
- Providers > Usage and the Usage window: figures match the Guardrails screen; it updates while open; close with Close or the window X.
- I moved and resized the user's own running Agent Monitor window by mistake once while looking for my demo window (it is at 50,50, 1400x900 now). Nothing else of it was touched.

## Result
`cargo test -p am-app -- --test-threads=1`: 358 passed. `clippy -D warnings` (am-app, all targets): clean. `fmt --check`: clean for am-app; it still lists am-engine files (activity.rs, lib.rs, model_detect.rs, session.rs) that another agent is editing: not mine. `target-fe-usage` deleted.
