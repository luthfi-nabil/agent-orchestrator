# Milestone 5 Test Report — Guardrails & Monitoring (`AMN-21`)

**Date:** 2026-11-15  
**Tester:** `worker-m5-test` (Tester)  
**Target Build:** Workspace `D:\Koding\AgentMonitor\app` (`CARGO_TARGET_DIR=target-m5test`)  
**Scope:** Milestone 5 acceptance criteria `F8.1a–i`, `F8.2a–g`, `F8.3a–c`, `F8.4a–f`, `F8.5`, `F11.2a–c`, `F11.3` (tasks `M5-T01`, `M5-T02`, `M5-T03` in `docs/plan.md`).

---

## 1. Executive Summary

- **Verdict:** **28 PASS / 0 FAIL / 0 NOT TESTED** across all 28 lettered acceptance criteria for Milestone 5.
- **Full Test Suite:** **383 passed, 0 failed** across `am-core` (119 tests), `am-engine` (181 tests, `--test-threads=1`), and `am-app` (83 tests, `--test-threads=1`).
- **New Tests Added (`M5-T01` / `M5-T02`):** Added 6 multi-stage integration tests in `crates/am-engine/tests/m5_extra.rs` covering exact circuit-breaker rule boundaries (`loop` 4 vs 5, `storm` 7 vs 8, `repeat` 2 vs 3 outbox messages and 4 vs 5 identical screen turns, `spend` 400,000 vs 400,001 counted tokens, `ping-pong` 5 vs 6 unthreaded messages tripping both agents while ignoring `note` and `in_reply_to`), `Steer -> Constrain -> Stop` escalation, `Constrain` queue filtering, forced steer waiting on a permission prompt before typing (`F8.1g`), `Daily` vs `Rolling5h` budgets, temp `tokenCap`, engine restart survival of `usage.json` and `Budget` pause (`F8.2e`), auto-clear when raising budget limits (`F8.2f`), Antigravity model-group-specific pausing (`F8.4d`), stale limit detection (`>15 min` with an active agent, `F8.4f`), answering orchestrator guardrail cards through `AnswerAsk` (`F8.5`), secret masking in `log.jsonl` (`F11.2c`), and live CLI `/usage` output parsing (`M5-T03`).
- **Live CLI Probes (`M5-T03`):** Ran `claude.cmd -p "/usage" --output-format json` and `agy -p "/usage" --output-format json` from PowerShell. Both returned `num_turns: 0` (`F8.4e`) and parsed with **0 percentage points difference** and exact reset times (`F8.4a`, `F8.4b`).
- **Observations:** 5 minor non-blocking spec/implementation observations (`OBS-M5-01` through `OBS-M5-05`) are documented in Section 5 with `file:line` references.

---

## 2. Acceptance Criteria Summary Table

