# Code Review: HF-Codex-Models (Live Codex Model Discovery, Refresh & Dynamic Default)

**Date:** 2026-12-21
**Reviewer:** `hf-codex-review` (card `AMN-136`); re-reviewed by `hf-codex-review2` (card `AMN-138`)
**Target:** `HF-Codex-Models` (`AMN-134`, `hf-codex-dev`; fixes `AMN-137`, `hf-codex-fix`) — `am-core`, `am-engine`, `am-app`
**Verdict:** **MERGE-READY** (Second Review `AMN-138`: all 3 Must-Fix `HFC-1`–`HFC-3` and all 3 Should-Fix `S1`–`S3` verified resolved; 0 open Must-Fix, 0 open Should-Fix)

---

## Summary

The core design of `HF-Codex-Models` is solid: `am-core::models::{parse_codex_config_default_model, resolve_codex_default_model}` cleanly parse top-level Codex `config.toml` defaults and fall back to live models; `am-engine::codex_models::CodexModelCache` runs `<command> debug models` safely via `provider_login::run_stdout` (20 s timeout, `CREATE_NO_WINDOW`, `SessionJob`, API keys stripped) with `~/.codex/models_cache.json` fallback and no mutex held across I/O; and `am-app` wires `Provider::Codex` into `CheckAll`/`TestLogin`, `load_providers`, `ProviderCmd::Reset`, and pickers without leaking `am_core`/`am_engine` imports into `screens/form.rs`, `screens/handoff.rs`, or `screens/assist.rs`.

However, audit uncovered **three blocking must-fix issues** that need fixing before merge:
1. **`HFC-1`:** Engine-thread hot-path performance regression + custom-model divergence in `Floor::default_model_for`, `ProviderRegistry::infos`, `opencode_models::effective_models`, and `codex_models::live_models` (synchronously reads and JSON-parses the ~623 KB `~/.codex/models_cache.json` on every `emit_view` / 3 s `flush_fleet` / `limits` check per agent once the 10-minute TTL expires or when Codex is `NotInstalled`).
2. **`HFC-2`:** `EngineBackend::push_settings` can silently strip an explicit user-saved Codex `default_model` override from `app.json`, breaking the `codex_default_overridden` invariant.
3. **`HFC-3`:** `engine_backend::tests::apply_check_updates_codex_models_skip_and_default_and_keeps_app_json_clean` is not isolated from the user's real `~/.codex/config.toml` / `~/.codex/models_cache.json` (fails deterministically if `~/.codex/config.toml` sets `model = "gpt-6.2-sol"`, and spawns live `codex debug models` subprocesses during `cargo test`), and `load_providers_with` leaks real `~/.codex/models_cache.json` when called with `codex_live = &[]`.

---

## Must-Fix Items (Blocking)

### `HFC-1` — Hot-path synchronous disk read & JSON parse of `~/.codex/models_cache.json` on the single engine thread (`Floor::default_model_for` + `codex_models::live_models`) + custom-model divergence
- **Locations:**
  - `crates/am-engine/src/floor.rs::default_model_for` (and callers `fleet.rs::flush_fleet`, `floor.rs::emit_view`, `limits.rs`)
  - `crates/am-engine/src/opencode_models.rs::OpenCodeModelCache::effective_models`
  - `crates/am-engine/src/codex_models.rs::CodexModelCache::live_models`
- **Problem:**
  1. `Floor::default_model_for(&self, provider)` is called via `skip_for` on every `emit_view`, every 3 s `flush_fleet`, and every `limits.rs` enforcement check — **for every agent of every provider** (Claude, Antigravity, Codex, etc.).
  2. `default_model_for` calls `self.providers.infos()`, which iterates all 8 providers and calls `opencode_models::effective_models("codex", effective_cmd, &st.models)` -> `codex_models::live_models(command)` -> `self.peek(command, now).unwrap_or_else(read_codex_cached_models)`.
  3. Because `CodexModelCache::live_models` never caches the `fallback_file()` result and `CodexModelCache` has a 600 s `CACHE_TTL` with no background timer refreshing it, **10 minutes after app startup (or immediately if Codex is `NotInstalled`/invalidated), every `emit_view` and every 3 s `flush_fleet` synchronously reads and JSON-parses `~/.codex/models_cache.json` (~623 KB on this machine) once per agent on the single-threaded engine** (e.g., 5 agents × 3 open floors ≈ 9.3 MB read + parsed every 3 s, risking `engine.slow_tick` warnings and violating `architecture.md` §5 "No blocking call in `handle` or `tick`").
  4. In `opencode_models.rs::OpenCodeModelCache::effective_models`, the `"codex"` arm calls `codex_models::live_models(command)` *before* checking whether `custom` is non-empty.
  5. In `Floor::default_model_for("codex")`, when `default_model` is unset, it resolves against `live` only and ignores user-configured custom `models` (`self.cfg.provider_settings.get("codex").models`), disagreeing with `am-app`'s `resolve_codex_default_for_cfg`. It also re-reads `~/.codex/config.toml` from disk on every `skip_for` call for Codex agents.
