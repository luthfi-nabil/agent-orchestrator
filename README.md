# Agent Monitor

A Windows desktop app that runs and supervises a team of AI coding agents. Each agent is a subscription command-line tool (Claude Code, Antigravity, Gemini CLI, OpenCode, Codex, Cursor or a custom command) running in its own terminal inside the app. The app never uses an API key.

The core is written in Rust and the window in [Iced](https://iced.rs) 0.14.

You open a project folder, and Agent Monitor gives it a "floor": an orchestrator agent plus the developer, tester and reviewer agents it starts. You see every agent's terminal, state and usage in one window, hand out work on a task board, and answer the agents' questions in a shared chat. Usage limits, budgets and a circuit breaker keep the team from running away.

![Agents: every agent of a folder with its provider, model, state, tokens, cost and context use, and the orchestrator's terminal below](assets/screenshots/agents.png)

| Board | Chat |
|---|---|
| ![Task board with To do, Doing, Blocked and Done columns, linked to PRDs](assets/screenshots/board.png) | ![Shared chat with agents' questions, answers and done reports](assets/screenshots/chat.png) |

*Screenshots use the built-in demo data (`AM_DEMO=1`).*

> **Built by an AI agent team.** Agent Monitor is developed by a team of AI agents run inside Agent Monitor itself: an orchestrator plans the work and starts planner, designer, developer, tester, reviewer and documentation agents (Claude, Codex and other subscription CLIs). A human owner sets the goals, approves the plans and mockups, and decides what is released. Every change goes through tests and a review before a release.

## What it does

| Area | What you get |
|---|---|
| Agents | Create agents with a name, folder, provider, model, role and goal. You can see each one's state live: active, idle or archived, last tool used, tokens, estimated cost and context use. |
| Orchestrator | One lead agent per folder starts, messages and clears the others. It can start short-lived "temp" agents, optionally in their own git worktree. |
| Messaging | Agents write a JSON file to their `outbox\`. The app delivers it to the recipient and wakes them. |
| Message queue | Prompts wait in each agent's queue until it is idle. You can edit, cancel, reorder and pause the queue. |
| Composer | A text box under each terminal. **Send** queues the message; **Steer** delivers it now. You can attach images, files and folders. |
| Shared inbox | A chat view per folder for posts between you and the agents, with threads and unread counts. |
| Task board | A kanban board (todo, doing, blocked, done) with ticket keys such as `AMN-1`, plus a plan board. Drag a card to another column to change its status. |
| AI review and PRDs | **Review with AI** checks a workflow file or a PRD and writes a report, run by a temporary agent on the provider and model you pick. **AI Assisted PRD Generation** writes a PRD draft, with an optional reviewer, for you to accept or change. |
| Editing | **Ctrl+Z** and **Ctrl+Y** undo and redo in the text boxes (kept in memory only). PRD templates can have subsections. |
| Credentials | Agents use your own subscription logins. No API key is passed to them, and inherited `*_TOKEN` variables are removed, except the GitHub and Copilot tokens. |
| Ask me | Questions agents raise on a card. Your answer goes back to the agent that asked. |
| Memory and skills | Each agent has `memory.md` and `handoff.md`, with archiving when they get too big. Install and remove skills per agent. |
| Guardrails | A circuit breaker that catches looping, error storms and overspending. Token budgets for the whole floor and per agent, and a meter of each provider's usage limits. The Codex meter shows its 5-hour and weekly windows. |
| Providers | Each provider has a **Refresh models** button (and **Refresh all models**) that reads the current model list from its CLI. Claude Code's list comes from its local cache. |
| Automations | Scheduled missions and webhooks on 127.0.0.1. A mission missed while the app was closed asks you to Run now or Skip. |
| Connections | Optional outbound-only Telegram, Discord and Slack bots to check open projects, agents, board, limits and token usage, or queue prompts from direct messages with an allow list. |
| Tabs | Open several project folders at once. Each tab has its own orchestrator and floor (its own set of agents and files). |
| Monitoring | Watch and type into any agent's terminal. An event log and an activity timeline for each agent. |

**In progress:** the meeting recorder (screen, system sound and microphone, transcribed on this PC by a local Whisper model). Its screens run on demo data; recording itself is not in the build yet. **Planned:** meeting assist (live suggestions during a meeting). Progress is tracked in `docs\plan-m10.md` and `docs\plan-m11.md`.

## Requirements

- Windows 10 or 11.
- Rust stable from [rustup](https://rustup.rs). This PC uses the GNU toolchain (`stable-x86_64-pc-windows-gnu`); the Microsoft (MSVC) toolchain with Visual Studio C++ Build Tools also works.
- Git, used for temp agent worktrees.
- At least one agent command-line tool installed and logged in with your own subscription, for example Claude Code (`claude`). The app checks the login before it starts an agent.

## Install and update

Two downloads come with each release:

| File | Use |
|---|---|
| `AgentMonitor-0.2.3-win-x64-setup.exe` | Installer. Adds a Start menu entry and an uninstaller. |
| `AgentMonitor-0.2.3-win-x64.zip` | Portable copy. Unzip it anywhere and run `agent-monitor.exe`. |

Check the file against its SHA-256 checksum before you run it:

| File | SHA-256 |
|---|---|
| `AgentMonitor-0.2.3-win-x64-setup.exe` | `57c11af91467d29e016222f63a58c3bc31eb9b0a758afc7f531d8cf55442a4f2` |
| `AgentMonitor-0.2.3-win-x64.zip` | `55f2492b1bb52d39281f4cafa869ac9760ad6623086e8f4c007b84390cf868fd` |

**Install.** Run the setup file and follow the steps. The setup shows the install folder it will use. The default is `Agent Monitor` under the Programs folder.

**Update.** Run the newer setup file. The installer finds the installed version and:

- **Newer version:** updates the same folder in place. It closes a running Agent Monitor first (it asks you). It replaces the app files and removes only the old docs that the new version does not ship.
- **Same version:** offers **Reinstall (repair)** or **Cancel**.
- **Older version:** stops with a warning. Use `/ALLOWDOWNGRADE` to install it anyway.

Your project data and settings are not changed by an update. See **Where data lives** below.

**Silent setup flags** (for scripts):

| Flag | Effect |
|---|---|
| `/SILENT` | Shows the progress bar, no questions. |
| `/VERYSILENT` | No window at all. |
| `/ALLOWDOWNGRADE` | Allows an older version to replace a newer one. Use with `/SILENT` or `/VERYSILENT`. |

Example: `AgentMonitor-0.2.3-win-x64-setup.exe /VERYSILENT`. Pop-up messages are not hidden by `/SUPPRESSMSGBOXES`, so use `/SILENT` or `/VERYSILENT` for scripted updates.

When an interactive setup refuses a `/DIR` that does not match the installed folder, or a registration that is stale or was not made by this setup, it shows a message box that names the folder. A silent run refuses in the same cases but only writes the reason to the setup log.

**Uninstall.** Use **Apps & Features**, or run `unins000.exe` in the install folder.

## Build and run

From PowerShell in this folder:

```powershell
cargo run -p am-app --release            # build and start
.\target\release\agent-monitor.exe       # start an existing build
```

On a PC that is short of memory, add `-j 2` to build with fewer parallel jobs.

**First run**
1. Choose **Open folder** and pick a project folder. The app creates `<folder>\.agentmonitor\` and an orchestrator agent called `lead`.
2. Use **New agent** to add agents.
3. Click an agent to watch its terminal, type into it, or send it a message from the composer.

### Portable package

```powershell
powershell -File scripts\package.ps1             # runs the checks, then builds the release
powershell -File scripts\package.ps1 -SkipChecks # skips the checks
```

This writes `dist\AgentMonitor-<version>-win-x64\` and a `.zip` with its SHA-256 checksum. The folder holds `agent-monitor.exe` and `am-helper.exe`.

## Test

```powershell
$env:CARGO_TARGET_DIR = "target-test"
cargo test --workspace --no-fail-fast -- --test-threads=1
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

The tests use a fake provider, so no login is needed. Run them with `--test-threads=1`: the tests that drive real terminals can time out when they share the machine.

## Settings for development

| Variable | Effect |
|---|---|
| `AM_DEMO=1` | Runs on an in-memory demo backend with sample agents instead of the real engine. |
| `AM_DEMO_MEDIA=first` or `mixed` | With demo mode, shows the meeting screens with sample data. |
| `AM_OPEN=<folder>` | Opens that folder as a tab at start. |
| `AM_RENDERER=software` | Draws the window on the processor instead of the graphics card. Use it if the window opens blank. |

## Where data lives

| What | Where |
|---|---|
| Floor files: agents, messages, tasks, logs, AI review reports, AI PRD drafts | `<project folder>\.agentmonitor\` (add it to that project's `.gitignore`). AI jobs use `ai-jobs\`, workflow reports `workflow-review.json`, PRD reviews `prds\reviews\` and PRD drafts `prds\drafts\`. |
| Open folders, window state, provider commands | `%APPDATA%\AgentMonitor\app.json` |
| Secrets | Windows Credential Manager, service name `AgentMonitor` |
| Speech models (meeting recorder) | `%LOCALAPPDATA%\AgentMonitor\models\` |

To reset one project, close the app and delete `<project folder>\.agentmonitor\`.

## Project layout

| Crate | Role |
|---|---|
| `crates/am-core` | File formats and rules: messages, board, memory, guardrails, meetings. No I/O threads. |
| `crates/am-term` | Pseudo-terminals for the agent command-line tools. |
| `crates/am-engine` | The engine: floors, agents, queue, delivery, automations, usage limits. |
| `crates/am-app` | The Iced window. |
| `crates/am-helper` | A console helper: receives the providers' hook events and runs commands with secrets set (`secret run NAME -- <command>`). |
| `crates/am-media` | Recording and speech (milestone 10, still being built). In the workspace since 2026-11-18. The Whisper speech engine is an optional feature, off by default, so a normal build does not build it. |

## Documentation

- `docs\user\index.md`: the user guide (ships in the installer): getting started, AI review, PRD generation, PRD templates, board drag and drop, undo and redo, the Agents list.
- `docs\run.md`: build and run details.
- `docs\architecture.md`: architecture and patterns. Read it before changing code.
- `docs\plan.md` and `docs\plan-m7.md` to `plan-m12.md`: plans and acceptance criteria.
- `docs\test-report-m*.md`, `docs\review-m*.md`: test and review results per milestone.
- `docs\backlog.md`: open findings and known gaps.
- `docs\research-subscriptions.md`: how agents run on subscription tools instead of an API.

## License

Agent Monitor is open source under the [MIT License](LICENSE). Anyone may use, copy, change and share it, including in commercial products, as long as the copyright notice and license text are kept. The third-party crates it uses keep their own licenses; the release folder lists them in `THIRD-PARTY.txt`.
