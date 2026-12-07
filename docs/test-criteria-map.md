# Criteria to tests, milestones 1 to 8 (H7a)

Written by the Backend Developer fix pass, 2026-11-17, from `test-report-m1.md` to `test-report-m8.md` (the Tester's evidence per criterion). One row per criterion code of `plan.md` section 6 for milestones 1 to 8; lettered sub-criteria (F8.1a ...) are folded into their parent. **Result** is the weakest result of its rows: PASS, PARTLY (a part needs a person at the window or a real CLI) or FAIL. The test reports remain the evidence; the tests named are in `crates\<crate>	ests\`, `crates\<crate>\src\` (inline modules) and the `am-app` suites. Milestone 9 and later codes are in `test-report-m9.md`.

| Code | Criterion | M | Result | Rows | Tests (first named) | Report |
|---|---|---|---|---|---|---|
| F1.1 | Create an agent with name, working folder, provider, model, role, goal | 1 | PARTLY | 1 | `core_contract`, `engine_extra` | m1 |
| F1.2 | Each agent runs in its own PTY on the user's subscription CLI, no API key | 1 | PASS | 1 | `every_agent_has_its_own_terminal...`, `ANTHROPIC_API_KEY` | m1 |
| F1.3 | Live state: active / idle / archived, last tool, tokens, cost, context % | 1 | PASS | 1 | see report | m1 |
| F1.4 | Archive and restore; list survives restart | 1 | PASS | 1 | `agents_survive_restart_archive_and_restore`, `archive_state_and_order_survive_reload`, `edit_agent_through_the_engine...` | m1 |
| F2.1 | One orchestrator per folder; can start, message and clear agents | 1 (clear summary in 4) | PASS | 1 | `reopening_a_floor_keeps_exactly_one_lead...`, `lead_message_reaches_a_named_agent...` | m1 |
| F2.2 | Temps from a request file, optional worktree, torn down on done | 1 | PARTLY | 1 | see report | m1 |
| F2.3 | User switch for temps and a cap on concurrent temps | 1 | PARTLY | 1 | see report | m1 |
| F3.1 | Outbox file delivered to the recipient's inbox, recipient woken | 1 | PASS | 1 | see report | m1 |
| F3.2 | Fields to, act, subject, body, work id, reply-to; app adds id, sender, time | 1 | PASS | 1 | `core_contract` | m1 |
| F4.1 | Kanban todo / doing / blocked / done in JSON; app assigns ticket keys | 3 | PASS | 5 | `f4_1_a_bare_array...`, `f4_1_statuses...`, `board_flow` | m3 |
| F4.2 | Card keeps its assignee after done | 3 | PASS | 1 | `f4_2_assignee_survives...`, `board_flow` | m3 |
| F4.3 | Free-text plan board only the orchestrator writes | 3 | PASS | 3 | `board_flow`, `f4_3_a_shell_write...` | m3 |
| F5.1 | Agent blocks a card with a question; shown on "Ask me" | 3 | PASS | 2 | `open_asks`, `board_flow`, `f5_2_ask_from_an_archived_agent...` | m3 |
| F5.2 | Answer saved on the card and sent to the asking agent | 3 | PASS | 1+ | `a_stale_copy_cannot_erase_a_saved_answer`, `m3_r1_answer_comes_back_when_the_writer_left_askedat_out` | m3 (BUG-M3-1 found, fixed) |
| F6.1 | `memory.md` with never-moved Rules; `handoff.md` newest 12 | 4 | PARTLY | 3 | `memory_extra`, `memory_skills` | m4 |
| F6.2 | Over the cap, oldest notes move to an archive with an index | 4 | PASS | 4 | `memory_extra`, `MemoryView.archive_index`, `archive_files` | m4 |
| F6.3 | Clear saves a summary, then resets context | 4 | PARTLY | 5 | `clear_with_a_paused_queue_skips_the_prompt_stamps_and_resets` | m4 |
| F7.1 | Install, list, remove skills per agent | 4 | PARTLY | 6 | see report | m4 |
| F8.1 | Breaker spots loops, error storms, overspend; steer, constrain, stop (detail: F8.1a-F8.1i  | 5 | PASS | 9 | `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop`, `guardrails::m5_b06_circuit_breaker_loop_storm_spend_and_reset`, `in_reply_to` | m5 |
| F8.2 | Floor and per-agent token budgets; crossing pauses the agent (detail: F8.2a-F8.2g) | 5 | PASS | 7 | `cache_read`, `m5_extra::m5_extra_f8_2_budgets_daily_temp_cap_reopen_autoclear_and_pause_kinds`, `guardrails::m5_b03_budget_counting_warn_pause_after_turn_persistence_and_resume` | m5 |
| F8.3 | Fleet status file refreshed every few seconds (detail: F8.3a-F8.3c) | 5 | PASS | 3 | `guardrails::m5_b07_b08_orchestrator_banner_card_and_fleet_snapshot`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` | m5 |
| F8.4 | Usage-limits meter per provider, shown and used as a budget; "n/a" when a CLI reports none | 5 | PASS | 6 | `rate_limits`, `m5_extra::m5_extra_f8_4a_b_e_live_cli_usage_outputs_parse_within_two_points`, `m5_extra::m5_extra_f8_4_agy_model_groups_and_stale_reading` | m5 |
| F8.5 | Guardrails may pause or stop the orchestrator; a banner and an "Ask me" entry say why, and | 5 | PASS | 1 | `m5_extra::m5_extra_f8_5_orchestrator_ask_me_answer_all_banner_kinds_and_secret_mask` | m5 |
| F9.1 | Several folders open, each with its own orchestrator and floor | 2 | PASS | 1 | see report | m2 |
| F10.1 | Scheduled missions and inbound webhooks, on without restart | 8 | PASS | 14 | `an_interval_mission_puts_one_item_in_the_queue_when_due`, `edits_switch_and_remove_take_effect_at_once`, `a_user_mission_is_live_at_once...` | m8 |
| F10.2 | Optional Slack: requests in, replies to the thread | not in version 1 | NOT IN SCOPE | 0 | not built in version 1 (plan) | `plan.md` |
| F10.3 | Secrets passed to commands without being printed | 8 | PARTLY | 7 | `save_list_replace_delete`, `helper_run_sets_the_variable_for_the_child_and_passes_the_exit_code`, `helper_list_prints_names_only` | m8 |
| F11.1 | Watch each terminal live and type into it | 1 (polish in 5) | PASS | 1 | see report | m1 |
| F11.2 | Event log of app starts, spawns, messages, breaker trips (detail: F11.2a-F11.2c) | 1 (part), 5 | PASS | 2 | `eventlog_kinds::m5_b00_eventlog_kinds_written_on_actions` | m1, m5 |
| F11.3 | In the terminal pane the user can select text, copy it and search the scrollback | 5 | PASS | 1 | see report | m5 |
| F12.1 | A prompt or message for an agent is held in that agent's queue and typed only when the age | 2 | PASS | 1 | `queue_flow` | m2 |
| F12.2 | Each agent's queue is visible in the UI: order, source, preview, age, state; count on the  | 2 | PASS | 1 | see report | m2 |
| F12.3 | The user can add a prompt, edit their own queued items, cancel any queued item, reorder, a | 2 | PASS | 1 | `queue_flow` | m2 |
| F12.4 | First in, first out; one item per turn; neighbouring agent messages go in as one wake; the | 2 | PASS | 1 | `queue_flow` | m2 |
| F12.5 | Each delivery is confirmed (hook, screen or acknowledgement); a failed delivery is shown w | 2 | PASS | 1 | `queue_flow` | m2 |
| F13.1 | `docs\research-subscriptions.md` states how the reference app runs agents, with evidence p | 2 (written) | PASS | 1 | see report | m2 |
| F13.2 | No provider adapter needs or passes an API key; API key variables are removed from the age | 2 | PASS | 1 | `api_keys_are_stripped...` | m2 |
| F13.3 | Tokens, cost and context % come from the CLI's own output; cost is labelled an estimate; a | 2 | PARTLY | 1 | see report | m2 |
| F14.1 | A tab bar shows one tab per open folder; "+" adds a folder as a new tab with its own orche | 2 | PASS | 1 | `Engine::open_folder` | m2 |
| F14.2 | Switching tabs shows that folder's floor; floors in other tabs keep running; nothing cross | 2 | PASS | 1 | see report | m2 |
| F14.3 | Closing a tab stops that floor's agents after a confirmation when any is active; a closed  | 2 | PASS | 1 | `close_floor` | m2 |
| F14.4 | After an app restart the same tabs come back in the same order with the same tab in front | 2 | PASS | 1 | `tabs_order_and_active_tab_survive_a_restart...` | m2 |
| F15.1 | An agent can be created on `claude`, `antigravity`, `gemini`, `opencode`, `codex`, `cursor | 2 | PASS | 1 | see report | m2 |
| F15.2 | Each provider has a launch command, a permission flag and a default model, all editable in | 2 | PASS | 1+ | `the_skills_folder_can_be_set_and_is_shown_per_provider`, `steer_methods_and_send_key_per_provider` | m2 (B1 found, fixed) |
| F15.3 | A login check runs before an agent starts; "not logged in" is shown and the agent is not s | 2 | PASS | 1 | see report | m2 |
| F15.4 | Brief-delivery check: an agent is ready only after proof that it received its brief; other | 2 | PASS | 1 | see report | m2 |
| F15.5 | Idle and busy are detected for every provider (hooks, or screen markers), and nothing is t | 2 | PASS | 1 | `no_text_is_typed_while...permission_prompt`, `provider_screen` | m2 |
| F15.6 | No "Do you trust this folder?" prompt on agent start: Claude Code's config is marked befor | 2 | PASS (engine) | 1+ | `merges_only_the_trust_key`, `trust_folders_setting_round_trips_through_app_json`, `trust_toggle_reaches_the_backend` | m2, m5 (unit tests; no report row) |
| F16.1 | A text box under each agent's terminal, and the orchestrator's, sends a message to that ag | 6 | PASS | 1 | see report | m6 |
| F16.2 | Two send modes, Send (queued, delivered when idle) and Steer (delivered now), and the box  | 6 | PASS | 8 | `m6_composer::send_copies_the_file_types_the_path_and_cancel_deletes_the_copy`, `m6_tester_extra::send_waits_for_idle_and_a_steer_is_queued_ahead_of_it`, `forced_delivery` | m6 |
| F16.3 | Attachments: images (paste, drag, pick), files, a whole folder; each a removable chip (det | 6 | PASS | 6 | `composer::tests`, `a_pasted_draft_is_removed_after_copying_and_has_no_source`, `m6_composer::a_folder_is_passed_as_a_path_and_not_copied` | m6 |
| F16.4 | Attachments are stored in the floor and passed to the agent as paths it can read (detail:  | 6 | PASS | 3 | `m6_composer::send_copies...`, `attachment::tests::prompt_block_lists_kind_path_and_size`, `m6_composer::a_queued_item_with_attachments_is_cancelled_and_its_copy_goes` | m6 |
| F16.5 | A queued message with attachments can be edited or cancelled; the orchestrator and other a | 6 | PASS | 3 | `edit_is_refused_for_a_steer_and_for_a_delivered_item`, `attachment::tests::edit_can_swap_attachments_and_a_steer_cannot_be_edited`, `m6_composer::an_agent_message_carries_attachments_and_a_bad_path_goes_to_failed` | m6 |
| F16.6 | Files written before milestone 6 (`queue.json`, inbox and outbox messages) load unchanged; | 6 | PASS | 1 | `a_queued_item_with_attachments_survives_an_engine_restart` | m6 |
| F16.7 | Every Steer writes a `steer` event; a refused agent Steer writes `steer-denied` | 6 | PASS | 1 | `composer_flow`, `steer_event_names_the_method` | m6 |
| F16.8 | Voice: push-to-talk while the app has focus, transcribed to text by the local Whisper engi | 10 | NOT IN SCOPE | 0 | not built in version 1 (plan) | `plan.md` |
