# Test report M23b (Groundwork for Sleep & Handoff + Resume Spike), 2026-12-20, card AMN-121

Tester: `m23b-test`. Build dir: `D:\Koding\AgentMonitor\app\target-m23b-test` (deleted on completion).
No product or test files were modified.

## Result: PASS

All formatting, workspace & `--no-default-features` Clippy checks (`am-engine`, `am-app`), static UI-boundary / `Floor::update_runtime` / `M24-HF1` hygiene checks, `am-core` (`375 passed, 1 pre-existing ignored`), `am-engine --lib` (`381 passed`), all 12 `am-engine` integration test binaries (`157 passed` with `--test-threads=1`), repeated `AMN-68` & `AMN-69` regression runs (`57 passed`), `am-app --bins` (`569 passed`), `M23b.1a`..`M23b.3c` acceptance audits, and `M23b-S01` real-CLI spike evidence checks passed.

---

## 1. Formatting, Clippy & Static Hygiene Checks

Commands ran in `D:\Koding\AgentMonitor\app` with `C:\msys64\mingw64\bin` prepended to `PATH` and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m23b-test`:

| Check | Command / Inspection | Verdict | Notes |
|---|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **PASS** | Exited 0 |
| Workspace Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| Engine `--no-default-features` Clippy | `cargo clippy -p am-engine --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| App `--no-default-features` Clippy | `cargo clippy -p am-app --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| `screens/*.rs` UI boundary (`M23b.2e`) | `Select-String` across `screens/tabs.rs`, `floor.rs`, `fleet.rs`, `floor_win.rs`, `detail.rs`, `popout.rs` (plus `crates/am-app/src/screens/*.rs` scan) | **PASS** | Zero `am_core` or `am_engine` imports in all M23b-touched `screens/*.rs` (`tabs.rs`, `floor.rs`, `fleet.rs`, `floor_win.rs`, `detail.rs`, `popout.rs`; pre-existing legacy imports remain only in untouched `about.rs`, `automations.rs`, `connections.rs`, `providers.rs`, `skills.rs`) |
| `Floor::update_runtime` untouched | `git diff -- crates/am-engine/src/runtime.rs` | **PASS** | Empty diff; `Floor::update_runtime` completely untouched |
| `M24-HF1` hygiene | `Select-String` for `Command::new` in `lifecycle.rs` & `stop.rs` + across `crates/*/src/*.rs`; `explorer.exe` PIDs & `%TEMP%\.agentmonitor` checks | **PASS** | Zero `Command::new` calls added in M23b; `explorer.exe` PID (`50788`) unchanged before/after `am-app --bins`; `%TEMP%\.agentmonitor` absent (`False`) before and after all suites |

---

## 2. Automated Workspace Test Suites

Environment: `%TEMP%\.agentmonitor` checked absent (`False`) before tests, after each stage, and after all suites; `explorer.exe` PID (`50788`) unchanged before and after `am-app --bins`.

| Suite | Command | Verdict | Exact Counts |
|---|---|---|---|
| `am-core` | `cargo test -p am-core` | **PASS** | **375 passed, 0 failed, 1 pre-existing ignored** (`lib`: 333, `activity_m12`: 2 + 1 ignored `speed_four_full_files_open_and_search`, `assist_m11`: 8, `core_contract`: 22, `meeting_m10`: 9, `smoke`: 1) |
| `am-engine` unit | `cargo test -p am-engine --lib -- --test-threads=1` | **PASS** | **381 passed, 0 failed, 0 ignored** (43.82 s) |
| `am-engine` integration (12 binaries) | `cargo test -p am-engine --test stop_flow --test floors --test error_codes --test error_codes_all --test engine_flow --test engine_extra --test assist_flow --test assist_updates_flow --test assist_intake_flow --test cancel_flow --test queue_flow --test resume_flow -- --test-threads=1` | **PASS** | **157 passed, 0 failed, 0 ignored** (`assist_flow`: 17, `assist_intake_flow`: 8, `assist_updates_flow`: 19, `cancel_flow`: 29, `engine_extra`: 23, `engine_flow`: 15, `error_codes`: 1, `error_codes_all`: 4, `floors`: 14, `queue_flow`: 8, `resume_flow`: 15, `stop_flow`: 4) |
| Repeated `AMN-68` & `AMN-69` (`M23b.1c`) | `cargo test -p am-engine --lib teardown::tests -- --test-threads=1`; `cargo test -p am-engine --test engine_flow --test assist_flow --test assist_updates_flow -- --test-threads=1` | **PASS** | **57 passed, 0 failed, 0 ignored** (`teardown::tests`: 6 [375 filtered out], `assist_flow`: 17, `assist_updates_flow`: 19, `engine_flow`: 15) |
| `am-app` unit/UI | `cargo test -p am-app --bins` | **PASS** | **569 passed, 0 failed, 0 ignored** (21.94 s) |

**Unique total across workspace suites:** **1,482 passed, 0 failed, 1 pre-existing ignored** (plus **57/57** passing in the repeated `AMN-68` / `AMN-69` regression pass).

---

## 3. Acceptance Criteria Matrix (`plan-m23b-d.md` §7.1 `M23b.1a`..`M23b.3c`)

| Code | Criterion | Verdict | Verified Evidence |
|---|---|---|---|
| **M23b.1a** | Stopping any ordinary agent (`Archive`, `Restart`, `StartFresh`, `edit_agent` restart, `BreakerStop`, `Clear` restart) returns from `Floor::handle` / `Floor::tick` in `< 200 ms` even when child exit takes `> 1 s` (`PendingStops` off-thread kill + cross-tick polling) | **PASS** | `stop::tests::slow_exit_is_non_blocking_guards_concurrent_ops_and_defers_restart` (`1100 ms` held exit, `RestartAgent` & `tick` `< 200 ms`); `stop_flow::ordinary_stops_are_non_blocking_and_restart_and_remove_complete_cleanly`; migrated callers verified in `floor.rs`, `agent_memory.rs`, `clear.rs`, `breaker.rs`, `session.rs` |
| **M23b.1b** | While `stopping`, concurrent `start_session`, `can_deliver`, `clear_agent`, and `cancel_turn` never race dying process; `AfterStop::StartSession` waits for exit (or `stop_exit_timeout`); `Floor::close` drains pending stops within bounded time | **PASS** | `stop::tests::{slow_exit_is_non_blocking_guards_concurrent_ops_and_defers_restart, stop_exit_timeout_emits_fault_and_continues, archive_then_remove_while_stopping_waits_for_exit_before_deleting_dir, close_drains_pending_stops_without_starting_deferred_session}`; `stop_flow::floor_close_drains_stops_and_releases_lock_promptly` |
| **M23b.1c** | `AMN-68` temp teardowns and `AMN-69` meeting assistant delivery recovery pass all existing tests with zero regressions | **PASS** | `teardown::tests` (6/6), `engine_flow` (15/15), `assist_flow` (17/17), and `assist_updates_flow` (19/19) passed in both the full integration pass and the dedicated repeat pass (`teardown.rs` and `assist.rs` left free of `PendingStops` interference) |
| **M23b.2a** | `AgentRecord` persists `sleeping`, `sleepAt`, `handedOffTo`, `handedOffAt`, `handedOffFrom` with `#[serde(default)]`; legacy v0.2.0 `registry.json` files load identically | **PASS** | `am-core::registry::tests::legacy_v020_registry_loads_and_sleep_and_handoff_helpers_persist_atomically` + `Registry::{set_sleeping, set_handed_off}` rollback/atomic save inspection |
| **M23b.2b** | `am-core/src/lifecycle.rs` provides shared `StopReason` & `should_auto_start`; `Floor::start_all`, `Engine::activate`, `Engine::start_floor` (M24b), and `limits::retry_refused_starts` skip `archived`, `sleeping`, `handedOffTo`, and `BreakerStop` | **PASS** | `am-core::lifecycle::tests` (3/3), `stop_flow::{should_auto_start_skips_archived_sleeping_handed_off_and_breaker_stop_and_reports_fleet, limit_refusal_reports_limit_refused_and_retries_only_eligible_agents}`, `floors::activate_and_start_floor_honor_should_auto_start` |
| **M23b.2c** | `Floor::tick()` always runs on open background floors even when `sessions_booted == false` (missions, webhooks, outboxes, inboxes continue working) | **PASS** | `floors::background_floor_ticks_continuously_before_sessions_boot` (outbox routed, mission fired, queued in `queue.json` with 0 spawned terminals while `sessions_booted == false`) |
| **M23b.2d** | `AgentView`, `fleet.json`, and `am-app` expose `StopReason` and `stopping`; intentional stop reasons never increment tab `failed` counts | **PASS** | `am-core::fleet::tests` (2/2), `stop_flow` (`AgentView.stop_reason` & `FleetSnapshot`), `am-app::engine_backend::map::tests::maps_all_stop_reasons_and_stopping_flag`, `am-app::screens::tabs::tests::m23b_tab_failure_count_ignores_intentional_stops_and_counts_real_failures`, `am-app::screens::floor::tests::m23b_stopping_pill_helpers_override_state_pause_and_health_consistently` |
| **M23b.2e** | Zero `am_core`/`am_engine` imports in `am-app/src/screens/*` | **PASS** | Verified zero `am_core`/`am_engine` imports in all M23b UI screen files (`tabs.rs`, `floor.rs`, `fleet.rs`, `floor_win.rs`, `detail.rs`, `popout.rs`); workspace & `--no-default-features` Clippy passed |
| **M23b.3a** | `app/docs/spike-resume.md` records real-CLI resume-by-session-id probes per provider (two agents in one folder proving zero bleed; never "continue last") | **PASS** | Verified in `docs/spike-resume.md` & `docs/research-subscriptions.md` §8: two-agent same-folder isolation `[V]` for `claude` (`--resume <uuid>`), `agy` (`--conversation <uuid>`), `opencode`/`opencode-go` (`-s <ses_id>`), `codex exec` (`exec resume <uuid>`); `gemini` login-blocked `[U]`; `cursor-agent` not installed `[U]` |
| **M23b.3b** | `app/docs/spike-resume.md` records Claude resume at ~2m, 30m+, and large conversation + `"Resume from summary"` check AND exact Claude `Stop` hook JSON payload for `background_tasks` / `session_crons` | **PASS** | Verified in `docs/spike-resume.md` §§2.2–2.4: live 2.5m (`154 s`) multi-turn resume (`48,711` read / `173` created, 99.6% hit); 3–18.3 hr large-context (`102k`–`280k`) `ephemeral_1h_input_tokens` expiry from local `lead` telemetry (`claude.exe` `"Resume from summary"` / `"Resume full session as-is"` strings `[V]`, live 30–60m boundary & ConPTY threshold `[U]`); live `Stop` hook `background_tasks` & `session_crons` JSON arrays documented |
| **M23b.3c** | `Provider::supports_session_resume()` is `true` ONLY for providers passing `M23b-S01` | **PASS** | `provider_registry::tests::supports_session_resume_is_true_only_for_claude_per_spike_m23b_s01` (`claude` = `true`; `antigravity`/`opencode`/`opencode-go` kept `false` until `-c` is replaced by explicit ID capture/launch in M23c; `codex`/`gemini`/`cursor`/`custom` = `false`) and `am-app::engine_backend::providers::tests::model_cancel_defaults_match_engine_provider_registry` |

---

## 4. Cleanup & Hygiene

- `D:\Koding\AgentMonitor\app\target-m23b-test`: deleted on completion.
- `%TEMP%\.agentmonitor`: absent (`False`) before and after all suites.
- `explorer.exe` PID (`50788`): unchanged before and after `am-app --bins`.
- Working tree: zero product or test edits, zero commits.
