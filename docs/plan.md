# Agent Monitor: build plan

Written by Planner on 2026-11-12. Source of requirements: `D:\Koding\AgentMonitor\CLAUDE.md` (Features 1-11).
Behaviour reference (clean-room): only `hive\PROTOCOL.md`, `hive\COMMANDS.md`, `hive\connections\README.md`.
No program files of the reference app were opened.
Updated 2026-11-12 (Planner, worker-planner-m2): milestone 1 is built, tested and reviewed. A new milestone 2 (message queue, folder tabs, more providers) was added at the user's request and the later milestones were renumbered (section 4). New sections: 1.1, 3.6, 3.7, 3.8. Research: `docs\research-subscriptions.md`.

Updated 2026-11-15 (Planner, worker-m5-plan): milestone 5 made ready to build from the user's answers on card AMN-21 and the Fable review. New: section 3.9, the milestone 5 task table with the Designer's mockup change list, criteria F8.1a to F8.5, F11.2a to F11.2c, F11.3. Spike: `docs\spike-limits-meter.md`. Milestones 6 and later are not replanned yet.

Updated 2026-11-15 (Planner, worker-m6-plan): milestone 6 is now the composer (Feature 16, card AMN-22), planned and ready to build: section 3.10, tasks M6-D01 to M6-T03, criteria F16.1 to F16.8. Spike: `docs\spike-steer.md`. The milestones were renumbered again (section 4): 6 composer, 7 shared inbox, 8 automations, 9 hardening, 10 meeting recorder, 11 meeting assist. The old `M6-*` tasks are now `M8-*` and the old `M7-*` are `M9-*`. Milestones 7 and later are not planned in detail yet.

## 1. Assumptions (defaults used until the user answers)

The same list was sent to the orchestrator as one query. Each row is a default the plan is built on.

| # | Question | Default used |
|---|----------|--------------|
| A1 | Which operating systems? | Windows 11 first. Code stays portable (no Windows-only crates outside one module), macOS/Linux untested. |
| A2 | What is the Antigravity CLI command and how is it started? | Provided in model-command.md including every other model. Every provider's launch command is a setting. Claude Code gets the full adapter in milestone 1; Antigravity runs on the generic adapter (launch, type prompts, quiet-time idle detection, no token numbers) until the command is confirmed. |
| A3 | Where do floor files live and what are things called? | `<project folder>\.agentmonitor\` (the "floor"). The orchestrator's address is `lead`. App name "Agent Monitor", neutral control-room look, no characters. |
| A4 | Should agents run with permission prompts? | Per-agent setting, default "ask" (the user approves in the terminal pane). A temp inherits the setting of whoever started it. add option to use "dangerously-skip-permissions" |
| A5 | Where do tokens, cost and context % come from? | From Claude Code's own hook and status-line output, captured per agent (section 5.3). Cost is the CLI's estimate; on a subscription it is not a bill. Generic providers show "n/a". |
| A6 | Where are secrets stored? | Windows Credential Manager through the `keyring` crate. Never in a floor file. |
| A7 | How are webhooks reached? | A listener on `127.0.0.1` only. Public exposure is the user's own tunnel; the app does not open one. |
| A8 | How much Slack? | Socket mode only (bot token + app token), one channel per floor, last milestone. |
| A9 | Ticket key prefix? | Three letters derived from the folder name (`AgentMonitor` gives `AMN`), editable per folder. |
| A10 | Out of scope for version 1? | Semantic memory search, teammates on other machines, agent export files/templates, an integrations broker, auto-update, installer signing. Not in Features 1-11. |

### 1.1 Milestone 2 assumptions (added 2026-11-12)

Sent to the orchestrator as one query. Milestone 2 is planned on these defaults.

| # | Question | Default used |
|---|----------|--------------|
| B1 | Queue order? | First in, first out. The user may reorder queued items. No automatic priority for user items. |
| B2 | How are queued items delivered? | One user prompt per turn, typed as written. Agent messages that sit next to each other in the queue go in as one wake (as today). |
| B3 | What may the user edit or cancel? | Edit: only items the user wrote. Cancel: any queued item. A cancelled agent message is kept in `inbox\.cancelled\` and logged; the sender is not told. |
| B4 | Does typing in the terminal pane use the queue? | No. Keys typed in the pane go straight to the CLI, as now. The queue is for the "send" box, agent messages and app prompts. |
| B5 | What happens to a tab's agents when it is closed? | Their processes stop; sessions stay resumable; reopening the tab starts them again. Tabs not in front keep running. |
| B6 | How many tabs? | Up to 8 open at once (setting). The same folder cannot be open twice. |
| B7 | Which providers get an adapter? | `claude`, `antigravity` (`agy`), `gemini`, `opencode`, `codex`, `cursor` (`cursor-agent`), plus `custom`. Codex and Cursor are built from their documentation and verified only when the user installs them. GitHub Copilot CLI is left out (not installed). |
| B8 | Should agents skip permission prompts by default on the new providers? | Same as A4: per-agent setting, default "ask". The skip flag of each provider is used only when the agent is set to skip. |

## 2. Architecture

### 2.1 Cargo workspace (all under `app\`)

| Crate | Kind | Holds | Must not hold |
|-------|------|-------|---------------|
| `am-core` | library | Domain types and the file protocol: agent registry, message schema and validation, task board, memory and handoff rules, skills index, event log records, atomic file writes, path layout. Pure and synchronous. | Processes, network, UI |
| `am-term` | library | Pseudo-terminal (PTY) sessions: spawn, resize, read, write, kill. Terminal emulation (screen grid + scrollback). | Floor logic, UI |
| `am-engine` | library | The running floor: provider adapters, floor and session control, message router (polls the outboxes), temp spawner, git worktrees, clear flow, circuit breaker, budgets, fleet writer, limits reader, scheduler, webhook listener, Slack, secrets. One engine thread that calls `Floor::tick()` on a timer (50 ms); no async runtime (tokio is used only for the event channel type). Talks to the UI only through commands in and events out. | Iced types |
| `am-app` | binary `agent-monitor` | Iced UI. Also a helper mode: `agent-monitor hook <event>` (telemetry capture, section 5.3) and `agent-monitor secret run NAME -- <cmd>` (Feature 10). | Business rules |

Key dependencies (pin exact versions in `Cargo.toml` at scaffolding time):
`iced` (latest stable, features `tokio`, `canvas`, `advanced`), `tokio`, `serde` + `serde_json`, `portable-pty` (ConPTY on Windows), `vt100` (terminal emulation; `alacritty_terminal` was the first choice, `vt100` is what is built), file polling instead of `notify` (scans every `scan_every` ticks), `chrono`, `uuid`, `thiserror`, `tracing`, `which`, `fs4` (file locks), `keyring`, `axum` (webhooks, milestone 8), `tokio-tungstenite` + `reqwest` (Slack, not in version 1), `directories`. Milestone 6 adds to `am-app` only: `arboard` (read an image from the clipboard; Iced's clipboard is text only) and `image` (PNG encoding of a pasted image); file and folder pickers use `rfd`, already present; file drop uses Iced's own window event. No audio crate in milestone 6 (voice is milestone 10).

### 2.2 `am-engine` modules

Real layout (updated 2026-11-15 after the architecture review, `architecture-review.md`; `architecture.md` is the guide). Rule: a new feature gets its own module with its own state, owned by `Floor` and driven from `Floor::tick`; nothing new is added to the update steps in `runtime.rs`.

| Module | Job |
|--------|-----|
| `provider`, `provider_registry`, `provider_login`, `provider_screen` | Trait `Provider`: launch line, how to type a prompt, how to clear, how to read state, login check, capability record; the settings per provider; screen classification. Implementations: `claude`, generic (antigravity, gemini, opencode, codex, cursor, custom). Section 3.7. |
| `floor` | One `Floor` per open folder (one per tab, section 3.8): the struct, open and close, commands (`handle`), the tick, views. |
| `runtime` | `Runtime` (per-agent state), `InFlight`, and the update steps of one agent per tick: `read_telemetry`, `apply_telemetry`, `check_submit_proof`, `retry_or_fail_submit`, `track_brief`, `detect_quiet_state`, `recover_interrupted`, `handle_exit`, then `finish_turn_effects` (logs, messages, files). |
| `session` | Starting and stopping an agent's CLI, login checks before a start, brief tests. |
| `clear` | The clear flow (section 3.5): summary first, then the reset. |
| `router` | Outbox to inbox delivery, `note` batching, hop limit. Hands each delivered message to `queue`. |
| `queue` | Per-agent prompt queue (section 3.6): holds user prompts, agent messages and app prompts; types one only when the agent is idle (or at once for `delivery: now`, section 3.9); edit, cancel, move, pause; submit proof. |
| `spawner`, `git`, `agent_requests` | Spawn requests, the temps switch and caps, worktrees, teardown on `done`; agent requests (`clear`, `start`, ...). |
| `board` | Ticket keys in `tasks.json`, questions and answers, `board.md` guard. |
| `brief`, `trust`, `protocol`, `hook`, `index` | Start brief proof, pre-trust of the folder, generated `PROTOCOL.md` and prompts, the hook helper, the message index. |
| `breaker`, `budget`, `fleet`, `limits` | Milestone 5, each a struct owned by `Floor`: loop, storm, repeat, spend and ping-pong rules with the levels; token budgets and pause reasons; `fleet.json` writer; usage-limits reader. |
| `composer` | Milestone 6 (section 3.10), a struct owned by `Floor`: attachment store (copy, limits, delete), who may Steer, refusal reasons. The typing itself stays in `queue`. |
| `automations`, `secrets` | Milestone 8 (not built). `slack` is not in version 1. |

Memory, skills, event log, queue and board rules are pure and live in `am-core` (`memory`, `skills`, `eventlog`, `queue`, `board`); the engine calls them.

UI to engine: `EngineCommand` enum over a channel. Engine to UI: `EngineEvent` stream, drained by the UI on a 66 ms tick (`Backend::poll`). The UI never touches floor files directly.

### 2.3 Iced screens

One HTML mockup per screen in `app\design\` (Designer), one Iced module per screen in `am-app\src\screens\` (Frontend Developer).

| # | Screen | Mockup file | Milestone |
|---|--------|-------------|-----------|
| S1 | Welcome / open folder | `welcome.html` | 1 |
| S2 | Floor: agent list (state, last tool, tokens, cost, context %) + selected agent's terminal | `floor.html` | 1 |
| S3 | New / edit agent dialog | `agent-form.html` | 1 |
| S4 | Agent detail tabs: Terminal, Messages, Queue, Memory, Skills | `agent-detail.html` | 1 (Terminal, Messages), 2 (Queue), 4 (Memory, Skills) |
| S5 | Board: kanban + plan board | `board.html` | 3 |
| S6 | Ask me | `ask-me.html` | 3 |
| S7 | Guardrails: temps switch and caps, budgets, breaker status | `guardrails.html` | 1 (temps switch), 5 (rest) |
| S8 | Event log | `event-log.html` | 5 |
| S9 | Tab bar: one tab per folder (several floors) | `folder-tabs.html` | 2 |
| S10 | Automations: schedules and webhooks | `automations.html` | 8 |
| S11 | Connections: secrets (Slack is not in version 1) | `connections.html` | 8 |
| S12 | Providers: command, permission flag, default model, login test, brief test | `providers.html` | 2 (mid-turn input setting in 6) |
| S13 | Composer: the message box under every agent's terminal (Send, Steer, attachments) | `composer.html` | 6 |

The terminal pane is a custom Iced widget (`canvas`) that draws the `am-term` grid and forwards keys. The `iced_term` crate may be used if it matches the pinned Iced version; otherwise write the widget in-house (task M1-B03 decides).

### 2.4 On-disk layout

Per project folder (the floor). Paths are relative to `<project folder>\.agentmonitor\`.

```
PROTOCOL.md               written by the app at start; tells agents the rules below
registry.json             agent list: id, name, cwd, provider, model, role, goal, state, isTemp, permission mode
fleet.json                live status, rewritten every 3 s
log.jsonl                 event log, one JSON object per line
board.md                  free-text plan; only the orchestrator writes it
tasks.json                kanban cards
settings.json             temps switch, caps, budgets, key prefix, provider commands
spawn-requests\           orchestrator's temp requests; .done\ and .failed\ beside them
worktrees\<temp id>\      git worktree of an isolated temp
automations.json          scheduled missions and webhooks (no secrets)
agents\<id>\
  identity.md             written by the app: name, role, goal
  memory.md               has "## Rules (never moved)" part
  memory-archive.md       index of what moved out
  memory-archive-raw-N.md moved notes, word for word
  handoff.md              one section per piece of work, newest 12
  inbox\  inbox\.done\    delivered messages; handled messages
  inbox\.cancelled\       messages the user cancelled in the queue (milestone 2)
  queue.json              this agent's prompt queue, written by the app only (milestone 2)
  attachments\<owner id>\ copies of files and images sent to this agent; owner = queue item id or message id; written by the app only (milestone 6)
  .ack                    one-time code the agent writes to prove it got its brief (milestone 2)
  outbox\ outbox\.sent\ outbox\.failed\
  spawn-requests\         this agent's own temp requests
  agent-requests\         lead only: create, start, clear, restart another agent (added in milestone 1 fix B3)
  connections\requests\ connections\results\
  .claude\skills\<name>\SKILL.md
  .telemetry\events.jsonl hook and status-line capture (app-private)
  provider-settings.json  per-agent CLI settings the app generates (hooks, status line)
