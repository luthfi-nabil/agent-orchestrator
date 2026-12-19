# Review: milestone 11 (meeting assist, Realtime, Feature 19)

Reviewer: m11-review (Opus 5.5), 2026-12-17, card AMN-51. Read-only on product code.
Scope: the uncommitted tree, against `plan-m11.md` (design section 2, criteria section 5, user decisions section 11),
`spike-live.md`, `spike-overlay.md` and `architecture.md`. Work read: Backend B02-B07, Frontend F02-F06
(`Progress\*-2026-12-16.md`).

## Verdict: BLOCKED

Three must-fix defects:
- Two are in the context refresh (F19.8b). In a long meeting the refresh will run, and each defect can stop the
  suggestions.
- One is a privacy switch that does nothing (plan 2.10).

Everything else is built as planned. The rest of the findings are should-fix.

## Must-fix

### M11R-1: a refresh after the 10-minute login cache has expired stalls the assistant as "process ended"
- Where: `am-engine/src/assist.rs` `assist_refresh` (stop_session, forget_session, start_session) and `assist_watch`
  step 3 (`if self.cfg.start_sessions && !alive && seen { ... StallReason::Exited ... sticky }`).
- How it happens: `start_session` (`session.rs`) starts a login check on a helper thread when the cached login
  result is older than `CACHE_TTL` (10 minutes, `provider_login.rs`). A refresh comes at 70 % context or after 60
  updates, which is well past 10 minutes in a real meeting. While that check runs, `rt.session` is `None`, so
  `alive()` is false. `run.session_seen` is still true from the old process. The next `assist_watch` (within 250 ms)
  therefore records a sticky `Exited` stall. The panel says "the process ended" and the suggestions stop until the
  user presses "Start again". This breaks F19.8b ("suggestions go on after it").
  `assist_restart` and the backup switch do not hit this, because they reset `session_seen` and `began`. The flow
  test `assist_flow.rs` (refresh at 75 %) does not hit it either, because its login result is cached or not
  required.
- Fix: in `assist_refresh`, set `session_seen = false` and `began = Instant::now()` on the run, as
  `assist_start_agent` does. Also skip step 3 while `run.refreshing && rt.login_checking`. Add a flow-test step that
  invalidates the login cache (`self.login.invalidate`) before the refresh. It should assert that no
  `assist-stalled` line is logged and that the state goes CatchingUp → Listening.

### M11R-2: the old context figure starts a second refresh, and possibly a loop
- Where: `assist.rs` `assist_watch` step 6 (`core::needs_refresh(pct, updates)` with
  `pct = rts[agent].context_pct`) and `assist_refresh`.
- How it happens: `Runtime.context_pct` is set only by a status line (`runtime.rs`, `Telemetry::Status`) and
  cleared only by a `clear` hook (`runtime.rs`, `source == "clear"`). `stop_session` and `start_session_now` leave
  it unchanged. After the refresh restarts the process, the new brief is delivered and the agent is idle. If no new
  status line has arrived by then, `context_pct` still holds the old value above 70 %. `needs_refresh` is true
  again, and the process is restarted again. This repeats until a status line comes in before the idle tick. On
  Claude Code, the `Stop` hook and the status line are separate telemetry events, so this ordering is possible.
  Providers that send no figure are not affected. The flow test does not deliver the new brief, so it cannot see a
  second refresh.
- Fix: in `assist_refresh`, before `start_session`, clear `rt.context_pct` (and `rt.tokens` / `rt.cost_usd`, as
  the clear hook does). Alternatively, ignore a context figure that is older than the brief. Extend the 75 % flow
  test: deliver the new brief, go idle with no new status line, and assert exactly one `assist-refresh` in the log.

### M11R-3: the "Hide the whole Agent Monitor window from screen sharing" switch does nothing
- Where: `am-core` `AssistSettings.hide_app_from_capture`, `am-app/src/screens/media.rs` (the settings row),
  `app/update/media.rs` (`MediaMsg::AssistHideApp`). Nothing in `am-app` or `am-engine` reads the value.
  `win::set_exclude_from_capture` is called only for the overlay (`overlay.rs` `overlay_apply_capture`).
- Why it must be fixed: plan 2.10 (user question U7) describes a privacy control. A user who turns it on before
  sharing the whole screen still shows the live transcript and the suggestions of the main window to the call.
  The setting says the opposite of what happens.
- Fix (small, UI only): in `overlay_sync`, or a sibling `app_capture_sync` called from `App::update`, get the
  main window's handle once (`window::raw_id` on `main_win`). Call `win::set_exclude_from_capture(main, true)`
  while `recording && realtime && hide_app_from_capture`, and `false` otherwise (also when the recording ends).
  Read it back as the overlay does. Add a UI state test. Alternatively, hide the settings row until it is built,
  and say so in the plan.

## Should-fix (ranked)

1. **S1: after the 10 s timeout, the live pass can still write.**
   - Problem: `meeting.rs` `live_gone` calls `pass.cancel()` after `LIVE_LEAVES` and lets the final pass start
     without a join. `live.rs` `Runner::write` never checks `cancel`. A thread that is late, rather than dead,
     can finish its loop iteration and append a `pass: live` line after the final pass has replaced
     `transcript.jsonl`. Plan risk 14 says the thread is "stopped and joined".
   - Fix: return early from `Runner::write` when `cancel` is set. Keep the `JoinHandle` and join it from a
     throw-away thread, or keep polling it, so the engine never waits.
2. **S2: there is no size limit on the assistant's outbox file.**
   - Problem: `router.rs` `route_file` reads the whole file, and `assist_intake_route` / `Reply::from_text`
     parses it on the engine thread. An untrusted, runaway assistant can make that file very large.
   - Fix: in `assist_intake_route`, check `metadata.len()` before parsing, for example against 64 KB (the
     connections requests use 16 KB). Over the limit, call `fail_outbox(sender, path, "the answer is too large")`.
3. **S3: a suggestion that arrives during the 30 s teardown gets `t = 0`.**
   - Problem: `assist_intake.rs` `assist_take_in` uses `self.meetings.live_clock().unwrap_or(0.0)`. After the
     stop, `rec` is gone, so the answer to the last turn is saved at 00:00. That is wrong on the past-meeting page
     and in the doubles window.
   - Fix: keep the last clock, for example in `upd.last_t1` or as an end time stored on `Run` at stop, and use it
     as the fallback.
4. **S4: blocking waits on the engine thread during a meeting.**
   - Problem: `spawner.rs` `finish_temp_process` sleeps up to 3 s (30 × 100 ms) and `remove_temp` up to 0.5 s.
     M11 calls them while a recording runs: the backup switch, "Start again" and the end. The live pass is not
     affected (it has its own thread), but events, the UI and other floors freeze for that time. This is an older
     pattern; `architecture.md` section 5 forbids it.
   - Fix: poll `is_exited` across ticks, or do the wait on a helper thread.
5. **S5: `digest.md` is deleted at teardown.**
   - Problem: plan 2.4 and 2.5 say the assistant's folder is kept, with `digest.md` "so a tester can see what it
     was told". `remove_temp` deletes the agent folder (`remove_dir_all`), so the digest is gone after the
     meeting.
   - Fix: also write the digest into the meeting folder (for example `assistant-digest.md`, newest wins), or
     correct the plan text.
6. **S6: "Start again" logs no `assist-start`.**
   - Problem: `assist_restart` sets `refreshing = true` to get the refresh input, and `assist_start_agent` logs
     `assist-start` only when `!assist_refreshing()`. The log then has `assist-stalled` and no new start (F19.8d
     completeness).
   - Fix: pass "include refresh input" as an argument instead of borrowing `refreshing`.
7. **S7: the "no answer" check uses a stale time.**
   - Problem: in `assist_watch` step 5, `t` was read before `awaiting_since` is cleared. A turn that took more
     than 180 s and has just come back is still stalled as `NoAnswer`. It clears at the next answer, so the harm
     is a false message in the panel.
   - Fix: skip the elapsed check in the branch that clears the wait.
8. **S8: two writers of `app.json` across threads.**
   - Problem: `overlay.rs` `save_place` (UI thread) loads, inserts `overlay` and saves the whole file.
     `TabStore::save` (engine thread) does the same. The B07 fix stops the engine from writing a stale `overlay`.
     However, a tab change that the engine writes between the UI's load and save is lost until the next engine
     save. The window is a few milliseconds.
   - Fix: have the UI send the place to the engine as one setting command, so there is one writer. Or take one
     process-wide lock around both read-modify-write sequences.
9. **S9 (nit): `let _ =` with no comment.**
   - Problem: `assist_intake.rs` `assist_refuse_agent_requests` has `let _ = message::move_file(...)` and
     `let _ = atomic_write(... .note.txt)`. This breaks the `architecture.md` "Errors" rule.
   - Fix: use `note_err` instead.
10. **S10 (nit): the dialog wording.**
    - Problem: `assist.rs` (UI) says "Live transcript only: nothing leaves this PC". With the milestone 10 notes
      tick on, the final transcript still goes to the notes temp after the meeting.
    - Fix: say "nothing leaves this PC during the meeting", or name the notes tick.

## Checked and correct (the focus list of the brief)

- **Live pass threading.** `LivePass` runs one helper thread (`am-live-pass`). The engine only calls `poll_live`,
  which uses `try_recv` and joins only after `Ended`. The voice detectors are built on that thread.
  `MediaService::start_pass` does no model work under the media lock, and `preload` is a channel send.
