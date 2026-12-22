# Milestone 23b Code Review — Groundwork for Sleep & Handoff

**Verdict: MERGE-READY** — Zero blocking must-fix findings; 5 minor non-blocking should-fix items (`S1`–`S5`) noted for M23c or a follow-up cleanup.

- **Card:** `AMN-122` (`M23b-R01`)
- **Reviewer:** `m23b-review` (read-only code review)
- **Date:** 2026-12-20
- **Reviewed against:** `app/docs/plan-m23b-d.md` (§1, §2, §6.1, §7.1 `M23b.1a`–`M23b.3c`), `app/docs/spike-resume.md`, `app/docs/research-subscriptions.md` §8, `app/docs/architecture.md`, `AMN-68`/`AMN-69` non-regression, and M24-HF1 / M24-HF2 / M24b invariants.
- **Scope inspected:** All M23b created and modified files across `am-core` (`lifecycle.rs`, `registry.rs`, `fleet.rs`, `eventlog.rs`, `errcode.rs`, `lib.rs`), `am-engine` (`stop.rs`, `floor.rs`, `floor/agent_memory.rs`, `session.rs`, `queue.rs`, `cancel.rs`, `clear.rs`, `breaker.rs`, `limits.rs`, `fleet.rs`, `api.rs`, `provider.rs`, `provider_registry.rs`, `activity.rs`, `teardown.rs`, `assist.rs`, `runtime.rs`, `engine.rs`, `agent_requests.rs`, `tests/stop_flow.rs`, `tests/floors.rs`), `am-app` (`model.rs`, `model/providers.rs`, `engine_backend/map.rs`, `engine_backend/providers.rs`, `fake.rs`, `fake/backend.rs`, `fake/seed.rs`, `fake/sim_more.rs`, `ui.rs`, `screens/{tabs,floor,floor_win,detail,popout,fleet}.rs`), and `docs` (`spike-resume.md`, `research-subscriptions.md`).

---

## Summary

M23b delivers a clean, well-isolated foundation for M23c (Sleep & Wake) and M23d (Job Handoff):

1. **Unified lifecycle model (`am-core/src/lifecycle.rs`, `registry.rs`, `fleet.rs`, `eventlog.rs`, `errcode.rs`):** `StopReason` (8 kebab-case variants), `is_intentional()`, `is_failure()`, `should_auto_start()`, and `derive_stop_reason()` implement the exact priority order and predicates in `plan-m23b-d.md` §2.3. `AgentRecord` persists `sleeping`, `sleepAt`, `handedOffTo`, `handedOffAt`, and `handedOffFrom` with `#[serde(default, skip_serializing_if = ...)]` and atomic `set_sleeping`/`set_handed_off` helpers (with rollback on save failure) that preserve full v0.2.0 `registry.json` compatibility. `FleetAgent` adds `stopReason`, `sleepAt`, `handedOffTo`, and `"sleeping"` / `"handed-off"` states. Registered error code `stop.exit_timeout` (`Warn`) is emitted in `stop.rs` and covered by a unit test.
2. **Non-blocking ordinary stops (`am-engine/src/stop.rs`):** All ordinary synchronous `stop_session` callers (`ArchiveAgent`, `RemoveAgent`, `RestartAgent`, `StartFreshAgent`, `edit_agent`, `BreakerLevel::Stop`, `clear.rs` restart-clear, `poll_brief_tests`, `Floor::close`) now use `stop_session_async` backed by `PendingStops` and cross-tick `stop_tick()` polling, keeping engine commands and ticks non-blocking (`< 200 ms` even with slow-exiting children). Concurrent `start_session`, `can_deliver`, `try_deliver`, `clear_agent`, `advance_clear`, `cancel_turn`, and `retry_refused_starts` all guard `self.stops.is_stopping(id)`. `Floor::close` drains pending stops in parallel within bounded `stop_exit_timeout + 1 s` without launching deferred `StartSession` jobs while still completing `FinalizeRemove` jobs.
3. **Always-ticking floors & `AMN-68`/`AMN-69` cleanliness:** `Floor::started` was renamed to `Floor::sessions_booted`, removing the early return in `Floor::tick()`. Verified that ticking with `sessions_booted == false` produces no phantom exits (`update_runtime` and `read_telemetry` guard on `rt.session.is_some()`), no breaker trips, and no premature spawns (`start_all`, `activate`, `start_floor`, and `retry_refused_starts` all honor `should_auto_start`), while outbox routing, inbox reconciliation, and scheduled missions run normally. `Floor::update_runtime` (`runtime.rs`), `teardown.rs` (`AMN-68`), and `assist.rs`/`assist_updates.rs` (`AMN-69`) remain completely untouched by M23b, and `RestartAgent`/`StartFreshAgent` preserve `assist_owns_agent` routing (`AMN-69` S19).
4. **Real-CLI resume spike (`M23b-S01`) & provider capability gating:** `app/docs/spike-resume.md` and `research-subscriptions.md` §8 document two-agent same-folder isolation tests (strictly enforcing `G1` — never `-c`/`--continue`/`--last`), Claude 2.5 min & historical 4–18 hr prompt-cache telemetry, binary confirmation of `"Resume from summary"` (honestly marking the live ConPTY threshold `[U]`), and raw Claude `Stop` hook JSON payloads for `background_tasks` and `session_crons`. `Provider::supports_session_resume()` and `Capabilities`/`ProviderInfo::resume_by_id` are `true` strictly for `claude` until `antigravity` (`--conversation <uuid>`) and `opencode`/`opencode-go` (`-s <id>`) replace `-c` in M23c.
5. **Frontend plumbing & hygiene (`am-app`):** `model.rs`, `model/providers.rs`, `engine_backend/map.rs`, `engine_backend/providers.rs` (including a drift test against `ProviderRegistry::infos()`), and `fake*` mirror `StopReason`, `stopping`, and `resume_by_id`. `screens/tabs.rs::is_tab_failure` ensures intentional stop reasons never increment tab `failed` counts while preserving M24-HF2 tab flag removal and M24b per-tab menus. `"stopping…"` renders consistently across `floor.rs`, `floor_win.rs`, `detail.rs`, `popout.rs`, `fleet.rs`, and `ui.rs`, with zero `am_core`/`am_engine` imports in all M23b-touched `screens/*.rs`. `cargo fmt --all -- --check` exited `0`, zero unguarded `Command::new` calls were added (M24-HF1 intact), and `%TEMP%\.agentmonitor` is absent.

