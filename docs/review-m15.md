# Milestone 15 Code Review (`AMN-6`)

- **Date:** 2026-11-20
- **Reviewer:** Reviewer (`reviewer`, temp)
- **Spec:** `app/docs/plan-m15.md`, `app/docs/architecture.md`
- **Scope:** Static read-only code review of M15 implementation across `am-core`, `am-engine`, and `am-app`. No production files edited; no `cargo` builds or tests run (Tester `AMN-4` is running tests in parallel).

## Verdict: **MERGE-READY**

**0 MUST-FIX**, **3 SHOULD-FIX**, **4 NIT**.

All core invariants, security guardrails (Feature 13 + `session.rs` defense-in-depth), provider separation (`opencode` vs `opencode-go`), `$models`/`$model` substitution rules, raw-JSON `OPENCODE_CONFIG_CONTENT` handling, and architecture boundaries are cleanly implemented. Merge readiness is subject to Tester (`AMN-4`) reporting a clean `cargo test --workspace` pass (with `--test-threads=1` for PTY suites) and deletion of any temporary `app\target-*` directory.

---

## 1. Reviewer Checklist (`plan-m15.md` Section 5 & Brief)

| # | Check | Result | Evidence |
|---|---|---|---|
| 1 | **`$models` replaced before `$model` in `expand_model_template`** | **PASS** | `am-engine/src/provider.rs` (`expand_model_template`): calls `tok.replace("$models", m).replace("$model", m)` after `split_command(template)`. Model names with spaces remain one argv element; `None` drops exact `$models`/`$model` tokens plus a preceding `-*` flag, drops inline placeholder tokens, and preserves non-placeholder tokens (`mini`). No duplicate built-in `--model`/`-m` in `AdapterProvider::build` or `ClaudeProvider::launch`. |
| 2 | **`OPENCODE_CONFIG_CONTENT` default is raw JSON `{"permission":"allow"}` with NO outer single quotes** | **PASS** | Verified exact `r#"{"permission":"allow"}"#` in `am-engine/src/provider_registry.rs` (`SPECS` for `opencode` and `opencode-go`), `am-app/src/model.rs` (`Provider::default_skip_env`), and verbatim value preservation in `am-core/src/env.rs` (`parse_env_lines`). Unit tests explicitly assert no leading `'`. |
| 3 | **`Provider::from_id` handles `opencode-go`/`opencode_go`/`opencode go` before `contains` fallback** | **PASS** | `am-app/src/model.rs` (`Provider::from_id`) checks `matches!(n.as_str(), "opencode-go" \| "opencode_go" \| "opencode go")` before exact `ALL` lookup and `n.contains(p.id())`. Same alias folding verified in `am-core/src/models.rs` (`canon`), `am-core/src/skills.rs` (`plan_for`), and `am-engine/src/provider_screen.rs` (`canonical`). |
| 4 | **Feature 13 & `session.rs` defense-in-depth (`allows_api_keys` + stripping `sc.env_remove` keys from `sc.env`)** | **PASS** | `am-engine/src/provider.rs` (`merge_provider_env`) blocks `RESERVED_HARNESS_VARS` (`AGENT_ID`, `AGENT_NAME`, `AGENT_DIR`, `FLOOR_ROOT`) and `is_parent_claude_var` unconditionally, and blocks `API_CREDENTIAL_VARS` unless `allow_api_keys` is true (trimming keys before checks, case-insensitive upsert on Windows). `ProviderRegistry::allows_api_keys` is checked in `am-engine/src/session.rs` (`start_session_now`) BEFORE `spec.env_remove.is_empty()` fallback, and `sc.env.retain(...)` strips every `sc.env_remove` key case-insensitively before `PtySession::spawn` (where `am-term/src/session.rs` applies `cmd.env_remove` then `cmd.env`). Verified by PTY test `session_defense_in_depth_strips_api_keys_from_spec_env_unless_provider_allows` in `am-engine/tests/provider_wiring.rs`. |
| 5 | **STRICT INVARIANT — `claude`, `antigravity`/`agy`, `gemini`, `codex`, `cursor`, `custom` 100% untouched when M15 fields are empty/default** | **PASS** | All 6 providers have built-in `model_args = ""` and `skip_env = &[]`. `ClaudeProvider::launch` takes the exact pre-M15 code path when `model_args` and `extra_args` are empty; `AdapterProvider::build` takes the exact pre-M15 argument order when `model_args_tpl` is empty; `ProviderRegistry::get("custom")` returns `GenericProvider` when settings are default; `merge_provider_env` is an immediate no-op when `skip_env` and `cli_env` are empty; `Cursor`'s `"auto"` is preserved by `effective_model_value`. `setting_of` returns `None` for all default `ProviderConfig`s. Covered by `other_providers_unchanged_with_default_m15_fields` in `provider_registry.rs` and `provider_m15_fields_round_trip_and_defaults_stay_empty_in_app_json` in `engine_backend/tests.rs`. |
| 6 | **Architecture boundaries & file size discipline** | **PASS (with S-2)** | Zero `am_engine` imports in M15-touched `am-app/src/screens/*.rs` (`providers.rs`, `skip.rs`, `form.rs`). Pure `KEY=VALUE` parsing/formatting lives once in `am-core/src/env.rs`, re-exported via `am-core/src/lib.rs` and `am-app/src/model/providers.rs`. File size debt in `provider.rs` and `provider_registry.rs` noted under **S-2**. |