- **One writer of `transcript.jsonl`.** The live lines are appended by the thread only. `begin_finish` stops it,
  and `tick_finishing` waits for `live_gone` before the final pass starts. The 10 s fallback is S1.
- **Cancel and stop at the recording end.** `stop` and `cancel` are atomics. At the end the thread cancels the
  `Live` priority, so the final pass is not delayed, and sends `Ended`. `close` cancels it and ends the ticket.
- **Chunker cut and overlap** (`StreamChunker`). A piece ends at a 0.5 s pause or at 12 s. A cut at the cap
  falls in the quietest 0.1 s of the last 3 s, never leaving less than 2 s, and the next piece starts 0.25 s
  earlier. `push_piece` allows overlap only after a capped piece. A short piece waits up to 3 s to be joined.
  Silence never becomes a piece. The cap loop always moves forward (at least 1.75 s per cut).
  `trim_overlap` removes the repeated words and never empties the text.
- **Send rule and the `meeting` queue item.** An update is built only when the assistant is alive, idle, has
  nothing in flight, has an empty queue and is in the `Listening` or `Paused` state. A waiting permission prompt
  is a stall, so nothing is sent, and the queue's `can_deliver` blocks delivery as well. One update at most,
  holding all pending speech, cut at 6,000 characters. The item has source `app` and kind `meeting`, is never
  merged with messages, and is delivered as a prompt. A floor change alone sends nothing.
  `core::send_decision` matches plan 2.6 (Fast and Calm).
- **The assistant starts outside the temps switch and cap.** `start_temp_with` does not check the switch.
  `running_temp_count` and `FloorView.running_temps` skip `is_assist()`.
- **Exemptions are keyed on the duty, not the name.** Every exemption tests `AgentRecord::is_assist()` (budget
  counting and pause, the breaker's `apply_trip` with only `storm`, `on_outbox_routed`,
  `on_turn_finished_screen`, the guard's `loop`). No code tests the name "Meeting assistant".
- **Stall, Start again and the backup.** Every reason of plan 2.9 is detected (not logged in, brief unconfirmed,
  exited, permission prompt, no answer after 180 s, storm, usage limit with reset time, other start error).
  The backup is tried once (`backup_tried`). If the backup is also at its limit, the result is a stall, not a
  loop. Except for M11R-1 and M11R-2.
- **The router's `meeting` address and the refusals.** `assist_intake_route` runs before `MessageDraft::parse`.
  Only the assistant may write to `meeting`; any other sender is refused. The assistant's mail to an agent,
  `user`, `broadcast` or `lead`, and its `done`, is refused with the plan's sentence. Its spawn requests and agent
  requests are refused and logged. `meeting` is a reserved name.
- **Checks on the assistant's untrusted output.** At most 5 suggestions. An unknown kind becomes `info`. Text is
  cut at 240, the topic at 160 and the quote at 200. Unknown card keys and agent ids (archived agents and the
  assistant included) are dropped. Empty text is dropped. Doubles within 5 minutes by text, or by kind and cards,
  are dropped, and dismissed ones count. A `work` that names another meeting is refused. Bad JSON waits 1.5 s,
  then goes to `.failed`. Size: S2.
- **The `live` block writers in `meeting.json`.** It is written only through `Meetings` (`tick_live`,
  `update_live`, the start) on the engine thread, uses `get_or_insert_with`, and is saved only on change.
- **`TabStore::save` and the `app.json` merge.** It loads the file from disk, writes the engine's own keys and
  only the `extra` keys it changed, so `overlay` survives. Test `tab_save_keeps_keys_it_does_not_own`.
  Cross-thread: S8.
- **The overlay window.** It opens hidden, the capture switch is set, it is shown, then `WS_EX_NOACTIVATE` is
  set. That bit is set again after the show, after Lock/Unlock and on every tick (spike 4.1). It is always on
  top, has no decorations, is transparent and is left out of the taskbar. Lock uses mouse pass-through and is
  undone from the main window. `SetWindowDisplayAffinity` is read back for the mark. Every Windows call is in
  `win.rs` behind `cfg(windows)`, with stubs elsewhere. A place that is off every screen is reset. Closing the
  overlay closes only that window.
- **Build without `media`.** `assist_off.rs` mirrors every entry point, Realtime is refused with "built without
  recording", and the B07 test `without_the_media_feature_...` covers it.
- **No secrets or text in logs.** `logdata::suggestion` logs the seq, kind and cards, never the text. The
  `live-behind`, `assist-stalled`, `assist-start`, `assist-stop` and `assist-refresh` lines carry no transcript.
  The queue-add log of an update has only the item id, source and kind. The delivery snippet is used only for
  the submit proof, not logged.
- **Privacy.** With "Live transcript only" (`resolve` returns `None`), no agent is started, no update is typed,
  and the snapshot is never built. The dialog states which provider gets the text and that the sound does not
  leave the PC. "Hide the overlay from screen sharing" defaults to off (user decision U5/U6).

## Criterion cross-check (code and automated tests; the numbers and the screen need M11-T02 and M11-T03)

| Code | Status from code review | Evidence |
|------|-------------------------|----------|
| F19.1a | Built | Dialog cards in both modes; last choice remembered (`am-app/assist.rs`, tests `app/assist_tests.rs`) |
| F19.1b | Built | Provider line; `file.assist = Realtime` and the `live` block (`meeting.rs`, `assist_sync_live_block`) |
| F19.1c | Built | `AssistantMode::None` → `Off` + `live_only`, no agent (`assist_flow.rs`) |
| F19.1d | Built | UI gate (model missing, CPU and not `small`, no media) + engine refusals ("speech model", "built without recording") |
| F19.2a | Built; delay not measured here | `live_flow.rs` with `FileSource`; real delay is M11-T02 |
| F19.2b | Built | Speaker and `lang` per segment; Indonesian/mixed NOT RUN (M11-T02) |
| F19.2c | Built | Live lines appended, final pass replaces; suggestions keep `t0/t1/quote` (S1 edge) |
| F19.2d | Built | `behind_level`, skip line, `LiveBehind` log (`live_flow.rs`) |
| F19.2e | Built | Silence never a piece; no speech → no update (`send_decision` FewWords) |
| F19.2f | Built | Append-per-line; half last line skipped by `parse_lines` |
| F19.3a | Built; delay not measured | Digest + updates (`assist_updates_flow.rs` f19_3a_f19_3d); real assistant M11-T02 |
| F19.3b | Built | Digest agents with state and card from the fleet |
| F19.3c | Built | Digest Done reports (20 newest) |
| F19.3d | Built | `floor_changes` in the next update (`assist_updates_flow.rs`) |
| F19.3e | Built | `Topic` line/event, panel and overlay |
| F19.3f | Built | Refusals + byte-equal `tasks.json`/`board.md` (`assist_intake_flow.rs`) |
| F19.3g | Built | `check` (5, 240, kind, keys) + link only for kept keys |
| F19.3h | Built | `is_double` (5 min) |
| F19.3i | Built | Ask → `answer`, Pin/Dismiss, pause stops updates, live text goes on |
| F19.4a-h | Built; screen behaviour not verified | `overlay_tests.rs` (20), `window_tests.rs`; look, focus, click-through and always-on-top are M11-T03 |
| F19.5a-c | Built | After finished unchanged; pinned in summary and notes brief; notes temp told about `suggestions.jsonl` |
| F19.6a | Built | Duty exemptions (budget, breaker, guard, temps cap) with a control agent (`assist_flow.rs`); 60-min run is M11-T02 |
| F19.6b | Built | `AssistView` has no tokens, cost or turn count; settings have no cap row |
| F19.6c | Built | `on_agent_call_usage` returns early for the assistant |
| F19.6d | Built | Usage-limit stall with reset time; backup once (`assist_flow.rs`) |
| F19.7a-b | Built; manual check pending | `SetWindowDisplayAffinity` + read-back mark; Teams/Meet is M11-T03 |
| F19.7c | Built | Dialog line (text goes, sound and video do not) |
| F19.7d | Built | No agent, no update path when the assistant is None; network-unplugged run is M11-T03 |
| F19.8a | Built | Every reason + "Start again" (`assist_flow.rs`) |
| F19.8b | **FAIL (M11R-1, M11R-2)** | Refresh restarts the process; stale login/context state can stall it or loop it |
| F19.8c | Built | `serde(default)` on every new field; tests in `tests/assist_m11.rs` |
| F19.8d | Built (S6 gap) | Six kinds, no text; "Start again" logs no `assist-start` |
| F19.8e | Built | `cargo check --no-default-features` and `meeting_off.rs` test |

Also outside the criteria: plan 2.10 "Hide the whole Agent Monitor window from screen sharing": **FAIL (M11R-3)**.
The setting is shown and saved, but nothing applies it.

## Architecture

- New engine features live in their own modules (`live`, `assist`, `assist_updates`, `assist_intake`,
  `assist_off`) with their own state (`Assist` on `Floor`). The calls into `floor.rs`, `router.rs`, `spawner.rs`,
  `budget.rs`, `breaker.rs` and `guard.rs` are one line each.
- Sizes: `live.rs` (1,437 lines) and `assist.rs` (1,301) pass the 1,000-line file rule, but more than 600 lines of
  each are `#[cfg(test)]`. `am-core/src/assist.rs` is 2,653 lines, more than half of them tests. Moving the tests
  to `*_tests.rs`, as `am-app` does, would bring each file under the rule.
- The snapshot and digest read small floor files on the engine thread only when an update is sent, not every
  tick. That is acceptable, and the same as the board code.

## Build and tests

Run with `CARGO_TARGET_DIR=app\target-m11-review` (deleted afterwards) and `C:\msys64\mingw64\bin` first on PATH.
All suites passed:
- am-core: 299 tests.
- am-engine lib: 342 tests.
- am-engine flow tests, `--test-threads=1`:
  - `assist_flow`: 14
  - `assist_intake_flow`: 5
  - `assist_updates_flow`: 5
  - `live_flow`: 7
- am-app unit tests: 492.
- `cargo check -p am-app --no-default-features`: builds.

Clippy and fmt were not run again here; B07 reports them clean.

No test covers M11R-1, M11R-2 or M11R-3 (see each fix). Not verified here: the real model on the graphics card,
a real CLI as the assistant, the delays, and the overlay on screen. These are M11-T02 and M11-T03.

## Fixes by m11-fix-fe (2026-12-17, card AMN-59)

- **M11R-3 fixed.** New `am-app/src/appcapture.rs`. `App::update` calls `app_capture_sync` after every message.
  While a Realtime recording runs and `hide_app_from_capture` is on, `win::set_exclude_from_capture(.., true)` is
  called on the main window; it is set back to `false` when the recording ends, when the meeting is "After finished",
  or when the switch is turned off (also during a recording, at once, not on the next tick). The handle comes from
  `window::raw_id` after `MainOpened`. The result is read back with `is_excluded_from_capture`; when Windows refuses,
  the settings row says "Windows refused: this window can still be seen when you share your screen" and the
  recording bar shows a warning tag, so the switch never claims a thing that is not true.
  Pop-out windows: the **terminal pop-out can show meeting content** (the terminal of the assistant agent holds the
  meeting text), so it gets the same switch, with its handle taken on `PopOpened` and forgotten on dock-back. The
  **usage window** only shows limits, no meeting content, so it is left alone. Known gap: a pop-out opened during a
  hidden meeting is visible for the moment between its opening and the arrival of its handle (one message round).
  Tests: `appcapture_tests.rs` (off by default, on, After finished, recording end, toggling during a recording,
  refusal by Windows, terminal window, late handle).
- **S10 fixed.** "Live transcript only" and "No assistant in this meeting" now say "nothing leaves this PC during the
  meeting", and the start-dialog line names the notes tick (when on, the finished transcript still goes to the notes
  agent). Existing tests still pass (they match on "nothing leaves this PC").