---

## Acceptance Criteria Checklist (`plan-m23b-d.md` §7.1)

| Code | Criterion | Verdict | Notes |
|---|---|---|---|
| **M23b.1a** | Non-blocking ordinary stops (`< 200 ms` handle/tick even when child takes `> 1 s`) | **PASS** | `am-engine/src/stop.rs` (`PendingStops`, `stop_session_async`, `stop_tick`); all ordinary callers migrated; verified in `stop.rs` unit test (1.1 s held exit, `< 200 ms` handle/tick) & `tests/stop_flow.rs`. |
| **M23b.1b** | Concurrent guards while stopping; `AfterStop::StartSession` waits for exit/timeout; bounded `Floor::close` drain | **PASS** | `start_session`, `can_deliver`, `try_deliver`, `clear_agent`, `advance_clear`, `cancel_turn`, and `retry_refused_starts` guard `is_stopping(id)`; `stop.exit_timeout` fault tested; `drain_stops_on_close` drops `StartSession` and completes `FinalizeRemove` within `stop_exit_timeout + 1 s`. |
| **M23b.1c** | `AMN-68` temp teardowns & `AMN-69` meeting assistant delivery recovery clean | **PASS** | `teardown.rs`, `assist.rs`, `assist_updates.rs`, and `runtime.rs` untouched by M23b; `Teardowns` and `PendingStops` cleanly separated; `assist_owns_agent` routing in `RestartAgent`/`StartFreshAgent` preserved. |
| **M23b.2a** | Persisted `sleeping`/`sleepAt`/`handedOff*` fields with `#[serde(default)]` & v0.2.0 backward compat | **PASS** | `am-core/src/registry.rs` (`set_sleeping`, `set_handed_off` atomic with rollback on save error; legacy v0.2.0 test included). |
| **M23b.2b** | Shared `StopReason` & `should_auto_start` honored by `start_all`, `activate`, `start_floor`, `retry_refused_starts` | **PASS** | `am-core/src/lifecycle.rs` wired into `Floor::start_all` (used by `Engine::activate` & M24b `Engine::start_floor`) and `limits::retry_refused_starts`; tested in `lifecycle.rs`, `stop_flow.rs`, and `floors.rs`. |
| **M23b.2c** | `Floor::tick()` always runs on open background floors (`sessions_booted == false`) | **PASS** | Early return removed from `Floor::tick()`; zero phantom exits/spawns/breaker trips verified by inspection and `floors.rs::background_floor_ticks_continuously_before_sessions_boot`. |
| **M23b.2d** | `AgentView`, `fleet.json`, and `am-app` expose `StopReason`/`stopping`; intentional stops never count as tab failures | **PASS** | `api.rs`, `fleet.rs`, `model.rs`, `engine_backend/map.rs`, `tabs.rs::is_tab_failure`, and consistent `"stopping…"` pill in `ui.rs`, `floor.rs`, `floor_win.rs`, `detail.rs`, `popout.rs`, `fleet.rs`. |
| **M23b.2e** | Zero `am_core`/`am_engine` imports in `am-app/src/screens/*` | **PASS** | Static audit confirmed zero `am_core`/`am_engine` imports in all M23b-touched screens (`tabs`, `floor`, `floor_win`, `detail`, `popout`, `fleet`). |
| **M23b.3a** | `spike-resume.md` documents real-CLI two-agent same-folder isolation per provider (never `-c`/`--last`) | **PASS** | Live isolation probes recorded for `claude`, `agy`, `opencode`/`opencode-go`, `codex` (exec), plus `[U]` status for `gemini` (login deprecated) and `cursor` (not installed). |
| **M23b.3b** | `spike-resume.md` documents Claude resume telemetry, `"Resume from summary"` check, and `Stop` hook JSON | **PASS** | 2.5 min live probe (99.6% cache hit), historical 4–18 hr `lead` telemetry (1h TTL rewrite), binary `"Resume from summary"` strings (`[U]` live threshold noted honestly), and raw `background_tasks`/`session_crons` `Stop` hook JSON. |
| **M23b.3c** | `Provider::supports_session_resume()` `true` only for providers passing `M23b-S01` | **PASS** | `true` for `claude` only; adapter providers stay `false` until `-c` is replaced by verified ID flags; verified in `provider_registry.rs` & `am-app/src/engine_backend/providers.rs`. |