```

Machine-wide, in `%APPDATA%\AgentMonitor\`: `app.json` (open tabs in order, active tab, recently closed tabs, recent folders, window state, per-provider command, permission flag and default model). A floor that is open also holds `<floor>\.lock` so it cannot be opened twice. Secrets live in the OS keyring, not on disk.

File rules:
- Single writer per file. The app alone writes `inbox\`, `registry.json`, `fleet.json`, `log.jsonl`, `identity.md`. An agent writes only inside its own folder, plus `tasks.json`. The orchestrator also writes `board.md` and the root `spawn-requests\`.
- Every write is temp file then rename, so a reader never sees half a file.
- `tasks.json` has several writers: the app takes a file lock, re-reads, applies its change (ticket key, answer), writes back.
- Watchers use `notify` with a 2 second poll as fallback.

### 2.5 Data formats

Message (agent writes the first block, the app adds the second):

```json
{ "to": "<agent id> | lead | broadcast", "act": "request | inform | note | propose | query | agree | refuse | done",
  "subject": "...", "body": "...", "work": "AMN-12", "in_reply_to": "<message id>",
  "id": "2026-11-12T06-06-56-151Z-9916c9", "from": "<agent id>", "time": "<ISO 8601>", "hops": 1 }
```

Task card: `{ id, title, status (todo|doing|blocked|done), assignee, priority, deps[], humanQA[] }`. `humanQA` entry: `{ q, askedAt, from, a, answeredAt }`. The app assigns `id` (`AMN-1`, counter kept in `settings.json`). `assignee` is never cleared when status becomes `done`.

Spawn request: `{ objective (required), cwd (required), name, provider, command, model, isolate (default true), tokenCap }`.

`fleet.json`: schema in section 3.9 (milestone 5); it replaces the short entry first written here.

Milestone 5 also adds `<floor>\usage.json` (budget use per period), `%APPDATA%\AgentMonitor\limits.json` (usage-limit readings per provider), `delivery` (`idle` | `now`) on a queue item and `pauseReasons[]` in `queue.json`; all in section 3.9. The full list of event kinds is there too.

`log.jsonl` event kinds (milestones 1 and 2): `app-start`, `spawn`, `exit`, `message`, `wake`, `clear`, `breaker`, `budget`, `temp-start`, `temp-done`, `mission`, `webhook`, `slack`. Milestone 2 adds `floor-open`, `floor-close`, `queue-add`, `queue-edit`, `queue-cancel`, `queue-move`, `queue-pause`, `submit` (provider, source, proof, outcome, milliseconds), `brief` (confirmed or unconfirmed), `login-check`.

Queue item (`queue.json`, milestone 2): `{ id, source (user | agent | app | automation), kind (prompt | messages | clear | brief), text (for a prompt), messageIds[] (for messages), state (queued | delivering | delivered | failed | cancelled), addedAt, deliveredAt, attempts, error }`. Array order is delivery order.

Milestone 6 adds `attachments[]` to a queue item and to a message, and `delivery` to a message (it is already on a queue item). Both have defaults, so files written before milestone 6 load unchanged. Formats: section 3.10.

## 3. Process and PTY model

### 3.1 Starting an agent

1. Resolve the provider command with `which` (`claude`, or the configured Antigravity command). On Windows a `.cmd` shim is launched through `cmd.exe /c`.
2. Open a PTY with `portable-pty` (ConPTY on Windows), size taken from the terminal pane.
3. Spawn the CLI in the agent's working folder (or its worktree) with environment `AGENT_ID`, `AGENT_NAME`, `AGENT_DIR`, `FLOOR_ROOT`.
   Claude Code line: `claude --model <model> --add-dir <agent dir> --add-dir <floor root> --append-system-prompt <protocol brief> --settings <agent dir>\provider-settings.json`, plus `--permission-mode bypassPermissions` when the agent is set to skip prompts, plus `-c` when restoring after an app restart. Flags `--model`, `--add-dir`, `--append-system-prompt`, `--permission-mode`, `-c` are listed in `hive\COMMANDS.md`; `--settings` must be confirmed in the spike (M1-B02).
4. The CLI uses the user's existing login. The app never sets or reads an API key.
5. On Windows, all children are placed in one Job Object so they end if the app crashes.

### 3.2 Reading and writing

- One reader thread per PTY: bytes go into the emulator (`alacritty_terminal`), which keeps the grid and scrollback. The UI gets a redraw event at most 30 times a second.
- One writer queue per PTY with two sources: keys typed by the user in the terminal pane, and text injected by the app (wakes, clear). Injected text is sent only when the agent is idle and the user has not typed for 2 seconds, as one bracketed paste followed by Enter, so the two never interleave.

### 3.3 Knowing an agent's state (Claude Code adapter)

The app generates `provider-settings.json` per agent with:
- hooks for session start, prompt submit, before/after tool use, and stop (end of turn). Each hook runs `agent-monitor hook <event>`, which appends the JSON it receives on standard input to `.telemetry\events.jsonl`.
- a status-line command, also `agent-monitor hook statusline`, which receives model, cost and context-window figures.

The engine tails `events.jsonl`: prompt submit sets `active`; stop sets `idle`; tool events give `lastTool`; status-line records give tokens, cost and context %. The spike M1-B02 confirms the exact field names against the installed Claude Code version before the adapter is built.

### 3.4 Generic adapter (Antigravity and others)

`active` while the PTY produced output in the last 5 seconds, `idle` after that. `lastTool`, tokens, cost and context % show "n/a". Clear is done by ending the process and starting a new one. This adapter stays as `custom`. Dedicated adapters for Antigravity (`agy`, found on this PC on 2026-11-12) and the other providers come in milestone 2 (section 3.7).

### 3.5 Wake, clear, restart, teardown

- **Wake.** When a message lands in an inbox and the agent is idle, the app injects one prompt that prints the new messages in full. If the agent is active the wake waits for end of turn. After that turn ends, the printed files move to `inbox\.done\`. A `note` does not wake; it rides the next wake or a 30 minute timer.
- **Clear.** Inject "update your handoff.md and memory.md now"; wait for end of turn (timeout 3 minutes); inject `/clear`; inject the start brief (read handoff and Rules). Logged as `clear`.
- **Restart.** At app start, every non-archived agent in `registry.json` is listed at once; its session starts when the floor opens (Claude with `-c` to continue).
- **Archive.** Ends the process, keeps the folder, sets state `archived`. Restore starts it again.
- **Temp teardown.** On the temp's `done` message: deliver it, end the process, and for an isolated temp commit anything uncommitted to branch `temp/<id>`, remove the worktree, keep the branch if it has commits, remove the agent folder, name the branch in the delivered report.

### 3.6 Message queue (milestone 2, Feature 12)

What milestone 1 already does (`am-engine` `router.rs` and `floor.rs`): the router copies an outbox file to the recipient's `inbox\` at once. `floor.rs` then waits until the agent is idle, has no prompt in flight and the user has not typed for 2 seconds, and types one wake that prints every waiting inbox message, oldest first. A `note` does not wake. This "wake queue" is implicit: it is the content of `inbox\`, it has no order the user can change, nothing can be edited or cancelled, the user cannot see it, and a prompt the user sends from the UI is just one more inbox message.

What is new:

| Topic | Rule |
|-------|------|
| One queue per agent | Every prompt the app types into an agent's terminal is first an item in that agent's queue: a user prompt from the "send" box, a batch of agent messages, an app prompt (start brief, clear, breaker steer), an automation. Stored in `agents\<id>\queue.json`, so it survives a restart. |
| Messages still land in `inbox\` | Delivery to `inbox\` stays immediate (the file protocol does not change). The queue item points at the message ids. |
| Order | First in, first out. Agent messages that are neighbours in the queue are one item and go in as one wake. The user can move an item up, down or to the top. |
| When an item is typed | Only when all hold: the agent is idle, its brief is confirmed, nothing is in flight, the user has not typed in its pane for 2 seconds, no permission prompt is on screen, the agent is not paused (budget, breaker) and the queue is not paused. One item per turn. |
| `note` | A `note` joins the next agent-message item or goes after 30 minutes, as today. It never starts a turn by itself. |
| Edit and cancel | Edit: the user's own items while `queued`. Cancel: any `queued` item. An item that is `delivering` can no longer be changed. Cancelled agent messages move to `inbox\.cancelled\`. |
| Pause | The user can pause and resume one agent's queue. Items keep arriving while paused. |
| Proof of submit | After typing, the app confirms the prompt was submitted: by hook, else by screen, else by acknowledgement file. One retry. Then the item is `failed`, the queue pauses, the row shows the reason, and the user can retry or cancel. |
| Cap | 100 queued items per agent. Past that, a new agent message goes to the sender's `outbox\.failed\` with the reason, and a user prompt is refused in the UI. |
| Archive, clear, teardown | Archive keeps the queue and resumes it on restore. Clear is itself a queue item; items behind it wait for the new start brief. A temp's queue is dropped at teardown and logged. |
| Typing in the pane | Not queued. It goes straight to the CLI (assumption B4). |
| UI | Queue tab per agent and a count on the agent row. The UI gets the queue from engine events, never from the file. |

### 3.7 Providers (milestone 2, Features 13 and 15)

Finding (`docs\research-subscriptions.md`): the reference app runs each agent as the vendor's subscription CLI in a pseudo-terminal and never calls a model API. Agent Monitor does the same. Tokens and cost are whatever the CLI itself reports; the dollar figure is an estimate and is labelled so.

Each provider is one adapter with a capability record. Values marked (?) are not verified on this PC and are settled by spike M2-B08.

| Provider | Command | Skip-permission flag | Brief at launch | Typing a later prompt | Idle / busy | Tokens and cost | Login check |
|----------|---------|---------------------|-----------------|-----------------------|-------------|-----------------|-------------|
| `claude` | `claude` | `--permission-mode bypassPermissions` | typed (works today) | bracketed paste, then Enter | hooks (`UserPromptSubmit`, `Stop`) | status line | `claude auth status` |
| `antigravity` | `agy` | `--dangerously-skip-permissions` | `--prompt-interactive <text>` | plain typing, then Enter (?) | screen markers; hooks through `--settings` (?) | n/a unless the spike finds a source | `agy models` succeeds (?) |
| `gemini` | `gemini` | `--approval-mode yolo` | `-i <text>` | bracketed paste (?), then Enter | screen markers; `gemini hooks` (?) | n/a (?) | (?) |
| `opencode` | `opencode` | `--auto` | `--prompt <text>` | (?) | screen markers | `opencode stats` (?) | `opencode auth` (?) |
| `codex` | `codex` (?) | `--dangerously-bypass-approvals-and-sandbox` (?) | positional prompt (?) | (?) | screen markers (?) | (?) | `codex login status` (?) |
| `cursor` | `cursor-agent` (?) | `--force` (?) | positional prompt (?) | (?) | screen markers (?) | (?) | `cursor-agent status` (?) |
| `custom` | user's command | user's flag | no | plain typing, then Enter | quiet-time (5 s) | n/a | none |

Rules for every provider:
- The command, flag and default model are settings (`app.json`), editable on the Providers screen. A per-agent command still overrides.
- **Login check** before the first start of an agent and from the "test login" button. Not logged in: the agent is not started, the row says `not logged in`, and the terminal pane opens the CLI's login so the user can finish it.
- **Brief-delivery check.** The start brief (and a temp's objective) carries a one-time code. Where the CLI takes a first prompt at launch, the brief is passed that way; a long brief is written to `agents\<id>\brief.md` and the launch prompt tells the agent to read that file, so nothing is cut by command-line length. Otherwise the brief is the first queue item. The agent counts as `ready` only after proof: the hook shows the prompt text, or the screen shows the turn started, or the agent wrote the code to `agents\<id>\.ack`. No proof within 60 seconds: one retry, then `brief unconfirmed` on the row and a report to the orchestrator. This is the case seen on the reference floor, where an Antigravity temp got 627 characters instead of its task and reported "no job in dispatch".
- **No injection at a permission prompt.** Screen markers per provider tell "input box ready" from "waiting for approval"; the queue holds while approval is pending.
- **No API key.** `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` are removed from the child's environment unless the agent opts out.
- Figures a provider cannot give show "n/a", never 0.

### 3.8 Tab bar and several floors (milestone 2, Features 9 and 14)

- One tab is one working folder with its own floor (`<folder>\.agentmonitor\`), orchestrator, agents, queues, settings and event log. Nothing crosses floors.
- The engine holds a map of floors. Every command and event carries the floor id. The UI shows the active tab's floor; the others keep running.
- **Add:** "+" or Ctrl+T opens the folder picker (and the recent list). A folder that is already open is brought to the front, not opened twice. A lock file stops a second app window from running the same floor.
- **Switch:** click or Ctrl+Tab. Each tab remembers its screen and selected agent. A tab shows the folder name, the number of active agents, and a badge for unread messages and open questions.
- **Close:** "x" or Ctrl+W. If agents are active the app asks first. Closing stops that floor's agents; sessions stay resumable. "Reopen closed tab" brings back the last 10.
- **Restart:** `app.json` keeps the open tabs in order and the active tab. At start every tab is shown at once; the active floor starts first and the others start behind it.
- Limit: 8 open tabs (setting). More tabs than fit go to an overflow menu.

### 3.9 Guardrails and monitoring (milestone 5, Features 8 and 11)

Rewritten 2026-11-15 from the user's answers on card AMN-21 (Q5 to Q8), the Fable review (`docs\review-unfinished-milestones.md`, R5.1 to R5.9) and `docs\spike-limits-meter.md`.

**Forced delivery, "deliver now" (R5.1).** The queue types only when an agent is idle, so a message for an agent stuck inside one turn would wait forever. A queue item gets a field `delivery`: `idle` (default, today's behaviour) or `now`. A `now` item goes ahead of every queued item and is typed without waiting for idle. It is still held while a permission prompt is on screen (F15.5) and while the user typed in that pane in the last 2 seconds; if it cannot be typed within 60 seconds it is `failed` and logged. How it is typed is a field of the provider's capability record, `midTurnInput`: `join` (type and Enter while busy; the CLI takes the text into the running turn) or `interrupt` (send Esc, wait up to 10 seconds for the idle marker, then type). Claude Code is `join` (confirmed by spike M5-B00: text typed during a turn is taken into the running turn); every other provider is `interrupt`; the key is a setting for `custom`. Proof of submit is the same as for any item (F12.5). In milestone 5 only the app uses `now` (breaker messages). The composer's Steer (Feature 16) reuses the same path later; no UI for it in this milestone.

**Counted tokens (R5.2).** Budgets and the spend rule count *new output tokens plus new uncached input tokens* (input plus cache creation). Cache reads are never counted, so a long context is not charged again on every turn. Source for Claude Code: the status-line record's `context_window.current_usage`; for OpenCode: the screen footer figure (best effort). Spike M5-B00 (`spike-guardrails.md`): `total_input_tokens` is the size of the latest call and includes cache reads, so counted tokens are summed per call from the `current_usage` triple; the defaults below are the measured ones. The agent row keeps showing the CLI's own total ("tokens"); the budget bar shows counted tokens.

**Token budgets (Q5).** Setting `budgetPeriod`: `rolling5h` (default) or `daily`. Rolling: the sum of counted tokens in the last 5 hours, kept in 5-minute buckets. Daily: since 00:00 local time. Defaults (measured, `spike-guardrails.md` section 4): floor 4 000 000, per agent 600 000 per period; a temp uses `tokenCap` from its spawn request when set. Use is stored in `<floor>\usage.json` (`{ schema, period, agents: { "<id>": [ { start, tokens } ] }, overrides[] }`, buckets older than 48 hours dropped), written atomically at most every 10 seconds and at exit, and loaded at start, so a restart does not reset a budget (R5.4). At 80 % a `budget` warning event is written. Crossing a limit: the running turn finishes, the agent gets pause reason `budget`, the orchestrator gets a `note`. The floor budget pauses every agent, the orchestrator too. The pause clears by itself when use falls under the limit (rolling) or at 00:00 (daily); the user can also raise the limit or choose "resume until the window clears" (an entry in `overrides`).

**Usage-limits meter (Q6, Feature 8).** The app reads each provider's own limit windows and shows them as a meter; it is the budget for providers with no token figures. Sources (spike): Claude Code from status-line `rate_limits` and `claude -p "/usage" --output-format json`; Antigravity from `agy -p "/usage" --output-format json`; both cost no model turn. Gemini, OpenCode, Codex, Cursor and custom report nothing usable and show "n/a". Readings are machine-wide (limits belong to the account): `%APPDATA%\AgentMonitor\limits.json`, one entry per provider: `{ provider, status (ok | no-reading | n/a | not-logged-in | not-installed | error), plan, readAt, source, windows: [ { group, id, window ("5h" | "weekly" | other), usedPct, resetsAt } ] }`. Poll rules are in the spike, section 3. A poll is a plain child process (API key variables removed, 20 second timeout), never typed into an agent's terminal.
- Settings (in `app.json`, for all folders): `limitWarnPct` 80, `limitPausePct` 90, per provider.
- A window at or over `limitPausePct`: every agent on that provider (for Antigravity: on that model group) in every open tab gets pause reason `limit` with `until = resetsAt` after its running turn finishes. It clears when a new reading is under the threshold, or one minute after `resetsAt` when no reading can be taken. The user can "resume anyway" until the reset.
- A provider with status other than `ok` is never paused by the meter; its agents carry a "not budgeted" badge when they also have no token figures.
- A reading older than 15 minutes while an agent of that provider is active is shown as stale and refreshed.

**One pause record (R5.5).** `queue.json` replaces `paused` and `pause_reason` with `pauseReasons[]`: `{ reason (user | delivery-failed | budget | limit | constrain | breaker-stop), since, detail, until }`. The queue types nothing while the list holds any reason other than `constrain`; with `constrain` it types only items whose source is the user or the orchestrator. Each reason is added and removed on its own: resuming one does not clear another. An old file with `paused: true` loads as reason `user` (or `delivery-failed` when `pause_reason` was set). The row shows the strongest reason in this order: `breaker-stop`, `limit`, `budget`, `delivery-failed`, `constrain`, `user`; the tooltip lists all.

**Breaker rules (R5.3, R5.6).** All thresholds are settings; the defaults are part of the criteria.

| Rule | Trips when | Providers covered |
|------|-----------|-------------------|
| loop | the same tool with the same input 5 times in a row | Claude Code (hooks) |
| storm | 8 failed tool calls within 10 minutes (failed = a `PostToolUseFailure` hook event, confirmed by spike M5-B00) | Claude Code (hooks) |
| repeat | the same outbox message (same `to`, `act`, `subject`, `body`) 3 times within 10 minutes, or the same screen text at the end of 5 turns in a row | every provider |
| spend | more than 400 000 counted tokens within 10 minutes (measured default) | providers with token figures (Claude Code; OpenCode best effort) |
| ping-pong | 6 messages between the same two agents within 10 minutes, none with `in_reply_to`; `note` is not counted; both agents trip | every provider |

**Breaker levels (Q7).** Per agent, each new trip moves one level up; a level drops one step after 30 minutes without a trip; `stop` never clears by itself.
- `steer`: a `Circuit breaker: steer` message, sent "deliver now".
- `constrain`: a `Circuit breaker: constrain` message sent "deliver now", plus pause reason `constrain` (the queue holds everything except items from the user and the orchestrator).
- `stop`: the process is ended, pause reason `breaker-stop`, state `stopped`; only Restart from the UI clears it.
- Reset level is a button; it also removes `constrain`.

**The orchestrator (Q8).** Budgets, the meter and the breaker apply to the orchestrator like any agent. When the orchestrator is paused, constrained or stopped by a guardrail, the app (a) shows a banner on every screen of that floor naming the reason and the action, and (b) creates a blocked card assigned to `lead` with one question from `app` ("Orchestrator paused: <reason>. What now?") and options that fit the reason: Resume until the window clears, Raise the limit, Restart, Keep paused. It appears in "Ask me" like any question (Feature 5); the answer is saved on the card and the app carries it out. One open card per reason; the banner and the card close when the reason clears.

**`fleet.json` (R5.7).** Written atomically every 3 seconds and named in the generated `PROTOCOL.md` so the orchestrator knows it exists. `null` means "n/a".

```json
{ "schema": 1, "writtenAt": "<ISO>", "floor": "<folder>", "budgetPeriod": "rolling5h",
  "floorBudget": { "limit": 2000000, "used": 395500, "pct": 20 },
  "limits": [ { "provider": "claude", "status": "ok", "group": null, "window": "5h", "usedPct": 52, "resetsAt": "<ISO>", "readAt": "<ISO>" } ],
  "agents": [ { "id": "", "name": "", "role": "", "provider": "", "model": "", "isTemp": false,
    "state": "active | idle | paused | stopped | archived", "pauseReasons": [], "breakerLevel": "none | steer | constrain | stop",
    "lastTool": null, "tokens": null, "countedTokens": null, "budgetLimit": null, "budgetPct": null,
    "limitGroup": null, "limitPct": null, "costUsd": null, "contextPct": null,
    "queueLen": 0, "inboxBacklog": 0, "lastActive": "<ISO>" } ] }
