# Backlog (hardening, milestone 9 / AMN-25)

Source: `plan-m9.md` Appendix A (81 items) plus the review findings of milestones 6 to 8. Written by the Backend Developer fix pass, 2026-11-17. Status words: **done** (fixed, test named), **found fixed** (already fixed in the code, test named), **closed, not fixed** (reason given; the Reviewer must accept), **gap** (not met, see note). A row with no test name has "no dedicated test" and is listed under *Gaps* below. Tests are in `crates\am-engine\tests\` (E), `crates\am-engine\src\` (ES), `crates\am-core\src\` (C) or `crates\am-app\src\` (A).

| ID | Item | Status | Test or reason |
|----|------|--------|----------------|
| L1 | Temp killed before delivery | done | ES `a_temp_with_no_folder_or_no_entry_is_cleaned_and_nothing_else_is_touched` |
| L2 | `.agentmonitor/` not excluded from git | found fixed | ES git.rs `floor_dir_is_excluded_once_and_non_repos_are_left_alone` |
| L3 | Message id collision | found fixed | E engine_extra (message id derived from the outbox file; recovery rule 1, ES `recovery_tests`) |
| L4 | Ping-pong has no bound | found fixed | C breaker `ping_pong_trips_both_agents_and_ignores_notes_or_replies`; E engine_flow `hop_limit_refuses_long_reply_chains` |
| L5 | Registry patch half applied | done | C registry tests (`update` works on a copy and restores on a failed save) |
| L6 | Device names as agent id | done | A form.rs `duplicate_and_reserved_ids_are_refused`; E floors/engine tests for `con-agent` |
| L7 | Quiet-mode CLI at a permission prompt taken as idle | found fixed | E provider_wiring `no_text_is_typed_while_the_screen_shows_a_permission_prompt` |
| L8 | UI thread re-reads every inbox file | found fixed | no dedicated test (frontend M9-F00) |
| L9 | Permanent agent uses temp default model | found fixed | no dedicated test |
| L10 | Slow hook causes a second Enter | done | `am-helper` is 0.6 MB; no dedicated test |
| L11 | Console window from Explorer | done | `windows_subsystem` GUI; checked with `objdump` (test-report-m9 H4b) |
| L12 | `god` accepted as lead name | found fixed | E provider_wiring `the_god_alias_is_gone` |
| T1-S1 | 150 ms between paste and Enter | closed, not fixed | no loss seen in any run; the gap stays |
| M2-R2 | Failed item sets agent idle in hook mode | closed, not fixed | not reproducible; `fail()` is reached only for unproven items |
| M2-R3 | Two "brief unconfirmed" messages | done | E engine_extra / queue_flow (one report per agent, `brief_reported`) |
| M2-R4 | Move hops a failed item | done | `move_never_hops_over_a_failed_item` |
| M2-R5 | Two opens of one folder race | done | E floors (folder reserved while opening) |
| M2-R6 | Login check hang on grandchild pipe | done | ES provider_login `a_hung_command_is_killed_at_the_time_limit` |
| M2-R7 | No measure of a slow tick | done | tick over 100 ms goes to the app log; no dedicated test |
| M2-R8 | Provider "allow API keys" overrides agent | done | rule stated: agent's OR provider's; ES provider_login `api_keys_removed_unless_the_agent_opts_out` |
| M2-R9 | Keys a CLI reads from its own files | closed, not fixed | the app cannot see them; the guide says so |
| M2-R10 | Free text on a `cmd.exe` line | done | ES provider_login (`shell_line_is_plain` refuses `& \| < > ^ %`) |
| M2-R11 | Login terminal keeps API key variables | done | ES provider_login `api_keys_removed_unless_the_agent_opts_out` |
| M2-R12 | PTY suites fail under parallel load | gap | run with `--test-threads=1`; `scripts\test.ps1` not written (see Gaps) |
| M2-NT1 | Gemini, Codex, Cursor never run live | closed, not fixed | CLIs not installed or signed in; `docs\spike-skills-providers.md` marks them unverified |
| M3-R3 | `last_raw` from a second read | done | E board_hardening |
| M3-R4 | Plan-board touches never expire | done | E board_extra `f4_3_an_agent_writing_other_files_does_not_cause_a_revert`, ES board `only_the_file_board_md_is_a_touch` |
| M3-R5 | Answer addressed by index only | done | E board_hardening (`AnswerAskChecked`) |
| M3-R6 | Answer saved but not sent | done | A `only_a_not_sent_failure_offers_resend` |
| M3-R7 | Typed answer cleared before the engine confirms | done | A faults/board (draft kept until the engine shows the answer) |
| M3-R8 | `askedAt: ""` | done | C board `f5_1_asks_get_asked_at_open_asks_skip_done_cards_and_open_ones_sort_oldest_first` |
| M3-R9 | No back-off on revert messages | done | E board_flow `plan_board_edit_by_another_agent_is_reverted_and_logged_the_lead_edit_stands` |
| M3-R10 | Unknown status word lost | done | `an_unknown_status_word_is_kept`, E `an_unknown_status_word_survives_the_apps_own_save` |
| M3-R11 | New card always `todo`; extras not built | done (partly) | column choice, deps, sender and proof label built; four mockup extras not built: closed, not fixed |
| M3-NT1 | Answer delivery Failed/Cancelled untested | done | A `only_a_not_sent_failure_offers_resend` (Failed); Cancelled: no dedicated test |
| M3-NT2 | Plan-board revert without hooks untested | gap | no test |
| M4-R5 | Timed trim loses a note | done | E memory_skills / memory_extra (trim re-reads and gives up on change) |
| M4-R6 | `_touched_` formats | done | C `touched_formats_are_read_and_odd_ones_rank_by_position` |
| M4-R7 | Skills UI names by folder | done | A skills screen (names by frontmatter) |
| M4-R8 | First skill of a running agent not seen | found fixed | E `skills_edge_cases_through_the_engine` |
| M4-R9 | Block description read as the mark | done | `a_block_description_is_read_and_staging_folders_are_not_skills` |
| M4-R10 | Staging folder listed as a skill | done | same test |
| M4-R11 | "capabilities" locked in UI only | done | UI lock removed |
| M4-R12 | Archive view stale | gap | not built (frontend) |
| M4-R13 | Install/remove skip agent check | done | E `skills_edge_cases_through_the_engine` |
| M4-R14 | `PROTOCOL.md` lacks trim rules | done | E `protocol_text_tells_agents_how_to_use_the_board_and_ask` |
| M4-R15 | `###` and code fences | done | `a_heading_inside_a_code_fence_and_a_sub_heading_are_not_note_headings` |
| M4-R16 | Stamp errors, several clear sections | done | `a_second_clear_replaces_the_context_clear_section` |
| M4-R17 | Handoff view order | done | A `handoff_is_ordered_by_touched_time_not_file_position` |
| R4.3 | "clear without a summary?" | done | E `clear_with_a_paused_queue_skips_the_prompt_stamps_and_resets` |
| R4.4 | Any "Rules" heading pinned | done | `only_the_rules_heading_is_pinned`, A `rules_heading_follows_the_core_rule` |
| M4-RR1 | Post-clear brief refused by full queue | done | E clear_flow `full_queue_still_gets_the_summary_prompt_and_the_reset` |
| M4-RR2 | Restart clear reports Done early | done | E clear_flow (`reset_goes_ahead_of_work_that_arrived_during_the_summary_and_stages_are_reported`) |
| M4-RR3 | Trust file parent folder, rename refused | done | ES trust `merges_only_the_trust_key` |
| M4-RR4 | Unused import warning | done | zero warnings in the build |
| M5-R1 | Live log event not masked | done | E guardrails (secret mask) |
| M5-R2 | Per-floor `limits.json` copy | done | E floors / guardrails |
| M5-R3 | Second blocked orchestrator card | done | E guardrails `m5_b07_b08_orchestrator_banner_card_and_fleet_snapshot` |
| M5-R4 | Interrupts counted as failures | done | `an_interrupted_call_is_not_failed` |
| M5-R5 | Constrain note does not wake the lead | done | E guardrails_extra |
| M5-R6 | Lead message merged with held peer message | done | E guardrails_extra |
| M5-R7 | "Find" button missing | done | A terminal header |
| OBS-M5-01 | `fleet.json` fields differ from plan | closed, not fixed | the code is right; doc fix belongs to M9-DOC03 |
| R0.3 | Parked items have no single home | done | this file |
| R0.4 | Assumptions A1-B8 still "pending" | gap | doc task M9-DOC03 |
| R10.5 | Manual script per installed CLI | gap | `manual-checklist.md` not written (test-report-m9 H7e) |
| Q3 | Skills on other providers | done | E skills_per_provider; spike `docs\spike-skills-providers.md` |
| Q4 | Mockups draw the skill catalogue | gap | designer task M9-D01 |
| MT | `custom` provider mid-turn settings | done | `custom_provider_uses_saved_mid_turn_settings_with_no_restart` |
| GUI-NT | Rows not tested for want of a person | gap | needs a person at the window (M9-T06) |
| A3 | `app.rs` over 1,000 lines | done | `app.rs` split; 813 lines |
| A4 | Doubled command type | found fixed | one `EngineCommand` |
| A5 | Provider checks in the UI crate | found fixed | the checks live in `am-engine`; `engine_backend/providers.rs` only calls `check_install_login` on a worker thread (review-m9 M9-4) |
| A6 | Plain-string errors, 113 `let _ =` | done | typed `Fault`; see H2 below |
| A7 | Demo backend a second engine | done (partly) | `fake.rs` shrunk 3122 to under 1,000 lines (see H9a) |
| A8 | Test helpers copied, files named by milestone | done | `tests\common\`; files renamed by feature (H9e) |
| A9 | `plan.md` section 2 differs | gap | doc task M9-DOC03 |
| A10 | Crate `allow(dead_code)` | done | removed from `am-app` |
| A11 | `now_iso` three times | done | one `am_core::fsutil::now_iso` |
| A12 | `EngineHandle` public | closed, not fixed | tests and examples outside the crate use it; `#[doc(hidden)]` |
| A13 | Two files without `//!` header | done | headers added |