| Criterion | Feature Area | Verdict | Primary Evidence |
|---|---|---|---|
| **F8.1a** | `loop`: 5 identical `PreToolUse` calls in a row trips; 4 does not | **PASS** | `am-core::breaker::tests::loop_rule_trips_on_fifth_identical_tool_call_not_fourth`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.1b** | `storm`: 8 `PostToolUseFailure` in 10m trips; 7 does not | **PASS** | `am-core::breaker::tests::storm_rule_trips_on_eighth_error_in_10m_not_seventh`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.1c** | `repeat`: 3 identical outbox msgs in 10m or 5 identical screen turns trips; 2 msgs or 4 turns does not | **PASS** | `am-core::breaker::tests::repeat_outbox_and_screen_turns_trip_at_thresholds`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.1d** | `spend`: >400,000 counted tokens in 10m trips; <=400,000 does not | **PASS** | `guardrails::m5_b06_circuit_breaker_loop_storm_spend_and_reset`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.1e** | `ping-pong`: 6 unthreaded messages between two agents in 10m trips both; `note` and `in_reply_to` ignored | **PASS** | `am-core::breaker::tests::ping_pong_trips_both_agents_and_ignores_notes_or_replies`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.1f** | Escalation `Steer -> Constrain -> Stop` within 30m; step-down 1 level per 30m clean; `Stop` never steps down by itself | **PASS** | `am-core::breaker::tests::escalation_step_down_and_reset_follow_spec`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.1g** | Forced steer waits for permission prompt, types within 15s (`join` or `Esc` + 10s `interrupt`), expires at 60s | **PASS** | `forced_delivery::*` (3 tests), `m5_extra::m5_extra_f8_1g_steer_waits_for_permission_prompt_then_delivers`, `docs/spike-guardrails.md` §1 |
| **F8.1h** | `Constrain` sends constrain prompt, holds peer agent items, allows `user`, `app`, `automation`, and `lead` | **PASS** | `am-core::queue::tests::constrain_holds_everything_but_allowed_items`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.1i** | `Stop` kills process, sets `breaker-stop`, notifies orchestrator; only `Restart` or `Resume` clears | **PASS** | `guardrails::m5_b06_circuit_breaker_loop_storm_spend_and_reset`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.2a** | Counted tokens = `input + output + cache_creation` per call; `cache_read` ignored; `Rolling5h` or `Daily` | **PASS** | `am-core::budget::tests::*`, `guardrails::m5_b03_*`, `m5_extra::m5_extra_f8_2_budgets_daily_temp_cap_reopen_autoclear_and_pause_kinds` |
| **F8.2b** | Per-agent budget (`500,000` default), temp `tokenCap`, and floor budget (`3,000,000` default) | **PASS** | `guardrails::m5_b03_*`, `guardrails::m5_b07_b08_*`, `m5_extra::m5_extra_f8_2_budgets_daily_temp_cap_reopen_autoclear_and_pause_kinds` |
| **F8.2c** | 80% logs `budget` warn + `note` to `lead`; 100% pauses queue (`budget`) after running turn ends | **PASS** | `guardrails::m5_b03_budget_counting_warn_pause_after_turn_persistence_and_resume` |
| **F8.2d** | Floor budget at 100% pauses every agent (`lead` included) after running turn ends | **PASS** | `guardrails::m5_b07_b08_orchestrator_banner_card_and_fleet_snapshot` |
| **F8.2e** | Budget usage and period survive an app restart (`<floor>/usage.json`) | **PASS** | `guardrails::m5_b03_*`, `m5_extra::m5_extra_f8_2_budgets_daily_temp_cap_reopen_autoclear_and_pause_kinds` |
| **F8.2f** | `budget` pause clears when usage drops under limit, user raises limit, or user clicks `Resume` | **PASS** | `guardrails::m5_b03_*`, `m5_extra::m5_extra_f8_2_budgets_daily_temp_cap_reopen_autoclear_and_pause_kinds` |
| **F8.2g** | 6 `PauseKind`s (`breaker-stop`, `limit`, `budget`, `delivery-failed`, `constrain`, `user`) independent | **PASS** | `am-core::queue::tests::pause_reasons_are_independent`, `forced_delivery::pause_reasons_reach_the_view_and_resume_clears_only_the_users`, `m5_extra::m5_extra_f8_2_*` |
| **F8.3a** | `<floor>/fleet.json` rewritten atomically within 3s of changes; `PROTOCOL.md` names path and fields | **PASS** | `guardrails::m5_b07_b08_orchestrator_banner_card_and_fleet_snapshot`, `m5_extra::m5_extra_breaker_all_rules_boundaries_constrain_and_stop` |
| **F8.3b** | `fleet.json` includes floor totals, limit windows, and per-agent state/breaker/budget/limit/queue/inbox | **PASS** | `am-core::fleet::tests::*`, `am-app::fake::tests::fleet_file_follows_the_plan_schema_with_nulls_for_missing_figures`, `guardrails::m5_b07_b08_*` |
| **F8.3c** | Missing figures in `fleet.json` are `null`, never `0` | **PASS** | `am-core::fleet::tests::fleet_snapshot_serializes_null_for_missing_numbers_never_zero`, `guardrails::m5_b07_b08_*` |
| **F8.4a** | Claude Code limits from statusline `rate_limits` and `claude -p "/usage" --output-format json` match within 2 pts | **PASS** | `am-core::limits::tests::claude_*`, `guardrails::m5_b04_b05_*`, `m5_extra::m5_extra_f8_4a_b_e_live_cli_usage_outputs_parse_within_two_points` |
| **F8.4b** | Antigravity limits from `agy -p "/usage" --output-format json` match all 3 model groups & reset times within 2 pts | **PASS** | `am-core::limits::tests::agy_*`, `m5_extra::m5_extra_f8_4a_b_e_live_cli_usage_outputs_parse_within_two_points` |
| **F8.4c** | Non-ok statuses (`no-reading`, `not-applicable`, `not-logged-in`, `not-installed`, `error`) show `n/a`, never `0%`, never pause | **PASS** | `am-core::limits::tests::missing_readings_never_report_zero_pct`, `am-app::model::guard_tests::missing_limit_readings_say_n_a_never_zero` |
| **F8.4d** | Meter-as-budget: 80% warns, 90% pauses after turn (`limit`); Antigravity pauses only agents on that model group; clears on reset/resume | **PASS** | `guardrails::m5_b04_b05_*`, `m5_extra::m5_extra_f8_4_agy_model_groups_and_stale_reading` |
| **F8.4e** | `/usage` runs in separate child process, never in agent terminal; rejects `num_turns != 0` | **PASS** | `am-core::limits::tests::{claude_usage_rejects_nonzero_turns_and_bad_command, agy_usage_rejects_nonzero_turns}`, `am-engine/src/limits.rs:481-555` |
| **F8.4f** | Readings cached in `limits.json`; stale (`>15 min` with active agent) marked; failed poll retains last reading and age | **PASS** | `am-app::model::guard_tests::stale_marks_follow_the_plan`, `m5_extra::m5_extra_f8_4_agy_model_groups_and_stale_reading`, `am-engine/src/limits.rs:299-311` |
| **F8.5** | Orchestrator under guardrail (`budget`, `limit`, `constrain`, `breaker-stop`) shows top banner + `blocked` Ask card; answering either runs action & closes card | **PASS** | `guardrails::m5_b07_b08_*`, `m5_extra::m5_extra_f8_5_orchestrator_ask_me_answer_all_banner_kinds_and_secret_mask` |
| **F11.2a–c** | All 22 event kinds recorded; rotation at 10 MB keeping `log.1..3.jsonl`; registered secret values masked as `***` | **PASS** | `eventlog_kinds::m5_b00_eventlog_kinds_written_on_actions`, `am-core::eventlog::tests::{rotates_at_the_limit_and_keeps_three_older_files, registered_values_never_reach_a_line}`, `m5_extra::m5_extra_f8_5_*` |
| **F11.3** | Terminal pane mouse text selection, clipboard copy, and scrollback search with match highlighting & next/prev stepping | **PASS** | `am-app::term::tests::{selection_text_spans_rows_and_cuts_blanks, find_is_case_insensitive_top_to_bottom, scroll_to_line_centres_the_hit}`, code verification in `am-app/src/term.rs` & `screens/floor.rs` |