- **Required Fix:**
  1. In `Floor::default_model_for`, read `self.cfg.provider_settings.get(&key)` directly instead of building all 8 `ProviderInfo` structs via `self.providers.infos()`, and pass non-empty custom `models` as the pool to `resolve_codex_default_model` (matching `resolve_codex_default_for_cfg`).
  2. In `opencode_models.rs::OpenCodeModelCache::effective_models`, delegate the `"codex"` arm to `crate::codex_models::effective_models(command, custom)` so non-empty custom lists short-circuit without touching disk.
  3. Cache the `models_cache.json` (and `config.toml` default) file reads by file fingerprint `(path, modified, len)` (kept separate from the CLI `CACHE_TTL` map so `get_or_fetch(..., false)` still runs `codex debug models` on first check and after TTL expiry) so repeated `live_models()` / `default_model_for("codex")` calls never re-parse 600+ KB JSON per tick.
  4. Add unit tests verifying (a) `Floor::default_model_for("codex")` honors custom `models` and (b) cold/expired `CodexModelCache` reuses the fingerprinted disk fallback without re-parsing unchanged files.

### `HFC-2` — `EngineBackend::push_settings` can silently drop an explicit user-saved Codex `default_model` override from `app.json`
- **Locations:**
  - `crates/am-app/src/engine_backend.rs::push_settings`
  - `crates/am-app/src/engine_backend.rs::provider_cmd` (`ProviderCmd::Save`)
  - `crates/am-app/src/engine_backend/providers.rs::setting_of` / `setting_of_with_codex_default`
- **Problem:**
  - `push_settings()` writes:
    ```rust
    let saved = if i.cfg.provider == Provider::Codex && !self.codex_default_overridden {
        setting_of_with_codex_default(&i.cfg, keep, Some(i.cfg.default_model.as_str()))
    } else {
        setting_of(&i.cfg, keep)
    };
    ```
  - When `self.codex_default_overridden == true` (the user explicitly saved a custom Codex `default_model`), `push_settings()` calls `setting_of(&i.cfg, keep)`, which re-reads `codex_models::live_models(&cfg.command)` and `read_codex_default_model()` from disk and clears `default_model` to `""` whenever `cfg.default_model == codex_dyn`.
  - Two concrete failure modes:
    1. When `ProviderCmd::Save` uses `live_or_shown` (`i.models` from `apply_check`) because `codex_models::live_models(&cfg.command)` is empty (e.g., cold/expired cache or custom `command` wrapper), `ProviderCmd::Save` can compute a different `dyn_def` than `setting_of` (which does not see `i.models`). `ProviderCmd::Save` sets `self.codex_default_overridden = true`, yet `push_settings()` immediately writes `defaultModel: ""` to `app.json` — losing the override on restart.
    2. If the user explicitly saved a Codex `default_model` override and later edits `~/.codex/config.toml` or saves an unrelated provider (e.g., Claude), `push_settings()` silently deletes `providers.codex.defaultModel` from `app.json` while `self.codex_default_overridden` stays `true`.
- **Required Fix:**
  - In `push_settings()`, make `self.codex_default_overridden` the single source of truth for Codex:
    ```rust
    let saved = if i.cfg.provider == Provider::Codex {
        let dyn_def = (!self.codex_default_overridden).then_some(i.cfg.default_model.as_str());
        setting_of_with_codex_default(&i.cfg, keep, dyn_def)
    } else {
        setting_of(&i.cfg, keep)
    };
    ```
    (`ProviderCmd::Save` already resets `self.codex_default_overridden = false` when the user explicitly selects the dynamic default again, and `ProviderCmd::Reset` resets it to `false`.)
  - Add a regression test verifying that an explicit user-saved Codex `default_model` is persisted in `app.json` by `push_settings()` even when the in-memory cache is cold or `config.toml` matches.

