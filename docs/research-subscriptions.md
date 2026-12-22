# Research: how subscription CLI agents run (subscription CLI or API?)

Planner (worker-planner-m2), 2026-11-12.

Clean-room: only observable files and installed CLIs were used. Not opened: `app.asar`, `resources\*.cjs`, and `hive\bin\*.cjs` (the hook helper is a program file, so its inside is unknown).

Labels: **[V]** verified by direct evidence. **[I]** inferred from evidence (my reading). **[U]** unverified.

## 1. Conclusion

1. **Subscription CLI in a pseudo-terminal (PTY), not an LLM API.** Each agent is the vendor's own interactive CLI (`claude`, `agy`, ...) started with a permission-skip flag. The app types prompts into that terminal. The CLI uses the login the user already has. [V]
2. **Tokens, cost and state come from the CLI itself**, through Claude Code's hooks and status-line command that the app writes into a per-agent `settings.json`. The app never calls a model API to get them. The dollar figure is the CLI's estimate at API prices, not a bill. [V for the mechanism, I for the exact arithmetic]
3. **Only Claude has this full telemetry.** The Antigravity agent had no hook file, was submitted "blind" (no proof), and did not get its task. Other providers need their own adapter or fall back to screen reading. [V]

## 2. Evidence per claim

### 2.1 Agents are CLIs in terminals

| Claim | Evidence | Label |
|-------|----------|-------|
| Each agent has a launch command that is a CLI | `roster.json`: every agent has `"command"`, e.g. `claude --model claude-opus-5-5 --permission-mode bypassPermissions` (god), `claude --permission-mode bypassPermissions` (temps), `agy --dangerously-skip-permissions` (worker-tester, provider `antigravity`) | V |
| Each agent has its own terminal | `roster.json` `"ptyId"` per agent (`pty-god`, `worker-planner-m2`); `log.jsonl` `pty-submit` events carry `ptyId` | V |
| The provider picks the CLI | `hive\PROTOCOL.md` line 130-131: `"command": "engine CLI (optional; overrides the provider default)"`, `"provider": "claude \| codex \| cursor \| antigravity \| …"` | V |
| Prompts are typed, not sent over an API | `log.jsonl` has 32 `pty-submit` events with keyboard-level fields: `bracketed` (bracketed paste), `pastes` (number of paste chunks), `key` (`csi-u` or `cr`), `presses`, `chars` | V |
| The model is passed to the CLI, not to an API | `roster.json` `"model"` plus `--model` in god's command | V |

### 2.2 The login is the user's subscription, no API key

| Claim | Evidence | Label |
|-------|----------|-------|
| No API key is given to an agent | Variable names in this agent's environment: `HIVE_*`, `MD_BROKER_*`, `MD_SLACK_REPLY_CONFIG`, `CLAUDE_CODE_*`. No `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_*`, `GEMINI_*`, `GOOGLE_*` | V |
| The Claude CLI is on a claude.ai login | `claude auth status` on this PC: `"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty"` | V |
| The app's own keys feature is for other services | Capabilities doc: keys saved in Settings are used with `md-secret run NAME -- <command>`; the broker is for integrations (Slack and others), not for the model | V |
| The app never falls back to an API | Nothing observed says it does. Cannot be proven without the program files | U |

### 2.3 How state, tokens and cost are obtained

Source: `hive\agents\god\settings.json` (written by the app, read by Claude Code), `hive\fleet.json`, `hive\log.jsonl`.