## Milestone 6 review findings (`review-m6.md`)
| ID | Item | Status | Test or reason |
|----|------|--------|----------------|
| M6-1 | Drafts purged at start | found fixed | E composer_extra (orphan copies deleted) |
| M6-2 | Copies deleted on cancel | found fixed | E `a_queued_item_with_attachments_is_cancelled_and_its_copy_goes` |
| M6-3 | Steer source logged from the item | found fixed | E `steer_event_names_the_method` |
| M6-R1 | `QueueSteer` refusals | done | E `steer_is_refused_when_the_agent_is_not_started_or_the_queue_is_paused` |
| M6-R5 | Orphan copies | done | recovery rule 4 (ES `recovery_tests`) |
| M6-R6 | Failed copy removes folders | done | E `a_failed_copy_leaves_no_partial_files` |
| M6-R2 | `ComposerMsg` results (`Picked`, `PastedImage`, ...) carry no agent id and land on whoever is selected (`app/update/composer.rs`) | gap | FE, not done |
| M6-R3 | Every Ctrl+V starts PowerShell before a text paste (`attach.rs`) | gap | FE, not done |
| M6-R4 | Attachment limits are UI constants, the engine reads settings, `PROTOCOL.md` hard-codes them | gap | FE and BE, not done |
| M6-R7 | Edit copies left after the item started delivering | gap | BE, not done |
| M6-R8 | No attachment count in the Steer `queue-add` log; user Steers not capped | gap | BE, not done |
| M6-R11 | `off_reason` does not cover a stopped or not-started agent (`composer.rs`) | gap | FE, not done |
| M6-R13 | Chip thumbnails, mid-turn column, history 20 vs 30 | gap | FE, not done |
| M6-R14 | Cancel Steer picks the first item with `steer`, not the first `Queued` one | gap | FE, not done |
| M6-R15 | Expired forced item is `Cancelled`, plan says `failed`; message ids not marked | gap | BE, not done |
| M6-R9 | Raw ESC bytes | done | `forced_delivery` tests |
| M6-R10 | Dead code | done | removed |
| M6-R12 | Real Steer into agy | gap | needs a real agent (quota) |