- **Tester gap (topic text in the overlay) closed.** `screens/overlay.rs` `topic_line` is the one place the "Now"
  text is made (the view uses it); `overlay_tests.rs` `the_window_says_the_topic_the_meeting_is_on` reads it: none,
  set, replaced, blank.

## Fixes by m11-fix-be (2026-12-17, card AMN-58; engine side)

Every fix has a test that fails without it (checked for M11R-1 and M11R-2 by disabling the fix lines).

- **M11R-1 fixed** (`assist.rs`). `assist_refresh` resets `session_seen` and `began` like `assist_start_agent`, and step 3
  of `assist_watch` (process ended) is skipped while a refresh is waiting for its login check
  (`refreshing && rt.login_checking`). A new config key `EngineConfig::login_cache_ttl` (default 10 minutes, so no
  change for users; `LoginCache::with_ttl`) lets a flow test expire the cache. Test: `assist_flow.rs`
  `m11r_1_a_refresh_with_an_expired_login_cache_does_not_stall` (a login check of 1.2 s; no `assist-stalled` in the
  log; CatchingUp, then Listening).
- **M11R-2 fixed** (`assist.rs`). `assist_refresh` clears `context_pct`, `tokens` and `cost_usd` of the runtime before
  `start_session`, as the clear hook does. Test: `m11r_2_the_old_context_figure_does_not_refresh_twice` (new brief
  delivered, idle, no status line: exactly one `assist-refresh`).
- **S1 fixed** (`live.rs`). `Runner::write` returns at once when `cancel` is set. Not done: keeping the `JoinHandle` and
  joining it on a throw-away thread; the thread ends by itself on `cancel` and the guard on the write closes the
  "late, not dead" case, which was the harm. Test: `a_cancelled_pass_writes_nothing`.
- **S2 fixed** (`router.rs`, `assist_intake.rs`). `route_file` asks `assist_outbox_too_large` before reading: the
  assistant's file over 64 KB (`MAX_ANSWER_BYTES`) goes to `failed` with "the answer is too large". Test:
  `assist_intake_flow.rs` `s2_an_answer_over_64_kb_is_failed_unread`.
- **S3 fixed.** `Run.last_clock` is kept on every tick while the recording runs; `assist_clock()` falls back to it, so an
  answer during the teardown is saved at the end of the meeting. Test: `s3_an_answer_during_the_teardown_keeps_the_end_time`.
- **S4 not changed.** The 3 s wait in `finish_temp_process` lets the process release its worktree files before
  `git::finish_worktree`; the 0.5 s in `remove_temp` retries `remove_dir_all` on Windows. Both are also what an
  ordinary temp's teardown depends on, and `remove_temp` is called synchronously from nine places (stop, limit refusal,
  sweep, backup switch, restart, the end) which start a new agent or read the registry right after. Making them
  non-blocking needs a "tearing down" state across ticks for every temp, i.e. a wider change than this pass. Skipping
  the wait only for temps without a worktree would change how ordinary temps are torn down (a dying process may still
  hold the agent folder), so it was left as is.
- **S5 fixed** (`assist.rs`). The digest is also written to `assistant-digest.md` in the meeting folder (newest wins),
  at the start, at a refresh and at "Start again". Test: `s5_the_digest_stays_in_the_meeting_folder`.
- **S6 fixed.** `assist_start_agent` takes `again: bool` for the refresh input instead of borrowing `refreshing`;
  every new assistant logs `assist-start`. Test: the restart flow test (`f19_8a_not_logged_in_stalls_and_start_again_recovers`)
  now also waits for a second `assist-start`.
- **S7 fixed.** The "no answer" elapsed check is skipped on the tick that clears the wait. Test:
  `assist::tests::a_late_turn_that_came_back_is_not_a_no_answer_stall`.
- **S8 fixed.** `am_core::appstate::lock_app_json()` is one process-wide lock, held from the load to the save in
  `TabStore::save` (engine thread) and `overlay::save_place` (UI thread). The other writers (`approval.rs`,
  `secrets.rs`, `automations.rs`) are engine-thread only and run on the same thread as `TabStore::save`, so they were
  not changed. Test: `appstate::tests::the_app_json_lock_serialises_read_modify_write`.
- **S9 fixed** (`assist_intake.rs`). The two `let _ =` are `note_err("floor.file_write", ...)`.
- Also: `assist_off.rs` (build without the `media` feature) got a stub for `assist_outbox_too_large`.

## Second review (m11-review2, Opus 5.5, 2026-12-17, card AMN-60)

### Verdict: BLOCKED

One must-fix is left, and it is one line plus a test. M11R-2 and M11R-3 are fixed. M11R-1 is fixed for Claude Code
but not for providers that take their brief on the launch line. After M11R-4, checking its new test and `assist_flow`
is enough; a third full review is not needed.

### Must-fix

**M11R-4 (rest of M11R-1): with a launch-line brief, a refresh still stalls as "process ended" when the login check takes more than 5 s.**
- Where: `am-engine/src/assist.rs`, `assist_refresh` and `assist_watch`.
- Who: Antigravity, OpenCode, Codex and Cursor (`provider_registry.rs`: brief at launch and a login command), as the
  chosen assistant or as the backup. Claude Code gets its brief through the queue and is not affected.
- Cause: `brief_confirmed` is set when such a brief is proven, and is cleared only in `start_session_now`, after the
  login check. `stop_session` leaves it true. The first watch after the refresh therefore sees `delivered`, sets
  `refreshing = false` and shows Listening with no process. The new guard (`login_checking && refreshing`) is then
  off. Once `began` is 5 s old, step 3 records the sticky `Exited` stall.
- Proof: a probe test in a scratch copy (brief at launch, proven by `.ack`, login check of 7 s, refresh at 75 %).
  States: Starting, Listening, CatchingUp, Listening, **Stalled (Exited)**, while the new process was running. With
  `brief_confirmed = false` added in `assist_refresh`, the same probe passes.
- How likely: `agy models`, the Antigravity login check, took 2.0 to 2.7 s here (3 runs, other builds running). The
  check may take up to 25 s (`CHECK_TIMEOUT`). Below 5 s there is no stall, only a wrong "Listening" during the check.
- Fix: in `assist_refresh`, where `context_pct` is cleared, also set `rt.brief_confirmed = false`.
- Test: the existing M11R-1 test cannot see this, because its provider takes the brief through the queue and its check
  takes 1.2 s. Add one with a launch brief and a check longer than 5 s.

### The three must-fix items of the first review