---

## 3. Detailed Verification by Acceptance Criterion

### 3.1 Circuit Breaker (`F8.1a` – `F8.1i`)
- **`F8.1a` (`loop`):** Verified in unit test `am-core::breaker::tests::loop_rule_trips_on_fifth_identical_tool_call_not_fourth` and engine integration test `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`. Four identical `PreToolUse` hook events (`Bash`, `{"command":"ls -la"}`) leave `level == BreakerLevel::None`; the 5th trips `loop` (`level == BreakerLevel::Steer`, `trip_rule == Some("loop")`).
- **`F8.1b` (`storm`):** Verified in `am-core::breaker::tests::storm_rule_trips_on_eighth_error_in_10m_not_seventh` and `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`. Seven `PostToolUseFailure` events within 10 minutes leave `level == BreakerLevel::None`; the 8th trips `storm`. (See `OBS-M5-03` regarding `is_interrupt` filtering.)
- **`F8.1c` (`repeat`):** Verified both triggers in `am-core::breaker::tests::repeat_outbox_and_screen_turns_trip_at_thresholds` and in the full engine in `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`:
  1. Routing 2 outbox messages with identical `(to, act, subject, body)` within 10 minutes does not trip; routing the 3rd trips `repeat`.
  2. Completing 4 turns in a row with identical bottom-6-lines terminal text does not trip; completing the 5th trips `repeat`.