## Milestone 7 and 8 review findings
`review-m7.md` and `review-m8.md` exist. Their must-fix rows are fixed (see the Fixes sections of both files); every later item is a row in the two sections "Milestone 8 review findings, later items" and "Milestone 7 review findings, later items" below, with its state. Those two sections are kept by the owners of the M7 and M8 fixes (worker-m7-fix, worker-m8-fix).

| ID | Item | Status |
|----|------|--------|
| M7-1 to M7-5 | Must-fix rows of `review-m7.md` (ping-pong rule, reply after a card answer, read marker, markdown, "Open" quoting) | fixed, see the Fixes section |
| M8-1 to M8-6 | Must-fix rows of `review-m8.md` (TabStore overwrite, secrets mask after restart, approval text, secret run path, webhook body, double answer) | fixed, see the Fixes section |
| M7-R1 to M7-R15, M8-R1 to M8-R12 | Later items | rows below |

## Milestone 9 review findings (`review-m9.md`, added 2026-11-17)
M9-1 to M9-4 are fixed (Fixes section of `review-m9.md`). Later items are not built unless stated.

| # | Item | State |
|---|------|-------|
| M9-1 | Recovery rule 2: proof read from telemetry (submit hook line after the queue was saved) or the ack file | fixed, `recovery::prove_interrupted`, tests in `recovery_tests.rs` |
| M9-2 | Login check before an agent starts runs in a Job Object | fixed, `SystemRunner::run` calls `run_captured`; test `the_login_check_does_not_hang_on_a_grandchild_holding_the_pipe` |
| M9-3 | About and title use `am_engine::version` | fixed, test `the_title_and_about_carry_the_engine_stamp` |
| M9-4 | This file lists every finding of reviews M6 to M9 and M12 | fixed (this edit) |
| M9-R1 | Temp's leftover worktree and branch are only reported, not removed | not done |
| M9-R2 | A queue file that parses but does not load is replaced by an empty queue; its attachment copies are swept | not done |
| M9-R3 | A corrupt `app.json` or `limits.json` is only in the app log, no fault in the window | not done |
| M9-R4 | `rerun-if-changed` path wrong (always rebuilds); no `-dirty`; "build date" is the commit date | not done |
| M9-R5 | Demo backend writes `window.json` | not done |
| M9-R6 | Second start may raise another window titled "Agent Monitor" | not done |
| M9-R7 | Fault toast and "Clear all" are global, not per floor | not done |
| M9-R8 | `ErrorView.text` and `Error(text)` reach the UI unmasked | not done |
| M9-R9 | `skillsDir` with `..` or a drive prefix leaves the agent folder | not done |
| M9-R10 | `Ctrl+L`, `Ctrl+1..9`, `Ctrl+Tab` taken from a focused terminal | not done |
| M9-R11 | Dispatchers `floor.rs handle` (340 lines) and `fake/sim_more.rs send` (526) not split | not done |
| M9-R12 | `custom` provider has one mid-turn record per app, not per command | closed, not fixed (accepted by the review) |
| M9-R13 | Load flakes in `chat_flow.rs`, `queue_flow.rs` | not done |
| M9-R14 | `EngineEvent::Error(String)` still emitted beside `Fault` | not done |
| M9-R15 | `crash-*.txt` files never pruned | not done |
| M9-R16 | Deliverables: `scripts/test.ps1`, `manual-run-m9.md`, `manual-checklist.md`, soak, kill tests, user guide, stored floors | not done |

