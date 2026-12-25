# Agent Monitor user guide

This guide is for people who use the app. It covers version 0.2.3.

Start with [Getting started](getting-started.md) if this is your first time.

## Pages

| Page | What it covers |
|---|---|
| [Getting started](getting-started.md) | Install, open a folder, add an agent, find your data. |
| [Connections](connections.md) | Control Agent Monitor from Telegram, Discord, or Slack via direct messages. |
| [AI review](ai-review.md) | Review a workflow file or a PRD with an AI agent, read the report, cancel a review. |
| [AI Assisted PRD Generation](prd-generation.md) | Write a PRD draft with an AI writer and an optional reviewer, then accept, edit, regenerate or discard it. |
| [PRD templates](prd-templates.md) | Add subsections to a template and delete a custom template. |
| [Board](board.md) | Move cards by dragging them, or with the buttons. |
| [Undo and redo](undo-redo.md) | Ctrl+Z and Ctrl+Y in text boxes, and what is not kept. |
| [Agents list](agents-list.md) | Scroll the list of agents in a narrow window. |

## Short answers

- **Do I need an API key?** No. Each agent uses the command-line tool you are logged in to with your own subscription.
- **Where is my data?** In the project folder, under `.agentmonitor\`, and in `%APPDATA%\AgentMonitor\`. See [Getting started](getting-started.md#where-your-data-lives).
- **Does an AI review change my files?** No. A review only writes a report. A suggested rewrite opens in the editor as an unsaved draft, and only your Save writes it.
