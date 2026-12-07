# Backend Developer, 2026-11-12

All Milestone 1 backend tasks (M1-B01 to M1-B11) are done. `cargo test` for am-core, am-term, am-engine and `cargo clippy -D warnings` are green; `cargo fmt` applied.

## Done
- M1-B01 workspace scaffold. Frontend told as soon as it built.
- M1-B02 spike: `app\docs\spike-claude-pty.md`. Hook and status-line fields verified against Claude Code 2.1.322, plus `--settings`, `--add-dir`, `--append-system-prompt-file`, `--resume`, `/clear`.
- M1-B03 `am-term`: ConPTY session, vt100 grid with scrollback (`Snapshot`, `full_text`), key encoder, terminal-query replies, `env_remove`. 7 tests. Decision: in-house canvas widget by Frontend over `am_term::Snapshot` (`iced_term` not used); `vt100` chosen over `alacritty_terminal` (plain data grid, no API churn).
- M1-B04/B05 `am-core`: layout, atomic writes, registry (create/edit/archive/restore/remove, agent folders with identity/memory/handoff), message schema + validation + stamping + `.sent`/`.failed`, settings, event log, spawn request parsing. 22 tests.
- M1-B06 provider trait, Claude adapter (launch line, `provider-settings.json`, telemetry parser), generic adapter, `hook::run` helper.
- M1-B07 supervisor (`Floor`): start/stop/archive/restore/restart, restore at open, Windows Job Object, `EngineCommand`/`EngineEvent`, `EngineHandle`.
- M1-B08 router: outbox to inbox, broadcast, hop limit (8), wake queue with idle + typing guard, `note` batching (30 min timer), `.done` after the turn.
- M1-B09 orchestrator `lead` created per floor, generated `PROTOCOL.md`, `ClearAgent` (inject `/clear` then start brief; restart for generic).
- M1-B10 temps: spawn-request watcher (root + per agent), switch + cap, git worktree (fallback to plain folder), brief on start, teardown on `done`, `.done`/`.failed` with reason, held requests with start/discard.
- M1-B11 event log: app-start, spawn, exit, message, wake, clear, temp-start, temp-done.
- Tests: 14 integration tests in `crates\am-engine\tests\engine_flow.rs` (real PTYs, a shell standing in for a CLI). Real Claude end to end: `cargo run -p am-engine --example e2e_claude -- <empty dir>`.

## Open / not verified
- `agent-monitor hook <event>` must be wired in `am-app` main (Frontend): call `am_engine::hook::run(event)` and exit with its code. Messaged.
- Watchers poll every 250 ms (engine tick x5) instead of `notify`; plan allowed a poll fallback. `notify` dependency dropped.
- Antigravity not tried (command unknown); generic adapter only.
- `tokenCap` of a temp is stored, not enforced (milestone 4).
- Not run: macOS/Linux, a temp driven by real Claude end to end, temp restart recovery (M7).