```

**Event log (R5.8).** One list of kinds, each in a filter group:
- app: `app-start`, `app-stop`, `settings`, `floor-open`, `floor-close`
- agents: `spawn`, `exit`, `archive`, `restore`, `clear`, `brief`, `login-check`, `trust-accepted`, `temp-start`, `temp-done`, `temp-held`
- messages: `message`, `wake`, `submit`
- queue: `queue-add`, `queue-edit`, `queue-cancel`, `queue-move`, `queue-pause`, `queue-fail`
- guardrails: `breaker`, `budget`, `limit`, `pause`, `resume`
- later milestones: `mission`, `webhook`, `secret`

Rotation: at 10 MB `log.jsonl` becomes `log.1.jsonl`; 3 older files are kept. The log writer masks values: every string registered with it is replaced by `***` in any field before the line is written. The registry is empty until secrets exist (Feature 10); the masking and its test are built now.

**Terminal pane (R5.9).** New criterion F11.3: select text with the mouse, copy it (Ctrl+Shift+C), search the scrollback (Ctrl+F, next and previous).

### 3.10 Composer (milestone 6, Feature 16)

Written 2026-11-15 from Feature 16 and the user's decisions of 2026-11-15, the Fable review (`docs\review-unfinished-milestones.md`, R6.1 to R6.6), the composer walkthrough in `architecture-review.md` section 5, and the spike `docs\spike-steer.md`. Reference picture: `design\ref\composer-reference.png`. Features 16 and 17 are pre-approved: no user review gate, the Designer's defaults stand.

**What already exists (milestone 5).** A queue item has `delivery` (`idle`, `now`). `Floor::add_forced_item` puts a `now` item ahead of the queue and types it without waiting for idle; `Provider::mid_turn_input()` says `Join` (Claude Code) or `Interrupt` (Esc, wait up to 10 seconds for idle, then type); it is held at a permission prompt and by the 2 second typing guard, and fails after 60 seconds. `EngineCommand::QueueSteer { agent, text }` exists with no UI. The composer's Steer is a user of this path, not a second one.

**The box (R6.1).** One composer sits under the terminal of every agent, the orchestrator included. It replaces the "add prompt" box of the Queue tab: there is one place to write to an agent. The Queue tab keeps the list (order, edit, cancel, move, pause). Keys typed inside the terminal pane still go straight to the CLI and are not queued (assumption B4).

| Part | Rule |
|------|------|
| Text | Several lines. Enter sends, Shift+Enter is a new line. Empty text with no attachment cannot be sent. |
| Mode | **Send** (default) or **Steer**, a two-part switch. The label beside it names the effect: "delivers when idle" or "delivers now". After a Steer is sent the switch goes back to Send. |
| Send | The message becomes a queue item with `delivery: idle`, source `user`. It is typed when the agent is idle, in queue order (Feature 12). |
| Steer | The message becomes a queue item with `delivery: now`, source `user`. On an idle agent it is typed at once, ahead of everything queued. On a busy agent it follows the provider table below. |
| Attachments | Buttons for file or image and for folder; paste and drag also work. Each attachment is a chip with its name, size and a remove button. |
| Draft | Text, mode and chips are kept per agent while the app runs (on `Tab`), so switching agent or tab loses nothing. A draft is not saved across an app restart. |
| Disabled | The send button is off, with the reason shown, when the agent is archived or stopped, is not started, or its brief is unconfirmed. |
| Voice | Not in this milestone and no microphone button is drawn. Voice input is built with Feature 18 (milestone 10) on the same microphone and Whisper engine; push-to-talk works only while the app has focus; the transcript text is what is sent and the audio file stays on the PC for the user (R6.6). |

**Steer per provider (user decision: join where the CLI takes typed input mid-turn, otherwise interrupt).** Spike result, `docs\spike-steer.md`:

| Provider | `midTurnInput` | How a Steer is typed into a busy agent | Proof of submit | Verified |
|----------|----------------|----------------------------------------|-----------------|----------|
| `claude` | `join` | Bracketed paste, Enter. The running turn takes the text in; nothing is interrupted. | `UserPromptSubmit` hook inside the turn | Yes (2.1.325) |
| `antigravity` | `join` + `midTurnSendKey` Alt+M | Type, Enter, then Alt+M (`ESC m`) one second later. Without Alt+M the CLI holds the text in its own queue until the running step ends. | Screen: `Sending to agent...` or the text as a `> ` line | Yes (1.5.9) |
| `opencode` | `join` | Type, Enter; the CLI holds the text under the running step and uses it in the same turn. | Screen | Yes (2.1.3, M6-B04 probe) |
| `gemini`, `codex`, `cursor` | `interrupt` | As `opencode`. | Screen | No (login refused, or not installed) |
| `custom` | setting, default `interrupt` | As set. | Screen or quiet time | n/a |

- `midTurnInput` and the new `midTurnSendKey` (bytes sent after Enter, empty by default) are part of the provider's capability record and editable per provider on the Providers screen (the gap noted in the milestone 5 backend report).
- Finding from the spike: while Antigravity holds a typed message, its bottom line reads `Press up to edit queued messages` instead of `esc to cancel`. The screen classifier must count that line and the spinner lines (`Generating...`, `Running command...`, `Working...`) as busy.

**Steer against the other rules (R6.3).**
- Held while a permission prompt is on screen (F15.5) and while the user typed in that pane in the last 2 seconds. Not typed within 60 seconds: the item is `failed` with the reason and logged (`queue-fail`); a failed Steer does not pause the queue.
- Refused at once, with the reason shown in the composer, when the agent's queue holds a pause reason that blocks everything (`budget`, `limit`, `breaker-stop`, `user`, `delivery-failed`). With `constrain` alone a Steer from the user or the orchestrator passes, like any of their items.
- Refused when the agent is archived, stopped, not started, or its brief is unconfirmed.
- A Steer is never merged with a neighbouring item and cannot be edited: it is typed or it fails.
- Each Steer writes one `steer` event (agent, source, method `idle` | `join` | `interrupt`, outcome, milliseconds).

**Who may Steer (user decision).** The user, from the composer, and the orchestrator, through the file protocol: a message from `lead` with `"delivery": "now"`. A message with `"delivery": "now"` from any other agent is delivered as a normal queued message (`idle`); the app writes a `steer-denied` event and the sender gets no error. The app's own breaker messages keep using `now`.

**Attachments (user decision: files and images are copied into the floor, a folder is passed as a path, copies are deleted with the message).**

| Topic | Rule |
|-------|------|
| Kinds | `image` (png, jpg, jpeg, gif, webp, bmp), `file` (anything else), `folder`. |
| Ways in | Pick (file dialog, several at once; folder dialog), drag onto the composer, paste an image from the clipboard. A pasted image is saved as `pasted-<time>.png`. |
| Draft files | The UI may not write floor files. A pasted image is written to `%TEMP%\AgentMonitor\drafts\`; picked and dragged items are only paths. The engine copies at send time and deletes a draft file after copying it. Draft files older than one day are removed at app start. |
| Where copies live | `agents\<recipient id>\attachments\<owner id>\<name>`. The owner is the queue item id for a composer message and the message id for an agent's message. A name that already exists in that folder gets a number in front (`2-report.pdf`). Names are cleaned: no path separators, no reserved Windows device names. |
| Folder | Not copied. Its absolute path is passed. A folder that does not exist is refused. |
| Limits (settings) | 10 attachments per message, 25 MB per file, 100 MB per message. Over a limit: the chip is refused in the composer with the reason; for an agent's message the outbox file goes to `outbox\.failed\` with the reason. |
| Copying | On a helper thread, never on the engine thread. The queue item is added when every copy is finished; a failed copy removes the partial copies and reports the error, and nothing is queued. |
| What the agent gets | Paths in the prompt text, after the message, under the line `Attachments (read them from these paths):`, one per line as `- <kind>: <absolute path> (<size>)`. Every provider gets a path: inside a pseudo-terminal no CLI has another image input (R6.4). |
| Reading without a prompt | The attachments folder must be readable by the agent with no permission prompt. When the agent's working folder does not contain the floor, the agent's own folder is added at launch where the CLI supports it (`--add-dir` on Claude Code and Antigravity). |
| Deleting copies | The copies of a queue item are deleted when the item is cancelled, when it leaves the finished list (the newest 30 finished items are kept), and when the agent is removed or a temp is torn down. The copies of an agent's message are deleted when the message is cancelled or the agent is removed. Milestone 7 (shared inbox) may tie them to the inbox post instead. The user's original files are never touched. |
| Edit and cancel | A queued `idle` item of the user can be edited: text, and add or remove attachments. Cancel works as for any item and deletes the copies. |

**Formats (R6.2).** Every new field has a default, so a `queue.json`, an inbox file and an outbox file written before milestone 6 load unchanged, and a file with the new fields is read by old code as before (unknown fields are ignored).

Attachment record, the same in a queue item and in a delivered message:

```json
{ "kind": "image | file | folder", "name": "shot.png",
  "path": "<absolute path the agent reads>", "size": 182340, "source": "<original path, or null when pasted>" }
