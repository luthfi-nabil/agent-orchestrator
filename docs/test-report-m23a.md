# Test report M23a (Composer layout, folder tab state, Cancel button, and AMN-67), 2026-12-18, card AMN-78

Tester: `m23a-test`. Build dir: `D:\Koding\AgentMonitor\app\target-m23a-test` (deleted on completion).  
Test-only changes kept in working tree:
- Modified `crates/am-engine/tests/cancel_flow.rs` (fixed test-only timing flake in `cancel_turn_refusals_and_timeout_never_double_presses`; passes 10/10 consecutively)
- Added `crates/am-engine/tests/cancel_real.rs` (`#[ignore]` real-CLI harness for `claude` and `agy`)
- Added `docs/m23a-shots/` (real-app `AM_DEMO=1` screenshots)

No product code was modified.

## Result: FAIL (1 real product bug found in `M23a.7c` on screen providers)

### Summary of Findings
1. **Product bug (`M23a.7c` FAIL on screen providers):** On screen-based providers (verified live on Antigravity `agy` `1.6.0` in `real_agy_cancel_suite`), cancelling a queued turn does **not** record `turn-end` (`"end": "interrupted"`) in the agent's `activity.jsonl` (only `EventKind::Cancel` in `log.jsonl` is written).
   - **Root cause (verified in source):** `am-engine/src/queue.rs:797-800` (`try_deliver`) sets `rt.state = AgentState::Active` as delivery completes, and `am-engine/src/runtime.rs:1151-1154` (`detect_quiet_state`) returns early while an unproven `in_flight` exists after setting `self.state = AgentState::Active`. When `detect_quiet_state` later reaches `runtime.rs:1192-1200`, `let was_active = self.state == AgentState::Active;` is already `true`, so `TurnEdge::Start` is never emitted for queued turns on screen providers (`Select-String` confirmed `runtime.rs:1196` is the only producer of `TurnEdge::Start`). Consequently, when `cancel.rs:508-516` passes `TurnEdge::End { end: "interrupted" }` to `activity_observe`, `activity.rs:532-534` hits `let Some(turn) = self.open_turn.take() else { return; };` and silently drops `turn-end`.
   - **Why `cancel_flow.rs` didn't catch it:** `cancel_flow` tested `interrupted` `turn-end` on a fake telemetry provider (which emits `Telemetry::Prompt` -> opens `open_turn`), and real Claude Code (`real_claude_cancel_suite`) is unaffected for the same reason (`Telemetry::Prompt` hook). Screen providers (`antigravity`, `opencode`, `opencode-go`, `codex`) rely solely on `detect_quiet_state` -> `TurnEdge::Start`, so neither `turn-end: "interrupted"` nor `turn-end: "stop"` is recorded for queued turns.
2. **Flaky test `cancel_turn_refusals_and_timeout_never_double_presses` (`cancel_flow.rs`):** Reproduced original failure (`"timed out waiting for: CancelFailed on timeout"`, run 4/10). Confirmed test-timing bug only, not a product bug: the test slept a fixed `320 ms` after `AgentState::Active` (`inject_begin`), while `PtySession::inject_enter_ready` (`am-term/src/session.rs:321-333`) requires `age >= 300 ms` **and** `since_output >= 250 ms`. When `cmd.exe` echoed slightly late, `inject_pending()` was still `true`, causing `CancelTurn` to take pre-Enter paste abort (`TurnCancelled`, `phase: "aborted-paste"`) rather than entering `WaitingEnd`. Replaced the fixed `320 ms` sleep with deterministic waits on `ItemState::Delivering | ItemState::Delivered` and `!inject_pending()`, after which the test passed **10/10 consecutive runs**.
3. **Unreachable in `AM_DEMO=1` / constrained real-window geometry (noted below):**
   - Main window enforces `winstate::MIN_W = 1100.0` (`~1100 px`), so **Detail** and **main Chat** cannot be narrowed to 650 px or 350 px inside the real app window (only Floor Right dock reaches 534–650 px medium and ~350 px narrow, and Chat Thread drawer is 420 px narrow).
   - Popout window enforces `popout.rs:194` `min_size = 520.0 x 360.0`, so 520x600 is the narrowest reachable real popout width (350 px popout unreachable; narrow 300 px layout verified in headless `am-app` layout tests).
   - In `AM_DEMO=1`, `FakeBackend` keeps demo agents (`api-dev`, `temp-7f3a`, etc.) cycling active across ticks, so multi-tab captures (`15`–`17`) show active `● working` tabs, live background updates, truncation at 214 px, `! 10` alert badge, hover tooltip, and `×` close button, while the `● working` -> 3 s hold -> `○ idle` transition is verified in `am-app` unit tests (`screens::tabs::tests`). Likewise `researcher` (Gemini CLI, untested provider) is `NotLoggedIn` in demo mode, so its disabled Cancel tooltip shows `"Cannot cancel: researcher is not running."`; the untested-provider active tooltip `"Cancel key not tested for <provider>..."` and L2 assistant-duty hiding are verified in unit tests.

