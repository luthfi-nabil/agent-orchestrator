# Milestone 6 Test Report — Composer (`AMN-22`, Feature 16)

**Date:** 2026-11-16. **Tester:** worker-m6-test-3. **Build:** workspace `D:\Koding\AgentMonitor\app`, `CARGO_TARGET_DIR=target-m6test-2`, `--test-threads=1`.
**Scope:** F16.1-F16.7 against plan section 3.10 (F16.8 voice is milestone 10).

## 1. Summary
- `cargo test --workspace --no-fail-fast`: 1 failure: `engine_extra::two_messages_are_printed_in_one_wake_oldest_first` (timeout, `tests/engine_extra.rs:100`). It passes alone (3.2 s), is a milestone 2 test unrelated to the composer, and the run overlapped other builds. Judged a load flake.
- Passing: am-app 94, am-core 105+22+1, am-engine lib 66 plus every integration suite (incl. m6_composer 7), am-term 10.
- New tests: `crates/am-engine/tests/m6_tester_extra.rs`, 5 tests, all pass (52 s).
- Result: **F16.1-F16.7 all PASS on automated evidence.** Live and manual checks (F16.2d through the engine, F16.3a-c in a window, F16.4c) were NOT RUN, see section 3.

## 2. Criteria
| Criterion | Verdict | Evidence |
|---|---|---|
| F16.1 box under every terminal, only send box | PASS (state tests) | `am-app` `app::update::composer::tests::{enter_on_text_queues_it_and_the_answer_clears_the_box, an_empty_box_sends_nothing, every_composer_state_draws_without_panicking}`; Queue tab add box replaced by a hint (Frontend progress file). Not seen in a real window. |
| F16.2a Send = idle queue item | PASS | `m6_composer::send_copies_the_file_types_the_path_and_cancel_deletes_the_copy`; new `m6_tester_extra::send_waits_for_idle_and_a_steer_is_queued_ahead_of_it` (Send stays Queued while busy) |
| F16.2b Steer ahead of queue | PASS | same new test (Steer listed ahead, typed first); `forced_delivery` |
| F16.2c Claude join, within 15 s | PASS (scripted provider) | `forced_delivery::steer_is_typed_into_a_busy_agent_that_takes_input_mid_turn` (<15 s, turn not ended, proof `hook`). Live Claude only from spike-steer.md (2.1.325). |
| F16.2d Antigravity Alt+M | PASS (unit); live engine run NOT RUN | `provider_registry::tests::{steer_methods_and_send_key_per_provider, send_key_text_round_trips}` (`alt+m` = ESC m, join); CLI behaviour from spike-steer.md (agy 1.5.9). |
| F16.2e interrupt provider, settings | PASS | `forced_delivery::steer_interrupts_a_cli_that_cannot_join`; settings round trip in the registry test; new `steer_event_names_the_method` (join and interrupt) |
| F16.2f hold, 60 s fail, refusals | PASS | `m5_extra::..f8_1g_steer_waits_for_permission_prompt..`, `forced_delivery::a_forced_item_older_than_60_seconds_fails_and_is_logged`, `m6_composer::steer_is_refused_when_the_agent_is_not_started_or_the_queue_is_paused` |
| F16.2g only lead may Steer by message | PASS | `m6_composer::only_the_orchestrator_may_steer_through_a_message` |
| F16.2h mode label, back to Send | PASS (state tests) | `steer_is_delivered_now_and_the_switch_goes_back_to_send`, `a_failed_steer_puts_the_text_back_in_steer_mode` |
| F16.3a pick | PASS (logic); dialog NOT RUN | `attach.rs` pickers; no dialog driven |
| F16.3b drag | PASS (wiring); window NOT RUN | `app.rs:1332` handles `FileDropped` |
| F16.3c paste image | PASS (logic); clipboard NOT RUN | `composer::tests` and `a_pasted_draft_is_removed_after_copying_and_has_no_source` |
| F16.3d folder | PASS | `m6_composer::a_folder_is_passed_as_a_path_and_not_copied` |
| F16.3e chip name, size, remove | PASS (state); no thumbnails | `a_refused_chip_blocks_the_send_until_it_is_removed`, `sizes_read_like_the_mockup` |
| F16.3f limits | PASS | `composer::tests::{the_eleventh_attachment_is_refused, a_file_over_25_mb_is_refused_and_blocks_sending, a_message_over_100_mb_refuses_the_chip_that_crosses_it}`, `m6_composer::a_refused_attachment_queues_nothing` |
| F16.4a copy, originals untouched | PASS | `m6_composer::send_copies...`, `am-engine composer::tests::copy_numbers_taken_names_and_leaves_originals` |
| F16.4b prompt lists kind, path, size | PASS | `m6_composer::send_copies...` (header line `Attachments (read them from these paths):`), `attachment::tests::prompt_block_lists_kind_path_and_size` |
| F16.4c agent reads image, no prompt | NOT RUN | manual with real CLIs; `--add-dir` wiring at `provider.rs:429-431`, `provider_registry.rs:115,173` |
| F16.4d copies deleted | PASS for cancel, trim sweep, expired Steer; removal untested | `m6_composer::a_queued_item_with_attachments_is_cancelled_and_its_copy_goes`; new `orphaned_copy_folders_are_swept_when_the_queue_saves`; `queue.rs:742`. No remove-agent command exists in `api.rs` (only `ArchiveAgent`), so agent-removal deletion has no test. |
| F16.5a edit, cancel; Steer and delivered not editable | PASS | new `edit_is_refused_for_a_steer_and_for_a_delivered_item`; `attachment::tests::edit_can_swap_attachments_and_a_steer_cannot_be_edited` |
| F16.5b agent message with attachments, bad path to `.failed` | PASS | `m6_composer::an_agent_message_carries_attachments_and_a_bad_path_goes_to_failed` |
| F16.5c lead Steer with attachments by file | PASS (by 5b + 2g) | no single test combines `lead` + `now` + attachments (OBS-2) |
| F16.6 old files load; restart survival | PASS | `attachment::tests::{files_written_before_milestone_6_load_unchanged, items_with_attachments_survive_a_save_and_load}`; new `a_queued_item_with_attachments_survives_an_engine_restart` |
| F16.7 `steer` / `steer-denied` events | PASS | `m6_composer` (refused, denied, expired); new `steer_event_names_the_method` (join, interrupt) |

## 3. Known gaps from the request
- **Alt+M through a live agy PTY:** still open (bytes unit-tested only). Not run: needs a live agy session and a live-provider harness.
- **opencode held-line proof:** still open; the spike saw the held line, the engine's screen proof for it is unverified. Fallback is the `interrupt` setting.
- **Image chip thumbnails:** confirmed missing (IMG/FILE/DIR badge; no iced `image` feature).
- **Providers "Mid-turn text" column:** confirmed missing; `screens/providers.rs:572` has only the "During a turn (Steer)" panel.
- **Drag-drop, paste, pick in a real window:** not tried (no GUI automation here).
- **Live Claude and Antigravity Steer, image read (F16.4c, M6-T03):** not run; no quota spent.

## 4. Observations
- OBS-1: chips have no thumbnails.
- OBS-2: add a test for `lead` + `delivery: now` + `attachments` in one outbox file.
- OBS-3: compiler warning, `queue_add` and `queue_edit` never used (`crates/am-engine/src/queue.rs:217,269`): dead code since routing moved to the composer.
- OBS-4: `engine_extra::two_messages_are_printed_in_one_wake_oldest_first` is load-sensitive (25 s wait, `tests/engine_extra.rs:100`).
