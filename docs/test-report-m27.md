# M27 test report (AMN-178)

Tester: m27-test (Sonnet 5.5) · 2026-12-23 · Tree: `0fcdb20` plus the uncommitted M27 work · Scope: `plan-m27.md` section 9, rows A1 to A9.

## Verdict

**NOT MERGE-READY as it stands for one reason: A9.4 (the workspace suite is not green), which is not an M27 regression.** No M27 acceptance row failed. 14 rows are proven only at App level and 5 rows were not checked at all (see "How this was tested" for why).

| Count | Rows |
|---|---|
| **PASS**: a real flow ran (real Claude login, a real engine with a fake CLI that really runs, a real installer) | 35 |
| **PASS, App level only**: the real engine or the fake backend drove the UI state, nobody used the real window ("not checked by hand") | 14 |
| **NOT CHECKED** | 5 (A1.13, A5.4, A6.4, A7.2, A7.4) |
| **FAIL** | 1 (A9.4, pre-existing) |
| Total | 55 |

## How this was tested, and what could not be

1. **A second app cannot run beside the user's.** `main.rs` takes the named mutex `Local\AgentMonitor`. A second real-engine start focuses the user's own window and exits. So no real-engine GUI instance could be started without stopping the user's app, which was forbidden. Live checks therefore go through the **real engine API with the real Claude login** (new ignored tests `am-engine/tests/m27_live.rs`, model `haiku-5.5`, disposable `APPDATA` and project folder). The UI of those jobs is covered by `am-app/src/prd_map/real_engine_tests.rs` (real engine plus a fake temp into the UI state).
2. **Demo instance (`AM_DEMO=1`, software renderer, own `APPDATA`, PID closed after use).** It runs beside the user's app. A screenshot works (`PrintWindow` on my own window). Mouse messages posted to my own window had no effect, so scrolling, dragging and clicking could not be driven. I did not use the real mouse or keyboard: I could not guarantee that my window held the focus while the user's app is open. Rows that need real input are therefore marked "not checked by hand".
3. Never stopped or touched: the user's `C:\Program Files\Agent Monitor\agent-monitor.exe` (PID 28852 the whole time). Only processes I started were closed, by PID.
4. Side effects: the live tests make the engine write `hasTrustDialogAccepted` for a disposable `…\Temp\am-q-*-live-proj\.agentmonitor\ai-jobs` folder into the user's real `~/.claude.json` (normal start of any agent; I did not edit that file by hand). The installer test wrote and removed one HKCU key for the **test identity only** (`{5C7A1D3E-…}_is1`, verified gone).

## Known differences accepted by lead (listed, not failed)

- A3.5: Edit on an AI draft is an editable text box in the preview, not the structured editor.
- The PRD review panel has no small status strip after closing; reopen the panel instead.
- Regenerate of a draft whose custom template was deleted shows the refusal only after the click.

## Gates

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean (after I formatted my three new test files) |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean (run twice, the second time with my new tests) |
| `cargo test --workspace --no-fail-fast -- --test-threads=1` | 2069 passed, **2 failed**, 13 ignored (run 1, 70 test binaries). Both pass alone: `queue_nonblocking_flow::nonblocking_failed_queue_setting_controls_pause_bypass_resume_and_retry` (3 of 3 alone; the test reads the agent view right after the queue event, a snapshot race of the same kind m27-fix found in `cancel_flow`) and `sleep_flow::auto_sleep_applies_to_lead_only_respects_keypress_and_off_setting` (2 of 2 alone; "queue empty and idle" 25 s wait timed out in an 80 s binary under load; cause not proven). None of `queue*.rs`, `sleep*.rs`, `session.rs` is in the M27 diff. |
| `cancel_flow::restart_with_question_dialog_on_screen_stops_typing_until_gone` (found in a re-run) | **Fails 2 of 3 alone on the M27 tree and 5 of 5 on a clean `HEAD` (`0fcdb20`) worktree** (same assertion, `cancel_flow.rs:1810` there, `:1813` here: something is typed while a question dialog is on screen after a restart). Not M27. It passed in run 1. The throw-away worktree and `target-m27-test-head` are deleted. |

