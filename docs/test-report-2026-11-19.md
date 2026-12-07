# Test report 2026-11-19: full retest (M10-R fixes, terminal UI, agent edit dialog, M13 fixes)

Tester: tester-full-retest-2026-11-19. Working tree, nothing committed. `CARGO_TARGET_DIR=app\target-test`, `C:\msys64\mingw64\bin` first in PATH. Logs: `Progress\retest-run-test.log` (first run), `retest-run-test2.log` (after my tests), `retest-run-clippy.log`, `retest-run-media.log`.

## Run summary

| Command | Result |
|---|---|
| `cargo test --workspace -j 2 -- --test-threads=1` (first run, before my tests) | 1126 passed, 0 failed, 3 ignored (46 suites) |
| same, after adding 10 tests | **1136 passed, 0 failed, 3 ignored** |
| `cargo test -p am-media -j 2 -- --test-threads=1` | 73 passed, 0 failed, 1 ignored |
| `cargo clippy --workspace --all-targets -j 2 -- -D warnings` | clean (my first draft of one test had `needless_borrows_for_generic_args`; fixed in the test) |
| `cargo fmt --check` | **FAIL** (1 diff, product code, not mine) |

Failing output, fmt:

```
Diff in crates\am-engine\src\meeting.rs:1486:
     }
 }
 
-
 /// What a closed tab leaves in `meeting.json`: ...
 fn settle_on_close(file: &mut MeetingFile, f: Option<Finished>) {
```

One extra blank line before `settle_on_close` (added with the `Meetings::close` change). Fix: delete the blank line (`cargo fmt`). I did not touch product code.

Environment note: the D: drive hit 100 % full while I ran. A write failed and I freed 3.3 GB by deleting `target-test\debug\incremental`. No source file was damaged (checked). The user should free space on D:.

## Per-criterion results

"Fails on old code?" is judged from the diff (no revert was made). "Helper" means the test calls the new helper function, not the full path.

| Criterion | Result | Evidence | Fails on old code? | Gap |
|---|---|---|---|---|
| M10-R1 frame error sent, capture marked closed | PASS (helper) | `video::tests::a_frame_error_is_sent_and_marks_the_capture_closed`; added `a_frame_error_with_no_listener_still_marks_the_capture_closed` | Yes: `report_frame_failure` did not exist, so it cannot compile on old code | The Windows capture callback (`on_frame_arrived` -> `take_frame` Err -> `report_frame_failure` + `finalize` + `control.stop`) and `Drop for VideoRecorder` have no test; they need a real capture session. Verified by reading the diff only. |
| M10-R3 `tasks.json` put back after notes temp | PASS (helper) | `tasks_json_is_put_back_when_the_notes_temp_changed_it`; added `tasks_json_deleted_by_the_notes_temp_comes_back` | Yes: `tasks_snapshot` and `tasks_restore` did not exist | `notes_try_start` taking the snapshot and `notes_temp_ended` calling the restore (and logging `tasks_restored`) is not tested end to end; `tests/meeting_notes.rs` does not touch `tasks.json`. Known trade-off (Backend): a legitimate edit during the 20-minute notes run is also reverted. |
| M10-R4 closing the recording tab clears the red bar | PASS | `engine_backend::media::media_tests::closing_the_recording_floor_takes_the_red_bar_down`, `fake::tests::closing_a_tab_takes_its_demo_recording_down` | Yes: `floor_closed` did not exist; the old `close_floor` never cleared `rec` | Unit level; `close_floor` pushing the event is read from the diff. |
| M10-R7 finished last piece kept by repair | PASS | `a_finished_last_piece_is_kept_by_the_repair`; added `mp4_is_finished_edge_cases` (empty, too short, cut-off `moov`, 64-bit box size, size 0, size < 8) and `repair_keeps_finished_pieces_and_still_gives_up_an_unfinished_last_one` | Yes: old `repair` always renamed the last piece to `.part` | None for logic. |
| `Meetings::close` stops recorders on a helper thread | PASS (helper) | `meeting::close_tests` (2 tests: recording left to transcribe, write error fails the record step) | Partly: they test `settle_on_close` (new) but not that the engine thread does not block | No test proves `close` returns before the recorders stop (needs a slow fake recorder). Reasoned from the diff: `rec` and `fin` are taken, `meeting.json` saved first, the stop moved to thread `am-close-recording`. |
| Terminal scroll | PASS (logic) | `term::tests` thumb tests (2 existing, 2 added: huge history, tiny track, scroll past history, empty track; drag far outside the track and the cap) | n/a (new feature) | Wheel, drag, "Bottom" pill, Shift+PageUp are canvas event code; not run. See visual checks. |
| Terminal dock | PASS | `popout_tests::the_terminal_dock_switches_the_split_axis`; `uiprefs` tests (missing file = Bottom, survives restart and keeps other keys, broken file falls back) | n/a | Look and the real `%APPDATA%\AgentMonitor\ui.json` not viewed. |
| Terminal pop-out | PASS (logic) | `popout_tests` (6): one window, dock back, close request, own size and focus, tab change closes, dock-back panel in every view | n/a | Second OS window, live screen, typing through `PopKey` and CLI resize on window resize are not testable here. |
| Agent edit dialog: Cancel | PASS | `cancel_returns_to_the_form_with_the_edit_intact`, `cancel_button_discards_the_form`; added `cancel_then_later_still_works_from_the_form_that_came_back` | n/a | |
| Agent edit dialog: Later | PASS | `later_saves_and_marks_the_restart_pending`; plus the cancel-then-later test | n/a | The saved values reaching the engine are not asserted: the demo backend ignores `UpdateAgent` and `RestartAgent`, and `App` has no command log. |
| Agent edit dialog: Restart now | PASS | `restart_now_saves_and_leaves_nothing_pending`; added `restart_now_clears_an_older_pending_note` | n/a | Same gap: `RestartAgent` being sent is not observed. |
| Agent edit dialog: no dialog when none is needed | PASS | `name_only_edit_needs_no_restart`; added `a_name_only_edit_of_a_running_agent_saves_without_asking` (form closes, no dialog, nothing pending) and `confirm_messages_without_a_dialog_change_nothing` | n/a | Edit of a stopped or archived agent saving directly is not tested (demo data). |
| M13-1 one bad `skipPermissions` value no longer resets the rest | PASS | `am-core skipperm::one_bad_value_keeps_the_other_entries`, `a_key_that_is_not_an_object_is_unreadable`; engine `skip_false_survives_restart_reset_and_reseed` | Yes: old code parsed the whole key with `unwrap_or_default` | The engine path `engine.rs:205` (no rewrite of `app.json` when unreadable) is not tested with a bad value in a real `app.json`. |
| M13-2 request `command` cannot add a skip flag | PASS | `skip::tests::strips_every_known_skip_flag`; `tests/skip_permissions.rs::m13_2_request_command_cannot_add_a_skip_flag` (spawn and create requests, log `stripped`) | Yes | |
| M13-3 listing recent folders does not migrate | PASS | `engine_backend::tests::recent_entry_leaves_an_old_registry_unchanged`; `f21_2d_old_registry_is_migrated_and_logged` (migration still logged at open) | Yes: old code used `Registry::load`, which saved the migrated file | |
| M13 earlier criteria F21.1 to F21.5 | PASS | All 17 checks of `test-report-m13.md` still green in the full run | n/a | The 7 manual steps of M13-T02 remain not run (need a real CLI login and eyes). |

