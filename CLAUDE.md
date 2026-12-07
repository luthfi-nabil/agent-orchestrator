# Agent Monitor workspace

Agent Monitor is a desktop application that runs and supervises a team of AI coding agents (an "agent harness").

## Rules

- Core in Rust, user interface (UI) in Iced.
- All code goes in `D:\Koding\AgentMonitor\app\`.
- Clean-room build: use original names, characters and art.
- Progress goes in `D:\Koding\AgentMonitor\Progress\`, one file per agent per day: `<agent>-<YYYY-MM-DD>.md`.
- Model fallback by quota (user, 2026-11-15): a role in `## Agents` with more than one model, e.g. `(Anthropic-Sonnet 5.5),(Antigravity-Claude Sonnet 4.6)`, uses them in the order listed. Check usage limits before every dispatch.
  - At 90% of any usage window (5-hour or weekly) of the model in use, new work for that role goes to the next listed model.
  - At 95%, an agent already working on that model writes progress (done, in flight, next step) to `Progress\` and stops; the work is restarted on the next listed model from that file.
  - Frontend and Backend Developers (user, 2026-11-16): Anthropic first; when it is exhausted, Antigravity's Claude model. Correction 2026-11-19 (checked with `agy models`, `docs\spike-models.md`): Antigravity has Claude Sonnet 5.5 and Opus 5.5 (ids `claude-sonnet-5-5-low|medium|high`); it has NO "Claude Sonnet 4.6 (Thinking)", and an unknown model name silently runs Gemini 4 Argon.
  - When every listed model of a role is at 90% or more, write progress and stop; the next session resumes from that file after a reset.
- Never commit. The user commits. (Run `git init` in `app\` before the first build.)
- When all tasks are done, remove the agents you created.
- Build folders (user, 2026-11-19): use only `D:\Koding\AgentMonitor\app\target` (default) or one `CARGO_TARGET_DIR` named `app\target-<purpose>` per running job. Never create `target*` folders inside `crates\` or a crate folder. A temp that made a `target-*` folder deletes it when it reports done (the orchestrator deletes any left over, except one in use by a running agent). Keep `target` and the whisper build cache `crates\am-media\target`. `target*` folders are build output: never commit or document them.

## Agents

- Planner (Anthropic-Opus 5.5): Asks the user for requirements, turns the Features below into a step-by-step plan with tasks, and writes how to build and run the app. Hands the plan to Designer and the developers.
- Designer (Anthropic-Opus 5.5): Designs the UI as HTML mockups (CSS/JS allowed) in `app\design\`, one file per screen.
- Frontend Developer (Anthropic-Sonnet 5.5),(Antigravity-Claude Sonnet 4.6): Builds the Iced UI from the plan and mockups.
- Backend Developer (Anthropic-Sonnet 5.5),(Antigravity-Claude Sonnet 4.6): Builds the Rust core (process control, file protocol, storage) from the plan.
- Tester (Anthropic-Sonnet 5.5): Writes and runs tests against each feature's acceptance criteria. Reports pass or fail per criterion.
- Reviewer (Anthropic-Opus 5.5), (Gemini-Argon) (user, 2026-11-19: Opus first; Argon only as fallback): Reviews code against the plan and criteria. Blocks merge-ready status until issues are fixed.
- Documentation (Copilot-Gemini 4 Hydrogen),(Anthropic-Haiku 5.5): Keeps `Progress\` and the user docs current, including work stopped by quota limits and why.

### Model reference (user, 2026-11-16)

The exact values to use when starting an agent (`provider` and `model` in a spawn or hire request), in fallback order. Antigravity Sonnet 5.5 is removed: Antigravity has no Sonnet 5.5.

| Role | 1st choice: provider / model | Fallback: provider / model |
|---|---|---|
| Planner | `claude` / `claude-opus-5-5` | none |
| Designer | `claude` / `claude-opus-5-5` | none |
| Frontend Developer | `claude` / `claude-sonnet-5-5` | `antigravity` / `claude-sonnet-5-5-medium` |
| Backend Developer | `claude` / `claude-sonnet-5-5` | `antigravity` / `claude-sonnet-5-5-medium` |
| Tester | `claude` / `claude-sonnet-5-5` | none |
| Reviewer | `claude` / `claude-opus-5-5` | `antigravity` / `Gemini 4 Argon (High)` |
| Documentation | `copilot` / `gemini-4-hydrogen` | `claude` / `claude-haiku-5-5` |

Agents already running keep the model they started with (a Planner or Designer started on Fable 5.2 finishes on it).

## Work queue

1. Planner
2. Designer (only when the task has UI)
   - **User review gate:** no code starts until the user has reviewed and approved the plan and the mockups.
3. Backend and Frontend Developers (in parallel when the plan allows)
4. Tester
5. Reviewer
6. Documentation (at each hand-off and at the end)

## Features and acceptance criteria

1. **Agents**
   - Create an agent with name, working folder, provider (Claude Code, Antigravity, ...), model, role and goal.
   - Each agent runs in its own terminal (pseudo-terminal) using the user's existing subscription CLI, not an API key.
   - Agent state shows live: active / idle / archived, last tool used, tokens, cost, context window use (%).
   - Archive and restore an agent; agent list survives an app restart.
2. **Orchestrator ("core agent")**
   - One supervisor agent per open folder; it can start, message and clear other agents.
   - Short-lived "temp" agents: the orchestrator drops a request file, the app starts the temp (optionally in its own git worktree), and tears it down when it reports done.
   - A user switch allows or blocks temps, with a cap on how many run at once.
3. **Messaging**
   - Agents talk by writing one JSON file to their `outbox\`; the app delivers it to the recipient's `inbox\` and wakes them.
   - Message fields: to, act (request, inform, note, query, done, ...), subject, body, work id, reply-to. The app adds id, sender and time.
4. **Task board**
   - Kanban with todo / doing / blocked / done, stored as JSON. The app assigns ticket keys (e.g. `AMN-1`).
   - Each card keeps its assignee after it is done.
   - A free-text plan board that only the orchestrator writes.
5. **Questions for the user**
   - An agent blocks a card and adds a question; it shows on a separate "Ask me" tab.
   - The user's answer is saved on the card and sent to the asking agent.
6. **Memory**
   - Per agent, in local files: `memory.md` (with a never-moved Rules part), `handoff.md` (one section per piece of work, newest 12 kept).
   - When memory passes a size cap, oldest notes move to an archive file with an index.
   - Clearing an agent saves a summary first, then resets its context.
7. **Skills**
   - Install, list and remove skills per agent.
8. **Guardrails**
   - A circuit breaker spots looping, error storms and overspending, and escalates steer → constrain → stop.
   - Token budgets for the whole floor and per agent; crossing one pauses the agent.
   - Usage limits meter (user, 2026-11-15): for every provider, read its own usage-limit windows (e.g. 5-hour and weekly % used, reset time) from the CLI, show them as a meter, and use them for budgets; providers with no token figures (Antigravity, Gemini, Codex, Cursor, custom) are budgeted by this meter. A provider that reports no limits shows "n/a".
   - A fleet status file is refreshed every few seconds with each agent's state.
9. **Multiple folders**
   - Open several project folders at once, each with its own orchestrator and floor.
10. **Automations and connections**
    - Scheduled missions and inbound webhooks that start work, switched on without a restart.
    - A mission that came due while the app was closed is marked "pending" at the next start; the user chooses Run now or Skip (user, 2026-11-15).
    - Only the orchestrator may add missions and webhooks. A setting chooses "Ask me first" (default: each new one waits for the user's yes in Ask me) or "No approval" (user, 2026-11-15).
    - Optional Slack: requests come in, replies go back to the thread. Not in version 1 (user, 2026-11-15).
    - Webhooks listen on this PC only (127.0.0.1); the user runs their own tunnel if needed (user, 2026-11-15).
    - Secrets saved in settings are passed to commands without being printed.
11. **Monitoring**
    - Each agent's terminal can be watched live and typed into from the UI.
    - An event log records app starts, spawns, messages and breaker trips.
12. **Message queue** (added 2026-11-12)
    - A prompt or message for an agent (from the user or from another agent) is held in that agent's queue and typed into its terminal only when the agent is idle.
    - Each agent's queue shows in the UI: order, source, preview, age and state, with a count on the agent row.
    - The user can add a prompt, edit their own queued items, cancel any queued item, reorder, and pause or resume a queue.
    - First in, first out, one item per turn; agent messages next to each other go in as one wake; the queue survives an app restart.
    - Each delivery is confirmed (hook, screen or acknowledgement); a failed delivery shows its reason and pauses that queue.
13. **Subscription CLIs, not an API** (added 2026-11-12)
    - `app\docs\research-subscriptions.md` states how subscription CLIs are run, with evidence per claim and unverified items marked.
    - No provider needs or passes an API key; API key variables are removed from the agent's environment.
    - Tokens, cost and context % come from the CLI's own output; cost is labelled an estimate; a missing figure shows "n/a".
14. **Tab bar** (added 2026-11-12; extends Feature 9)
    - A tab bar shows one tab per open folder; "+" adds a folder as a new tab with its own orchestrator and floor.
    - Switching tabs shows that folder's floor; floors in other tabs keep running; nothing crosses floors.
    - Closing a tab stops that floor's agents, after a confirmation when any is active; a closed tab can be reopened.
    - After an app restart the same tabs come back in the same order with the same tab in front.
15. **More providers** (added 2026-11-12)
    - An agent can be created on Claude Code, Antigravity (`agy`), Gemini CLI, OpenCode, Codex, Cursor (`cursor-agent`) or a custom command.
    - Each provider has a launch command, a permission flag and a default model, all editable in settings.
    - A login check runs before an agent starts; "not logged in" is shown and the agent is not started.
    - Brief-delivery check: an agent is ready only after proof that it received its brief; otherwise "brief unconfirmed" is shown and reported to the orchestrator.
    - Idle and busy are detected for every provider, and nothing is typed while a permission prompt is waiting.
    - No "Do you trust this folder?" prompt on agent start (added 2026-11-14): before launching, the app marks the agent's folder as trusted in the provider's own config (Claude Code: `hasTrustDialogAccepted: true` for the folder under `projects` in `%USERPROFILE%\.claude.json`, both `D:\...` and `D:/...` spellings, written atomically without touching other keys); providers with no such setting get the dialog answered on screen. A setting turns this off.
16. **Composer: queued and forced messages with attachments** (added 2026-11-14; reference screenshot `app\design\ref\composer-reference.png`)
    - A text box under each agent's terminal (and the orchestrator's) sends a message to that agent.
    - Two send modes: **Send** puts it in the agent's queue and delivers it when the agent is idle (after it finishes its current task); **Steer** (force) delivers it now, interrupting or joining the current turn. The box shows which mode is active ("delivers when idle").
    - Attachments: images (paste, drag or pick), files, a whole folder, and voice (push-to-talk shortcut, transcribed to text; the audio file kept as an attachment). Each attachment shows as a chip that can be removed before sending.
    - Attachments are stored in the floor and passed to the agent as paths it can read; images are passed in the way the provider supports, or as a path when it has no image input.
    - A queued message with attachments can be edited or cancelled like any queue item; the orchestrator and other agents can send the same kinds of messages through the file protocol.
    - Decisions (user, 2026-11-15): voice input is built with Feature 18 (same mic and Whisper engine), not in this milestone; push-to-talk works only while the app has focus. Only the user and the orchestrator may Steer; Steer from other agents is queued instead. Steer on a busy agent: per provider, join the running turn when the CLI accepts typed input mid-turn, otherwise interrupt (Esc) and send (needs a spike per provider). Files and images are copied into the floor, folders passed as a path, copies deleted with the message.
17. **Shared inbox (chat)** (added 2026-11-14)
    - One chat-style inbox per floor where the user and every agent post: the user sends tasks and questions; agents post reports and questions.
    - Messages show sender, time and text in a conversation view (newest at the bottom), with markdown, attachments from the composer (Feature 16), and threads (reply to a message).
    - The user can address a post to one agent, several, or the whole floor; the addressed agents receive it through their queue (Feature 12). A post with no address goes to the orchestrator.
    - Agents post through the file protocol (e.g. a `to: "user"` or `to: "inbox"` message); reports and questions are tagged (report, question, done) and can be filtered.
    - An agent's question can be answered right in the thread; the answer reaches that agent, and questions tied to a card stay in sync with the "Ask me" tab (Feature 5).
    - Unread count on the tab bar and sidebar; the inbox survives an app restart.
    - Separate chat boxes (user, 2026-11-15): one for the user's posts and posts addressed to the user; one for every agent "done" report. Agent-to-agent traffic is not shown.
18. **Meeting recorder** (added 2026-11-14; medium priority, user review gate kept)
    - Record a meeting: screen (whole screen or one app window), system audio, and the user's microphone (the user's own voice, labelled as the user).
    - Settings: transcription model, video resolution, which screen or app, which audio output, which microphone.
    - Two recording modes, both in the first version (user, 2026-11-15): video + audio, and audio only.
    - Transcription engine (user, 2026-11-15): a local Whisper model, downloaded once, no key, nothing leaves the PC. The PC has an NVIDIA RTX 4060 and 32 GB RAM, so a multilingual large/turbo model on the GPU fits; plan for Indonesian, English and mixed speech.
    - The recording is saved in the folder of the current tab (the folder being worked on), under a dated meeting folder.
    - After recording, it is transcribed; the transcript and the agents' thinking about it (decisions, action items, links to cards and work) are saved as an `.md` file next to the recording.
    - Open question for the Planner: which transcription engines fit the "no API key" rule (Feature 13), e.g. a local speech model or a subscription CLI.
    - Decisions (user, 2026-11-16): meeting text may go to an AI agent for notes (tick box per meeting); default model large-v3-turbo; CMake, LLVM, Vulkan SDK may be installed, CUDA only if needed; spikes wait for the user review.
19. **Meeting assist: realtime or after finished** (added 2026-11-14; medium priority, user review gate kept; builds on Feature 18)
    - A choice when starting a recording: **Realtime** or **After finished**.
    - **Realtime:** transcribes as the meeting runs and shows live thinking and suggestions based on the current work on this floor (e.g. "task A is already done, no need to check it"), using the board, inbox and agents' state.
    - The suggestions show in the current window and can be detached into a separate, always-on-top transparent window.
    - **After finished:** no live view; when the recording stops it shows a summary of the meeting (and saves it as in Feature 18).
    - Cost is not a constraint (user, 2026-11-15: the app is for private use): no turn cap and no cost display for realtime suggestions.
    - Decisions (user, 2026-11-16): text may go to an AI agent during Realtime (said in the start dialog; "Live transcript only" keeps it local); the user picks the assistant AI per meeting with a default preselected; suggest only; hiding the overlay from screen sharing is a switch, default off; spikes wait for the review.
20. **Agent activity log** (added 2026-11-16 at the user's request; milestone 12)
    - Each agent has an Activity tab: a timeline of what it did, newest at the bottom: turns (start, end, duration), each tool call (tool name, short input such as the file path or command, result ok or failed, duration), messages sent and received, queue deliveries, files it changed, and guardrail events.
    - Filter by kind and search; a turn can be expanded to its tool calls; long inputs are shortened and secrets are masked.
    - Built from the CLI hook events the app already captures (Claude Code); providers without hooks show what the screen and file protocol show, labelled as partial.
    - Stored per agent in the floor, survives a restart, with the same size cap and rotation as the event log.
21. **Skip-permissions config per model** (added 2026-11-18 at the user's request; milestone 13)
    - A setting lists, per provider and model, whether agents on it run with the provider's skip-permission flag (Claude Code and Antigravity: `--dangerously-skip-permissions`; Codex: `--dangerously-bypass-approvals-and-sandbox`; others: their own flag from Feature 15).
    - On the first run of the app (no saved settings yet) every provider and model is set to skip (true). Later changes by the user are kept across restarts and are never reset.
    - A new agent or temp takes the value of its provider and model; the agent form still lets the user override it for that one agent.
    - A model added later (new in the provider's model list) starts as skip (true).
    - The setting shows in the Providers settings screen and on each agent row ("skip permissions" badge).

## Priority order (set by the user 2026-11-14)
1. Core features first (Features 1-11), then the high-priority additions (Features 16 composer, 17 shared inbox).
   - Build order after milestone 5 (user, 2026-11-15): composer (16), shared inbox (17), automations (10), hardening.
   - Features 16 and 17 are fully pre-approved: no user review gate; the Designer's defaults stand (user, 2026-11-15).
   - Feature 20 (agent activity log, milestone 12) is core work: built after hardening (milestone 9) and before the meeting milestones (user, 2026-11-16).
   - Feature 21 (skip-permissions config, milestone 13) is built after the milestone 10 must-fix items M10-1 to M10-6, with no user review gate (user, 2026-11-18).
2. Then the medium milestones (Features 18 meeting recorder, 19 meeting assist). Their plan and mockups go to the user for review, and the user tests them after the core milestones are finished.

## Specs

- Build plan: `app\docs\plan.md` (architecture, on-disk layout, PTY model, milestones, tasks per owner with acceptance criteria codes; F15.6 trust dialog, milestone 5 (F8.x/F11.x) and milestone 6 (F16.x) added 2026-11-15). Milestones renumbered 2026-11-15: 5 guardrails + monitoring, 6 composer, 7 shared inbox, 8 automations, 9 hardening, 10 meeting recorder, 11 meeting assist. Milestones 7, 8, 9 planned 2026-11-15 in `app\docs\plan-m7.md`, `plan-m8.md` (replan), `plan-m9.md`; 10 and 11 in `plan-m10.md`, `plan-m11.md` (2026-11-16; plans and mockups approved by the user 2026-11-17); 12 in `plan-m12.md` (2026-11-16, core, defaults stand).
- Build and run: `app\docs\run.md`.
- Architecture and patterns (read before changing code): `app\docs\architecture.md`. Review with ranked refactors: `app\docs\architecture-review.md` (2026-11-15, verdict READABLE). New engine features (breaker, budget, fleet, limits, composer) go in their own modules with their own state, not into `Floor::update_runtime`.
- Research: `app\docs\research-subscriptions.md` (agents run subscription CLIs in pseudo-terminals, not an API; tokens and cost come from the CLI's hooks and status line).
- Status (2026-11-12): written on default assumptions (plan.md sections 1 and 1.1). The user's answers to the 10 requirement questions and the 8 milestone 2 questions are pending; update the plan when they arrive.
- Milestone 1 = Features 1-3 as a runnable slice. Done: `app\docs\test-report-m1.md`, `app\docs\review-m1.md`.
- Milestone 2 = Features 9, 12-15 (message queue, tab bar, more providers). Later milestones were renumbered: 3 board and questions, 4 memory and skills, 5 guardrails and monitoring, 6 automations, 7 hardening. Start after the user review gate: Designer M2-D01; Backend Developer M2-B01, M2-B02, M2-B08.