| Claim | Evidence | Label |
|-------|----------|-------|
| The app writes a Claude Code settings file per Claude agent | `agents\god\settings.json` and `agents\worker-planner-m2\settings.json` exist; `agents\worker-tester\` (Antigravity) has none | V |
| Turn and tool events reach the app through hooks | `hooks` for `Stop`, `SubagentStop`, `PreToolUse`, `PostToolUse`, `UserPromptSubmit`, `Notification`, `PreCompact`, `PostCompact`: type `http`, url `http://127.0.0.1:49002/hook/<agent id>`, header `Authorization: Bearer $HIVE_HOOK_TOKEN`, timeout 5 s. `SessionStart` is a command hook (`hive-node cth-hook.cjs`) | V |
| A local listener receives them | `fleet.json` `"hooks": { "path": "\\\\.\\pipe\\<app>-…", "listening": true }`; `log.jsonl` `{"kind":"hooks","state":"listening"}` and `hook-frame-rejected` (`frame-too-large`, limit 262144 bytes) | V |
| Cost and context figures come from the status line | `"statusLine": { "command": "hive-node cth-hook.cjs --status" }`. Claude Code sends the status-line command a JSON with `cost.total_cost_usd`, `context_window.*`, `rate_limits.*` (field names verified in `docs\spike-claude-pty.md`) | V that the command is set; I that this is where cost comes from |
| Idle / busy comes from hooks | `pty-submit` `"proof":"hook"` on 29 of 32 submits, `"readiness":"known"` on 21; `inbox-settled` events with `"why":"turn-end"` | I |
| Last tool comes from `PreToolUse` | `fleet.json` `"lastTool": "Bash"` / `"Read"` matches the tool this agent just used | I |
| Session id is captured | `log.jsonl` `{"kind":"session","agentId":…,"sessionId":…}` after every Claude spawn; none for the Antigravity spawn | V |
| `fleet.json` holds per agent: `tokens`, `usd`, `sessionUsd`, `lastTool`, `lastActiveSecAgo`, `inboxBacklog`, `breaker`, `onHold` | read directly | V |
| How `tokens` is added up | god shows 10,508,991 tokens for $4.14, far above one context window, so it is a running total that likely includes cached input | I |
| Difference between `usd` and `sessionUsd` | This temp shows `usd: 0`, `sessionUsd: 1.0789`. Meaning not known | U |
| Context % | Not in `fleet.json`. Shown in the app's UI only (not checked here) | U |

### 2.4 How a prompt is submitted