Counts: 15 rows, 15 PASS (7 on logic or helper level only), 0 FAIL for product criteria. Run-level FAIL: `cargo fmt --check` (1 diff in `meeting.rs`).

## Tests added (tests only, 10)

- `am-media/src/video.rs`: `a_frame_error_with_no_listener_still_marks_the_capture_closed`
- `am-engine/src/meeting_files.rs`: `mp4_is_finished_edge_cases`, `repair_keeps_finished_pieces_and_still_gives_up_an_unfinished_last_one`
- `am-engine/src/meeting_notes.rs`: `tasks_json_deleted_by_the_notes_temp_comes_back`
- `am-app/src/term.rs`: `scrollbar_edge_cases_keep_the_thumb_inside_the_track`, `a_drag_never_scrolls_past_the_history_or_the_cap`
- `am-app/src/app/edit_confirm_tests.rs`: `a_name_only_edit_of_a_running_agent_saves_without_asking`, `cancel_then_later_still_works_from_the_form_that_came_back`, `restart_now_clears_an_older_pending_note`, `confirm_messages_without_a_dialog_change_nothing`

## Observations (not failures)

- Demo agents have an empty goal, so their edit form fails validation ("Write the goal..."); the name-only test sets a goal on the running demo agent first.
- A temp revert in a scratch copy was not done: the R-fix tests call code that did not exist before, so they cannot pass on the old code.
- Backlog says M13-1 to M13-3 were "not re-reviewed"; this retest covers them by tests only.

## Visual checks only the user can do

Terminal (Agents screen, real window):
1. Terminal bar shows Bottom / Right / Pop out. Right puts the terminal beside the list; Bottom puts it under. Restart the app: the side is kept.
2. Pop out: a second window opens with that agent's live screen; typing, paste and the composer work; resizing the window resizes the CLI; Dock back or the X closes it; meanwhile the agent view shows the "Dock back" panel. Closing the main window with the terminal window open still quits (recording prompt unchanged).
3. Long output: the scrollbar appears on the right edge, the thumb drags, a click on the track jumps, the wheel scrolls, the "Bottom" pill returns to the live screen, Shift+PageUp/PageDown/Home/End work.
4. Menu and button text is vertically centred (Find, Clear, "⋯ n", "+", sidebar items, tab menu items, Send, provider rows); buttons in one row line up.
5. Shrink the window to about 1100 px with Right dock and long agent names or roles: nothing draws over neighbours; agent-row cells clip; terminal bars keep their buttons reachable (thin horizontal scroller).

Agent edit dialog:
6. Edit a running agent, change the model, Save: the dialog offers Cancel, Later, Restart now. Cancel returns to the form with your edit. Later saves and shows a "restart pending" badge on the agent card and the detail header. Restart now saves and restarts.
7. A name-only edit saves with no dialog; an edit of a stopped or archived agent saves with no dialog.

Recording:
8. Start a recording, close its tab with "Stop recording and close": the red bar goes away at once, and the meeting is transcribed the next time the folder opens. The app stays responsive while closing (no freeze of other tabs).
9. After a crash during "Finishing" (kill the app), the next start keeps the finished `video-NNN.mp4` and does not rename it to `.part`.
10. Hardware only: a real capture whose encoder fails mid-meeting shows the video-ended-early notice and the audio continues (M10-R1).