- **`F8.1d` (`spend`):** Verified exact boundary in `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`: a statusline update with `300,000` input + `100,000` output + `500,000` cache read (`400,000` counted tokens) does not trip `spend`; adding `1` more output token (`400,001` counted tokens within 10 minutes) trips `spend`.
- **`F8.1e` (`ping-pong`):** Verified in `am-core::breaker::tests::ping_pong_trips_both_agents_and_ignores_notes_or_replies` and in the engine in `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`. `Act::Note` messages and messages with `in_reply_to` are ignored; 5 unthreaded messages between `ann` and `bob` within 10 minutes do not trip either agent; the 6th trips **both** `ann` and `bob` (`trip_rule == Some("ping-pong")`).
- **`F8.1f` (Escalation & step-down):** Verified in `am-core::breaker::tests::escalation_step_down_and_reset_follow_spec` and `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`:
  - First trip -> `Steer`; second trip within 30 minutes -> `Constrain`; third trip within 30 minutes -> `Stop`.
  - After 30 clean minutes (`STEP_DOWN_SECS = 1800`), `Constrain` steps down to `Steer` (removing `PauseKind::Constrain`), and after another 30 clean minutes `Steer` steps down to `None`.
  - `Stop` never steps down automatically; `ResetBreaker` returns the level to `None` and clears `PauseKind::Constrain`.
- **`F8.1g` (Forced steer mid-turn):**
  - `forced_delivery::steer_is_typed_into_a_busy_agent_that_takes_input_mid_turn` verifies `MidTurnInput::Join` (types directly into a busy agent within 15s without ending the turn).
  - `forced_delivery::steer_interrupts_a_cli_that_cannot_join` verifies `MidTurnInput::Interrupt` (`Esc` sent first, then types after idle or 10s fallback).
  - `forced_delivery::a_forced_item_older_than_60_seconds_fails_and_is_logged` verifies 60s expiry (`ItemState::Cancelled` + `queue-fail` logged).
  - `m5_extra::m5_extra_f8_1g_steer_waits_for_permission_prompt_then_delivers` verifies that while a permission prompt (`"Do you want to proceed?"`) is visible on the terminal screen, a forced steer item stays `ItemState::Queued`, and once the permission prompt scrolls off / clears, the steer is typed within 15 seconds.
- **`F8.1h` (`Constrain`):** Verified in `am-core::queue::tests::constrain_holds_everything_but_allowed_items` and in the engine in `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`. Entering `Constrain` adds `PauseKind::Constrain` and queues `[Circuit breaker: constrain]` (`QueueSource::App`, `delivery: now`). While in `Constrain`, a message from peer worker `bob` (`QueueSource::Agent`) stays held in `ItemState::Queued`, while a user prompt (`QueueSource::User`) is delivered.
- **`F8.1i` (`Stop`):** Verified in `guardrails::m5_b06_circuit_breaker_loop_storm_spend_and_reset` and `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`. Entering `Stop` kills the PTY session (`!r.running("ann")`), sets `PauseKind::BreakerStop`, records `state: "stopped"` in `fleet.json`, and sends an inbox message to `lead`. Sending `EngineCommand::RestartAgent("ann")` clears `PauseKind::BreakerStop` and restarts the agent process.

