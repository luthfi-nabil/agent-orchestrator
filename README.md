# Agent Monitor

A Windows desktop app that runs and supervises a team of AI coding agents. Each agent is a subscription command-line tool (Claude Code, Antigravity, Gemini CLI, OpenCode, Codex, Cursor or a custom command) running in its own terminal inside the app. The app never uses an API key.

The core is written in Rust and the window in [Iced](https://iced.rs) 0.14.

## What it does

| Area | What you get |
|---|---|
| Agents | Create agents with a name, folder, provider, model, role and goal. You can see each one's state live: active, idle or archived, last tool used, tokens, estimated cost and context use. |
| Orchestrator | One lead agent per folder starts, messages and clears the others. It can start short-lived "temp" agents, optionally in their own git worktree. |
| Messaging | Agents write a JSON file to their `outbox\`. The app delivers it to the recipient and wakes them. |
| Message queue | Prompts wait in each agent's queue until it is idle. You can edit, cancel, reorder and pause the queue. |
| Composer | A text box under each terminal. **Send** queues the message; **Steer** delivers it now. You can attach images, files and folders. |
| Shared inbox | A chat view per folder for posts between you and the agents, with threads and unread counts. |
| Task board | A kanban board (todo, doing, blocked, done) with ticket keys such as `AMN-1`, plus a plan board. |
| Ask me | Questions agents raise on a card. Your answer goes back to the agent that asked. |
| Memory and skills | Each agent has `memory.md` and `handoff.md`, with archiving when they get too big. Install and remove skills per agent. |
| Guardrails | A circuit breaker that catches looping, error storms and overspending. Token budgets for the whole floor and per agent, and a meter of each provider's usage limits. |
| Automations | Scheduled missions and webhooks on 127.0.0.1. A mission missed while the app was closed asks you to Run now or Skip. |
| Tabs | Open several project folders at once. Each tab has its own orchestrator and floor (its own set of agents and files). |
| Monitoring | Watch and type into any agent's terminal. An event log and an activity timeline for each agent. |

**In progress:** the meeting recorder (screen, system sound and microphone, transcribed on this PC by a local Whisper model). Its screens run on demo data; recording itself is not in the build yet. **Planned:** meeting assist (live suggestions during a meeting). Progress is tracked in `docs\plan-m10.md` and `docs\plan-m11.md`.

## Requirements

- Windows 10 or 11.
- Rust stable from [rustup](https://rustup.rs). This PC uses the GNU toolchain (`stable-x86_64-pc-windows-gnu`); the Microsoft (MSVC) toolchain with Visual Studio C++ Build Tools also works.
- Git, used for temp agent worktrees.
- At least one agent command-line tool installed and logged in with your own subscription, for example Claude Code (`claude`). The app checks the login before it starts an agent.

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
| Floor files: agents, messages, tasks, logs | `<project folder>\.agentmonitor\` (add it to that project's `.gitignore`) |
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

- `docs\run.md`: build and run details.
- `docs\architecture.md`: architecture and patterns. Read it before changing code.
- `docs\plan.md` and `docs\plan-m7.md` to `plan-m12.md`: plans and acceptance criteria.
- `docs\test-report-m*.md`, `docs\review-m*.md`: test and review results per milestone.
- `docs\backlog.md`: open findings and known gaps.
- `docs\research-subscriptions.md`: how agents run on subscription tools instead of an API.
