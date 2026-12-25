# Changelog

All notable changes to **Agent Monitor** (desktop app) are documented in this file.

## [0.2.3] - 2026-12-25

Feature release. It adds **Remote control bots for Telegram, Discord, and Slack (Connections)**, **Open preview** for finished AI PRD drafts, and excludes handed-off agents from five-minute usage-limit checks.

### Remote Control Bots (Telegram, Discord, Slack)
- **Connections & Manage access screens**: App-wide **Settings → Connections** (works even with no project tab open) with setup guides, masked credential entry (`BotSecret`, excluded from undo history), **Test connection**, **Replace**, **Remove**, per-platform **Enable/Disable**, **Disable all**, and **Manage access** allow-list management.
- **In-process runtime & sealed storage**: Dedicated `bot-storage` and `bot-network` threads inside `am-engine` with outbound-only connections (no new listening port). Credentials are stored in dedicated `SecretStore` slots (`bot/...`, unreachable from `am-helper` and agent environments), and `connections.json` is sealed with HMAC-SHA256 alongside a rotating `audit.jsonl` log.
- **DM-only allow-list & identity binding**: Empty allow-lists reject all commands; unknown senders receive only their own User ID at most once per hour. Supports User ID (recommended), Username (5-minute confirmation with takeover protection), and Telegram one-use self-contact Phone verification. Groups, channels, MPIMs, and bots are rejected.
- **View & Operator commands**:
  - **View**: `/projects`, `/use`, `/agents`, `/agent`, `/board`, `/limits`, `/usage`, `/queue`, `/help`. Local read commands and `/cancel` produce zero queue, job, or PTY writes.
  - **Operator** (requires explicit risk acknowledgement): `/send`, `/ask`, `/summary`, `/cancel`. Submissions enqueue idle-only user prompts (4,000 UTF-8 byte cap, never `Steer` or permission bypass).
  - **Correlated replies (US-6)**: Agent replies with matching `in_reply_to` route back to the originating DM with safe attachment basenames (no file uploads).
- **Slack Socket Mode (L4)**: Uses live WebSocket receipt timestamps and `envelope_id` + invocation-fingerprint deduplication without opening a "Working…" modal (`views.open`).

### AI Assisted PRD Generation
- **Open preview when the draft is ready (AMN-193)**: The page now shows an **Open preview** button when the draft is finished. You no longer have to go back to the PRD list to find it. If the review was cancelled or failed, the button opens the draft the writer made.

### Usage Limits
- **Handed-off agents excluded (AMN-208)**: Agents that have already been handed off (`handed_off_to` set) are skipped during five-minute provider usage-limit polling.

