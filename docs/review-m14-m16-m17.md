# Milestones M14, M16 & M17 Code Review (`AMN-14`)

- **Date:** 2026-11-20
- **Reviewer:** Reviewer (`reviewer`, temp)
- **Specs:** `app/docs/plan-m14-m16-m17.md`, `app/docs/spike-opencode-quota.md`, `app/docs/architecture.md`, `CLAUDE.md`
- **Scope:** Static read-only code review of all M14 (M14.1, M14.2, M14.3, M14.4), M16, and M17 changes across `am-core`, `am-engine`, and `am-app`. No production files edited; no `cargo` builds or tests run (Tester `AMN-13` is running in parallel).

## Verdict: **MERGE-READY**

**0 MUST-FIX**, **4 SHOULD-FIX**, **4 NIT**.

All 13 acceptance criteria (`AC-1`–`AC-13`) and the `M14.3` `opencode-go` quota meter (`spike-opencode-quota.md`) pass static review. Every high-risk invariant from `plan-m14-m16-m17.md` Section 5 (R1 collapsed-paste safety, Steer `join` busy-transition guard, `TabStore::save` preservation of `queueContinueOnFailure`, `queue_resume` non-retry under `PauseKind::User`, `guardrails_extra.rs` `Telemetry::Stop` compatibility, multiline-safe composer Up/Down, full untruncated Copy text, pinned tab close button + unified notification badge, Feature 13 no-API-key quota polling, and `screens/*.rs` isolation) is cleanly upheld. Merge readiness is subject to Tester (`AMN-13`) reporting a clean `cargo test --workspace` pass (with `--test-threads=1` for PTY suites) and deleting its temporary `app\target-m14-test` directory.

---

## 1. Reviewer Checklist (`plan-m14-m16-m17.md` Section 5 & Brief)

| # | Check | Result | Evidence |
|---|---|---|---|
| 1 | **`TabStore::save` preserves `queueContinueOnFailure`** | **PASS** | `am-engine/src/engine.rs` (`TabStore::save`) copies `disk.queue_continue_on_failure = self.state.queue_continue_on_failure;` onto the reloaded `AppState` before writing `app.json`. Tested by `queue_continue_on_failure_round_trips_and_survives_tab_save`. |
| 2 | **Steer `join` false-proof trap (`was_busy_before == true`)** | **PASS** | `am-engine/src/submit_proof.rs` (`evaluate_screen_proof`) gates busy-transition proof on `!ctx.was_busy_before && ctx.screen_state == ScreenState::Busy`; `am-engine/src/queue.rs` (`try_deliver`) sets `was_busy_before = pre_screen_busy \|\| steer_method == Some("join")`. Steer `join` requires a new steer-hold marker (`!had_steer_hold_before && has_steer_hold_now`) or transcript-history growth. Tested by `steer_join_never_self_proves_on_preexisting_busy_and_proves_on_hold_or_history`. |
| 3 | **`guardrails_extra.rs` & genuine-loop compatibility** | **PASS** | `am-engine/src/runtime.rs` (`apply_telemetry`) sets `out.turn_finished = true; out.turn_substantive = true;` on `Telemetry::Stop`. `provider_screen::transcript_tail` strips only UI/chrome lines (not plain shell output or `FIXED_SCREEN_SAMPLE`, verified by `transcript_tail_strips_chrome_on_screen_providers_and_keeps_plain_shell`). Screen-mode genuine busy->idle loops set `turn_saw_busy = true` -> `turn_substantive = true` and trip `repeat` on turn 5 (`runtime_tests.rs::five_genuine_busy_to_idle_screen_turns_with_identical_tail_trip_repeat`). |
| 4 | **`queue_resume` preserves failed items under `PauseKind::User` in non-blocking mode** | **PASS** | `am-engine/src/queue.rs` (`queue_resume`) auto-retries `ItemState::Failed` items only when `had_failed \|\| !skip_failed`. `queue_retry` in non-blocking mode removes only `PauseKind::DeliveryFailed`, preserving any active `PauseKind::User`. Verified in `queue_nonblocking_flow.rs` and `fake/tests.rs`. |
| 5 | **Multiline composer Up/Down & selection safety** | **PASS (see S-2)** | `am-app/src/screens/composer.rs` (`HistoryNavCtx::key_action`) returns `None` when `!focused \|\| !self.no_sel`; middle line of a non-pristine multiline draft falls through to `Binding::from_key_press(kp)`. `Alt+Up`/`Alt+Down` recall from any line; `Draft::set_text_at_end` places cursor at `DocumentEnd` on recall/restore. Shared with `screens/chat.rs`. |
| 6 | **Queue Copy copies full untruncated text (including failed items)** | **PASS** | `am-app/src/engine_backend/map.rs` (`map_queue`) stores full `it.text` on `QueueItem.text` (never `v.preview`) and builds full joined subject+body in `copy_text` for `QueueKind::Messages`. `app/update/queue.rs` (`Message::QueueCopy`) copies `it.copy_text()` across `items`, `now`, and `history` via `iced::clipboard::write`. `screens/queue.rs` renders `Copy`/`Copied` on all open items (Queued, Delivering, Failed) and History rows (`W_ACT = 356.0`, `W_AGE_STATE_ACT = 626.0`). |
| 7 | **Tab bar pinned close (`✕`) & unified notification badge** | **PASS** | `am-app/src/screens/tabs.rs` wraps `title` in `container(...).width(Length::Fill).clip(true)` with `Wrapping::None`, pins `close` at `Length::Fixed(CLOSE_W)` (`22.0`), bounds `inner` and `container(inner)` to `Length::Fill`, and replaces separate `unread`/`ask`/`failed` pills with one `combine_notifications` pill + breakdown tooltip in both `bar()` and `menu_layer(TabMenu::More)`. |
| 8 | **M14.3 `opencode-go` quota meter & Feature 13 compliance** | **PASS (see S-3)** | `am-engine/src/limits.rs` (`run_opencode_go_once`, `run_opencode_go_usage`) invokes `opencode api experimental.usage.limits` with `--standalone` fallback, `env_to_remove(false)` (all API keys stripped), `POLL_TIMEOUT = 20s`, and `CREATE_NO_WINDOW`. `am-core/src/limits.rs` (`parse_opencode_go_usage_json`) maps `data.go.{rolling, weekly, monthly}` -> `"5h"`, `"weekly"`, `"monthly"`, handles `data: null` (`NotLoggedIn`) and missing `data.go` (`NotApplicable`), and keeps `opencode` as `NotApplicable` (`"n/a"`). No secrets/tokens logged. |
| 9 | **Architecture boundaries & hygiene** | **PASS (see S-4)** | Zero `am_engine`/`am_core` imports in any M14/M16/M17-touched `am-app/src/screens/*.rs` file; no floor file I/O in `am-app`; `submit_proof.rs`, `am-core/src/prompt_history.rs`, `am-engine/src/prompt_history.rs`, and `runtime_tests.rs` properly extracted; no git commits; no secrets logged. |