**Fixes verified 2026-11-18:** M9-1 to M9-4 pass the full test run (904 passed, 0 failed, 2 ignored; `test-report-m9.md`, Retest 2026-11-18). The new tests were not run against the old code, so "fails before the fix" is not shown. M9-R1 to M9-R16 are still open.

## Milestone 12 review findings (`review-m12.md`, added 2026-11-17)
M12-1 and M12-2 are fixed (Fixes section of `review-m12.md`).

| # | Item | State |
|---|------|-------|
| M12-1 | `mask_patterns` panicked on multi-byte text after an empty `key=` value | fixed, tests `empty_value_before_multibyte_text_does_not_panic`, `mask_never_panics_on_random_utf8` |
| M12-2 | Activity tab after a restart showed open entries as running until the next write | fixed, `Activity::prepare_agent` in `activity_load`; test `prepare_closes_open_entries_and_writes_the_gap_without_any_new_input` |
| M12-R1 | A turn spanning a rotation boundary stays `running` in pages and search | not done |
| M12-R2 | `append_rotating`: a failed rename part way loses older files on retry | not done |
| M12-R3 | One open, stat and write per record; live lag under load (F20.5b partly) | not done |
| M12-R4 | Telemetry line parsed twice, tool input cloned several times | not done |
| M12-R5 | `load_page` reads and folds the whole current file on the engine thread | not done |
| M12-R6 | `mask_patterns` lowercases the whole text after each match (O(length x matches)) | not done |
| M12-R7 | `delivery` record lacks `messages[]`; refused `msg-out` lacks `to`, `act`, `subject` | not done |
| M12-R8 | `activity.jsonl` is in the agent-writable folder; a forged `seq` of `u64::MAX` overflows `self.seq += 1` | not done |
| M12-R9 | Activity view scans all entries again for every turn row each frame | not done |
| M12-R10 | After "Load older" new live entries and the 3,000 cap disagree | not done |
| M12-R11 | Activity tab: no keyboard expand, search hits not highlighted (F03 and mockup items) | not done |
| M12-R12 | No real Claude Code or Antigravity run (M12-T03) | not done |

