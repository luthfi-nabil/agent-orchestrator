# Review M27 (AMN-179)

Reviewer: m27-review, 2026-12-24. Scope: all uncommitted and untracked changes against HEAD `0fcdb20`, checked against `plan-m27.md`.

## Verdict: CHANGES-REQUESTED

Three must-fix findings. All three are local fixes; the AI job service itself is sound.

"Confirmed" means I reproduced it with scratch code outside the repo. "By reading" means I followed the code but ran nothing.

## Must-fix

### M1. Pressing a card scrolls every board column back to the top (A5.1, A5.4)
- **Where:** `am-app/src/screens/board.rs:513-524` (`column_view`), `:732-737` and `:778` (`board_area`).
- **Failure:** `column_view` returns `container(column)` when idle, but `container(responsive(mouse_area(column)))` once a card is pressed. `board_area` adds a `stack!` when the drag becomes active, and puts a notice in front of the board. Iced keeps widget state by position and type, so each change discards the scroll offset. In a scrolled column the card jumps away from the pointer on the press, again when the drag starts, and again on release. Pressing a card only to select it does it too.
- **Evidence:** confirmed. A scratch program with the same widget structure, run through Iced 0.14's `UserInterface`: offset 500 became 0 on press, on drag start, on release and when a notice appeared; an idle redraw kept 500. Not watched in the real window.
- **Fix:** build the same widget tree in every state (always the `responsive` + `mouse_area` + `stack` with an empty layer, and a fixed slot for the notice). Add a test that reads the scroll offset across idle, press, drag and release.

### M2. An AI rewrite that contains a code block is cut short and offered as complete
- **Where:** `am-core/src/ai_job.rs:126-159` (`extract_rewrite`); the briefs at `am-engine/src/ai_job_brief.rs:14`, `:21`, `:34` do not mention inner code blocks.
- **Failure:** the first plain closing fence inside the rewrite ends the outer block. The rest is dropped with no error, and "Load into editor" / "Apply" offers the shortened text. If the user saves it, the later sections are lost. Workflow files and PRDs often contain code blocks. The plan asks for one complete block.
- **Evidence:** confirmed. A rewrite with a `json` example followed by `## Section after the example` returned `Ok` with everything after the example missing.
- **Fix:** tell the temp to use a longer outer fence (four or more backticks), and reject a rewrite when the fences after it do not balance. Add a test for each.

### M3. Undo history outlives the dialog or document it belongs to (plan 4.2, A6.5)
- **Where:** `am-app/src/app/update/undo.rs:162-219` (`undo_scope_sync`) and `am-app/src/undo.rs:561-606` (`step`).
- **Failure:** only the PRD dialogs and PRD/workflow documents drop their history. Other keys stay after the dialog closes: `board.newcard.*`, `form.*`, `handoff.*`, `automations.*` and more. `handoff.*`, `form.*` and `automations.*` keys also carry no folder scope, so closing the tab does not drop them. Two results:
  - Ctrl+Z in a newly opened dialog puts back text from the previous one (`step` does not check the current text of a text input).
  - The template Markdown editor uses one key for all templates (`screens/prd_templates.rs`, `prd.template.markdown`). After typing once in template A and opening template B, Ctrl+Z puts A's text in B's editor, and Save would write it to B. The same path brings a sent message back into the composer, although the plan says Send restarts the stack.
- **Evidence:** confirmed on the real `undo.rs` module: all three cases returned the old text. The screen wiring is by reading.
- **Fix:** drop a dialog's keys when it closes, add the template id to the template keys, put the folder scope in every key, and treat a step as stale when the current text is not what the history last saw (for inputs, and for an editor's first undo).

## Should-fix

All by reading.