---

## 2. Acceptance Criteria (`M15.1`–`M15.8`)

| Code | Criterion | Status | Evidence |
|---|---|---|---|
| **M15.1** | Distinct `opencode` & `opencode-go` providers (IDs, UI, limits `n/a`, skills `NotLoaded`, skip & ignore-limit keys) | **PASS** | `PROVIDER_NAMES` (8), `Provider::ALL` (8), `LimitsFile::default` & `ensure_defaults` (`NotApplicable`), `skills::plan_for` (`NotLoaded` unless `skills_dir` set), `am-engine/src/limits.rs` (`usage_command_for` maps `"opencode-go" => "opencode"`), `fake.rs` limits seed, `fake/seed.rs`. |
| **M15.2** | Filtered live `opencode models` lists, shared cache, custom override unfiltered, fallback `"provider default"` | **PASS** | `am-core/src/models.rs::filter_opencode_models`, `am-engine/src/opencode_models.rs` (`is_opencode_provider`, `OpenCodeModelCache::effective_models` keyed by command), `am-engine/src/engine.rs::builtin_skip_models_with`, `am-engine/src/provider_registry.rs::infos_with`, `am-app/src/engine_backend.rs::apply_check`, `am-app/src/engine_backend/providers.rs::check_provider_refresh`, `fake/backend.rs::refresh_models`. |
| **M15.3** | OpenCode / OpenCode Go launch (`mini --model <m>`, raw JSON `OPENCODE_CONFIG_CONTENT` on `Bypass` only, clean `--model` omission on default) | **PASS (see S-3)** | `provider_registry.rs` (`SPECS` + `opencode_uses_mini_model_args_prompt_flag_and_skip_env` + `opencode_go_launch_omits_model_on_default_and_handles_skip_env_and_extra_args`). `[U]` marker comments present in `provider_screen.rs` and `model_detect.rs`. |
| **M15.4** | `$models` / `$model` substitution in `model_args` and `extra_args`, no trailing `s`, no duplicate `--model`, drops dangling flag | **PASS** | `provider.rs` (`effective_model_value`, `expand_model_template`), `provider_registry.rs` (`AdapterProvider::build`, `CustomProvider::launch`), `ClaudeProvider::launch`, plus unit tests in both files. |
| **M15.5** | Per-provider `cli_env` / `skip_env` precedence (`base` < `skip_env` < `cli_env`) & Feature 13 guardrails + `session.rs` defense-in-depth | **PASS** | `provider.rs::merge_provider_env`, `provider_registry.rs::allows_api_keys`, `session.rs::start_session_now`, `provider_wiring.rs::session_defense_in_depth_strips_api_keys_from_spec_env_unless_provider_allows`. |
| **M15.6** | Persistence & backwards compatibility (`modelArgs`, `cliEnv`, `skipEnv` with `#[serde(default, skip_serializing_if)]`) | **PASS** | `ProviderSetting` serde attributes + `provider_setting_serde_round_trip_and_legacy_defaults` (`provider_registry.rs`) + `provider_m15_fields_round_trip_and_defaults_stay_empty_in_app_json` (`engine_backend/tests.rs`). |
| **M15.7** | STRICT INVARIANT — other 6 providers untouched | **PASS** | Verified by code inspection and `other_providers_unchanged_with_default_m15_fields` (`provider_registry.rs`). |
| **M15.8** | UI ergonomics & validation (Providers screen fields, inline error disabling Save, Discard/Reset editor sync, `screens/skip.rs` badge tooltip, `usage_tests` 8 providers) | **PASS (see S-1)** | `app/state.rs`, `app/update/settings.rs`, `app.rs`, `screens/providers.rs`, `screens/skip.rs`, `app/providers_tests.rs`, `app/usage_tests.rs`. |

---

## 3. Findings

### MUST-FIX (Blocks Merge)

None.

### SHOULD-FIX (Non-Blocking, Recommended Follow-Up)