**Fixes verified 2026-11-18:** M12-1 and M12-2 pass the full test run (904 passed, 0 failed, 2 ignored; `test-report-m12.md`, Retest 2026-11-18). As with M9, the new tests were not run against the old code. M12-R1 to M12-R12 and M12-T03 (real CLI session) are still open.

## Known gaps (stated, not hidden)
- **H6a keyboard focus ring: known gap, Iced 0.14 limit.** Buttons, rows and tabs are not keyboard-focusable widgets in Iced 0.14; Tab reaches text boxes only. Not built.
- H1b (a test that fails on the old code) was not shown for each fix.
- `scripts\test.ps1` (M2-R12) is not written; run the PTY suites with `--test-threads=1` and a private `CARGO_TARGET_DIR`.
- Rows marked "no dedicated test" above are covered only by neighbouring suites.
- **H9a function length:** 68 functions in non-test code are over 100 lines (largest: `screens/form.rs view` 556, `fake/sim_more.rs send` 526, `screens/providers.rs view` 498, `floor.rs handle` 340). They are Iced `view` builders and command `match` dispatchers. Not split in this pass; listed as an exception for the Reviewer.

## Milestone 8 review findings, later items (`review-m8.md`, added 2026-11-17)
M8-1 to M8-6 are fixed (see the Fixes section of `review-m8.md`). The rest are not built.

