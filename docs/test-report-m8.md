# Test report, milestone 8: automations and connections (Feature 10, card AMN-25)

Tester: worker-m78-tester, 2026-11-17. Plan: `plan-m8.md` section 4.
Totals: see `test-report-m7.md` (one workspace run covers both): run 1 616 passed 0 failed; run 2 649 passed, 3 timeouts under load (engine_flow x2, m5_extra x1, none in M8 code, each passes alone).

Open points from the progress files:
- am-engine tests re-run after the frontend edits to api.rs, floor.rs, automations.rs, engine.rs: all green.
- The possibly flaky M8 demo-floor test in am-app did not fail in either run.
- `floors::f14_2` did not time out in either run.

Evidence key: B = `am-engine/src/m8b_tests.rs` (26 tests), M = `am-engine/src/automations_tests.rs` (15), S = `am-engine/src/secrets.rs` tests (11), K = `am-core` `connreq.rs` and `automation.rs` tests, T = new `am-engine/tests/m78_tester.rs`, A = am-app tests (`automations.rs`, `auto_map.rs`), D = demo app started (screenshot checked).

| Code | Result | Evidence |
|---|---|---|
| F10.1a | PASS | M `an_interval_mission_puts_one_item_in_the_queue_when_due` |
| F10.1b | PASS | K schedule tests (weekly, midnight, week end) |
| F10.1c | PASS | M `edits_switch_and_remove_take_effect_at_once`; T `a_user_mission_is_live_at_once...` (real command) |
| F10.1d | PASS | M `a_run_is_skipped_while_the_previous_one_is_still_queued` |
| F10.1e | PASS | M `a_missing_or_archived_target...`, `a_temp_target_makes_a_spawn_request_or_fails_when_temps_are_off` |
| F10.1f | PASS | M `the_due_time_survives_a_restart` |
| F10.1g | PASS | B `a_valid_call_gets_202_a_card_and_one_queue_item...` |
| F10.1h | PASS | B `the_three_auth_kinds_and_a_stale_signature` |
| F10.1i | PASS | B `rejected_calls_get_their_status...`, `the_31st_call_within_a_minute_gets_429`, `a_call_to_an_archived_target_is_503...` |
| F10.1j | PASS | B `a_status_request_returns_the_card_state_and_result` |
| F10.1k | PASS | B `a_long_body_goes_to_a_file_and_the_text_names_the_path` |
| F10.1l | PASS | B `a_held_call_waits_for_deliver_and_drop_ends_it` |
| F10.1m | PASS | B `rotate_makes_the_old_secret_fail...`, `a_port_in_use_is_reported...`; T add and remove through commands |
| F10.1n | PASS | M `history_keeps_twenty_runs_across_a_restart`, `the_floor_copy_matches_the_store...`; T floor copy holds the mission |
| F10.2 | PASS | B `a_bad_request_is_refused_as_a_whole` and the `slack.set` request in B; K refused ops include `slack.set` |
| F10.3a | PASS | S `save_list_replace_delete`; T uses the real Windows Credential Manager for a webhook secret and removes it; no floor file holds the value |
| F10.3b | PASS | S `helper_run_sets_the_variable_for_the_child_and_passes_the_exit_code` |
| F10.3c | PASS | S `helper_list_prints_names_only`, `helper_two_names_and_unknown_name_starts_nothing` |
| F10.3d | PARTIAL | S `values_are_masked_in_the_log...`; B `rotate...a_secret_is_in_no_file`; T walks every floor file. Not tested: older rotated log files, a secret put in a message subject |
| F10.3e | PASS | S `api_key_name_warns_but_saves`; A `secret_form_checks_name_value_and_warns_on_api_key_names`; D warning visible |
| F10.3f | PASS | S `a_use_is_recorded_once_with_name_and_program_only`; M `secrets_are_masked_and_a_use_is_logged_by_name_only` |
| F10.3g | PASS | S `a_secret_saved_while_an_agent_runs_is_usable_at_once` |
| F10.4a | PASS | M `a_mission_due_while_closed_is_pending_and_run_now_delivers_one_run` |
| F10.4b | PASS | same test |
| F10.4c | PASS | M `skip_delivers_nothing_and_clears_the_mark` |
| F10.4d | PASS (late-notice rule) | M `five_minutes_late_runs_and_later_is_pending`; the closed-tab path has no separate test: gap |
| F10.4e | PASS | M `an_unanswered_pending_mark_is_superseded...` |
| F10.4f | PASS | D banner "2 missions came due while the app was closed" and the sidebar count; M restart survival |
| F10.4g | PASS | M `waiting_and_refused_missions_never_become_pending` |
| F10.5a | PASS | B `a_request_of_the_orchestrator_is_applied_and_its_file_removed` |
| F10.5b | PASS | B `a_request_of_any_other_agent_changes_nothing` |
| F10.5c | PASS | B `a_bad_request_is_refused_as_a_whole`; K strict parse |
| F10.5d | PASS | B `ask_me_first_an_add_waits_and_allow_makes_it_live`, `...refuse_keeps_it_off...` |
| F10.5e | PASS | B `ask_me_first_edits_wait_only_when_they_change_what_runs` |
| F10.5f | PASS | B `no_approval_makes_adds_and_edits_live_with_no_question` |
| F10.5g | PASS | B `the_setting_is_outside_the_floor...`; M floor copy restored |
| F10.5h | PASS | B `the_caps_and_the_open_question_limit_refuse_with_a_reason` |
| F10.5i | PASS | B `the_user_adds_a_webhook_live_under_ask_me_first`; T user mission live |
| F10.5j | PASS | B `switching_to_no_approval_does_not_approve_what_waits` |
| F10.6a | PASS (loopback) | B `the_listener_serves_calls_on_loopback_only_and_stops_when_no_webhook_is_on`, `the_server_alone_binds_loopback`; a real second device not tried (M8-T03) |
| F10.6b | PASS | B `a_port_in_use_is_reported_and_no_other_port_is_taken`; A `port_box_takes_1024_to_65535`; D port box on Connections |
| F10.6c | PASS | B listener test (stops when no webhook is on); D "off, no webhook is switched on" |
| F10.6d | PASS | B `webhook_requests_give_the_address_and_never_the_secret`; T `a_webhook_secret_is_shown_only_after_reveal...` (view, Debug text and every floor file) |

Counts (41 rows of section 4): 40 PASS, 1 PARTIAL (F10.3d), 0 FAIL.

## New tests (`am-engine/tests/m78_tester.rs`)
- `read_automations_answers_with_an_empty_view_and_the_default_setting`
- `a_user_mission_is_live_at_once_under_ask_and_the_setting_changes_without_restart`
- `a_webhook_secret_is_shown_only_after_reveal_and_never_in_the_view_or_floor_files`

They cover the frontend-added commands `ReadAutomations`, `SetAutomationApproval`, `MissionSave`, `WebhookSave`, `WebhookReveal`, `WebhookRemove` and `emit_automations`, which had no engine test. The webhook test uses the real Windows Credential Manager and removes its entry at the end.

## Screens (demo backend)
- `AM_VIEW=automations`: approval switch, pending banner (2 missions), waiting banner (1), Missions (4) and Webhooks (3) tabs, rows in live, pending and waiting-for-approval states, Run now and Skip.
- `AM_VIEW=connections`: Secrets list with the API-key warning, the `secret run` help line, the Webhook listener with its port box.
- The real engine's screens were not opened by hand.

## Not run
M8-T03: a real orchestrator and a webhook through `curl.exe`, Credential Manager by hand, a second-device refusal.
