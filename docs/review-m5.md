# Milestone 5 Code Review — Guardrails + Monitoring (Card `AMN-21`)

- **Reviewer**: Reviewer (`worker-m5-review`)
- **Date**: 2026-11-15
- **Card**: `AMN-21` — Milestone 5 review: guardrails, usage limits, fleet status, event log, terminal selection/search
- **Scope**:
  - Pre-M5 refactor (`M5-B00`): `crates/am-engine/src/{floor.rs, runtime.rs, session.rs, clear.rs}`
  - Feature 8 (`M5-D02`, `M5-B01..B07`, `M5-F01..F02`): Circuit breaker (`F8.1a–i`), Token budgets (`F8.2a–g`), Fleet status (`F8.3a–c`), Subscription usage-limits meter (`F8.4a–f`), Orchestrator guardrail ask & banner (`F8.5`)
  - Feature 11 (`M5-B08..B09`, `M5-F03..F04`): Event log rotation, secret masking & viewer (`F11.2a–c`), Terminal text selection, copy & scrollback search (`F11.3`)
  - Verification & observations (`M5-T01..T03`): `docs/test-report-m5.md` (`OBS-M5-01`..`OBS-M5-05`)
- **Files inspected**:
  - `crates/am-core/src/{budget.rs, limits.rs, breaker.rs, fleet.rs, eventlog.rs, queue.rs, layout.rs, settings.rs}`
  - `crates/am-engine/src/{budget.rs, limits.rs, breaker.rs, guard.rs, fleet.rs, floor.rs, runtime.rs, session.rs, clear.rs, queue.rs, router.rs, spawner.rs, provider.rs, protocol.rs, api.rs, board.rs, engine.rs}`
  - `crates/am-app/src/{guard_map.rs, term.rs, engine_backend.rs, model.rs}`
  - `crates/am-app/src/screens/{guard_m5.rs, guardrails.rs, fleet.rs, eventlog.rs, floor.rs}`
  - `docs/{plan.md, architecture.md, spike-guardrails.md, spike-limits-meter.md, test-report-m5.md, review-m4.md}`

---

## Verdict: **APPROVE**

Milestone 5 is cleanly architected, well-tested (388 passing tests across the workspace with zero compiler warnings), and satisfies all 16 M5 tasks (`M5-D02`, `M5-B00..B09`, `M5-F01..F04`, `M5-T01..T03`) and all 28 lettered acceptance criteria (`F8.1a–i`, `F8.2a–g`, `F8.3a–c`, `F8.4a–f`, `F8.5`, `F11.2a–c`, `F11.3`).

There are **zero `must fix` blockers**. Seven non-blocking `later` findings (`M5-R1`..`M5-R7`, incorporating confirmed tester observations) are documented below with exact `file:line`, function names, and concrete fixes.

---

## 1. Compliance with `docs/architecture.md` (Pre-M5 Refactor & Module Boundaries)

| Requirement (`docs/architecture.md`) | Implementation | Verdict |
|---|---|---|
| Split `crates/am-engine/src/floor.rs` before adding M5 features (`M5-B00`) | `floor.rs` was reduced from 1,923 lines to **710 lines** by extracting `runtime.rs` (**814 lines**: PTY output, hooks, statusline, `opencode stats`, login/brief checks), `session.rs` (**493 lines**: agent spawn/archive/restore/restart, temps), and `clear.rs` (**235 lines**: 3-step context clear). | **PASS** |
| Each M5 feature in its own module with its own state struct held on `Floor` | `Floor` (`crates/am-engine/src/floor.rs:51-56`) holds `budgets: BudgetState` (`am-engine/src/budget.rs`), `limits: LimitsState` (`am-engine/src/limits.rs`), `breaker: BreakerTracker` (`am-core/src/breaker.rs` + `am-engine/src/breaker.rs`), `orch_banner_card` (`am-engine/src/guard.rs`), and writes `FleetSnapshot` via `am-engine/src/fleet.rs`. UI equivalents live in `am-app/src/guard_map.rs`, `screens/guard_m5.rs`, `screens/fleet.rs`, and `screens/eventlog.rs`. | **PASS** |
| Nothing new inside `Floor::update_runtime` | `Floor::update_runtime` (`crates/am-engine/src/runtime.rs:188-261`) remains pure runtime/telemetry extraction into `TurnOutcome` (`runtime.rs:170-185`: `tool_calls`, `tool_errors`, `call_usages`, `status_limits`, `turn_finished`, `context_cleared`) and delegates all guardrail side effects to `Floor::apply_guard_turn_outcome` (`crates/am-engine/src/guard.rs:89-123`). | **PASS** |
| Single-lock rule & channel rules | No `std::sync::Mutex` is held across `.await` or blocking I/O; background `/usage` polls run on `tokio::spawn` and report back via `LimitsPollDone` (`crates/am-engine/src/limits.rs:163-199`). | **PASS** |