### Known Issues & Verification Status
- **Offline-verified vs. user-live-pending**: All offline acceptance criteria (AC-1.1 through AC-7.3), security review checks, and offline gates passed using fake/loopback transports, isolated temporary app data, and a real `cmd.exe` PTY (`docs/test-report-m28.md` PASS offline; `docs/review-m28.md` MERGE-READY). Live end-to-end verification against real Telegram, Discord, and Slack accounts is pending user testing.
- **Same-account Windows Credential Manager (AMN-205)**: Because bots run in-process in v0.2.3, other programs running under the same Windows user account can deliberately read Windows Credential Manager entries. Disclosed on the Connections setup screen and in `docs/connections.md`.
- **Strict reply prose sanitizer**: Agent replies containing `/`, `%`, `=`, `$`, `` ` ``, or `word.ext` substrings are replaced with `[withheld for privacy]` to prevent accidental path or secret disclosure.

## [0.2.2] - 2026-12-24

Feature release. It adds **AI review of workflow files and PRDs**, **AI Assisted PRD Generation**, **PRD template subsections**, **board drag and drop**, **undo and redo in text boxes**, and an **Agents list that scrolls both ways**. It also fixes a queued message that could be typed too early after a restart, makes the installer say why it refuses a folder, and stops inherited `*_TOKEN` variables from reaching agents.

### AI Review of Workflow Files and PRDs
- **Review with AI**: The workflow editor and the PRD editor have a **Review with AI** button. The PRD list has it on each row. Each review has a **Provider** and a **Model** dropdown, filled from the Providers settings. Your last choice is remembered after a restart.
- **Run by a temporary agent**: Each review runs in a temp agent that uses your own subscription CLI. The temp works in `.agentmonitor\ai-jobs\`. While it runs, the panel shows the elapsed time and **Cancel**. **Cancel** stops the temp.
- **Checks before a run**: A provider that is not logged in, or a model that is not in its list, disables **Review** and gives the reason. A usage window at 90% or more shows a warning. At 100% the review is refused and the reset time is shown.
- **One PRD review at a time**: A second PRD review in the same folder is refused while one runs. A workflow review can run at the same time.
- **Read-only reports**: A report covers gaps, unclear or untestable requirements, missing acceptance criteria, conflicts with the board, risks and suggestions. A suggested rewrite loads into the editor as an unsaved draft with a diff. Nothing is written to a file until you save.
- **Saved reports**: The last workflow report is kept in `.agentmonitor\workflow-review.json`. PRD reports are kept in `.agentmonitor\prds\reviews\`, with the newest 10 per PRD, and the panel lists the history.
- **Changed-file warning**: If a reviewed file changes while the review runs, the app warns you and marks the report stale. **Apply** is disabled for a stale report. Nothing is restored automatically.
- **Timeouts and restarts**: A review stops after 15 minutes. A review that was running when the app closed shows **Interrupted** with **Run again** after the next start.
- **Closing a running review**: **Close** returns to the editor and the review keeps running. Its strip stays in the editor toolbar with **Cancel** and **Show** (**Show review** in the workflow editor).

### AI Assisted PRD Generation
- **New page**: **✦ AI Assisted PRD Generation** is in the PRD list header. Type what you want, then choose a template (Built-in, Blank or a custom template), a **Writer** provider and model, and a **Reviewer** provider and model or **No review**. Click **Generate**.
- **Writer, then reviewer**: The writer writes the draft in a temp. Then the reviewer, which can use another provider and model, writes review notes and may propose a revision. The strip shows "Writing" and then "Reviewing".
- **AI drafts**: Drafts are listed above the PRD list under **AI drafts**. They are kept in `.agentmonitor\prds\drafts\`, the newest 10, and survive a restart. Agents do not see drafts. A draft is not a PRD until you accept it.
- **Preview**: The preview shows the draft and the review notes. When the reviewer proposed a revision, **Apply reviewer's revision** uses it in the preview; **Show writer version** shows the original.
- **Accept…**: Asks for a title (suggested), an owner and a milestone, then creates the next PRD number with the draft's sections and subsections.
- **Edit and Drop my edits**: **Edit** opens the draft text in a plain text box in the preview. Your text is what **Accept…** saves. **Drop my edits** goes back to the draft.
- **Regenerate…**: Adds an optional instruction and starts a new job. The old preview stays until the new one is ready, and then you choose which one to keep.
- **Discard**: Asks first, then deletes the draft.
- **Writer failure**: If the writer ends without a report, no draft is kept and the text you typed stays in the form.

### PRD Templates
- **Subsections**: In the template builder, **+ Add subsection** adds a `###` heading under the selected section. A new PRD made from the template keeps it as a `###` under its `##` section. Templates saved before this version load unchanged.
- **Remove section**: Removing a section that has subsections asks first.
- **Delete template**: For a custom template, a **Delete template** button is at the top of the page. It asks "Delete template" with the template name, and **Delete** or **Cancel**. The template is removed for every project on this PC. PRDs made from it stay. Built-in templates have no Delete.