- **S1. Temps switched off do not stop a waiting job.** `ai_try_start` (`am-engine/src/ai_job.rs:385-430`) checks only the cap. A job that is waiting for a slot, or between writer and reviewer, still starts a temp. The switch is checked only at the start (`:316`).
- **S2. A finished draft stays hidden when its reviewer fails or is cancelled.** The draft is on disk, but the UI asks for the draft list only on completion (`app/update/prd_ai.rs`, about `:633`). It appears after the PRD page is reopened.
- **S3. A restored queue item can wait for good.** `queue.rs:638` holds it while the screen has no visible text. A custom command that prints nothing until typed to never gets it, and no reason is shown. Real CLIs paint text, so this is limited to custom commands. Add a time limit or show the reason.
- **S4. AI temps are treated as normal agents in two places.** Starting an AI review can make auto-replicate create provider files in the user's project (`workflow.rs:462` skips only meeting-assist agents), and an AI temp can be picked for a hand-off (`handoff.rs:557`, `:646`, `:730`, `:776`). `is_app_duty()` (`am-core/src/registry.rs:105`) looks made for this but is never called.
- **S5. The reviewer step of "generate and review" does not watch `board.md` and `tasks.json`** (`prd_ai.rs:507`); plan 1.5 says always.
- **S6. An interrupted job comes back after Run again.** Its folder stays for up to 24 h, so each restart shows "Interrupted" again and overwrites the writer and reviewer picks.
- **S7. An old PRD review can be loaded over a newer PRD.** `review_is_stale` (`app/update/prd_ai.rs:502`) uses only the saved flag for history items, not the PRD's current text. The diff is shown and nothing is saved by itself.
- **S8. The engine does not check that the provider and model are in the list** (plan 1.4); only the UI does.

## Notes

- `req.job` is not checked with `safe_name` in the engine. Only the UI creates these ids today, but an empty id would point at the whole `ai-jobs` folder. Draft and review names are checked.
- On a busy floor, `tasks.json` and `board.md` change often, so most jobs will show a "changed" warning (as planned).
- Regenerating the oldest of 10 drafts removes it before the two can be compared.
- "Do not message anyone" is only an instruction to the AI temp; nothing enforces it.
- The undo grep test accepts lines marked `// undo-wired`, which is looser than the plan.
- API key opt-out: inherited `*_TOKEN` variables are still removed for an opted-out agent, the same as inherited API keys (Tester F-3).

## The nine points

| # | Result |
|---|---|
| 1 AI job lifecycle | Cancel, crash, timeout, sweep and floor close are sound by reading; no job can stay in Running and no user file is overwritten. The brief tells the temp its input is data, not instructions. Issues: M2, S1, S2, S4, S5, S6. |
| 2 Restart fix | Safe for real CLIs; S3 for silent custom commands. A dialog painted after the first text still depends on the existing dialog detection and quiet time. |
| 3 Own-write exception | Sound. It only fills in a missing start hash, so a later change still warns. |
| 4 `*_TOKEN` rule | Sound. No value is printed or logged; the Tester's login check passed. |
| 5 Undo/redo | Secret fields, caps, no disk writes and terminal Ctrl+Z are fine. History lifetime is not: M3. |
| 6 Board drop | The engine re-checks the card's status under the lock, and another window's release is ignored. Scroll reset: M1. |
| 7 Old files | Missing fields have defaults; by reading. |
| 8 Installer | Boxes are guarded for silent runs and nothing else is touched; by reading. |
| 9 Changed tests | None weakened in the diffs I read. The test for an unavailable reviewer was replaced because that state no longer exists. One leftover: the unused `is_app_duty()`. |

## The two flaky tests

Both look like races in the tests, not M27 defects. M27 changes none of `live.rs`, `meeting.rs` or `meeting_flow.rs`. The causes are by reading; only the second failure was seen in my runs.
- `live::tests::a_busy_model…`: `live.rs:634` sends `Skipped` before the marker segment is written. The test stops waiting at `Skipped` and reads the segments at once.
- `meeting_flow::transcribing_again…`: this one also fails when run alone, more often than reported (5 of 7 of my runs; the earlier report was 3 of 3 passing). `fail_step` in `meeting.rs` saves the `Failed` state to disk at once, but `log` (`meeting.rs:194`) only queues the `meeting-failed` line, which is written at a later flush. The test waits for the state on disk, then reads the log at once. I did not run it on a clean HEAD, so "it failed before M27 too" is likely but not proven.

