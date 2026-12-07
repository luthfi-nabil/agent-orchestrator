# Backend Developer, 2026-11-20: OpenCode live model list

Stopped per lead request ("Stop now: user will test it"). `target-ocmodels` deleted; no commits made.

## Done
- `app/crates/am-core/src/models.rs`: added `parse_opencode_models` (skips blank lines, trims, dedupes preserving order) and `effective_models_with_live` (custom models win, else live list, else `builtin_models` fallback `"provider default"`), with unit tests (`opencode_models_output_skips_blanks_trims_and_dedupes`, `effective_models_with_live_prefers_custom_then_live_then_builtin`).
- `app/crates/am-engine/src/provider_login.rs`: added `run_stdout` using `split_command`, `resolve_program`, `env_to_remove(false)` (API keys stripped), and `run_captured` with timeout.
- `app/crates/am-engine/src/opencode_models.rs` and `app/crates/am-engine/src/lib.rs`: added `OpenCodeModelCache` (10 min TTL, keyed by command, invalidates on failure/empty), `get_or_fetch`, `invalidate`, `cached`, `effective_models`, and 5 unit tests.
- `app/crates/am-engine/src/engine.rs`: updated `builtin_skip_models` (`builtin_skip_models_with`) to use `opencode_models::effective_models` + unit test `builtin_skip_models_uses_cached_opencode_models_and_keeps_custom`.
- `app/crates/am-engine/src/provider_registry.rs`: updated `ProviderRegistry::infos` (`infos_with`) to use `opencode_models::effective_models` + test coverage.
- `app/crates/am-app/src/engine_backend/providers.rs`: `check_provider` / `check_provider_refresh` runs `opencode_models::get_or_fetch` for OpenCode (or `invalidate` when `NotInstalled`) and populates `CheckResult.live_models`; `base_info` uses `am_engine::opencode_models::effective_models`.
- `app/crates/am-app/src/engine_backend.rs`: `apply_check` updates `Provider::OpenCode` `models` via `effective_models_with_live` (keeping custom models, falling back to `"provider default"` on failure) and seeds `skipPermissions` for new models; `ProviderCmd::Save` and `Reset` update `models` and force-refresh checks.
- `app/crates/am-app/src/screens/providers.rs` and `app/crates/am-app/src/screens/form.rs`: added `.placeholder(...)` on the model `pick_list` so `"provider default"` displays when not in the live list.
- `app/crates/am-app/src/fake/seed.rs`, `app/crates/am-app/src/fake/backend.rs`, `app/crates/am-app/src/fake/tests.rs`: added `demo_opencode_models` and `refresh_models` on `CheckAll`, `TestLogin`, `Save`, `Reset` plus test `fake_backend_opencode_models_keep_custom_and_fallback_when_command_empty`.
- `app/crates/am-app/src/engine_backend/tests.rs`: added `apply_check_updates_opencode_models_and_keeps_custom_or_fallback` and missing-CLI OpenCode check coverage.
- Usage limits unchanged: OpenCode meter continues to report `n/a`.

## Verified
- `cargo test -p am-core -p am-engine --lib` (GNU toolchain): `am-core` 243 passed, 0 failed; `am-engine` 295 passed, 0 failed.

## In flight
- `cargo test -p am-app -- --test-threads=1` had compiled `am-app` and `iced` and was cancelled mid-link/test when asked to stop.

## Next step
- Run `cargo test -p am-app -- --test-threads=1` (with `C:/msys64/mingw64/bin` first in PATH) and test live `opencode models` in the Providers screen and New Agent model picker.


---

# Backend Developer, 2026-11-20: M14.3 OpenCode / OpenCode Go quota spike (`AMN-10`)

Completed spike without editing production code or running cargo; no commits made.

## Done
- Probed local `opencode` v2.3.2 CLI (`--help`, `auth list --format json`, `stats --json`, `debug paths`, `debug config`, `service status`, `api GET /openapi.json`, `api experimental.usage.limits`, `--standalone api experimental.usage.limits`) and inspected `%USERPROFILE%\.local\share\opencode\opencode.db` table schemas and non-secret metadata (no secrets/tokens printed or logged).
- Verified `opencode api experimental.usage.limits` (`GET /api/experimental/usage/limits`) returns OpenCode Go usage windows (`data.go.{rolling, weekly, monthly}` with `percent`, `limited`, `resetsAt` Unix ms) in ~0.57 s (~2.12–2.39 s with `--standalone`) using the stored OpenCode Console OAuth session, with 0 LLM turns and with all API-key environment variables stripped (`env_to_remove(false)`).
- Verified `opencode` (non-Go Console/free/pay-as-you-go) has `budgets: []` on this PC and does not expose free-tier caps or prepaid USD balance in CLI or `experimental.usage.limits`.
- Documented all `[V]` / `[U]` findings and the concrete non-API-key implementation design (`opencode-go` enabled via `experimental.usage.limits`; `opencode` kept `n/a` by design) in `app/docs/spike-opencode-quota.md`.
