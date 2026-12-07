# Milestone 12 plan: agent activity log (Feature 20)

Planner (Fable 5.2), 2026-11-16. Same shape as `plan-m7.md`. Plan only: no code, no mockups. `plan.md` is not changed by this file; the lines god should merge are in section 9.

Sources: `CLAUDE.md` (Feature 20, priority order), `plan.md` sections 2.4, 2.5, 3.3, 3.4, 3.9, 4, `architecture.md` (sections 2, 4 to 7), `plan-m9.md` (helper program, `am-app` refactor), `spike-guardrails.md` (hook payload fields), `spike-providers.md` (hooks of the other CLIs), and a read of the code as it is today (`am-engine\src\hook.rs`, `provider.rs`, `runtime.rs`, `router.rs`, `floor.rs`, `api.rs`; `am-core\src\eventlog.rs`, `layout.rs`; `am-app\src\screens\detail.rs`).

No user review gate: Feature 20 is core work (user, 2026-11-16). Built after milestone 9, before milestones 10 and 11. Open questions (section 8) each carry a default; nobody waits for them.

## 1. Decisions and facts this plan builds on

| Decision or fact | Source |
|------------------|--------|
| Each agent gets an Activity tab: turns, tool calls, messages, queue deliveries, files changed, guardrail events; newest at the bottom. | Feature 20 |
| Built from the hook events the app already captures (Claude Code); other providers show what the screen and the file protocol show, labelled partial. | Feature 20 |
| Stored per agent in the floor, survives a restart, same cap and rotation as the event log (10 MB, 3 older files). | Feature 20, `plan.md` 3.9 |
| New engine features go in their own module with their own state, not into `update_runtime`. | `CLAUDE.md` Specs, `architecture.md` section 6 |
| Hooks today: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `Stop`, plus the status line. Each writes one line `{ ev, t, payload }` to `agents\<id>\.telemetry\events.jsonl`. | Code: `provider.rs` `claude_settings_json`, `hook.rs` |
| `PreToolUse` carries `tool_name`, `tool_input` (object), `tool_use_id`, `prompt_id`. `PostToolUseFailure` carries `tool_use_id`, `error` (text), `is_interrupt`, `duration_ms`. A successful `PostToolUse` has `tool_response` and no `error`. | `spike-guardrails.md` (seen on this PC) |
| The engine parses those lines into `Telemetry` (`Session`, `Prompt`, `Tool { name, input }`, `ToolDone { name, error }`, `Stop`, `Status`). It drops the hook time, `tool_use_id`, `duration_ms` and the error text. `lastTool` is set in `runtime.rs` `apply_telemetry`. | Code: `provider.rs`, `runtime.rs` |
| The telemetry offset is set to the file's length at each session start (`session.rs`), so old lines are not replayed after a restart. | Code |
| Every event log line goes through one function, `Floor::log(kind, agent, data)`. The `message` event carries `id`, `from`, `to`, `act`, `subject`, `work`. | Code: `floor.rs`, `router.rs` |
| Antigravity has hooks only in a global file (not used: it would change the user's other `agy` use); Gemini, Codex, Cursor, OpenCode: no usable hooks found. | `spike-providers.md` |
| Milestone 9 moves the hook helper into `am-helper.exe` and splits `app.rs`, `engine_backend.rs` (into `backend\`) and `model.rs` (into `model\`). | `plan-m9.md` 2.4, 2.5 |
| Not found by grep in `hook.rs`, `runtime.rs`, `floor.rs`: any cap or rotation of `.telemetry\events.jsonl`. It grows without limit today. | Code (not exhaustive: other files were not searched) |

Words used below. **Record**: one line of an agent's activity file. **Entry**: what the tab shows; a turn or a tool call is one entry made of two records (start and end). **Turn**: from a submitted prompt to the end of the agent's answer. **Partial**: the provider gives no tool calls, so the timeline has turns, messages, deliveries and guardrail events only.

## 2. Design

### 2.1 What already exists and what is missing

| Need | Today | Milestone 12 |
|------|-------|--------------|
| Turn start and end | `Telemetry::Prompt` and `Stop` set the state; screen providers use the screen state; nothing is kept | Kept as records with times, trigger and duration |
| Tool calls | Only the newest name (`lastTool`); the breaker counts calls and failures | Every call kept: name, short input, result, duration |
| Messages, deliveries, guardrail events | In the floor's `log.jsonl`, mixed with every other agent | Copied into the agent's own timeline through one tap on `Floor::log` |
| Files changed | Nothing | Read from the input of file-writing tools |
| A per-agent store | None (`.telemetry\events.jsonl` is raw CLI output, app-private, no cap) | `agents\<id>\activity.jsonl` |

### 2.2 The record

One JSON object per line, append-only. The app is the only writer.

Fields on every record: `v` (1), `seq` (number, counts up per agent, never reused, continues across rotation), `t` (ISO 8601 UTC with milliseconds), `kind`, `turn` (turn number, or `null` outside a turn), `src` (`hook` | `screen` | `app`).

| `kind` | Extra fields | Written when |
|--------|--------------|--------------|
| `session` | `what` (`start` \| `resume` \| `clear` \| `exit` \| `restart` \| `archive` \| `restore`), `detail` | Session start hook, or the `spawn`, `exit`, `clear`, `archive`, `restore` log events |
| `turn-start` | `by` (`queue` \| `typed` \| `unknown`), `item` (queue item id), `source` (`user` \| `agent` \| `app` \| `automation`), `mode` (`idle` \| `now`), `prompt` (short text) | A prompt is submitted |
| `turn-end` | `ref` (the `seq` of its start), `ms`, `end` (`stop` \| `interrupted` \| `exit` \| `unknown`), `tools`, `failed`, `files`, `tokens` (counted tokens of the turn, or `null`) | The turn ends |
| `tool-start` | `tool`, `input` (short text, section 2.4), `files[]` (`{ path, op }`, section 2.5), `callId` (the CLI's `tool_use_id`) | `PreToolUse` |
| `tool-end` | `ref`, `ok` (`true` \| `false` \| `null` = not known), `ms`, `error` (short text), `interrupt` (bool) | `PostToolUse`, `PostToolUseFailure`, or the turn ended with the call still open |
| `msg-out` | `msg` (message id), `to`, `act`, `subject`, `work`, `failed` (reason, when the router refused it) | The router took a file from this agent's outbox |
| `msg-in` | `msg`, `from`, `act`, `subject`, `work` | A message was put in this agent's inbox |
| `delivery` | `item`, `source`, `itemKind` (`prompt` \| `messages` \| `clear` \| `brief`), `mode`, `proof` (`hook` \| `ack` \| `screen` \| `none`), `outcome` (`delivered` \| `failed`), `ms`, `messages[]`, `error` | The `submit` or `queue-fail` log event |
| `guard` | `what` (`breaker` \| `budget` \| `limit` \| `pause` \| `resume` \| `steer-denied`), `level`, `rule`, `detail` | The matching log event names this agent |
| `gap` | `why` (`app-closed` \| `telemetry-lost` \| `off`), `from`, `to` | A stretch with no capture (section 2.7) |

Rules:
- A start and its end are two lines so that nothing is rewritten and a crash loses at most the end. The reader folds them into one entry by `ref`.
- `turn` is a counter kept per agent; it restarts at 1 only when the activity files are deleted.
- Unknown `kind` values and unknown fields are kept when read and shown as a plain row, so a later version's file still opens.
- A `message` with several recipients gives one `msg-out` (with `to` as written) and one `msg-in` per recipient.
- Queue add, edit, cancel, move and pause stay in the event log only: Feature 20 names deliveries.

### 2.3 Turns and tool calls

- **Turn start (hook):** `Telemetry::Prompt`. When a queue item is in flight, `by` is `queue` with its id, source and mode; otherwise `typed` (the user typed in the terminal). `prompt` is the hook's prompt text, shortened to 200 characters and masked.
- **Turn end (hook):** `Telemetry::Stop` gives `end: stop`. The interrupted-turn recovery of `runtime.rs` gives `interrupted`. A process exit gives `exit`.
- **Turn (screen providers):** start = the proof of a submit, or the screen going from ready to busy; end = the existing "turn finished" of quiet mode. `src` is `screen`, times are those of the engine tick (up to about 1 second late).
- **Tool pairing:** by `callId`. A `tool-end` with no matching `callId` pairs with the oldest open call of the same tool name. Calls of a sub-agent (the Task tool) fire the same hooks and land in the same turn.
- **Duration:** tool = the hook time of the end minus the hook time of the start (the `t` of the telemetry line, not the tick). `duration_ms` from the CLI is used when present. Turn = end minus start.
- **A call still open when its turn ends** gets a `tool-end` with `ok: null`.
- **Tokens of a turn:** the sum of counted tokens (the `am_core::budget` rule, `plan.md` 3.9) of the status-line records between start and end; `null` for providers with no figures.

### 2.4 Short input and masking

The record never holds a tool's full input. One pure function in `am-core\activity.rs` picks the short text per tool:

| Tool | Short input |
|------|-------------|
| `Read`, `Write`, `Edit`, `MultiEdit`, `NotebookEdit` | the file path (`file_path` or `notebook_path`) |
| `Bash`, `PowerShell` | `command` |
| `Grep`, `Glob` | `pattern`, then ` in <path>` when given |
| `WebFetch`, `WebSearch` | `url` or `query` |
| `Task`, `Agent` | `description` |
| A tool whose name starts with `mcp__` | the tool's name after the server part, then the first text field |
| Anything else | the first text field of the input; else the compact JSON |

- File contents (`content`, `new_string`, `old_string`) are never stored.
- Stored length: at most 2,000 characters (setting `activityInputChars`); the row shows the first 120 and expands to the stored text. A cut text ends with `…` and the record gets `cut: true`.
- Masking happens before the line is written, so the file never holds the value. Two layers: (1) the event log's mask list (`eventlog::register_mask`, every saved secret); (2) fixed patterns in `am-core\activity.rs`: `sk-…` and `ghp_…` style keys, `Bearer <token>`, `Authorization: …`, AWS access key ids, and the value after `password=`, `passwd=`, `token=`, `secret=`, `api_key=`, `apikey=`, `--password <x>`, `-p<x>` for `mysql`, and the user-info part of a URL (`https://user:pass@`). Each match becomes `***`.
- Masking applies to `input`, `prompt`, `error`, `subject`, `detail` and file paths.
- The raw telemetry file still holds the CLI's full payloads (as today). It is app-private; section 2.8 caps it.

### 2.5 Files changed

- From hooks: a `tool-start` of `Write` gives `{ path, op: "write" }`; `Edit` and `MultiEdit` give `edit`; `NotebookEdit` gives `edit`. The path is stored relative to the agent's working folder when it is inside it, else absolute.
- A file counts as changed only when its call ended `ok: true`.
- The tab's Files filter shows these calls; the turn row shows the count of distinct paths; the head of the tab has "Files changed" (distinct paths of the loaded range, newest first).
- Not covered, and said so in the tab: files changed by a shell command (`Bash`, `PowerShell`), and every file change of a provider without hooks.

### 2.6 How each provider feeds it

| Provider | Turns | Tool calls | Files | Messages, deliveries, guardrails, session | Label |
|----------|-------|-----------|-------|-------------------------------------------|-------|
| Claude Code | hooks | hooks (name, input, result, duration) | from file tools | yes | Full |
| Claude Code while its hooks are silent (the 30 second fallback of `EngineConfig.telemetry_fallback`) | screen | none | none | yes | Partial for that stretch: a `gap` record `telemetry-lost` marks it |
| Antigravity, Gemini, OpenCode, Codex, Cursor, custom | screen (tick time) | none | none | yes | Partial |

The label comes from the provider (`Provider::uses_telemetry()`), not from a name test. A partial agent's tab shows one line under the filters: "Partial: this CLI reports no tool calls. Turns, messages, deliveries and guardrail events are shown." Tool and Files filters are greyed with the same reason.

Antigravity's global hooks stay unused (open question OQ5).

### 2.7 Storage, rotation, restart

- File: `agents\<id>\activity.jsonl`, new method `AgentLayout::activity()`. App-only writer; added to the list in `plan.md` 2.4 and to the generated `PROTOCOL.md` line of files agents must not edit.
- Rotation as the event log: at 10 MB `activity.jsonl` becomes `activity.1.jsonl`; 3 older files are kept (40 MB per agent at most). The rotate-and-append code of `eventlog.rs` moves to one shared function in `fsutil` (`append_rotating(path, line, max_bytes, keep)`) used by both.
- Size: a tool call is two lines, about 500 bytes; 10 MB holds about 20,000 tool calls.
- Writes: one append per record, at the tick that saw it. A failed write is reported once per agent through `self.error(...)` and never stops the agent or the tick.
- At floor open nothing is read. The first append or the first load for an agent reads the file's last line for `seq` and `turn`, and the tail (newest 500 entries) into memory.
- Restart: an entry left open by the last run (a `turn-start` or `tool-start` with no end) is closed with `end: unknown` or `ok: null` at the time of the last record, and a `gap` record `app-closed` (`from` = last record, `to` = now) is written before the next session's first record.
- A torn last line (the app died mid-write) is skipped when read and left in place.
- Archive keeps the files; restore shows them again. A temp's files go when its folder goes at teardown (the event log keeps `temp-start` and `temp-done`).
- Setting `activityOn` (floor `settings.json`, default on). Off: nothing is written, the tab says "Activity log is off" with the switch; turning it on writes a `gap` record `off`.

### 2.8 Telemetry file cap

`.telemetry\events.jsonl` is the source and has no cap today. At each agent start, before the CLI is launched (no hook is writing), a file over 20 MB is renamed to `events.1.jsonl` (one older file kept, the one before deleted). The offset is already reset at session start, and `read_new_lines` already handles a file that became shorter. The board scan keeps its own offset per agent (`board.rs` `tele_offsets`) and resets the same way.

### 2.9 Engine module

New `am-engine\src\activity.rs`: `struct Activity`, owned by `Floor`, with its own state (per agent: next `seq`, turn counter, the open turn, open tool calls by `callId`, the newest 500 folded entries, a dirty flag, whether the UI is watching). `Floor` and `Runtime` get no new fields except the one `Activity`.

Three inputs:

1. **Telemetry.** `Provider::parse_telemetry` returns the parsed item with the hook's time. `Telemetry::Tool` gains `call_id` and keeps the input as JSON; `ToolDone` gains `call_id`, `error_text`, `duration_ms`, `interrupt`. `TurnOutcome` carries the parsed items of the tick out of `apply_telemetry` (it already carries `tool_calls` and `turn_finished`); `finish_turn_effects` hands them to `Activity::observe_telemetry(agent, items, in_flight)`. State handling in `apply_telemetry` does not change.
2. **Turn edges without hooks.** `TurnOutcome` already says when a submit was proven and when a turn finished in quiet mode; `Activity::observe_turn(agent, edge)` takes those for screen providers and for the fallback stretch.
3. **The log tap.** `Floor::log` calls `Activity::observe_log(&LogEvent)` after the event log append. A small table maps event kinds to records: `message` to `msg-out` and `msg-in`; `submit` and `queue-fail` to `delivery`; `breaker`, `budget`, `limit`, `pause`, `resume`, `steer-denied` to `guard`; `spawn`, `exit`, `clear`, `archive`, `restore` to `session`. No feature module calls the activity code itself, so a later feature that logs an event with an agent can be added to the table in one line.

`Activity::flush` runs once per tick: appends the tick's records, then emits one `EngineEvent::ActivityNew` per watched agent that changed (the dirty-set pattern of `architecture.md` section 5).

Search over all files is slow work, so it runs on a helper thread and is polled (`poll_activity_search`, the `poll_login` pattern).

### 2.10 Commands, events, views

| Kind | Name | Meaning |
|------|------|---------|
| Command | `ActivityLoad { agent, before: Option<seq>, limit }` | Send a page of folded entries older than `before` (newest when `None`); default `limit` 500. Marks the agent as watched. |
| Command | `ActivityUnwatch { agent }` | The tab closed: stop sending new entries. |
| Command | `ActivitySearch { agent, text, kinds[], failed_only, limit }` | Search every activity file of the agent, newest first; at most `limit` (500) matches. |
| Command | `SetActivity { on }` | The `activityOn` setting. |
| Event | `Activity { agent, page: ActivityPage }` | Answer to `ActivityLoad`: `entries[]`, `has_older`, `partial`, `on`. |
| Event | `ActivityNew { agent, entries[] }` | New or changed entries (an end closes a running entry), once per tick. |
| Event | `ActivityFound { agent, query, entries[], more }` | Answer to `ActivitySearch`. |
| View | `ActivityEntry` | `seq`, `time`, `kind` (`turn` \| `tool` \| `msg-out` \| `msg-in` \| `delivery` \| `guard` \| `session` \| `gap`), `turn`, `src`, `running`, `ms`, `ok`, and a `detail` enum per kind with the fields of section 2.2. A turn entry holds its counts, not its tool entries: the UI groups by `turn`. |

`AgentView` gains nothing: the tab loads on demand.

### 2.11 The Activity tab

`DetailTab::Activity`, placed after Queue: Terminal, Messages, Queue, Activity, Memory, Skills. Also on the orchestrator's detail page.

- **Head:** filter chips (Turns, Tools, Messages, Queue, Files, Guardrails, Session), a "Failed only" switch, a search box, "Files changed" (count, opens the list), Export.
- **Timeline:** newest at the bottom. A turn is a row (number, start time, duration or "running", how it started, counts: tools, failed, files, tokens) with its tool calls and the other entries of that turn indented under it. Turns start collapsed except the running one; a click expands. Entries outside a turn sit between the turn rows.
- **Tool row:** tool name, short input (120 characters), result mark (ok, failed, running, not known), duration. A click expands to the stored input and the error text, with Copy.
- **Other rows:** message (direction, the other agent, act, subject, work id; a click opens the Messages tab at that message), delivery (source, kind, proof, outcome, the reason when failed), guardrail (what, level, rule; link to Guardrails), session, gap ("no capture from … to …: the app was closed").
- **Scroll:** the view stays at the bottom while new entries arrive; when the user has scrolled up it stays put and a "n new" pill appears (the chat pattern of milestone 7). "Load older" at the top asks for the next 500.
- **Filter and search:** filters and the search box work at once on what is loaded; "Search all history" runs `ActivitySearch` and shows the matches as a flat list with a "Back to timeline" link. With a filter on, a turn row stays as the heading of its matching entries.
- **Partial, off, empty:** the partial line of section 2.6; "Activity log is off" with the switch; "Nothing yet: this agent has not run a turn".
- **Export:** the filtered entries as JSON lines through a save dialog (the event log's export pattern).
- State: `ActivityUi` per agent on `Tab` (filters, search text, expanded turns and rows, scroll, loaded range), kept across tab and screen switches. At most 3,000 entries are held per agent in the UI; loading older drops the newest beyond that while scrolled up.

### 2.12 Where the code goes

| Part | Place |
|------|-------|
| Record types, short input, file list, masking patterns, fold, tail read, paging, search match | `am-core\src\activity.rs` (new) |
| Shared rotate-and-append | `am-core\src\fsutil.rs`; `eventlog.rs` calls it |
| `AgentLayout::activity()`, rotated names | `am-core\src\layout.rs` |
| Settings `activityOn`, `activityInputChars` | `am-core\src\settings.rs` |
| `struct Activity`, the three inputs, flush, search thread, telemetry cap | `am-engine\src\activity.rs` (new) |
| Telemetry items with time and call id | `am-engine\src\provider.rs`, `runtime.rs` (`TurnOutcome` only) |
| Commands, events, views | `am-engine\src\api.rs`; one-line arms in `Floor::handle` |
| Screen, update, UI state, demo data | `am-app\src\screens\activity.rs`, `app\update\activity.rs`, `fake_activity.rs` (new); mapping in `backend\` (after M9-F00) |
| Hook helper | No change: the six hooks and the line format stay as they are |

## 3. Tasks

Owners: DES Designer, BE Backend Developer, FE Frontend Developer, TST Tester. 12 tasks. Criteria codes are in section 5.

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M12-D01 | DES | New `design\activity.html` with `design\mock-activity.js` and `design\m12.css`: the tab of section 2.11 in the agent detail frame, live (filters, search, expand, "n new", Load older), and the stills of section 4. Link from `index.html`. | F20.1, F20.2, F20.3d |
| M12-B01 | BE | Formats and rules in `am-core`: new `activity.rs` (record and entry types, short input per tool, file list, masking patterns, fold of start and end, tail read that skips a torn last line, paging by `seq`, search match); shared `fsutil::append_rotating` with `eventlog.rs` moved onto it; `AgentLayout::activity()`; settings `activityOn`, `activityInputChars`. Unit tests beside each rule. | F20.2c-F20.2e, F20.4b, F20.4d, F20.4e |
| M12-B02 | BE | Telemetry carries what the log needs, no behaviour change: `parse_telemetry` returns the hook time; `Tool` gains `call_id` and JSON input; `ToolDone` gains `call_id`, `error_text`, `duration_ms`, `interrupt`; `TurnOutcome` carries the tick's parsed items and the screen turn edges. Every existing test passes unchanged (breaker, budget, board scan read the same data). Beside M12-B01. | F20.3a |
| M12-B03 | BE | The engine module `am-engine\src\activity.rs`: `struct Activity` on `Floor`; `observe_telemetry`, `observe_turn`, `observe_log` (the tap in `Floor::log` and the kind table); turn counter and pairing; closing of open entries; `gap` records; restart handling; flush once per tick; the write-failure rule; the `activityOn` setting. After M12-B01 and M12-B02. | F20.1a-F20.1h, F20.3a-F20.3c, F20.4a, F20.4c, F20.4f, F20.5a, F20.5c |
| M12-B04 | BE | API: `ActivityLoad`, `ActivityUnwatch`, `ActivitySearch` (helper thread, polled), `SetActivity`; events `Activity`, `ActivityNew`, `ActivityFound`; `ActivityEntry` and `ActivityPage`; arms in `Floor::handle`; the `PROTOCOL.md` line. After M12-B03 (the shapes are fixed by section 2.10, so the Frontend Developer does not wait). | F20.2a, F20.2b, F20.2f, F20.4g, F20.5b |
| M12-B05 | BE | Telemetry file cap (section 2.8): rename at agent start over 20 MB, one older file; the runtime and board offsets start clean. Any time after M12-B02. | F20.4h |
| M12-F01 | FE | Bridge: model types, the mapping in `backend\`, `fake_activity.rs` (seed data for a full agent, a partial agent, a running turn, a failed call, a gap), `DetailTab::Activity`, `ActivityUi` on `Tab`, load on tab open and unwatch on leave. After M9-F00; needs only section 2.10. | F20.1a, F20.4a |
| M12-F02 | FE | The timeline (`screens\activity.rs`, `app\update\activity.rs`): turn rows with expand, tool rows, the other row kinds, running state, stay-at-bottom and the "n new" pill, Load older, the partial line, off and empty states. After M12-F01 and M12-D01. | F20.1a-F20.1h, F20.2b, F20.3d |
| M12-F03 | FE | Filters, "Failed only", search on loaded entries, "Search all history", row expand with Copy, "Files changed" list, Export, links to the Messages tab and Guardrails, keyboard (focus order, Enter expands, `/` focuses search; added to the shortcut sheet of milestone 9). After M12-F02. | F20.2a-F20.2f |
| M12-T01 | TST | Unit and engine flow tests, one or more per lettered criterion: `am-core\activity.rs` tests; `am-engine\tests\activity_flow.rs` driving the fake provider and fed telemetry lines (full provider, screen provider, fallback stretch, parallel tool calls, sub-agent calls, a failed call, an interrupted turn, exit mid-turn, restart with an open turn, rotation with a tiny cap, masking of a registered secret and of each pattern, the tap for every mapped kind, logging off, a write failure). Follows each finished backend task. | F20.1-F20.5 |
| M12-T02 | TST | UI state tests on `fake_activity.rs` (grouping, filters, search, expand, the pill, the 3,000 cap, partial and off states) and speed on the release build with the fake provider: an agent with four full files (40 MB) opens its tab in under 300 ms; a search of all history answers in under 3 seconds; no engine tick over 250 ms with 8 agents each making 20 tool calls a second for 5 minutes. After M12-F03 and M12-B04. | F20.2, F20.5 |
| M12-T03 | TST | Manual run with real CLIs from PowerShell (one short session each; report the quota used): Claude Code makes a turn with a read, an edit, a failed command, a message to the orchestrator and a secret in a command; the tab shows each, masked; the app is restarted mid-turn. One Antigravity agent runs a turn and shows the partial view. Gemini, Codex, Cursor and OpenCode are listed as not run. Last. | F20.1, F20.2e, F20.3, F20.4c |

Order and what runs in parallel:

```
M9 done (M9-F00 app split, M9-B10 helper)
   |
   +-- M12-D01 (DES) ------------------------------+
   +-- M12-B01 (BE, am-core) --+                   |
   +-- M12-B02 (BE, engine) ---+-- M12-B03 -- M12-B04
   |                           +-- M12-B05 (any time after B02)
   +-- M12-F01 (FE, on fake_activity.rs) -- M12-F02 (needs D01) -- M12-F03
                                M12-T01 behind each backend task
                                M12-T02 after F03 + B04 -- M12-T03 last
```

- Start together: M12-D01, M12-B01, M12-B02, M12-F01. M12-B01 and M12-B02 touch different crates: two Backend Developers, or one in that order.
- The Frontend Developer builds all three tasks against `fake_activity.rs`; the real engine is joined at M12-T02.
- Then Reviewer, then Documentation (a user doc page "Activity tab", the row in `architecture.md` section 4, `Progress\`).
- Quota rule (`CLAUDE.md`): check the usage windows before every dispatch; at most 3 Claude temps at once. On 2026-11-16 the Claude weekly window stood at 98 % and the 5-hour window at 80 %.

## 4. Mockup work for the Designer (M12-D01)

One live page, `design\activity.html`, in the agent detail frame with the Activity tab active:
1. A full agent (Claude Code): six turns, one running with a running tool call, one expanded with eight tool calls (one failed, one "not known"), messages in and out, two deliveries (one failed with its reason), one guardrail event, one gap after a restart.
2. Filters and "Failed only" working on the mock data; search with a highlighted match; "Search all history" result list.
3. A tool row expanded: stored input, error text, Copy; a masked value shown as `***`.
4. The "n new" pill while scrolled up; "Load older" at the top.
5. "Files changed" list (path, times changed, last turn).

Stills on the same page (no edits to other milestones' pages):
6. A partial agent (Antigravity): the partial line, greyed Tools and Files chips, screen-timed turns.
7. Off state and empty state.
8. The tab strip with Activity in place, and the same tab on the orchestrator's page.

Defaults the Designer decides and lists on the page: icons per kind, the result marks, how a running turn is shown, the collapsed turn row's wording, chip order.

## 5. Acceptance criteria

**F20.1 Timeline**
- F20.1a Every agent, the orchestrator included, has an Activity tab; entries are in time order with the newest at the bottom.
- F20.1b A turn shows its start time, how it started (queue item with its source, or typed in the terminal), its end and its duration; a running turn shows "running" and closes within 2 seconds of its end.
- F20.1c Each tool call of a hook provider shows the tool name, a short input, ok or failed, and its duration; a call in progress shows as running.
- F20.1d A failed call (a `PostToolUseFailure` event) shows as failed with its error text; an interrupted call is marked interrupted, not failed.
- F20.1e A message the agent sent and a message it received each show the other agent, act, subject and work id; a message the router refused shows on the sender with the reason.
- F20.1f Each queue delivery shows its source, kind, mode, proof and outcome; a failed one shows its reason.
- F20.1g A file written or edited through a file tool shows on its call and in "Files changed"; a call that failed adds no file.
- F20.1h Breaker, budget, limit, pause, resume and denied-Steer events that name the agent show in its timeline.

**F20.2 Filter, search, expand, shorten, mask**
- F20.2a Each kind can be switched on and off; "Failed only" leaves failed calls and failed deliveries; with a filter on, a turn row stays above its matching entries.
- F20.2b A turn expands to its tool calls and collapses again; the choice survives a switch to another tab and back.
- F20.2c The short input follows the table of section 2.4; file contents are never stored.
- F20.2d A stored text is at most `activityInputChars` (2,000) characters and is marked as cut; the row shows 120 characters and expands to the stored text.
- F20.2e A saved secret and each pattern of section 2.4 are written as `***`: after the test the secret's text is in no activity file.
- F20.2f Search finds text in the input, tool name, subject, agent name, path and error of loaded entries at once; "Search all history" finds a match in the oldest rotated file.

**F20.3 Sources and partial**
- F20.3a For Claude Code the timeline is built from the hook events already captured: no new hook and no new line format; times are the hooks' times.
- F20.3b A provider without hooks shows turns (from the screen), messages, deliveries, guardrail and session entries.
- F20.3c A stretch in which a hook provider's hooks were silent is marked by a gap entry and its turns come from the screen.
- F20.3d A partial agent's tab says it is partial and why, and the Tools and Files filters are off with that reason.

**F20.4 Storage**
- F20.4a The log is one file per agent in the floor, `agents\<id>\activity.jsonl`; only the app writes it.
- F20.4b At 10 MB the file rotates; 3 older files are kept; `seq` continues; the event log rotates through the same function.
- F20.4c After an app restart the timeline shows what it showed before; an entry left open is closed as "not known" and a gap entry marks the closed time; nothing is doubled.
- F20.4d A torn last line is skipped and the rest loads.
- F20.4e A file with an unknown kind or unknown fields loads, and the unknown entry shows as a plain row.
- F20.4f With the log switched off nothing is written; switching it on adds a gap entry.
- F20.4g The tab opens with the newest 500 entries; "Load older" adds 500 more until the oldest rotated file is reached.
- F20.4h A telemetry file over 20 MB is renamed at the agent's next start (one older file kept); the agent's state, the breaker and the board scan work as before.

**F20.5 Cost to the engine**
- F20.5a Records are written once per tick; a failed write gives one error for that agent and the agent keeps working.
- F20.5b New entries reach an open tab within 2 seconds; a closed tab gets none (no event is sent for an agent nobody watches).
- F20.5c The speed figures of M12-T02 hold.

## 6. Risks

| Risk | Effect | Answer |
|------|--------|--------|
| Hook payload fields change with a Claude Code update (`tool_use_id`, `duration_ms`, `error`) | Pairing or duration missing | Pairing falls back to the tool name; duration falls back to hook times; every field is optional; M12-T03 runs on the installed version |
| A secret the patterns do not know (a custom token in a command) | It lands in the activity file | The mask list of saved secrets covers every secret the app knows; the user doc says the log may hold what an agent typed; `activityOn` can be switched off; the files are in the git-ignored floor folder |
| The raw telemetry file holds full payloads, unmasked | Same as today, now capped | App-private, never shown; OQ3 |
| Parallel tool calls and sub-agent calls | Wrong pairs | `callId` first; a flow test with interleaved calls |
| A long tab in Iced (thousands of rows) | Slow redraw | 500 per page, 3,000 held, collapsed turns; M12-T02 measures; if it fails, render only the rows in view |
| Two activity files touched while the engine ticks (rotation during a search) | A search misses a line | The search opens the files newest first and tolerates a missing file; a result is "at most 500 matches", not a count |
| The log tap misses an event kind added later | A feature's events are not in the timeline | The table is in one place with a test that lists every `EventKind` and states "mapped" or "not shown" |
| Milestone 9 moves files (`backend\`, `model\`) while this plan names the new places | Wrong paths if M9-F00 is not done | Milestone 12 starts after milestone 9; M12-F01 names the dependency |
| Screen-timed turns are up to 1 second late and may merge two quick turns | Rough durations on partial agents | Shown with a "from the screen" mark on the turn row |
| Disk use: 40 MB per agent, plus 40 MB telemetry | Large floors with many agents | Fixed caps; a temp's files go with it; OQ4 |

## 7. What is not in milestone 12

- No full tool input and no tool output: the terminal has them.
- No file-change detection for shell commands or for providers without hooks (OQ2).
- No floor-wide activity view across agents (the event log screen is that; OQ6).
- No use of Antigravity's global hooks (OQ5).
- No change to what the breaker, budgets or `fleet.json` read.
- No activity for the meeting assistant beyond what any agent gets (milestone 11).

## 8. Open questions (none blocks; the default is built)

| # | Question | Default |
|---|----------|---------|
| OQ1 | Keep the user's prompt text in a turn's start record? | Yes, the first 200 characters, masked. |
| OQ2 | For providers without hooks, guess changed files from `git status` before and after a turn? | No: several agents share one folder, so the guess would name the wrong agent. Partial stays partial. |
| OQ3 | Mask the raw telemetry file too? | No: it is app-private and other features read it as written. It gets a cap (section 2.8). |
| OQ4 | Per-agent cap: 10 MB and 3 older files as the event log, or smaller? | As the event log (the feature text says "the same"). |
| OQ5 | Use Antigravity's global hooks file to make its log full? | No: it would change the user's other `agy` sessions. Revisit when `agy` takes per-session hooks. |
| OQ6 | A link from an event log row to the agent's Activity tab at that time? | Not in milestone 12; noted for the backlog. |
| OQ7 | Show counted tokens per turn? | Yes where the CLI gives figures; "n/a" elsewhere; no cost figure. |
| OQ8 | Switch per floor or per agent? | Per floor (`activityOn`), default on. |

## 9. Lines for `plan.md` and `CLAUDE.md` (for god to merge)

- `plan.md` 2.2: add module row `activity` ("Milestone 12, a struct owned by `Floor`: per-agent activity records from telemetry, turn edges and a tap on `Floor::log`; `plan-m12.md`").
- `plan.md` 2.3: add to the agent detail screen "Activity tab: timeline of turns, tool calls, messages, deliveries, files, guardrail events", mockup `activity.html`, milestone 12.
- `plan.md` 2.4: under `agents\<id>\` add `activity.jsonl` ("this agent's activity log, written by the app only; rotates at 10 MB, 3 older files (milestone 12)") and, at `.telemetry\events.jsonl`, "renamed to `events.1.jsonl` over 20 MB at agent start (milestone 12)"; add `activity.jsonl` to the files only the app writes.
- `plan.md` 2.5: "Milestone 12 adds the activity record (`plan-m12.md` 2.2) and the settings `activityOn`, `activityInputChars`."
- `plan.md` 3.3: "Milestone 12: the parsed telemetry keeps the hook time, `tool_use_id`, `duration_ms` and the error text; no new hook."
- `plan.md` 3.9, event log rotation: "The rotate-and-append function is shared with the activity log (milestone 12)."
- `plan.md` section 4, row 12: replace "not planned in detail yet" with "plan: plan-m12.md".
- `plan.md` section 5: add "### Milestone 12: agent activity log (Feature 20)" with a pointer to sections 3 and 4 of this file (12 tasks: M12-D01, M12-B01 to B05, M12-F01 to F03, M12-T01 to T03).
- `plan.md` section 6: add F20.1a-h, F20.2a-f, F20.3a-d, F20.4a-h, F20.5a-c from section 5.
- `plan.md` section 7: the rows of section 6 here.
- `CLAUDE.md` Specs: "Milestone 12 plan: `app\docs\plan-m12.md` (2026-11-16, no user review gate)."

Hand-off (no user review gate; starts when milestone 9 is done):
- Designer: M12-D01 (section 4).
- Backend Developer: M12-B01 and M12-B02 first; then M12-B03; then M12-B04; M12-B05 any time after M12-B02.
- Frontend Developer: M12-F01 after M9-F00; then M12-F02 (needs M12-D01), M12-F03.
- Tester: M12-T01 behind each backend task; M12-T02 after M12-F03 and M12-B04; M12-T03 last.