Evidence of the M27 test sets that ran green inside the full run: `ai_job_flow` 11, `ai_job_cli_flow` 4+, `prd_ai_flow` 9, `prd_ai_custom_template`, `board_drop` 3, `m27_templates`, `workflow_flow` (incl. drift), am-core 376 + integration, am-engine lib 424, am-app 687.

## Rows

"Live" = real `claude` CLI and login, `haiku-5.5`, through the real engine. "Engine" = engine integration test with a fake temp or a fake CLI that really runs in a pseudo-terminal. "App" = App-level test with the fake or real backend.

### A1 Workflow review

| Row | Result | Evidence |
|---|---|---|
| 1 dropdowns, preselect default, last choice after restart | PASS (App only) | `workflow_tests` `PickProvider` / `PickModel` / `ai_choice`; picker reads `app.providers` on every draw, so Refresh models and a changed default show at once (`screens/ai_pick.rs`). Persistence chain read in code: `save_ai_choice` → `app.json` extra `aiJobChoices`, `AiPicks::load` at start. No real restart and no click on Refresh models in a window. |
| 2 logged-out or unknown model disables Review; ≥ 90% warning, 89% none | PASS (App only) | `review_does_not_start_for_a_logged_out_provider_or_unknown_model`. The warning filter is `used_pct >= 90` (`ai_pick.rs:239`), correct by reading, but **no test covers 89 vs 90** (gap). |
| 3 temp with duty `ai-job`, Running + elapsed + Cancel, no isolation error | PASS | Live: `Starting` 0.1 s → `Running` 1.0 s with temp `ai-review`; the isolation text appears nowhere. The Agents-list row under Temps and the elapsed label were not seen in a window. |
| 4 valid report shown, saved to `workflow-review.json`, restored after restart | PASS | Live: Completed in 57 s, 4828-byte report, `workflow-review.json` on disk. Restore: `workflow_flow::last_review_restores_local_report_and_refuses_malformed_data` and `real_engine_tests::a_workflow_review_reaches_the_editor_with_warnings_and_the_last_report_is_restored`. |
| 5 Cancel within 5 s, no temp left | PASS | Live (`live_cancel_a_running_review`): Cancelled after **0.52 s**, temp removed after **0.56 s**. |
| 6 timeout | PASS | Engine `a_temp_that_never_reports_times_out`. |
| 7 killed process → "stopped before it reported" < 15 s | PASS | Engine `ai_job_cli_flow::a1_7_…` (shell really killed). |
| 8 temps off → Refused; cap full → Waiting, starts by itself, Cancel while waiting | PASS | Engine `only_one_job_per_kind_and_temps_off_refuses_with_the_reason`, `a_full_cap_waits_starts_by_itself_and_cancel_while_waiting_works`. |
| 9 limit 100% refuses with reset time, no note to lead; logged-out fails with the login reason | PASS | Engine `ai_job_cli_flow::a1_9_*` (3 tests). |
| 10 changed file warning, stale, Apply disabled, nothing restored | PASS | Engine `a_changed_reviewed_file_warns_marks_the_report_stale_and_is_not_restored`. See **F-1**: a false warning appears live. |
| 11 rewrite loads only as a dirty draft; file bytes unchanged until Save | PASS | Engine report parser; App `m27_a2_unsaved_edits…`, `m27_fe3_loading_a_workflow_rewrite_is_one_undo_step`; live review left `AGENTS.md` unchanged. |
| 12 unsaved draft sends exactly the editor text | PASS | Engine `a_draft_review_sends_exactly_the_editor_text` (`input.md` bytes). |
| 13 Close returns to the editor while the job runs; toolbar strip shows it | **NOT CHECKED** | No test and no hand check found for Close-while-running. |
| 14 restart mid-run → Interrupted + Run again, no `ai-job` temp after open | PASS | Engine `a_job_left_open_by_a_crash_is_interrupted_and_listed_after_the_restart`; App `an_interrupted_job_after_a_restart_is_listed…`. A real app restart was not done. |

