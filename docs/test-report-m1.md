# Test report: Milestone 1 (Features 1-3)

Tester, 2026-11-12. Build: workspace at 0.1.0 (debug), Windows 11, Claude Code 2.1.322 (Claude Pro login), rustc 1.89.
Tasks: M1-T01, M1-T02, M1-T03. No product code was changed. Never committed.

## Summary

| Result | Count |
|--------|-------|
| PASS | 12 |
| FAIL | 2 (F2.1 clear, F3.1/F1.3 on the `e2e_claude` run; see B1, B3) |
| PARTIAL / NOT TESTED | 6 items (all need a human at the GUI, or a real-Claude temp) |

`cargo test --workspace`: 116 passed, 0 failed, 0 ignored after fixes (B2 test un-ignored). `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo fmt --all -- --check`: clean.

Tests added by Tester:
- `crates/am-core/tests/core_contract.rs`: 22 tests (T01).
- `crates/am-engine/tests/engine_extra.rs`: 17 pass + 1 ignored (T02, real PTYs, a shell standing in for a CLI).

## Criteria

Legend: PASS / FAIL / NOT TESTED. "Fake" = fake provider (shell in a PTY). "Real" = real Claude Code.

| Code | Criterion | Result | How checked |
|------|-----------|--------|-------------|
| F1.1 | Create agent: name, folder, provider, model, role, goal | PASS (logic) / NOT TESTED (dialog by hand) | `core_contract`: every field round-trips through `registry.json`; invalid name/folder/provider refused; duplicate names get `-2`. `engine_extra`: invalid create gives `EngineEvent::Error` and adds nothing; edit survives restart. Form validation unit tests in am-app (existing). The dialog was not clicked: no input automation in this session. |
| F1.2 | Own PTY, user's subscription CLI, no API key | PASS | Real app launched, `lead` ran real `claude.exe` in a ConPTY (screenshot). Launch args contain no key; login is the user's Claude Pro. Fake: each agent has a distinct session (`every_agent_has_its_own_terminal...`). Not checked: process environment for absence of `ANTHROPIC_API_KEY` if the user had one set (the engine strips inherited `CLAUDE_*` vars only). |
| F1.3 | Live state: active/idle/archived, last tool, tokens, cost, context % | PASS (GUI + e2e example, B1 FIXED) | Real app: row showed `active`, last tool `Read`, 67.5k tokens, $0.16, context 7%; later `idle`. Telemetry file had SessionStart, UserPromptSubmit, 9 Pre/PostToolUse, Stop, 12 status lines. Archived state: fake engine tests. Observation: after restart the same row showed cost `$0.00` and last tool `n/a` while tokens stayed 68.3k (counters restart with the resumed CLI). |
| F1.4 | Archive and restore; list survives restart | PASS | Fake: `agents_survive_restart_archive_and_restore` (existing) + `archive_state_and_order_survive_reload`, `edit_agent_through_the_engine...`. Real: closed the app, relaunched with the same folder; log shows `spawn ... --resume <session id>` and the terminal showed the earlier conversation. Archive/restore buttons in the GUI: NOT TESTED. |
| F2.1 | One orchestrator per folder; start, message, clear agents | PASS (B3 FIXED: clear/restart/start/create by `agent-requests/`; fake provider) | One `lead` after create and after reopen (`reopening_a_floor_keeps_exactly_one_lead...`). Lead messages agents by id or display name (`lead_message_reaches_a_named_agent...`). Start = spawn requests (PASS, see F2.2). Clear exists only as the UI/engine command `ClearAgent`; no file the lead can write triggers it, and `PROTOCOL.md` does not mention it. |
| F2.2 | Temp from a request file, optional worktree, torn down on done | PASS (fake) / NOT TESTED (real Claude temp) | Existing worktree test + new: per-agent `spawn-requests` makes that agent the parent and report receiver; plain-folder temp torn down (folder, registry entry gone, report delivered); token cap stored; `.done`/`.failed` with reason. A temp driven by real Claude was not run (would need a prompt to the lead to write a request; skipped to save quota). |
| F2.3 | User switch for temps and cap | PASS (engine) / NOT TESTED (GUI switch) | Existing: off holds, on releases, cap 1. New: cap 2 allows two and holds the third; switch and cap saved, a held request survives restart. |
| F3.1 | Outbox file delivered to inbox, recipient woken | PASS (fake) / PASS (real, e2e example, B1 FIXED, 2 runs) | Fake: delivery, wake text printed in full, `.done` after the turn, note does not wake, two messages in one wake oldest first, mail left while the app was closed is delivered after restart, archived/self/unknown recipients refused with reason, broadcast skips archived and sender. Real: see B1. |
| F3.2 | Fields to, act, subject, body, work, reply-to; app adds id, sender, time | PASS | `core_contract`: all 8 acts, case-sensitive, optional fields omitted, stamp adds id/from/time/hops, an agent cannot spoof `from`/`id`/`time`, unicode body survives; engine: work and reply-to arrive unchanged, sender keeps the same-id copy in `.sent`. |
| F11.1 | Watch terminal live, type into it | watch PASS / type NOT TESTED | Screenshot shows live Claude output in the pane. Typing by hand not tested. |
| F11.2 | Event log (milestone 1 part) | PASS (B2 FIXED: `exit` logged on app stop) | `app-start`, `spawn`, `message`, `temp-start`, `temp-done`, `clear` present and chronological. `exit` missing when the app itself stops an agent (B2). |
| UI | Light theme, modal dialogs | NOT TESTED | Needs clicking; no input automation was available. |