| # | Item | State |
|---|------|-------|
| M8-R1 | Webhook listener: bounded channel answered `429`, cap on request threads, short read timeout | not done |
| M8-R2 | Cache `Secrets`, rebuild the automations event only on change, compare the floor copy by modified time | not done |
| M8-R3 | `needs_approval`: normalize a patch before comparing (`"to": ""`, weekly day order) | not done |
| M8-R4 | Reference-count the log mask (two secrets with one value, delete or replace) | not done |
| M8-R5 | Held call: assign the card to `lead`, show the preview from the approval book (the book now stores the question text, M8-3) | not done |
| M8-R6 | `decide`: refuse with a reason when an edit's `raw` no longer parses | not done |
| M8-R7 | Use the injected clock instead of `Utc::now()` in `record_call`, `decide`, `connections.rs` | not done |
| M8-R8 | Move `board_numbered`, `close_app_card`, `board_set_status`, `board_set` to `board.rs` | not done |
| M8-R9 | A second request with the same `id` overwrites the first result | not done |
| M8-R10 | Show the waiting count with a "clear" action on the Automations screen (a stuck entry is now put back by M8-3, not cleared) | not done |
| M8-R11 | Pass the listener port from `TabStore` into `pump` | not done |
| M8-R12 | Real run M8-T03 (orchestrator, `curl.exe`, second device); a mask test across a process restart now exists (M8-2) | partly done |

## Milestone 7 review findings, later items (`review-m7.md`, added 2026-11-17)
M7-1 to M7-5 are fixed (see the Fixes section of `review-m7.md`). The rest are not built.