### `HFC-3` — Unisolated Codex tests depend on the user's real `~/.codex` and spawn live `codex debug models`
- **Locations:**
  - `crates/am-app/src/engine_backend/tests.rs::apply_check_updates_codex_models_skip_and_default_and_keeps_app_json_clean`
  - `crates/am-app/src/engine_backend.rs::apply_check` / `provider_cmd` / `with_engine`
  - `crates/am-app/src/engine_backend/providers.rs::load_providers_with`
- **Problem:**
  1. `apply_check_updates_codex_models_skip_and_default_and_keeps_app_json_clean` does not isolate `CODEX_HOME` or inject `codex_config_default`:
     - `apply_check` calls `am_core::models::read_codex_default_model()` directly against the real user's `~/.codex/config.toml`. On any machine where `~/.codex/config.toml` happens to set `model = "gpt-6.2-sol"`, `apply_check` resolves `codex.cfg.default_model = "gpt-6.2-sol"` and line 1029 `assert!(b.codex_default_overridden)` **deterministically fails**.
     - `EngineBackend::with_engine`, `ProviderCmd::Save`, and `ProviderCmd::Reset` call `start_checks(..., true, true)`, spawning live `codex debug models` subprocesses during `cargo test` that hit the network and mutate the user's real `~/.codex/models_cache.json`.
  2. `load_providers_with` only assigns `info.models` for `Provider::Codex` when `!codex_live.is_empty()` (`if p == Provider::Codex && info.cfg.models.is_empty() && !codex_live.is_empty()`). When called with `codex_live = &[]`, `base_info(cfg)` has already populated `info.models` from the real user's `~/.codex/models_cache.json`, leaking real machine state into a supposedly pure helper.
- **Required Fix:**
  1. In `load_providers_with`, unconditionally compute `info.models = am_core::models::effective_models_with_live(p.id(), &info.cfg.models, codex_live)` for `Provider::Codex` so `codex_live = &[]` is completely isolated from disk.
  2. Add an injectable/pure path (e.g., `apply_check_with(..., codex_config_default: Option<&str>)` and a `#[cfg(test)]` `EngineBackend` constructor / save-reset helper that skips spawning real `start_checks` and injects `codex_config_default` / `codex_live`) so `apply_check_updates_codex_models_skip_and_default_and_keeps_app_json_clean` passes deterministically regardless of the contents of `~/.codex/config.toml` or `~/.codex/models_cache.json` and never spawns live `codex debug models` during `cargo test`.

---

## Should-Fix Items (Non-Blocking)

### `S1` — Avoid seeding dead `"gpt-5.1-codex"` into `skipPermissions` when `Codex` check fails or returns `NotInstalled`
- **Location:** `crates/am-app/src/engine_backend.rs::apply_check`
- **Details:** When `r.provider == Provider::Codex` arrives with `r.live_models == None` (`NotInstalled` or offline without cache) and `p.cfg.models` is empty, `next` falls back to `["gpt-5.1-codex"]` and `seed_models` is set to `Some(("codex", vec!["gpt-5.1-codex"]))`, writing `"gpt-5.1-codex": true` into `app.json`'s `skipPermissions`. Guard `seed_models` with `if !live.is_empty() || !p.cfg.models.is_empty()`.

### `S2` — Mirror `stale_codex` guard in `screens/form.rs::default_model`
- **Location:** `crates/am-app/src/screens/form.rs::default_model`
- **Details:** `handoff.rs::default_model_for` guards against selecting stale `"gpt-5.1-codex"` when `info.models` contains live Codex models excluding `"gpt-5.1-codex"`, whereas `screens/form.rs::default_model` only checks `!d.is_empty()`. If a legacy `app.json` still has `"gpt-5.1-codex"` before `apply_check` completes (or any caller passes `ProviderConfig::defaults(Provider::Codex)` with live `models`), the New Agent form will select `"gpt-5.1-codex"`. Mirror the `stale_codex` guard and add a test case in `screens/form.rs::tests`.

### `S3` — Add explicit CRLF and `[[array_table]]` assertions in `parse_codex_config_default_model` test
- **Location:** `crates/am-core/src/models.rs::tests::parse_codex_config_default_model_handles_quotes_comments_and_sections`
- **Details:** `.lines()` already handles `\r\n` and `line.starts_with('[')` handles `[[...]]`, so behavior is correct; adding an explicit `\r\n` + `[[...]]` test case locks both edge cases against regression.

---

## Detailed Audit Checklist