## Bugs

### B1 (high) FIXED: start brief typed but never submitted in the `e2e_claude` run
- Repro: `cargo run -p am-engine --example e2e_claude -- <empty dir>` (model `claude-haiku-5-5`).
- Seen: the start prompt appears in Claude's input box and stays there. Telemetry has only SessionStart + status line, no UserPromptSubmit; tokens stay 0. The wake prompt (user message "ping") was never handled: `inbox/.done` empty, message left in `inbox`. The restart step then reports `RESUME shows earlier conversation: false`. The run timed out at "lead idle after start brief".
- Contrast: the real app (`cargo run -p am-app`, model `sonnet`, same folder type) submitted the start brief and worked, twice (also after restart).
- Suspect (not verified): `PtySession::inject` sleeps only 150 ms between the bracketed paste and Enter (`crates/am-term/src/session.rs:258`); a long paste may not be accepted by then, so Enter is lost. Model difference not excluded. Needs a few more runs on both models to know the rate.
- FIXED (Backend, 2026-11-12): `inject_line` now waits at least 300 ms, then until the terminal has been quiet 250 ms (cap 4 s) before Enter; the engine also sends one extra Enter if an injected prompt shows no UserPromptSubmit after 6 s. Verified: `cargo run -p am-engine --example e2e_claude` twice, both fully green (lead idle after start brief, wake handled, `inbox/.done` 1, `RESUME shows earlier conversation: true`).
- Also: while unsubmitted the agent stays `Active` indefinitely from the UI's point of view.

### B2 (low) FIXED: `exit` not logged when the app stops an agent
- Repro: ignored test `app_initiated_stops_are_logged_as_exit` (`cargo test -p am-engine --test engine_extra -- --ignored`). Archive an agent; `log.jsonl` has no `exit` for it.
- FIXED: `stop_session` now logs one `exit` event (`stopped_by: app`); the test is un-ignored and passes (covers archive; stop and temp teardown use the same path).
- Cause: `Floor::stop_session` (`floor.rs:394`) kills the process and logs nothing; only a natural exit logs `exit` (`floor.rs:711`). Same for temp teardown and stop.

### B3 (medium) FIXED: the orchestrator cannot clear or restart other agents
- Feature 2 says the orchestrator can "start, message and clear other agents". Messages and temp requests work. Clearing exists only as `EngineCommand::ClearAgent` used by the UI. There is no request file and `PROTOCOL.md` does not describe one, so a `lead` running in a terminal has no way to do it. Starting a non-temp agent has the same gap (only temps can be requested). - FIXED: new `agent-requests/` protocol (floor root or `agents/lead/agent-requests/`): `{"action":"clear|restart|start|create","agent":"<id or name>", ...}`. Results move to `.done`/`.failed` with a `.note.txt`. Documented in the generated `PROTOCOL.md`. Verified by `engine_extra`: `lead_can_clear_restart_start_and_create_agents_by_file`, `agent_request_for_unknown_or_lead_or_bad_json_is_failed_with_reason`, `protocol_md_documents_agent_requests`, plus 2 parser tests in `am-core/src/agentreq.rs`. Not tested with a real Claude lead.

### Observations (not bugs)
- Message ids are time (ms) + 6 random hex chars (24 bits). Two ids in the same millisecond collide with probability about 6e-8 per pair; a burst of 500 in one test collided about 0.5% of runs. A collision would overwrite an inbox file. Negligible now; widen the suffix if bursts are expected (broadcasts to many agents are stamped per recipient but go to different folders).
- Resumed session shows `$0.00` cost and `n/a` last tool until the next turn.
- Claude weekly limit was at 78% at the time of the run (under the 90% stop rule).

## Not tested (and why)
- Typing into the terminal by hand, modal dialogs, light theme, archive/restore/switch buttons: no input automation in this session.
- A temp driven by real Claude end to end.
- Antigravity (command unknown), macOS/Linux, temp crash recovery (milestone 7).
- Hook helper mode `agent-monitor hook <event>` ran for real inside the app run (telemetry lines present), so it is wired.
