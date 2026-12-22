# Test report M23d (Job Handoff), 2026-12-21, card AMN-129

Tester: `m23d-test`. Build dir: `D:\Koding\AgentMonitor\app\target-m23d-test` (deleted on completion).
No product or test source files were modified.

## Result: PASS

All formatting, workspace & `--no-default-features` Clippy checks (`am-engine`, `am-app`), static UI-boundary / `Floor::update_runtime` / `M24-HF1` hygiene checks, `review-m23c.md` `S1`–`S5` + `sleep_flow` ordering checks, `am-core` (`384 passed, 1 pre-existing ignored`), `am-engine --lib` (`387 passed`), all 20 `am-engine` integration test suites (`250 passed`, incl. `handoff_flow` `13/13` and `sleep_flow` `9/9`), `am-app --bins` (`584 passed`, incl. `handoff_tests` `6/6` and `sleep_tests` `8/8`), isolated real-CLI Claude Code orchestrator switch verification (`M23d.1e`), and `AM_DEMO=1` launch smoke check passed.

---

## 1. Formatting, Clippy & Static Hygiene Checks

Commands ran in `D:\Koding\AgentMonitor\app` with `C:\msys64\mingw64\bin` prepended to `PATH` and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m23d-test`:

| Check | Command / Inspection | Verdict | Notes |
|---|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **PASS** | Exited 0 |
| Workspace Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| Engine `--no-default-features` Clippy | `cargo clippy -p am-engine --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| App `--no-default-features` Clippy | `cargo clippy -p am-app --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| `screens/*.rs` UI boundary (`M23d.5a–e`) | `Select-String` across `crates/am-app/src/screens/*.rs` | **PASS** | Zero `am_core` or `am_engine` imports in `screens/handoff.rs` and all M23d-touched `screens/*.rs` (`board.rs`, `chat.rs`, `composer.rs`, `detail.rs`, `fleet.rs`, `floor.rs`, `floor_win.rs` [comment only], `guard_m5.rs`, `guardrails.rs`, `mod.rs`, `plan.rs`, `popout.rs`, `queue.rs`, `skip.rs`, `tabs.rs`); pre-existing legacy references remain only in untouched `about.rs`, `automations.rs`, `connections.rs`, `providers.rs`, `skills.rs` |
| `Floor::update_runtime` clean | Inspection of `crates/am-engine/src/runtime.rs:621` | **PASS** | `Floor::update_runtime` untouched by M23d |
| `M24-HF1` hygiene | `Select-String` for `Command::new` across `crates/*/src/**` & `git diff`; `explorer.exe` PIDs & `%TEMP%` checks | **PASS** | Zero new `Command::new` calls added in M23d (`handoff.rs`, `handoff_brief.rs`, `am-core/src/handoff.rs`, `am-app/src/handoff.rs`, `screens/handoff.rs`, `fake_handoff.rs`); `explorer.exe` PID (`50788`) unchanged before tests, after automated suites, and after `AM_DEMO=1` + cleanup; `%TEMP%\.agentmonitor`, `%TEMP%\am-m23c-fe-*`, and `%TEMP%\am-m23d-*` all absent before and after |

---

## 2. `review-m23c.md` S1–S5 & `sleep_flow` Ordering Verification

| Item | Location | Verdict | Evidence |
|---|---|---|---|
| **S1** | `crates/am-app/src/screens/floor.rs:1223`, `crates/am-app/src/screens/popout.rs:200` | **PASS** | Routes `a.is_sleeping() \|\| (a.wake_failed.is_some() && a.is_stopped_permanent())` to `sleeping_terminal_placeholder` with `"Last wake failed"` header when `!a.is_sleeping()`; verified by `app::handoff_tests::review_m23c_s1_s4_s5_wake_failed_recovery_tab_tooltip_and_guardrails_custom_reset` |
| **S2** | `crates/am-engine/src/composer.rs:394`, `crates/am-engine/src/queue.rs:261` | **PASS** | `sleeping_steer_pause_refusal` returns pause reason directly instead of `"not started"`; verified by `handoff_flow::review_m23c_s2_and_s3_paused_sleeping_steer_and_failed_start_request` |
| **S3** | `crates/am-engine/src/agent_requests.rs:156` | **PASS** | `AgentAction::Start` checks `bool` return from `wake_agent_for_request` and `sleep.wake_failed` so synchronous wake failures move to `.failed/`; verified by `handoff_flow::review_m23c_s2_and_s3_paused_sleeping_steer_and_failed_start_request` |
| **S4** | `crates/am-app/src/screens/tabs.rs:178-206` | **PASS** | `tab_status_summary` includes active sleeping permanent agent count; verified by `app::handoff_tests::review_m23c_s1_s4_s5_wake_failed_recovery_tab_tooltip_and_guardrails_custom_reset` |
| **S5** | `crates/am-app/src/app.rs:526, 594, 648` | **PASS** | `guard_ui.sleep_custom` and `guard_ui.sleep_custom_draft` cleared on tab activate, open, and silent remove; verified by `app::handoff_tests::review_m23c_s1_s4_s5_wake_failed_recovery_tab_tooltip_and_guardrails_custom_reset` |
| **`sleep_flow` ordering fix** | `crates/am-engine/src/sleep.rs:517-521` | **PASS** | `record_wake_failed` calls `self.emit_view(true)` before `self.emit(EngineEvent::Sleep(SleepEvent::WakeFailed { .. }))`; `sleep_flow` passed `9/9` on initial run |

---

## 3. Automated Workspace Test Suites

Environment: `explorer.exe` PID (`50788`) unchanged, `%TEMP%\.agentmonitor` absent (`False`), and `%TEMP%\am-m23c-fe-*` count `0` before and after all runs.

| Suite | Command | Verdict | Exact Counts |
|---|---|---|---|
| `am-core` | `cargo test -p am-core` | **PASS** | **384 passed, 0 failed, 1 pre-existing ignored** (`lib`: 342, `activity_m12`: 2 + 1 ignored `speed_four_full_files_open_and_search`, `assist_m11`: 8, `core_contract`: 22, `meeting_m10`: 9, `smoke`: 1) |
| `am-engine` unit | `cargo test -p am-engine --lib -- --test-threads=1` | **PASS** | **387 passed, 0 failed, 0 ignored** (40.23 s) |
| `am-engine` integration (`handoff_flow`) | `cargo test -p am-engine --test handoff_flow -- --test-threads=1` | **PASS** | **13 passed, 0 failed, 0 ignored** (18.62 s) |
| `am-engine` integration (19 regression suites) | `cargo test -p am-engine --test <suite> -- --test-threads=1` | **PASS** | **237 passed, 0 failed, 0 ignored**: `sleep_flow` (9), `stop_flow` (4), `floors` (15), `error_codes` (1), `error_codes_all` (4), `engine_flow` (15), `engine_extra` (23), `queue_flow` (8), `composer_flow` (11), `chat_flow` (23), `board_flow` (9), `guardrails_extra` (6), `assist_flow` (17), `assist_updates_flow` (19), `assist_intake_flow` (8), `cancel_flow` (29), `resume_flow` (15), `prd_flow` (7), `workflow_flow` (9) |
| `am-app` unit/UI | `cargo test -p am-app --bins` | **PASS** | **584 passed, 0 failed, 0 ignored** (20.12 s; includes 6/6 `app::handoff_tests` and 8/8 `app::sleep_tests`) |

**Total across workspace suites:** **1,605 passed, 0 failed, 1 pre-existing ignored**.

---

## 4. Crash-in-the-Middle Recovery Verification (`M23d.3c`)

Verified both by code inspection (`crates/am-engine/src/recovery.rs:440` Rule 11 invoked in `Floor::open()` after `Registry::load` and before `sweep_orphan_copies` and `start_all`) and by all 4 stage recovery scenarios in `crates/am-engine/tests/handoff_flow.rs` (`13/13` passed):

1. **`JournalStage::Stopping` (`crash_recovery_stopping_stage_rolls_back_cleanly`):** Discards unstarted `handoff-journal.json`, logs `EventKind::Recovery` (`rule: 11`), preserves source queue items (`KEEP_ON_ANN`), and starts both `ann` and `bob`.
2. **`JournalStage::MovingFiles` (`crash_recovery_moving_files_stage_finishes_steps_4_to_6`):** Completes Steps 4–6 idempotently with zero duplicate queue items, moves attachment dir & rewrites path to `bob`, transfers inbox message, reassigns open card & open `humanQA` ask (`AMN-1`), writes `handoff-from-ann.md`, wakes sleeping `bob` while keeping `handedOffTo` `ann` stopped, and deletes `handoff-journal.json`.
3. **`JournalStage::ReassigningBoard` (`crash_recovery_reassigning_board_and_starting_target_stages`):** Reassigns `AMN-7` to `bob`, wakes/starts `bob`, keeps `ann` stopped, and deletes `handoff-journal.json`.
4. **`JournalStage::StartingTarget` (`crash_recovery_reassigning_board_and_starting_target_stages`):** Wakes sleeping `bob`, writes continuation brief if absent, keeps `ann` stopped, and deletes `handoff-journal.json`.

*(Note for completeness: `AMN-130` review additionally flagged `M23dR-1` regarding `Queue::load` vs `Queue::load_raw` on a live busy existing target's in-flight `Delivering` item; existing automated `handoff_flow` tests pass as written.)*

---

## 5. Real-CLI Orchestrator Switch Verification (`M23d.1e`)

Executed via an isolated standalone Rust harness in `%TEMP%\am-m23d-real-harness-*` linking against `am-core` and `am-engine` (`EngineHandle::open`, real hook binary, isolated `claude.json` config path, scratch project `%TEMP%\am-m23d-real-run-*\proj1`), with all API-key env vars (`ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`) and parent Claude env vars (`CLAUDECODE`, `CLAUDE_CODE_*`, `CLAUDE_PID`, `CLAUDE_EFFORT`, `AI_AGENT`, `CLAUDE_REMOTE_CONTROL*`) stripped prior to launch:

1. **Initial Real Claude Code Boot (`claude` / `haiku-5.5`):**
   - `lead` booted to `Idle` (`20.3 s`), confirmed start brief (`!brief_unconfirmed`, `queue_len == 0`), and saved `OLD_SESSION_ID=bb73da0c-4f09-4224-90af-76c1070ae008`.
2. **Seed Floor State:**
   - Wrote `agents/lead/handoff.md` containing unique codeword `AMBER_COMPASS_8319`.
   - Created open `tasks.json` card `"Verify real CLI lead switch CARD_BEACON_41"` (`status: doing`, `assignee: lead`).
3. **Orchestrator Switch (`EngineCommand::HandoffLead` `haiku-5.5` -> `sonnet-5.5`):**
   - Dispatched `HandoffLead { provider: "claude", model: "sonnet-5.5", note: "USER_NOTE_PINEAPPLE_702", summarize: false }`.
   - `HandoffEvent::Done` emitted for `kind: "lead"`, `source: "lead"`, `target: "lead"` (`0.3 s`).
   - `agents/lead/handoff-brief.md` (`2,752` bytes) generated containing `AMBER_COMPASS_8319`, `CARD_BEACON_41`, and `USER_NOTE_PINEAPPLE_702`.
4. **New Real-CLI Session Boot & Continuation Proof (`claude` / `sonnet-5.5`):**
   - New `sonnet-5.5` session booted cleanly to `Idle` (`13.8 s`), replacing the cleared old session ID with `NEW_SESSION_ID=5feb340d-49bb-442f-be9a-5d8de4e2267f` (`OLD != NEW`).
   - Queued prompt asking `lead` to echo the codeword and user note from `handoff-brief.md` -> turned `Active` (`0.1 s`) -> `Idle` (`1.7 s`).
   - Terminal output verified `ECHOED_CODEWORD=true` (`AMBER_COMPASS_8319`) and `ECHOED_NOTE=true` (`USER_NOTE_PINEAPPLE_702`); `FINAL_LEAD_ID=lead`, `FINAL_MODEL=sonnet-5.5`, `TELE_STARTUP_COUNT=2`, `TELE_STOP_COUNT=3`.

---

## 6. `AM_DEMO=1` Launch Smoke Check

- Built `D:\Koding\AgentMonitor\app\target-m23d-test\debug\agent-monitor.exe` and launched with `AM_DEMO=1` (`-WindowStyle Minimized` to avoid focus/cursor interference).
- Observed running after 3 s without crash or panic: `DEMO_PID=32140`, `DEMO_HAS_EXITED=False`, `DEMO_TITLE=Agent Monitor 0.2.0 (89315ee)`.
- Stopped strictly by PID (`Stop-Process -Id 32140 -Force`, `DEMO_STOPPED_EXITED=True`).
- Interactive desktop screenshots were **Not Run** to avoid cursor/focus interference; UI layout, dark/light views, and M24b multi-window routing are covered by `am-app` `app::handoff_tests` (`6/6`), `app::sleep_tests` (`8/8`), and `every_screen_and_every_m9_dialog_draws_with_demo_data`.

---

## 7. Acceptance Criteria Matrix (`plan-m23b-d.md` §7.3 `M23d.1a`..`M23d.5e`)

| Code | Criterion | Verdict | Verified Evidence |
|---|---|---|---|
| **M23d.1a** | Switching `lead` keeps id `lead`, `memory.md`, `handoff.md`, `queue.json`, `inbox/`, `tasks.json` cards, running temps, and floor rights; only `provider`/`model` change and saved `session-id` cleared | **PASS** | `handoff_flow::lead_switch_preserves_identity_and_clears_limit_breaker_keeping_user_and_budget`; real-CLI `M23d.1e` |
| **M23d.1b** | Lead switch clears `Limit`, `BreakerStop` (resetting breaker), and `limits.refused`, checks new provider limit (refusing if limited), and keeps `User` & `Budget` pauses | **PASS** | `handoff_flow::lead_switch_preserves_identity_and_clears_limit_breaker_keeping_user_and_budget` |
| **M23d.1c** | Continuation brief built by app from floor files (`handoff.md`, `memory.md`, `activity.jsonl`, `board.md`, `tasks.json`, `queue.json`, `inbox/`, running temps, user note) | **PASS** | `handoff_brief.rs`; `handoff_flow::lead_switch_preserves_identity_and_clears_limit_breaker_keeping_user_and_budget`; real-CLI `handoff-brief.md` |
| **M23d.1d** | Optional summary runs only when alive, awake, unpaused, with bounded `handoff_summary_timeout` including queue wait | **PASS** | `handoff_flow::{lead_switch_preserves_identity_and_clears_limit_breaker_keeping_user_and_budget, lead_switch_summary_timeout_includes_queue_wait_and_preserves_budget_pause}` |
| **M23d.1e** | Real-CLI orchestrator switch starts `lead` on new model with `handoff-brief.md` and proves new session reads and continues from brief | **PASS** | Live `claude` `haiku-5.5` -> `sonnet-5.5` test (`OLD_SESSION_ID` cleared, `handoff-brief.md` read, echoed `AMBER_COMPASS_8319` + `USER_NOTE_PINEAPPLE_702`) |
| **M23d.2a** | Guardrails `lead_limit_fallback` (`OneClick` default \| `Automatic`) persists in `settings.json` (legacy defaults `OneClick`) | **PASS** | `am-core::settings` tests; `am-app` `guard_map` & `handoff_tests::guardrails_fallback_toggle_agents_md_chain_workflow_nav_and_banner_status` |
| **M23d.2b** | `parse_lead_backup_models` deterministically extracts ordered `(provider, model)` pairs from `AGENTS.md` / `savedconfig.md` | **PASS** | `am-core::handoff::tests::{parse_lead_backup_models_prioritizes_directive_over_table_and_ignores_fences, parse_lead_backup_models_parses_lead_fallback_and_table_rows_and_ignores_invalid}` |
| **M23d.2c** | Under `Automatic`, limited idle `lead` switches automatically to first available un-limited backup with anti-ping-pong caps | **PASS** | `handoff_flow::automatic_lead_fallback_parses_agents_md_handles_none_and_anti_ping_pong` |
| **M23d.2d** | Under `Automatic` when no backup defined or all limited/logged out, falls back cleanly to One-click banner with status note (no guessing/loop) | **PASS** | `handoff_flow::automatic_lead_fallback_parses_agents_md_handles_none_and_anti_ping_pong`; `handoff_tests::guardrails_fallback_toggle_agents_md_chain_workflow_nav_and_banner_status` |
| **M23d.3a** | Worker handoff crash-safe order: stop source -> persist `handedOffTo` (not archived) -> journal -> move inbox/queue/attachments/index -> reassign open cards & asks -> start/wake target -> delete journal | **PASS** | `handoff_flow::worker_handoff_moves_items_attachments_cards_asks_excluding_delivering_and_done` |
| **M23d.3b** | `Delivering`, `Brief`, `Clear`, `Meeting`, and finished items never moved; done cards keep `source`; open `humanQA` answers route to `target` | **PASS** | `handoff_flow::{worker_handoff_moves_items_attachments_cards_asks_excluding_delivering_and_done, handoff_excludes_delivering_items_before_stopping_source}` |
| **M23d.3c** | Crash-in-the-middle recovery (Rule 11) at `Stopping`, `MovingFiles`, `ReassigningBoard`, `StartingTarget` before `sweep_orphan_copies` and `start_all` | **PASS** | `handoff_flow::{crash_recovery_stopping_stage_rolls_back_cleanly, crash_recovery_moving_files_stage_finishes_steps_4_to_6, crash_recovery_reassigning_board_and_starting_target_stages}` |
| **M23d.3d** | Temps handoffable only before `done` (refused once tearing down); target preserves `parent` and worktree | **PASS** | `handoff_flow::temp_handoff_before_vs_after_done_preserves_parent_and_worktree` |
| **M23d.3e** | `"action": "handoff"` in `agents/lead/agent-requests/` works for workers and is refused for `lead`; documented in `PROTOCOL.md` | **PASS** | `am-core::agentreq::tests`; `handoff_flow::agent_requests_handoff_worker_ok_and_lead_refused_and_protocol_documented` |
| **M23d.3f** | Handoff from sleeping source does not wake it; handoff to sleeping target wakes it | **PASS** | `handoff_flow::sleeping_source_stays_asleep_sleeping_target_wakes_preview_and_clear_handed_off`; `handoff_tests::handoff_worker_preview_automations_sleep_existing_and_new_target_submit` |
| **M23d.3g** | `HandoffPreview` and UI Handoff dialog list every mission and webhook targeting `source` | **PASS** | `handoff_flow::sleeping_source_stays_asleep_sleeping_target_wakes_preview_and_clear_handed_off`; `handoff_tests::handoff_worker_preview_automations_sleep_existing_and_new_target_submit` |
| **M23d.4a** | Banner `"Continue on another model…"` appended LAST (`idx=2` Limit/BreakerStop, `idx=3` Budget); existing option indices keep identical behavior | **PASS** | `handoff_flow::banner_option_indices_and_open_lead_modal_keep_guardrail_active`; `handoff_tests::handoff_lead_modal_opens_from_button_banner_and_open_lead_modal_and_switches_keeping_id` |
| **M23d.4b** | Marked `handedOffTo` source never auto-starts; manual Start confirms before clearing `handedOffTo` | **PASS** | `handoff_flow::sleeping_source_stays_asleep_sleeping_target_wakes_preview_and_clear_handed_off`; `handoff_tests::handed_off_row_start_confirmation_clears_mark_and_excludes_from_start_all` |
| **M23d.5a–e** | UI controls, Guardrails fallback panel, `Modal::HandoffLead`, `Modal::HandoffWorker`, handed-off badges match `handoff-m23d.html`; zero `am_core`/`am_engine` imports in `screens/*`; M24b multi-window isolation | **PASS** | Static `screens/*.rs` boundary scan clean; `handoff_tests` (`6/6` incl. `m24b_multi_window_floor_win_and_popout_handoff_route_strictly_to_own_floor`); `AM_DEMO=1` smoke check passed (interactive screenshots Not Run to avoid focus/cursor interference) |

---

## 8. Cleanup & Hygiene

- `D:\Koding\AgentMonitor\app\target-m23d-test`: deleted (`False`).
- `%TEMP%\am-m23d-*` and `%TEMP%\am-m23c-fe-*` scratch folders: all deleted (`0` remaining).
- `%TEMP%\.agentmonitor`: absent (`False`) before and after all runs.
- `explorer.exe` PID (`50788`): unchanged before, during, and after all checks.
- Working tree: zero product or test edits, zero commits.
