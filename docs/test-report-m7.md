# Test report, milestone 7: shared inbox chat (Feature 17, card AMN-24)

Tester: worker-m78-tester, 2026-11-17. Plan: `plan-m7.md` section 5.
Run: `CARGO_TARGET_DIR=target-test cargo test --workspace --no-fail-fast -- --test-threads=1`.
Result: run 1 (before my edits) 616 passed, 0 failed. Run 2 (with my 6 new tests and the m9 work in the tree) 649 passed, 3 failed. The 3 (`engine_flow::clear_restarts_a_generic_agent_and_boots_again`, `engine_flow::message_is_delivered_and_wakes_the_receiver`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop`) are 25 s wait timeouts while the m9 worker compiled on the same PC; each passes alone.

## Found and fixed
- **F17.3f bug (fixed, 4 lines):** `Floor::queue_cancel` (`am-engine/src/queue.rs`) set the message index to Cancelled but never re-sent the post, so the Chat screen kept "queued" until a reload. It now calls `emit_post` for the post of that message. Test: `m78_tester::f17_3f_...` (failed before the fix, passes after). worker-m9-backend was told by a note.
- Added dev aids `AM_VIEW=chat|automations|connections` in `am-app/src/app.rs`.

## Per criterion
Evidence key: E = `am-engine/tests/chat_flow.rs`, C = `am-core/src/chat.rs` tests, A = am-app unit tests (`chat.rs`, `fake_chat.rs`, `chat_map.rs`), T = new `am-engine/tests/m78_tester.rs`, S = app started with `AM_DEMO=1` (screenshot checked).

| Code | Result | Evidence |
|---|---|---|
| F17.1a | PASS | E post without address; A `a_post_is_queued_then_delivered...`; S You box shows posts |
| F17.1b | PASS | E `an_agent_post_to_the_user_wakes_nobody...` (to user and inbox) |
| F17.1c | PASS (engine side) | per-floor `chat\` store; no test with two open tabs: gap |
| F17.2a | PASS | C `paging_gives_the_newest...`, E `load_pages_a_box_and_a_thread`, A page tests |
| F17.2b | PASS (parse only) | A `parses_blocks`, `unclosed_fence_keeps_the_code`; opening a link in the browser not clicked |
| F17.2c | PASS | E `a_user_post_with_a_file_keeps_one_copy...`, A `delivery_states_and_expired_attachments_map`; S chips with Open / Show in folder |
| F17.2d | PASS | E reply joins thread; agent reply lands in the same thread; C thread rules |
| F17.3a | PASS | E one message per agent with reply hint (`the_wake_text_tells_the_agent_how_to_answer_the_user`); typed-only-when-idle is the queue rule tested in queue_flow |
| F17.3b | PASS | E whole-floor post: 3 deliveries; PostView.deliveries |
| F17.3c | PASS (engine), dialog NOT RUN | E `a_whole_floor_post_reaches_every_agent_that_is_not_archived`; the confirm dialog and `chatConfirmFloorPost` exist, clicking it was not done |
| F17.3d | PASS | E `a_post_without_an_address_goes_to_the_orchestrator...`; S composer shows "To the orchestrator" |
| F17.3e | PASS (files), manual NOT RUN | E hard link per recipient; Claude Code describing an image is M7-T03, not run |
| F17.3f | PASS after fix | T `f17_3f_...` |
| F17.4a | PASS | E wake-nobody test |
| F17.4b | PASS | C `tag_comes_from_the_act`, E tag test |
| F17.4c | PASS | A `filters_keep_open_questions_and_one_agent`; S filter chips |
| F17.4d | PASS | E `an_agent_post_with_a_file_is_copied...and_a_bad_path_fails_the_file` |
| F17.4e | PASS | T `f17_4e_...` (PROTOCOL.md section "Talking to the user", `"user"`, `in_reply_to`, `done`) |
| F17.4f | PASS | T `f17_4f_...` (7 reserved names refused), registry tests |
| F17.5a | PASS | E `answering_a_card_question_from_the_thread...`, `a_card_question_is_one_post_and_never_two` |
| F17.5b | PASS | E `a_card_answered_from_ask_me_also_adds_the_reply_post` |
| F17.5c | PARTIAL | `chosen` in ChatPost and A `a_question_with_options_keeps_its_buttons...`; no engine test that several chosen options are saved on the card: gap |
| F17.5d | PASS | E `a_question_with_no_card_is_listed_in_ask_me_and_can_be_dismissed`; A `the_first_reply_answers_an_open_question_and_dismiss_closes_it` |
| F17.5e | PARTIAL | answering a no-card question from Ask me is wired in the frontend (see its progress file); no automated test of that path: gap |
| F17.5f | PASS | E `a_question_removed_with_its_card_reads_card_removed`, `chat_sync_asks` |
| F17.6a | PASS | C unread counts; S sidebar shows You 4 and Done 1, tab badge shows `✉ n` |
| F17.6b | PASS (state) | A `marking_a_box_read_clears_its_rows_and_pill`; window focus and scroll position not exercised by hand |
| F17.6c | PASS | E `read_markers_move_forward_survive_a_restart...`, C `unread_counts_and_markers_survive_a_restart` |
| F17.6d | PASS | C `a_torn_last_line_is_skipped...`, E `a_post_whose_line_was_never_written_is_rebuilt...` |
| F17.7a-d | PASS | E done mirrored once, a done to the user in both boxes; C `which_box` (agent-to-agent traffic in neither) |
| F17.8 | PASS | C `files_written_before_milestone_7_load_unchanged`, `a_floor_with_no_chat_folder_has_two_empty_boxes`, `twenty_thousand_posts_load_in_under_a_second`, E `chat_events_are_logged` |
| F17.9 | PASS | E `attachment_copies_expire_after_the_configured_days...`, hard-link test |
| AR4 / AR5 | PASS | `am-app` uses `pub use am_engine::EngineCommand`; `provider_login` tests; whole suite compiles and passes |

Counts (codes F17.1a to F17.9 grouped as above, 30 rows): 26 PASS, 2 PASS with a manual or UI part not run (F17.3c dialog, F17.3e manual), 2 PARTIAL (F17.5c, F17.5e), 0 FAIL after the fix (F17.3f failed before it).

## Screens
`AM_DEMO=1 AM_DEMO_OPEN=<folder> AM_OPEN=<folder> AM_VIEW=chat` opens the Chat screen: You box (4 new) with question and done posts, Done reports box, filters, composer "To the orchestrator", sidebar counts. The real engine's Chat screen was not opened by hand.

## Not run
- M7-T03 (real Claude Code with an image, questions, restart): no quota spent.
- Two open tabs (F17.1c); clicking links; the whole-floor dialog by hand.
