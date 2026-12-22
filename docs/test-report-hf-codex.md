# Test Report — HF-Codex-Models (2026-12-21, card AMN-135)

Tester: `hf-codex-test`. Build dir: `D:\Koding\AgentMonitor\app\target-hf-codex-test` (deleted on completion).
No product or test source files were modified.

## Result: PASS

All 6 verification criteria for `HF-Codex-Models` passed: `cargo fmt --all -- --check` (0), `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), all required `am-core` (`386` passed, `1` pre-existing ignored), `am-engine --lib` (`392` passed), `am-engine` integration (`handoff_flow` `16` + `provider_wiring` `18` = `34` passed), and `am-app --bins` (`591` passed) test suites (**1,403 passed, 0 failed, 1 pre-existing ignored**), live `codex debug models` catalog + `~/.codex/config.toml` resolution, unit test coverage audit, zero `am_core`/`am_engine` imports in `screens/*.rs` for hotfix-touched screens, and `%TEMP%\.agentmonitor` absence before and after test runs.

---

## 1. Formatting, Clippy & Static Hygiene Checks

Commands ran in `D:\Koding\AgentMonitor\app` with `C:\msys64\mingw64\bin` prepended to `PATH` and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-hf-codex-test`:

| Criterion | Check | Verdict | Observed Result |
|---|---|---|---|
| **1** | `cargo fmt --all -- --check` | **PASS** | Exited `0` |
| **2** | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | Exited `0` (0 warnings) |
| **6a** | `Select-String` for `am_core\|am_engine` across `crates/am-app/src/screens/*.rs` | **PASS** | Zero `am_core` or `am_engine` imports in `screens/form.rs` and all hotfix-touched/modern boundary screens (`floor_win.rs`, `handoff.rs`, `prd.rs`, `workflow.rs`); pre-existing legacy references exist only in untouched `about.rs`, `automations.rs`, `connections.rs`, `providers.rs`, `skills.rs` |
| **6b** | `Test-Path "$env:TEMP\.agentmonitor"` before & after suites | **PASS** | `False` before tests, `False` after all suites |
| Cleanup | `Remove-Item -Recurse -Force D:\Koding\AgentMonitor\app\target-hf-codex-test` | **PASS** | Deleted (`TARGET_EXISTS=False`), zero commits |

---

## 2. Automated Workspace Test Suites (Criterion 3)

| Suite | Command | Verdict | Exact Counts |
|---|---|---|---|
| `am-core` | `cargo test -p am-core` | **PASS** | **386 passed, 0 failed, 1 pre-existing ignored** (`lib`: 344, `activity_m12`: 2 + 1 ignored `speed_four_full_files_open_and_search`, `assist_m11`: 8, `core_contract`: 22, `meeting_m10`: 9, `smoke`: 1) |
| `am-engine --lib` | `cargo test -p am-engine --lib` | **PASS** | **392 passed, 0 failed, 0 ignored** |
| `am-engine` integration | `cargo test -p am-engine --test handoff_flow --test provider_wiring -- --test-threads=1` | **PASS** | **34 passed, 0 failed, 0 ignored** (`handoff_flow`: 16, `provider_wiring`: 18) |
| `am-app --bins` | `cargo test -p am-app --bins` | **PASS** | **591 passed, 0 failed, 0 ignored** |
| **Total** | | **PASS** | **1,403 passed, 0 failed, 1 pre-existing ignored** |

---

## 3. Live `codex debug models` & `~/.codex/config.toml` Verification (Criterion 4)

Read-only execution on this PC:

1. `codex debug models` exited `0` and returned 13 JSON model entries in `{"models":[...]}`:
   - **9 visible models** (`visibility = "list"`, sorted by ascending `priority`):
     1. `gpt-6.3-astra` (`priority: 1`)
     2. `gpt-6.2-astra` (`priority: 2`)
     3. `gpt-6.2-sol` (`priority: 3`)
     4. `gpt-6.1-terra` (`priority: 5`)
     5. `gpt-6.1-sol` (`priority: 6`)
     6. `gpt-6-astra` (`priority: 7`)
     7. `gpt-6-sol` (`priority: 8`)
     8. `gpt-6-luna` (`priority: 9`)
     9. `gpt-5.6-luna` (`priority: 12`)
   - **4 hidden models** (`visibility = "hide"`), filtered out by `am_core::models::parse_codex_models_cache`.
2. `%USERPROFILE%\.codex\config.toml` top-level setting is `model = "gpt-6-luna"` (followed by `model_reasoning_effort = "medium"`, `service_tier = "default"`, and `[marketplaces.*]` / `[plugins.*]` / `[projects.*]` sections).
3. `am_core::models::parse_codex_config_default_model` extracts `"gpt-6-luna"`, and `resolve_codex_default_model` matches `"gpt-6-luna"` inside the 9 visible models.

---

## 4. Unit Test Coverage & Implementation Audit (Criterion 5)

Inspected the implementation and test assertions across `am-core`, `am-engine`, and `am-app` (all listed tests executed and passed in Criterion 3):

| Coverage Area | Verified Tests & Code Locations | Verdict |
|---|---|---|
| `config.toml` parsing (comments, quotes, section isolation) | `am_core::models::tests::parse_codex_config_default_model_handles_quotes_comments_and_sections` (`crates/am-core/src/models.rs`): covers UTF-8 BOM, `#` top/inline comments, double & single quotes, `#` inside quoted values, ignoring `model =` inside `[projects.*]` / `[profiles.*]` sections, and rejecting empty/trailing-garbage values. | **PASS** |
| `resolve_codex_default_model` (config match, retired fallback to `live[0]`, empty fallback) | `am_core::models::tests::resolve_codex_default_model_prefers_valid_config_else_live_else_builtin` (`crates/am-core/src/models.rs`): covers case-insensitive match returning live casing (`"  GPT-6-LUNA "` -> `"gpt-6-luna"`), missing/blank config fallback to `live[0]`, retired config (`"gpt-4-retired"`) fallback to `live[0]` (`"gpt-6.3-astra"`), empty `live` preserving config default, and both empty falling back to `"gpt-5.1-codex"`. | **PASS** |
| `CodexModelCache` (TTL, force refresh, failure -> cached file fallback, invalidate) | `am_engine::codex_models::tests::{cache_holds_until_ttl_and_force_refreshes, failure_falls_back_to_cache_file_and_empty_both_invalidates, invalidate_and_effective_models_precedence}` (`crates/am-engine/src/codex_models.rs`): covers 600s TTL cache hit (`599s`) vs expiry (`601s`), `force = true` bypass inside TTL, live fetch failure falling back to file cache, both failing clearing cache and falling back to built-in, custom model precedence over live/file, and `invalidate`. | **PASS** |
| `check_provider_refresh` / `apply_check` Codex refresh + `seed_skip_models` + dynamic default update | `crates/am-app/src/engine_backend/providers.rs::check_provider_refresh` (calls `codex_models::invalidate` on `NotInstalled`, `codex_models::get_or_fetch` otherwise) & `crates/am-app/src/engine_backend.rs::apply_check` (updates `p.models`, calls `engine.seed_skip_models`, updates non-overridden or stale `gpt-5.1-codex` default); verified by `engine_backend::tests::apply_check_updates_codex_models_skip_and_default_and_keeps_app_json_clean` (stale `gpt-5.1-codex` replaced, `skip_settings` seeded for live models, explicit user override preserved across refresh, custom models kept unfiltered, `NotInstalled` fallback). | **PASS** |
| `load_providers` / `Reset` / `setting_of` keeping `app.json` clean | `engine_backend::providers::tests::codex_dynamic_default_and_setting_of_keep_app_json_clean` (`crates/am-app/src/engine_backend/providers.rs`) and `engine_backend::tests::apply_check_updates_codex_models_skip_and_default_and_keeps_app_json_clean`: unsaved Codex resolves dynamically without writing `defaultModel` to `app.json`, editing unrelated fields (`extra_args`) keeps `default_model` empty in `ProviderSetting`, explicit override persists, and `ProviderCmd::Reset(Provider::Codex)` clears `codex_default_overridden` and restores dynamic resolution. | **PASS** |
| Zero stale `gpt-5.1-codex` prepended when live models exist | `am_app::handoff::tests::codex_pickers_show_live_models_without_prepending_stale_builtin` (`crates/am-app/src/handoff.rs`), `am_app::screens::form::tests::switching_to_codex_uses_resolved_default_or_top_live_model` (`crates/am-app/src/screens/form.rs`), and `am_app::app.rs::apply_providers` (updates open new-agent form from stale `"gpt-5.1-codex"` when live Codex models arrive). | **PASS** |