```

`size` is bytes, `null` for a folder.

| Where | New field | Default | Note |
|-------|-----------|---------|------|
| Queue item (`queue.json`) | `attachments[]` | empty, left out when empty | `delivery` exists since milestone 5 (`idle` when missing) |
| Message draft (agent's outbox file) | `attachments[]` of `{ "path": "<absolute path>", "name": "<optional>" }` | empty | The app works out `kind` and `size`, copies files and images, and writes the full record into the delivered message. A path that does not exist sends the file to `outbox\.failed\`. |
| Message draft | `delivery`: `idle` or `now` | `idle` | `now` is honoured for `lead` only |
| Delivered message (inbox file) | `attachments[]` (full records), `delivery` | empty, `idle` | |
| `EngineCommand::QueueAdd` | `attachments`, `delivery` | | `QueueSteer { agent, text }` stays as the short form with no attachments |
| `EngineCommand::QueueEdit` | `attachments` | | |
| `QueueItemView` | `attachments`, `delivery` | | The UI shows chips and a "steer" tag |
| Event kinds | `steer`, `steer-denied` | | group "queue"; `queue-add` data gains the attachment count |
| Provider capability record | `midTurnSendKey` | empty | `midTurnInput` exists since milestone 5 |

The generated `PROTOCOL.md` gains a short part: how to attach (`attachments` in an outbox message), that only `lead` may use `"delivery": "now"`, and how attachments arrive (paths in the wake text).

**Where the code goes (`architecture.md` section 7; no new code in `floor.rs`, `app.rs`, `engine_backend.rs`, `fake.rs` beyond one call each).**

| Crate | New or changed |
|-------|----------------|
| `am-core` | New `attachment.rs` (record, kind from the extension, name cleaning, limits, the prompt lines). `queue.rs` and `message.rs` gain the fields. `layout.rs`: `AgentLayout::attachments()`, `attachments_of(owner)`. `eventlog.rs`: the two kinds. |
| `am-engine` | New `composer.rs`: `struct Composer` owned by `Floor` (copy jobs with `poll_copies`, delete, refusal reasons, who may Steer). `queue.rs`: the send key after a `join`, the attachment lines in the typed text, delete on cancel and trim. `router.rs`: attachments and `delivery` of a message. `provider*.rs`: `midTurnSendKey`, the Antigravity busy lines. `protocol.rs`: wording. `api.rs`: the fields. |
| `am-app` | New `screens\composer.rs`, `update\composer.rs` (`ComposerMsg`, `ComposerUi` on `Tab`), `composer_map.rs` (mapping, called from `engine_backend.rs`), `attach.rs` (clipboard image, drop, pickers, draft files). First the split of `App::update` (architecture review item 3). |

Review item 4 (remove the doubled command type) is planned for the start of milestone 7, before the shared inbox.

## 4. Milestones

Order is fixed. Each milestone ends runnable, tested and reviewed. Criteria codes (F1.1 and so on) are defined in section 6.
Renumbered 2026-11-12: a new milestone 2 was inserted, the old milestones 2, 3, 4 became 3, 4, 5, and the old milestone 5 (multiple folders) was merged into the new milestone 2. Task ids moved with them (old `M2-*` is now `M3-*`, and so on). Milestone 1 is done (`docs\test-report-m1.md`, `docs\review-m1.md`).

| # | Milestone | Features | Ends when |
|---|-----------|----------|-----------|
| 1 | Vertical slice: agents, orchestrator, messaging | 1, 2, 3 (+ 11.1 terminal pane, minimal 11.2 log) | User opens a folder, creates agents, watches them work, the orchestrator starts a temp, messages are delivered and wake the receiver, all survives a restart |
| 2 | Message queue, folder tabs, providers (added 2026-11-12 at the user's request) | 9, 12, 13, 14, 15 | Prompts wait in a visible per-agent queue and are typed only when the agent is idle; several folders open as tabs and come back after a restart; agents run on Claude, Antigravity, Gemini, OpenCode, Codex and Cursor CLIs with a proven brief delivery |
| 3 | Board and questions (was 2) | 4, 5 | Kanban, plan board and Ask me work end to end |
| 4 | Memory and skills (was 3) | 6, 7 | Caps, archive, handoff trim, clear-with-summary, skill install/list/remove |
| 5 | Guardrails and monitoring (was 4) | 8, 11 | Breaker with forced delivery, token budgets (rolling 5 hours or daily), usage-limits meter, fleet file, full event log screen (section 3.9) |
| 6 | Composer (card AMN-22) | 16 (voice in 10) | A message box under every terminal sends to the queue (Send) or at once (Steer, per provider), with image, file and folder attachments stored in the floor (section 3.10) |
| 7 | Shared inbox (chat) | 17 | One chat per floor for the user's posts and the agents' reports; plan: plan-m7.md |
| 8 | Automations and connections (was 6) | 10 | Missions (with "pending" after a closed app), webhooks on 127.0.0.1, the approval setting, secrets. Slack is not in version 1; plan: plan-m8.md (replaces older automations text) |
| 9 | Hardening and release (was 7) | all | Full regression, release build, user docs; plan: plan-m9.md |
| 10 | Meeting recorder (user review gate) | 18, composer voice (F16.8) | Screen, system audio and microphone recorded; local Whisper transcript; plan: plan-m10.md |
| 11 | Meeting assist (user review gate; built 2026-12-16) | 19 | Realtime or after-finished suggestions; plan: plan-m11.md (sections 3 and 4 hold the tasks and mockups; merged pointers in section 2.6 below) |
| 12 | Agent activity log (added 2026-11-16; built after 9, before 10 and 11) | 20 | Per-agent Activity tab: turns, tool calls, messages, queue, files changed, guardrail events; from the hook events already captured; plan: plan-m12.md |
| 13 | Skip-permissions config per model (added 2026-11-18 at the user's request) | 21 | A per-provider, per-model "skip permissions" setting, true for all on the first run, applied to new agents and temps, overridable per agent; plan: plan-m13.md (written 2026-11-18) |

Renumbered 2026-11-15 (user's build order after milestone 5: composer, shared inbox, automations, hardening; then the medium milestones). Task ids moved: old `M6-*` (automations) is now `M8-*`, old `M7-*` (hardening) is now `M9-*`. Milestones 6 and 7 have no user review gate (Features 16 and 17 are pre-approved); milestones 10 and 11 keep it.

## 5. Tasks per milestone

Owner short names: **DES** Designer, **BE** Backend Developer, **FE** Frontend Developer, **TST** Tester. Reviewer reviews each milestone after Tester; Documentation updates `Progress\` at each hand-off (work queue in CLAUDE.md). BE and FE tasks without a dependency between them run in parallel.

### Milestone 1: vertical slice (Features 1-3)

| ID | Owner | Task | Depends on | Criteria |
|----|-------|------|-----------|----------|
| M1-D01 | DES | Mockups `welcome.html`, `floor.html`, `agent-form.html`, `agent-detail.html` (Terminal and Messages tabs), temps switch part of `guardrails.html`. Include a shared style sheet with colours, type and spacing the Iced theme will copy. | none | F1.1, F1.3, F1.4, F2.3, F11.1 |
| M1-B01 | BE | Scaffold the workspace: four crates, pinned dependencies, `rustfmt` and `clippy` settings, `.gitignore`, a smoke test. `cargo build --workspace` passes. | none | enables all |
| M1-B02 | BE | Spike, written up in `docs\spike-claude-cli.md`: start Claude Code in a PTY on Windows, confirm `--settings`, hook events, status-line fields, typing a prompt, `/clear`. Record what was confirmed and what was not. Try the Antigravity command if the user has given it. | M1-B01 | F1.2, F1.3 |
| M1-B03 | BE | `am-term`: PTY spawn, resize, read, write, kill; emulator grid and scrollback; decide `iced_term` or in-house widget and record why. | M1-B01 | F1.2, F11.1 |
| M1-B04 | BE | `am-core`: path layout, atomic write, registry (create, edit, archive, restore, load), agent folder creation with `identity.md`, seed `memory.md` and `handoff.md`. | M1-B01 | F1.1, F1.4 |
| M1-B05 | BE | `am-core`: message schema, validation, id and time stamping, `.sent` and `.failed` handling. | M1-B01 | F3.2 |
| M1-B06 | BE | `am-engine`: `Provider` trait, `claude` adapter (launch line, `provider-settings.json`, telemetry tail), `generic` adapter, `agent-monitor hook` helper mode. | M1-B02, M1-B03 | F1.2, F1.3 |
| M1-B07 | BE | `am-engine`: supervisor. Start, stop, archive, restore; restore the list at app start; Job Object on Windows; `EngineCommand` and `EngineEvent` channel. | M1-B04, M1-B06 | F1.1, F1.3, F1.4 |
| M1-B08 | BE | `am-engine`: router. Watch outboxes, deliver to inboxes, `broadcast`, wake queue with idle check, `note` batching, hop limit, move to `.done` after the turn. | M1-B05, M1-B07 | F3.1, F3.2 |
| M1-B09 | BE | Orchestrator: one `lead` per floor created when a folder opens; generated `PROTOCOL.md`; orchestrator clear command (basic `/clear`; the summary step comes in milestone 4). | M1-B07, M1-B08 | F2.1 |
| M1-B10 | BE | Temps: spawn-request watcher (root and per agent), temps switch and concurrency cap in `settings.json`, optional git worktree, brief on start, teardown on `done`, `.done` and `.failed` with a reason. | M1-B09 | F2.2, F2.3 |
| M1-B11 | BE | Minimal event log: `app-start`, `spawn`, `exit`, `message`, `temp-start`, `temp-done` to `log.jsonl`. | M1-B07 | F11.2 (part) |
| M1-F01 | FE | App shell: Iced application, theme from the mockup style sheet, engine subscription, navigation, welcome screen with folder picker. | M1-B01, M1-D01 | F1.4 |
| M1-F02 | FE | Terminal pane widget: draw the grid, cursor, colours, scrollback; forward keys and paste; resize. | M1-B03 | F1.2, F11.1 |
| M1-F03 | FE | Floor screen: agent list with live state, last tool, tokens, cost, context %; select an agent to see its terminal; archive and restore actions. | M1-F01, M1-B07 | F1.3, F1.4 |
| M1-F04 | FE | New / edit agent dialog: name, working folder, provider, model, role, goal, permission mode; validation. | M1-F01, M1-B04 | F1.1 |
| M1-F05 | FE | Messages tab (inbox and sent for the selected agent) and the temps switch with cap. | M1-F03, M1-B08, M1-B10 | F3.1, F2.3 |
| M1-T01 | TST | Unit tests for `am-core`: registry round trip, message validation, stamping, atomic write. | M1-B04, M1-B05 | F1.4, F3.2 |
| M1-T02 | TST | Integration tests for `am-engine` with a fake provider (a small script standing in for a CLI): delivery, wake order, `note` not waking, temp start and teardown, switch off holds the request, cap respected. | M1-B08, M1-B10 | F2.1-F2.3, F3.1 |
| M1-T03 | TST | Manual run with the real Claude Code CLI against every criterion of Features 1-3; report pass or fail per criterion in `Progress\`. Includes restart survival. | all M1 | F1.1-F3.2 |

Parallel lanes: DES (D01) alongside BE (B01-B05). FE starts F01 after B01 and D01, F02 after B03. BE B06-B11 and FE F03-F05 then run side by side.

### Milestone 2: message queue, folder tabs, providers (Features 9, 12-15)

Design detail: sections 3.6 (queue), 3.7 (providers), 3.8 (tabs). Research behind it: `docs\research-subscriptions.md`. "L" numbers are the later items of `docs\review-m1.md`.

| ID | Owner | Task | Depends on | Criteria |
|----|-------|------|-----------|----------|
| M2-D01 | DES | Mockups: `folder-tabs.html` (tab bar: add, switch, close, badges, overflow), Queue tab in `agent-detail.html` and the queue count on the agent row in `floor.html`, provider picker with login state in `agent-form.html`, `providers.html` (per-provider command, flag, login check, brief test). | none | F9.1, F12.2, F12.3, F14.1-F14.3, F15.1, F15.3 |
| M2-B01 | BE | Engine owns the message index (L8): the engine keeps inbox, sent, done and queue lists per agent and sends changes as events; `am-app` stops reading floor files. Cache terminal history rows. | none | F12.2 (enables), F14.4 |
| M2-B02 | BE | `am-core` queue model: `agents\<id>\queue.json` (item id, source, kind, text or message id, state, times, position), atomic write, load at start, cap of 100 items, widen message ids to 12 hex characters and create inbox files with `create_new` (L3). | none | F12.1, F12.4 |
| M2-B03 | BE | `am-engine` `queue` module replacing the wake queue in `floor.rs`: every prompt to an agent (user prompt, agent message batch, app prompt, clear, start brief) is a queue item; delivery rules of section 3.6; pause and resume per agent; `queue-*` events; `note` rule kept. Fix L1 (a temp's `done` is delivered before the temp is ended, and a failed delivery still frees the cap). | M2-B01, M2-B02 | F12.1, F12.4, F12.5 |
| M2-B04 | BE | Queue commands: `QueueAdd`, `QueueEdit`, `QueueCancel`, `QueueMove`, `QueuePause`, `QueueResume`. Edit and move are refused once an item is being delivered. Cancelled agent messages move to `inbox\.cancelled\`. | M2-B03 | F12.3 |
| M2-B05 | BE | Submit proof (L10): after each delivery, confirm by hook, else by screen (text gone from the input box and output started), else by acknowledgement file. One retry, then the item is `failed`, the queue pauses and the UI shows why. Replaces the timed retry Enter. | M2-B03 | F12.5, F15.4 |
| M2-B06 | BE | Several floors: `Engine` holds a map of `Floor` by floor id; every `EngineCommand` and `EngineEvent` carries the floor id; open, close, reorder; a lock file per floor so a folder cannot be opened twice (also by a second app window); `.agentmonitor/` written to `.git\info\exclude` when the folder is a repo (L2). | M2-B01 | F9.1, F14.1, F14.2 |
| M2-B07 | BE | Tab state in `%APPDATA%\AgentMonitor\app.json`: ordered open tabs, active tab, recently closed (10). Restore at start: every tab is listed at once, the active tab's floor starts first, the others start in the background. Close tab stops that floor's agents (sessions stay resumable). | M2-B06 | F14.3, F14.4 |
| M2-B08 | BE | Spike, written up in `docs\spike-providers.md`: for `agy`, `gemini`, `opencode` (installed) and `codex`, `cursor-agent` (when the user installs them): launch in a PTY, permission flag, brief at launch (`-i`, `--prompt`, positional), typing and Enter, idle signal, hook or status-line support, session resume, login check, token source. Record verified and not verified per provider. | none | F15.2, F13.1 |
| M2-B09 | BE | Provider registry: one adapter per provider behind the `Provider` trait with a capability record (brief at launch, bracketed paste, hooks, tokens, resume, login check). Adapters: `claude` (exists), `antigravity`, `gemini`, `opencode`, `codex`, `cursor`, `custom` (generic). Per-provider default command, permission flag and default model in settings (L9: a permanent agent no longer takes the temp model). Drop the `god` alias (L12). | M2-B08 | F15.1, F15.2 |
| M2-B10 | BE | Brief-delivery check for every provider: the start brief and each temp objective carry a one-time code; the brief goes in at launch where the CLI allows it, else through the queue; the agent is `ready` only after proof (hook prompt text, screen, or `agents\<id>\.ack` holding the code). No proof in 60 s: one retry, then state `brief unconfirmed`, shown on the row and reported to the orchestrator; a temp in that state is not counted as working. | M2-B05, M2-B09 | F15.4 |
| M2-B11 | BE | Screen-based idle and prompt detection for providers without hooks: per-provider markers for "input box ready" and "waiting at a permission prompt"; nothing is injected while a permission prompt is on screen (L7). Login check per provider before the first start, result cached 10 minutes. API variables stripped per provider (`ANTHROPIC_*`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`), with a per-agent opt-out. | M2-B09 | F13.2, F15.3, F15.5 |
| M2-F01 | FE | Tab bar: one tab per folder with name, agent count, unread and Ask-me badge; add (folder picker), switch, close (confirm when agents are active), reopen closed tab, drag to reorder, overflow menu; keys Ctrl+T, Ctrl+W, Ctrl+Tab. All screens take the active floor id. | M2-D01, M2-B06, M2-B07 | F9.1, F14.1-F14.4 |
| M2-F02 | FE | Queue tab in agent detail and count on the agent row: ordered list (position, source, kind, preview, age, state), add prompt box, edit, cancel, move up/down/top, pause and resume, failed item with reason and retry. | M2-D01, M2-B04 | F12.2, F12.3 |
| M2-F03 | FE | Provider UI: provider picker in the agent form with login state and model list; Providers settings screen (command, permission flag, default model, "test login", "test brief"); row badges `brief unconfirmed`, `not logged in`, cost marked "estimate", "n/a" where a provider has no figures. | M2-D01, M2-B09, M2-B11 | F13.2, F13.3, F15.1, F15.3, F15.5 |
| M2-T01 | TST | Queue tests with the fake provider: nothing is typed while busy; order kept; edit, cancel, move; pause and resume; items survive restart; a failed submit pauses the queue; cap; L1 and L3 regressions. | M2-B05 | F12.1-F12.5 |
| M2-T02 | TST | Tab tests: two and three floors open, no message, temp or queue item crosses floors; same folder twice is refused; tabs, order and active tab restore after restart; closing a tab stops only its agents. | M2-B07, M2-F01 | F9.1, F14.1-F14.4 |
| M2-T03 | TST | Provider tests: a fake CLI per capability mix (with and without hooks, with and without brief at launch); the brief check passes, retries and reports `brief unconfirmed`; no injection at a permission prompt; API variables absent from the child. Manual run per installed real CLI (`claude`, `agy`, `gemini`, `opencode`): start, brief received (the agent repeats the one-time code), one message delivered, idle seen, login check. | M2-B11, M2-F03 | F13.1-F13.3, F15.1-F15.5 |

