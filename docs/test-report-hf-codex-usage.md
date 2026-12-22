# Test report: HF-Codex-Usage (AMN-153)

Tester: hfu-test, 2026-12-22. Build: GNU toolchain (`C:\msys64\mingw64\bin` first in PATH), `CARGO_TARGET_DIR=app\target-hfu-test` (deleted afterwards).
Code under test: `am-core/src/limits.rs`, `am-engine/src/limits.rs` (built by hfu-be, AMN-152).

**Verdict: PASS** for HFU-1..HFU-6. No product code changed. One known unrelated failure (M26a, below).

## Per criterion

| Code | Result | Evidence |
|---|---|---|
| HFU-1 parser (both shapes, `premium`/null ignored, unknown length, clamp) | PASS | `am-core` lib `limits::tests::codex_app_server_shape_parses_both_windows`, `codex_rollout_shape_parses_and_ignores_other_limit_ids`, `codex_unknown_window_length_and_clamp`, `codex_is_a_supported_provider` (19 limits tests pass). 300 min = `5h`, 10080 = `weekly`, other = `<n>m`, 140 % clamps to 100, -3 to 0, `resetsAt` becomes ISO, `premium` and null windows are an error (ignored). |
| HFU-2 fallback picks newest codex reading across files | PASS | `codex_session_fallback_picks_newest_codex_reading_across_files`: older file 20 %, newer file 88 % (a later `premium` line ignored) returns 88 % with the line's timestamp; missing folder returns `None`. |
| HFU-3 fake app-server `ok`, hung = timeout then fallback, no leftover process | PASS | `am-engine` `limits::codex_poll_tests::hfu3_fake_app_server_ok_...`, `hfu3_hung_app_server_times_out_then_falls_back_to_the_session_log` (timeout error with no logs; with a log the source is `session-log`, `checkedAt` = line time; fake PID gone), `hfu3_not_logged_in_reply_maps_to_not_logged_in`. |
| HFU-4 fleet.json shows Codex 5h + weekly with resetsAt; meter shows them | PASS | Live (below) plus `am-app` test `guard_map::tests::codex_windows_reach_the_meter_data` (added): a codex `ProviderLimitView` maps to `Provider::Codex` with `5h`/`weekly` windows. The meter code (`screens/usage.rs`, `screens/fleet.rs::limits_strip`) iterates `guard.limits` with no provider filter, so Codex shows bars instead of `n/a`. |
| HFU-5 Codex agent at 90 %+ refused/paused by existing enforcement | PASS | Added `limits_tests::hfu5_codex_agent_at_or_over_90_pct_is_paused_and_start_refused_below_is_not` (89 % none, 90 % 5h paused + `limit reached (codex)` start refusal, claude agent unaffected, weekly 95 % also holds, drop below 90 % releases) and `hfu5_codex_window_past_its_reset_counts_as_reset`. |
| HFU-6 no reset credit consumed, only the 3 requests | PASS | `CODEX_REQUESTS` is a const of exactly `initialize`, `initialized`, `account/rateLimits/read`. The fake server logs every line it receives: the test asserts methods == those three and the log contains no "credit" (the fake reply even includes `rateLimitResetCredits`; it is ignored). Live run also sent only these. |

## HFU-4 live run (real `codex-cli 0.179.0`, read-only)
Direct probe (python, same 3 requests, no model turn): `primary` 100 % / 300 min / resetsAt 1797897831; `secondary` 31 % / 10080 min / resetsAt 1798464951; plan `plus`.
Engine path (ignored test `limits_tests::hfu4_live_codex_poll_reaches_fleet_json`, `Floor::refresh_limits("codex")` then `build_fleet_snapshot` + `flush_fleet`): source `app-server`; `fleet.json` limits for codex:
- `5h` usedPct 100, resetsAt `2026-12-22T00:03:51Z`
- `weekly` usedPct 31, resetsAt `2026-12-28T13:35:51Z`
Identical to the direct probe (1797897831 = 2026-12-22T00:03:51Z; 1798464951 = 2026-12-28T13:35:51Z). No reset credit used, no turn started.

## Regression
- `am-core` (lib + integration): 358 lib tests pass. One failure: `tests/m26a_acceptance::duplicate_only_rewrites_image_destination_even_when_title_contains_same_prefix` (**pre-existing, M26a, not fixed**). Other integration binaries pass.
- `am-engine`: lib 415 tests incl. 43 limits tests pass (2 new HFU-5 tests, 1 ignored live test). `--tests --no-fail-fast --test-threads=1`: 55 test binaries, all `ok`, 0 failures.
  - Transient: in two earlier parallel runs `provider_registry::tests::agy_gets_an_id_a_log_file_and_a_model_list`, `live::tests::a_busy_model_is_reported_behind_then_the_oldest_pieces_are_skipped` and `workflow_review::windows_lifetime_probe::job_terminates_gated_synthetic_process_tree` failed. They pass alone and in the final full serial run. They are not in limits code; `provider_registry.rs` was being edited by hfm-dev at the time (agy model list) and the others are load/timing tests. Not attributed to HF-Codex-Usage.
- `am-app`: 610 tests pass (incl. the new meter test).
- `cargo clippy -p am-core -p am-engine -p am-app --all-targets`: 0 errors; the warnings (prd.rs, attach.rs, etc.) are not in touched limits files.

## Tests added by the Tester
- `am-engine/src/limits_tests.rs`: `hfu5_codex_agent_at_or_over_90_pct_is_paused_and_start_refused_below_is_not`, `hfu5_codex_window_past_its_reset_counts_as_reset`, `hfu4_live_codex_poll_reaches_fleet_json` (`#[ignore]`; run: `cargo test -p am-engine --lib hfu4_live -- --ignored --nocapture`).
- `am-app/src/guard_map.rs`: `codex_windows_reach_the_meter_data`.

## Observations (not failures)
- The poll runs `<codex command> app-server`: it assumes the Codex launch command in settings is the bare program (as for `agy`). A command with extra flags would put `app-server` after them.
- `looks_not_logged_in` matches the broad phrases "log in" / "sign in" in an error message; an unrelated error containing these words would show "not logged in" rather than falling back to the session log.
