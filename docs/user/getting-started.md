# Getting started

## Before you start

- Windows 10 or 11.
- At least one agent command-line tool installed and logged in with your own subscription, for example Claude Code (`claude`). The app checks the login before it starts an agent. If an agent is not logged in, the app shows "not logged in" and does not start it. Sign in from **Providers**, then try again.
- Git, if you want temp agents to work in their own git worktree.

## Install

Run the setup file (`AgentMonitor-0.2.2-win-x64-setup.exe`) and follow the steps. Or unzip the portable copy (`AgentMonitor-0.2.2-win-x64.zip`) anywhere and run `agent-monitor.exe`. Keep `am-helper.exe` next to `agent-monitor.exe`: agents use it to report what they do.

To update, run the newer setup file. It updates the same folder and keeps your data.

## Open a folder

1. Click **Open folder…** and pick a project folder.
2. The app creates `<folder>\.agentmonitor\` and an orchestrator agent called `lead`.
3. You can open several folders. Each one has its own tab, its own `lead` and its own agents.

## Add an agent

1. Click **+ New agent** in the folder's Agents list.
2. Fill in the name, the working folder, the provider, the model, the role and the goal.
3. Click an agent to see its terminal. You can type into the terminal, or send a message from the composer under it. **Send** queues the message. **Steer** delivers it now.

## Main screens

| Screen | Use it for |
|---|---|
| Agents (in the folder) | See each agent's state, tokens, cost and context use. Sleep, Hand off, Archive and Stop agents. |
| Board | Track cards in To do, Doing, Blocked and Done. See [Board](board.md). |
| Chat | Post to the agents and read their reports. |
| PRDs | Write, review and generate product requirement documents. See [AI review](ai-review.md), [AI Assisted PRD Generation](prd-generation.md) and [PRD templates](prd-templates.md). |
| Workflow | Edit the workflow files (`AGENTS.md`, `CLAUDE.md`). A review of them is in [AI review](ai-review.md). |
| Ask me | Answer the questions agents ask. |
| Guardrails | Budgets, usage limits and the circuit breaker. |
| Providers (Settings) | Provider commands, models and login checks. |

## Where your data lives

| What | Where |
|---|---|
| Agents, messages, tasks, logs, AI review reports, AI PRD drafts | `<project folder>\.agentmonitor\`. Add it to that project's `.gitignore`. |
| Open folders, window state, provider commands | `%APPDATA%\AgentMonitor\app.json` |
| Secrets | Windows Credential Manager, entries named `AgentMonitor` |

To reset one project, close the app and delete `<project folder>\.agentmonitor\`.