### Board Drag and Drop
- **Drag a card**: Press a card and move it at least 6 px, then release over another column to change its status. The target column is highlighted during the drag. A click without movement still selects the card.
- **Cancel a drag**: Press Esc, release outside a column, or switch focus away. Nothing changes.
- **Edge scrolling**: Near the top or bottom edge of a column, the column scrolls during the drag.
- **Refused drop**: If the card was changed outside the app during the drag, the drop is refused with a message such as "AMN-12 moved to doing elsewhere. Not moved." The file keeps the outside value.
- **Unchanged**: The ← → buttons and the Status list work as before. A done card keeps its assignee. The By PRD view has no drag.

### Undo and Redo in Text Boxes
- **Keys**: **Ctrl+Z** undoes and **Ctrl+Y** or **Ctrl+Shift+Z** redoes in the focused text box. This works in the text boxes of the app, including the agent forms, the PRD and workflow editors, the board card fields, the composer and the chat box.
- **Steps**: Each box keeps up to 200 steps. Typing in one box is grouped into steps, and a paste is its own step.
- **Memory only**: Undo history is not saved. It is cleared when the app closes, when a folder tab closes, and when a dialog or a PRD closes.
- **Secret fields excluded**: The secret value in Connections and the Providers environment editor have no undo history, so Ctrl+Z does nothing there.
- **Terminals keep their keys**: With an agent terminal focused, Ctrl+Z goes to the terminal. The keyboard shortcut sheet lists the keys under "Text boxes".

### Agents List Scrolling
- **Narrow windows**: When the Agents list is narrower than its full table, it scrolls sideways and up and down, and the Agent name column stays on the left.
- **Actions**: Sleep, Hand off, Archive and Stop are at the right end of each row. Scroll right to reach them.
- **Separate scrolling**: The main window and each moved folder window scroll on their own.
- **Wide windows**: The layout is unchanged.

### Fixed
- **Queued message typed too early after a restart**: A queued message could be typed into an agent before the agent's screen had appeared after the app restarted. A message restored from the queue now waits until the screen shows text.
- **Installer explains a refusal**: When setup refuses a `/DIR` that does not match the registered install folder, or a registration that is stale or was not made by this setup, an interactive run now shows a message box with the folder. Silent runs (`/SILENT` and `/VERYSILENT`) still write only to the setup log.
- **Inherited `*_TOKEN` variables removed**: Any inherited variable whose name ends in `_TOKEN` is removed from the environment of every agent, like the API-key variables. These are kept: `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN`, `GITHUB_ENTERPRISE_TOKEN` and `COPILOT_GITHUB_TOKEN`. A token set in a provider's own environment settings stays when the agent's "allow API keys" option is on. Login checks still pass with these variables set.

### Known Issues
- **Not tried by hand**: Drag and drop, undo and redo, the Agents list scrolling, Ctrl+Z in a focused terminal and the **Close** strip were tested automatically, but not with the real mouse and keyboard in the real window.
- **Outdated PRD review**: If you change and save a PRD after a review, **Review with AI** can still show that review as current until the app restarts. Its rewrite loads only as an unsaved draft, and Ctrl+Z takes it back.
- **Wrong version label**: **Show** on a running PRD review can say "Your current draft" when the saved version is being reviewed.
- **Edit on an AI draft** is one plain text box, not the structured PRD editor.
- **Regenerate** of a draft whose custom template was deleted shows the refusal only after you click.
- **Three-backtick code blocks**: An AI rewrite that has a three-backtick code block followed by another code block is refused, even when it is complete. The briefs ask the AI to use four or more backticks for a rewrite that contains code blocks.
- **Custom commands**: For a custom command only, a queued message held on a blank screen goes in after 60 seconds. A command that shows its prompt later than that can still receive the message too early.
- **Upgrade not tested on a real install**: The installer was tested with a test identity, not on a real installed copy of 0.2.1.

## [0.2.1] - 2026-12-22

Hotfix release. It adds the **Codex usage limits meter**, **Refresh models** in Providers, a **safer installer** that updates in place, several security and PRD fixes from review, and **Now open source under the MIT License**.

> **Preview:** the PRD templates, duplicate PRD and reference images (M26a) are included. The workflow drift and AI review screens (M26b) are present, with the AI review providers disabled. M26b checks are still open.