Fix: wait for the marker segment and for the log line.

## Gates

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| am-core `ai_job`, `board`, `prd_template` | 34 passed |
| am-engine `ai_job_flow` 14, `ai_job_cli_flow` 5, `prd_ai_flow` 9, `board_drop` 3, `m27_templates` 1, `cancel_flow` 29 | all passed |
| am-engine lib: `workflow_review`, `provider::tests`, `a_busy_model…` | 25 passed, 3 ignored |
| am-app: `undo`, `board_drag`, `prd_ai`, `ai_pick`, `m27`, `a6_4` | 60 passed |
| am-engine `meeting_flow::transcribing_again…`, run alone | **failed 5 of 7 runs**, always at `meeting_flow.rs:426` |

The full workspace run was not repeated, as instructed (last run: 2091 passed, 2 failed as above).

## Not checked

- Nothing was tried in the real window: M1 and M3 as seen by a user, the 900 px Agents list, Ctrl+Z in a real terminal, or the mockups side by side.
- Read only in part: the `*-m27.html` mockups, `prd.rs`, `prd_map.rs`, the demo backend (`fake_*.rs`) and parts of the Agents list. Not read: the developer notes in `Progress/m27-*`, and `architecture.md`.
- No live AI job and no installer run; I relied on the Tester's evidence.

## Fixes: engine

By m27-fix-be, 2026-12-24 (AMN-187). Each finding was confirmed in the code, and each new test was seen failing before its fix. "fixes" below is `am-engine/tests/m27_review_fixes.rs`.

