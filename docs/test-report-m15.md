# Milestone 15 Test Report (`AMN-4`)

Date: 2026-11-20  
Executed by: Orchestrator (following Tester temp `repeat` breaker stop; re-used and cleaned up `app/target-m15-test`)  
Plan: `app/docs/plan-m15.md`  
Review: `app/docs/review-m15.md` (**MERGE-READY**, 0 MUST-FIX, 3 SHOULD-FIX, 4 NIT)

## Test Suite Runs

| Crate / Suite | Command | Result | Notes |
|---|---|---|---|
| `am-core` | `cargo test -p am-core --quiet` | **PASS** (282 passed, 0 failed, 1 ignored) | 248 lib + 2 (1i) + 22 + 9 + 1 |
| `am-engine` (lib) | `cargo test -p am-engine --lib --quiet` | **PASS** (305 passed, 0 failed) | Includes `provider.rs`, `provider_registry.rs`, `opencode_models.rs`, `other_providers_unchanged_with_default_m15_fields` |
| `am-engine` (`provider_wiring` PTY) | `cargo test -p am-engine --test provider_wiring -- --test-threads=1` | **17 PASS / 1 PRE-EXISTING FAIL** | `session_defense_in_depth_strips_api_keys_from_spec_env_unless_provider_allows` **PASS**. Failure is pre-existing `f15_6_claude_add_dir_dialog_is_answered_on_screen_and_logged` (timeout, noted in L1 baseline, unrelated to M15). |
| `am-app` | `cargo test -p am-app --quiet -- --test-threads=1` | **PASS** (368 passed, 0 failed) | Includes `engine_backend/tests.rs`, `fake/tests.rs`, `screens/skip.rs`, `usage_tests` |

Cleanup: `app/target-m15-test` and leftover `app/target-limitloop` deleted; only `app/target` remains.

## Acceptance Criteria (`M15.1` – `M15.8`)

| Code | Criterion | Verdict | Evidence |
|---|---|---|---|
| **M15.1** | `opencode` and `opencode-go` are distinct providers (`Provider::ALL` len 8, `from_id`, limits `n/a`, skills `NotLoaded`, separate skip/ignore-limit keys) | **PASS** | `am-core` (248/248), `am-engine` (305/305), `am-app` (368/368) |
| **M15.2** | Filtered live `opencode models` lists (`opencode-go/*` vs non-`opencode-go/*`), shared cache, custom override unfiltered, fallback `["provider default"]` | **PASS** | `am-core/src/models.rs`, `am-engine/src/opencode_models.rs`, `am-app/src/engine_backend/tests.rs` |
| **M15.3** | OpenCode / OpenCode Go launch (`mini --model opencode-go/...`) and raw JSON `OPENCODE_CONFIG_CONTENT={"permission":"allow"}` on Bypass only (absent on Ask, no outer quotes) | **PASS** | `provider_registry.rs` unit tests + Reviewer checklist verified. (Note: Reviewer S-3 notes no separate end-to-end `opencode-go` PTY test in `provider_wiring.rs`.) |
| **M15.4** | `$models` / `$model` placeholder substitution (`$models` before `$model`, no duplicate `--model`, dangling flag removed on empty/default model) | **PASS** | `provider.rs` and `provider_registry.rs` unit tests |
| **M15.5** | Per-provider `cli_env` & Feature 13 guardrails (`cli_env` > `skip_env`, reserved/parent-Claude vars blocked, API keys stripped unless opted in, `session.rs` defense-in-depth) | **PASS** | `provider.rs`, `provider_registry.rs`, and `provider_wiring::session_defense_in_depth_strips_api_keys_from_spec_env_unless_provider_allows` |
| **M15.6** | Persistence & backwards compatibility (`modelArgs`, `cliEnv`, `skipEnv` round-trip, pre-M15 `app.json` loads cleanly, empty fields omitted) | **PASS** | `provider_registry.rs` & `engine_backend/tests.rs` |
| **M15.7** | **STRICT INVARIANT** — `claude`, `antigravity`/`agy`, `gemini`, `codex`, `cursor`, `custom` byte-for-byte unchanged when M15 fields are empty/default | **PASS** | `other_providers_unchanged_with_default_m15_fields` in `am-engine` |
| **M15.8** | UI ergonomics & validation (`OpenCode Go`, Model arguments, Skip-permission env, CLI env editors, inline error disables Save, Discard/Reset, `screens/skip.rs` badge tooltip, `usage_tests` len 8) | **PASS** | `am-app` 368/368 tests pass |

## Overall Verdict

**PASS — M15 is verified and merge-ready.** (Pre-existing `provider_wiring::f15_6_claude_add_dir_dialog_is_answered_on_screen_and_logged` timeout and Reviewer's 3 non-blocking SHOULD-FIX items S-1/S-2/S-3 are logged for optional follow-up.)