### Open Source
- **Now open source under the MIT License**: The app, its crates and `web-app` are released under the MIT License (`LICENSE`).

### Codex Usage Limits
- **Live Codex meter**: The app reads Codex's 5-hour and weekly usage windows from `codex app-server` (account rate-limit read only: no model turn and no reset credit is used). The meter shows the windows and their reset times instead of `n/a`.
- **Custom Codex commands**: A wrapper or a command that already names a subcommand gets only the usage-probe arguments.
- **Session-log fallback**: If the live read fails or times out, the app uses the newest Codex session log. The reading keeps the time of its log line.
- **Limits enforced for Codex**: A Codex agent is paused at 90% of a window and refused a new start, like the other providers. A window that has passed its reset time counts as reset.

### Refresh Models in Providers
- **Refresh models per provider**: Each provider has a **Refresh models** button. **Refresh all models** is in the Providers header. A running refresh shows "Refreshing…" and is disabled. The result line shows the count of new models, or the reason a refresh failed.
- **Live lists**: Codex, OpenCode, OpenCode Go and Antigravity read their current model lists from their CLI. Gemini CLI has a verified list command. Claude Code uses its own model cache. Cursor and custom commands keep their built-in lists.
- **Claude models**: The list reads Claude Code's local model cache (read only; the app never writes to `.claude.json`). Opus 5.6 and Sonnet 5.6 are added.
- **Bad output ignored**: Banner text or a partial list from a CLI no longer replaces a good model list. A crashed refresh no longer leaves the row stuck, and an old result is dropped if the settings changed meanwhile.
- **Safe defaults**: A default model you chose stays selected. If it is missing from the new list, it is marked "(not in latest list)". New models start with skip permissions on.
- **Restart keeps the last list**: The last good list of each provider is saved per configured command and comes back after a restart, also offline, with custom commands and with no CLI cache. A failed check keeps it.

### Installer: Update, Reinstall and Downgrade
- **Update in place**: Installing a newer version over an older one reuses the same folder and Start menu group. It keeps the desktop-icon choice, closes a running `agent-monitor.exe` after asking, and replaces the app files.
- **Old shipped files removed**: The installer uses a manifest of the docs it ships. It removes only the docs from the old version that the new version does not ship. Files you added or changed stay.
- **User data is kept**: Floor data and settings are not changed by an update or reinstall (tested with a test identity).
- **Same version**: The installer offers **Reinstall (repair)** or **Cancel**.
- **Downgrade**: An older version is refused with a warning. Pass `/ALLOWDOWNGRADE` to allow it.
- **Silent mode**: `/SILENT` and `/VERYSILENT` update without prompts. Use them for scripted updates.
- **Version shown in Apps & Features**: The installed version is written as `DisplayVersion`, so the next update can read it.
- **Wrong folder refused**: A `/DIR` that does not match the registered install folder, a stale registration and a folder that is a junction are refused before any file changes.
- **Version order**: Pre-release versions compare by number (`beta.9` < `beta.10`).

### Security and Error Text
- **API-key variables removed for all providers**: Every inherited API-key variable is removed from the environment of every provider probe and agent, also when the allow-keys setting is on.
- **Sanitized error text**: Error messages from a CLI or from Codex are reduced to short, cleaned categories before they show in the UI or are saved in `limits.json` and the event log.

### PRD Fixes
- **Duplicate PRD image links**: A duplicated PRD now points its images at its own assets folder. The title or text that repeats the source folder name is no longer changed. Deleting the source PRD no longer breaks the copy's images.
- **Nested image links**: An image inside another link (for example a thumbnail inside a full-size link) now points at the copy's assets too.

### Known Issues
- When the installer refuses a wrong folder or a stale registration in interactive mode, it closes without a message; the reason is only in the setup log. A message box is planned.
- Environment variables ending in `_TOKEN` are not yet removed from agent environments (only API-key variables are).
- The real upgrade from an installed 0.2.0 to 0.2.1 was tested with a test identity, not on a real installed copy.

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