Parallel lanes: DES (D01) with BE B01, B02, B08 at once. Then BE lane A (queue: B03, B04, B05), lane B (floors: B06, B07) and lane C (providers: B09, B10, B11) can run side by side; lane C needs B05 only for B10. FE F01 after B06, F02 after B04, F03 after B09.

Not in this milestone: L4 (goes to the breaker, M5-B01), L5, L6, L11 (hardening, now milestone 9).

### Milestone 3: board and questions (Features 4-5)

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M3-D01 | DES | Mockups `board.html`, `ask-me.html`. | F4.1, F4.3, F5.1 |
| M3-B01 | BE | `tasks.json` model, file lock, ticket key assignment, key prefix setting, assignee kept on done. | F4.1, F4.2 |
| M3-B02 | BE | `board.md`: read for all, write check (only `lead`; other edits are reverted and logged). | F4.3 |
| M3-B03 | BE | `humanQA`: detect open asks, save the answer on the card, send it to the asking agent as a message. | F5.1, F5.2 |
| M3-F01 | FE | Board screen: four columns, cards, move a card, plan board panel (read only). | F4.1, F4.3 |
| M3-F02 | FE | Ask me tab: open asks rendered as markdown, answer box, history per card, badge count. | F5.1, F5.2 |
| M3-T01 | TST | Tests: key sequence, assignee after done, non-lead board write refused, question to answer round trip. | F4.1-F5.2 |

### Milestone 4: memory and skills (Features 6-7)

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M4-D01 | DES | Memory and Skills tabs in `agent-detail.html`. | F6.1, F7.1 |
| M4-B01 | BE | Memory cap: move oldest non-Rules sections word for word to `memory-archive-raw-N.md`, write index lines to `memory-archive.md`. Cap is a setting (default 32 KB). | F6.1, F6.2 |
| M4-B02 | BE | Handoff trim: keep the newest 12 sections by `_touched_`, move the rest to the archive. | F6.1 |
| M4-B03 | BE | Clear flow with summary step (section 3.5), used by the UI and by the orchestrator. | F6.3, F2.1 |
| M4-B04 | BE | Skills: install from a folder, list, remove, per agent. | F7.1 |
| M4-F01 | FE | Memory tab (view memory, handoff, archive index; Clear button) and Skills tab (install, list, remove). | F6.1, F6.3, F7.1 |
| M4-T01 | TST | Tests: Rules part never moves, archive is word for word, 13th handoff section moves out, clear writes the summary before reset, skill round trip. | F6.1-F7.1 |

### Milestone 5: guardrails and monitoring (Features 8, 11)

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M5-D01 | DES | Done 2026-11-14: `guardrails.html`, `fleet.html`, `event-log.html`, floor badges, live terminal drawer. | F8.1-F8.3, F11.1, F11.2 |
| M5-D02 | DES | Mockup changes after the user's answers: the list under "Mockup changes for the Designer" below. | F8.2, F8.4, F8.5 |
| M5-B00 | BE | Short spike, written to `docs\spike-guardrails.md`: (1) which Claude Code hook field or event marks a failed tool; (2) what Claude Code does with text typed during a turn (`join` or `interrupt`); (3) the status-line arithmetic for counted tokens (are cache reads inside `total_input_tokens`?); (4) counted tokens of one real working day, to size the budget and spend defaults. At most 3 small Claude turns. | F8.1b, F8.1g, F8.2b |
| M5-B01 | BE | Forced delivery "deliver now" (section 3.9): queue item field `delivery` (`idle`, `now`), provider capability `midTurnInput`, hold on permission prompt and typing guard, 60 second limit, proof of submit, old `queue.json` files load with `idle`. Built so the composer's Steer can call it later. Do first; M5-B06 depends on it. | F8.1g |
| M5-B02 | BE | One pause record: `pauseReasons[]` in `queue.json` replaces `paused` and `pause_reason`; independent add and remove; `constrain` filter; migration of old files; `EngineEvent` carries the list. | F8.2g, F8.1h |
| M5-B03 | BE | Counted tokens and token budgets: 5-minute buckets, `budgetPeriod` (`rolling5h` default, `daily`), floor and per-agent limits, temp `tokenCap`, warning at 80 %, pause reason `budget`, `note` to the orchestrator, auto-clear, overrides, `usage.json` saved and loaded. After M5-B00 and M5-B02. | F8.2a-F8.2f |
| M5-B04 | BE | Limits reader: status-line `rate_limits`, `claude -p "/usage"` and `agy -p "/usage"` parsers (fixtures from the spike), poll rules, model-to-group table, statuses, `limits.json`, engine event to the UI. Parsers reject any answer with a model turn in it. | F8.4a-F8.4c, F8.4e, F8.4f |
| M5-B05 | BE | Meter as a budget: `limitWarnPct`, `limitPausePct`, pause reason `limit` across all open floors, clear at reset or on a lower reading, "resume anyway". After M5-B02 and M5-B04. | F8.4d |
| M5-B06 | BE | Breaker: the five rules with their provider coverage, levels steer, constrain, stop, step-down after 30 minutes, reset, thresholds as settings. After M5-B00, M5-B01, M5-B02. | F8.1a-F8.1i |
| M5-B07 | BE | Orchestrator under guardrails: banner event and the blocked `lead` card with a question from `app`; the answer is carried out; card and banner close when the reason clears. Uses the milestone 3 board lock. | F8.5 |
| M5-B08 | BE | `fleet.json` writer: schema of section 3.9, atomic, every 3 seconds, named in the generated `PROTOCOL.md`. | F8.3a-F8.3c |
| M5-B09 | BE | Event log: every kind of section 3.9 written where it happens, rotation at 10 MB keeping 3 older files, value masking in the writer. | F11.2a-F11.2c |
| M5-F01 | FE | Guardrails screen: budget period, floor and per-agent budgets with counted tokens, usage-limits meter panel, breaker rules with coverage, per-agent level with reset and restart, resume dialog. After M5-D02. | F8.1, F8.2, F8.4 |
| M5-F02 | FE | Fleet status screen (tiles, table, raw file, stale warning), floor badges for breaker level and pause reason, orchestrator banner on every screen of the floor, meter chip on the agent row. | F8.3, F8.4, F8.5 |
| M5-F03 | FE | Event log screen: filter by group, kind and agent, live tail with "n new", search, older files. | F11.2 |
| M5-F04 | FE | Terminal pane: select, copy, search; the live terminal drawer from any agent row. | F11.1, F11.3 |
| M5-T01 | TST | Fake provider additions: scripted tool events (same input, failed), a turn that never ends, scripted token figures, a fake `/usage` answer for both formats. | F8.1, F8.2, F8.4 |
| M5-T02 | TST | Engine and UI tests, one or more per lettered criterion in section 6: each rule trips at its default and not one below it; levels in order; steer typed into a busy agent within 15 seconds; constrain filter; pause reasons independent; budget survives a restart; both periods; meter parse, pause and clear; orchestrator card; fleet schema and interval; every log kind, rotation, masking. | F8.1a-F8.5, F11.2a-F11.2c |
| M5-T03 | TST | Manual run with real CLIs (report the quota used): Claude Code and `agy` meters against each CLI's own `/usage`; one forced steer into a busy Claude Code agent; terminal select, copy, search. Gemini, Codex and Cursor are listed as not run. | F8.1g, F8.4a, F8.4b, F11.3 |