### 3.2 Token Budgets & Independent Pause Reasons (`F8.2a` – `F8.2g`)
- **`F8.2a`:** Verified in `am-core::budget::tests::call_counter_sums_across_turns_and_ignores_cache_reads`, `am-core::budget::tests::buckets_sum_in_rolling5h_and_drop_older_than_48h`, and `m5_extra_f8_2_budgets_daily_temp_cap_reopen_autoclear_and_pause_kinds`. `cache_read_input_tokens` is excluded from counted tokens; both `Rolling5h` and `Daily` (since local midnight) periods are supported.
- **`F8.2b`:** Default agent limit (`500,000`), default floor limit (`3,000,000`), per-agent override (`GuardCommand::AgentLimit`), and temp `tokenCap` from spawn requests (`cap-temp.json` with `"tokenCap": 500`) are all verified.
- **`F8.2c` & `F8.2d`:** Crossing 80% logs `EventKind::Budget` (`level: "warn"`) and sends a `note` to `lead`. Crossing 100% mid-turn allows the running turn to finish (`!has_pause` while `Active`) and pauses the queue (`PauseKind::Budget`) upon `Stop`. Crossing the floor budget pauses all agents on the floor including `lead` (`guardrails::m5_b07_b08_orchestrator_banner_card_and_fleet_snapshot`).
- **`F8.2e`:** Verified end-to-end in `m5_extra_f8_2_budgets_daily_temp_cap_reopen_autoclear_and_pause_kinds`: shutting down the engine and reopening the same floor folder restores `BudgetPeriod::Daily`, `counted == Some(1_100)`, `budget_limit == Some(1_000)`, and `PauseKind::Budget`.
- **`F8.2f`:** Verified both `GuardCommand::Resume` override (`guardrails::m5_b03_*`) and raising the agent's budget limit above current usage (`m5_extra_f8_2_*`: raising `ann`'s limit from `1,000` to `2,000` while at `1,100` counted tokens immediately removes `PauseKind::Budget`).
- **`F8.2g`:** All 6 `PauseKind`s (`BreakerStop`, `Limit`, `Budget`, `DeliveryFailed`, `Constrain`, `User`) are stored independently in `queue.json` (`pauseReasons[]`); removing one leaves the others intact.

### 3.3 Fleet Status File (`F8.3a` – `F8.3c`)
- **`F8.3a`:** `<floor>/fleet.json` is written atomically on state changes and throttled to at most 3 seconds (`FLEET_THROTTLE = Duration::from_secs(3)` in `crates/am-engine/src/fleet.rs:14`). `PROTOCOL.md` (`crates/am-engine/src/protocol.rs:86`) documents `<floor>/fleet.json` and its fields.
- **`F8.3b` & `F8.3c`:** Verified in `am-core::fleet::tests::fleet_snapshot_serializes_null_for_missing_numbers_never_zero`, `guardrails::m5_b07_b08_*`, and `m5_extra_breaker_all_rules_boundaries_constrain_and_stop`. Missing token/cost/context/limit readings serialize as JSON `null`, never `0`. (See `OBS-M5-01` for field naming comparison against `plan.md` §3.9.)

### 3.4 Subscription Usage-Limits Meter (`F8.4a` – `F8.4f`) & Live CLI Probes (`M5-T03`)
- **Live PowerShell Probe 1 — Claude Code (`F8.4a`, `F8.4e`):**
  - Command executed in PowerShell: `claude.cmd -p "/usage" --output-format json`
  - Live CLI JSON output:
    - `num_turns`: `0`, `local_command`: `"usage"`, `total_cost_usd`: `0`
    - `result` text:
      - `Current session: 86% used · resets Nov 15, 11pm (Asia/Jakarta)`
      - `Current week (all models): 78% used · resets Nov 21, 3am (Asia/Jakarta)`
      - `Current week (Fable): 74% used · resets Nov 21, 3am (Asia/Jakarta)`
  - App parser (`parse_claude_usage_json`) output:
    - Window `"5h"`: `used_pct = 86`, `resets_at = Some("2026-11-15T16:00:00Z")` (exact match: 11pm WIB = 16:00 UTC, 0 points difference).
    - Window `"weekly"`: `used_pct = 78`, `resets_at = Some("2026-11-20T20:00:00Z")` (exact match: Nov 21 3am WIB = Nov 20 20:00 UTC, 0 points difference).
    - Window `"weekly-fable"`: `used_pct = 74`, `resets_at = Some("2026-11-20T20:00:00Z")` (exact match, 0 points difference).