---

## Acceptance Criteria Matrix

| Code | Criterion | Result | Evidence |
|---|---|---|---|
| **M23a.4a** | Wide composer (Floor docked, Floor drawer, Detail, popout, Chat, Thread): tools flush left, Send/Steer/Cancel (or Post/Reply) flush right on one row, no dead gap | **PASS** | `screens::composer::tests::m23_4_composer_toolbar_wide_medium_narrow_and_shrink_height`; screenshots `01-floor-wide-cancel-enabled.png`, `04-chat-wide.png`, `05-chat-with-thread.png`, `06-detail-wide.png`, `07-popout-wide.png`, `10-floor-drawer-wide.png` |
| **M23a.4b** | Medium & narrow composer: wraps cleanly with zero clipping, crushing, or overlap; controls stay full width | **PASS** | `m23_4_composer_toolbar_wide_medium_narrow_and_shrink_height` (300 / 550 / 900 px); screenshots `02-floor-medium.png`, `03-floor-narrow.png` (~350 px Floor Right dock), `05-chat-with-thread.png` (420 px Thread drawer), `08-popout-medium.png` (650 px), `09-popout-min-520.png` (min 520 px; main window min 1100 px & popout min 520 px prevent narrower Detail/Chat/Popout in live GUI) |
| **M23a.4c** | Composer toolbar height shrinks to content (does not steal terminal or chat vertical space) | **PASS** | `m23_4_composer_toolbar_wide_medium_narrow_and_shrink_height` + screenshots `01`–`10` showing compact bottom composer beneath terminal / chat stream |
| **M23a.6a** | Folder tab shows **working** iff any non-archived agent (regular, lead, temp, assistant) is `Active`, otherwise **idle**; idle/stopped/paused-after-cancel not counted as failed | **PASS** | `am-app` unit tests in `screens::tabs::tests`; screenshots `01`, `15`–`17` show working tabs + `! 10` alerts (`○ idle` transition tested in unit tests; demo agents stay active in `AM_DEMO=1`) |
| **M23a.6b** | Tab holds **working** for ~3 s after last active agent finishes, then transitions to **idle** | **PASS** | Deterministic `Instant` unit tests (`observe_working` / `is_working_at`) in `screens::tabs::tests` |
| **M23a.6c** | Background tabs update working/idle and summary state live without being selected | **PASS** | `screens::tabs::tests` (`apply_floor` on inactive tab); screenshots `15`–`17` show background tab (`invoice-s...` / `idle-docs`) updating live (`482.7k` -> `487.1k` -> `495.4k`) |
| **M23a.6d** | Starting, recording, combined alert badge, and close (`✕`) stay visible & unclipped; 214 px tab width (Sec. 11 #3); hover tooltip only, no notification popup (Sec. 10 L3) | **PASS** | `screens::tabs::tests`; screenshot `17-tabs-switched-bg-live-and-tooltip.png` shows 214 px truncated `invoice-s...`, `● working`, `! 10`, `×`, `2 of 20 tabs`, and hover tooltip (`Working · 4 of 7 agents in a turn... / 3 failed · 3 questions · 4 unread`) |
| **M23a.7a** | Per-provider editable `cancelKey` in Providers settings (`esc`, `ctrl+<key>`, `alt+<key>`, `none`), saved to `app.json`, legacy defaults, Discard/Reset work | **PASS** | `am-core`, `am-engine` (`provider_registry.rs`), `am-app` (`engine_backend::providers::tests::cancel_key_settings_round_trip_and_legacy_defaults`); screenshots `11-providers-cancel-verified.png` (`esc`), `12-providers-cancel-unverified.png` (`none`) |
| **M23a.7b** | Cancel enabled by default for verified providers (`claude`, `antigravity`, `opencode`, `opencode-go`, `codex` per `spike-cancel-keys.md`), off by default for untested/custom until configured (Sec. 11 #2); disabled when idle/offline/cancelling | **PASS** | `am-engine` (`provider_registry`) & `am-app` tests; screenshots `01` (enabled tooltip `"Stop the running turn (sends Esc once)"`), `11` (`verified`), `12` (`unverified · button off by default`), `13-cancel-disabled-unverified-tooltip.png` (offline `"Cannot cancel: researcher is not running."`), `14-cancel-disabled-idle-tooltip-and-notice.png` (`"Agent is idle"`); active untested-provider tooltip verified by unit test |
| **M23a.7c** | Cancel sends cancel key **once**; Claude (no `Stop` hook) & screen providers confirm turn end in ~1–2 s and log `turn-end: "interrupted"` (`activity.jsonl`) + `EventKind::Cancel` (`log.jsonl`); timeout emits `CancelFailed`, never double-presses | **FAIL** | **Claude PASS / Screen providers FAIL.** Real `claude` (`real_claude_cancel_suite`): mid-turn cancel took **906.04 ms**, logged both `EventKind::Cancel` (`outcome: "cancelled"`) and `activity.jsonl` `turn-end: "interrupted"`. Real `agy` (`real_agy_cancel_suite`): mid-turn cancel took **855 ms**, showed `Interrupted`, logged `EventKind::Cancel`, **did NOT write `turn-end: "interrupted"` to `activity.jsonl`** (`queue.rs:797-800` & `runtime.rs:1151-1154` set `AgentState::Active` before `runtime.rs:1192-1200` checks `!was_active`, so `TurnEdge::Start` is never emitted and `activity.rs:532-534` drops `TurnEdge::End`). Timeout single-press verified in `cancel_flow.rs` (10/10) |
| **M23a.7d** | Cancelled turn's messages are **never** re-queued; inbox files move to `inbox/.cancelled/` (`DeliveryStatus::Cancelled`); unproven `Delivering` becomes `Cancelled` | **PASS** | `cancel_flow.rs` (7/7); `real_agy_cancel_suite` & `real_claude_cancel_suite` verified cancelled messages moved to `inbox/.cancelled/` and stayed undelivered |
| **M23a.7e** | Esc side effects guarded: (1) refused with 0 bytes at permission/trust/login or Rewind dialog, plus Brief/Clear/Meeting/assistant (Sec. 10 L2); (2) no second Esc / no agy Rewind dialog; (3) leftover text cleared once (`Ctrl+U` where verified) or blocks `can_deliver` + warns | **PASS** | `cancel_flow.rs` (`cancel_turn_refusals_and_timeout_never_double_presses` 10/10 including L2 Brief refusal; `cancel_leftover_input_box_*` tests); `real_claude_permission_refusal` & `real_agy_permission_refusal` refused at real permission prompts with 0 Esc bytes sent; `real_agy_cancel_suite` (855 ms, no Rewind dialog) & `real_claude_cancel_suite` (1.156 s, `Ctrl+U` clean clear, `input_warning: None`) |
| **M23a.7f** | Confirmed cancel pauses queue with `PauseKind::Cancelled` (`QueuePause::AfterCancel`); queued items wait; **Send**, **Steer**, or **Resume queue** lifts `Cancelled` (keeping `Limit`/`Budget`); Steer NOT blocked by `AfterCancel` | **PASS** | `am-core`, `cancel_flow.rs`, `am-app` (`m23_7_steer_blocked_allows_after_cancel_and_blocks_user_or_failure`, `fake/tests.rs`); `real_agy_cancel_suite` (agent message held while `Cancelled`, lifted by `Steer`) & `real_claude_cancel_suite` (lifted by `Send`) |
| **M23a.7g** | Composer offers **Send again** after cancel: user prompt restores into composer box (Sec. 11 #1), agent messages re-queue at once; both lift `PauseKind::Cancelled` | **PASS** | `cancel_flow.rs` (`ResendCancelled` emits `PromptRestored` for user prompts and restores `inbox/` for agent messages, lifting `PauseKind::Cancelled`), `am-app` (`fake::tests::cancel_turn_and_resend_cancelled_round_trip_in_fake_backend`); screenshot `14-cancel-disabled-idle-tooltip-and-notice.png` shows `[Send again] [Resume queue]` |
| **M23a.7h** | Cancel button shown in Floor (docked & drawer), Detail, popout; hidden in Chat and for meeting assistant (Sec. 10 L2) | **PASS** | `am-app` UI tests + screenshots `01` (Floor docked), `10` (Floor drawer), `06` (Detail), `07`–`09` (Popout) show `■ Cancel`; `04` (Chat) & `05` (Chat + Thread) omit `■ Cancel` |
| **AMN-67a** | Unrequested `recover_interrupted` (L1: Sec. 10 override): re-delivers stalled turn messages **at most once** keeping original source; second interrupt marks Failed without third typing | **PASS** | `engine_extra.rs` (`interrupted_turn_without_stop_hook_returns_to_idle_and_is_woken_again`, 23/23 in `engine_extra`) + `cancel_flow.rs` |
| **AMN-67b** | After `recover_interrupted` returns agent to `Idle`, a new message (`m2`) still wakes the agent normally | **PASS** | `engine_extra.rs` (23/23) |

---

## T01: Automated Runs & Flaky Test Fix

All commands ran in `D:\Koding\AgentMonitor\app` with `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m23a-test` and `C:\msys64\mingw64\bin` prepended to `PATH`:

- `cancel_turn_refusals_and_timeout_never_double_presses` (after deterministic fix in `crates/am-engine/tests/cancel_flow.rs`): **10/10 consecutive runs passed**.
- `cargo test -p am-engine --test cancel_flow -- --test-threads=1`: **7 passed, 0 failed**.
- `cargo test -p am-engine --test engine_extra -- --test-threads=1`: **23 passed, 0 failed**.
- `cargo test -p am-core`: **343 passed, 0 failed, 1 ignored** (`301` unit + `2` `activity_m12` + `1` ignored `speed_four_full_files_open_and_search` + `8` `assist_m11` + `22` `core_contract` + `9` `meeting_m10` + `1` `smoke`).
- `cargo test -p am-engine --lib`: parallel run had 1 pre-existing timing flake (`live::tests::a_busy_model_is_reported_behind_then_the_oldest_pieces_are_skipped`, 351 passed / 1 failed); serialized `cargo test -p am-engine --lib -- --test-threads=1`: **352 passed, 0 failed**.
- `cargo test -p am-app`: **516 passed, 0 failed**.
- `cargo fmt --all -- --check`: **exited 0**.
- `cargo clippy --workspace --all-targets -- -D warnings`: **exited 0 (0 warnings)** after all test edits (`cancel_flow.rs` + `cancel_real.rs`).

---

## T02: Real-CLI Cancel Tests (`crates/am-engine/tests/cancel_real.rs`, `#[ignore]`)

Executed against real `claude` (model `haiku-5.5`, `ignore_limit: true` in isolated temp config) and real Antigravity `agy` `1.6.0` (model `gemini-4-hydrogen-low`) in isolated `%TEMP%` scratch directories:

| Test | CLI | Key Observations | Result |
|---|---|---|---|
| `real_claude_cancel_suite` | `claude` | (1) Mid-turn `CancelTurn` during `ping -n 20 127.0.0.1` completed in **906.04 ms** (bypassing 60 s timeout), printed `Interrupted · What should Claude do instead?`, logged `EventKind::Cancel` (`outcome: "cancelled"`) and `activity.jsonl` `turn-end: "interrupted"`. (2) Cancel ~0.5 s after Enter took **1.156 s** (`input_warning: None`), `Ctrl+U` cleared prompt cleanly (`ctrl+y to paste deleted text` above bare `>`). (3) Cancelled agent mail moved to `inbox/.cancelled/`, queued mail waited under `PauseKind::Cancelled`, user `Send` lifted pause. | **PASS** |
| `real_claude_permission_refusal` | `claude` | With `PermissionMode::AcceptEdits` and `skip_permissions: Some(false)`, `AskClaude` reached real permission prompt (`Do you want to proceed? > 1. Yes ...`); `CancelTurn` refused with `CancelRefused` mentioning `"permission"`, zero Esc bytes sent. | **PASS** |
| `real_agy_cancel_suite` | `agy` 1.6.0 | (1) Mid-turn `CancelTurn` completed in **855 ms**, printed `Interrupted · What should Antigravity CLI do instead?` cleanly above `>`, zero Rewind dialog, logged `EventKind::Cancel` (`outcome: "cancelled"`). (2) Cancel ~0.5 s after Enter took **855 ms** (`can_resend: true`, `input_warning: None`), zero Rewind dialog. (3) Cancelled mail moved to `inbox/.cancelled/`, next mail held by `PauseKind::Cancelled`, lifted by `Steer`. **(4) `activity.jsonl` lacked `turn-end: "interrupted"` — hit the screen-provider `TurnEdge::Start` bug described above.** | **FAIL (product bug)** |
| `real_agy_permission_refusal` | `agy` 1.6.0 | Reached real permission prompt (`Requesting permission for: ping -n 2 127.0.0.1 / Run this command? > 1. Yes...`); `CancelTurn` refused with `CancelRefused` mentioning `"permission"`, zero Esc bytes sent (`54.86 s`). | **PASS** |

---

## T03: Real-App Screenshots (`docs/m23a-shots/`, `AM_DEMO=1`)

Captured via Win32 `PrintWindow(..., PW_RENDERFULLCONTENT)` in isolated temporary `APPDATA` / `LOCALAPPDATA` / scratch folders:

- `01-floor-wide-cancel-enabled.png`: Floor Bottom dock (1400x900) wide single-row toolbar (`■ Cancel` enabled beside `Send|Steer` + `➤ Send`, tooltip `"Stop the running turn (sends Esc once)"`).
- `02-floor-medium.png`: Floor Right dock medium (~534–650 px) clean 2-row wrap.
- `03-floor-narrow.png`: Floor Right dock narrow (~350 px) clean wrap with `■ Cancel` label preserved and no overlap/clipping.
- `04-chat-wide.png`: Main Chat wide single-row toolbar (`➤ Post` flush right, no `■ Cancel`).
- `05-chat-with-thread.png`: Chat (~735 px wide single row) + Thread drawer (420 px wrapped, `➤ Reply` flush right, no `■ Cancel`).
- `06-detail-wide.png`: Agent Detail Terminal wide single-row toolbar (`■ Cancel` present).
- `07-popout-wide.png`: Popout window wide (1220x640, single row, `■ Cancel` present).
- `08-popout-medium.png`: Popout window medium (650x600, clean wrap).
- `09-popout-min-520.png`: Popout window at enforced minimum width (520x600, clean wrap; `popout.rs:194` `min_size = 520.0 x 360.0`).
- `10-floor-drawer-wide.png`: Fleet status with live terminal drawer (`▣`, wide single row, `■ Cancel` present).
- `11-providers-cancel-verified.png`: Providers `Cancel a running turn` (`Cancel key = esc`, `verified` badge for Claude Code).
- `12-providers-cancel-unverified.png`: Providers `Cancel a running turn` (`Cancel key = none`, `unverified · button off by default` badge for Gemini CLI).
- `13-cancel-disabled-unverified-tooltip.png`: Offline/untested provider `researcher` disabled `■ Cancel` tooltip (`"Cannot cancel: researcher is not running."`).
- `14-cancel-disabled-idle-tooltip-and-notice.png`: `api-dev` after cancel: disabled tooltip (`"Agent is idle"`) + `"Turn cancelled. Queue paused — Send, Steer, or Resume to continue."` with `[Send again]` and `[Resume queue]`.
- `15-tabs-working-3s-hold.png`, `16-tabs-multi-working-held.png`, `17-tabs-switched-bg-live-and-tooltip.png`: Multi-tab strip showing 214 px truncated tabs (`invoice-s...`, `idle-docs`), `● working`, `! 10` alert badge, `×` close button, `2 of 20 tabs` counter, live background token updates across tab switches, and hover tooltip (`Working · 4 of 7 agents in a turn... / 3 failed · 3 questions · 4 unread`).

---

## Fix of M23a.7c (m23a-fix), 2026-12-19, card AMN-80

- **Cause confirmed & scope:** Confirmed in `crates/am-engine/src/queue.rs` (`try_deliver` sets `rt.state = AgentState::Active`) and `crates/am-engine/src/runtime.rs` (`detect_quiet_state` returns early while `!f.proven`, then sees `was_active == true` after proof, so `TurnEdge::Start` is never emitted). Confirmed this affected **both** cancelled queued turns and **normal** queued turns on screen providers (`activity.jsonl` lacked both `turn-start` and `turn-end` for all queued turns on screen providers).
- **Fix:**
  - Added `quiet_turn_open: bool` on `Runtime` (`crates/am-engine/src/runtime.rs`, reset in `Runtime::new`, `reset_queue_for_start`, `handle_exit`, `recover_interrupted`, `detect_quiet_state` idle transition, `Telemetry::Prompt`/`Stop`, and `finalize_cancel`).
  - `Runtime::check_submit_proof` now emits `TurnEdge::Start { flight: Some(InFlight::info()) }` and sets `quiet_turn_open = true` when `quiet_mode && !self.quiet_turn_open` (no change for hook-based telemetry providers).
  - `Runtime::detect_quiet_state` checks `!self.quiet_turn_open` so it never emits a duplicate `TurnEdge::Start`, and handles proven `in_flight` turns not yet opened.
  - `Floor::finalize_cancel` (`crates/am-engine/src/cancel.rs`) emits `TurnEdge::Start { flight: Some(...) }` right before `TurnEdge::End { end: "interrupted" }` when a quiet-mode turn was already submitted (`f.submitted && !rt.quiet_turn_open`, excluding `QueueKind::Clear` and pre-Enter `aborted-paste`).
- **Files changed:**
  - `crates/am-engine/src/runtime.rs`
  - `crates/am-engine/src/queue.rs`
  - `crates/am-engine/src/cancel.rs`
  - `crates/am-engine/src/runtime_tests.rs` (+1 unit test `proven_queued_in_flight_emits_single_start_and_stop_end`)
  - `crates/am-engine/tests/cancel_flow.rs` (+4 flow tests: `screen_provider_queued_turn_cancelled_records_start_and_interrupted_end` and `screen_provider_queued_turn_ending_normally_records_one_start_and_stop_end` failed pre-fix and passed post-fix; `screen_provider_user_typed_turn_still_records_one_start_and_one_end` and `telemetry_provider_queued_turn_unchanged_one_start_and_one_end` passed pre- and post-fix)
- **Verification (all with `CARGO_TARGET_DIR=app/target-m23a-fix`, deleted after):**
  - `rustfmt --edition 2021` on all 5 edited `.rs` files: exited 0.
  - `cargo clippy -p am-core -p am-engine --all-targets -- -D warnings`: exited 0 (0 warnings).
  - `cargo test -p am-engine --test cancel_real real_agy_cancel_suite -- --ignored --nocapture --test-threads=1`: **1 passed, 0 failed** (`activity.jsonl` recorded `turn-start` `by="queue"` + `turn-end: "interrupted"` for both mid-turn #1 and 0.5 s-after-Enter #2).
  - `cargo test -p am-engine --lib -- --test-threads=1`: **353 passed, 0 failed**.
  - Integration binaries (`--test-threads=1`): `cancel_flow` (**11 passed**), `activity_flow` (**5 passed**), `engine_extra` (**23 passed**), `engine_flow` (**14 passed**), `composer_flow` (**11 passed**), `assist_flow` (**17 passed**), `assist_updates_flow` (**15 passed**), `queue_flow` (**8 passed** when run standalone; during concurrent 3-binary run `agent_messages_in_a_row_become_one_item_and_cancel_files_them` hit a `Queue` vs `Floor` view race at `queue_flow.rs:341`, passed standalone and 8/8 full binary).


---

## AMN-82 (m23a-fix2), 2026-12-19

- **Cause confirmed:** `Runtime::recover_interrupted` (`crates/am-engine/src/runtime.rs`) ended an active telemetry turn as `"interrupted"` and flipped the agent to `Idle` once `last_tele_at.elapsed() > interrupt_idle` (60 s), without checking for open interactive question/plan tools (`AskUserQuestion`, `ExitPlanMode`) or on-screen question/permission dialogs. Once `Idle`, `try_deliver` / `can_deliver` (`crates/am-engine/src/queue.rs`) had no question-dialog screen check, so queued messages were typed directly into the open dialog. Real-CLI PTY probes on Claude Code `2.1.353` (`claude-haiku-5-5`) also confirmed that pressing `Esc` inside `AskUserQuestion` or `ExitPlanMode` emits no `PostToolUse`, `PostToolUseFailure`, or `Stop` hook, returning the CLI directly to its `>` prompt.
- **Fix:**
  - `crates/am-engine/src/provider_screen.rs`: added `ScreenState::QuestionPrompt` and `is_question_dialog(provider, screen)` matching Claude's `AskUserQuestion` (single and multi-question) and `ExitPlanMode` dialogs while excluding startup trust prompts and quoted chat text; added unit test `claude_question_and_exit_plan_dialogs_are_detected_and_block_injection` using sanitized real Claude `2.1.353` screen fixtures.
  - `crates/am-engine/src/provider.rs`: added `Provider::at_question_dialog(&self, screen_text: &str) -> bool`.
  - `crates/am-engine/src/runtime.rs`: added `OpenQuestions` on `Runtime` tracking `AskUserQuestion` and `ExitPlanMode` by `tool_use_id` across `PreToolUse`, `PostToolUse`, and `PostToolUseFailure` (including `is_interrupt: true`), cleared on `Stop`, `UserPromptSubmit`, `SessionStart`, exit, start, and cancel; added `reconcile_open_questions` so dismissing a dialog via Esc without a hook releases the hold once the dialog leaves the screen and output is quiet (plus safety-net caps `3 * interrupt_idle` on `Ready` and `10 * interrupt_idle` overall); updated `recover_interrupted` to hold while `open_questions` is non-empty or `provider.at_question_dialog(screen) || provider.at_permission_prompt(screen)`.
  - `crates/am-engine/src/queue.rs`: cleared `open_questions` in `reset_queue_for_start`; added `Floor::is_question_waiting`; blocked `can_deliver` and `interrupt_for_forced` while a question is open in telemetry or on screen.
  - `crates/am-engine/src/composer.rs`: refused Steer in `steer_refusal` and held queued forced items in `steer_hold` while a question is waiting.
  - `crates/am-engine/src/cancel.rs`: refused `cancel_turn` with `"a question is waiting in the terminal; answer or dismiss it there"`, and cleared `open_questions` in `finalize_cancel`.
  - `crates/am-engine/src/clear.rs`: refused `clear_agent` and held `advance_clear` while a question is waiting.
  - `crates/am-engine/src/runtime_tests.rs`: added unit test `open_questions_track_multiple_ids_interrupt_failure_and_turn_edges`.
  - `crates/am-engine/tests/cancel_flow.rs`: added 6 flow tests (`question_open_longer_than_interrupt_idle_holds_queue_and_delivers_once_when_answered`, `two_questions_open_one_answered_stays_held_until_both_answered`, `question_dismissed_by_esc_without_hook_releases_hold_and_recovers`, `cancel_steer_and_clear_are_refused_while_question_is_open`, `restart_with_question_dialog_on_screen_stops_typing_until_gone`, `permission_prompt_open_longer_than_interrupt_idle_holds_turn_and_queue`), all 6 verified to fail before the fix and pass after the fix.
- **Verification (with `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m23a-fix2`, deleted after; `PATH` with `C:\msys64\mingw64\bin` first):**
  - `rustfmt --edition 2021` on all 9 edited `.rs` files: exited 0.
  - `cargo clippy -p am-core -p am-engine --all-targets -- -D warnings`: exited 0 (0 warnings).
  - `cargo check -p am-app`: exited 0.
  - `cargo test -p am-engine --lib -- --test-threads=1`: **355 passed, 0 failed, 0 ignored**.
  - Integration binaries (`--test-threads=1`, at most 2 concurrent): `cancel_flow` (**17 passed, 0 failed**), `engine_extra` (**23 passed, 0 failed**), `engine_flow` (**14 passed, 0 failed**), `queue_flow` (**8 passed, 0 failed**), `composer_flow` (**11 passed, 0 failed**), `activity_flow` (**5 passed, 0 failed**), `assist_flow` (**17 passed, 0 failed**), `assist_updates_flow` (**15 passed, 0 failed**), `guardrails_extra` (**6 passed, 0 failed**).
  - **Not run:** `cancel_real` full real-CLI suite (the 6 new flow tests used `ClaudeNodeFake` combining `ClaudeProvider` telemetry/screen classification with a `node` PTY displaying the captured Claude `2.1.353` screens), `am-core` tests, and `am-app` tests.

---

## M23a review fixes — engine (m23a-fix-be)

Fixed all 4 engine must-fix items (`M23aR-1`, `M23aR-3`, `M23aR-4`, `M23aR-5`) and all 7 engine should-fix items (`S2`, `S3`, `S4`, `S5`, `S7`, `S8`, `S9`) from `app/docs/review-m23a.md` (card `AMN-85`).

- **Changes (`crates/am-engine` only):**
  - **M23aR-1 (`provider_screen.rs`, `runtime.rs`):** Collapsed whitespace/newlines in `is_question_dialog` (6-row footer & 14-row tail) for wrapped narrow-terminal footers; added multi-question Review/Submit markers (`"review your answers"`, `"submit answers"`, `"ready to submit"`); added `"accept edits on"` to Claude `ready` markers; added `claude_prompt_returned` (requiring `"declined to answer"` or `shows_interrupted` plus a horizontal-rule-delimited Claude input box); updated `OpenQuestions` & `reconcile_open_questions` to require positive prompt-return evidence and 2+ consecutive quiet ticks before clearing on Esc-without-hook, and removed the unconditional `10 * interrupt_idle` release.
  - **M23aR-3 (`cancel.rs`):** In `cancel_tick` (`CancelPhase::WaitingEnd { second_key_due }`), when `telemetry_stop_seen` or `due` elapses, re-reads `session.text()` and `rt.open_questions`; skips Esc #2 if turn already ended (`telemetry_stop_seen`, `ScreenState::Ready`, or `shows_interrupted`), and aborts cleanly with `CancelRefused` without writing Esc #2 if `open_questions` is non-empty or `at_permission_prompt` / `at_question_dialog` / `is_modal_dialog` is on screen.
  - **M23aR-4 (`queue.rs`, `composer.rs`, `session.rs`):** `can_deliver` and `interrupt_for_forced` return early while `cancels.is_pending(id)`; `steer_refusal` refuses user Steer while cancelling; `stop_session` removes `id` from `cancels.pending` and `cancels.dirty_input`.
  - **M23aR-5 (`session.rs`):** `stop_session` emits `TurnEdge::End { end: "exit" }` via `activity_observe` before `reset_queue_for_start()` whenever `log_exit || rt.quiet_turn_open || rt.state == AgentState::Active`, closing `activity.rs`'s `open_turn` cleanly across mid-turn restarts.
  - **S2 (`runtime.rs`):** Skipped pushing `Telemetry::Stop` to `out.tele` while `cancelling` is true so `finalize_cancel` records `end: "interrupted"`.
  - **S3 (`queue.rs`, `cancel.rs`, `runtime.rs`):** Synced `QueueItem.message_ids = printed` for `QueueKind::Messages` in `try_deliver` so riding `note`s are restored by `ResendCancelled` (S3a); checked `open_count() < QUEUE_CAP` before moving files back to `inbox/` in `resend_cancelled` with rollback on `add` error (S3b); replaced `carried_done` with `CarriedTurn { item_id, source, message_ids }`, marking carried `Messages` items `Cancelled` in `finalize_cancel` and restoring them via `ResendCancelled` on the joined `Prompt`/`Messages` item (S3c).
  - **S4 (`runtime.rs`):** Updated `recover_interrupted` to preserve carried turns' original `QueueSource` and check `interrupt_retried` across both `f.item_id` and `carried_turns`.
  - **S5 (`cancel.rs`):** `CancelPhase::ClearingInput` now sets `dirty_input` and warns conservatively unless `InputBoxCheck::Empty` is observed.
  - **S7 (`cancel.rs`, `floor.rs`, `composer.rs`):** Added `Cancels::remove_agent` (called in `Floor::remove_agent`) and `Cancels::prune_retained` (called in `composer_sweep`).
  - **S8 (`tests/queue_flow.rs`):** Waited for `r.view()` `inbox_backlog == 2` instead of assuming `Floor` view arrived before `Queue` event.
  - **S9 (`src/live.rs`):** Fed 80 s initial window (`>20 s` remaining even if job #0 joins 30 s) and waited on `seen.jobs` (`len > 12.5`) alongside `LiveOut::Behind { seconds: 0 }`.
- **Pre-fix failure confirmation (all 4 must-fix areas observed failing before fixes):**
  - `amn82_submit_tab_after_seeing_question_must_not_type_into_dialog` (`typed="INTRUDER_IN_SUBMIT_DIALOG\r"`).
  - `amn82_wrapped_footer_past_10x_interrupt_idle_must_not_type_into_dialog` (`typed="INTRUDER_AFTER_10X_CAP\r"`).
  - `opencode_esc_esc_aborts_on_dialog_and_skips_second_esc_on_turn_end` (`bytes=[27, 27]` while `PermissionPrompt` open).
  - `mid_cancel_steer_never_sends_second_esc_on_interrupt_or_injects_on_join` (`bytes=[27, 27]` on Interrupt provider) and `restart_agent_during_pending_cancel_clears_cancel_state` (`old pending cancel must NOT finalize on the restarted session`).
  - `mid_turn_restart_on_screen_provider_closes_turn_with_exit_and_records_next_turn` (`timed out waiting for: pre-restart turn closed with exit`).
- **Verification (`CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m23a-fix-be`, deleted after; `PATH` with `C:\msys64\mingw64\bin` first):**
  - `rustfmt --edition 2021 --check` on all 11 edited `.rs` files: exited 0.
  - `cargo clippy -p am-core -p am-engine --all-targets -- -D warnings`: exited 0 (0 warnings).
  - `cargo test -p am-engine --lib -- --test-threads=1`: **356 passed, 0 failed, 0 ignored**.
  - Integration binaries (`--test-threads=1`, at most 2 concurrent):
    - `cancel_flow`: **29 passed, 0 failed** (17 existing + 12 new for M23aR-1/3/4/5 and S2–S5)
    - `engine_extra`: **23 passed, 0 failed**
    - `engine_flow`: **14 passed, 0 failed**
    - `queue_flow`: **8 passed, 0 failed**
    - `composer_flow`: **11 passed, 0 failed**
    - `activity_flow`: **5 passed, 0 failed**
    - `assist_flow`: **17 passed, 0 failed**
    - `assist_updates_flow`: **15 passed, 0 failed**
    - `guardrails_extra`: **6 passed, 0 failed**
    - `resume_flow`: **15 passed, 0 failed**
    - `live_flow`: **7 passed, 0 failed**
