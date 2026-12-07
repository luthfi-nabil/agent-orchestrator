# Frontend Developer Progress — 2026-11-20

Card: `AMN-3` (Milestone 15 Frontend: `M15-F01` through `M15-F05`)
Spec: `D:\Koding\AgentMonitor\app\docs\plan-m15.md`

## Completed

### M15-F01 — Provider model & defaults (`model.rs`, `model/providers.rs`)
- Added `Provider::OpenCodeGo` after `Provider::OpenCode` and updated `Provider::ALL` to 8 entries.
- `Provider::id()` = `"opencode-go"`, `name()` = `"OpenCode Go"`, `default_command()` = `"opencode"`, `default_login_command()` = `"opencode auth list"`.
- `Provider::from_id()` handles `"opencode-go" | "opencode_go" | "opencode go"` before the `contains` fallback.
- `Provider::default_flag()` returns `""` for `OpenCode` and `OpenCodeGo` (all other providers untouched).
- Added `Provider::default_model_args()` (`"mini --model $models"` for `OpenCode`/`OpenCodeGo`, `""` for others) and `Provider::default_skip_env()` (`OPENCODE_CONFIG_CONTENT={"permission":"allow"}` raw JSON for `OpenCode`/`OpenCodeGo`, empty for others).
- Added `model_args`, `cli_env`, `skip_env` to `ProviderConfig` and `ProviderConfig::defaults()`.
- Re-exported `am_core::{parse_env_lines, format_env_lines}` from `model/providers.rs`.

### M15-F02 — Engine backend mapping & live model filtering (`engine_backend/providers.rs`, `engine_backend.rs`)
- Updated `check_provider_refresh()` and `provider_facts()` to handle `Provider::OpenCodeGo` alongside `Provider::OpenCode`.
- Mapped `model_args`, `cli_env`, and `skip_env` in `load_providers()` and `setting_of()` (diffing against defaults for `model_args` and `skip_env`, direct clone for `cli_env`, keeping non-OpenCode defaults serialized as `None`).
- Updated `EngineBackend::apply_check()` to filter `r.live_models` through `am_core::models::filter_opencode_models(p.cfg.provider.id(), live)` for `Provider::OpenCode | Provider::OpenCodeGo`.

### M15-F03 — App state & editor sync (`app/state.rs`, `app/update/settings.rs`, `app.rs`)
- Added `ProvField::ModelArgs`, `ProvEnvKind { Cli, Skip }`, `Message::ProvEnvEdit(ProvEnvKind, text_editor::Action)`, and `cli_env_editor` / `skip_env_editor` / `cli_env_err` / `skip_env_err` on `ProvUi`.
- Added `App::sync_prov_editors()` and called it on init (`App::new`), `ProvSelect`, `ProvDiscard`, `ProvReset`, `ProvSave`, and `EngineEvent::Providers` (`apply_providers` when `draft.is_none()`).
- Wired `ProvEnvEdit` to parse via `parse_env_lines`, updating draft on `Ok` and storing inline error on `Err`; guarded `ProvSave` against saving when either env error is present.

### M15-F04 — Providers & Skip UI (`screens/providers.rs`, `screens/skip.rs`, `screens/form.rs`)
- Added **Skip-permission environment** (`text_editor`), **Model arguments** (`text_input` with `$models`/`$model` hint), and **CLI environment variables** (`text_editor` with `KEY=VALUE` and API-key guardrail hint) to `screens/providers.rs`, with inline `t.danger` error display and Save disabled on parse error.
- Updated `screens/skip.rs::flag_text()` to surface `skip_env` (e.g. `OPENCODE_CONFIG_CONTENT={"permission":"allow"}`) when `skip_flag` and `default_flag()` are empty, feeding both the Providers skip intro and agent-row `⚠` badge tooltip.
- Updated `screens/form.rs::launch_preview()` so providers using `model_args` / `skip_env` preview cleanly without altering other providers.

### M15-F05 — Demo backend & tests (`fake.rs`, `fake/seed.rs`, `fake/backend.rs`, `engine_backend/tests.rs`, `fake/tests.rs`, `screens/skip.rs`, `app/providers_tests.rs`)
- Added `Provider::OpenCodeGo` to `fake.rs` limits seed (`NotApplicable`), `fake/seed.rs::demo_providers()` (filtered `opencode-go/*` vs non-`opencode-go/*` models), and `fake/backend.rs::refresh_models()`.
- Updated `engine_backend/tests.rs` and `fake/tests.rs` for 8 providers, `from_id` alias precedence, split OpenCode/OpenCode Go live lists, and `app.json` persistence/default omission.
- Added `app/providers_tests.rs` and `screens/skip.rs` tests for `OpenCodeGo` pickers, `cliEnv`/`skipEnv`/`modelArgs` Save/Discard/Reset, invalid `KEY=VALUE` blocking Save, and `skip_env` tooltip display.

## Verification
- Ran `cargo test -p am-app -- --test-threads=1` with `CARGO_TARGET_DIR=D:/Koding/AgentMonitor/app/target-m15-fe` (GNU toolchain): **368 passed, 0 failed, 0 ignored**.
- Verified no `am_engine` imports in `am-app/src/screens/*.rs` (only pre-existing `am_engine::version` in `screens/about.rs`).
- Deleted `D:\Koding\AgentMonitor\app\target-m15-fe` after testing.


---

# Frontend Developer Progress — 2026-11-20 (AMN-12)

Card: `AMN-12` (Milestones M14.2, M14.4, M16, M17 Frontend)
Spec: `D:\Koding\AgentMonitor\app\docs\plan-m14-m16-m17.md`

## Completed (finish & test fixes)
- **Composer prompt history cursor placement (`crates/am-app/src/composer.rs`)**: Added `Draft::set_text_at_end()` using `text_editor::Action::Move(text_editor::Motion::DocumentEnd)` in `history_prev`, `history_next`, and `history_pick` so recalled prompts and restored drafts place the cursor at the end of the text rather than `(0, 0)`. This fixes `app::update::composer::tests::prompt_history_loads_steps_stashes_edits_and_isolates_per_agent` where appending `" edited"` after `HistoryPrev` previously inserted at index 0.
- **Fake backend non-blocking failed queue test (`crates/am-app/src/fake/tests.rs`)**: In `nonblocking_failed_queue_delivers_subsequent_items_and_preserves_user_pause`, cancelled `ui-dev`'s seeded queued item `"u1"` before queuing `"fail me"` and `"succeed after"`, so the 40-tick `run(&mut b, 40)` processes `"fail me"` (`QueueState::Failed`) and `"succeed after"` without waiting 300 ticks for `"u1"`'s simulated active turn.

## Verification
- Targeted check: `cargo test -p am-app -- prompt_history_loads_steps_stashes_edits_and_isolates_per_agent nonblocking_failed_queue_delivers_subsequent_items_and_preserves_user_pause` (GNU toolchain, `CARGO_TARGET_DIR=D:/Koding/AgentMonitor/app/target-m14-fe`) -> **2 passed, 0 failed**.
- Full `am-app` suite: `cargo test -p am-app --quiet -- --test-threads=1` -> **380 passed, 0 failed, 0 ignored**.
- Deleted `D:\Koding\AgentMonitor\app\target-m14-fe` after testing.