| Item | Result | Test fails without the fix? |
|------|--------|-----------------------------|
| M11R-1 | Fixed for Claude Code; rest is M11R-4 | Yes (run) |
| M11R-2 | Fixed. The telemetry offset is moved to the end of the file at the new start, so an old status line is not read again | Yes (run): more than one refresh |
| M11R-3 | Fixed. Main window and terminal pop-out, only while a Realtime recording runs, put back at the end, read back from Windows, refusal shown | Yes, by reading (not run): the 8 tests check the applied state. They use no real window, so the real capture is M11-T03 |

### Should-fix items

"Run" means the fix was switched off in a scratch copy and its test then failed.

| Item | Result | Test |
|------|--------|------|
| S1 | Fixed. Not joining the thread is acceptable: a cancelled pass writes nothing. A write already past the check can still land; that window is one line append | Run |
| S2 | Fixed, measured before the read | Run |
| S3 | Fixed | Run |
| S5 | Fixed | Run |
| S6 | Fixed | Run |
| S7 | Fixed | Run |
| S8 | **Partly fixed**, see S11 | The test covers the lock itself, not that the writers take it |
| S9 | Fixed | None needed |
| S10 | Fixed | Text only |

**S4 (left on purpose): the reason holds and it can wait.** `finish_temp_process` and `remove_temp` serve every temp,
and their callers start a new agent or read the registry straight after, so this needs a "tearing down" state, not a
small edit. The wait ends as soon as the process exits (3 s is the limit), it happens only at a backup switch, "Start
again" and the end, and the live pass has its own thread. Plan it as its own task for all temps.

### Decision: terminal popped out during a hidden meeting

**Not must-fix; should-fix (S12).** The switch is off by default, the user has to pop the window out during the
meeting, and the gap lasts only until the handle arrives, after which the switch is applied and read back. A short
flash of terminal text in a shared screen is still possible. The length of the gap was not measured.
Fix: when `app_capture_wanted()`, open the pop-out with `visible: false` and show it after `AppHandle`, as the overlay
does.

### New should-fix

- **S11: three `app.json` writers do not take the new lock.** `approval.rs` `set_automation_approval` and
  `secrets.rs` set and delete load, change and save the file without `lock_app_json()`. The fix note says they share a
  thread with `TabStore::save`, but the other writer is the UI thread (`overlay::save_place`). If the two overlap, the
  older copy wins: a change to "Ask me first" or a secret's name can be lost, or the overlay's place. The window is a
  few milliseconds. Fix: take the lock in those three places.
- **S12:** the pop-out gap above.

### Build and tests

`CARGO_TARGET_DIR=app\target-m11-review2` (deleted afterwards), `C:\msys64\mingw64\bin` first on PATH.