### A2 PRD review

| Row | Result | Evidence |
|---|---|---|
| 1 button in editor and on list rows, same dropdowns | PASS (App only) | `m27_a2_review_is_offered_in_the_list_and_editor_and_runs_to_a_report`. |
| 2 dirty editor: saved or draft | PASS | Engine `an_unsaved_draft_is_reviewed_exactly_and_a_changed_prd_is_refused`; App `m27_a2_unsaved_edits_ask_which_version…`. |
| 3 six sections, saved as `PRD-N-<time>.md`, newest 10, history | PASS | Live: Completed in 69 s, saved as `PRD-1-20261223-152442.md`, one file in `prds/reviews/`. Newest 10: `only_the_newest_ten_reviews_are_kept…`. The six headings were not counted one by one in the live report (it opens with Summary). |
| 4 second PRD review refused, workflow review allowed | PASS | Engine `…second_review_is_refused_while_one_runs`, `a_workflow_review_and_a_prd_review_can_run_side_by_side`; App `m27_a2_second_prd_review_is_refused…`. |
| 5 `prd-rewrite` opens a diff, loads as unsaved draft, file unchanged | PASS | Engine/App tests above; live PRD file bytes equal before and after. |
| 6 A1.5–A1.10 and A1.14 for PRD review | PASS | One shared service (`ai_job.rs`): the A1 engine tests drive that code; the PRD job kind was run live to Completed only, not live-cancelled or timed out separately. |

### A3 AI Assisted PRD Generation

| Row | Result | Evidence |
|---|---|---|
| 1 page: text, template (built-in, blank, custom), separate writer and reviewer, No review | PASS (App only) | `m27_a3_*`; custom template in `prd_ai_custom_template.rs`. |
| 2 writer then reviewer, two temps, "writing" then "reviewing" | PASS | Live: steps `["writing","reviewing"]`, temps `ai-prd-writer` then `ai-review`, writer 77 s, reviewer 138 s. Different models per step: engine `generation_runs_writer_then_reviewer…`. |
| 3 preview under AI drafts with review notes; nothing in `prds/index.json` before Accept | PASS | Live: no `PRD-` in the index before Accept; the draft carried the review text. The AI-drafts strip drawing was not seen in a window. |
| 4 Accept → next PRD-N, sections and `###` match | PASS | Live: Accept created PRD-1 (1773 bytes), every `##`/`###` heading of the draft is in the file, the draft folder is gone. |
| 5 Edit opens unsaved; Discard asks, then removes the folder | PASS (App only) | `m27_a3_discard_asks_first_and_edit_text_is_what_gets_accepted` (accepted difference A3.5 applies). |
| 6 Regenerate keeps old preview until the new one is ready | PASS | Engine `without_a_reviewer…regenerate_keeps_the_old_one`; App `regenerate_and_discard_update_the_drafts_list`. |
| 7 preview survives restart; newest 10 drafts | PASS | Engine `drafts_survive_a_restart_and_only_the_newest_ten_are_kept`. |
| 8 writer failure → Failed, text kept | PASS | Engine `a_writer_failure_leaves_no_draft_and_no_prd`; App `m27_a3_a_failed_writer_keeps_the_users_text`. |

### A4 Templates

| Row | Result | Evidence |
|---|---|---|
| 1 old template (no `subsectionCount`) loads, previews, creates a PRD | PASS | `am-core` `a4_1_…`; App `m27_a4_old_template_without_subsection_count_loads_and_creates_a_prd`. |
| 2 subsection survives save, reopen and PRD creation as `###` | PASS | `am-core` `a4_2_*`, engine `m27_templates::a4_2_…`, App `m27_a4_added_subsection_survives…`. |
| 3 Delete at top, confirm, Cancel keeps, built-in has no Delete | PASS (App only) | `m27_a4_delete_template_confirms_cancel_keeps_and_prds_stay`, `m27_a4_removing_a_section_with_subsections_asks_first`. |
| 4 PRDs from it stay; revision conflict message and refresh | PASS (App only) | same plus `m27_a4_delete_refused_by_a_revision_conflict_says_so_and_refreshes`. |