---

## 2. Acceptance Criteria Verification (`AC-1`–`AC-13` + `M14.3`)

| Code | Area | Status | Notes |
|---|---|---|---|
| **AC-1** | M14.1 | **PASS** | `submit_proof.rs::evaluate_screen_proof` proves collapsed/horizontally scrolled pastes via busy-transition or transcript-history expansion; `retry_or_fail_submit` keeps `paste_baseline_bytes` and `baseline_bytes` intact. |
| **AC-2** | M14.1 | **PASS (see S-1)** | Unsent collapsed `[Pasted text #1]` on `Ready` screen returns `false`; Steer `join` cannot self-prove on pre-existing `Busy` or pre-existing steer-hold marker. |
| **AC-3** | M14.1 | **PASS** | `detect_quiet_state` suppresses idle `Ready` cursor/footer repaints (0 phantom `TurnEdge`, 0 `turn_finished`); `transcript_tail` strips static chrome; unproven `in_flight` stays `Active` during `submit_timeout`. |
| **AC-4** | M14.1 | **PASS** | `Telemetry::Stop` sets `turn_substantive = true`; screen-mode `Busy -> Idle` sets `turn_saw_busy = true` -> `turn_substantive = true`; `on_turn_finished_screen` hashes `transcript_tail(provider, &screen, 10)` and trips `repeat` on the 5th identical turn (4 turns do not trip). |
| **AC-5** | M14.2 | **PASS (see N-2)** | `am-core/src/prompt_history.rs` trims, ignores blanks, deduplicates (move-to-most-recent), caps at `PROMPT_HISTORY_CAP = 200`, and persists atomically via `fsutil::atomic_write_json`. `recovery::quarantine_corrupt` covers agent + chat prompt history. `composer.rs::finish_add` (Send & Steer) and `chat.rs` (user posts & card answers) record history. Covered by `prompt_history_flow.rs`. |
| **AC-6** | M14.2 | **PASS (see S-2)** | Lazy load on `App::select`, `App::restore_view`, `App::chat_ensure_loaded`; Up/Down + `Alt+Up`/`Alt+Down` multiline-safe recall with cursor at end, draft stash/restore, `↺ History` popover + Escape dismiss, per-(floor, target) isolation. |
| **M14.3** | M14.3 | **PASS (see S-3, N-3)** | `supports_usage_limits` enables `opencode-go` and keeps `opencode` `n/a`; `run_opencode_go_usage` uses `api experimental.usage.limits` + `--standalone` fallback with `env_to_remove(false)`; `tick_limits_at` and `guard.rs::on_opencode_go_turn_end` poll on startup, active 5-min interval, stale refresh, and turn end (60s cooldown). |
| **AC-7** | M14.4 | **PASS** | `Copy`/`Copied` button on all open items (Queued, Delivering, Failed) and History rows; copies full `QueueItem::copy_text()` (untruncated prompt text or full message batch), sets `copied` (~2s feedback) and `last_copied`. |
| **AC-8** | M16 | **PASS** | `AppState::queue_continue_on_failure` (`#[serde(default, rename = "queueContinueOnFailure")]`) defaults to `false`, loads cleanly from legacy `app.json`, survives `TabStore::save`, and is wired to switches in both `screens/queue.rs` and `screens/providers.rs`. |
| **AC-9** | M16 | **PASS** | Blocking mode (`false`) unchanged (`PauseKind::DeliveryFailed`). Non-blocking mode (`true`) leaves failed items `Failed` with reason + Retry/Copy/Cancel, skips them in `next_deliverable_with(true, ...)`, preserves one-item-per-turn & `Constrain`, does not auto-retry failed items on manual User Pause+Resume, preserves User pause on Retry, and clears existing `DeliveryFailed` pauses immediately when toggled ON. |
| **AC-10** | M16 | **PASS (see N-4)** | `AgentView::queue_failed` -> `QueueSummary::failed` drives danger badges in `screens/floor.rs::queue_cell` (`! {n} · {waiting}`), `screens/detail.rs` Queue tab pill, `screens/queue.rs` Danger callout + `next_queued_idx`, and `screens/tabs.rs::stats`. |
| **AC-11** | M17 | **PASS** | `combine_notifications` merges `failed`, `ask`, and `unread` into at most one pill (`! N` Danger if `failed > 0`, `N` Accent otherwise, `99+` cap, hidden at 0) with breakdown tooltip in tab bar and `⋯` overflow menu. |
| **AC-12** | M17 | **PASS** | Fixed `22 px` close (`✕`) button pinned right; `title` uses `Length::Fill + clip(true) + Wrapping::None` + `tab_title_max_chars` (10 or 14); inner width math guarantees >= 76 px for title inside `TAB_W = 190.0` (and `+96 px` when recording) so `✕` is never clipped. |
| **AC-13** | All | **PASS (see S-4)** | UI isolation and floor-file encapsulation clean; new modules extracted; no secrets logged; no git commits. (Pending Tester `AMN-13` workspace test pass and cleanup of `app\target-m14-test`.) |