| Area | Status | Notes |
|---|---|---|
| `parse_codex_config_default_model` (BOM, CRLF, `#` comments, quotes, `[section]`, `model_reasoning_effort`) | **Pass** (`S3`) | Exact `key.trim() == "model"` avoids `model_reasoning_effort` prefix collision; strips UTF-8 BOM; `.lines()` handles CRLF; respects `#` inside quotes and trailing `#` comments; stops at first `[` section header. |
| `resolve_codex_default_model` (retired config model, custom vs live, case sensitivity) | **Pass** | Case-insensitive match returning canonical live casing; retired config model falls back to `live[0]`; empty `live` keeps config default else `"gpt-5.1-codex"`. |
| `CodexModelCache` (lock safety, `NotInstalled` invalidation, fallback, `CREATE_NO_WINDOW`, API-key stripping) | **Blocked (`HFC-1`)** | Mutex never held across I/O; uses `provider_login::run_stdout` -> `run_captured` (`hide_console` / `CREATE_NO_WINDOW`, `Stdio::null()`, `SessionJob`, `env_to_remove(false)`). Blocked on uncached `fallback_file()` in `live_models()` causing repeated 623 KB reads on the engine thread after TTL expiry. |
| `apply_check` / `load_providers` / `Save` / `Reset` / `setting_of` / `seed_skip_models` | **Blocked (`HFC-2`, `HFC-3`, `S1`)** | `Reset` cleanly restores dynamic default and removes `defaultModel`; `apply_check` preserves user override and clears stale `"gpt-5.1-codex"`. Blocked on `push_settings` re-evaluating `setting_of` when `codex_default_overridden == true` (`HFC-2`) and `load_providers_with` leaking real cache when `codex_live` is empty (`HFC-3`). |
| `BackupModelsCache` (`handoff.rs`) & `Floor::default_model_for` | **Blocked (`HFC-1`)** | `BackupModelsCache` invalidates on `set_provider_settings` and file fingerprint changes and accepts Codex models via `validate_model`. `Floor::default_model_for` has the `self.providers.infos()` hot-path issue and ignores custom Codex `models` (`HFC-1`). |
| UI pickers (`screens/form.rs`, `screens/providers.rs`, `handoff.rs`, `assist.rs`) & screen boundary | **Pass** (`S2`) | Zero `am_core`/`am_engine` imports in `screens/form.rs`, `screens/handoff.rs`, `screens/assist.rs` (pre-existing M9-F06 `am_core::skills::SkillSupport` in untouched `screens/providers.rs:884`). No stale `"gpt-5.1-codex"` prepended in pickers; `app.rs::apply_providers` refreshes open new-agent form. |
| Test quality & isolation | **Blocked (`HFC-3`)** | Unit tests in `am-core/models.rs`, `am-engine/codex_models.rs`, `am-app/engine_backend/providers.rs`, `am-app/handoff.rs`, and `am-app/screens/form.rs` are pure and non-vacuous. `engine_backend/tests.rs::apply_check_updates_codex_models_skip_and_default_and_keeps_app_json_clean` depends on real `~/.codex` and spawns live `codex debug models` (`HFC-3`). |
| Hygiene (`cargo fmt`, `target-*`, `%TEMP%\.agentmonitor`, read-only compliance) | **Pass** | `cargo fmt --all -- --check` exited `0`; no leftover dev `target-hf-codex` folder (only permanent `app/target`, `crates/am-media/target`, and active parallel `target-hf-codex-test`); `%TEMP%\.agentmonitor` absent; zero Rust files modified, zero `target-*` folders created, zero commits. |

---

## Second Review (`AMN-138`, `hf-codex-review2`) — **MERGE-READY**

**Date:** 2026-12-21
**Target:** `HF-Codex-Models` Review Fixes (`AMN-137`, `hf-codex-fix`)
**Verdict:** **MERGE-READY** (0 Must-Fix, 0 open Should-Fix)

### Verification of Fixes

