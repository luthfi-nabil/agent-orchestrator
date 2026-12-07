# Test report, milestone 13 (AMN-29, Feature 21: skip-permissions per provider and model)

Tester: worker-m13-test, 2026-11-18. Build: working tree (no commit), `CARGO_TARGET_DIR=target-test`, mingw64 first in PATH. Log: `Progress/m13test-run.log`.

## Run summary

| Command | Result |
|---|---|
| `cargo test --workspace -j 2 -- --test-threads=1` | 1094 passed, 0 failed, 3 ignored (the 3 ignored are pre-existing) |
| `cargo clippy --workspace --all-targets -j 2 -- -D warnings` | clean |
| `cargo fmt --check` | clean |

One test added (tests only, no product code touched): `am-engine/tests/skip_permissions.rs::f21_5c_fleet_json_carries_the_effective_skip_value` (fleet.json `skipPermissions` per agent was untested). Passes.

## Per-check result (section 4 of plan-m13.md)

Legend: PASS = automated test green; screen-level items are PASS on logic only, the visual part is listed under "Not run".

| Check | Result | Evidence |
|---|---|---|
| F21.1a | PASS | `am-core skipperm`: `missing_is_true`, `set_and_get_trims_model` |
| F21.1b | PASS | `am-app app::skip_tests::the_switch_reaches_the_backend_and_is_kept`; `engine_backend::tests::skip_permissions_round_trip_through_the_engine`; engine `settings_tests` write `app.json` |
| F21.1c | PASS | `provider_registry::tests::skip_flags_per_provider_only_when_skipped` (antigravity, codex, cursor: flag only when skipped); `claude_skip_flag_is_dangerously_skip_permissions_and_honours_the_setting` (incl. user `skipFlag`) |
| F21.2a | PASS | engine `skip_first_run_writes_every_known_pair_true`; real binary, temp APPDATA, no `app.json`: every provider/model true (T02 step 1) |
| F21.2b | PASS | same; real app wrote `app.json` with all 7 providers' models `true`, `schema: 1` |
| F21.2c | PASS | engine `skip_false_survives_restart_reset_and_reseed`; app `the_switch_reaches_the_backend_and_is_kept` (ProvReset keeps the value); `skipperm::seed_adds_missing_and_keeps_false` |
| F21.2d | PASS | `tests/skip_permissions.rs::f21_2d_old_registry_is_migrated_and_logged`; `registry.rs` migration tests |
| F21.3a | PASS | `f21_3a_new_agent_follows_the_model_setting` |
| F21.3b | PASS | `f21_3b_override_wins_and_can_be_removed` (field gone from registry text) |
| F21.3c | PASS | `f21_3c_3d_temps_follow_their_own_model_and_requests_only_tighten` |
| F21.3d | PASS | same test + `f21_3d_create_request_false_pins_true_is_ignored` (`skip_request_ignored` logged) |
| F21.3e | PASS | `skip_tests::the_form_shows_the_provider_value_and_the_resolved_preview` (flag present only when resolved skip) |
| F21.4a | PASS | `f21_3a...` (model "typed-by-hand" resolves true); `skip_tests::a_pair_with_no_saved_value_is_skip` |
| F21.4b | PASS | engine `skip_default_model_setting_is_seeded_at_start`; seed keeps existing entries |
| F21.5a | PASS (logic) | `skip_tests::skip_rows_list_known_default_saved_and_used_models_once`, `all_off_sets_every_listed_model_and_all_on_restores_them`; screen rendering not viewed |
| F21.5b | PASS (logic) | `skip_tests::the_form_builds_with_the_skip_cards`, `the_edit_form_loads_the_override`, preview test above; card look not viewed |
| F21.5c | PASS (logic) | `skip_tests::the_demo_agents_show_skip_pinned_and_override_values`, `a_changed_setting_marks_a_running_agent_with_a_star` (text "skip permissions*", tooltip "Changes at the next start"); new fleet.json test. Badge look not viewed |

Counts: 17 checks, 17 PASS (3 of them on logic only), 0 FAIL.

## T02 manual steps (plan section 5), temporary APPDATA and USERPROFILE only

| Step | Result | Note |
|---|---|---|
| 1 | PASS | Launched `target-m13fe/debug/agent-monitor.exe` with temp APPDATA/USERPROFILE for 12 s, stopped by PID. `app.json` created with `skipPermissions` all true. |
| 2 | NOT RUN | Needs a real Claude Code login and a person watching for a permission prompt. Automated side covered by F21.1c/F21.3a/F21.3e tests. |
| 3 | NOT RUN | Needs real CLI and the screen (badge "*", prompt on shell command). Logic covered by tests above. |
| 4 | NOT RUN | Needs real restart of a live agent; override add/remove covered by `f21_3b`. |
| 5 | NOT RUN | Needs a second app restart through the UI; covered by engine restart/reset test. |
| 6 | NOT RUN | Needs real Antigravity/Claude agents; covered by `f21_3c_3d`. |
| 7 | NOT RUN | Needs the form in the UI; engine side covered by F21.4a test. |
| 8 | NOT RUN | Needs a pre-milestone floor; covered by `f21_2d` on a synthetic old registry. |

Not run total: 7 (all need a person looking at the screen or a real CLI login).

## Observations (not failures)

- The real app's seeded `custom` provider has two keys: `""` and `"(set in the command)"` (a placeholder label from the model list). Plan 2.6 says custom shows one row `(any model)` for key `""`. Harmless: both are true; the extra key is only written, not a row problem unless the Providers screen lists it. Not verified by eye.
- Agent counts per model use the front floor only (noted by Frontend).