Reading of the `pty-submit` fields (names are the app's; meanings are my inference):

| Field | Values seen | Reading |
|-------|-------------|---------|
| `source` | `queue` (30), `god-boot` (1), `remote-control` (1) | Almost every prompt goes through a per-agent queue. `roster.json` also has a top-level `"queues": {}` |
| `idle` | `true` on all 32 | A prompt is typed only when the agent is idle |
| `readiness` | `known` (21), `box` (10), `settle` (1) | How the app decided the CLI can take input: state known from hooks; input box seen on screen (first prompt after spawn); or just waited for quiet output (Antigravity) |
| `bracketed`, `pastes` | `true`, 1 to 19 (Claude); `false`, 0 (Antigravity) | Text goes in as bracketed paste, in chunks, for Claude; as plain typed characters for Antigravity |
| `key` | `csi-u` (Claude), `cr` (Antigravity) | Enter is sent as an encoded key for Claude, a carriage return for Antigravity |
| `proof` / `outcome` | `hook` or `screen` / `submitted` (31); `none` / `unconfirmed` (1, Antigravity) | The app checks that the prompt was really submitted, by hook or by reading the screen |
| `ms` | about 400 (Claude), 4365 (Antigravity) | Time to confirm |

### 2.5 The Antigravity failure (what to avoid)

- `log.jsonl` lines 68-73: worker-tester (provider `antigravity`) spawned; no `session` event; one submit of **627 chars** with `proof: none`, `outcome: unconfirmed`; 9 seconds later it sent `done` with subject "Tester: no job in dispatch". [V]
- Claude temps on the same floor got first prompts of 3,178 to 4,296 chars. [V] So the Antigravity agent received only a short start text, not the dispatch. [I]
- god's memory records the same: "Antigravity (agy) temps get only the protocol text, not the objective". [V]
- Cause inside the app: unknown. [U]

## 3. CLIs on this PC (2026-11-12)

| CLI | Found | Version / note |
|-----|-------|----------------|
| `claude` | yes, `%APPDATA%\npm\claude.cmd` | 2.1.322, logged in (claude.ai) |
| `agy` (Antigravity) | yes, `%LOCALAPPDATA%\agy\bin\agy.exe` | 1.5.6; `agy models` lists models, so it is logged in |
| `gemini` | yes, npm | help read; login not checked |
| `opencode` | yes, npm | help read; `opencode auth` exists; login not checked |
| `codex` | no | not installed |
| `cursor-agent` | no | not installed. The `cursor` on PATH is the editor launcher (Cursor 2.4.21), not the agent CLI |
| `copilot` | shim only | VS Code shim says the Copilot CLI is not installed |

## 4. Provider facts for the plan

From each CLI's `--help` on this PC unless marked [U]. "First prompt" is a way to pass the brief at launch, which avoids typing into a terminal that may not be ready.

| Provider | Launch | Skip-permission flag | First prompt at launch | Resume | Per-session settings / hooks | Login check |
|----------|--------|---------------------|------------------------|--------|------------------------------|-------------|
| claude | `claude --model <m>` | `--permission-mode bypassPermissions` | positional prompt [U, not tried] | `--resume <id>`, `-c` | `--settings <file>`: hooks + status line [V, spike] | `claude auth status` (JSON, `loggedIn`) [V] |
| antigravity | `agy --model <m>` | `--dangerously-skip-permissions` (also `--mode accept-edits\|auto\|plan`) | `-i` / `--prompt-interactive <text>` | `--conversation <id>`, `-c` | `--settings <json or file>` exists; whether it supports hooks or a status line is [U] | `agy models` succeeds when logged in [I] |
| gemini | `gemini -m <m>` | `-y` or `--approval-mode yolo` | `-i <text>` | `-r latest`, `--session-id <uuid>` | `gemini hooks` command exists; event names [U] | [U] |
| opencode | `opencode <dir>` | `--auto` | `--prompt <text>` | `-c`, `-s <id>` | `opencode stats` gives usage; hooks [U] | `opencode auth` subcommands [U which] |
| codex | `codex` [U] | `--dangerously-bypass-approvals-and-sandbox` [U] | positional prompt [U] | `codex resume` [U] | [U] | `codex login status` [U] |
| cursor | `cursor-agent` [U] | `--force` [U] | positional prompt [U] | `--resume` [U] | [U] | `cursor-agent status` [U] |

Codex and Cursor rows are from general knowledge, not from this PC. They must be confirmed in a spike after the user installs those CLIs.

## 5. What this means for Agent Monitor

- Milestone 1 already matches the conclusion: PTY + subscription CLI, API variables stripped from the child (review fix M6), telemetry from hooks and the status line.
- Keep the cost label honest: show "estimate" beside the dollar figure.
- For each new provider, build in this order: launch and login check, brief delivery with proof, idle detection, then tokens if the CLI offers them. Where a CLI has no hook or status line, show "n/a" and use screen-based idle detection.
- Give every submit a proof step (hook, screen or acknowledgement file) and show "brief unconfirmed" when it fails. This is the check the reference app's Antigravity path lacked.

## 6. Not verified (summary)

- Anything inside the app's program files, including how `tokens` and `usd` are computed and why the Antigravity brief was short.
- Whether tokens are read for non-Claude providers.
- Codex and Cursor agent CLIs (not installed).
- Hook or status-line support in `agy`, `gemini`, `opencode`.
- Logins of `gemini` and `opencode`.

## 7. Project instruction files per provider (2026-12-18, M24)

Scope review (`app\docs\review-m24-scope.md` G1–G2, 2026-12-18) and spike `M24a-S01` (2026-12-19). All CLI probes ran in fresh scratch folders under `%TEMP%` (no `CLAUDE.md` or `AGENTS.md` in any parent folder up to `C:\`), then deleted.

### 7.1 Claude Code `CLAUDE.md` vs `AGENTS.md` (G1, 2026-12-18)

Probed with Claude Code `2.1.352` (`claude -p` using Haiku, each case in its own `%TEMP%` scratch folder) and checked against `claude.exe` strings (`instructionFiles` defaults to `claude-md-or-agents-md`):

| Folder contents | Did Claude see the codeword written in `AGENTS.md`? | Label |
|---|---|---|
| `AGENTS.md` only | Yes | V |
| `AGENTS.md` + `CLAUDE.md` (without an import) | **No** | V |
| `AGENTS.md` + `CLAUDE.md` holding only the line `@AGENTS.md` | Yes | V |
| `AGENTS.md` in the parent folder, run in a child folder | Yes (parent folders are read) | V |
| `CLAUDE.md` in the parent folder, `AGENTS.md` in the run folder | **No** (the parent's `CLAUDE.md` turns `AGENTS.md` off) | V |

Conclusion: Creating `AGENTS.md` alone does not reach Claude Code when any parent folder (such as `D:\Koding\CLAUDE.md`) has a `CLAUDE.md`. A local `@AGENTS.md` import in the project's own `CLAUDE.md` bridges it without modifying any parent folder. [V]

### 7.2 Instruction files read per provider (G2, 2026-12-18; CLI versions re-checked 2026-12-19)

| Provider (installed version) | Reads at start | Evidence & label |
|---|---|---|
| Claude Code `2.1.352` (`2.1.353` on 2026-12-19) | `CLAUDE.md`, `CLAUDE.local.md`, `.claude\CLAUDE.md` (folder and parents). `AGENTS.md` only when no `CLAUDE.md` exists. Supports `@file` import | Probe (5 G1 cases) and binary strings [V] |
| `agy` `1.6.0` | `AGENTS.md`. **Does not read `CLAUDE.md`.** Also `GEMINI.md` | Probe: `agy --no-server -p` saw `AGENTS.md` and missed `CLAUDE.md` [V]; `GEMINI.md` from binary strings (`GEMINI.md AGENTS.md`) [I] |
| Gemini CLI `0.71.1` (`0.74.1` on 2026-12-19) | `GEMINI.md` (`DEFAULT_CONTEXT_FILENAME`; `context.fileName` can name others); has import processor (`importFormat`) | Binary strings [I]; `@AGENTS.md` import inside `GEMINI.md` blocked by login refusal in `S01b` [U] |
| OpenCode `2.3.2` | `AGENTS.md`. Also `CLAUDE.md` when Claude compatibility is on, dropped when `AGENTS.md` exists (`J0e`/`z0e` in binary) | Binary strings [I] |
| Codex `0.172.0` (`codex-cli 0.172.0`) | `AGENTS.override.md`, then `AGENTS.md` (`codex-home\src\instructions`) | Binary strings [I] |
| Cursor (`cursor-agent`) | Not installed (docs say `AGENTS.md` and `.cursor\rules`) | `cursor-agent` absent on PC (`S01c`) [U] |

### 7.3 Spike `M24a-S01` results (2026-12-19)

| Probe | CLI & version | Exact commands & setup | Result | Label |
|---|---|---|---|---|
| **S01a — Claude `--resume`** | `claude` `2.1.353 (Claude Code)` | Scratch folder with `CLAUDE.md` (`@AGENTS.md`) + `AGENTS.md` (`Codeword: ALPHA`):<br>1. `claude --model claude-haiku-5-5 --permission-mode bypassPermissions --tools "" -p "What is the codeword in AGENTS.md? Reply with just the codeword." --output-format json < nul` → captured `session_id` and `ALPHA` (1 turn).<br>2. Updated `AGENTS.md` to `Codeword: BETA`.<br>3. `claude --model claude-haiku-5-5 --permission-mode bypassPermissions --tools "" --resume <id> -p "What is the codeword in AGENTS.md? Reply with just the codeword." --output-format json < nul` | **Re-reads `CLAUDE.md` and `@AGENTS.md` on `--resume`:** replied `BETA` in 1 turn with all tools disabled (`--tools ""`). Also re-confirmed without `--tools ""` (`num_turns=1`, `BETA`). | V |
| **S01a — Claude `/clear`** | `claude` `2.1.353 (Claude Code)` | Interactive Windows ConPTY (`CreatePseudoConsole`) in a scratch folder with `CLAUDE.md` (`@AGENTS.md`) + `AGENTS.md` (`Codeword: ALPHA`):<br>1. Spawned `claude.exe --model claude-haiku-5-5 --permission-mode bypassPermissions --tools ""`.<br>2. Sent `"What is the codeword in AGENTS.md? Reply with just the codeword."` → saw `ALPHA`.<br>3. Updated `AGENTS.md` to `Codeword: BETA`, sent `/clear`, then sent `"What is the codeword in AGENTS.md? Reply with just the codeword."` | **Re-reads `CLAUDE.md` and `@AGENTS.md` on `/clear`:** Turn 2 after `/clear` replied `BETA` with all tools disabled (`--tools ""`). | V |
| **S01b — Gemini `@` import** | `gemini.cmd` `0.74.1` | Scratch folder with `AGENTS.md` (`Codeword: GAMMA`) + `GEMINI.md` (`@AGENTS.md`). Note: plain `gemini.cmd -p ...` failed folder trust first; re-ran once with:<br>`gemini.cmd --skip-trust -p "What is the codeword? Reply with just the codeword." < nul` | **Login / client refused:** `An unexpected critical error occurred: This client is no longer supported for Gemini Code Assist for individuals. To continue using Gemini, please migrate to the Antigravity suite of products: https://antigravity.google`. `@AGENTS.md` import remains unverified (`GEMINI_IMPORT_VERIFIED = false`). | U |
| **S01c — Cursor CLI** | Not installed | Checked `Get-Command cursor-agent`, `where.exe cursor-agent`, and `%LOCALAPPDATA%\Programs\cursor`, `%USERPROFILE%\.local\bin`, `%APPDATA%\npm`. | **`cursor-agent` is not installed.** Only the editor launcher (`C:\Users\Luthfi\AppData\Local\Programs\cursor\resources\app\bin\cursor.cmd` / `Cursor.exe`) exists. `cursor` reach remains `Unverified`. | U |

Plan impact from `M24a-S01`:
- **S01a:** Save Review for running Claude agents can note that `--resume` and `/clear` re-read `CLAUDE.md`/`@AGENTS.md`, while keeping the queued re-read note (default on) for already-running sessions without restart/clear.
- **S01b:** Keep `GEMINI_IMPORT_VERIFIED = false` in `am-core/src/workflow.rs` (the `GEMINI.md` bridge stays disabled per D11; Gemini agents rely on the start-brief `Project rules:` line).
- **S01c:** Keep `cursor` as `ReachState::Unverified` (`"cursor-agent not verified [U]"`) in `am-core/src/workflow.rs`.

## 8. Resume by Session ID & Claude `Stop` Hook Audit (2026-12-20, M23b-S01)

Full measurements, raw `Stop` hook JSON payloads, and the `Provider::supports_session_resume()` contract table are in [`app/docs/spike-resume.md`](spike-resume.md). Summary:

| Provider (CLI version) | Explicit Resume-by-ID Flag | Same-Folder Two-Agent Isolation | `supports_session_resume` Verdict | Label |
|---|---|---|---|---|
| Claude Code (`2.1.353`) | `--resume <uuid>` (captures `session_id` via `SessionStart` hook) | Verified (`CODE_ALPHA_9173` vs `CODE_BRAVO_4826`); interactive ConPTY ready in `1.56 s`; 2.5 min idle resume hit 99.6% prompt cache (`48,711` read / `173` created); `Stop` hook emits `background_tasks` & `session_crons` arrays | **`true`** | V |
| Antigravity (`agy 1.6.1`) | `--conversation <uuid>` (captures `Created conversation <uuid>` from `--log-file`) | Verified (`AGY_ALPHA_3141` vs `AGY_BRAVO_2718`) | **`true` once `-c` replaced** (`--conversation <uuid>` + `--log-file` capture) | V |
| OpenCode / OpenCode Go (`v2.3.2`) | `opencode mini -s <id>` (create-or-continue with caller-chosen `ses_<id>`) | Verified (`TAG_ALPHA_7711` vs `TAG_BRAVO_8822`); interactive `mini -s` verified | **`true` once `-c` replaced** (`-s <id>`) | V |
| Codex (`0.172.0`) | `codex resume <uuid>` | Verified in `exec --json` mode (`CODEX_ALPHA_1357` vs `CODEX_BRAVO_2468`); interactive capture across concurrent same-folder agents lacks `--session-id` / per-launch `--log-file` | **`false`** (for `M23b-B03` v1) | V (exec) / U (safe PTY capture) |
| Gemini CLI (`0.74.1`) | `-r <index\|latest>`, `--session-file` (`--session-id` new only) | Blocked (`This client is no longer supported for Gemini Code Assist for individuals`) | **`false`** | U |
| Cursor (`cursor-agent`) | `--resume` (docs only) | Not installed on this PC | **`false`** | U |

Claude 30+ min / `"Resume from summary"` notes:
- Claude uses `ephemeral_1h_input_tokens` (1-hour prompt cache TTL); real 30+ min sleep was not run live in `S01` (`[U]` exact 30–60 min boundary), while read-only `lead` telemetry confirms `prompt_cache_likely_expired: false` at ~3 min and `true` at 4–18 hr (forcing full cache rewrite, e.g. `127,725` created tokens at 18.3 hr). `[V]`
- Binary strings confirm the `"Resume from summary (instant, recommended)"` / `"Resume full session as-is"` prompt exists in `claude.exe` `[V]`; exact context/idle trigger threshold in ConPTY remains `[U]`.