### A5 Board drag and drop

| Row | Result | Evidence |
|---|---|---|
| 1 drag moves the card, target highlighted, click still selects | PASS (App only) | `board_drag::dragging_to_another_column_moves_the_card`, `board_view_builds_while_dragging`. The highlight and the real mouse press were not seen. |
| 2 Esc, release outside, focus loss cancel | PASS (App only) | `esc_focus_loss_and_release_outside_cancel`. |
| 3 outside edit during a drag → refused, file keeps the outside value | PASS | Engine `board_drop::a5_3_*` (2 tests, real `tasks.json`), App `card_moved_elsewhere_during_the_drag_is_not_moved`, `m27_a_refused_board_drop_reaches_the_ui_as_a_plain_fault`. |
| 4 after scrolling, edge auto-scroll, moved window | **NOT CHECKED** | No test for edge auto-scroll or for a drag in a moved window; not by hand. |
| 5 buttons and Status list unchanged, Done keeps assignee, By-PRD no drag | PASS | Engine `a5_1_a_drop_moves_the_card_and_keeps_the_assignee_on_done`; App `by_prd_view_has_no_drag`; the older board tests stayed green in the full run. |

### A6 Undo/redo

| Row | Result | Evidence |
|---|---|---|
| 1 each 4.3 file: type, Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z | PASS (App only, partial) | `undo.rs`/`app/update/undo.rs` tests (input, editor, composer history, voice) and the PRD/workflow tests. Not typed in each of the 23 screens, and not in the running window. Coverage of the other screens rests on A6.2. |
| 2 grep gate | PASS | `undo::tests::no_screen_builds_a_bare_text_box` passes. My own grep finds 5 bare calls (`ask.rs:402`, `prd.rs:1554`, `prd.rs:1625`, `chat.rs:1246`, `composer.rs:668`), each marked `// undo-wired` and hand-wired with `undo_on_action` + `undo_key_binding`: a looser rule than the plan's ("only `plain_input`"), accepted by the test. |
| 3 secret value and Providers env editor: no history, Ctrl+Z does nothing | PASS (App only) | `connections.rs:245` and `providers.rs:276/293` use `plain_input` / `plain_editor` (no wrapper, no history). By reading; not typed. |
| 4 only the focused field; terminal focused → Ctrl+Z reaches the terminal | **NOT CHECKED** | The path is `view.rs` → `UndoMsg::Request` → `FindFocusedKey` → fallback `raw_key`. Read, not run. Needs a real focused terminal. |
| 5 load / section switch resets history; rewrite, image reference, composer recall are one step | PASS (App only) | `m27_fe3_*` (3 PRD, 1 workflow), `composer_history_recall_is_one_undo_step`, `voice_transcript_is_one_undo_step`, scope drop tests. |
| 6 no history after restart, nothing on disk | PASS | `undo.rs` and `update/undo.rs` have no file writes (grep); the live floors contain no undo file. |
| 7 250 steps keep 200 | PASS | `keeps_the_newest_200_steps`. |

### A7 Agents list

| Row | Result | Evidence |
|---|---|---|
| 1 900 px: both scrollbars, header scrolls, names fixed | PASS (App only) | Screenshot `Progress/m27-test-shots/a7-agents-list-900px-demo.png` (demo data, 900 px): horizontal and vertical scrollbars visible, AGENT column left, header cut at the right. Scrolling and pinned names while scrolling were **not** exercised. |
| 2 Sleep / Hand off / Archive / Stop reachable and work | **NOT CHECKED** | They are off-screen at 900 px in the screenshot; reaching them needs scrolling. |
| 3 Main, moved window, narrow layout, each scrolls on its own | PASS (App only) | `m27_fe3_moved_window_list_has_pinned_names_and_its_own_scroll_state`. |
| 4 Archived toggle and Temps reachable; row height, terminal split, full width unchanged | **NOT CHECKED** | Only `agents_table_builds_in_both_layouts` (builds, no assertions on geometry). |