Order: M5-D02 and M5-B00, M5-B01, M5-B02, M5-B04, M5-B08, M5-B09 start together. Then M5-B03, M5-B05, M5-B06, then M5-B07. Frontend starts when M5-D02 is approved and the engine events of its screen exist. M5-T01 runs beside M5-B01.

**Mockup changes for the Designer (M5-D02).** No other screen changes.

`design\guardrails.html`
1. Token budgets panel: add a **Period** control (Rolling 5 hours, default; Daily, resets 00:00). The panel sub-title, the column "Used today / limit" and the floor bar label follow the choice ("Used in the last 5 h / limit").
2. Token budgets panel: add the line "Counted: output and uncached input tokens. Cache reads are not counted."
3. New panel **Usage limits** (above Token budgets): one block per provider with its plan label, one meter bar per window (Claude Code: 5 hour, weekly, weekly per model; Antigravity: per model group, 5 hour and weekly), % used, "resets in", age of the reading, a Refresh button. Colours as the context meter (amber from the warn mark, red from the pause mark). States to draw: `ok`, `no reading yet`, `n/a (reports no limits)`, `not logged in`, `not installed`, stale reading.
4. Usage limits panel: settings "Warn at 80 %" and "Pause at 90 %" per provider, with the note "applies to every folder".
5. Per-agent budget table: replace "n/a · no telemetry from this CLI" with the agent's limit window ("Claude and GPT models · weekly 53 %") and a "budgeted by limits meter" tag; an agent with neither figure shows a "not budgeted" badge.
6. New scenario **paused · limit**: an agent paused by the meter with "resumes at <reset time>" and a "Resume anyway" button.
7. Resume dialog: "Resume until the daily reset" becomes "Resume until the window clears"; the text follows the period.
8. "Floor budget crossed" banner: replace "wait for the daily reset at 00:00" with text that follows the period.
9. Breaker ladder: constrain now reads "Message, and the agent's queue holds everything except items from you and the orchestrator". Steer reads "delivered at once, also in the middle of a turn".
10. Breaker rules: add the fifth rule **repeat** (same outbox message 3 times in 10 minutes, or the same screen text 5 turns in a row) and a "Covers" column (loop and storm: Claude Code; spend: providers with token figures; repeat and ping-pong: all). Ping-pong text: "6 messages in 10 minutes, notes not counted".
11. Pause reasons: where a row shows "paused", show the strongest reason as the chip and all reasons in the tooltip (user, delivery failed, budget, limit, constrain, breaker stop).
12. **Orchestrator banner** scenario: a full-width banner under the tab bar, "The orchestrator is paused: <reason>. The floor is quiet until you choose.", with the buttons that fit the reason (Resume until the window clears, Raise limit, Restart) and "Open in Ask me". Show it for budget, limit and breaker stop.

