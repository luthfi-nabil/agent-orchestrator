# Changelog

All notable changes to **Agent Monitor** (desktop app) are documented in this file.

## [Unreleased]

### Shared crates (for the browser edition in `web-app/`; desktop behaviour is unchanged)
- `am-term`: raw PTY output tap with a bounded replay ring (`OutputStream`, `PtySession::subscribe_output`); POSIX process-group kill (`killpg`) for Linux; `libc` is a unix-only dependency.
- `am-core`: `AgentPatch.skipPermissions` now reads JSON `null` as "follow the provider/model setting" (omitted still means unchanged).
- `am-engine`: serde on the engine command/event API; `FileSecretStore` (ChaCha20-Poly1305 file) for non-Windows hosts; `keyring` is Windows-only.
- `AM_DATA_DIR`, when set and non-empty, moves the app data folder (the desktop app too); unset keeps the default paths.

## [0.1.0] - 2026-11-26

Initial desktop release of **Agent Monitor** (Rust core + Iced 0.14 UI, Windows x64).

### Core Engine & Agent Orchestration
- **Multi-agent floor & PTY runtime (`am-core`, `am-term`, `am-engine`)**: Create, edit, archive, restore, restart, clear, and permanently remove archived non-lead agents, each running in its own pseudo-terminal (`portable-pty` + `vt100` emulator) with Windows Job Object process-tree cleanup.
- **Orchestrator & Temp Agents**: Dedicated `lead` orchestrator per open folder that can message agents, manage `board.md`, issue `agent-requests` (`start`, `restart`, `clear`, `create`), and spawn short-lived temp agents (with optional git worktree isolation, user on/off switch, concurrency cap, and held-request controls).
- **Subscription CLI Providers (No API Keys)**: Native support for **Claude Code**, **Antigravity (`agy`)**, **Gemini CLI**, **OpenCode**, **OpenCode Go** (separate provider & filtered live `opencode models` list), **Codex**, **Cursor (`cursor-agent`)**, and **Custom** commands. Includes pre-launch login verification, brief-delivery proof, configurable `$models` argument placement, per-provider CLI environment variables, per-model **Skip Permissions** (default on for first run & newly discovered models), per-model **Ignore Limit**, and automatic folder trust pre-acceptance (e.g. `.claude.json`).

### Messaging, Queue, Composer & Shared Chat
- **File-Protocol Messaging & Outbox Reliability**: Structured JSON `outbox/` -> `inbox/` delivery with hop-limit protection, tolerant invalid-escape repair for unescaped Windows paths in outbox JSON, and automatic bounce notifications to senders on failed/refused deliveries.
- **Message Queue & Submit-Proof**: FIFO per-agent delivery queue surviving restarts with edit, cancel, reorder, copy prompt, pause/resume, retry, optional **non-blocking failed queue** mode (`queueContinueOnFailure`), and multi-signal submit-proof (hooks, screen busy transition, transcript appearance, and steer-join markers).
- **Composer & Attachments**: Docked per-agent composer with **Send** (queued) and **Steer** (immediate) modes, drag/paste/pick attachments (images, files, folders), and persisted per-agent & chat **prompt history** recall (Up/Down).
- **Shared Inbox (Chat)**: Dual-box floor chat (**You** and **Done reports**) with markdown rendering, threaded replies, recipient addressing, attachment previews, unread badges, and two-way sync with Ask Me card questions.

### Planning, Memory, Skills & Observability
- **Kanban Task Board & Plan Board**: `tasks.json` kanban (`todo`, `doing`, `blocked`, `done`) with auto-assigned ticket keys (configurable prefix), preserved assignees, read-only `board.md` viewer with revert protection, and **Ask Me** tab for `humanQA` decisions.
- **Per-Agent Memory & Skills**: `memory.md` (with protected Rules section and automatic size-cap archiving), `handoff.md` (newest 12 sections kept), raw archive viewer, summary-first context clearing, and per-agent skill install/list/remove.
- **Agent Activity Log & Event Log**: Per-agent filterable/searchable timeline of turns, tool calls, messages, queue deliveries, and guardrail events, plus floor-wide `log.jsonl` event log.
- **Guardrails & Usage Limits Meter**: Circuit breaker (loop/repeat detection with static-chrome filtering, error storms, overspend escalation `steer` -> `constrain` -> `stop`), rolling 5h/daily token budgets, live usage-limit meters (Claude, Antigravity model groups, OpenCode Go via `experimental.usage.limits`), and 3-second `fleet.json` status snapshots.

### Multi-Folder UI, Automations & Packaging
- **Multi-Folder Tab Bar**: Multiple independent project floors in tabs with persisted tab order/reopen-closed, combined tab notification badges, and pinned close buttons.
- **Automations & Connections**: Scheduled missions (with missed-while-closed pending Run Now / Skip), local `127.0.0.1` inbound webhooks with secret rotation/reveal, Windows Credential Manager secrets (`am-helper` / `agent-monitor secret run`), and `Ask me first` / `No approval` governance.
- **Hardening & Packaging**: Crash recovery, structured error codes/faults, single-instance guard, version stamping (`0.1.0`), and portable Windows package script (`scripts/package.ps1` producing `agent-monitor.exe` + `am-helper.exe`).
- **Meeting Recorder & Assist (Experimental / Optional)**: `am-media` crate with screen/audio capture and optional local Whisper (`--features whisper` / `--features vulkan`) behind default-off speech build flags.
