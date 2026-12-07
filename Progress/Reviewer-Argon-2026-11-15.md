# Progress — Reviewer (`worker-m4-rereview-argon`) — 2026-11-15

## Scope
- Re-review Milestone 4 fixes (card `AMN-20`: `M4-R1..R4`, `R4.1..R4.6`, `Q4`, and `support_for` provider aliases).
- Review Claude Code trust-dialog handling (`F15.6` / card `AMN-23` / `R0.2`) in `crates/am-engine/src/trust.rs`, engine wiring, and UI settings.

## Verdicts
- **Milestone 4 (`AMN-20`):** **APPROVE**
- **F15.6 Trust Dialog (`AMN-23`):** **APPROVE**
- **New Findings:** 4 non-blocking findings (`M4-RR1`..`M4-RR3` low, `M4-RR4` info), 0 blocking defects.

## Summary of Verification
1. **M4-R1..R4 & R4.1..R4.6 & Q4:**
   - **M4-R1 (Fixed):** `ClearFlow.started` (`crates/am-engine/src/runtime.rs:94-102`) starts counting `clear_summary_timeout` only when the summary prompt reaches `ItemState::Delivered` (`crates/am-engine/src/clear.rs:112-115`), verified by `m4_fix::busy_agent_still_gets_its_summary_turn_after_the_timeout_would_have_passed`.
   - **M4-R2 (Fixed):** Stopped agents run `Floor::clear_stopped` (`crates/am-engine/src/clear.rs:59-72`), deleting `telemetry/session-id` so the next launch starts fresh without queueing an un-runnable `/clear`; full queues use `Queue::add_forced` (`crates/am-core/src/queue.rs:229-234`) for both the summary prompt and `QueueItem::clear()`; paused queues stamp `"context clear requested"` via `stamp_clear_requested` (`crates/am-core/src/memory.rs:450-456`) and queue `QueueItem::clear()` at index 0.
   - **M4-R3 & R4.5 (Fixed):** `EngineEvent::Clear(ClearEvent)` (`crates/am-engine/src/api.rs:303-321`) reports `Summary`, `Reset`, `Brief`, and `Done` stages with `result: Option<String>`; `App::apply_clear` (`crates/am-app/src/app.rs:954-990`) drives `ClearDialog` strictly from engine events without any 4-second wall timer.
   - **M4-R4 (Fixed):** `Floor::finish_clear` (`crates/am-engine/src/clear.rs:223`) places `QueueItem::clear()` at the front of the queue (`add_forced(.., true)`) ahead of work that arrived during the summary turn, and `Floor::update_runtime` (`crates/am-engine/src/runtime.rs:255-260`) places the post-clear start brief at the front once the clear hook fires.
   - **R4.1, R4.2, R4.6, Q4, Leftover B (Fixed):** Manual real-Claude runs recorded in `docs/test-report-m4.md:53-75`; skill limit unit tests added in `crates/am-core/src/skills.rs:277-341`; folder picker (`rfd::AsyncFileDialog`) wired in `crates/am-app/src/screens/skills.rs:80` and `crates/am-app/src/app.rs:1322-1338`; `support_for` accepts `"claude" | "claude-code" | "claude_code"` (`crates/am-core/src/skills.rs:34-42`).
2. **F15.6 Trust Dialog (`AMN-23` / `R0.2`):**
   - `crates/am-engine/src/trust.rs:1-235` normalizes Windows paths into both native and forward-slash spellings (`folder_keys`), merges only `projects["<key>"].hasTrustDialogAccepted = true` (`merge`), leaves unparseable `.claude.json` untouched, writes to a sibling temp file and re-checks `(modified, len)` before atomic rename with up to 8 retries (`mark_trusted_hooked`), and writes a one-time `.claude.json.am-backup`.
   - Wired into `Floor::start_session_now` (`crates/am-engine/src/session.rs:302-324`), persisted in `app.json` (`crates/am-engine/src/engine.rs:497-513`), and exposed on the Providers screen (`crates/am-app/src/screens/providers.rs:190-213`).
3. **New Non-blocking Findings (`M4-RR1..RR4`):**
   - `M4-RR1` (low): `crates/am-engine/src/runtime.rs:256-259` uses `queue.add_front` instead of `queue.add_forced(..., true)` for the post-clear start brief, which can be refused if the queue has 100 open items.
   - `M4-RR2` (low): `crates/am-engine/src/clear.rs:228-232` emits `ClearStage::Done` immediately in the non-inject restart branch instead of emitting `Reset` and waiting for brief delivery.
   - `M4-RR3` (low): `crates/am-engine/src/trust.rs:110-131` does not call `fs::create_dir_all(dir)` before writing the temp file and does not retry transient `PermissionDenied` on Windows `fs::rename`.
   - `M4-RR4` (info): Unused import `Provider` in `crates/am-engine/src/runtime.rs:7`.

## Deliverables Updated
- Appended section `## Re-review 2026-11-15 (Gemini Argon)` to `D:\Koding\AgentMonitor\app\docs\review-m4.md`.
- Wrote `D:\Koding\AgentMonitor\Progress\Reviewer-Argon-2026-11-15.md`.