- **M2:** fixed in both parsers (`ai_job::find_rewrite`, also behind the workflow's `review_rewrite`): CommonMark fences, and a block with an equally long fence inside or after it is refused with a reason; the three rewrite briefs ask for four or more backticks. The PRD writer path has no cut (it saves all of `out.md` minus a leading title). Tests: `am-core` `a_rewrite_with_an_equally_long_inner_block_is_refused_not_cut`, `a_longer_or_tilde_outer_fence_keeps_every_inner_block`, `crlf_and_no_inner_block`, `commonmark_fence_rules`, `a_rewrite_with_a_code_block_is_whole_or_absent`; `briefs_that_allow_a_rewrite_ask_for_a_longer_outer_fence`.
- **S1:** a waiting job and the reviewer step are `Refused` with the temps-off reason. Tests (fixes): `a_waiting_job_is_refused_when_temps_are_switched_off`, `the_reviewer_step_is_refused_when_temps_were_switched_off_while_the_writer_ran`.
- **S3:** the held item carries the reason in the queue view (the UI must show it for a queued item); only `custom` releases it after `EngineConfig::blank_release` (60 s); F-4 is unchanged for every other provider. Tests (fixes): `a_custom_agents_held_item_says_why_and_goes_in_after_the_blank_time`, `another_providers_item_stays_held_on_a_blank_screen_with_the_reason`.
- **S4:** replicate and hand-off use `is_app_duty()`; the own-write exception is kept. Test (fixes): `an_ai_temp_triggers_no_replicate_and_is_no_handoff_target_or_source`.
- **S5:** the reviewer step gets and watches `board.md` and `tasks.json`. Test (fixes): `the_reviewer_step_watches_board_md_and_tasks_json`.
- **S6:** accepting a new job deletes interrupted job folders of the same kind (same PRD for a PRD review); no UI signal is needed, and no dismissal exists. Test (fixes): `run_again_removes_the_interrupted_job_of_the_same_subject_for_good`.
- **S7 (engine half, asked by m27-fix-ui):** a saved PRD review keeps the hash of the PRD it was started on (`PrdReviewItem::prd_hash`, empty for old reports). Test (fixes): `a_saved_prd_review_keeps_the_hash_of_the_prd_it_reviewed`.
- **S8:** writer and reviewer are checked against the configured list (`default`, the provider's default model and user-added models stay valid). Claude Code and Antigravity follow the orchestrator setting's rule (any `claude-*` id or alias); `custom`, and Codex/OpenCode with no known live list, take any name. Tests (fixes): `a_provider_or_model_outside_the_configured_list_is_refused`, `a_model_the_user_added_in_the_provider_settings_is_valid`.
- **Job id (Notes):** checked with `safe_name`. Test (fixes): `a_job_id_that_is_not_a_safe_name_is_refused`.
- **Flaky tests:** both races proven with a 500 ms delay injected at the gap (failed every time); the tests now wait for the marker segment and for the log line. No product change: the log line is written in the same tick, before any meeting event is sent. 20 of 20 passes each, run alone.

## Fixes: UI

m27-fix-ui, 2026-12-24 (AMN-188). Every finding below was confirmed in the code. Tests are in `am-app/src/app/m27_fix_tests.rs`; they drive the real views through a headless Iced `UserInterface` (`app/headless_ui.rs`, new dev-dependency `iced_runtime`). Each was seen to fail before its fix.

- **M1 (board):** the column, the ghost layer, the drop notice, the PRD strip and the `tasks.json` warning now keep a fixed place in the widget tree. Tests: `m1_press_drag_release_and_cancel_keep_the_scroll_offsets`, `m1_notices_and_the_prd_strip_keep_the_scroll_offsets`. The board is drawn in the main window only (a moved window links to it), so there is no moved-window board to test.
- **M1 (same problem elsewhere):** fixed slots for the Agents list workflow banner, the PRD list notices and AI drafts strip, the generate page notice, and the banners above the PRD and workflow editors. Tests: `m1_the_workflow_banner_keeps_the_agents_list_scroll`, `m1_a_prd_list_notice_keeps_the_search_box_focused`, `m1_a_generate_page_notice_keeps_the_prompt_focused`. The two editor changes have no test of their own.
- **M3 (stale steps):** a step is dropped when the box no longer shows the text its history last saw (inputs, and an editor's first undo).
- **M3 (dialogs):** a dialog's histories end when it closes. Tests: `m3_a_reopened_new_card_dialog_has_no_old_history`, `..._agent_form_...`, `..._handoff_dialog_...`, `..._automations_dialog_...`.
- **M3 (templates):** the builder's keys name the opened template. Test: `m3_the_template_editor_of_another_template_keeps_its_own_history`.
- **M3 (Send):** the composer and chat stacks restart on Send. Test (composer; the chat path has none): `m3_the_composer_history_restarts_on_send`.
- **M3 (folder scope):** floor-bound keys carry the folder; closing a tab also drops the search boxes keyed by a bare id. Test: `m3_closing_a_folder_tab_drops_the_histories_of_its_boxes`. The Connections port, Providers fields, folder path and speech hints are app-wide and have no folder in the key.
- **M3 (normal undo):** test `m3_undo_and_redo_still_work_inside_a_dialog`; the existing ticket-prefix and one-step rewrite tests pass.
- **S2:** the draft list is asked for on any final phase of a generation. Test: `s2_a_draft_shows_at_once_when_its_reviewer_fails_or_is_cancelled`.
- **S3 (UI half, asked by m27-fix-be):** a held queued item shows its reason. Test: `s3_a_held_queued_item_shows_why_it_waits`.
- **S6:** a new accepted run removes the old interrupted job from the UI's state (the engine deletes its folder). Test: `s6_a_new_run_removes_the_old_interrupted_job`.
- **S7:** a history review is stale when its `prd_hash` differs from the open PRD's hash, in the warning and the history tag. Reports without a hash keep their saved flag. Test: `s7_a_history_review_of_an_older_prd_text_counts_as_stale`.
- **Test edits:** `m27_fe3_a_template_section_edit_...` builds the new key; `prd_map/real_engine_tests.rs` lists its model `m` in the provider settings, because the engine now refuses unlisted models. No assertion changed.

## Re-review (AMN-189)

By m27-review2, 2026-12-24. Read against HEAD `0fcdb20`. Stopped at the Claude 5-hour limit (99%): my own targeted test runs were not done; test results below are from lead's full run.

### Verdict: CHANGES-REQUESTED

One must-fix (R1).

### Must-fix

**R1. Ctrl+Z cannot take back a loaded AI rewrite (A6.5; plan 4.2).**
- **Where:** `am-app/src/undo.rs:130-137` (`DocTarget::key`), `app/update/undo.rs` (`FindFocusedKey`, `UndoMsg::Focused`), `app/view.rs` (`window_event`).
- **Failure:** the step is stored under `prd.doc@...` or `workflow.doc@...`, but no widget has that id. Ctrl+Z only finds the history of the focused box; with no focused box it runs the old fallback. So the step is never reached.
- **Effect:** the workflow editor has an "Undo suggested rewrite" button. The PRD editor has none: unsaved edits made before "Load into editor as draft" cannot be brought back.
- **Why the tests pass:** `m27_fe3_loading_a_prd_rewrite_is_one_undo_step` and its workflow twin send `UndoMsg::Focused` with the document key themselves. By reading; not reproduced in a window.
- **Fix:** let Ctrl+Z/Ctrl+Y in the PRD and workflow editors fall back to the document step when the focused box has no usable step, or no box is focused. Add an undo button to the PRD editor. Test through the headless window with real key events.

### Should-fix

- **R2. A running PRD review is not shown after Close.** Plan 1.10 and `design/prd-review-m27.html` (state "Closed while running") want the job strip with Cancel in the editor toolbar. `screens/prd.rs` `editor_top_bar` has only "Review with AI"; pressing it shows the job again. The workflow editor has the strip.

### Notes

- The memory cap box (`screens/memory.rs:536`) drops non-digits but uses `undo_input`, not `undo_input_with`. After typing a letter, Ctrl+Z does nothing and clears that box's history.
- A new job deletes the interrupted job's folder before it knows whether the temp can start. If the start is then refused, "Run again" is gone after the next restart.
- A rewrite in a three-backtick block followed by another code block is refused although it may be complete. The two cases cannot be told apart; the brief asks for four or more backticks and the report stays readable.

### Earlier findings

| Finding | Result (by reading, unless noted) |
|---|---|
| M1 | Fixed. Fixed slots and one widget tree; tests read real scroll offsets through the headless window. |
| M2 | Fixed. The parser covers nested, `~~~`, CRLF and indented fences; ambiguous blocks are refused with a reason. |
| M3 | Fixed: dialog, template, folder and Send cases. Normal undo/redo and the ticket prefix are sound. R1 is a separate gap that existed before the fix. |
| S1 | Fixed. The switch is checked on every start attempt, also for the reviewer step. |
| S2 | Fixed. Drafts are listed on every final phase. |
| S3 | Fixed. Only `custom` is released after 60 s of a blank screen; all other providers stay held. A custom command that paints a dialog later than that could still receive the text. |
| S4 | Fixed. Replicate and hand-off use `is_app_duty()`. |
| S5 | Fixed. The reviewer step gets and watches both files. |
| S6 | Fixed. Only folders in `ai-jobs` marked `Interrupted`, same kind (and same PRD), are deleted. |
| S7 | Fixed. The saved PRD hash is compared with the open PRD's. |
| S8 | Fixed. Any `claude-*` id passes, so `claude-opus-5-6` and `claude-sonnet-5-6` are valid; default and user-added models pass, and settings changes reach open floors. |
| Job id | Fixed with `safe_name`. |
| Two racing tests | Fixed. They wait for the marker segment and the log line; nothing was weakened. |

- **Parts without a test:** the banner slots in both editors are always pushed, and the chat box resets its undo history on a successful send. Both sound by reading.
- **Changed tests:** none weakened in the diffs I read. Removed review assertions belong to the old isolated runner; I did not map each one to a replacement.
- **Screens against the mockups:** read in code only. Besides R2, the known A3.5 difference (Edit is a plain text box) remains.

### Gates (lead's run, `Progress/m27-full-run-2026-12-24.log`)

`FMT_OK`; workspace tests 2127 passed, 0 failed, 17 ignored, `TEST_EXIT 0`. I found no separate clippy result line, so I do not confirm clippy.

### Not checked

- My own targeted test runs, and anything in the real window.
- The board, Agents list and AI-review mockups side by side; the demo backend; the rest of the workflow review panel; `prd_map/real_engine_tests.rs`.

### To try by hand

1. Load an AI rewrite into a PRD, then press Ctrl+Z (R1: expected to fail today).
2. Scroll a board column, press, drag, drop and cancel a card: no column jumps.
3. Agents list at 900 px: scroll both ways and use the row buttons.
4. Type, undo and redo in the composer, a PRD section and the ticket prefix; press Ctrl+Z in a terminal.
5. Close the PRD review panel while a review runs (R2).

## Fixes: re-review

By m27-fix3, 2026-12-24 (AMN-191). Each finding was confirmed in the code, and each new regression test was seen failing before its fix.

### R1: Ctrl+Z after a loaded AI rewrite

- **Cause confirmed:** the document step sat under `prd.doc@...` / `workflow.doc@...`, ids no widget has. In a headless window with real key events, 10 new or changed tests failed before the fix.
- **Fix:** an editor page (one PRD, the template builder, the workflow editor) that holds a document step is one timeline (`undo.rs` `page_of`, `app/update/undo.rs` `undo_key`). A focused box undoes its own newer steps; otherwise the newest step of the page goes first. Redo walks back in the reverse order. If the step belongs to another section, that section is selected first.
- **Exact restore:** undo now puts the kept document back (section ids, dirty flags, text) instead of parsing text again, so older typing can still be undone afterwards. A workflow rewrite gets fresh section ids for the same reason.
- **All four document steps:** PRD rewrite, workflow rewrite, template Markdown regenerated by a section edit or button, image reference.
- **Button:** "Undo suggested rewrite" in the PRD editor. It and the workflow button take the same step as Ctrl+Z, so Ctrl+Y brings the rewrite back.
- **Limits:** only on the screen that shows the editor, in the main window, with no dialog open. Reading the file from disk again (Reload, reopening) drops the step, so it cannot bring an old document back over a newer file. A section added, removed or moved by button after the load has no step of its own: undoing the load takes it back too, and Ctrl+Y brings it again.
- **Tests:** `headless_ui.rs` now sends a key through the widget tree, the real `window_event` and the focus lookup task. The two `m27_fe3` tests use it, as do the `a6_5_*` tests in `prd_tests.rs` and `workflow_tests.rs`. No test sends a document key by hand.

### R2: running PRD review after Close

The PRD editor toolbar shows that PRD's running review with Cancel and Show (`r2_a_running_prd_review_stays_in_the_editor_toolbar_after_close`).

### Notes

- **Memory cap box:** uses `undo_input_with` (`a_typed_letter_does_not_clear_the_memory_cap_boxs_history`).
- **Interrupted job:** its folder is deleted only when the new job's temp is running (`an_interrupted_job_is_kept_until_the_new_jobs_temp_has_started`, `a_refused_start_keeps_the_interrupted_job`).
- **Not changed:** the note about a three-backtick rewrite followed by another code block.
- **Not checked:** anything in the real window.

## Final review (AMN-192)

By m27-review3, 2026-12-24. Fixes of AMN-191 only, read against HEAD `0fcdb20`. Everything here is by reading; I ran no tests and no app.

### Verdict: MERGE-READY

No blocking defect found. This does not cover the test gate: lead's full run on 0.2.2 (`Progress/v022-full-run-2026-12-24.log`) was still compiling when I wrote this, so it must still pass.

### The AMN-191 fixes

| Item | Result |
|---|---|
| R1 keys | Fixed. The key goes `view.rs:34` (or the focused editor's own binding) → `app/update/undo.rs:45` → `undo_key` (`:198`). With a document step on the open page, a focused box undoes its own newer steps first, then the newest step of the page goes; redo runs in the reverse order. |
| R1 exact restore | Fixed. `restore_doc` (`prd.rs:640`, `app/update/undo.rs`) puts back the kept document with ids, dirty flags and selection. The side that is left is stored for redo. Loading the file from disk drops the step in both editors. |
| R1 terminal | Sound. The document step is used only on the PRD and workflow screens of the main window with no dialog open (`undo_page`, `app/update/undo.rs:160`). Elsewhere the old path to the terminal is unchanged. |
| R1 tests | Real key events through the widget tree, the real `window_event` and the focus lookup (`app/headless_ui.rs:246`). They cover focused, unfocused, newer typing, older unsaved edits, reload and another screen. Terminal Ctrl+Z keeps its own separate tests. |
| Undo button | Sound (`screens/prd.rs:555`). It takes the same step as Ctrl+Z, and Ctrl+Y brings the rewrite back. It hides once the text differs from the loaded rewrite; Ctrl+Z still works then. |
| R2 | Fixed (`screens/prd.rs:917`). Only a running job of the open PRD shows, with Cancel and Show. |
| Memory cap box | Fixed (`screens/memory.rs:536`). |
| Interrupted job | Fixed (`am-engine/src/ai_job.rs:475`, called at `:567` and `:886`). The folder goes only once the new temp runs. |

### Should-fix (not blocking)

**F1. A finished PRD review can be offered as current after the PRD was changed and saved.**
- **Where:** `app/update/prd_ai.rs`, `open_review_panel` and `review_is_stale`.
- **Failure:** review a PRD, let it finish, close the panel, change and save the PRD, then press "Review with AI" in the same app session. The old report is attached to a new panel that carries the new file hash, so it does not count as stale and "Load into editor as draft" is on. The same report in the history list does show "stale". This is the part of S7 that its fix did not cover; AMN-191 did not cause it.
- **Why it does not block:** nothing happens without the user's click, the changes can be viewed first, the text arrives as an unsaved draft, and Ctrl+Z now takes it back.
- **Fix:** keep the hash the job was started on and compare that one with the open PRD.

**F2. "Show" can name the wrong version.** `ReviewShow` sets "Your current draft" whenever the editor has unsaved edits, also when the running job reviews the saved version. "Review again" then sends the draft. Same file, `PrdAiMsg::ReviewShow`.

### Differences from the mockups a user would notice

None breaks a feature.

- **Board:** the line "Drag a card to another column…" and the By PRD note "Drag is off in By PRD" are missing, so nothing on screen tells the user that cards can be dragged.
- **Agents list:** only the footer hint about scrolling sideways for the actions is missing.
- **Workflow review:** the rewrite is applied inline in two steps ("Apply suggested rewrite to draft", "Confirm rewrite") instead of in a dialog. After a review ends with the panel closed, the editor shows no "Review done / Show report". The report line shows a raw UTC timestamp.
- **PRD review:** the panel has no input preview and no switch between saved version and draft (the choice is asked before it opens). History rows show only hours and minutes, in UTC and without a date (`short_time`, `screens/prd_ai.rs`), so reviews of different days look alike. The stale note always says the file changed "while the review ran", also when it changed later.

### Not checked

- Any test run, and anything in the real window, including colours, spacing and the narrow layouts.
- The generation, template and AI-review mockups, and M27 code outside the AMN-191 fixes and the four screens above.
- "By hand" items 1 to 5 of the re-review are still worth doing; item 1 is now expected to pass.
