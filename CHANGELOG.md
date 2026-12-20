# Changelog

All notable changes to **Agent Monitor** (desktop app) are documented in this file.
## [0.2.0] - 2026-12-20

Major desktop release adding **Move Folder to Its Own Window**, **Multi-Agent Workflow Creator & Editor (`AGENTS.md` / `savedconfig.md`)**, **Realtime Meeting Assist with bundled Vulkan Whisper**, **Prompt Cancel & Composer/Terminal Ergonomics**, **Session Resume Recovery**, **Windows Inno Setup Installer**, and **Popup/Reliability Hardening**.

### Multi-Window Floors (Move Folder to Its Own Window)
- **Per-Tab Menu & Detachable Folder Windows**: Added right-click and `⋯` menus on folder tabs (**Move to new window**, **Copy folder path**, **Show in Explorer**). Moving a background folder starts its floor without changing Main's saved active tab (`Engine::start_floor`).
- **Reduced Floor Window**: Each moved folder opens in its own independent window showing its agents, live terminal, composer, workflow flag pill, **Move back**, and **Open in main window ▸** (Board, Chat, Memory & Skills, Activity, etc.).
- **Cross-Window Isolation & Persistence**: Keyed terminals by `(FloorId, AgentId)`, scoped keyboard/paste/resize-drag/voice/PopOut events per window so input in one window never reaches another, and persisted per-folder window geometry & maximized state (`movedWindows` in `app.json`) with safe multi-monitor clamping.
- **Safe Rejoin, Close & Capture**: Closing a moved window rejoins the folder into its original tab slot in Main without stopping agents or recordings; closing the last visible Main tab cleanly rejoins a moved window; closing Main while moved windows are open prompts once to quit all; `AppCapture` hide-from-screen-sharing covers moved windows; single-instance focus matches the Main window title cleanly.

### Multi-Agent Workflow File (`AGENTS.md`) Creator, Editor & Auto-Replication
- **Missing-Workflow Detection & Persistent Sidebar Flag**: Detects root workflow files (`CLAUDE.md`, `AGENTS.md`, `.claude/CLAUDE.md`), shows a dismissible banner on the floor when missing or partially covered, and displays a persistent yellow `⚑` badge on the sidebar **Workflow** menu (keeping folder tabs uncluttered).
- **Structured Workflow Creator & Editor**: Create from a clean generic template or blank; edit `#`, `##`, and indented `###` sub-sections (List or Description modes, subtree move/delete) with 100% byte-exact round-trip for untouched sections, Markdown preview, SHA-256 disk-conflict detection with Reload/Compare, and atomic saves.
- **`.agentmonitor/savedconfig.md` Master & Multi-Provider Auto-Replication**: Automatically replicates existing root config or `.agentmonitor/savedconfig.md` to missing provider-needed files (`AGENTS.md`, `CLAUDE.md`, and `GEMINI.md` when a Gemini agent is on the floor) without overwriting diverged files. The Save Review modal shows live per-provider **"Read by"** reach, per-target checkboxes, and an optional queued re-read note for running agents.

### Realtime Meeting Assist & Bundled Vulkan Whisper Speech Engine
- **Live Streaming Transcription & Floor-Aware Assistant**: Added local Whisper streaming transcription (`StreamChunker` / `LivePass`) and a dedicated `meeting-assistant` agent (exempt from normal budget/breaker/temp caps) that produces live suggestions grounded in the task board, inbox, and agent states.
- **Detachable Always-on-Top Overlay & Screen-Share Hiding**: Detach live suggestions into a floating transparent always-on-top window with click-through Lock, remembered placement, and an optional **Hide from screen sharing** switch covering Main, moved windows, and the overlay.
- **Past Meetings & Notes Integration**: Added a **Suggestions** tab on past meetings ("Show in transcript"), carried pinned live suggestions into post-meeting notes, and added per-meeting assistant selection plus a local-only "Live transcript only" mode.
- **Vulkan Speech Engine Included by Default**: `scripts/package.ps1` now builds `am-app` with `--features am-app/vulkan` by default (`-NoSpeech` opts out), enabling local GPU transcription out of the box.

### Composer, Terminal & Tab Bar Improvements
- **Cancel Running Prompt**: Added a **Cancel** button in the composer with editable per-provider cancel keys (verified on Claude Code, Antigravity, OpenCode, OpenCode Go, and Codex), turn-end verification, `interrupted` activity logging, queue pause on cancel (lifted by user Send/Steer), user-prompt restoration into the input box, and safe re-queuing of agent messages.
- **Full-Width Responsive Composer & Chat**: Fixed wide-mode spacing (tools left, Send/Steer right, zero awkward gap) while keeping narrow-width toolbar wrapping so **Send** / **Steer** never clip or overlap across Floor, Detail, Pop-out, and Chat.
- **Instant Native Clipboard Paste**: Replaced the PowerShell clipboard subprocess with in-process native Windows clipboard reading (`clipboard-win` + `png`), eliminating the 500–1500 ms `Ctrl+V` delay for both text and pasted images.
- **Terminal Mouse-Wheel Scrolling for TUI CLIs**: Exposed `vt100` mouse protocol mode and encoding in `am-term` and forwarded SGR / X10 / UTF-8 wheel events to the PTY when mouse reporting is active (fixing scrolling in Claude Code), with `Shift+Wheel` reserved for local scrollback.
- **Simplified Folder Tab Status & Higher Limits**: Replaced the `● n` pill with a clean **Working / Idle** status indicator (with a ~3 s hold against flicker), raised max open folder tabs from 8 to **20** with a horizontally scrollable tab bar, and raised the max running temps cap to **15**.

### Session Recovery, Engine Hardening & Popup Fixes
- **Claude Code Session-Not-Found Fix & Manual Recovery**: Deferred `session-id` persistence until real conversation activity, cleared stale session IDs on `/clear` and `cwd`/`provider` edits, added one-shot automatic fallback to a fresh session on missing-session exit, and added **Start fresh** recovery actions in Floor, Detail, and Composer banners.
- **Eliminated Unexpected Console & File Explorer Popups**: Added `CREATE_NO_WINDOW` + null stdin across all non-interactive Windows subprocesses (`git` worktree ops, limits/login checks, outer login wrapper, demo checks) and guarded folder-open actions in tests/demo mode so no stray console or File Explorer window steals focus.
- **Engine Reliability**: Prevented repeated re-typing of interrupted/limit-blocked turns and excluded finished temps from 5-minute limit-check spam; made temp teardown non-blocking across engine ticks (`teardown.rs`); unified meeting-assistant delivery tracking (`SentUpdate`).

### Branding, Windows Installer & Shared Crates
- **New Logo & Windows Installer**: Redesigned the Agent Monitor app icon (runtime window/taskbar icon across all windows) and added an Inno Setup 6 Windows installer (`AgentMonitor-<version>-win-x64-setup.exe` + `.sha256`) alongside the portable `.zip` in `scripts/package.ps1`.
- **Shared Crates (for the browser edition in `web-app/`; desktop behaviour is unchanged)**:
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