---

## Must-Fix Findings (Blocking)

None.

---

## Should-Fix Findings (Non-Blocking)

- **`S1` (`crates/am-engine/src/floor/agent_memory.rs::edit_agent`):** The post-edit restart condition checks `self.rts.get(id).is_some_and(|r| r.alive()) || self.stops.is_stopping(id)`. If an agent is mid-stop from a non-restart stop (`BreakerLevel::Stop`, or `sleep_agent` in M23c) with `AfterStop::None`, editing a launch-affecting field (`provider`/`model`/`cwd`/`command`/`permission_mode`) during the exit window replaces `AfterStop::None` with `AfterStop::StartSession` and restarts an intentionally stopped agent. Change `self.stops.is_stopping(id)` to `self.stops.has_start_session(id)` so edits only preserve/update an already-requested restart.
- **`S2` (`crates/am-engine/src/floor.rs::handle` `RestoreAgent`, `crates/am-engine/src/stop.rs::PendingStops`):** Between `RemoveAgent(id)` (on an archived agent still exiting) and `FinalizeRemove`, the agent record stays in `registry.json` as archived. A rapid `RestoreAgent(id)` during that exit window restores `archived = false` and overwrites `AfterStop::FinalizeRemove` with `AfterStop::StartSession`, silently aborting the confirmed permanent removal. Add `PendingStops::has_finalize_remove(id)` and refuse `RestoreAgent` (and duplicate `RemoveAgent`) while `FinalizeRemove` is pending.
- **`S3` (`crates/am-engine/src/stop.rs::stop_session_async`):** Replacing `job.after` unconditionally when a second command arrives while stopping can drop `forget_session: true` (or `clear_session_missing: true`) from a pending `StartFreshAgent` or restart-clear `finish_clear` if `edit_agent` (without `moved`) or `ArchiveAgent` arrives during the exit window. Preserve `forget_session` when merging `AfterStop::StartSession` transitions (or call `forget_session` up front before stopping).
- **`S4` (`crates/am-engine/src/agent_requests.rs::run_agent_request` `AgentAction::Start`):** If the orchestrator drops `"action": "start"` for a worker that is currently `stopping`, `alive` is `false`, `start_session` returns silently because of `is_stopping(id)`, and the request moves to `.done/` with `"started <id>"` even though no session started (when `AfterStop::None`). Guard `if self.stops.is_stopping(&id)` in `AgentAction::Start` (either refuse with a retry hint or chain `AfterStop::StartSession` when not `FinalizeRemove`).
- **`S5` (`crates/am-app/src/engine_backend/providers.rs::provider_facts` & `crates/am-engine/src/assist.rs::assist_refresh`):** Two minor follow-ups for M23c:
  1. `provider_facts(Provider::ClaudeCode)` still displays static `"Resume session": y("-c")` in the Providers screen capability table even though Claude resumes via `--resume <uuid>` (`resume_by_id: true`); update that label to `"--resume <id>"`.
  2. `assist.rs::assist_refresh` (`assist.rs:963`) is the sole remaining caller of synchronous `Floor::stop_session` (rightly left untouched in M23b to keep `AMN-69` clean); keep in mind for future async cleanup if Realtime meeting refresh latency ever becomes noticeable.

---

## Hygiene & Static Audit

- **`cargo fmt --all -- --check`:** Exit `0` (clean).
- **M24-HF1 console & Explorer hygiene:** Zero new `Command::new` calls introduced in M23b; `%TEMP%\.agentmonitor` verified absent (`False`).
- **Crate & UI boundaries (`architecture.md`):** Zero `am_core`/`am_engine` imports in all M23b-touched `am-app/src/screens/*.rs`; `Floor::update_runtime` untouched; no bloat added to `floor.rs` beyond minimal 1-line wiring and `sessions_booted`/`stop_reason` plumbing.
- **Test quality:** All new tests (`am-core/src/lifecycle.rs`, `am-core/src/registry.rs`, `am-core/src/fleet.rs`, `am-core/src/eventlog.rs`, `am-engine/src/stop.rs`, `am-engine/src/provider_registry.rs`, `am-engine/tests/stop_flow.rs`, `am-engine/tests/floors.rs`, `am-app/src/engine_backend/map.rs`, `am-app/src/engine_backend/providers.rs`, `am-app/src/screens/tabs.rs`, `am-app/src/screens/floor.rs`) contain genuine, non-vacuous assertions covering the exact M23b contracts.