| # | Item | State |
|---|------|-------|
| M7-R1 | Card question key `(card, askedAt)` collides when two questions are added to one card in one write; key on `(card, index, askedAt)` | not done |
| M7-R2 | `chat_rebuild` loses `inReplyTo` and `thread`, leaves an answered no-card question open, and points attachments at the first recipient's links | not done |
| M7-R3 | An agent post gets a new id each time its outbox file is routed; derive the message id from the outbox path and skip when mirrored | not done |
| M7-R4 | The `done` mirror's attachments are the first recipient's copies; copy or link them into `chat\attachments\<post id>\` | not done |
| M7-R5 | Keep the real delivery failure reason per recipient on the post and show it | not done |
| M7-R6 | `link_attachments`: when link and copy both fail the attachment is dropped silently; fault or refuse that recipient | not done |
| M7-R7 | Linear scans in `board_view`, `post_view`, `find_by_message`, `is_mirrored`, `chat_resolve`; keep maps in `ChatStore` | not done |
| M7-R8 | `PostRow.answer` always `None`; show the answer under an answered question and the "answered on the card" note | not done |
| M7-R9 | The UI mirrors `PostView` as `PostRow` and `fake_chat.rs` re-implements the chat rules; render `PostView` and drive `ChatStore` from the demo (architecture-review item 7) | not done |
| M7-R10 | AR5 half done: run the login check in the engine and send `LoginChecked`, or amend AR5 | not done |
| M7-R11 | Move the Tester's F17 tests from `automations_commands.rs` to `chat_flow.rs`, fix the test report, add engine tests for F17.5c, F17.5e, F17.1c | not done |
| M7-R12 | Single-choice option buttons have no "sending" guard; a double click sends twice | not done |
| M7-R13 | `finish_agent_post`: a temp's `done` to the user does not tear the temp down when the chat cannot be written | not done |
| M7-R14 | A reply with no address in a whole-floor thread: UI sends `["all"]`, engine default is `lead`; one rule in the engine | not done |
| M7-R15 | `Message::OpenCompose` only opens the agent detail now; rename or make it a "Message in Chat" action | not done |

## Milestone 10 review findings, later items (`review-m10.md`, added 2026-11-18)

Must-fix `M10-1` to `M10-6`: fixed 2026-11-18 (`Progress\Backend-Developer-M10-fix-2026-11-18.md`). Not yet retested or re-reviewed.

| ID | Item | Status |
|----|------|--------|
| M10-R1 | `on_frame_arrived` errors end the capture without `VideoEvent::Error`; `VideoRecorder` has no `Drop` | fixed 2026-11-19 (`video.rs`: `take_frame`, `report_frame_failure`, `Drop`); test `a_frame_error_is_sent_and_marks_the_capture_closed` |
| M10-R2 | Notes step shows "done" when a silent recording writes no notes (`finish_pass` skips `begin_notes`) | not done |
| M10-R3 | Notes temp can change `tasks.json`; snapshot and restore it when the temp ends | fixed 2026-11-19 (`meeting_notes.rs`: `NotesRun.tasks_snap`); test `tasks_json_is_put_back_when_the_notes_temp_changed_it` |
| M10-R4 | Closing a tab during "Stop recording and close" leaves the red bar and `MediaBridge.rec` set | done 2026-11-19: `MediaBridge::floor_closed` (engine_backend/media.rs) called from `EngineBackend::close_floor` clears `rec`/`rec_source` and pushes `Recording(None)`; demo backend does the same (`DemoMedia::floor_closed`); tests in media_tests.rs and fake/tests.rs |
| M10-R5 | `Worker::tags` not cleared on cancel; streaming chunker to move into `am-media` for M11 | not done |
| M10-R6 | `am-core::media::MODELS` has `sha256: None`; `am-media::model::MODELS` has the real digests | not done |
| M10-R7 | `files::repair` renames a finished `.mp4` to `.part` after a crash in `Finishing` | fixed 2026-11-19 (`meeting_files.rs`: `mp4_is_finished`, `moov` check); test `a_finished_last_piece_is_kept_by_the_repair` |
| M10-C1 | `Meetings::close` stopped the recorders on the engine thread (up to 10 s) | fixed 2026-11-19 (helper thread `am-close-recording`, `settle_on_close`); tests in `meeting::close_tests` |
| M10-R8 | Transcript lines in the UI skip `device_gaps` (`[sound lost ...]`) | not done |
| M10-R9 | `cut_at` in `detail_from` mixes minutes and seconds | not done |
| M10-R10 | Piece 1 audio is about 0.5 s shorter than video (mixer lag not counted) | not done |
| M10-R11 | Composer voice input gets no floor hint words (`voice_stop` passes an empty list) | not done |
| M10-R12 | Hardware, real-model and real-CLI checks (`M10-T02`, `M10-T03`) not run | not done |

## Milestone 13 review findings (`review-m13.md`, added 2026-11-18)

Must-fix `M13-1` to `M13-3`: fixed in code. `M13-1`: `skipperm.rs` `from_extra_checked` keeps good entries and warns on bad ones. `M13-2`: `skip.rs` `strip_skip_flags` removes skip flags from request commands and logs `skip_request_ignored`. `M13-3`: `map.rs` `recent_entry` reads with `Registry::peek`, so it no longer migrates. Not re-reviewed.

| ID | Item | Status |
|----|------|--------|
| M13-R1 | Custom provider: model key is `(set in the command)` not `""`; `GenericProvider::launch` adds no skip flag or `skipFlag`, so the badge can be wrong | not done |
| M13-R2 | A model first seen on an agent is not written to `app.json` at creation (`set_if_missing` unused) | not done |
| M13-R3 | "All on" / "All off" write once per row; `Engine::set_skip_permissions_for` is unused | not done |
| M13-R4 | Agent counts per model use the front floor only; plan says any open floor | not done |
| M13-R5 | Migration sets old floors' leads to "Never skip"; say so in the user docs | not done (docs in `run.md` cover it) |
| M13-R6 | Model-key rule is in both the app and the engine; keep one source | not done |
| M13-R7 | Request `command` stripping removes `--force` and `--auto` from any provider's command, which may hit a non-permission use of those flags (`skip.rs:60-61`) | not done |

## Open items after milestones 10 and 13 (2026-11-18)

- **M13 manual test steps 2-8 not run (need the user).** They need a real CLI login, a person at the screen, or a pre-milestone floor. See `test-report-m13.md`.
- **M10: `Meetings::close` still stops recorders synchronously.** Left as is by `M10-6`. Move it to a helper thread like the other stops.