| Command | Result |
|---------|--------|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo test -p am-app` | 501 passed (second run, see below) |
| `cargo test -p am-core` | 300 unit tests passed, all other test binaries passed, 1 ignored |
| `cargo test -p am-engine --lib` | 344 passed |
| `assist_flow` (`--test-threads=1`, as all below) | 16 passed |
| `assist_intake_flow` | 8 passed |
| `assist_updates_flow` | 5 passed |
| `live_flow` | 7 passed |
| `meeting_flow` | 9 passed |

- The first `cargo test -p am-app` ended with exit code 1 while still compiling dependencies, with no error text; no
  test had run. The cause is not known. The same command passed when run again.
- The scratch copy first shared build output with the real tree, which broke one `assist_flow` link. The am-* engine
  crates were then cleaned and rebuilt, and the engine results above are all from that clean build.

NOT RUN: a real CLI refresh in a live meeting, the real model and delays (M11-T02), a real screen capture and a real
Windows refusal (M11-T03), and the build without the `media` feature (not in this brief).

## Fixes by m11-fix2 (2026-12-17, card AMN-61)

The Reviewer's verdict above is unchanged.

- **M11R-4:** `assist_refresh` (`am-engine/src/assist.rs`) now sets `rt.brief_confirmed = false` where `context_pct` is cleared. Nothing else reads the old value between the stop and the new start: the assist watch (`delivered`) is the case being fixed, `start_session_now` clears it anyway, `answer_startup_dialogs` and `poll_brief_tests` need a session, and there is none in that gap. Test: `assist_flow::m11r_4_a_launch_brief_refresh_with_a_slow_login_check_does_not_stall` (a provider with a launch-line brief that writes `.ack`, login check 7 s): no `assist-stalled`, no Listening while the check runs (6.2 s sampled), CatchingUp then Listening, one `assist-refresh`. Without the fix it fails: first with the sticky `Stalled (Exited)` stall of the review, and after the stall is avoided, with Listening shown during the check.
- **S11:** `lock_app_json()` is now held around the load, change and save in `approval.rs` `set_automation_approval` and in `secrets.rs` `save` and `delete`. The guard covers only those three statements (the lock is not re-entrant). Its other holders are `TabStore::save` and `overlay::save_place`, which call neither, so there is no nesting. A search found no other writer of `app.json`.
- **S12:** with `app_capture_wanted()`, `pop_out` opens the terminal window with `visible: false` (`PopOut.shown = false`). `app_handle` (Pop) sets the handle, applies the switch, reads it back and then shows the window (`set_mode(Windowed)`). If Windows refuses, the window is still shown and `app_capture_refused()` carries the warning. A handle that comes after the window closed shows nothing. Tests: 4 in `appcapture_tests.rs` and `popout_tests::s12_the_terminal_window_opens_hidden_while_the_app_is_hidden_from_capture`.
- **Not tested:** that the three writers actually take the lock (no test for S11); a real hidden window and real Windows capture (M11-T03).

## Fixes by m11-fix3 (D1, card AMN-62, 2026-12-17; note written by lead)

The temp reached Antigravity's usage limit before its final checks and notes. Lead read the code, ran the checks and wrote this.
- Cause fixed: an update with no proof of submit within 2 x `submit_timeout` became a Failed queue item, which counts as open, so the panel stayed at Starting and nothing more was sent. The tests reproduce this state with the fake provider. That run 1 of M11-T02 took this path is inferred from its data (the answer came at 291 s, 21 s after the send), not proven.
- New `am-engine/src/assist_redeliver.rs`: a late turn or answer proves the update; otherwise it is typed once more after 30 s (`assist_redeliver_wait`); a second failure stalls with a reason; a state that does not move for `assist_no_answer` stalls. Assistant only.
- `media.rs`: `NoEngine` only without the `whisper` feature. Clippy with that feature was not run.
- Run by lead on the final code: fmt clean, workspace clippy clean, assist_updates_flow 11, assist_flow 17, assist_intake_flow 8. From the temp's log: am-core 300, am-engine --lib 345, live_flow 7, meeting_flow 9, engine_flow 14. Not shown: that the new tests fail without the fix.

## Third review (D1 only)

Reviewer: m11-review3 (Gemini 4 Neon), 2026-12-17, card AMN-63. Read-only on product code in the real tree.
Scope: focused review of the D1 fix (`am-engine/src/assist_redeliver.rs`, `assist.rs`, `runtime.rs`, `queue.rs`,
`api.rs`, `media.rs`, and `tests/assist_updates_flow.rs`) against `plan-m11.md` sections 2.4, 2.6 and 2.9,
`CLAUDE.md` Feature 12, and D1 in `test-report-m11.md`.

### Verdict: BLOCKED

Three small must-fix defects in the D1 fix (about 20–25 lines of code total, plus tests):
- **M11R-5:** pausing suggestions while the panel is at `Starting` or `CatchingUp` disables the safety net and traps
  the panel there with no message and no Resume or Start again button.
- **M11R-6:** a late turn caught by `turn_starts` that already ended without an outbox answer (or any healthy
  no-answer turn that completes between 250 ms watch ticks) never clears `awaiting_since`, causing a permanent false
  `NoAnswer` stall 3 minutes later that does not clear by itself.
- **M11R-7:** `rt.failed_at` is left behind across restarts (`reset_queue_for_start`), `queue_retry`, `queue_resume`,
  and `queue_cancel`; on a restart of the assistant (`RestartAgent` / `StartFreshAgent`) or a launch-brief
  `assist_refresh` during the 30 s wait, the stale stamp falsely proves the old failed update as delivered (losing
  speech) or re-types a pre-refresh update.

The core late-proof and single-redelivery design is sound, ordinary agents keep Feature 12 unchanged, `NoEngine`
gating in `media.rs` is correct, and all five D1-fix tests fail when the fix is switched off.

### Must-fix

#### M11R-5: pausing while `Starting` or `CatchingUp` disables the safety net and traps the panel
- **Where:** `am-engine/src/assist_redeliver.rs:167-186` (`assist_follow`), `am-engine/src/assist.rs:742-762`
  (`assist_watch`), `am-engine/src/assist.rs:976-992` (`assist_pause`), `am-app/src/screens/assist.rs:414`.
- **How it happens:** When `!delivered` (initial start, a refresh, or on Claude Code while any queue item is open
  because `prove()` at `queue.rs:94-99` never sets `brief_confirmed`), `assist_watch` (`assist.rs:742-748`) calls
  `assist_follow(Starting | CatchingUp)` before checking `if paused` (`assist.rs:755`). Meanwhile, the UI shows
  "Pause suggestions" whenever `view.state != AssistState::Paused` (`screens/assist.rs:414`) and hides "Resume" and
  "Start again". If the user clicks "Pause suggestions" while stuck in `Starting` or `CatchingUp`, `assist_pause`
  sets `run.paused = true` (`assist.rs:983`); `view.state` stays `Starting` (or flips back to `CatchingUp` on the
  next 250 ms tick). Then `assist_follow` (`assist_redeliver.rs:173`) checks `&& !run.paused`, which is false, so
  the safety net never fires. The panel stays at `Starting` or `CatchingUp` forever with no message, no "Resume"
  button, and no "Start again" button.
- **Why `!run.paused` is unnecessary there:** When `delivered && run.paused`, `assist_watch` (`assist.rs:755-762`)
  already passes `AssistState::Paused` to `assist_follow`, where `waiting` (`Starting | Reading | CatchingUp`) is
  already false. The only way `waiting && run.paused` is ever true is the `!delivered` (`Starting` / `CatchingUp`)
  path.
- **Fix:** remove `&& !run.paused` in `assist_follow` (`assist_redeliver.rs:173`). Add a unit or flow test: pause
  while stuck at `Starting` (or `CatchingUp`) and assert it still stalls with `NoAnswer` after `assist_no_answer`.

#### M11R-6: a completed late turn (or fast no-answer turn) leaves `awaiting_since` set, causing a false `NoAnswer` stall that never clears
- **Where:** `am-engine/src/assist_redeliver.rs:56-62, 112-145` (`assist_check_delivery`, `assist_late_proof`),
  `am-engine/src/assist.rs:648-650, 711-734` (`assist_watch` step 5), `am-engine/src/assist_updates.rs:200-206`.
- **How it happens:**
  1. `assist_check_delivery` (`assist_redeliver.rs:56-61`) specifically uses `rt.turn_starts > stamp.turns` to catch
     a late turn *"also one that has ended since"*, and calls `assist_late_proof(agent, "turn")`.
  2. `assist_late_proof` (`assist_redeliver.rs:141-144`) resets `redelivered` and `state_since`, but does **not** set
     `run.saw_turn = true` or clear `run.awaiting_since`.
  3. Immediately afterward in `assist_watch` step 5 (`assist.rs:717-734`), if that late turn already ended without
     writing an outbox file ("nothing useful to say", brief rule at `assist.rs:198`), `turn_running` is false,
     `saw_turn` is false, and `idle` is true — so `awaiting_since` stays `Some(t0)`.
  4. The same happens for any healthy turn with no outbox file that starts and ends between two 250 ms `assist_watch`
     ticks (e.g. during a brief engine-thread pause such as S4's `finish_temp_process`), because `turn_running`
     (`assist.rs:648-650`) now requires `f.proven`.
  5. If no new speech arrives before `t0 + assist_no_answer` (3 minutes), step 5 stalls the healthy idle assistant as
     `StallReason::NoAnswer` (`assist.rs:731-733`). Once `Stalled`, `assist_updates_send` (`assist_updates.rs:203`)
     refuses to send new updates, `idle` keeps `turn_running` false so `saw_turn` never flips, and no answer is
     coming — the false stall never clears by itself.
- **Fix:** record `awaiting_turns: u32` (the agent's `rt.turn_starts`) in `assist_note_update_sent` and on redeliver
  requeue (`assist_redeliver.rs:102`), and in `assist_watch` step 5 treat `rt.turn_starts > r.awaiting_turns` as
  `saw_turn = true` (and/or set `run.saw_turn = true` in `assist_late_proof`). Add a test where a late turn starts
  and ends (`UserPromptSubmit` + `Stop`, no outbox file) before `assist_watch` runs and verify `awaiting_since`
  clears with no `NoAnswer` stall.

#### M11R-7: `rt.failed_at` survives restarts (`reset_queue_for_start`), retry and cancel; restarting the assistant can lose speech
- **Where:** `am-engine/src/queue.rs:59-72` (`reset_queue_for_start`), `am-engine/src/queue.rs:274-307`
  (`queue_cancel`), `am-engine/src/queue.rs:342-396` (`queue_resume`, `queue_retry`), `am-engine/src/session.rs:492-569`
  (`start_session_now`, `stop_session`), `am-engine/src/assist.rs:873-932` (`assist_refresh`),
  `am-engine/src/assist_redeliver.rs:46-62`.
- **How it happens:**
  1. `reset_queue_for_start()` (`queue.rs:59-72`) does not clear `self.failed_at` and does not drop open `Meeting`
     items. If the user restarts the meeting assistant (`RestartAgent` / `StartFreshAgent` from the agent row) while
     a `Meeting` item is `Failed`, both the `Failed` item and `rt.failed_at` survive into the new process. When the
     new process runs its brief (`Telemetry::Prompt` increments `turn_starts`), `assist_check_delivery`
     (`assist_redeliver.rs:57-61`) sees `rt.turn_starts > stamp.turns` and falsely marks the old process's failed
     update `Delivered` (`late-turn`) — silently dropping that update's speech.
  2. On a launch-brief provider (Antigravity, OpenCode, Codex, Cursor), `rt.brief_confirmed` is `true`, so
     `delivered` (`assist.rs:655`) stays `true` even with a `Failed` meeting item in the queue. If
     `core::needs_refresh(pct, updates)` triggers `assist_refresh` (`assist.rs:771`) during the 30 s wait,
     `rt.failed_at`, the `Failed` meeting item, and `PauseKind::DeliveryFailed` all survive `assist_refresh`: after
     the refresh, either the new brief's turn logs a bogus `late-turn` proof, or (with `.ack` proof) the stale
     pre-refresh update is re-typed into the newly refreshed assistant.
  3. `queue_retry` (`queue.rs:378-396`), `queue_resume` (`queue.rs:342-376`), and `queue_cancel`
     (`queue.rs:274-307`) also leave `rt.failed_at` populated (for ordinary agents it stays stale; for the assistant
     it is only cleared lazily on the next `assist_watch` or `assist_late_proof`).
- **Fix:** clear `self.failed_at = None` in `Runtime::reset_queue_for_start` (`queue.rs:59-72`), clear `rt.failed_at`
  when the matching item is retried or cancelled in `queue_retry`, `queue_resume`, and `queue_cancel`, and in
  `assist_refresh` (`assist.rs:922-929`) drop open `QueueKind::Meeting` items and remove `PauseKind::DeliveryFailed`
  (the refresh brief already carries the last 3 minutes of live text). Add a test covering restart / refresh with a
  failed update.

### Should-fix (ranked)

1. **S13: `d1_a_state_that_never_moves_on_becomes_a_stall` does not exercise `assist_follow`'s safety net.**
   - *Where:* `am-engine/tests/assist_updates_flow.rs:869-903`, `am-engine/src/assist_redeliver.rs:150-187`.
   - *Proof:* In that test, `awaiting_since` is stamped at `assist_note_update_sent()` (`t0`), whereas `state_since`
     is reset ~250 ms later when `assist_follow(Starting)` sees `watch_state` change `Listening -> Starting`. At
     `t0 + 4 s`, step 5 (`assist.rs:731`) fires `StallReason::NoAnswer` before `assist_follow` (`assist.rs:748`) runs.
     In the scratch copy, with `assist_redeliver.rs` completely gutted (`assist_check_delivery = false`,
     `assist_late_proof = {}`, `assist_follow = assist_set_state`) and only `assist.rs:648-650` active,
     `d1_a_state_that_never_moves_on_becomes_a_stall` still **passed** (23.06 s). Thus the safety net in
     `assist_follow` currently has zero automated test coverage.
   - *Fix:* add a test where `awaiting_since` is `None` (for example, a stuck `Starting` or `CatchingUp` where the
     CLI never becomes ready, or a stuck `Reading` after an initial brief) and assert `reason_text` contains
     `"with no progress"`, and that the stall clears when the state moves on.
2. **S14: `cargo check -p am-engine --no-default-features` emits a `dead_code` warning on `FailStamp`.**
   - *Where:* `am-engine/src/runtime.rs:145-149`.
   - *Problem:* `assist_redeliver.rs` is gated on `#[cfg(feature = "media")]` (`lib.rs:20-21`), so without `media`
     the fields `item`, `at`, `turns` of `FailStamp` are never read (`#[warn(dead_code)]`), failing
     `clippy -p am-engine --no-default-features -- -D warnings` (F19.8e).
   - *Fix:* add `#[cfg_attr(not(feature = "media"), allow(dead_code))]` on `FailStamp` (or gate `FailStamp` /
     `failed_at` / `turn_starts` on `feature = "media"`).
3. **S15: `turn_starts` misses turns when `Prompt` hook is dropped (`Tool`/`Stop`) or screen transitions via non-busy output.**
   - *Where:* `am-engine/src/runtime.rs:849-868, 1131-1134`.
   - *Problem:* `turn_starts` increments only on `Telemetry::Prompt` (`runtime.rs:830`) and on `!was_active && screen_busy`
     (`runtime.rs:1131-1134`). If a `Prompt` hook was lost (the reason submit failed) and a fast turn runs `Tool` +
     `Stop` (or just `Stop`) without an outbox answer between 250 ms watch ticks, or if a screen provider outputs
     non-busy text (`was_active` becomes true) before showing `ScreenState::Busy` on a later tick, `turn_starts` does
     not advance and `assist_check_delivery` will re-type the update after 30 s.
   - *Fix:* also increment `turn_starts` on `Telemetry::Stop` (or when `turn_saw_busy` transitions `false -> true` in
     `detect_quiet_state`).