### A8 Follow-ups

| Row | Result | Evidence |
|---|---|---|
| 1 installer message boxes, silent run only logs | PASS | Compiled the installer with `/DTestMode=1` and ran it against the **test identity**. Unowned registration: `Progress/m27-test-shots/a8-1-installer-unowned-registration.png`. Mismatched `/DIR`: `…-mismatched-dir.png`. Both show the folder. `/VERYSILENT` runs exit 1 with no dialog and a log line (`missing or unowned registered installation: exit`, `mismatched /DIR: exit`). Test key removed. |
| 2 `FOO_TOKEN` absent, `GITHUB_TOKEN` and `GH_TOKEN` present, opt-out | PASS | New `m27_token_env::a8_3_…`: real agent, dummy values; terminal printed `SEE=%FOO_TOKEN%/DUMMYGH456/DUMMYGHCLI789` (FOO_TOKEN not set). Opt-out: `merge_provider_env_blocks_tokens_unless_opted_out` (explicit env keeps FOO_TOKEN). **Note:** an *inherited* `FOO_TOKEN` is removed even for an opted-out agent, same as inherited API keys (`provider_wiring::inherited_api_keys_are_stripped_even_when_the_agent_allows_explicit_keys`). The plan text "the opt-out keeps FOO_TOKEN" holds only for tokens given in the provider's own env. |
| 3 login checks pass with a `*_TOKEN` sentinel | PASS | `login_checks_are_unchanged_by_a_token_sentinel --ignored`: claude, antigravity, opencode, codex pass (LoggedIn), cursor not installed. |

### A9 Regression

| Row | Result | Evidence |
|---|---|---|
| 1 M26b drift flows | PASS | `workflow_flow` (drift, dismissal, resolution, stale replica, auto-replicate) all green in the full run. |
| 2 drift partial failure (AMN-144) | PASS | New `m27_drift_partial::a9_2_…`: three targets, `CLAUDE.md` read-only. Outcomes: master ok, `.claude/CLAUDE.md` ok, `CLAUDE.md` "Access is denied" alone; `remaining` = [ClaudeMd]; the failed file keeps its bytes; no temp file left. |
| 3 M25/M26a PRD, duplicate, image, template flows; meeting-notes temps bypass switch and cap | PASS | The suites for those flows are green in the full run. The meeting-notes bypass has **no test**; `meeting_notes.rs` and the spawner path are unchanged by M27 (by reading). |
| 4 gates | **FAIL (pre-existing)** | fmt and clippy clean. The test suite is not green: see Gates. One test fails on a clean `HEAD`; two timing tests failed once in the full run. |

## Findings

| # | Severity | Finding | Steps to reproduce |
|---|---|---|---|
| F-1 | Low | **False "changed while the job ran" warning.** The app's own auto-replicate (log: `workflow auto-replicate AGENTS.md → CLAUDE.md`) creates a missing `CLAUDE.md` 0.1 s before the review temp starts, and the hash watch blames "the AI agent or someone else". The user gets a warning they cannot act on. The report is not marked stale. | A project with `AGENTS.md` and no `CLAUDE.md`; run a workflow review (live test `live_workflow_review_to_a_finished_report`). Warning: "`CLAUDE.md` changed while the job ran…". Fix idea: take the watch hashes after the replicate step, or ignore a file that did not exist before. |
| F-2 | Low | A1.2 has no test at the 89% / 90% boundary. | Code: `ai_pick.rs:239`. |
| F-3 | Info | The plan text for A8.2 ("the opt-out keeps FOO_TOKEN") only holds for explicit provider env; inherited tokens are stripped for every agent (consistent with API keys). | See A8.2. |
| F-4 | Info | Pre-existing failing test on `HEAD`: `cancel_flow::restart_with_question_dialog_on_screen_stops_typing_until_gone` (5 of 5 on `0fcdb20`). Not caused by M27, but it blocks a green `cargo test --workspace`. | `cargo test -p am-engine --test cancel_flow restart_with_question_dialog -- --test-threads=1`. |
| F-5 | Info | Timing flakes under load: `queue_nonblocking_flow` (reads the agent view right after the queue event) and `sleep_flow::auto_sleep…`. Pass alone. | Full workspace run. |

