# Test report M23c (Agent Sleep & Wake), 2026-12-20, card AMN-125

Tester: `m23c-test`. Build dir: `D:\Koding\AgentMonitor\app\target-m23c-test` (deleted on completion).
No product or test source files were modified.

## Result: PASS

All formatting, workspace & `--no-default-features` Clippy checks (`am-engine`, `am-app`), static UI-boundary / `Floor::update_runtime` / `M24-HF1` hygiene checks, `review-m23b.md` `S1`–`S5` checks, `am-core` (`379 passed, 1 pre-existing ignored`), `am-engine --lib` (`387 passed`), all 18 `am-engine` integration test suites (`226 passed` on re-run after 1 test-rig timing flake at `sleep_flow.rs:1353`), `am-app --bins` (`578 passed`), isolated real-CLI Claude Code (`claude-haiku-5-5`) sleep/wake/failed-wake checks (`M23c.4b`), and `AM_DEMO=1` launch smoke check passed.

---

## 1. Formatting, Clippy & Static Hygiene Checks

Commands ran in `D:\Koding\AgentMonitor\app` with `C:\msys64\mingw64\bin` prepended to `PATH` and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m23c-test`:

| Check | Command / Inspection | Verdict | Notes |
|---|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **PASS** | Exited 0 |
| Workspace Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| Engine `--no-default-features` Clippy | `cargo clippy -p am-engine --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| App `--no-default-features` Clippy | `cargo clippy -p am-app --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| `screens/*.rs` UI boundary (`M23c.5a–e`) | `Select-String` & `git diff` across `crates/am-app/src/screens/*.rs` | **PASS** | Zero `am_core` or `am_engine` imports in all M23c-touched `screens/*.rs` (`board.rs`, `chat.rs`, `composer.rs`, `detail.rs`, `fleet.rs`, `floor.rs`, `floor_win.rs` [comment only], `guard_m5.rs`, `guardrails.rs`, `mod.rs`, `plan.rs`, `popout.rs`, `queue.rs`, `skip.rs`, `tabs.rs`); pre-existing legacy imports remain only in untouched `about.rs`, `automations.rs`, `connections.rs`, `providers.rs`, `skills.rs` |
| `Floor::update_runtime` clean | `git diff -- crates/am-engine/src/runtime.rs` | **PASS** | `Floor::update_runtime` (line 621) completely untouched; only `Runtime.bg_work` hook/turn state tracking and one-line `self.sleep_observe_outcome(id, &out)` inside `finish_turn_effects` added |
| `M24-HF1` hygiene | `Select-String` for `Command::new` across `crates/*/src/**` & `git diff`; `explorer.exe` PIDs & `%TEMP%\.agentmonitor` checks | **PASS** | Zero unguarded `Command::new` calls added in M23c (`sleep.rs`, `stop.rs`, `lifecycle.rs`); `explorer.exe` PID (`50788`) unchanged before tests, after automated suites, and after `AM_DEMO=1` smoke check; `%TEMP%\.agentmonitor` absent (`False`) before and after all runs |

---

## 2. `review-m23b.md` S1–S5 Verification

| Item | Location | Verdict | Evidence |
|---|---|---|---|
| **S1** | `crates/am-engine/src/floor/agent_memory.rs:28`, `stop.rs` | **PASS** | `edit_agent` checks `self.stops.has_start_session(id)` instead of `is_stopping(id)` so non-restart stops (`BreakerLevel::Stop`, `sleep_agent`) are not turned into restarts; verified by `stop::tests::s1_edit_agent_during_non_restart_stop_does_not_restart` |
| **S2** | `crates/am-engine/src/stop.rs:76`, `floor.rs` | **PASS** | Added `PendingStops::has_finalize_remove` guarding `RestoreAgent` and duplicate `RemoveAgent`; verified by `stop::tests::s2_restore_and_duplicate_remove_refused_while_finalize_remove_pending` |
| **S3** | `crates/am-engine/src/stop.rs:110, 240, 319` | **PASS** | `merge_after_stop` merges consecutive `AfterStop` transitions preserving `forget_session`, `clear_session_missing`, and `FinalizeRemove`; verified by `stop::tests::s3_edit_during_start_fresh_preserves_forget_and_clear_session_missing` |
| **S4** | `crates/am-engine/src/agent_requests.rs:142-153` | **PASS** | `AgentAction::Start` guards `stops.is_stopping` / `has_finalize_remove` and routes sleeping targets via `wake_agent_for_request`; verified by `agent_requests::tests::s4_start_request_while_stopping_fails_instead_of_marking_done_and_wakes_sleeping` |
| **S5** | `crates/am-app/src/engine_backend/providers.rs:87`, `fake/seed.rs`; `crates/am-engine/src/assist.rs:963` | **PASS** | Item 1 fixed: `Provider::ClaudeCode` `"Resume session"` fact updated from `"-c"` to `"--resume <id>"` (`engine_backend::providers::tests` & `sleep_tests::s5_claude_resume_session_label_is_resume_id_in_fake_and_engine_providers`). Item 2 (`assist.rs:963` synchronous `stop_session` in `assist_refresh`) remains noted as a future non-blocking follow-up outside M23c scope |

---

## 3. Automated Workspace Test Suites

Environment: `%TEMP%\.agentmonitor` verified absent (`False`) before and after all suites; `explorer.exe` PID (`50788`) unchanged before and after all suites.

| Suite | Command | Verdict | Exact Counts |
|---|---|---|---|
| `am-core` | `cargo test -p am-core` | **PASS** | **379 passed, 0 failed, 1 pre-existing ignored** (`lib`: 337, `activity_m12`: 2 + 1 ignored `speed_four_full_files_open_and_search`, `assist_m11`: 8, `core_contract`: 22, `meeting_m10`: 9, `smoke`: 1) |
| `am-engine` unit | `cargo test -p am-engine --lib -- --test-threads=1` | **PASS** | **387 passed, 0 failed, 0 ignored** (45.75 s) |
| `am-engine` integration (`sleep_flow`) | `cargo test -p am-engine --test sleep_flow -- --test-threads=1` | **PASS (re-run)** | Initial run: **8 passed, 1 failed** (`failed_wake_surfaces_reason_and_never_retries_in_loop` at `sleep_flow.rs:1353` — timing race, see note below). Standalone re-run: **1 passed, 0 failed** (2.75 s). Full suite re-run: **9 passed, 0 failed** (56.53 s) |
| `am-engine` integration (17 other suites) | `cargo test -p am-engine --test <suite> -- --test-threads=1` | **PASS** | **217 passed, 0 failed, 0 ignored**: `stop_flow` (4), `floors` (15), `error_codes` (1), `error_codes_all` (4), `engine_flow` (15), `engine_extra` (23), `queue_flow` (8), `composer_flow` (11), `chat_flow` (23), `board_flow` (9), `assist_flow` (17), `assist_updates_flow` (19), `assist_intake_flow` (8), `cancel_flow` (29), `resume_flow` (15), `prd_flow` (7), `workflow_flow` (9) |
| `am-app` unit/UI | `cargo test -p am-app --bins` | **PASS** | **578 passed, 0 failed, 0 ignored** (22.46 s; includes 8/8 `app::sleep_tests`) |

**Unique total across workspace suites (on passing re-run):** **1,570 passed, 0 failed, 1 pre-existing ignored**.

> **Timing race note (`sleep_flow.rs:1353`):** In `crates/am-engine/src/sleep.rs:499-522`, `record_wake_failed` emits `EngineEvent::Sleep(SleepEvent::WakeFailed { .. })` at line 514 before calling `self.emit_view(true)` at line 521. Under test load, `wait_sleep_event` in `sleep_flow.rs:1345` returned on `WakeFailed` before the updated `FloorView` reached the receiver, so `r.view()` at line 1350 read the preceding `FloorView` (where `wake_failed` was still `None`). Both standalone (1/1) and full `sleep_flow` re-run (9/9) passed; this test-rig / event-ordering race is flagged for M23c Reviewer awareness (`r.wait` polling for `wake_failed.is_some()` or emitting `FloorView` before `WakeFailed`).

---

## 4. Real-CLI Claude Code Sleep & Wake Verification (`M23c.4b`)

Executed via an isolated standalone Rust harness in `%TEMP%\am-m23c-real-harness-*` linking directly against `am-core` and `am-engine` (`EngineHandle::open`, real hook binary, isolated `claude_config_path`, scratch projects `%TEMP%\am-m23c-real-run-*\proj1` and `proj2`), with all API-key env vars (`ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`) and parent Claude env vars (`CLAUDECODE`, `CLAUDE_CODE_*`, `CLAUDE_PID`, `CLAUDE_EFFORT`, `AI_AGENT`, `CLAUDE_REMOTE_CONTROL*`) stripped prior to launch.

1. **Part A — Real Claude Code (`--model claude-haiku-5-5`) Turn 1 -> Sleep -> Queued Wake via `--resume <uuid>`:**
   - `lead` booted to `Idle` (`20.0 s`); `.telemetry/session-id` captured UUID `50da4ec1-f315-4f72-b97b-c25f22b21e57`.
   - Turn 1 queued prompt stored codeword `COBALT_FALCON_7492` and confirmed `TURN1_ACK_COBALT_FALCON_7492` (`1.3 s`).
   - `EngineCommand::SleepAgent { id: "lead", force_non_resumable: false }` slept `lead` cleanly (`0.3 s`): `!running`, `!stopping`, `stop_reason: Some(StopReason::Sleeping)`.
   - `.telemetry/session-id` remained `50da4ec1-f315-4f72-b97b-c25f22b21e57` while asleep; `fleet.json` reported `state: "sleeping"`, `stopReason: "sleeping"`, `sleepAt: "2026-12-20T22:35:36.555Z"`.
   - Queued a recall prompt (`WAKE_RECALL_CHECK_7492`) while sleeping -> `SleepEvent::Woken` fired, `lead` resumed via `--resume 50da4ec1-f315-4f72-b97b-c25f22b21e57` (`log.jsonl` `Spawn` entry + `SessionStart` `"source":"resume"` hook verified), recalled `RECALL_COBALT_FALCON_7492` (`2.4 s`), and delivered the queued prompt **exactly once** (`UserPromptSubmit` count = `1`, `ItemState::Delivered` count = `1`).
2. **Part B — Failed Wake Anti-Loop (`bad binary`):**
   - `proj2` `lead` booted (`20.7 s`), slept (`0.3 s`), and was edited to nonexistent binary `definitely-nonexistent-claude-bin-999`.
   - Queued prompt `TRY_WAKE_BAD_BIN_1` while sleeping -> `SleepEvent::WakeFailed` fired (`0.1 s`), `AgentView.wake_failed = Some("cannot start Orchestrator: command not found: definitely-nonexistent-claude-bin-999")`, `stop_reason = Some(StopReason::StartFailed)`.
   - Queued second prompt `TRY_WAKE_BAD_BIN_2` while `wake_failed` was set and waited `600 ms` -> `eventlog::read_all` recorded `1` failed `EventKind::Wake` entry (`FAILED_WAKE_LOG_COUNT=1`, zero retry loop).

---

## 5. `AM_DEMO=1` Launch Smoke Check

- Built `D:\Koding\AgentMonitor\app\target-m23c-test\debug\agent-monitor.exe` and launched with `AM_DEMO=1` (`-WindowStyle Minimized` to avoid user focus/cursor interference).
- Observed running after 3 s without crash/panic: PID `24604`, `HasExited = False`, `MainWindowTitle = "Agent Monitor 0.2.0 (89315ee)"`.
- Stopped cleanly by PID (`Stop-Process -Id 24604 -Force`, `HasExited = True`).
- Note: interactive desktop click-through / GUI screenshots were not captured to avoid cursor/focus interference; visual/widget states across Floor, Moved Floor Window, Detail, PopOut, Composer, Guardrails, Fleet, and Tabs in dark & light themes are exercised in `am-app` `app::sleep_tests` (8/8 passed) and `every_screen_and_every_m9_dialog_draws_with_demo_data`.

---

## 6. Acceptance Criteria Matrix (`plan-m23b-d.md` §7.2 `M23c.1a`..`M23c.5e`)

| Code | Criterion | Verdict | Verified Evidence |
|---|---|---|---|
| **M23c.1a** | Only `lead` auto-sleeps after `auto_sleep_minutes` (default 30, configurable or Off), counted from latest of spawn, turn end, delivery, or terminal keypress (also front tab); permanent workers manual only; temps & assistants never sleep | **PASS** | `am-core::sleep::tests::{all_ten_safety_guards_block_appropriately, idle_due_handles_zero_off_and_duration}`; `sleep_flow::{auto_sleep_applies_to_lead_only_respects_keypress_and_off_setting, manual_sleep_persists_survives_restart_refuses_temp_and_confirms_non_resumable}` |
| **M23c.1b** | Sleeping stops process non-blockingly, persists `sleeping: true` & `sleepAt` in `registry.json`, keeps `session-id`, `queue.json`, `inbox/`, `memory.md`, `handoff.md`, and cards, and survives restart without `start_all` waking it | **PASS** | `sleep_flow::manual_sleep_persists_survives_restart_refuses_temp_and_confirms_non_resumable`; real-CLI Part A (`session-id` preserved, process exited in `0.3 s`) |
| **M23c.1c** | At app start (`restore_tabs`), background tabs keep agents `BackgroundDeferred` (0 CLIs) while `Floor::tick()` runs; `Engine::start_floor` (M24b) or `activate` wakes `BackgroundDeferred` leaving `sleeping: true`/`handedOffTo`/`BreakerStop` stopped; incoming work wakes only target | **PASS** | `floors::background_tabs_stay_asleep_on_restore_and_selective_work_or_activate_or_start_floor_wakes` + `sleep_tests::m24b_moved_floor_win_and_popout_sleep_wake_route_strictly_to_own_floor` |
| **M23c.2a** | Safety guards: never sleep active turn, queued/waking work, waiting on running temp, serving meeting, paused (`auto`), or open permission/question/startup/modal dialog | **PASS** | `am-core::sleep::tests::all_ten_safety_guards_block_appropriately`; `sleep_flow::safety_guards_block_sleep_for_active_queued_temp_bg_work_and_dialogs` |
| **M23c.2b** | Never sleep Claude agent with non-empty `Stop` `background_tasks` or `session_crons`; fail closed (`UnknownSafety`) if `BgWorkState::Unknown` | **PASS** | `provider.rs` `parse_stop_bg_work` unit tests; `sleep_flow::safety_guards_block_sleep_for_active_queued_temp_bg_work_and_dialogs`; `am-core::sleep::tests` |
| **M23c.2c** | Manual sleep on non-resumable provider requires confirmation warning of CLI conversation loss (files/queue/inbox kept) | **PASS** | `sleep_flow::manual_sleep_persists_survives_restart_refuses_temp_and_confirms_non_resumable`; `sleep_tests::non_resumable_sleep_opens_needs_confirm_modal_and_force_confirm_sleeps` |
| **M23c.3a** | Sleeping agent wakes automatically on user Send/Chat/Ask-answer, agent non-`note` message, mission, webhook, and temp `done` report | **PASS** | `sleep_flow::{all_wake_triggers_and_steer_converts_to_queued_wake_and_clear_wakes_first, temp_done_and_ask_answer_and_webhook_wake_sleeping_target}` |
| **M23c.3b** | **Steer** to sleeping agent becomes normal queued (`Delivery::Idle`) wake (not refused), delivered once when ready | **PASS** | `sleep_flow::all_wake_triggers_and_steer_converts_to_queued_wake_and_clear_wakes_first`; `sleep_tests::sleeping_composer_disables_cancel_allows_steer_wake_and_shows_wake_note`; real-CLI Part A |
| **M23c.3c** | **Clear** on sleeping agent wakes it first, then runs summary-first clear once ready | **PASS** | `sleep_flow::all_wake_triggers_and_steer_converts_to_queued_wake_and_clear_wakes_first` |
| **M23c.3d** | App status notes (`send_app_note`, `note_wake_after` aging, 5m `limit_check_tick` when `lead` asleep) do NOT wake sleeping agent; wait in `inbox/` and arrive once on next real wake | **PASS** | `sleep_flow::app_notes_note_wake_after_and_limit_check_do_not_wake_and_arrive_once_on_wake`; `limits_tests::limit_check_tick_skips_while_lead_is_sleeping_until_lead_wakes` |
| **M23c.3e** | Paused agents do not auto-sleep or auto-wake; manual Start obeys limit/budget/breaker gates; Cancel disabled while sleeping | **PASS** | `sleep_flow::paused_blocks_auto_sleep_and_auto_wake_and_start_all_excludes_ineligible`; `sleep_tests::sleeping_composer_disables_cancel_allows_steer_wake_and_shows_wake_note` |
| **M23c.3f** | Failed wake surfaces reason and is never retried in a loop | **PASS** | `sleep_flow::failed_wake_surfaces_reason_and_never_retries_in_loop` (9/9 on re-run after initial `sleep_flow.rs:1353` timing flake); `sleep_tests::wake_failed_renders_retry_start_and_recovers_on_manual_retry`; real-CLI Part B (`FAILED_WAKE_LOG_COUNT=1`) |
| **M23c.3g** | Manual **Start** wakes one agent; folder **Start all** wakes sleeping/`BackgroundDeferred` permanents excluding temps, archived, handed-off, breaker-stopped, and paused | **PASS** | `sleep_flow::paused_blocks_auto_sleep_and_auto_wake_and_start_all_excludes_ineligible`; `sleep_tests::start_all_wakes_permanent_sleeping_agents_and_excludes_temps_and_paused` |
| **M23c.4a** | `fleet.json` reports `"sleeping"` (+ `stopReason`, `sleepAt`); `PROTOCOL.md` documents sleeping state & wake behavior | **PASS** | `sleep_flow::resumable_and_non_resumable_lead_wake_paths_and_fleet_protocol`; `protocol.rs` & `fleet.rs` unit tests; real-CLI Part A `fleet.json` check |
| **M23c.4b** | Real-CLI Claude sleep & wake test resumes by session ID, retains prior context, and delivers queued wake message once | **PASS** | Verified live with `claude-haiku-5-5` (Turn 1 `50da4ec1-...`, codeword `COBALT_FALCON_7492`, sleep exit, `--resume` wake recalling `RECALL_COBALT_FALCON_7492`, single delivery) + Part B failed-wake anti-loop |
| **M23c.5a–e** | UI in Floor, Moved Floor Window (`floor_win.rs`), Detail, Pop-out, Composer, and Guardrails matches `sleep-wake-m23c.html` with zero `am_core`/`am_engine` imports in `screens/*` | **PASS** | Static `screens/*.rs` import scan clean; `am-app` `sleep_tests` (8/8), `engine_backend::map::tests::maps_all_sleep_events`, `tabs.rs`, `floor.rs` passed; `AM_DEMO=1` smoke check passed (interactive screenshots Not Run to avoid focus/cursor interference) |

---

## 7. Cleanup & Hygiene

- `D:\Koding\AgentMonitor\app\target-m23c-test`: deleted on completion.
- `%TEMP%\am-m23c-*` scratch folders (real-CLI harness/run dirs plus 6 leftover `am-m23c-fe-*` dirs from `am-app` `sleep_tests` runs): all deleted.
- `%TEMP%\.agentmonitor`: absent (`False`) before and after all suites and smoke check.
- `explorer.exe` PID (`50788`): unchanged before, during, and after all checks.
- Working tree: zero product or test edits, zero commits.