4. **S16 (minor):**
   - `assist_switch_to_backup` (`assist.rs:849-857`) / `assist_start_agent` (`assist.rs:501-517`) does not clear
     `run.refreshing`; if a usage limit occurs during `assist_refresh`, the backup assistant shows `CatchingUp`
     instead of `Starting` until delivered.
   - `try_deliver` when `session.inject_begin` returns `Err` (`queue.rs:695-706`) marks the item `Failed` and pauses
     without setting `rt.failed_at`, so `assist_check_delivery` will not auto-retry it (the safety net catches it
     after `assist_no_answer`, once M11R-5 is fixed).
   - If the user cancels a failed meeting item from the assistant's queue tab (`queue_cancel`, `queue.rs:274-307`),
     `PauseKind::DeliveryFailed` remains on the queue until a stall or restart.

### Answers to the five review questions

1. **Can an update be typed twice when its proof is only late? Can speech be lost?**
   - *Typed twice:* Not within `assist_redeliver_wait` (30 s after the 2 × `submit_timeout` = 16 s failure, so 46 s
     after Enter) when a `Prompt` hook (`runtime.rs:830`), a busy/active state (`assist_redeliver.rs:57-58`), or a
     `meeting` outbox answer (`assist_intake.rs:210` -> `assist.rs:1026` -> `assist_redeliver.rs:112-145`) arrives.
     A late proof arriving after 46 s with no earlier turn signal will cause one retry (`assist_redeliver.rs:88-106`,
     clearing the input line via `clear_input_keys` at `queue.rs:674-679`), which is the documented trade-off
     (`assist_redeliver.rs:16-20`). One minor gap is S15 (`Prompt` hook lost + `Tool`/`Stop` finishing between 250 ms
     watch ticks with no outbox answer). A second failure of the same item stalls with `StallReason::Other` and is
     never typed a third time (`assist_redeliver.rs:66-83`).
   - *Speech lost:* Not on the normal D1 recovery path. When `assist_updates_send` (`assist_updates.rs:254-262`)
     clears `pending`, the speech and floor changes live in `QueueItem.text`; while that item is `Delivering` or
     `Failed`, `open_count() > 0` stops new updates (`assist_updates.rs:182, 202`) so subsequent speech stays in
     `pending`; `rt.queue.retry` (`assist_redeliver.rs:88`) reuses the exact same `QueueItem`. **Exception
     (M11R-7):** restarting the assistant via `RestartAgent` / `StartFreshAgent` while a meeting item is `Failed`
     leaves `rt.failed_at` and the `Failed` item behind, so the new process's brief turn falsely proves the old
     update as `late-turn` and loses that update's speech.
2. **Can the panel still stay at `Starting`, `Reading` or `CatchingUp` with no message?**
   - *Pause and resume:* **Yes (M11R-5).** Clicking "Pause suggestions" while at `Starting` or `CatchingUp`
     (`screens/assist.rs:414`, `assist.rs:742-748, 976-992`) sets `run.paused = true` while leaving the panel at
     `Starting` / `CatchingUp` (hiding Resume and Start again) and disabling the safety net via `&& !run.paused` at
     `assist_redeliver.rs:173`.
   - *Login check:* On refresh (`refreshing == true`), `restarting` (`assist.rs:697`) skips `Exited` while
     `login_checking` is true, and `assist_follow(CatchingUp)` stalls after `assist_no_answer` if it hangs (unless
     paused, M11R-5). On initial start, backup, or Start again (`refreshing == false`), a login check > 5 s hits step
     3 (`assist.rs:690-700`) and stalls with `Exited` (pre-existing M11-B04 behavior; shows a message + Start again,
     so it does not hang silently).
   - *Refresh (`assist.rs:873-932`):* resets `state_since`, `net_stalled_in`, `redelivered`, `awaiting_since`,
     `session_seen`, `began`, `brief_confirmed`; protected by `assist_follow(CatchingUp)` (except M11R-5 when paused
     and M11R-7 stale `failed_at` on launch-brief providers).
   - *Backup provider (`assist.rs:849-857`) and Start again (`assist.rs:937-973`):* both drop the old runtime
     (`assist_remove_agent` -> `remove_temp`, `spawner.rs:395`) and start a fresh agent via `assist_start_agent`
     (`assist.rs:501-517`), which resets `watch_state = Starting`, `state_since`, `net_stalled_in`, `redelivered`,
     `sticky`. Start again does not clear `run.paused`, so if paused it hits M11R-5 if stuck at `Starting`; backup
     does not clear `run.refreshing` (S16).
   - *Also noted (`assist.rs:655-661`, `queue.rs:94-99`):* on Claude Code (`BriefAtLaunch::No`), `prove()` never sets
     `brief_confirmed = true`, so `delivered` relies on `open_count() == 0`, causing every queued/delivering update
     to flicker `Starting` briefly (pre-existing, explains the 195 `Starting` transitions in M11-T02).
3. **Can the safety net or the no-answer rule report a false stall (e.g. long healthy turn), and does it clear by itself?**
   - *Long healthy turn (> 3 minutes):* Yes — both step 5 (`assist.rs:731-733`) for an update turn and `assist_follow`
     (`assist_redeliver.rs:171-185`) for a brief/non-update turn stall with `StallReason::NoAnswer` at
     `assist_no_answer` (default 180 s), which matches plan 2.9 ("no answer for 3 minutes"). Both clear by themselves
     when an outbox answer arrives (`assist.rs:1017-1036`) or when the turn ends (`saw_turn && idle` at
     `assist.rs:723-729` for step 5; `held != st` at `assist_redeliver.rs:156-162` for the safety net).
   - *False stall that does NOT clear by itself:* **Yes (M11R-6).** When a late turn caught via `turn_starts`
     (`assist_redeliver.rs:57-61`) has already ended with no outbox answer, or any healthy no-answer turn starts and
     ends between 250 ms `assist_watch` ticks, `saw_turn` stays false and `awaiting_since` is never cleared, so step 5
     stalls a healthy idle assistant 3 minutes later and never clears it.
4. **Is anything changed for ordinary agents (Feature 12)? Is `failed_at` left behind after restart, retry or cancel?**
   - *Ordinary agents:* **Unchanged.** `Runtime::fail` (`queue.rs:104-127`) still marks the item `Failed` and pauses
     the queue with `PauseKind::DeliveryFailed` when `pause_on_failure` is true. Only `assist_redeliver.rs` (called
     solely for `assist.run.agent`) reads `failed_at` and `turn_starts`.
   - *`failed_at` left behind:* **Yes (M11R-7).** None of `reset_queue_for_start` (`queue.rs:59-72`),
     `start_session_now`/`stop_session` (`session.rs:492-569`), `queue_cancel` (`queue.rs:274-307`), `queue_resume`
     (`queue.rs:342-376`), or `queue_retry` (`queue.rs:378-396`) clears `rt.failed_at`. On retry/cancel it is lazily
     cleared for the assistant by the `still_failed` check (`assist_redeliver.rs:46-55, 120-127`); on restart /
     launch-brief refresh it causes real misbehavior (M11R-7).
5. **Do the `d1_` tests fail without the fix?**
   - **Yes, all five D1-fix tests fail** (and the ordinary-agent regression test passes as expected), verified in a
     scratch copy outside the project (`%TEMP%\am-m11-review3-scratch`, copied without `target*`, deleted afterward).
   - With `assist_redeliver.rs` (`assist_check_delivery`, `assist_late_proof`, `assist_follow`) disabled and
     `assist.rs:648-650` (`turn_running`) reverted to `rt.state != AgentState::Idle || rt.in_flight.is_some()`:
     - `d1_a_delivery_that_keeps_failing_stalls_and_start_again_works` — **FAILED** (timed out at `Starting`)
     - `d1_a_late_answer_proves_a_failed_update_delivered` — **FAILED** (timed out waiting for delivered, no pause)
     - `d1_a_late_turn_start_proves_a_failed_update_delivered` — **FAILED** (timed out waiting for delivered, no pause)
     - `d1_a_really_failed_update_is_typed_once_more_with_its_speech` — **FAILED** (timed out waiting for retry)
     - `d1_a_state_that_never_moves_on_becomes_a_stall` — **FAILED** (timed out at `Starting`)
     - `d1_an_ordinary_agents_queue_still_pauses_on_a_failed_delivery` — **ok** (expected: regression guard)
   - Additional check: keeping `assist.rs:648-650` enabled while leaving `assist_redeliver.rs` disabled caused
     `d1_a_state_that_never_moves_on_becomes_a_stall` to **pass** (23.06 s), proving S13.

### What was run

PATH with `C:\msys64\mingw64\bin` first; `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m11-fix3` (deleted
along with `app\target-m11-fix3-log.txt` and the scratch copy when done).

| Command | Where | Result |
|---|---|---|
| `cargo check -p am-engine --no-default-features` | real tree | built with 1 warning: `dead_code` on `FailStamp` fields (`runtime.rs:146-148`, S14) |
| `cargo test -p am-engine --test assist_updates_flow d1_ --no-fail-fast -- --test-threads=1` | scratch copy (full D1 fix off) | 5 failed, 1 passed (`d1_an_ordinary_agents_queue_still_pauses_on_a_failed_delivery`) in 403.57 s |
| `cargo test -p am-engine --test assist_updates_flow d1_a_state_that_never_moves_on_becomes_a_stall -- --test-threads=1` | scratch copy (only `assist_redeliver.rs` off) | 1 passed in 23.06 s (proves S13) |