## Files I added (tests only, no product code changed)

- `crates/am-engine/tests/m27_live.rs` (4 ignored live tests; run `cargo test -p am-engine --test m27_live -- --ignored --nocapture --test-threads=1`, spends a little Claude quota on haiku).
- `crates/am-engine/tests/m27_token_env.rs` (A8.2/A8.3).
- `crates/am-engine/tests/m27_drift_partial.rs` (A9.2).
- Screenshots: `Progress/m27-test-shots/` (3 files).

## Left undone

Hand checks in the real window: A1.13, A5.4, A6.4, A7.2, A7.4, and the "seen in a window" parts of the App-only rows. They need someone with the real mouse and keyboard, or a second real-engine instance (the single-instance mutex blocks that while the user's app runs). The user can do these in about 10 minutes from the list above.

## Fixes after test (m27-fix2, AMN-186, 2026-12-24)

The Tester's verdicts above are unchanged. This section records what was fixed afterwards and the evidence.

| Item | Result |
|---|---|
| **F-4** `cancel_flow::restart_with_question_dialog_on_screen_stops_typing_until_gone` | **A product bug, not a test bug.** Logged bytes (test assertion now prints `rx.log`): the engine typed `"AFTER_RESTART_MSG\r"` (a queued *prompt* that survived the restart; not a brief, resume prompt, trust answer or Esc). Trace at the typing point: `state=Idle ready=true screen=""`. After a restart the session counts as quiet and ready before the CLI has painted anything, so the queue typed into a blank terminal. A real question dialog painted a moment later would have received that line (and Enter). Fix in `am-engine`: `Runtime.restored_open` (open items that survived the start, set in `reset_queue_for_start`) and `can_deliver` (`queue.rs`): such an item is not typed while the screen shows no text. The assertion and sleeps are unchanged (one diagnostic message added to the assert). Before: failed 1/1 on this tree (and 5/5 on HEAD per the Tester). After: 12 of 12 passes in a row, and the whole `cancel_flow` binary 29/29. A first, broader gate (any blank screen) broke `cancel_turn_refusals_and_timeout_never_double_presses` (a fake CLI that never prints); it was narrowed to restored items and that test passes again. |
| **F-1** false "CLAUDE.md changed while the job ran" | Two causes. (1) The app's own auto-replicate wrote `CLAUDE.md` after the job took its hashes: new `Floor::ai_note_own_write` (`ai_job.rs`) called from the replicate in `workflow.rs`; a watched file that was missing at job start takes the app's bytes as its start hash. (2) The watch labels `CLAUDE.md` and `.claude/CLAUDE.md` were both `CLAUDE.md`, so they shared one hash slot: the second is now labelled `.claude/CLAUDE.md` (`workflow_review.rs`). Tests in `ai_job_flow.rs`: `the_apps_own_replicate_during_a_run_never_warns` (fails without the fix, passes with it), `a_real_change_to_the_replicated_file_still_warns`, `a_file_created_by_someone_else_during_the_run_still_warns`. |
| **F-2** limit warning 89% / 90% | `limit_warning_lines` extracted from the view (`screens/ai_pick.rs`); test `a1_2_the_limit_warning_is_absent_at_89_percent_and_shown_at_90` (89 none, 90 and 100 shown, reset time in the text). |
| `queue_nonblocking_flow` snapshot race | Confirmed by reading: the test waits for the `Queue` event, then reads the latest `Floor` event once; they are separate events. Three asserts of `queue_failed` now wait for the snapshot. |
| `sleep_flow::auto_sleep_applies_to_lead_only…` | **Cause not proven; left as it was.** 5 of 5 alone, and green in the full run; no change made. |
| A1.13 Close while a review runs | `a1_13_close_while_a_review_runs_keeps_the_job_and_show_reopens_it` (workflow_tests): Close sets `review_open` false, job stays Running (not cancelled), the toolbar strip's job is there (`screens::workflow::toolbar_job`, extracted for the test), Show reopens it on the same job, the job finishes with the panel closed and the report is kept. |
| A5.4 edge auto-scroll, moved window | `edge_auto_scroll_ticks_scroll_while_resting_and_stop_when_not` (one scroll task per tick at an edge, none in the middle, after leaving the column, after the drop, or in a column too short for an edge zone) and `a_moved_folder_window_does_not_cancel_or_end_a_drag_in_the_main_window`. **Bug found and fixed:** `DragMsg::WindowEnd(win)` took the drag *before* checking the window, so a mouse release reported by another window (a moved folder) silently threw away a drag in the main window. It now ignores another window's release. The board is drawn in the main window only (a moved window has "Task board" as an open-in-main link), so a drag cannot start in a moved window. |
| A6.4 Ctrl+Z with a terminal focused | Three layers: `term::tests::a6_4_…` (focused terminal turns Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z into its own bytes and captures the event), `app::view::tests::a6_4_…` (the key listener, extracted as `window_event`, makes an undo request only for a free key, never for a captured one), `update::undo::tests::a6_4_…` (a terminal key changes no text box and its history stays). |
| A7.2 / A7.4 narrow layout | Button list extracted as `row_actions`; both tables use the same `agent_parts`. `a7_2_row_actions_…` checks Open, Sleep, Hand off, Archive, Stop, Restore and their messages on every demo agent (and that each button kind occurs). `a7_4_narrow_group_rows_…` checks the Archived toggle (`ToggleArchived`, and that it changes the list) and the Temps link (`Nav(Guardrails)`), builds the narrow table, and pins the wide layout's column widths, action width and row height to their values before M27. |

### Still needs a hand check (no real mouse or keyboard was used)

- A1.13: that the strip really sits in the toolbar and Show review looks right (state and message flow are tested, not pixels).
- A5.4: dragging in the running window: the scroll speed feels right, the highlight, and a real release over a second window.
- A6.4: Ctrl+Z in a real focused terminal pane (the terminal canvas, listener and update are tested separately, not as one chain in a window).
- A7.2 / A7.4: the two scrollbars at 900 px, pinned names while scrolling, buttons reachable by scrolling right, row height and terminal split unchanged by eye.

### Gates

- `cargo fmt --all -- --check`: clean. `cargo clippy -p am-engine -p am-app --all-targets -- -D warnings`: clean.
- `cargo test --workspace --no-fail-fast -- --test-threads=1` (82 test binaries): **2091 passed, 2 failed, 17 ignored.** The two failures were `am-engine --lib live::tests::a_busy_model_is_reported_behind_then_the_oldest_pieces_are_skipped` (`live.rs:1295`, `!marks.is_empty()`) and `meeting_flow::transcribing_again_uses_the_chosen_model_and_the_step_can_be_stopped` (`meeting_flow.rs:426`, "meeting-failed" not in the log). Both pass alone 3 of 3, and a full rerun of the `am-engine` lib (424 passed) and of `meeting_flow` (9 passed) was green. Neither file is in my diff. Cause not proven; both are timing-based (a busy-model pace and a transcription step under load), so they are reported as **unexplained one-off failures under load**, not as fixed. `sleep_flow` and `queue_nonblocking_flow` passed in the full run.
