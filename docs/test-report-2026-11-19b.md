# Test report 2026-11-19b (round 3b): new-folder prompt, model detection, UI fixes, earlier same-day work

Tester: tester-round-3b. Working tree, nothing committed. `CARGO_TARGET_DIR=app\target-test` (deleted at the end), `C:\msys64\mingw64\bin` first in PATH, `-j 2`, `--test-threads=1`. Scope: the working tree since the last commit, except the model UI (frontend-developer-model-ui not started).

## Run summary

| Command | Result |
|---|---|
| `cargo test --workspace -j 2 -- --test-threads=1` | **1188 passed, 0 failed, 3 ignored** (all suites ok) |
| am-media tests (`am_media` unit suite, part of the workspace run) | 73 passed, 0 failed, 1 ignored |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo fmt --check` | clean (0 diffs; yesterday's blank line in `meeting.rs` is gone) |

Per suite: am-app 358, am-core 239 + integration 34, am-engine unit 248, am-engine integration tests (all suites), am-media 73, am-term 10.
After my one test-only edit (below) I re-ran `provider_wiring`, `queue_flow`, `chat_flow`: 17 + 8 + 23 passed.

## Per criterion

"Fails on old code?" is reasoned from the diff (no revert).

### (a) New-folder prompt fix: PASS

| Item | Result | Tests | Fails on old code? |
|---|---|---|---|
| `provider::plain_arg` (no `\\?\` in `--add-dir`, `--settings`, ...) | PASS | `plain_arg_strips_the_verbatim_prefix`, `claude_launch_paths_have_no_verbatim_prefix`; `provider_wiring::f15_6_every_add_dir_folder_is_trusted_without_a_verbatim_prefix` | Yes: function absent; old launch used the prefixed path |
| `trust::mark_trusted_many` (one write, 3 folders, both spellings, keeps other keys) | PASS | `many_folders_in_one_write_keep_other_keys`, existing trust tests, wiring test above | Yes: function absent; old code trusted the working folder only |
| `runtime::StartupDialogs` (Down then Enter in two writes, ready screen ignored, window and cap of 8, trust-folder = one Enter) | PASS | `startup_dialog_down_then_enter_in_two_writes`, `..._ignores_a_ready_screen_and_stops_after_the_window_or_cap`, `..._trust_folder_is_one_enter` | Yes: old code answered Enter (= "No, exit") and only for brief-at-launch CLIs |
| `provider_screen::startup_prompt` (finds dialogs, ignores quoted chat text, agy trust) | PASS | `claude_startup_dialogs_are_found_and_answered`, `quoted_dialog_text_in_a_chat_is_not_answered`, `agy_trust_dialog_is_answered_with_enter`; wiring `f15_6_claude_add_dir_dialog_is_answered_on_screen_and_logged` (end to end, fake provider) | Yes: function absent |

Gap: fixture screens and a fake provider only; real Claude Code behaviour is the Backend temp's own spike, not re-run.

### (b) Model detection: PASS

| Item | Result | Tests |
|---|---|---|
| `am_core::models` (parse `agy models`, builtin list only real models, custom list, validation, configured vs detected) | PASS | 5 unit tests in `models.rs`, plus `agy_model_groups_of_the_real_model_list`, `skip_map_lists_every_real_agy_model_and_keeps_a_saved_false` |
| `am_engine::model_detect` (claude banner/status line, opencode footer, agy footer/header/log, unknown) | PASS | 6 unit tests |
| `AgentView` / `FleetAgent` fields | PASS | `an_old_fleet_file_without_the_model_fields_still_loads` (back compat); `model_detect_flow` reads them from the view |
| model-mismatch event (logged once, none on match) | PASS | `model_detect_flow::claude_model_comes_from_the_status_line_and_a_difference_is_logged_once`, `a_matching_model_logs_no_event_...`, `antigravity_model_comes_from_its_log_first_...` |
| `ProviderSetting.models` | PASS | `a_custom_list_replaces_the_builtin_one`, `lead_model_tests` |
| `EngineCommand::SetLeadModel` | PASS | `lead_model_tests`: saved without changing the running lead, refused when not in the list, applied at restart and on a new floor |

These are new files and functions, so none can compile on old code. Gap: no real CLI screen is checked (spike only).

### (c) UI fixes (Progress/Frontend-terminal-usage-rows): PASS for logic; visuals = user

| Item | Result | Tests |
|---|---|---|
| `modal_height` dialog footer | PASS | `modal_height_caps_on_large_windows_and_shrinks_on_small_ones`, `..._respects_floor_and_handles_degenerate_inputs`, `a_dialog_never_reaches_past_the_window_so_its_footer_stays_visible` (old fixed `max_height(760)` fails) |
| skip-permissions icon only | PASS (draws) | `agent_rows_and_detail_draw_with_and_without_skip`. Gap: no assertion that no text is drawn. |
| no orchestrator/temp labels | PASS (draws) | rows/detail/fleet draw tests. Gap: absence of a label is not asserted. |
| full-row highlight | NOT unit-testable | draws without panic; visual check needed |
| terminal scroll: Shift press, wheel deltas, alt screen | PASS | `shift_page_up_walks_back_page_by_page_and_a_bare_shift_does_not_reset` (old code reset on a bare Shift), `small_wheel_deltas_add_up_instead_of_rounding_away`, `wheel_steps_keep_the_remainder`, `on_the_alternate_screen_the_wheel_goes_to_the_cli_as_arrow_keys`, wheel/track/thumb/pill tests, edge cases, drag cap; `a_real_terminal_snapshot_carries_scrollback_the_ui_can_scroll` (real PTY) |
| composer drag grip + saved height | PASS (limits, reset) | `the_composer_grip_resizes_within_limits_and_double_click_resets`, `composer_height_limits`. Gap: reading/writing `ui.json` `composer_h` is untested (by design). |
| Usage window + compact panel | PASS | `the_usage_window_opens_once_draws_and_closes`, `usage_lists_every_provider_with_used_and_remaining`, `a_stale_reading_is_marked_and_an_error_has_no_bars` |

### (d) Earlier same-day work: PASS

M10 R1/R3/R4/R7 (`a_frame_error_*`, `tasks_json_*`, `closing_*_takes_the_red_bar_down`, `a_finished_last_piece_is_kept_by_the_repair`, `mp4_is_finished_edge_cases`), terminal dock/pop-out (`popout_tests`), edit dialog Cancel / Later / Restart now (`edit_confirm_tests`), M13 (`skip_permissions` 7 tests, skip map tests): all green. Gaps as in `test-report-2026-11-19.md` (Windows capture callback, notes start/end wiring).

## Tests that wrote into the real `~/.claude.json`

Finding: `C:\Users\Luthfi\.claude.json` `projects` still holds scratch keys, both spellings:
- `...\Temp\am-q-82084-7-proj`, `am-q-90072-0-proj`, `am-q-97292-0-proj`, each with `\.agentmonitor` and `\.agentmonitor\agents\ann` (the `agents\ann` keys come from the new `mark_trusted_many`, which trusts working, agent and floor folders), plus older `am-q-2112-0`, `am-q-52052-*` keys.
- `...\Temp\claude\...\scratchpad\...` keys come from Claude Code sessions run in scratchpads, not from the repo's tests.

Mechanism: `session.rs:321` marks folders trusted whenever the provider is named `claude` and `trust_folders` is true; `claude_config_path == None` means the real file. The tests that pose as `claude` are in `provider_wiring.rs` (`trust_run`, the add-dir dialog test, `lead_created_agent_...`), all in `am-q-*` temp folders. In the working tree they already pass a fixture, so the leaked keys most likely come from earlier runs before the fixture was added (pids 82084, 90072, 97292).
Check: I compared `~/.claude.json` project keys before and after the complete workspace test run (the "before" copy was taken just before the tests started, after the build): **no new key**. No test writes the real file now. I did not edit the real file.

Hardening (tests only): `crates/am-engine/tests/common/mod.rs` `cfg()` now sets `claude_config_path` to a fixture in the test temp folder, so any integration test that names a provider `claude` is safe by default. Re-ran three suites: pass.
Remaining risk, no leak found: `EngineConfig::default()` used directly in `am-app/src/engine_backend/tests.rs` and in `am-engine/src/engine.rs` unit tests; none starts a `claude` agent. A product-side safety (never use the real path under `cfg(test)`) is not mine to add.
Cleanup: the user or the orchestrator should remove the stale `am-q-*` keys from `~/.claude.json` while Claude Code is closed.

## Visual checks only the user can do

1. Edit/New agent dialog in a short window (about 600 px): Save/Cancel footer visible; same for the shortcut sheet, Automations forms, meeting start and fleet.json dialogs.
2. Skip-permissions: only the warning icon (and `*` while a change waits), tooltip text; nothing for agents that do not skip; on rows, terminal bar and detail header.
3. No "orchestrator" / "temp" text on rows, detail header, fleet table.
4. Agent row hover and selected highlight reaches the right edge; Open/Archive/Stop still click.
5. Terminal in the real app with real Claude Code: wheel scrolls history, Shift+PageUp/Down page by page, bottom pill returns, scrollbar thumb drags, touchpad small steps; on an alternate-screen CLI (Gemini, agy, OpenCode, Codex) the wheel moves the CLI.
6. Composer grip: drag up/down, double click resets, height returns after a restart (`%APPDATA%\AgentMonitor\ui.json`), drag follows the pointer over the terminal window.
7. Usage window opens, focuses and closes as a second window; compact panel lines and chips (live / stale / no reading / n/a); no bars on error.
8. New folder with a real Claude agent: no "Adding a new directory" dialog stops it.
9. Detected vs configured model names on a running agent (the model UI itself is not built yet).