`design\fleet.html`
1. Tile "Tokens today" becomes "Tokens · last 5 h" (or "today" on the daily period) and shows counted tokens with the floor budget bar.
2. New tile or strip **Usage limits**: the fullest window per provider ("Claude Code 5 h 52 %", "Antigravity weekly 53 %", "OpenCode n/a"), linking to Guardrails.
3. Table: add a **Limit** column (the agent's fullest window % and its name, "n/a" when the provider reports none). The Budget column shows counted tokens against the limit, or "by meter" for agents with no token figures.
4. State column: the pause reason chip as in Guardrails (`paused · limit`, `paused · budget`, `constrained`, `stopped`).
5. The orchestrator banner (same component as Guardrails item 12) at the top when it applies; the orchestrator's row is marked.
6. Raw `fleet.json` dialog: the new schema (`schema`, `budgetPeriod`, `floorBudget`, `limits[]`, and per agent `pauseReasons`, `countedTokens`, `budgetPct`, `limitGroup`, `limitPct`, `queueLen`).
7. "Cost today (est.)" follows the period label.

The banner of item 12 is one shared component: it also appears on `floor.html`, `board.html` and the other screens of that floor; drawing it once in `styles.css` and showing it on Guardrails and Fleet is enough for the review.

### Milestone 6: composer (Feature 16, card AMN-22)

Design: section 3.10. Spike: `docs\spike-steer.md`. No user review gate.

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M6-D01 | DES | New `design\composer.html` and the changes listed under "Mockup work for the Designer" below (`agent-detail.html`, `floor.html`, `providers.html`). | F16.1-F16.5 |
| M6-B01 | BE | Formats in `am-core`: new `attachment.rs` (record, kind, name cleaning, limits, prompt lines); `attachments` on `QueueItem`; `attachments` and `delivery` on `MessageDraft` and `Message`; `AgentLayout::attachments()`; event kinds `steer`, `steer-denied`. Unit tests: a pre-milestone-6 `queue.json`, inbox file and outbox file load unchanged. Do first. | F16.6, F16.7 |
| M6-B02 | BE | Attachment store, new `am-engine\src\composer.rs` (`struct Composer` owned by `Floor`): copy files and images on a helper thread (`poll_copies`), folder as a path, limits, numbered names, delete on cancel, on trim of the finished list, on agent removal and temp teardown; draft files removed after copying and at start when older than a day; the agent's folder added at launch (`--add-dir`) when its working folder does not contain the floor. After M6-B01. | F16.3f, F16.4a, F16.4c, F16.4d |
| M6-B03 | BE | Send and Steer from the UI: `QueueAdd` gains `attachments` and `delivery`, `QueueEdit` gains `attachments`, `QueueItemView` shows both; the typed text lists the attachment paths (`protocol.rs`); Steer refusals with their reasons (blocking pause reason, archived, stopped, not started, brief unconfirmed); a failed Steer does not pause the queue; `steer` event. Uses `Floor::add_forced_item`. After M6-B01; beside M6-B02. | F16.1, F16.2a, F16.2b, F16.2f, F16.4b, F16.5a, F16.7 |
| M6-B04 | BE | Steer per provider: capability `midTurnSendKey`; Antigravity becomes `join` with Alt+M and gets the busy lines found by the spike (`Press up to edit queued messages`, spinner lines) and its own proof of submit; `midTurnInput` and `midTurnSendKey` readable and settable per provider (settings and engine event for the Providers screen). Probe `opencode` on a free model with `examples\spike_midturn.rs`, record it in `spike-steer.md`, set its value. Beside M6-B03. | F16.2c, F16.2d, F16.2e |
| M6-B05 | BE | File protocol: the router reads `attachments` and `delivery` of an outbox message; copies through `Composer`; `delivery: now` honoured for `lead` only, otherwise delivered `idle` with a `steer-denied` event; a missing path or a limit sends the file to `outbox\.failed\` with the reason; the generated `PROTOCOL.md` explains it. After M6-B02 and M6-B03. | F16.2g, F16.5b, F16.5c |
| M6-F00 | FE | Refactor first, no behaviour change (architecture review item 3): split `App::update` by area into `am-app\src\update\*.rs` with nested message enums, so the composer adds nothing to `app.rs`. All `am-app` tests stay green. Can start at once. | none (enabler) |
| M6-F01 | FE | Composer under every agent's terminal and the orchestrator's (`screens\composer.rs`, `update\composer.rs`, `composer_map.rs`): text box, Send and Steer switch with its label, send button, refusal and disabled reasons, per-agent draft on `Tab`; the bridge, model, adapter and demo backend carry `attachments` and `delivery`. Remove the "add prompt" box from the Queue tab. After M6-F00 and M6-D01; needs the M6-B03 command shape. | F16.1, F16.2a, F16.2b, F16.2f, F16.2h |
| M6-F02 | FE | Attachments in the composer (`attach.rs`): file and image picker and folder picker (`rfd`), drag onto the composer (Iced file-drop event), paste an image (`arboard` + `image`, written to the drafts folder), chips with name, size and remove, limit errors. After M6-F01. | F16.3a-F16.3f |
| M6-F03 | FE | Queue tab: attachment chips and a "steer" tag on rows, the edit dialog can add and remove attachments. Providers screen: mid-turn input (`join`, `interrupt`) and send key per provider. After M6-F01 and M6-B04. | F16.2e, F16.5a |
| M6-T01 | TST | Fake provider additions: a turn that stays busy and accepts typed text (`join`), one that holds text until a send key arrives, one that needs Esc first (`interrupt`), a permission prompt on demand. Beside M6-B01. | F16.2 |
| M6-T02 | TST | Engine and UI tests, one or more per lettered criterion of section 6: Send and Steer on idle and busy agents for each method, the hold and the refusals, who may Steer, copy, limits, paths in the typed text, deletion, edit and cancel, agent attachments, old files load, items with attachments survive a restart, the two event kinds. | F16.1-F16.7 |
| M6-T03 | TST | Manual run with real CLIs from PowerShell (report the quota used): one Steer into a busy Claude Code agent and one into a busy Antigravity agent; one image sent to each and described by the agent with no permission prompt; paste, drag and pick tried by hand. Gemini, Codex and Cursor are listed as not run. | F16.2c, F16.2d, F16.3a-F16.3c, F16.4c |

Order: M6-D01, M6-B01, M6-F00 and M6-T01 start together. Then M6-B02, M6-B03 and M6-B04 side by side, then M6-B05. M6-F01 starts when M6-F00 and M6-D01 are done and the M6-B03 command shape is in `api.rs`; then M6-F02 and M6-F03. M6-T02 follows each finished backend task; M6-T03 is last. Then Reviewer, then Documentation.

**Mockup work for the Designer (M6-D01).** Start from `design\ref\composer-reference.png`; own look, no copy of it.

`design\composer.html` (new; the component and its states on one page)
1. The box under the terminal: text area (grows to 6 lines, then scrolls), attachment buttons on the left (file or image, folder), on the right the label, the Send and Steer switch and the send button. No microphone button.
2. Send mode: label "delivers when idle". Steer mode: label "delivers now" and a different accent on the switch and the button, so a Steer is never sent by accident.
3. Chips row above the text: image chip with a thumbnail, file chip, folder chip; each with name, size and remove. A refused chip with its reason ("over 25 MB", "more than 10 attachments").
4. States: empty; text only; with chips; copying ("attaching 2 of 3"); Steer refused, one line under the box per reason (paused by budget, by limit, by the breaker, by you, after a failed delivery); disabled with reason (archived, stopped, not started, brief unconfirmed); Steer held ("waiting: permission prompt on screen"); Steer failed after 60 seconds.
5. Drag target: the composer outlined while a file is dragged over it.
6. The orchestrator's composer: the same component, shown once.

`design\agent-detail.html`
1. Terminal tab: the composer under the terminal.
2. Queue tab: the "add prompt" box is removed, with a one-line hint pointing to the composer. Rows show attachment chips (count when more than 2) and a "steer" tag for `now` items. The edit dialog shows the text and the chips, with add and remove.

`design\floor.html`
1. The selected agent's terminal has the composer under it.

`design\providers.html`
1. Per provider: "Text typed during a turn" (Join the running turn, Interrupt first) and "Key after Enter" (empty, or Alt+M for Antigravity), with the verified or unverified mark used elsewhere on that screen.

### Milestone 7: shared inbox (Feature 17)

Not planned in detail yet (review section 4, questions Q14 onward; user decision 2026-11-15: two chat boxes, agent-to-agent traffic not shown). Fixed here so milestone 6 builds toward it:
- First task: remove the doubled command type (architecture review items 4 and 5), before any inbox code.
- The inbox reuses the composer component (text, attachments) and the attachment record of section 3.10; attachment copies may then be owned by the inbox post instead of the queue item.
- Posts addressed to agents go through their queues (Feature 12).

### Milestone 8: automations and connections (Feature 10)

Was milestone 6; the ids were `M6-*`. The table is the old plan. It must be replanned before building, from the user's decisions of 2026-11-15: no Slack in version 1 (M8-B04 is dropped), a mission that came due while the app was closed is "pending" with Run now or Skip, only the orchestrator may add missions and webhooks, and the setting "Ask me first" (default) or "No approval".

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M8-D01 | DES | `automations.html`, `connections.html`. | F10.1-F10.3 |
| M8-B01 | BE | Scheduled missions: interval (15 minutes to 7 days) or weekly days and minute; target an agent or a temp; live as soon as saved. | F10.1 |
| M8-B02 | BE | Webhook listener on `127.0.0.1` (axum): per-webhook URL, auth (header, bearer, HMAC), prompt template, target; add, edit, remove, rotate secret with no restart. | F10.1 |
| M8-B03 | BE | Connection request files: `agents\<id>\connections\requests\*.json` applied within seconds, result file written, unknown fields refused. | F10.1 |
| M8-B04 | BE | Dropped (Slack is not in version 1). | F10.2 |
| M8-B05 | BE | Secrets: save, list names, delete in the keyring; `agent-monitor secret run NAME -- <cmd>` sets the value in the child's environment only; values are masked in the event log. | F10.3 |
| M8-F01 | FE | Automations screen (missions, webhooks) and Connections screen (secrets by name only). | F10.1-F10.3 |
| M8-T01 | TST | Tests: mission fires without restart, webhook auth accept and reject, secret never appears in output, log or any floor file. | F10.1-F10.3 |

### Milestone 9: hardening and release

Was milestone 7; the ids were `M7-*`.

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M9-B01 | BE | Crash safety: restart recovery of half-delivered messages and half-torn-down temps; release profile. Review leftovers: registry patch validated as a whole (L5), reserved Windows device names in agent slugs (L6), no console window when started from Explorer (L11). | all |
| M9-F01 | FE | Keyboard navigation, empty and error states, window state restore. | all |
| M9-T01 | TST | Full regression over every criterion in section 6; final pass/fail table. | all |

### Milestones 10 and 11: meeting recorder and meeting assist (Features 18, 19)

Not planned yet. Both keep the user review gate (plan and mockups). Milestone 10 also builds the composer's voice input (F16.8): push-to-talk while the app has focus, the same microphone capture and local Whisper engine as the recorder, the transcript sent as text and the audio file kept on the PC.

### Milestone 13: skip-permissions config per model (Feature 21)

Planned 2026-11-18 in `docs\plan-m13.md` (card AMN-29; no user review gate, no Designer task: the plan describes the UI). `app.json` key `skipPermissions` (provider -> model -> bool, missing = skip), per-agent override `skipPermissions` on the agent record, temps follow their own provider/model, old registries migrated with their choices pinned. Tasks M13-B01 to B06, M13-F01 to F03, M13-T01, T02. Supersedes A4 and B8. Criteria F21.1 to F21.5 below.

## 6. Acceptance criteria index

Codes map one to one to the bullets in CLAUDE.md "Features and acceptance criteria".

| Code | Criterion | Milestone |
|------|-----------|-----------|
| F1.1 | Create an agent with name, working folder, provider, model, role, goal | 1 |
| F1.2 | Each agent runs in its own PTY on the user's subscription CLI, no API key | 1 |
| F1.3 | Live state: active / idle / archived, last tool, tokens, cost, context % | 1 |
| F1.4 | Archive and restore; list survives restart | 1 |
| F2.1 | One orchestrator per folder; can start, message and clear agents | 1 (clear summary in 4) |
| F2.2 | Temps from a request file, optional worktree, torn down on done | 1 |
| F2.3 | User switch for temps and a cap on concurrent temps | 1 |
| F3.1 | Outbox file delivered to the recipient's inbox, recipient woken | 1 |
| F3.2 | Fields to, act, subject, body, work id, reply-to; app adds id, sender, time | 1 |
| F4.1 | Kanban todo / doing / blocked / done in JSON; app assigns ticket keys | 3 |
| F4.2 | Card keeps its assignee after done | 3 |
| F4.3 | Free-text plan board only the orchestrator writes | 3 |
| F5.1 | Agent blocks a card with a question; shown on "Ask me" | 3 |
| F5.2 | Answer saved on the card and sent to the asking agent | 3 |
| F6.1 | `memory.md` with never-moved Rules; `handoff.md` newest 12 | 4 |
| F6.2 | Over the cap, oldest notes move to an archive with an index | 4 |
| F6.3 | Clear saves a summary, then resets context | 4 |
| F7.1 | Install, list, remove skills per agent | 4 |
| F8.1 | Breaker spots loops, error storms, overspend; steer, constrain, stop (detail: F8.1a-F8.1i below) | 5 |
| F8.2 | Floor and per-agent token budgets; crossing pauses the agent (detail: F8.2a-F8.2g) | 5 |
| F8.3 | Fleet status file refreshed every few seconds (detail: F8.3a-F8.3c) | 5 |
| F8.4 | Usage-limits meter per provider, shown and used as a budget; "n/a" when a CLI reports none (detail: F8.4a-F8.4f) | 5 |
| F8.5 | Guardrails may pause or stop the orchestrator; a banner and an "Ask me" entry say why, and the answer is carried out | 5 |
| F9.1 | Several folders open, each with its own orchestrator and floor | 2 |
| F10.1 | Scheduled missions and inbound webhooks, on without restart | 8 |
| F10.2 | Optional Slack: requests in, replies to the thread | not in version 1 |
| F10.3 | Secrets passed to commands without being printed | 8 |
| F11.1 | Watch each terminal live and type into it | 1 (polish in 5) |
| F11.2 | Event log of app starts, spawns, messages, breaker trips (detail: F11.2a-F11.2c) | 1 (part), 5 |
| F11.3 | In the terminal pane the user can select text, copy it and search the scrollback | 5 |
| F12.1 | A prompt or message for an agent is held in that agent's queue and typed only when the agent is idle | 2 |
| F12.2 | Each agent's queue is visible in the UI: order, source, preview, age, state; count on the agent row | 2 |
| F12.3 | The user can add a prompt, edit their own queued items, cancel any queued item, reorder, and pause or resume a queue | 2 |
| F12.4 | First in, first out; one item per turn; neighbouring agent messages go in as one wake; the queue survives an app restart | 2 |
| F12.5 | Each delivery is confirmed (hook, screen or acknowledgement); a failed delivery is shown with its reason and pauses that queue | 2 |
| F13.1 | `docs\research-subscriptions.md` states how the reference app runs agents, with evidence per claim and unverified items marked | 2 (written) |
| F13.2 | No provider adapter needs or passes an API key; API key variables are removed from the agent's environment | 2 |
| F13.3 | Tokens, cost and context % come from the CLI's own output; cost is labelled an estimate; a missing figure shows "n/a" | 2 |
| F14.1 | A tab bar shows one tab per open folder; "+" adds a folder as a new tab with its own orchestrator and floor | 2 |
| F14.2 | Switching tabs shows that folder's floor; floors in other tabs keep running; nothing crosses floors | 2 |
| F14.3 | Closing a tab stops that floor's agents after a confirmation when any is active; a closed tab can be reopened | 2 |
| F14.4 | After an app restart the same tabs come back in the same order with the same tab in front | 2 |
| F15.1 | An agent can be created on `claude`, `antigravity`, `gemini`, `opencode`, `codex`, `cursor` or a custom command | 2 |
| F15.2 | Each provider has a launch command, a permission flag and a default model, all editable in settings | 2 |
| F15.3 | A login check runs before an agent starts; "not logged in" is shown and the agent is not started | 2 |
| F15.4 | Brief-delivery check: an agent is ready only after proof that it received its brief; otherwise `brief unconfirmed` is shown and reported to the orchestrator | 2 |
| F15.5 | Idle and busy are detected for every provider (hooks, or screen markers), and nothing is typed while a permission prompt is waiting | 2 |
| F15.6 | No "Do you trust this folder?" prompt on agent start: Claude Code's config is marked before launch; other providers get the dialog answered on screen; a setting turns it off (card AMN-23) | 2 |
| F16.1 | A text box under each agent's terminal, and the orchestrator's, sends a message to that agent; it is the only "send" box (the Queue tab's box is gone) | 6 |
| F16.2 | Two send modes, Send (queued, delivered when idle) and Steer (delivered now), and the box shows which is active (detail: F16.2a-F16.2h) | 6 |
| F16.3 | Attachments: images (paste, drag, pick), files, a whole folder; each a removable chip (detail: F16.3a-F16.3f). Voice is F16.8 | 6 |
| F16.4 | Attachments are stored in the floor and passed to the agent as paths it can read (detail: F16.4a-F16.4d) | 6 |
| F16.5 | A queued message with attachments can be edited or cancelled; the orchestrator and other agents send the same kinds of messages through the file protocol (detail: F16.5a-F16.5c) | 6 |
| F16.6 | Files written before milestone 6 (`queue.json`, inbox and outbox messages) load unchanged; a queued item with attachments survives an app restart | 6 |
| F16.7 | Every Steer writes a `steer` event; a refused agent Steer writes `steer-denied` | 6 |
| F16.8 | Voice: push-to-talk while the app has focus, transcribed to text by the local Whisper engine; the text is sent and the audio file is kept on the PC | 10 |

**Milestone 5 criteria in detail (added 2026-11-15).** The Tester reports pass or fail per letter. Numbers are the defaults; each is a setting.

| Code | Check |
|------|-------|
| F8.1a | Loop: the same tool with the same input 5 times in a row trips; 4 times does not (Claude Code) |
| F8.1b | Storm: 8 failed tool calls within 10 minutes trip; 7 do not (Claude Code) |
| F8.1c | Repeat: the same outbox message 3 times within 10 minutes, or the same end-of-turn screen text 5 turns in a row, trips (every provider) |
| F8.1d | Spend: more than 400 000 counted tokens within 10 minutes trips (providers with token figures) |
| F8.1e | Ping-pong: 6 messages between the same two agents within 10 minutes with no `in_reply_to` trip both; `note` messages and older messages are not counted |
| F8.1f | Each trip moves the agent one level up (steer, constrain, stop); a level drops one step after 30 minutes without a trip; stop does not clear by itself |
| F8.1g | A steer message is typed into an agent that is busy inside a turn within 15 seconds, and is held while a permission prompt waits |
| F8.1h | Constrain: the message is delivered, and the agent's queue holds every item except those from the user and the orchestrator |
| F8.1i | Stop ends the process; the agent shows `stopped` until the user restarts it |
| F8.2a | The budget period is a setting, rolling 5 hours (default) or daily with reset at 00:00; both work |
| F8.2b | Budgets count output plus uncached input tokens; cache reads are not counted |
| F8.2c | Crossing a per-agent budget: the running turn finishes, the agent is paused with reason `budget`, the orchestrator gets a `note`; a warning event is written at 80 % |
| F8.2d | Crossing the floor budget pauses every agent, the orchestrator too |
| F8.2e | Budget use survives an app restart (same period, same figures) |
| F8.2f | A budget pause clears when use falls under the limit or the day resets; the user can raise the limit or resume until the window clears |
| F8.2g | Pause reasons are independent: removing one (user, delivery failed, budget, limit, constrain, breaker stop) leaves the others; the queue runs only when none blocks it |
| F8.3a | `fleet.json` is rewritten at least every 3 seconds, atomically (a reader never sees half a file) |
| F8.3b | It holds the fields of section 3.9; a missing figure is `null`, never 0 |
| F8.3c | The generated `PROTOCOL.md` names the file and its fields |
| F8.4a | Claude Code: the 5-hour and weekly windows show % used and reset time, equal to what `claude -p "/usage"` prints at that moment (within 2 points) |
| F8.4b | Antigravity: every model group shows its 5-hour and weekly windows, equal to `agy -p "/usage"` |
| F8.4c | A provider that reports no limits, is not installed or is not logged in shows "n/a" with the reason, never 0 % |
| F8.4d | A window at or over the pause mark (90 %) pauses that provider's agents (Antigravity: that model group's) with reason `limit` after their turn; a warning at 80 %; the pause clears at the reset or on a lower reading |
| F8.4e | Reading limits uses no API key and no model turn (the poll's own answer reports 0 turns) |
| F8.4f | A reading older than 15 minutes with an active agent is marked stale and refreshed; a failed poll shows the last reading with its age |
| F8.5 | When a guardrail pauses, constrains or stops the orchestrator: a banner on that floor's screens names the reason, one question appears in "Ask me", and the chosen option (resume, raise limit, restart, keep paused) is carried out and saved on the card |
| F11.2a | Every event kind of section 3.9 (app, agents, messages, queue, guardrails groups) is written when it happens |
| F11.2b | At 10 MB the log rotates; 3 older files are kept and can be read from the event log screen |
| F11.2c | A value registered for masking never appears in any log line |

**Milestone 6 criteria in detail (added 2026-11-15).** The Tester reports pass or fail per letter. Numbers are the defaults; each is a setting.

| Code | Check |
|------|-------|
| F16.2a | Send: the message becomes a queue item (`idle`, source user), shows in the Queue tab, and is typed only when the agent is idle, in queue order |
| F16.2b | Steer on an idle agent: typed at once, ahead of every queued item |
| F16.2c | Steer on a busy Claude Code agent: the text is taken into the running turn within 15 seconds and the turn is not interrupted (`join`) |
| F16.2d | Steer on a busy Antigravity agent: typed, Enter, Alt+M; the text reaches the agent within 15 seconds and the running command is not cancelled |
| F16.2e | Steer on a busy agent of an `interrupt` provider: Esc is sent, the app waits up to 10 seconds for idle, then types; `midTurnInput` and the send key are settings per provider |
| F16.2f | A Steer is held while a permission prompt is on screen and during the 2 second typing guard; it fails with a shown reason after 60 seconds without pausing the queue; it is refused at once with the reason when the queue has a blocking pause reason (budget, limit, breaker stop, user, failed delivery) or the agent is archived, stopped, not started or has an unconfirmed brief |
| F16.2g | Only the user and the orchestrator may Steer: a message from `lead` with `"delivery": "now"` is typed now; the same from any other agent is delivered as a normal queued message |
| F16.2h | The box names the active mode ("delivers when idle", "delivers now") and returns to Send after a Steer |
| F16.3a | Pick: one or several files or images from the file dialog become chips |
| F16.3b | Drag: files dropped on the composer become chips |
| F16.3c | Paste: an image on the clipboard becomes an image chip (`pasted-<time>.png`) |
| F16.3d | Folder: a picked folder becomes a folder chip; nothing is copied |
| F16.3e | A chip shows name and size and can be removed before sending; a removed chip is not sent |
| F16.3f | Limits: an 11th attachment, a file over 25 MB or a message over 100 MB is refused with the reason, and nothing is queued |
| F16.4a | On send, files and images are copied to `agents\<id>\attachments\<owner id>\`; a folder is not copied; the user's originals are untouched |
| F16.4b | The typed prompt lists every attachment as kind, absolute path and size after the message text |
| F16.4c | The agent reads an attached image from its path with no permission prompt and can describe it (manual: Claude Code and Antigravity) |
| F16.4d | The copies are deleted when the item is cancelled, when it leaves the finished list, and when the agent is removed |
| F16.5a | A queued item of the user with attachments can be edited (text, add and remove attachments) and cancelled; a `delivering` item cannot |
| F16.5b | An agent's outbox message with `attachments` is delivered with the files copied to the receiver and the paths in the wake text; a missing path or a limit puts the file in `outbox\.failed\` with the reason |
| F16.5c | The orchestrator can send a Steer with attachments through the file protocol |
| F21.1 | Per provider and model setting: run with the provider's skip-permission flag or not (milestone 13) |
| F21.2 | First run (no saved settings): every provider and model set to skip; user changes survive restarts (milestone 13) |
| F21.3 | New agents and temps take their provider/model value; the agent form can override it per agent (milestone 13) |
| F21.4 | A model new to a provider's list starts as skip (milestone 13) |
| F21.5 | Shown in Providers settings and as a "skip permissions" badge on the agent row (milestone 13) |

**F15.6 note (AMN-23, built 2026-11-15).** `am-engine/src/trust.rs`, called from `Floor::start_session_now` before `launch_with_brief`, for provider `claude` only.
- Writes `projects["<folder>"].hasTrustDialogAccepted = true` in `%USERPROFILE%\.claude.json` for both spellings (`D:\x` and `D:/x`); no other key is changed (values are kept; key order in the file may be re-sorted by the JSON writer).
- Lost-update safe (review R0.2): read, merge only that key, write a temp file next to it, re-check the file's modified time and size just before the rename, start over when they changed (up to 8 tries), keep one backup `.claude.json.am-backup` (first write only). A file that does not parse is never overwritten; the failure is logged and the agent still starts. Nothing is written when the folder is already trusted.
- Setting: `EngineConfig.trust_folders` (default `true`). Path override: `EngineConfig.claude_config_path` (tests use a fixture; the real file is never written by tests). The settings screen toggle is a UI task (not built here).
- Other providers: the existing on-screen answer (`TrustPrompt` detected, Enter sent once, event `trust-accepted`) stays.
- Tests: 5 unit tests in `trust.rs` (spellings, merge touches one key, create missing file, bad JSON untouched, concurrent writer retried) and 2 in `tests/provider_wiring.rs` (agent start marks the fixture; setting off leaves it alone).

**Milestone 5 backend note (AMN-21, built 2026-11-15).**
- **M5-B01 & M5-B02 (`am-core/src/queue.rs`, `am-engine/src/{queue.rs, guard.rs}`)**: `Queue.pause_reasons` (`pauseReasons` in `queue.json` with migration of legacy `paused`/`pause_reason`), independent `PauseKind` add/remove (`BreakerStop`, `Limit`, `Budget`, `DeliveryFailed`, `Constrain`, `User`), `Constrain` filter (user/app/lead items pass), forced delivery (`delivery: now`, `MidTurnInput::Join` for Claude Code and `Interrupt` with Esc + 10s wait for others, 60s timeout, held on permission prompts and typing guard).
- **M5-B03 (`am-core/src/budget.rs`, `am-engine/src/budget.rs`)**: Call-triple token counter (`CallCounter`) from Claude status-line `current_usage` (`input_tokens + cache_creation_input_tokens` plus output delta, ignoring `cache_read_input_tokens`, reset on `/clear`), 5-minute buckets in `<floor>/usage.json` (48h retention, flushed at most every 10s when dirty and on close), `budgetPeriod` (`rolling5h` default, `daily` reset at 00:00 local), defaults floor 4,000,000 and agent 600,000, temp `token_cap`, 80% `budget` warning log event, 100% `Budget` pause after the running turn finishes + `note` to `lead`, auto-clear when usage drops or day resets, and window overrides (`Resume`, `ResumeFloor`, `RaiseFloorAndResume`).
- **M5-B04 & M5-B05 (`am-core/src/limits.rs`, `am-engine/src/limits.rs`)**: Parsers for Claude Code status-line `rate_limits`, `claude -p "/usage" --output-format json`, and `agy -p "/usage" --output-format json` (rejecting any output with `num_turns != 0`), Antigravity model-to-group table, background poller with `env_to_remove(false)` and 20s timeout, `%APPDATA%\AgentMonitor\limits.json` persistence, 80% `limit` warning and 90% `Limit` pause after the turn finishes, auto-clear 1 minute after window reset or on a lower reading, and per-agent window override.
- **M5-B06 (`am-core/src/breaker.rs`, `am-engine/src/breaker.rs`)**: Five rules (`loop` = 5 identical tool calls, `storm` = 8 failed tools in 10m, `repeat` = 3 identical outbox messages in 10m or 5 identical end-of-turn screens, `spend` = 400,000 counted tokens in 10m, `ping-pong` = 6 non-note unthreaded messages between a pair in 10m), escalation `Steer -> Constrain -> Stop`, 30-minute step-down for `Steer`/`Constrain`, `ResetBreaker` (clears `Constrain`), and `RestartAgent` (clears `BreakerStop`).
- **M5-B07 (`am-engine/src/guard.rs`)**: When `lead` is paused by `Budget`, `Limit`, `Constrain`, or `BreakerStop`, populates `GuardView.banner` and creates a `blocked` card assigned to `lead` in `tasks.json` (under the M3 board lock) with a question from `"app"`; answering via the banner or `AnswerAsk` executes the chosen action and closes the card.
- **M5-B08 & M5-B09 (`am-core/src/{fleet.rs, eventlog.rs}`, `am-engine/src/fleet.rs`)**: `<floor>/fleet.json` written atomically every 3s and on state changes (`null` for missing numbers, named in `PROTOCOL.md`); `log.jsonl` rotation at 10 MB keeping `log.1..3.jsonl`, secret value masking, and all M5 event kinds (`breaker`, `budget`, `limit`, `pause`, `resume`, `queue-fail`, `archive`, `restore`, `settings`, `app-stop`, `trust-accepted`, `temp-held`).
- **UI adapter (`am-app/src/{guard_map.rs, engine_backend.rs}`)**: Maps `EngineEvent::Guard` to `GuardData` (`live = true`) and forwards `EngineCommand::Guard(GuardCmd)` to `am_engine::GuardCommand`.

## 7. Risks

| Risk | Effect | Handling |
|------|--------|----------|
| Claude Code hook or status-line fields differ from what section 3.3 expects | No live tokens, cost or context % | Spike M1-B02 runs before the adapter; fallback is the generic adapter's quiet-time detection |
| Antigravity CLI: command now known (`agy`, version 1.5.6 on this PC), telemetry support unknown | Tester and Reviewer agents may run without tokens, cost or hook-based idle | Spike M2-B08, dedicated adapter M2-B09, screen markers M2-B11; "n/a" for missing figures |
| A provider CLI does not take the brief (seen on the reference floor with Antigravity) | A temp starts with no task and reports nothing useful | Brief at launch where possible, one-time code and proof, `brief unconfirmed` state (M2-B10) |
| Codex and Cursor agent CLIs are not installed here | Those adapters cannot be verified | Built from documentation behind the same trait; manual check listed as not run until the user installs them |
| Screen markers break when a CLI changes its look | Wrong idle or prompt detection | Markers are per-provider settings with a quiet-time fallback; a manual check per CLI version in M2-T03 |
| Queue and wake logic rewritten in milestone 2 | Regressions in delivery that milestone 1 tests passed | Keep the milestone 1 engine tests green; M2-T01 adds queue cases before the old path is removed |
| Several floors on one engine thread | One busy floor delays the others | Per-floor tick with a time budget; inject is already non-blocking (`review-m1.md`, must-fix item 4) |
| No Iced terminal widget for the pinned Iced version | Extra FE work | In-house canvas widget is already scoped in M1-F02 |
| ConPTY quirks (resize, colour, paste) | Garbled terminal | `am-term` tests with a fixture program; M1-T03 manual check |
| Text injected while the user types | Corrupted prompt | Single writer queue and idle + 2 second typing guard (section 3.2) |
| Several writers on `tasks.json` | Lost update | File lock, re-read before write, app normalises on change |

| `claude -p "/usage"` answers in text for people; its wording may change with a CLI update | Claude meter shows "n/a" between agent replies | Status-line `rate_limits` is the main source; the text parser fails safe to "n/a"; fixture test per CLI version in M5-T03 |
| Limits of Gemini, Codex, Cursor are unverified | Those agents are not budgeted | "not budgeted" badge; verify when the user installs or logs in (`docs\spike-limits-meter.md` section 4) |
| Forced delivery types into a busy CLI | Text lands in the wrong place or is lost | Spike M5-B00 per behaviour, `midTurnInput` per provider, proof of submit, hold on permission prompt |
| Antigravity holds a typed message unless Alt+M follows; the key or the screen wording may change with a CLI update | A Steer arrives late, or the agent looks idle while busy | `midTurnSendKey` and the busy lines are settings; without the key the text still arrives at the end of the step; manual check per CLI version in M6-T03 (`docs\spike-steer.md`) |
| Steer by `interrupt` cancels work in progress on providers that were never probed | Lost work in the running turn | The user sees the method on the Providers screen; `opencode` is probed in M6-B04; Gemini, Codex and Cursor stay unverified until they can run |
| Large attachments copied into the floor | Disk use, slow send | Limits (25 MB per file, 100 MB per message), copy on a helper thread, copies deleted with the message |
| An agent whose working folder is outside the floor cannot read the copies without a prompt | The agent stops at a permission prompt | Agent folder added at launch (`--add-dir`) where the CLI supports it; checked in M6-T03 |
| `arboard` and file drop on Windows with the pinned Iced version | Paste or drag does not work | Picking through `rfd` always works; paste and drag are checked by hand in M6-T03 |

## 8. Hand-off

Milestone 6 (next after milestone 5, card AMN-22; no user review gate):
- Designer: M6-D01 (list at the end of the milestone 6 tasks).
- Backend Developer: M6-B01 first; then M6-B02, M6-B03, M6-B04 side by side; then M6-B05. Read `docs\spike-steer.md` before M6-B04.
- Frontend Developer: M6-F00 at once (refactor, no behaviour change); M6-F01 after M6-F00 and M6-D01; then M6-F02 and M6-F03.
- Tester: M6-T01 beside M6-B01; M6-T02 per finished backend task; M6-T03 last (real CLIs, PowerShell).
- Not planned yet: milestones 7 (shared inbox), 8 (automations, to be replanned), 9, 10, 11.

Milestone 5 (card AMN-21):
- Designer: M5-D02 (list at the end of the milestone 5 tasks). The user sees the changed mockups before the frontend starts.
- Backend Developer: M5-B00 and M5-B01 first; M5-B02, M5-B04, M5-B08, M5-B09 can run beside them; then M5-B03, M5-B05, M5-B06, M5-B07.
- Frontend Developer: M5-F03 and M5-F04 can start at once (mockups unchanged); M5-F01 and M5-F02 after M5-D02.
- Tester: M5-T01 beside M5-B01; M5-T02 per finished backend task; M5-T03 last.
- Milestone 6 (composer) is planned above; milestones 7 and later are not.

Milestone 2 (done):
- User review gate first: the user approves this plan and the M2-D01 mockups before any code.
- Designer: M2-D01.
- Backend Developer: M2-B01, M2-B02 and the spike M2-B08 at once; then the three lanes in section 5.
- Frontend Developer: M2-F01 after M2-B06, M2-F02 after M2-B04, M2-F03 after M2-B09.
- Tester: extend the fake provider (hooks on and off, brief at launch on and off) while B03 is built.

Milestone 1 (done):
- Designer starts with M1-D01.
- Backend Developer starts with M1-B01, then M1-B02 to M1-B05.
- Frontend Developer starts M1-F01 when M1-B01 and M1-D01 are done.
- Tester prepares the fake provider for M1-T02 once M1-B01 lands.
- Build and run steps: `docs\run.md`.

## 2.6 Milestone 11 additions (merged from `plan-m11.md` section 10, M11-B07, 2026-12-16)

- 2.1: no new crate. `am-app` gains `windows-sys` features `Win32_Foundation`, `Win32_Graphics_Gdi`, `Win32_UI_WindowsAndMessaging` (windows only, `win.rs`). `am-app` starts with `iced::daemon` from milestone 11.
- 2.2: module rows `live` (the live pass on milestone 10's `AudioTap`, `Speech`, `Chunker`), `assist`, `assist_updates`, `assist_intake` (`struct Assist` owned by `Floor`: the assistant agent, updates, suggestions); off build `assist_off.rs`. See `architecture.md` section 10.
- 2.3: screens "Meeting live: panel" (`meeting-live.html`) and "Suggestions overlay: second window" (`overlay.html`).
- 2.4: `suggestions.jsonl` in the meeting folder; live lines in `transcript.jsonl`; the `live` block of `meeting.json`; `media.json` group `assist`; `app.json` key `overlay`.
- 2.5: agent record field `duty`; reserved address and name `meeting`; queue item kind `meeting`; outbox fields `topic` and `suggestions` (only for `to: "meeting"`).
- 3.9 event log, group "meeting": `assist-start`, `assist-stop`, `assist-suggestion`, `assist-stalled`, `assist-refresh`, `live-behind`. An agent with `duty: "assist"` is exempt from token budgets and from the `loop`, `repeat` and `spend` rules, and is not counted to the floor budget.
- Section 5 "Milestones 10 and 11": tasks and criteria F19.1 to F19.8 are in `plan-m11.md` sections 3 and 5. With the `media` feature off, Realtime is refused with "built without recording" (F19.8e).
- Build and run: `run.md` section "Realtime meeting assist".