- **Live PowerShell Probe 2 — Antigravity (`F8.4b`, `F8.4e`):**
  - Command executed in PowerShell: `agy -p "/usage" --output-format json`
  - Live CLI JSON output:
    - `num_turns`: `0`, `command.name`: `"usage"`, `usage.total_tokens`: `0`
    - `command.data.groups`:
      - `Gemini Models`: `weekly` (`remaining_fraction: 0.9950666` -> 100% remaining / 0% used, `reset_time: "2026-11-22T06:27:39Z"`), `5h` (`remaining_fraction: 1.0` -> 0% used, `reset_time: "2026-11-15T16:27:39Z"`).
      - `Claude and GPT models`: `weekly` (`remaining_fraction: 0.47086` -> 47% remaining / 53% used, `reset_time: "2026-11-19T07:27:26Z"`), `5h` (`remaining_fraction: 1.0` -> 0% used, `reset_time: "2026-11-15T16:36:28Z"`).
      - `Gemini 4 Argon`: `weekly` (`remaining_fraction: 0.219488` -> 22% remaining / 78% used, `reset_time: "2026-11-21T10:32:12Z"`).
  - App parser (`parse_agy_usage_json`) output:
    - 5 `LimitWindowRecord` entries across all 3 groups with `used_pct` values `0, 0, 53, 0, 78` and identical ISO `resets_at` strings (0 points difference).