Not re-run (already passed per lead's note): `cargo fmt`, workspace `clippy`, and the passing `assist_*_flow` runs on
the unmodified tree. Clippy with `--features vulkan` was not run here; `NoEngine` gating in `media.rs:198-220` was
verified by inspection (`NoEngine` is only constructed inside `#[cfg(not(feature = "whisper"))]` at `media.rs:229`,
and `vulkan`/`cuda` enable `whisper` in `am-engine/Cargo.toml:13-15`).

## Fixes by m11-fix4 (card AMN-64, 2026-12-17)

Verified all review items against the code; all three must-fix and four should-fix findings matched the code as reported.

- **M11R-5 (`am-engine/src/assist_redeliver.rs`):** Removed `&& !run.paused` from `assist_follow` so pausing suggestions while `!delivered` (`Starting` / `CatchingUp`) does not disable the `assist_no_answer` safety net. When `delivered && run.paused`, `assist_watch` passes `AssistState::Paused`, where `waiting` is false so normal pause never stalls.
  - Test seen to fail before fix (timed out at `Starting`), pass after: `assist_updates_flow::m11r5_pausing_while_starting_still_stalls_and_normal_pause_stays_paused`.
- **M11R-6 (`am-engine/src/assist.rs`, `am-engine/src/assist_redeliver.rs`):** Added `Run.awaiting_turns` (captured in `assist_note_update_sent` and on redeliver requeue in `assist_check_delivery`) and updated `assist_watch` step 5 to treat `rt_turns > awaiting_turns` (in addition to `saw_turn`) as a completed turn when idle; also set `run.saw_turn = true` in `assist_late_proof` when `run.awaiting_since.is_some()`. A failed delivery (`Runtime::fail`) leaves `rt.turn_starts` unchanged so it still does not count as a turn.
  - Tests seen to fail before fix, pass after: `assist::tests::m11r6_fast_healthy_no_answer_turn_clears_awaiting_since_but_failed_delivery_does_not` and `assist_updates_flow::m11r6_completed_late_turn_without_answer_clears_awaiting_since`.
- **M11R-7 (`am-engine/src/queue.rs`, `am-engine/src/assist.rs`):** Cleared `self.failed_at = None`, dropped open `QueueKind::Meeting` items, and removed `PauseKind::DeliveryFailed` (when a meeting item was dropped) in `Runtime::reset_queue_for_start` (covers `stop_session`, `start_session_now`, `RestartAgent`, `StartFreshAgent`, and `assist_refresh`); cleared `rt.failed_at`, open `QueueKind::Meeting` items, `PauseKind::DeliveryFailed`, `run.saw_turn`, and `run.awaiting_turns` in `assist_refresh`; cleared matching `rt.failed_at` in `queue_retry`, `queue_resume`, and `queue_cancel`. Ordinary agents are unchanged (`QueueKind::Meeting` exists only for the assistant; failed deliveries still pause their queue).
  - Tests seen to fail before fix, pass after: `assist::tests::m11r7_refresh_retry_resume_and_cancel_clear_failed_at` and `assist_updates_flow::m11r7_start_fresh_with_failed_update_does_not_prove_old_update_on_brief`.
- **S13 (`am-engine/tests/assist_updates_flow.rs`):** Added `s13_safety_net_stalls_stuck_starting_without_update_and_clears_when_ready` using a `launch_hold` provider (`BriefAtLaunch::Flag("-i")` with `.ack` held, `awaiting_since == None`). Verified it fails (times out at `Starting`) when `assist_follow`'s stall branch is switched off, and passes (`"with no progress"`, clears on `.ack`) with it enabled.
- **S14 (`am-engine/src/runtime.rs`):** Added `#[cfg_attr(not(feature = "media"), allow(dead_code))]` on `FailStamp`; `cargo check -p am-engine --no-default-features` and `cargo clippy -p am-engine --no-default-features -- -D warnings` pass with zero warnings.
- **S15 (`am-engine/src/runtime.rs`, `am-engine/src/queue.rs`):** Incremented `turn_starts` on `Telemetry::Tool` and `Telemetry::Stop` when `self.state != AgentState::Active` (catches dropped `Prompt` hooks), incremented `turn_starts` in `detect_quiet_state` on `turn_saw_busy` `false -> true` (catches screen transitions via non-busy output), and reset `self.turn_saw_busy = false` in `Runtime::fail`. Added unit test `runtime::tests::s15_turn_starts_counts_tool_or_stop_when_prompt_hook_is_dropped`.
- **S16 (`am-engine/src/assist.rs`, `am-engine/src/queue.rs`):** Cleared `r.refreshing = false` in `assist_switch_to_backup`; recorded `rt.failed_at` when `session.inject_begin` errors in `try_deliver`; removed `PauseKind::DeliveryFailed` in `queue_cancel` when cancelling a `QueueKind::Meeting` item leaves no `Failed` items.

### Checks run by m11-fix4 (target `app\target-m11-fix4`, deleted afterward)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo check -p am-engine --no-default-features` and `cargo clippy -p am-engine --no-default-features -- -D warnings`: clean, 0 warnings.
- `cargo test -p am-core`: 300 unit tests passed (+ 42 integration tests passed across binaries, 1 pre-existing ignored).
- `cargo test -p am-engine --lib`: 348 passed, 0 failed.
- Integration flow tests (`--test-threads=1`): `assist_updates_flow` 15 passed, `assist_flow` 17 passed, `assist_intake_flow` 8 passed, `live_flow` 7 passed, `meeting_flow` 9 passed, `engine_flow` 14 passed.
- Not run: real CLI live meeting run, `am-app` tests, and clippy with `--features vulkan`.

## Fourth review (assist delivery)

Reviewer: m11-review4 (Opus 5.5), 2026-12-17, card AMN-66. Scope: recovery of a failed delivery to the meeting
assistant (D1, M11R-5 to 7, S13 to S16) and its effect on ordinary agents. No product code was changed.

### Verdict: MERGE-READY

No must-fix. M11R-5 and M11R-6 are fixed. M11R-7 is fixed for the false proof and the stale retype; on one of its paths,
a restart from the agent row, the update's speech is still lost (S19). Ordinary agents behave as before.

Five probe tests in a scratch copy showed four remaining defects (S17 to S20). They are should-fix: each needs a lost
hook, a user action on the assistant's own row or queue, or an unrecognised screen, and I found no F19 criterion that
they break in a normal meeting.

### Must-fix

None.

### Should-fix (ranked)

1. **S17: an update that was answered before the submit timeout is typed again when its prompt hook was lost.**
   - Where: `assist.rs:1046-1056` and `assist_redeliver.rs:120-122`. `assist_note_answer` counts an answer as proof only
     when `failed_at` is already set. `runtime.rs:850-868` does not count a Tool or Stop while the prompt is unproven,
     because `try_deliver` has already set the state to Active (`queue.rs:803`). S15 therefore covers only turns that
     report after the failure.
   - Sequence: update typed, no `UserPromptSubmit`, the assistant answers to `meeting`, Stop, then the submit timeout.
   - Proof (real engine, fake CLI, timeouts shortened to 3 s): `Failed` at 6.1 s, typed again at 9.2 s (`attempts=2`),
     panel at Starting throughout. With the defaults that is about 46 s with no other update. The duplicate rule
     (F19.3h) hides a repeated answer only when its text, or its kind and cards, are the same.
   - Fix: in `assist_note_answer`, when the item in flight is an unproven `Meeting`, call `prove("answer")`.
2. **S18: a cancelled update leaves the "no answer" clock running, so a false stall follows that does not clear by
   itself.**
   - Where: `queue.rs:290-305` with `assist.rs:725-746`. Cancelling removes the item and the pause, but
     `run.awaiting_since` stays.
   - Sequence: an update fails, the user cancels it in the assistant's queue, and nobody speaks for 3 minutes.
   - Proof: `Listening` after the cancel, then `Stalled` ("the assistant has not answered for 3 minutes") and still
     stalled after five more checks. While stalled, no update is sent (`assist_updates.rs:200-206`). The panel does show
     the message and "Start again". New speech within the 3 minutes resets the clock.
   - By reading, "Restart" of a resumable session with an undelivered update has the same gap: no brief turn clears it.
   - Fix: stop the clock when the awaited item is cancelled or no longer in the queue.
3. **S19: Restart or Start fresh on the assistant's row loses the open update, and Start fresh gives it the wrong brief.**
   - Where: `queue.rs:67-81`, `floor.rs:703-732`, `protocol.rs:162-180`.
   - Proof: after `RestartAgent`, a failed update and one still being typed are both gone from the queue. The second is
     new with m11-fix4: before it, an update being typed went back in line. The words remain in the live transcript.
   - By reading: Start fresh sends the generic start brief, which has no meeting digest and no answer format, so the panel
     can show "Listening" with no suggestions. This is older than the D1 fixes.
   - Fix: for an agent with the assist duty, send both commands to `assist_restart`. Its brief has the last 3 minutes of
     live text, which solves both parts.
4. **S20: terminal output that is not a turn counts as late proof on CLIs without hooks.**
   - Where: `assist_redeliver.rs:57-58`, the part `rt.state == Active && rt.in_flight.is_none()`.
   - Proof: with the screen state `Unknown` and some output after the failure, `detect_quiet_state` sets Active while
     `turn_starts` stays 0, and the update is marked delivered. If the CLI never took it, its speech is lost. I did not see
     this with a real CLI. Claude Code with working hooks is not affected.
   - Fix: for providers with busy markers rely on `turn_starts` only; keep the Active test for custom commands.
5. **S21: a smaller design** (question 3 below).

### Answers

**1. Are M11R-5, 6 and 7 fixed?**

| Item | Result | Evidence |
|---|---|---|
| M11R-5 | Fixed for Starting and Catching up | `assist_redeliver.rs:176-192` no longer looks at `paused`. A normal pause arrives as `Paused` (`assist.rs:768-769`) and cannot stall. Pausing in Catching up shows Paused until the next check, then Catching up again; the clock is not reset. |
| M11R-6 | Fixed for a late turn that has ended and for a fast turn with no answer | `assist.rs:726-743`, `assist_redeliver.rs:150-152`. A failed delivery does not raise `turn_starts`. The cancel path is S18. |
| M11R-7, refresh | Fixed | `assist.rs:934-952` clears the stamp, the item and the pause; the new brief has the last 3 minutes of live text. |
| M11R-7, retry, resume, cancel | Stamp cleared | `queue.rs:297-299`, `387-389`, `414-416`. |
| M11R-7, restart | No false proof and no stale retype; speech still lost | `queue.rs:60-87`, S19. |

New defects by type:
- Typed twice: S17, plus the known trade-off of a proof later than about 46 s.
- Speech lost: S19 and S20.
- False stall that stays: S18.
- Panel stuck with no message: none found for Starting, Reading or Catching up.

S13, S14 and S16 are fixed as described. S15 is partly fixed (S17).

**2. Do the shared edits change ordinary agents?** No change in queue, pause, idle detection or restart.

| Edit | Effect on an ordinary agent |
|---|---|
| `reset_queue_for_start` (`queue.rs:60-87`) | The new drop and the pause removal apply only to `Meeting` items. Probe: a failed prompt and its pause survive a restart; a prompt being typed goes back in line. |
| `queue_cancel`, `queue_resume`, `queue_retry` | They clear `failed_at`, which only `assist_redeliver.rs` reads. The pause removal in cancel applies only to `Meeting`. Probe: cancelling a failed prompt keeps the pause, as before. |
| `turn_saw_busy = false` in `fail` (`queue.rs:132`) | Matters only when a Steer into a running turn fails. If the turn still runs, the next check sets it again (`runtime.rs:1145-1151`). If it ended meanwhile, a later repaint is no longer counted as a real turn by the `repeat` rule, which is more correct. Queue and pause do not read it. |
| `turn_starts` on Tool and Stop (`runtime.rs:852-868`) and in `detect_quiet_state` (`1145-1151`) | Counter only; nothing outside the assistant reads it. The state changes around it are the same. |
| `inject_begin` error path (`queue.rs:726-743`) | Adds only the stamp. Item state, pause and message are the same. |

An ordinary agent cannot hold a `Meeting` item in normal use. Items of that kind are created only in
`assist_updates.rs:255` and `:325`, for the assistant of the running meeting, and the assistant's queue and folder are
removed with it (`spawner.rs:384-414`). An assistant left by a crash is removed by `assist_sweep`.

**3. Is the logic simple enough to trust?** Good enough to merge, but not to extend. One question, "what happened to the
update I sent?", is answered from seven fields in two structs: `awaiting_since`, `saw_turn`, `awaiting_turns`,
`redelivered`, `failed_at`, `turn_starts`, and the queue item's own state. Each path has to reset the right ones, and S17,
S18 and S19 are all a missed one.

Proposed replacement (S21): one `Option<SentUpdate { item, text, since, turns_at, tries }>` in `Run`, checked each tick
against the queue item with that id:
- an answer, or a turn after `turns_at`: settled, whatever state the item is in (S17);
- item cancelled or gone: settled, and the text goes back to the pending speech unless the user cancelled it (S18, S19);
- item failed and the wait is over: typed again while `tries` is below 2, else a stall;
- nothing for `assist_no_answer`: a stall.

`FailStamp`, `saw_turn`, `awaiting_turns`, `redelivered` and the assistant's lines in `queue.rs` can then go, so the shared
queue code no longer knows about meetings. `turn_starts` and the safety net in `assist_follow` stay.

### What was run

| Command (real tree, unmodified) | Result |
|---|---|
| `cargo test -p am-app` | 506 passed, 0 failed |
| `cargo test -p am-engine --lib` | 348 passed, 0 failed |
| `assist_updates_flow`, `--test-threads=1` | 15 passed, 0 failed (381 s) |
| `composer_flow`, `--test-threads=1` | 11 passed, 0 failed |
| `engine_flow`, `--test-threads=1` | 14 passed, 0 failed |
| `engine_extra`, `--test-threads=1` | 23 passed, 0 failed |

Probes (scratch copy, deleted): S17 as a unit and an engine-flow test, S18, S19 (two tests) and S20 each failed as
described; the ordinary-agent probe passed.

Not run: a real CLI; fmt, clippy and the other flow tests (passed before on this code, per the brief). The proposed fixes
were not tried.

## AMN-69 (S17-S21, amn69-fix)

Date: 2026-12-19, agent: `amn69-fix`. Fixed S17–S21 from the fourth review above while keeping ordinary-agent queue/pause/restart behavior (Feature 12) and M23a cancel/AMN-82 behavior unchanged.

### What changed (`app\crates\am-engine\`)

- **S21 (`assist.rs`, `assist_redeliver.rs`, `assist_updates.rs`, `runtime.rs`, `queue.rs`):** Replaced `run.awaiting_since`, `run.saw_turn`, `run.awaiting_turns`, `run.redelivered`, `FailStamp`, and `rt.failed_at` with a single `Option<SentUpdate>` (`item`, `since`, `failed_at`, `turns_at`, `saw_turn`, `tries`) on `assist::Run` (renaming the view cache field `sent` to `published`), checked against `rt.queue.get(&sent.item)` each tick in `assist_check_delivery`. Removed `FailStamp`/`rt.failed_at` from `runtime.rs` and removed assistant-specific `failed_at` / `QueueKind::Meeting` reset logic from `queue.rs` (keeping `queue_cancel`'s immediate `DeliveryFailed` pause cleanup for failed `Meeting` items alongside `assist_check_delivery`'s cleanup). Kept `rt.turn_starts` and `assist_follow`'s safety net (M11R-5, S13).
- **S17 (`assist.rs` `assist_note_answer`):** When an outbox answer to `meeting` arrives while a `QueueKind::Meeting` item is unproven in `rt.in_flight`, proves it (`"answer"`), removes `PauseKind::DeliveryFailed` if present, calls `rt.finish_turn()` if `rt.state == AgentState::Idle`, logs `EventKind::Submit`, and settles `run.sent = None` so `submit_timeout` never fails or retypes it.
- **S18 (`assist_redeliver.rs` `assist_check_delivery`):** When `rt.queue.get(&sent.item)` is `None` or `ItemState::Cancelled`, settles `run.sent = None` immediately and removes `PauseKind::DeliveryFailed` if no `Failed` items remain, preventing a false `NoAnswer` stall 3 minutes later.
- **S19 (`floor.rs`, `assist.rs`, `assist_off.rs`):** Added `Floor::assist_owns_agent` (`false` in `assist_off.rs`) and routed `EngineCommand::RestartAgent` and `EngineCommand::StartFreshAgent` on an active assistant row to `assist_restart()`, preserving the meeting brief with the last 3 minutes of live text.
- **S20 (`assist_redeliver.rs` `assist_check_delivery`):** Restricted the `rt.state == AgentState::Active && rt.in_flight.is_none()` late-proof fallback to providers without telemetry hooks and without screen busy markers (`provider_screen::markers_for(provider).busy.is_empty()`, e.g. `custom`); providers with busy markers or hooks rely on `rt.turn_starts > sent.turns_at` (or an answer).

### Tests and verification (`CARGO_TARGET_DIR=app\target-amn69-fix`, deleted after)

- Added 4 flow tests (`s17_answer_before_submit_timeout_proves_update_and_prevents_retype`, `s18_cancelling_failed_update_stops_no_answer_clock`, `s19_restart_and_start_fresh_on_assistant_route_through_assist_restart`, `s20_unknown_screen_output_without_busy_turn_does_not_prove_failed_update`) in `crates/am-engine/tests/assist_updates_flow.rs` and 1 unit test (`s20_active_without_turn_starts_only_proves_custom_providers_without_busy_markers`) in `crates/am-engine/src/assist.rs`. Verified all 4 S17–S20 flow tests failed pre-fix (0 passed, 4 failed) and passed post-fix (4 passed, 0 failed).
- `rustfmt --edition 2021 --check` on all 8 edited files: passed.
- `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings.
- `cargo clippy -p am-engine --no-default-features -- -D warnings`: 0 warnings.
- `cargo test -p am-engine --lib -- --test-threads=1`: **363 passed, 0 failed, 0 ignored**.
- Integration suites (`--test-threads=1`): `assist_updates_flow` (**19 passed**, 0 failed), `assist_flow` (**17 passed**, 0 failed), `assist_intake_flow` (**8 passed**, 0 failed), `cancel_flow` (**29 passed**, 0 failed), `engine_flow` (**14 passed**, 0 failed), `engine_extra` (**23 passed**, 0 failed), `queue_flow` (**8 passed**, 0 failed).