---

## 3. Findings

### MUST-FIX (Blocks Merge)

None.

### SHOULD-FIX (Non-Blocking, Recommended Follow-Up)

| ID | Location | Finding | Failure Scenario & Suggested Fix |
|---|---|---|---|
| **S-1** | `app/crates/am-engine/src/provider_screen.rs` (`transcript_above_input`), `app/crates/am-engine/src/submit_proof.rs` (`screen_shows_submit`) | Both `transcript_above_input` and `screen_shows_submit` assume the input box occupies at most `INPUT_BOX_ROWS` (`4`) non-empty rows at the bottom of the screen. | If a screen-based CLI does **not** collapse a 3+ line prompt into a single `[Pasted text #1]` line and Enter is dropped (leaving the prompt unsent inside a 6+ row tall input box), line 1 of the unsent prompt sits above the bottom 4 rows. On any subsequent byte output (e.g., cursor blink), both Path 2 (`history_now > history_before`) and Path 4 (`input_area` missing `snippet`) would falsely mark the unsent prompt as submitted. **Fix:** locate the input box's enclosing top horizontal rule / border above the ready footer when partitioning transcript vs input area, falling back to `INPUT_BOX_ROWS` only when no border is present. |
| **S-2** | `app/crates/am-app/src/app/update/composer.rs` (`App::update_composer_for`, `ComposerMsg::PastedText` arm) | `ComposerMsg::PastedText(Some(s))` performs `Edit::Paste` on `d.text` without calling `d.reset_history_browsing()` or clearing `d.notice`. | If the user recalls a prompt from history (`history_idx.is_some()`, `history_pristine = true`) and presses `Ctrl+V` to paste text into it without typing another character first, `history_idx` and `history_pristine` remain active. Pressing Up or Down immediately afterward overwrites the user's pasted text with another history entry instead of moving the cursor. **Fix:** call `d.notice = None; d.reset_history_browsing();` before `d.text.perform(...)` in `ComposerMsg::PastedText(Some(s))`. |
| **S-3** | `app/crates/am-core/src/limits.rs` (`LimitsFile::ensure_defaults`) | Existing M15 `%APPDATA%\AgentMonitor\limits.json` files already contain `"opencode-go"` persisted with `"status": "n/a"` and `"checkedAt": null`. `ensure_defaults()` only inserts missing keys via `or_insert_with`, leaving upgraded entries stuck at `LimitStatus::NotApplicable`. | An upgraded user with no `opencode-go` agent on their open floor who opens Providers / Usage sees `"n/a · this CLI reports no usage limits"` for OpenCode Go until they manually click Refresh in Guardrails or add an `opencode-go` agent. **Fix:** in `ensure_defaults()`, when `supports_usage_limits(p) && entry.status == LimitStatus::NotApplicable && entry.checked_at.is_none()`, reset `entry.status = LimitStatus::NoReading` (preserving genuine `NoGoPlan` readings which have `checked_at.is_some()`). |
| **S-4** | `app/crates/am-engine/src/limits.rs` (1,038 lines), `app/crates/am-engine/src/runtime.rs` (1,312 lines), `app/crates/am-engine/src/api.rs` (1,035 lines) | `limits.rs` crossed the 1,000-line ceiling from `architecture.md` Section 6 (+~80 lines for M14.3; production code is 985 lines, with 53 lines of inline `shared_state_tests`). `runtime.rs` remains above 1,000 lines (1,156 production lines + 155 inline test lines) despite extracting `submit_proof.rs` and `runtime_tests.rs`. | Adds slightly to existing file-size debt. **Fix:** move `shared_state_tests` from `limits.rs` into `limits_tests.rs` (bringing `limits.rs` under 1,000), and move `StartupDialogs` + its inline tests out of `runtime.rs` into a dedicated `startup_dialogs.rs` module. |