---

## 2. Special Focus Audit

### 2.1 Secrets Never Logged (`F11.2c`)
- **On-disk `log.jsonl` masking**: Verified in `crates/am-core/src/eventlog.rs:87-144` (`register_mask`, `unregister_mask`, `masked`, `mask_value`, `mask_str`) and `append_rotating` (`eventlog.rs:162-177`). Whenever `spawner::build_env` (`crates/am-engine/src/spawner.rs:601-607`) passes an API key (because `allow_api_keys` is enabled) or generates a broker token, it registers the secret with `eventlog::register_mask`. Before serializing any `LogEvent` to `log.jsonl`, `append_rotating` calls `let clean = masked(event);` (`eventlog.rs:167`), which replaces every occurrence of any registered secret (4+ chars) with `"***"` across `time`, `agent`, and recursively through all `Value::String`, `Value::Array`, and `Value::Object` keys and values.
- **Finding (`M5-R1`, `later`)**: In `Floor::log` (`crates/am-engine/src/floor.rs:255-259`), `eventlog::append(&self.layout, &ev)` masks its own local copy for disk, but `self.emit(EngineEvent::Log(ev))` emits the **unmasked** `ev` to the live UI event stream. See `M5-R1` below for the 1-line fix.

### 2.2 API Key Variables Removed for the Limits Poller (`F8.4e`)
- **Verified**: In `crates/am-engine/src/limits.rs:495-507` (`run_usage_command`), every background `/usage` poll executes:
  ```rust
  for k in env_to_remove(false) {
      cmd.env_remove(k);
  }
  ```
  Passing `allow_api_keys = false` to `env_to_remove` (`crates/am-engine/src/spawner.rs:582-596`) unconditionally strips `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, and inherited `CLAUDE_*` variables—even if the user enabled `allowApiKeys` for agents on that provider.
- **Zero-turn & process safety**: `run_usage_command` sets `Stdio::null()` for stdin (`limits.rs:496`), sets `CREATE_NO_WINDOW` (`0x0800_0000`) on Windows (`limits.rs:505`), enforces a 20-second timeout (`POLL_TIMEOUT`, `limits.rs:512`), and both `parse_claude_usage_json` (`crates/am-core/src/limits.rs:349-351`) and `parse_agy_usage_json` (`am-core/src/limits.rs:470-472`) reject any response where `num_turns != 0` with `LimitStatus::Error`.

### 2.3 Atomic Writes (`F8.2e`, `F8.3a`, `F8.4f`)
- **Verified**:
  - `.agentmonitor/usage.json`: `UsageFile::save` (`crates/am-core/src/budget.rs:173-175`) calls `fsutil::atomic_write_json(&layout.usage(), self)`.
  - `.agentmonitor/fleet.json`: `FleetSnapshot::save` (`crates/am-core/src/fleet.rs:93-95`) calls `fsutil::atomic_write_json(&layout.fleet(), self)`.
  - `%APPDATA%\AgentMonitor\limits.json`: `LimitsFile::save` (`crates/am-core/src/limits.rs:253-255`) calls `fsutil::atomic_write_json(path, self)`.
  - `.agentmonitor/agents/<id>/queue.json`: `Queue::save` (`crates/am-core/src/queue.rs:248-250`) calls `fsutil::atomic_write_json`.
  - `.agentmonitor/settings.json`: `FloorSettings::save` (`crates/am-core/src/settings.rs:104-106`) calls `fsutil::atomic_write_json`.
- **Multi-tab `limits.json` note (`M5-R2`, `later`)**: Each open `Floor` owns a separate `LimitsState` (`crates/am-engine/src/floor.rs:53`) backed by the same machine-wide `limits.json`. See `M5-R2` below.

### 2.4 Lost-Update Risk on `tasks.json` for the Orchestrator Guard Card (`F8.5`)
- **Verified**: `Floor::create_orch_banner_card` (`crates/am-engine/src/guard.rs:417-432`) and `Floor::close_orch_banner_card` (`guard.rs:446-458`) both mutate `tasks.json` exclusively through `am_core::board::with_board(&self.layout, |b| ...)`. `with_board` acquires `.agentmonitor/tasks.json.lock`, reloads the latest `tasks.json` from disk, applies only the targeted card creation/question or status/answer mutation, and atomically writes `tasks.json` back before calling `self.scan_board()`. Concurrent agent edits to other cards in `tasks.json` are preserved.
- **Restart edge case (`M5-R3`, `later`)**: `orch_banner_card: Option<(String, PauseKind)>` (`crates/am-engine/src/floor.rs:56`) is not re-linked from `tasks.json` on `Floor::open`, so restarting the app while `lead` is paused creates a duplicate blocked card. See `M5-R3` below.

### 2.5 Breaker False Positives (`F8.1a–i`)
- **Verified safeguards**:
  - `loop` (`am-core/src/breaker.rs:230-259`) requires 5 consecutive identical `(tool_name, canonical_args_hash)` calls on `PreToolUse` and resets its streak immediately on trip so escalation requires another full streak.
  - `ping-pong` (`am-core/src/breaker.rs:292-350`) ignores `Act::Note` (`!counts_for_pingpong`) and resets the pair's unsolicited counter whenever any message between the pair carries `in_reply_to.is_some()`.
  - `repeat` (`am-core/src/breaker.rs:295-315, 353-390`) normalizes whitespace and requires 3 identical `(to, act, subject, body)` outbox messages in 10m or 5 identical non-empty screen tails at turn end.
  - Quiet decay (`am-core/src/breaker.rs:423-444`): `tick_decay` drops `Constrain -> Steer` and `Steer -> None` after 30 trip-free minutes (`DECAY_WINDOW_SECS = 1800`), never auto-decaying `Stop`.
- **Interrupt false-positive edge case (`OBS-M5-03` / `M5-R4`, `later`)**: `ClaudeProvider::parse_telemetry` (`crates/am-engine/src/provider.rs:522-529`) maps every `PostToolUseFailure` hook event to `Telemetry::ToolDone { name, error: true }` without filtering `is_interrupt: true`. See `M5-R4` below.

---

## 3. Disposition of Tester Observations (`OBS-M5-01` .. `OBS-M5-05`)

| Observation | Disposition | Analysis & Reference |
|---|---|---|
| **`OBS-M5-01`**: `fleet.json` schema uses `checkedAt`, `inboxWaiting`, `queueDepth`, and nested `budget: { limit, used, pct }` / `limit: { group, window, usedPct, resetsAt }` instead of flat fields in `plan.md` §3.9 | **Confirmed (Informational / Non-blocking)** | `crates/am-core/src/fleet.rs:13-53`, `crates/am-engine/src/fleet.rs:34-122`, and `PROTOCOL.md` (`crates/am-engine/src/protocol.rs:83-86`) all agree on the structured nested schema, which is cleaner and strictly more informative than the prose sketch in `plan.md` §3.9. No code change needed. |
| **`OBS-M5-02`**: `Constrain` sends `Act::Note` (`send_app_note` at `crates/am-engine/src/breaker.rs:59`) whereas `Stop` sends `Act::Inform` (`send_app_message` at `breaker.rs:79`) and `plan.md` §3.9 specifies `act: request` | **Confirmed (`later` — `M5-R5`)** | Because `send_app_note` writes `Act::Note`, `router.rs` holds it until the next wake (or 30m note flush) instead of waking an idle `lead` immediately when a worker is constrained. Tracked as `M5-R5`. |
| **`OBS-M5-03`**: `ClaudeProvider::parse_telemetry` (`crates/am-engine/src/provider.rs:522-529`) does not filter `"is_interrupt": true` on `PostToolUseFailure` | **Confirmed (`later` — `M5-R4`)** | `docs/spike-guardrails.md` §1 specifies that user-initiated interrupts (`is_interrupt: true`, pressing `Esc`) must not count as tool failures for `storm`. Tracked as `M5-R4`. |
| **`OBS-M5-04`**: `reconcile_inbox` (`crates/am-engine/src/queue.rs:417-420`) appends new message IDs into an existing trailing `Queued` `Messages` item, allowing a `lead` message to carry a held peer message through `ConstrainFilter` (`queue.rs:35`) | **Confirmed (`later` — `M5-R6`)** | `ConstrainFilter::allows` checks `i.message_ids.iter().any(|m| self.from_lead.contains(m))`. If a peer message is already queued in the trailing `Messages` item when `lead` sends a message, both message IDs share the item and are delivered together. Tracked as `M5-R6`. |
| **`OBS-M5-05`**: Terminal scrollback search uses `Ctrl+Shift+F` (`crates/am-app/src/term.rs:321-324`) instead of `Ctrl+F`, and the `"Find"` header button is present in the terminal drawer (`screens/floor.rs:711-716`) but omitted in the Floor screen's main terminal header (`screens/floor.rs:588-615`) | **Split: `Ctrl+Shift+F` Dismissed (By Design); Missing Floor Header `"Find"` Button Confirmed (`later` — `M5-R7`)** | Using `Ctrl+Shift+F` when the terminal canvas is focused is intentional and necessary so plain `Ctrl+F` (`0x06`) reaches the PTY (`term.rs:556-560`). Adding the `"Find"` button to the Floor screen's terminal header (`screens/floor.rs:595-608`) to match the drawer header (`floor.rs:711-716`) is tracked as `M5-R7`. |

---

## 4. Findings

### Must Fix (Blocking)

None.

### Later (Non-blocking; log as follow-up tasks)

| ID | Severity | Location (`file:line` & fn) | Problem / Concrete Scenario | Fix |
|---|---|---|---|---|
| **M5-R1** | `later` (low-med) | `crates/am-engine/src/floor.rs:255-259` (`Floor::log`) | `Floor::log` creates `let ev = LogEvent::new(kind, agent, data);`, calls `eventlog::append(&self.layout, &ev)` (which masks its own local copy at `am-core/src/eventlog.rs:167` before writing `log.jsonl`), and then calls `self.emit(EngineEvent::Log(ev))` with the **unmasked** `ev`. If a secret registered via `eventlog::register_mask` ever appears in a `LogEvent`'s `data`, it is masked on disk in `log.jsonl` (`F11.2c`), but the live `EngineEvent::Log` row pushed to the Event Log UI while the floor is open would contain the unmasked string until the log is reloaded from disk. | In `Floor::log` (`crates/am-engine/src/floor.rs:256`), mask the event once before both calls: `let ev = eventlog::masked(&LogEvent::new(kind, agent, data));`. |
| **M5-R2** | `later` (low-med) | `crates/am-engine/src/floor.rs:53, 109` (`Floor::open`) & `crates/am-engine/src/limits.rs:78-115, 211-265` (`Floor::tick_limits`, `set_limit_warn_pct`, `set_limit_pause_pct`) | Each open `Floor` owns an independent in-memory `LimitsState` loaded from `%APPDATA%\AgentMonitor\limits.json` at `Floor::open`. When multiple folder tabs are open at once (`plan.md` §3.9: *"in every open tab"*), changing `warn_pct`/`pause_pct`, clicking `Resume anyway`, or completing a `/usage` poll in tab A saves `limits.json` from tab A's memory, while tab B neither reloads `limits.json` nor shares `LimitsState`—and tab B's next poll or threshold edit overwrites `limits.json` with tab B's older in-memory copy. | Share `Arc<Mutex<LimitsFile>>` (or a shared `LimitsCache` analogous to `LoginCache` in `crates/am-engine/src/floor.rs:47`) across all floors in `Engine`, or reload `LimitsFile::load(&self.limits.path)` before merging/saving in `apply_limits_poll` and `tick_limits`. |
| **M5-R3** | `later` (low) | `crates/am-engine/src/guard.rs:356-380, 405-439` (`Floor::sync_orch_banner`, `Floor::create_orch_banner_card`) | `Floor::orch_banner_card: Option<(String, PauseKind)>` (`crates/am-engine/src/floor.rs:56`) is in-memory only and starts as `None` on `Floor::open`. If the app restarts while `lead` has a persisted `PauseKind::Budget` or `PauseKind::Limit` in `lead/queue.json`, `sync_orch_banner` sees `self.orch_banner_card == None` and calls `create_orch_banner_card`, creating a **second** duplicate `"Orchestrator paused: ..."` blocked card in `tasks.json`. | In `create_orch_banner_card` (or at the start of `sync_orch_banner` when `self.orch_banner_card.is_none()`), check `Board::load(&self.layout)` for an existing non-`Done` card assigned to `lead` whose title starts with `"Orchestrator paused: "` and has an open question from `"app"`, and reuse its `(card.id, kind)` instead of creating a new card. |
| **M5-R4** (`OBS-M5-03`) | `later` (low-med) | `crates/am-engine/src/provider.rs:522-529` (`ClaudeProvider::parse_telemetry`) | `ClaudeProvider::parse_telemetry` maps every `"PostToolUseFailure"` hook event to `Telemetry::ToolDone { name, error: true }` without checking `p.get("is_interrupt").and_then(Value::as_bool) == Some(true)`. Per `docs/spike-guardrails.md` §1, pressing `Esc` (either by the user in the terminal or during forced-interrupt delivery) emits `PostToolUseFailure` with `is_interrupt: true`, which should not count toward the 8-failure `storm` breaker threshold. | In `ClaudeProvider::parse_telemetry` (`crates/am-engine/src/provider.rs:522`), check `if p.get("is_interrupt").and_then(Value::as_bool) == Some(true) { return vec![]; }` before emitting `Telemetry::ToolDone { name, error: true }`. |
| **M5-R5** (`OBS-M5-02`) | `later` (low) | `crates/am-engine/src/breaker.rs:58-67` (`Floor::apply_breaker_trip`) | On a `BreakerLevel::Constrain` trip for a non-`lead` agent, `apply_breaker_trip` calls `self.send_app_note(LEAD_ID, &subject, &body)` (`Act::Note`), whereas `BreakerLevel::Stop` (`breaker.rs:79`) calls `self.send_app_message` (`Act::Inform`) and `plan.md` §3.9 specifies `act: request`. Because `Act::Note` does not wake an idle recipient for up to 30 minutes, `lead` is not immediately woken to intervene when a worker is constrained. | Change `self.send_app_note(LEAD_ID, &subject, &body)` at `crates/am-engine/src/breaker.rs:59` to `self.send_app_message(LEAD_ID, &subject, &body)` (or add a helper that sends `Act::Request` from `"app"`). |
| **M5-R6** (`OBS-M5-04`) | `later` (low) | `crates/am-engine/src/queue.rs:31-38, 417-420` (`ConstrainFilter::allows`, `Floor::reconcile_inbox`) | When an agent is at `BreakerLevel::Constrain`, `reconcile_inbox` (`queue.rs:417-420`) still appends newly arrived inbox message IDs into an existing trailing `Queued` `Messages` item. If a peer agent's message is waiting in that trailing `Messages` item and `lead` sends a message, `lead`'s message ID is appended to the same `QueueItem`; `ConstrainFilter::allows` (`i.message_ids.iter().any(|m| self.from_lead.contains(m))`) then returns `true` and delivers the combined wake containing both `lead`'s message and the held peer message. | In `Floor::reconcile_inbox` (`crates/am-engine/src/queue.rs:417`), only merge a message into the trailing `Queued` `Messages` item if both have the same `from == LEAD_ID` status (or require `.all(|m| self.from_lead.contains(m))` in `ConstrainFilter::allows` while splitting `lead` and non-`lead` `Messages` queue items). |
| **M5-R7** (`OBS-M5-05`) | `later` (low) | `crates/am-app/src/screens/floor.rs:588-615` (`terminal_pane`) | The live terminal drawer header (`crates/am-app/src/screens/floor.rs:711-716`) includes a `"Find"` button (`Message::TermFindOpen`), but the main Floor screen's terminal header (`floor.rs:588-615`) only has `"Clear"` and `"Open detail ↗"` (relying on `Ctrl+Shift+F` in the footer). | Add `btn_sm(&t, "Find", Btn::Ghost, Some(Message::TermFindOpen))` to the header row in `crates/am-app/src/screens/floor.rs:596` to match `drawer`. |

---

## 5. Acceptance Criteria Verification (`F8.1a–i`, `F8.2a–g`, `F8.3a–c`, `F8.4a–f`, `F8.5`, `F11.2a–c`, `F11.3`)

| Criterion | Status | Evidence (`file:line`) |
|---|---|---|
| **F8.1a** Loop rule (5 identical tool+input calls in a row) | **PASS** | `crates/am-core/src/breaker.rs:146-184, 230-259` (`canonical_args_hash`, `on_tool_call`) |
| **F8.1b** Storm rule (8 failed tool calls in 10m) | **PASS** | `crates/am-core/src/breaker.rs:262-289` (`on_tool_result`) |
| **F8.1c** Repeat rule (3 identical outbox msgs in 10m or 5 identical turn-end screens) | **PASS** | `crates/am-core/src/breaker.rs:295-315, 353-390`; `crates/am-engine/src/breaker.rs:116-165` |
| **F8.1d** Spend rule (>400k counted tokens in 10m) | **PASS** | `crates/am-core/src/breaker.rs:393-420` (`on_tokens`) |
| **F8.1e** Ping-pong rule (6 msgs in 10m without `in_reply_to`, notes excluded, both trip) | **PASS** | `crates/am-core/src/breaker.rs:292-350`; `crates/am-engine/src/router.rs:134-136` |
| **F8.1f** `steer` level: forced mid-turn delivery (`QueueSource::App`) + `breaker` log | **PASS** | `crates/am-engine/src/breaker.rs:36-50`; `crates/am-engine/src/queue.rs:163-196` |
| **F8.1g** `constrain` level: queue filter (`User` + `App` + `lead`) + `PauseKind::Constrain` | **PASS** | `crates/am-engine/src/breaker.rs:51-68`; `crates/am-engine/src/queue.rs:17-50, 79-97` |
| **F8.1h** `stop` level: `sess.kill()`, `PauseKind::BreakerStop`, user restart clears | **PASS** | `crates/am-engine/src/breaker.rs:69-88`; `crates/am-engine/src/session.rs:274-289` |
| **F8.1i** 30m quiet decay (`constrain -> steer -> none`); `Covers` column in S7 | **PASS** | `crates/am-core/src/breaker.rs:423-444`; `crates/am-app/src/screens/guard_m5.rs:690-764` |
| **F8.2a** Counted tokens = `input + output + cache_creation` (`cache_read` excluded) | **PASS** | `crates/am-core/src/budget.rs:31-35` (`CallUsage::counted_tokens`) |
| **F8.2b** Deduplication by `callId` (`message.id` / `requestId`) across streaming updates | **PASS** | `crates/am-core/src/budget.rs:220-273` (`UsageFile::record_call`); `crates/am-engine/src/provider.rs:554-608` |
| **F8.2c** `Rolling5h` (default) and `Daily` (local `00:00`) periods | **PASS** | `crates/am-core/src/budget.rs:15-29, 180-217` (`window_start`) |
| **F8.2d** 80% warn log (`budget`), 100% turn finishes then `PauseKind::Budget` | **PASS** | `crates/am-engine/src/budget.rs:188-277` (`evaluate_budgets`) |
| **F8.2e** Persisted in `.agentmonitor/usage.json` (7d prune) + `log.jsonl` replay fallback | **PASS** | `crates/am-core/src/budget.rs:157-177, 298-303`; `crates/am-engine/src/budget.rs:41-94` |
| **F8.2f** `Resume until window clears` vs `Raise to X and resume` (`+50%` agent / `+25%` floor) | **PASS** | `crates/am-engine/src/guard.rs:248-348`; `crates/am-app/src/screens/guard_m5.rs:390-431, 909-991` |
| **F8.2g** Providers without token counts show `budgeted by limits meter` or `not budgeted` | **PASS** | `crates/am-app/src/screens/guard_m5.rs:556-602`; `crates/am-app/src/screens/fleet.rs:483-494` |
| **F8.3a** `.agentmonitor/fleet.json` atomically written every 3s + `PROTOCOL.md` reference | **PASS** | `crates/am-core/src/fleet.rs:93-95`; `crates/am-engine/src/fleet.rs:15-122`; `protocol.rs:83-86` |
| **F8.3b** S14 Fleet status: 5 tiles, limits strip, 10 sortable columns, `▣` / `↗` drawers | **PASS** | `crates/am-app/src/screens/fleet.rs:17-60, 208-567` |
| **F8.3c** Stale warning banner in S14 when `fleet.json` > 10s old | **PASS** | `crates/am-app/src/model.rs:1388-1399`; `crates/am-app/src/screens/fleet.rs:237-250` |
| **F8.4a** Claude Code `rate_limits` read from statusline JSON on every reply | **PASS** | `crates/am-core/src/limits.rs:259-325`; `crates/am-engine/src/limits.rs:132-160` |
| **F8.4b** Background `/usage` poller for Claude & Antigravity (`num_turns == 0`) | **PASS** | `crates/am-core/src/limits.rs:327-490`; `crates/am-engine/src/limits.rs:433-539` |
| **F8.4c** Poll cadence: startup (if >5m), 15m active, never idle, Refresh button (60s cooldown) | **PASS** | `crates/am-core/src/limits.rs:19-28`; `crates/am-engine/src/limits.rs:78-130, 163-209` |
| **F8.4d** Warn at 80%, `PauseKind::Limit` at 90% (Antigravity per model group), auto-resume on reset | **PASS** | `crates/am-core/src/limits.rs:158-215`; `crates/am-engine/src/limits.rs:267-426` |
| **F8.4e** API keys stripped (`env_to_remove(false)`), `CREATE_NO_WINDOW`, 20s timeout | **PASS** | `crates/am-engine/src/limits.rs:495-539`; `crates/am-engine/src/spawner.rs:582-596` |
| **F8.4f** Cached in `%APPDATA%\AgentMonitor\limits.json`; other providers show `not reported` | **PASS** | `crates/am-core/src/limits.rs:220-256`; `crates/am-app/src/screens/guard_m5.rs:219-258, 364-388` |
| **F8.5** Orchestrator paused/stopped: `tasks.json` blocked card + top banner on all screens | **PASS** | `crates/am-engine/src/guard.rs:354-518`; `crates/am-app/src/screens/guard_m5.rs:994-1060`; `app.rs:986-995` |
| **F11.2a** S9 Event log: newest-first, 6 kind groups, agent/time/search filters, live tail, export | **PASS** | `crates/am-app/src/screens/eventlog.rs:20-250, 304-655` |
| **F11.2b** `log.jsonl` rotates at 10 MB into `log.1.jsonl..log.3.jsonl`; `All files` reads rotated | **PASS** | `crates/am-core/src/eventlog.rs:14-18, 162-203`; `crates/am-app/src/model.rs:1123-1164` |
| **F11.2c** Secret values masked with `"***"` before writing `log.jsonl` | **PASS** | `crates/am-core/src/eventlog.rs:87-144, 167`; `crates/am-engine/src/spawner.rs:601-607` (see `M5-R1` for live event stream) |
| **F11.3** Terminal mouse drag selection, `Ctrl+C`/`Ctrl+Shift+C`/right-click copy, search bar | **PASS** | `crates/am-app/src/term.rs:133-198, 240-325`; `crates/am-app/src/screens/floor.rs:627-696` |