| ID | Location | Finding | Failure Scenario & Suggested Fix |
|---|---|---|---|
| **S-1** | `app/crates/am-app/src/app.rs` (`App::apply_providers`), `app/crates/am-app/src/app/update/settings.rs` (`App::update_settings` `ProvEnvEdit` arm) | `apply_providers()` calls `self.sync_prov_editors()` whenever `self.prov_ui.draft.is_none()`. However, typing an incomplete/invalid line in either env editor sets `cli_env_err` / `skip_env_err` while leaving `draft` as `None` (if no other field was edited yet). Typing a `#` comment or blank line on an unmodified env map also leaves `draft` as `None`. | If a background `EngineEvent::Providers` arrives while the user is typing their first `KEY=VALUE` line (for example, startup `CheckAll` finishing across the 8 providers, or after clicking `Check all` / `Test login`), `sync_prov_editors()` silently wipes the user's in-progress text and clears the inline error. **Fix:** guard `apply_providers()` with `self.prov_ui.draft.is_none() && self.prov_ui.cli_env_err.is_none() && self.prov_ui.skip_env_err.is_none()` (and optionally check whether editor text matches formatted saved config before syncing). |
| **S-2** | `app/crates/am-engine/src/provider.rs` (1,403 lines; +444 vs HEAD), `app/crates/am-engine/src/provider_registry.rs` (1,651 lines; +692 vs HEAD) | Both files crossed the 1,000-line ceiling in `architecture.md` Section 6. Production code is under the cap (902 and 763 lines respectively); the excess is inline `#[cfg(test)]` modules (~500 and ~887 lines). | Adds to file-size debt. **Fix:** split inline tests into `provider_tests.rs` and `provider_registry_tests.rs` (matching `lead_model_tests.rs` and `limits_tests.rs`). |
| **S-3** | `app/crates/am-engine/tests/provider_wiring.rs` | `plan-m15.md` M15.3 calls for a wiring test in `provider_wiring.rs` inspecting spawned child env/args for `opencode-go`, alongside unit tests in `provider_registry.rs`. Currently `provider_wiring.rs` tests `EnvInjector` defense-in-depth (`M15.5`) through a real PTY, while `opencode-go` launch args & `OPENCODE_CONFIG_CONTENT` are unit-tested only in `provider_registry.rs`. | A regression specific to `AdapterProvider` + `session.rs` wiring for `opencode-go` (e.g., `PermissionMode::Bypass` resolved via `skip.rs` -> `OPENCODE_CONFIG_CONTENT` reaching the PTY) would rely on unit tests rather than an end-to-end PTY test. **Fix:** add one `provider_wiring.rs` test spawning an `opencode-go` agent with a shell command override and checking `OPENCODE_CONFIG_CONTENT` in the child environment. (May already be covered by Tester `AMN-4`.) |

### NIT (Minor Polish)

| ID | Location | Finding |
|---|---|---|
| **N-1** | `app/crates/am-engine/src/provider.rs` (`ClaudeProvider::launch`), `app/crates/am-engine/src/provider_registry.rs` (`AdapterProvider::build`, `CustomProvider::launch`) | `merge_provider_env` uses `allow_keys = setting.allow_api_keys \|\| ctx.agent.allow_api_keys`, whereas `LaunchSpec.env_remove` calls `env_to_remove(setting.allow_api_keys)`. Harmless in production because `session.rs::start_session_now` is the sole production caller and recomputes `sc.env_remove` with `rec.allow_api_keys \|\| self.providers.allows_api_keys(&rec.provider)`, but passing `env_to_remove(allow_keys)` keeps `LaunchSpec` self-consistent for direct callers/tests. |
| **N-2** | `app/crates/am-app/src/engine_backend.rs` (`provider_cmd` `Save` arm), `app/crates/am-app/src/engine_backend/providers.rs` (`setting_of`, `load_providers`) | If a user clears `model_args` or `skip_env` to empty on `OpenCode`/`OpenCodeGo` and clicks Save, `i.cfg` stays empty in UI memory for the current session while `setting_of` emits empty (so the engine still uses built-in defaults, and restart reloads built-in defaults into the UI). Matches `plan-m15.md` empty-means-default design and existing `command`/`skip_flag` behavior; normalizing empty fields back to defaults on Save would eliminate the temporary UI-vs-engine display drift. |
| **N-3** | `app/crates/am-app/src/model.rs` (`Provider::default_mid_turn`) vs `app/crates/am-engine/src/provider_registry.rs` (`SPECS`) | `Provider::default_mid_turn` returns `MidTurn::Interrupt` for `OpenCode` and `OpenCodeGo`, while `SPECS` in `provider_registry.rs` uses `MidTurnInput::Join`. Pre-existing for `OpenCode` and mirrored for `OpenCodeGo`; causes the Providers screen to display "Interrupt, then send" while the engine defaults to `Join`. |
| **N-4** | `app/crates/am-app/src/screens/form.rs` (`FormState::launch_preview`) | Preview strips placeholders using exact lowercase sentinel checks (`m == "provider default"`) and hardcoded `.replace(...)` patterns (`--model $models`, `-m $models`, `--model=$models`), so `-m=$models` or mixed-case `"Provider Default"` won't simplify in the preview string. Informational only; actual launches use `am_engine::provider::expand_model_template`. |

---

## 4. Not Verified (Static Review Only)

- Build, unit tests, and PTY integration tests were not executed by Reviewer (running in parallel under Tester `AMN-4`).
- Live `opencode mini` PTY turn verification of `provider_screen.rs` / `model_detect.rs` markers remains `[U]` as documented in `plan-m15.md` Section 0.4.