---

# Progress — Reviewer (`worker-m5-review`) — 2026-11-15

## Scope
- Code review of Milestone 5 (Guardrails + Monitoring, Features 8 & 11, card `AMN-21`) against `app/docs/plan.md` (`M5-D02`, `M5-B00..B09`, `M5-F01..F04`, `M5-T01..T03`, section 3.9, and all 28 acceptance criteria `F8.1a–i`, `F8.2a–g`, `F8.3a–c`, `F8.4a–f`, `F8.5`, `F11.2a–c`, `F11.3`) and `app/docs/architecture.md`.
- Confirm or dismiss `OBS-M5-01..05` in `app/docs/test-report-m5.md`.

## Verdict
- **Milestone 5 (`AMN-21`):** **APPROVE**
- **Must-fix blockers:** 0
- **Later (non-blocking) findings:** 7 (`M5-R1`..`M5-R7`)

## Summary of Review
1. **Architecture & Pre-M5 Refactor (`M5-B00`):**
   - `crates/am-engine/src/floor.rs` split cleanly into `floor.rs` (710 lines), `runtime.rs` (814 lines), `session.rs` (493 lines), and `clear.rs` (235 lines).
   - Each M5 feature lives in its own module with its own state struct held on `Floor` (`BudgetState` in `am-engine/src/budget.rs`, `LimitsState` in `am-engine/src/limits.rs`, `BreakerTracker` in `am-core/src/breaker.rs` + `am-engine/src/breaker.rs`, `guard.rs`, `fleet.rs`).
   - `Floor::update_runtime` (`crates/am-engine/src/runtime.rs:188-261`) remains pure telemetry extraction into `TurnOutcome` and delegates guardrail enforcement to `Floor::apply_guard_turn_outcome` (`crates/am-engine/src/guard.rs:89-123`).
2. **Special Focus Areas:**
   - **Secrets never logged (`F11.2c`):** `eventlog::register_mask` and `eventlog::masked` (`crates/am-core/src/eventlog.rs:87-144, 167`) scrub registered API keys and broker tokens with `"***"` before writing `log.jsonl`. Logged `M5-R1` (`later`) because `Floor::log` (`crates/am-engine/src/floor.rs:255-259`) emits the unmasked `LogEvent` to the live UI `EngineEvent::Log` stream.
   - **API key removal in `/usage` poller (`F8.4e`):** `run_usage_command` (`crates/am-engine/src/limits.rs:499-501`) strips all `API_CREDENTIAL_VARS` via `env_to_remove(false)` even when `allow_api_keys` is enabled, uses `CREATE_NO_WINDOW` and `Stdio::null()`, enforces a 20s timeout, and rejects `num_turns != 0`.
   - **Atomic writes (`F8.2e`, `F8.3a`, `F8.4f`):** `UsageFile::save`, `FleetSnapshot::save`, `LimitsFile::save`, `Queue::save`, and `FloorSettings::save` all use `fsutil::atomic_write_json`. Logged `M5-R2` (`later`) for sharing or reloading `LimitsFile` across multiple open floor tabs.
   - **Lost-update safety on `tasks.json` (`F8.5`):** `create_orch_banner_card` (`crates/am-engine/src/guard.rs:417-432`) and `close_orch_banner_card` (`guard.rs:446-458`) use `am_core::board::with_board` under `.agentmonitor/tasks.json.lock`. Logged `M5-R3` (`later`) to recover `orch_banner_card` on `Floor::open` so app restart while `lead` is paused does not create a duplicate blocked card.
   - **Breaker false positives (`F8.1a–i`):** Confirmed `OBS-M5-03` as `M5-R4` (`later`): `ClaudeProvider::parse_telemetry` (`crates/am-engine/src/provider.rs:522-529`) does not filter `"is_interrupt": true` on `PostToolUseFailure`.
3. **Tester Observations (`OBS-M5-01..05`):**
   - `OBS-M5-01`: Confirmed (informational / non-blocking — `fleet.json` matches `PROTOCOL.md`).
   - `OBS-M5-02`: Confirmed (`M5-R5`, `later` — `Constrain` uses `send_app_note` at `crates/am-engine/src/breaker.rs:59` instead of `send_app_message`).
   - `OBS-M5-03`: Confirmed (`M5-R4`, `later` — `PostToolUseFailure` `is_interrupt` check in `provider.rs:522-529`).
   - `OBS-M5-04`: Confirmed (`M5-R6`, `later` — `reconcile_inbox` trailing `Messages` merge vs `ConstrainFilter` at `crates/am-engine/src/queue.rs:35, 417-420`).
   - `OBS-M5-05`: `Ctrl+Shift+F` dismissed (intentional so `Ctrl+F` reaches the PTY); missing `"Find"` button in Floor screen terminal header (`crates/am-app/src/screens/floor.rs:588-615`) confirmed (`M5-R7`, `later`).

## Deliverables Updated
- Wrote `D:\Koding\AgentMonitor\app\docs\review-m5.md`.
- Appended M5 review summary to `D:\Koding\AgentMonitor\Progress\Reviewer-Argon-2026-11-15.md`.