1. **`HFC-1` — Verified Resolved:**
   - `crates/am-engine/src/codex_models.rs`: `CodexModelCache` maintains independent `(path, modified, len)` fingerprinted disk caches (`models_file`, `config_file`) separate from the CLI `CACHE_TTL` (`map`). `cached_file_value` runs `std::fs::metadata` and `read_parse` completely outside the mutex (zero locks held across I/O, zero nested locks), and `get_or_fetch_with(..., false, ...)` still checks only `self.map` so first-check and post-TTL refreshes still invoke `<command> debug models`. All callers across `am-engine` and `am-app` now route through `codex_models::{live_models, read_default_model}` (zero remaining direct uncached `read_codex_cached_models` / `read_codex_default_model` calls).
   - `crates/am-engine/src/opencode_models.rs`: `OpenCodeModelCache::effective_models` delegates the `"codex"` branch directly to `crate::codex_models::effective_models(command, custom)`, short-circuiting non-empty custom lists without touching disk.
   - `crates/am-engine/src/floor.rs`: `Floor::default_model_for` / `default_model_for_with` reads `self.cfg.provider_settings` directly (no longer calling `self.providers.infos()` across all 8 providers on every `skip_for` tick), honors custom Codex `models` as the resolution pool without calling `codex_live`, and reads the fingerprinted `codex_models::read_default_model()`.
   - Regression tests verified non-vacuous: `codex_models::tests::cold_and_expired_cache_reuses_fingerprinted_files_without_reparsing` (counts reader & CLI fetch invocations across cold cache, TTL expiry, and file modification) and `floor::tests::default_model_for_codex_honors_custom_models_and_explicit_default` (verifies custom pool skips `codex_live`, explicit default skips both, and empty custom falls back to live + config default).
2. **`HFC-2` — Verified Resolved:**
   - `crates/am-app/src/engine_backend.rs::push_settings`: `self.codex_default_overridden` is now the single source of truth for Codex via `let dyn_def = (!self.codex_default_overridden).then_some(i.cfg.default_model.as_str()); setting_of_with_codex_default(&i.cfg, keep, dyn_def)`.
   - Regression test `engine_backend::tests::push_settings_preserves_explicit_codex_default_override_with_cold_cache` verified non-vacuous: saves explicit override with cold/empty `codex_live`, calls `push_settings()`, asserts both in-memory settings and persisted `app.json` retain `providers.codex.defaultModel`, and verifies saving the dynamic default clears both `codex_default_overridden` and `defaultModel`.
3. **`HFC-3` — Verified Resolved:**
   - `crates/am-app/src/engine_backend/providers.rs`: `load_providers_with` routes `Provider::Codex` through `base_info_with_codex_live(cfg, Some(codex_live))`, unconditionally using `effective_models_with_live` so `codex_live = &[]` never leaks `~/.codex/models_cache.json` (verified in `codex_dynamic_default_and_setting_of_keep_app_json_clean`).
   - `crates/am-app/src/engine_backend.rs` & `crates/am-app/src/engine_backend/tests.rs`: added `#[cfg(test)] with_engine_isolated`, `apply_check_with`, `save_provider_with`, and `reset_provider_with`. All three Codex backend tests run with injected `codex_live`/`codex_config_default` and `run_checks = false`, completely isolated from `~/.codex` and spawning zero live `codex debug models` subprocesses.
4. **`S1` — Verified Resolved:**
   - `crates/am-app/src/engine_backend.rs::apply_check_with`: guards Codex `seed_models` with `if !live.is_empty() || !p.cfg.models.is_empty()`, preventing dead `"gpt-5.1-codex"` from being seeded into `skipPermissions` when Codex is `NotInstalled` / `live_models: None`.
   - Verified `codex_not_installed_does_not_seed_builtin_model_into_skip_permissions` (checks both `NotInstalled` suppression and custom-model seeding).
5. **`S2` — Verified Resolved:**
   - `crates/am-app/src/screens/form.rs::default_model`: mirrors the `stale_codex` guard ignoring `"gpt-5.1-codex"` when live models exclude it while preserving it when present.
   - Verified unit test cases in `screens::form::tests::switching_to_codex_uses_resolved_default_or_top_live_model`.
6. **`S3` — Verified Resolved:**
   - `crates/am-core/src/models.rs::tests::parse_codex_config_default_model_handles_quotes_comments_and_sections`: explicitly tests `\r\n` (CRLF) line endings (with BOM, comments, and single/double quotes) and `[[model_providers]]` / `[[mcp_servers]]` array-table headers.

### Second Review Hygiene Check

- `cargo fmt --all -- --check`: exit `0`.
- Screen boundary: zero `am_core`/`am_engine` imports in `screens/form.rs`, `screens/handoff.rs`, and `screens/assist.rs`.
- Build folders: only permanent `D:\Koding\AgentMonitor\app\target` and `D:\Koding\AgentMonitor\app\crates\am-media\target` exist (zero leftover `target-*` directories).
- `%TEMP%\.agentmonitor`: absent (`False`).
- Read-only compliance: zero Rust files modified, zero `target-*` folders created, zero commits.
