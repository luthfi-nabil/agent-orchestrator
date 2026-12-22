# Test report: HF-Model-Refresh (AMN-159), 2026-12-22

Tester: hfm-test. Build: `CARGO_TARGET_DIR=app/target-hfm-test` (deleted afterwards), MinGW first in PATH. No product code edited. No real `app.json`/settings touched (`%APPDATA%\AgentMonitor\model-lists.json` was never written by the tests; they use temp stores).

## Verdict: PASS (HFM-1..HFM-8), with 2 minor observations

## Live read-only checks (no model turn)
Real commands run through `model_refresh::refresh_with` (test `hfm_tester::live_lists_parse_per_provider`, `HFM_LIVE=1`):
| Provider | Command | Parsed |
|---|---|---|
| Codex | `codex debug models` | 9 models (`gpt-6.3-astra` ... `gpt-5.6-luna`) |
| OpenCode Go | `opencode models` | 30 `opencode-go/*` |
| OpenCode | `opencode models` | 10 `opencode/*` (Go and free lists split correctly from one output) |
| Antigravity | `agy models` | 23 ids (neon/carbon/helium/hydrogen, orchestrators, claude opus/sonnet 5.5), "Fetching available models..." line ignored |
| Gemini | `gemini models -o json` | 4: `auto`, `gemini-2.5-pro`, `gemini-3.5-flash`, `gemini-3.1-flash-lite` ("Loaded cached credentials." prefix ignored) |
Counts match the raw CLI output; no tab/newline in any id.

## Per criterion
- **HFM-1 PASS.** Button per provider, `can_refresh_models` false for Claude/Cursor/Custom: button gets no message (disabled), note "Built-in list (this CLI has no model list command)"; while running label "Refreshing..." and disabled (code `screens/providers.rs`, state in `engine_backend/tests::hfm1_hfm7...` and `fake/tests::hfm1_hfm7...`, both pass; a second press while running is ignored).
- **HFM-2 PASS.** `hfm2_codex_and_opencode_force_run_the_command_every_time`: second call runs the command again (counter 2) and replaces the cache.
- **HFM-3 PASS.** Antigravity live via `agy models` (live check above); parse failure/empty output falls back (list kept, Failed).
- **HFM-4 PASS.** Failure keeps previous list, note "Command failed: <reason> (kept cached list)" shown in the danger colour; store file unchanged after a failure (`hfm4_*`, `hfm_tester::hfm8_*`). Garbage output (non-JSON codex, empty `[]`, header-only agy/gemini, opencode-go list with no Go models) all give Failed (`garbage_and_partial_outputs_fail_cleanly`).
- **HFM-5 PASS.** New models seed skip=true for Antigravity and Codex (added `hfm6_codex_user_default...`) and Gemini; an existing user choice of skip=false is not flipped by a later refresh (added `hfm5_new_model_does_not_flip_existing_skip_choice`).
- **HFM-6 PASS.** Antigravity pinned default kept; added Codex case: user-overridden default is kept when the refreshed list drops it, `default_not_in_list()` is true so the picker shows "<model> (not in latest list)". Non-overridden Codex default follows the live list (existing tests). A custom user model list always wins.
- **HFM-7 PASS.** `RefreshAllModels` starts exactly the providers with a list command (real backend with a missing CLI: each ends Failed with a reason, no running flag left; demo backend settles all). Header button "Refresh all models" disabled while running or if none can refresh.
- **HFM-8 PASS.** `hfm_tester::hfm8_restart_restores_agy_and_gemini_lists`: lists saved with `refreshedAt`, `prime_from` replaces the in-process list with the file's (a different, newer list), a failed refresh after the restart keeps it, and a damaged file does not panic or wipe the list. OpenCode primes from the same file; Codex relies on its own `~/.codex/models_cache.json`.

## Tests added (no product code)
- `crates/am-engine/tests/hfm_tester.rs` (4 tests; live one needs `HFM_LIVE=1`).
- `crates/am-app/src/engine_backend/tests.rs`: `hfm6_codex_user_default_survives_a_refresh_that_drops_it`, `hfm5_new_model_does_not_flip_existing_skip_choice`.

## Observations (not blocking)
1. `parse_opencode_models` accepts any non-empty stdout line: an exit-0 `opencode models` that prints a message would register it as a model (shown by `observation_opencode_accepts_any_stdout_line`). Real errors exit non-zero, so it is only a hardening idea (require `provider/model` shape).
2. If the refresh thread panics, `models_refresh.running` stays true (button stuck) because the result is never sent. Unlikely; a drop guard that sends `Failed` would close it.
3. `set_live_models` ignores an empty list, so a saved-empty store can never clear a list (intended "keep last good").
4. Restart cache for OpenCode is primed only under command name `opencode`; a custom command path refetches on first use.

## Regression
- am-core: all pass except the known M26a `m26a_acceptance::duplicate_only_rewrites_image_destination...` (not ours).
- am-engine lib (`--test-threads=1`): 410 pass; 2 failed under load (`live::a_busy_model_is_reported...`, `workflow_review::...job_terminates_gated_synthetic_process_tree`), both pass when rerun alone.
- am-engine integration (`--test-threads=1`): all pass except 4 load-related timeouts (`cancel_flow::clearing_input_unknown_screen...`, `chat_flow::an_agent_post_to_the_user...`, `provider_wiring::f15_4_provider_without_launch_brief...`, `queue_nonblocking_flow::nonblocking_failed_queue...`), all pass when rerun alone (the machine was shared with hfu-test).
- am-app: 612 pass, 0 fail.
- clippy `--workspace --all-targets`: 0 errors; 5 warnings, none in HFM files (`screens/prd.rs`, `prd.rs`, `attach.rs`, `workflow_drift.rs`).