### NIT (Minor Polish)

| ID | Location | Finding |
|---|---|---|
| **N-1** | `app/crates/am-engine/src/runtime.rs` (`InFlight::screen_before`), `app/crates/am-engine/src/queue.rs` (`try_deliver`) | `InFlight::screen_before` is annotated `#[allow(dead_code)]`, cloned on every `try_deliver`, and never read. Removing it avoids unnecessary string allocation per delivery. |
| **N-2** | `app/crates/am-engine/src/queue.rs` (`Floor::queue_steer`) | Legacy `EngineCommand::QueueSteer` does not call `self.record_prompt_history(agent, text)`, whereas `composer.rs::finish_add` (used by the UI's Send & Steer) and `fake/sim_more.rs` (`QueueSteer` arm) both record it. Calling `self.record_prompt_history(agent, text)` in `queue_steer` keeps both backends consistent. |
| **N-3** | `app/crates/am-engine/src/limits.rs` (`eval_opencode_go_output`) | When `opencode --standalone api experimental.usage.limits` fails with empty stdout and an error message on stderr (e.g. `ECONNREFUSED`), `eval_opencode_go_output` returns the JSON EOF parse error instead of surfacing `stderr`. Falling back to trimmed `stderr` when `stdout.is_empty()` makes poll errors clearer. |
| **N-4** | `app/crates/am-app/src/screens/queue.rs` (`view`, failed-item callout) | When `failed_count > 0` and `q.pause != QueuePause::AfterFailure`, the Danger callout unconditionally states `"Non-blocking mode is on, so subsequent queued items continue delivering..."`. If the user toggled `Continue on failure` OFF while a failed item from non-blocking mode remains in the queue (or manually paused the queue via `QueuePause::ByUser`), checking `app.queue_continue_on_failure` and `q.pause` would keep the callout wording exact in all state combinations. |

---

## 4. Not Verified (Static Review Only)

- Compilation, unit tests, and PTY integration tests were not executed by Reviewer (running in parallel under Tester `AMN-13`, which currently holds `app\target-m14-test`).
- Visual pixel-level verification of `screens/tabs.rs`, `screens/queue.rs`, and `screens/composer.rs` history popover under live Iced rendering.