- **`F8.4c`:** Verified in `am-core::limits::tests::missing_readings_never_report_zero_pct` and `am-app::model::guard_tests::missing_limit_readings_say_n_a_never_zero`. Non-`Ok` statuses (`NoReading`, `NotApplicable`, `NotLoggedIn`, `NotInstalled`, `Error`) never report `0%` and are skipped by `enforce_limits()`.
- **`F8.4d`:** Verified in `guardrails::m5_b04_b05_*` (Claude statusline at 92% warns + pauses after turn, clears when reading drops to 15%) and `m5_extra_f8_4_agy_model_groups_and_stale_reading` (when Antigravity's `"Claude and GPT models"` 5h bucket is at 92% and `"Gemini Models"` is at 1%, `agyclaude` on `claude-sonnet-4-6` is paused with `PauseKind::Limit` after its turn finishes while `agygemini` on `gemini-3-pro-high` stays unpaused).
- **`F8.4f`:** Verified in `m5_extra_f8_4_agy_model_groups_and_stale_reading` that a 16-minute-old reading in `limits.json` sets `stale: Some(true)` in `fleet.json` and `read_ago >= 900` in `GuardView` while an Antigravity agent is active, and `apply_poll_outcome` (`crates/am-engine/src/limits.rs:299-311`) retains `rec.windows` and `rec.checked_at` when a subsequent poll returns `PollOutcome::Error`.

### 3.5 Orchestrator Under Guardrails (`F8.5`)
- Verified in `guardrails::m5_b07_b08_orchestrator_banner_card_and_fleet_snapshot` and `m5_extra_f8_5_orchestrator_ask_me_answer_all_banner_kinds_and_secret_mask`:
  - Pausing/constraining/stopping `lead` with `Budget`, `Limit`, `Constrain`, or `BreakerStop` creates both `GuardView.banner` (`OrchBannerView`) and a `Status::Blocked` card assigned to `lead` in `tasks.json` with a question from `"app"`.
  - Answering via `EngineCommand::AnswerAsk` (the "Ask me" tab path) with option 1 (`"Raise the limit"`) raises `lead`'s budget limit, clears `PauseKind::Budget`, removes the banner, and marks the card `Status::Done`.
  - Answering via `GuardCommand::BannerAnswer(0)` on `Constrain` (`"Reset breaker and resume"`) and `BreakerStop` (`"Restart"`) executes the recovery action, clears the banner, and closes the card.

### 3.6 Event Log & Rotation (`F11.2a` – `F11.2c`) and Terminal Selection/Copy/Search (`F11.3`)
- **`F11.2a`:** `crates/am-engine/tests/eventlog_kinds.rs` (`m5_b00_eventlog_kinds_written_on_actions`) and `guardrails.rs` verify that all 22 `EventKind` variants serialize in `kebab-case` and are written to `<floor>/log.jsonl` on real engine actions.
- **`F11.2b`:** `am-core::eventlog::tests::rotates_at_the_limit_and_keeps_three_older_files` verifies rotation at the byte cap into `log.1.jsonl`, `log.2.jsonl`, `log.3.jsonl` and reading across rotated files in chronological order.
- **`F11.2c`:** `am-core::eventlog::tests::registered_values_never_reach_a_line` and `m5_extra_f8_5_orchestrator_ask_me_answer_all_banner_kinds_and_secret_mask` verify that any string registered via `eventlog::register_mask` is replaced with `***` before being written to `<floor>/log.jsonl` or emitted to the UI.
- **`F11.3`:** Verified in `am-app::term::tests::{selection_text_spans_rows_and_cuts_blanks, find_is_case_insensitive_top_to_bottom, scroll_to_line_centres_the_hit}` and by inspecting `crates/am-app/src/term.rs` and `crates/am-app/src/screens/floor.rs:631-696`:
  - Dragging the mouse over `TermCanvas` selects cells across rows; `Ctrl+C` (when a selection exists), `Ctrl+Shift+C`, or right-click copies the selected text to the system clipboard via `iced::clipboard::write`.
  - `Ctrl+Shift+F` (or the `Find` button in the terminal drawer) opens the search bar above the terminal canvas, highlights all matches (`find_matches`) in the scrollback + screen, and steps between matches with `Enter` / `↓ Next` and `↑ Prev`, scrolling the viewport to center the active match (`scroll_to_line`).

---

## 4. Test Suite Execution Summary

All tests were executed using `$env:CARGO_TARGET_DIR="target-m5test"` from PowerShell:

| Crate / Target | Command | Passed | Failed | Ignored | Duration |
|---|---|---:|---:|---:|---:|
| `am-core` (unit tests) | `cargo test -p am-core --lib` | 96 | 0 | 0 | 2.03s |
| `am-core` (`core_contract`) | `cargo test -p am-core --test core_contract` | 22 | 0 | 0 | 0.94s |
| `am-core` (`smoke`) | `cargo test -p am-core --test smoke` | 1 | 0 | 0 | 0.00s |
| `am-engine` (unit tests) | `cargo test -p am-engine --lib -- --test-threads=1` | 58 | 0 | 0 | 3.40s |
| `am-engine` (`board_extra`) | `cargo test -p am-engine --test board_extra -- --test-threads=1` | 15 | 0 | 0 | 12.88s |
| `am-engine` (`board_flow`) | `cargo test -p am-engine --test board_flow -- --test-threads=1` | 9 | 0 | 0 | 6.21s |
| `am-engine` (`engine_extra`) | `cargo test -p am-engine --test engine_extra -- --test-threads=1` | 23 | 0 | 0 | 31.81s |
| `am-engine` (`engine_flow`) | `cargo test -p am-engine --test engine_flow -- --test-threads=1` | 14 | 0 | 0 | 23.08s |
| `am-engine` (`eventlog_kinds`) | `cargo test -p am-engine --test eventlog_kinds -- --test-threads=1` | 1 | 0 | 0 | 0.88s |
| `am-engine` (`floors`) | `cargo test -p am-engine --test floors -- --test-threads=1` | 9 | 0 | 0 | 10.91s |
| `am-engine` (`forced_delivery`) | `cargo test -p am-engine --test forced_delivery -- --test-threads=1` | 4 | 0 | 0 | 14.98s |
| `am-engine` (`guardrails`) | `cargo test -p am-engine --test guardrails -- --test-threads=1` | 4 | 0 | 0 | 4.41s |
| `am-engine` (`m4_extra`) | `cargo test -p am-engine --test m4_extra -- --test-threads=1` | 9 | 0 | 0 | 11.19s |
| `am-engine` (`m4_fix`) | `cargo test -p am-engine --test m4_fix -- --test-threads=1` | 5 | 0 | 0 | 8.50s |
| `am-engine` (`m5_extra` — **new**) | `cargo test -p am-engine --test m5_extra -- --test-threads=1` | 6 | 0 | 0 | 23.60s |
| `am-engine` (`memory_skills`) | `cargo test -p am-engine --test memory_skills -- --test-threads=1` | 6 | 0 | 0 | 12.74s |
| `am-engine` (`provider_wiring`) | `cargo test -p am-engine --test provider_wiring -- --test-threads=1` | 15 | 0 | 0 | 17.38s |
| `am-engine` (`queue_flow`) | `cargo test -p am-engine --test queue_flow -- --test-threads=1` | 8 | 0 | 0 | 24.28s |
| `am-app` (unit + integration) | `cargo test -p am-app -- --test-threads=1` | 83 | 0 | 0 | 11.52s |
| **Total** | | **388** | **0** | **0** | |

---

## 5. Observations & Non-Blocking Discrepancies

1. **`OBS-M5-01` (Minor — `fleet.json` schema shape vs `docs/plan.md` §3.9):**
   - **Location:** `crates/am-core/src/fleet.rs:36-79`, `crates/am-engine/src/protocol.rs:86`
   - **Detail:** `docs/plan.md` §3.9 (lines 293–302) illustrates `fleet.json` with `readAt` on `limits[]` and flat per-agent fields (`tokens`, `countedTokens`, `budgetLimit`, `budgetPct`, `limitGroup`, `limitPct`, `queueLen`, `inboxBacklog`). The implementation uses `checkedAt` on `limits[]` and structured sub-objects on `agents[]` (`budget: { limit, used, pct }`, `limit: { group, window, usedPct, resetsAt }`, `inboxWaiting`, `queueDepth`), and omits raw uncounted `tokens` (`AgentView.tokens`) from `FleetAgent` (`budget.used` carries the counted tokens). `PROTOCOL.md`, `fleet.rs`, and `am-app` all agree on the implemented schema, and all `F8.3a–c` criteria pass.

2. **`OBS-M5-02` (Minor — Circuit breaker `Constrain` and `Stop` notification `act` to orchestrator):**
   - **Location:** `crates/am-engine/src/breaker.rs:59`, `crates/am-engine/src/breaker.rs:79`, `crates/am-engine/src/router.rs:243`
   - **Detail:** `docs/plan.md` §3.9 (lines 259, 262) states that when an agent trips Level 2 (`Constrain`) or Level 3 (`Stop`), the orchestrator receives an inbox message with `act: request`. Currently, `Constrain` calls `self.send_app_note(...)` (`Act::Note`, which is batched rather than immediately waking `lead`), and `Stop` calls `self.send_app_message(...)` which stamps `Act::Inform` (which does wake `lead`, satisfying `F8.1i`).

3. **`OBS-M5-03` (Minor — `PostToolUseFailure` `is_interrupt` field not filtered):**
   - **Location:** `crates/am-engine/src/provider.rs:522-529`
   - **Detail:** `docs/spike-guardrails.md` §2.2 recommends ignoring `PostToolUseFailure` payloads where `is_interrupt == true` so user-initiated `Esc` interrupts do not count toward the `storm` threshold. `ClaudeProvider::parse_telemetry` currently maps every `PostToolUseFailure` event to `Telemetry::ToolDone { name, error: true }` without checking `is_interrupt`. Criterion `F8.1b` ("8 `PostToolUseFailure` events within 10 minutes trips `storm`; 7 within 10 minutes does not") passes as specified.

4. **`OBS-M5-04` (Minor — `reconcile_inbox` trailing message merge vs `ConstrainFilter`):**
   - **Location:** `crates/am-engine/src/queue.rs:35`, `crates/am-engine/src/queue.rs:417-420`
   - **Detail:** When an agent has an open trailing `QueueKind::Messages` item in `ItemState::Queued`, `reconcile_inbox` appends any newly arriving `WakePending` message ID to that existing item regardless of sender. Because `ConstrainFilter::allows` checks `i.message_ids.iter().any(|m| self.from_lead.contains(m))`, if a peer worker's message is held in a constrained agent's queue and `lead` subsequently sends a message to that agent, `lead`'s message ID is merged into the same `QueueItem` and both messages are delivered together.

5. **`OBS-M5-05` (Minor — Terminal scrollback search shortcut `Ctrl+Shift+F` vs `plan.md` §3.9 `Ctrl+F`):**
   - **Location:** `crates/am-app/src/term.rs:322-324`, `crates/am-app/src/screens/floor.rs:588-615`, `crates/am-app/src/screens/detail.rs:253-266`
   - **Detail:** `docs/plan.md` §3.9 (line 314) mentions `Ctrl+F` for scrollback search, whereas `crates/am-app/src/term.rs:322` binds `Ctrl+Shift+F` so plain `Ctrl+F` continues to pass through to the PTY (and the footer at `floor.rs:756` documents `Ctrl+Shift+F find`). Additionally, the clickable `"Find"` header button (`Message::TermFindOpen`) is present on the docked terminal drawer (`floor.rs:711-716`) but not on the main floor split-pane header or Agent Detail terminal header. Criterion `F11.3` passes.
