# Test report M18 (remove archived agents) + M19 (stuck outbox messages)
Date 2026-11-25. Tester: m18-m19-tester (AMN-20). Target dir `app\target-m18-m19-test` (deleted afterwards). PATH had `C:\msys64\mingw64\bin` first.

## Results
| Suite | Result |
|---|---|
| am-core (lib 257, activity_m12, core_contract 22, meeting_m10 9, smoke) | all pass |
| am-engine `--lib` | 316 pass |
| am-engine `agent_remove` | 3/3 pass |
| am-engine `m19_outbox` | 3/3 pass |
| am-engine `error_codes_all`, `engine_extra` (23), `engine_flow` (14), `queue_flow` (8) | all pass |
| am-app | 382/382 pass |

## Failures (none in M18/M19 code)
Pre-existing, external CLI/audio: `guardrails_extra::f8_4_agy_model_groups_and_stale_reading`, `provider_wiring::f15_6_claude_add_dir_dialog_is_answered_on_screen_and_logged`, `voice_flow::escape_keeps_nothing`, `voice_flow::a_short_hold_and_silence_give_nothing_and_leave_no_file`.

Flaky (new observation): `chat_flow::an_agent_post_to_the_user_wakes_nobody_and_has_a_tag_from_its_act` failed 3 of 4 runs at chat_flow.rs:175 (`pending_outbox("ann")` not yet empty). Cause: the test waits for the posts to appear in the chat store, but `chat_from_agent` -> `finish_agent_post` files the outbox file (`mark_sent`) after the post is stored, so the test can read before the file moves. This is a test race on a chat path (to: user/inbox) that M19 did not change (M19 touched `fail`/`refuse_message`); not a functional regression. Suggest the test wait for `pending_outbox` to be empty. Not confirmed against a clean tree.

## Criteria
M18
- AC-1 PASS: `RemoveAgent` + `floor.agent_remove` guards; `removing_lead_or_a_missing_agent_is_refused`, `removing_a_non_archived_agent_is_refused_and_keeps_everything`.
- AC-2 PASS: `removing_an_archived_agent_deletes_record_folder_and_persists` (record, folder, persistence); `error_codes_all` covers the code. tasks.json untouched (per developer note and code, not separately asserted).
- AC-3 PASS (by tests): `clear_dialog_tests::remove_archived_agent_modal_flow` (confirm/cancel, selection and screen reset). Visual button placement not checked in a running UI; composer banner intentionally has Restore only.
- AC-4 PASS: fake backend test `remove_agent_only_archived_non_lead`; am-app 382/382.

M19
- AC-1 PASS: am-core message.rs tolerant-parse tests (Windows paths, valid escapes preserved, malformed JSON still rejected).
- AC-2 PASS: `m19_outbox::failed_outbox_files_bounce_to_the_sender` and `engine_flow::bad_files_and_unknown_recipients_go_to_failed_with_reason`.
- AC-3 PASS (code audit by developer; no stuck path reproduced; queue_flow/engine_flow/engine_extra pass). Known limit: `app\target` alone is valid JSON (tab) and cannot be repaired.
- AC-4 PASS: 3 am-core + 3 am-engine tests present and passing; no-bounce guards covered by m19_outbox.
