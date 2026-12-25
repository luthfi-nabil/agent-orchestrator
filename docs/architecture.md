# Agent Monitor: architecture and pattern guide

For humans and agents who change the code under `app\crates\`. It describes the code as it is on 2026-11-15 (milestones 1 to 4 done, 5 in progress). Where this guide and `plan.md` section 2 differ, this guide is right about the code. Evidence and known debt: `architecture-review.md`.

## 1. Crate map

| Crate | Job | May depend on | Must not hold |
|-------|-----|---------------|---------------|
| `am-core` | Data types, file formats and rules of a floor: registry, messages, queue, board, memory, skills, settings, event log records, paths, atomic writes. Pure and synchronous. | nothing in the workspace | processes, threads, network, UI |
| `am-term` | Pseudo-terminal (PTY) sessions and the screen grid (`vt100`). Spawn, read, write, resize, kill, paste-then-Enter injection. | nothing in the workspace | floor logic, UI |
| `am-engine` | The running floor: sessions, providers, router, queue delivery, temps, board watching, clear flow. One thread, polling. | `am-core`, `am-term`, `am-media` (feature `media`) | Iced types, view formatting |
| `am-media` | Sound, picture and speech of the meeting recorder and voice input (milestone 10): devices, WAV, mixing, screen capture and MP4, the speech worker (`Speech`), the model store and download, the chunker. Feature `whisper`/`vulkan`/`cuda` brings whisper.cpp. No floor logic. | nothing in the workspace | floors, files of a floor, UI |
| `am-app` | The Iced window (binary `agent-monitor`) and the `hook` helper mode. | all three | business rules, floor file access |

Dependency rule: arrows point down this table only. Never add `am-app` or `am-engine` to `am-core` or `am-term`.

Inside `am-app` there is a second boundary:

```
screens\*.rs, app.rs, ui.rs, theme.rs   use only  model.rs + bridge.rs
engine_backend.rs, cmd.rs               the only files that build or read am_engine types
fake.rs, fake_mem.rs                    demo data behind the same Backend trait (AM_DEMO=1)
```

Commands: `bridge.rs` re-exports `am_engine::EngineCommand` (milestone 7, M7-B01); there is one command type, so the UI sends the engine's own commands. `cmd.rs` builds an engine command from UI types. Commands that only the adapter answers (terminal input, resize, watching, reading the log and the fleet file) are `Backend` methods, not commands. Provider PATH and login checks are done by `am_engine::provider_login` (M7-B02).

## 2. How state flows

```
 user click
    |
 screens\*.rs  --Message-->  app.rs App::update
                                |  am_engine::EngineCommand (+ floor id), re-exported by bridge.rs
                                v
                         Backend trait (bridge.rs)
                          |                 |
              engine_backend.rs          fake.rs (demo)
                          |  am_engine::EngineCommand
                          v
                 Engine (engine.rs)  one thread, all open floors
                          |
                 Floor::handle(cmd)        Floor::tick() every cfg.tick
                          |                    |
                          |     each tick:  update_runtime (telemetry, state, proof)
                          |                 advance_clear
                          |     each scan:  route_outboxes -> reconcile inboxes -> queue
                          |                 scan_spawn_requests, scan_agent_requests, scan_board
                          |                 try_deliver (type the next queue item if idle)
                          v
            am-core (rules + files)      am-term (PTY)
                          |
                 Floor::emit(EngineEvent)  -> FloorEvent { floor, event }
                          v
        engine_backend.rs poll(): map to model types -> bridge::EngineEvent
                          v
        app.rs Message::Tick (every 66 ms) applies events -> view() redraws
```

Rules that follow from this:

- The UI changes nothing itself. It sends a command and waits for the event that shows the new state.
- The engine sends the whole floor (`EngineEvent::Floor`) when anything changes, plus narrow events (`Queue`, `Board`, `Memory`, `Clear`, ...) for parts that are large or asked for on demand.
- Terminals are the one shortcut: the UI holds `Arc<PtySession>` and reads snapshots and writes keys with no round trip.
- Agents never call the app. They write files; the engine notices on the next scan.

## 3. The file protocol

Everything on disk is under `<project>\.agentmonitor\`. `am-core\src\layout.rs` names every path; `plan.md` 2.4 lists them.

- **One writer per file.** The app alone writes `registry.json`, `queue.json`, `inbox\`, `log.jsonl`, `identity.md`. An agent writes only inside its own folder, plus `tasks.json`. The orchestrator also writes `board.md`.
- **A message's life:** agent writes `agents\<id>\outbox\x.json` -> router validates, stamps id, sender, time and hops -> copy to the receiver's `inbox\`, original to `outbox\.sent\` (or `.failed\` with a reason) -> the receiver's queue gains or extends a `messages` item -> typed when idle -> filed in `inbox\.done\` when the turn ends.
- **The inbox is the truth, the queue is the order.** `reconcile_inbox` rebuilds queue items from inbox files every scan, so a crash loses nothing.
- **Files with several writers** (`tasks.json`, `~\.claude.json`): take the lock, re-read, apply only your change, write back. Never write a copy you read earlier.

## 4. Where each kind of change goes

| You want to | Put it in |
|-------------|-----------|
| Add a field to a file format, or a rule about it | `am-core\src\<format>.rs`, with `#[serde(default)]` and a unit test beside it |
| Add a new file or folder to the floor | a method on `FloorLayout` or `AgentLayout` in `am-core\src\layout.rs` |
| Add an event log kind | `EventKind` in `am-core\src\eventlog.rs` |
| React to something agents write | a `scan_*` method in its own engine module, called from `Floor::tick` |
| Add something the user can do | a variant of `EngineCommand` in `am-engine\src\api.rs`, one arm in `Floor::handle` that calls a method in the feature's module |
| Tell the UI something new | a variant of `EngineEvent` plus a plain view struct in `api.rs` |
| Support a new CLI | an adapter in `am-engine\src\provider_registry.rs` behind the `Provider` trait; facts go in `docs\spike-providers.md` |
| Change how text is typed into a terminal | `am-term\src\session.rs` (mechanics) or `am-engine\src\queue.rs` (when and what) |
| Change wording sent to agents | `am-engine\src\protocol.rs` |
| Add a screen | `am-app\src\screens\<name>.rs` + `Screen` variant + mockup in `design\` |
| Add a reusable widget or a colour | `am-app\src\ui.rs` or `theme.rs` |
| Record, transcribe or dictate (milestone 10) | `am-media` for the mechanics; `am-engine\src\media.rs` (app wide service: one recording slot, settings, models, speech worker), `voice.rs` (child of `media.rs`: voice input), `meeting.rs` (one per floor: recording and the final pass), `meeting_pass.rs`, `meeting_files.rs`, `meeting_notes.rs` (notes temp, proposals, cards); off build: `meeting_off.rs` |
| Realtime meeting assist (milestone 11) | `am-engine\src\live.rs` (the live pass: helper thread, pieces of both tracks, writes live lines), `assist.rs` (`struct Assist` on `Floor`: the assistant agent's life, brief, digest, stalls, refresh, backup, teardown), `assist_updates.rs` (what changed, the send rule, the queue item of kind `meeting`, question to the assistant), `assist_intake.rs` (the outbox file to `meeting`: checks, doubles, `suggestions.jsonl`, marks, `live` block); off build: `assist_off.rs`. Formats and rules in `am-core\src\assist.rs`. UI: `am-app\src\assist.rs` (state), `screens\assist.rs` (panel), `overlay.rs` + `screens\overlay.rs` (second window), `win.rs` (Windows calls) |
| Remote control bots (M28 / v0.2.3) | `am-engine\src\bots\` (`mod.rs`, `api.rs`, `service.rs`, `storage.rs`, `settings.rs`, `auth.rs`, `commands.rs`, `dispatch.rs`, `engine.rs`, `receipts.rs`, `transport.rs`, `telegram.rs`, `discord.rs`, `slack.rs`); UI: `am-app\src\bots.rs`, `fake_bots.rs`, `screens\bots.rs`, `screens\bots\access.rs`, `screens\bots\control.rs` |
| Convert engine data for display | a `map_*` function in `am-app\src\engine_backend.rs` |

## 5. Patterns to follow

### Commands
- A command is a plain enum variant with owned data. It never returns a value. The answer is an event.
- `Floor::handle` arms are one line: call a method. The method lives in the feature's module (`queue.rs`, `board.rs`), not in `floor.rs`.
- A command that fails calls `self.error("cannot <do what> <for whom>: {e}")` and changes nothing.
- A command that changes state logs one event: `self.log(EventKind::X, Some(agent), json!({...}))`.

### Events and views
- View structs in `api.rs` are plain data, cloneable, with no handles or paths to open.
- Mark a part dirty (`qdirty.insert(agent)`) and let `flush_queues` or `emit_view(false)` send it once per tick. Do not emit from inside a loop.

### Files
- Write with `fsutil::atomic_write` or `atomic_write_json`. Read with `fsutil::read_json`. Append to the log with `append_line`. No direct `fs::write` outside tests.
- Build paths from `FloorLayout`. No `join("agents")` in feature code.
- Every type saved to disk derives `Serialize, Deserialize`, uses `#[serde(default)]` on new fields and keeps unknown keys where the file is shared (`app.json` does).

### Queue
- Everything typed into an agent's terminal is first a `QueueItem`: user prompt, message batch, start brief, clear. Never call `inject_begin` from a feature.
- One item per turn. Delivery needs: session alive, agent ready and idle, nothing in flight, brief proven, user not typing, no permission prompt on screen (`can_deliver`).
- An item is `delivered` only after proof: hook, acknowledgement file or screen. No proof: retry once, then fail and pause the queue with the reason.

### Providers
- Ask the `Provider` trait; do not test `provider == "claude"` in floor code.
- Two levels: hooks (Claude Code: telemetry file) and screen (everyone else: quiet time and bottom rows). New behaviour needs an answer for both.
- No API key variables reach an agent (`env_to_remove`). Tokens and cost come from the CLI or show "n/a".

### Time and loops
- The engine is one thread. No blocking call in `handle` or `tick`: start slow work (login check, brief test) on a helper thread and poll its channel (`poll_login` is the model).
- Every timeout is a field of `EngineConfig`, so tests can shorten it.

### UI
- A screen is a function `view(app: &App) -> Element<Message>` plus small helpers. State for the screen is one struct on `App` or `Tab` (`QueueUi`, `BoardUi`).
- Per-tab state lives on `Tab` and is saved and restored on switch (`save_view`, `restore_view`).
- Sizes, spacing and colours come from `theme.rs` tokens (`SP_1`, `TS_XS`, `t.accent`).

### Errors
- `am-core`: return `am_core::Result`; build I/O errors with `Error::io(path, e)` so the path is in the message.
- `am-term`: `TermError`. `am-engine` internals: `Result<_, String>` is tolerated for now; the user-facing text goes through `self.error(...)`.
- `let _ =` is allowed only where failing is harmless and a comment says why (a kill on an exited process). Never on a write of user data.

### Tests
- A rule with no process: unit test in the same file (`#[cfg(test)] mod tests`).
- A flow through the engine: integration test in `am-engine\tests\<feature>_flow.rs`, driving a real shell in a PTY with a short `EngineConfig`.
- Adapter mapping: test in `engine_backend.rs`. UI state logic: test with `FakeBackend`.
- PTY suites are slow and flaky in parallel: run them with `--test-threads=1` before calling a failure real. Use a private `CARGO_TARGET_DIR`.
- Test names are sentences: `nothing_is_typed_while_the_agent_is_busy`.

## 6. Naming and size rules

- Crates `am-*`. Modules are one lowercase word named after the feature (`queue`, `router`). The same word is used in core and engine: `am-core\queue.rs` is the data and rules, `am-engine\queue.rs` is the behaviour.
- Commands are verb first (`QueueAdd`, `BoardMove`, `SetTemps`). Events are nouns (`Queue`, `Board`, `Clear`). View structs end in `View`.
- Methods: `scan_*` reads what agents wrote, `emit_*` sends an event, `poll_*` checks a helper thread, `try_*` may do nothing, `map_*` converts engine data to UI data.
- Agent ids are `String`; the orchestrator's id is `lead`.
- Every file starts with `//!`: what it does, the plan section, the acceptance codes (`F12.3`) or review item it answers.
- Comments explain why, not what.
- **Size:** a file stays under 1,000 lines, a function under 100. When a file would pass 1,000, split it by job before adding the feature. Four files are over 1,500 today (`floor.rs`, `app.rs`, `engine_backend.rs`, `fake.rs`) and `model.rs` is over 1,000: do not add to them; put new code in a new module and call it.
- New engine features own their state: a struct with its own fields, held by `Floor`, not new fields on `Floor` or `Runtime`.

## 7. How to add a feature

Example: "pause an agent when it passes a token budget" (milestone 5).

1. **Format and rule (am-core).** Add `budget.rs`: the settings fields, `usage.json` type, and a pure function `over_budget(usage, limit) -> bool`. Unit test it. Add `FloorLayout::usage()`. Add `EventKind::Budget` data shape.
2. **Behaviour (am-engine).** Add `budget.rs` with `struct Budgets` and `fn tick(&mut self, agents: &[AgentView]) -> Vec<BudgetAction>`. `Floor` holds one `Budgets`, calls it from `tick`, and applies the actions (pause the queue with a reason). Do not write this inside `update_runtime`.
3. **API (am-engine `api.rs`).** `EngineCommand::SetBudget { .. }`, a `BudgetView` on `FloorView` or an `EngineEvent::Budget`. One arm in `Floor::handle`.
4. **Flow test.** `am-engine\tests\budget_flow.rs`: set a small budget, feed telemetry, expect the pause, the log line and the event.
5. **Bridge (am-app).** The command already exists (one command type); add the view type to `model.rs` (or use the engine's view type straight, as the chat does), the mapping to `engine_backend.rs` (`poll`), and a minimal answer in `fake.rs` that matches on the engine's command.
6. **UI.** `Message` variants, a small `update_*` function, and the screen in `screens\guardrails.rs`, matching the mockup in `design\`.
7. **Docs.** `//!` header on each new file; a line in this guide's table if a new kind of change appeared; criteria in the test report.

Order matters: steps 1 to 4 can be built and tested with no UI; steps 5 to 6 can be built against `fake.rs` with no engine. That is what lets the Backend and Frontend Developers work in parallel.

## 8. Do and do not

Do:
- Keep `am-core` pure: a function that takes data and paths and returns `Result`.
- Send a command and wait for the event.
- Put everything typed into a terminal through the queue.
- Write files atomically, through `fsutil`, at paths from `layout`.
- Add a `serde(default)` to every new saved field and a test that an old file still loads.
- Log one event per state change.
- Start a new module when a feature has its own state.
- Cite functions by name in reviews and notes; line numbers move.

Do not:
- Import `am_engine` or `am_core` in a screen.
- Read or write a floor file from `am-app`.
- Put a rule in `engine_backend.rs` or `fake.rs` (detection, ordering, validation belong in the engine or core).
- Block the engine thread (no `sleep`, no waiting on a process in `handle` or `tick`).
- Write a whole file from a copy read earlier when the file has other writers.
- Branch on a provider's name outside `provider*.rs`.
- Pass or keep an API key in an agent's environment.
- Add to `floor.rs`, `app.rs`, `engine_backend.rs` or `fake.rs` when a new module would do.
- Discard an error on a write with `let _ =`.
- Commit (workspace `CLAUDE.md`).

## 9. Known debt (do not copy these)

Listed with fixes in `architecture-review.md` section 4:

- The view types of `model.rs` still mirror the engine's views (`map_*` in `engine_backend.rs`); the chat uses the engine's types directly. Removing the mirrors is hardening (review item 7).
- `Floor` state is shared by seven `impl Floor` blocks; `update_runtime` is 367 lines; `App::update` is 692.
- `fake.rs` re-implements engine behaviour.
- Engine errors are plain strings; `tracing` is unused.
- Test helpers (`tmp`, `cfg`, `project`) are copied across `am-engine\tests\`.

## 10. Meeting assist (milestone 11)

| Module (`am-engine`) | Owns |
|----------------------|------|
| `live` | `LivePass`: one helper thread per Realtime recording, talks to the engine through channels only. Cuts both tracks into 2 to 12 s pieces, one speech job per track, the echo hold, repeats, the behind rule (note above 20 s, skip above 120 s), mute. Output `LiveOut` (`Segment`, `Behind`, `Skipped`, `Failed`, `Stalled`, `Ended`). |
| `assist` | `Assist` on `Floor`: start and teardown of the assistant (a temp with `duty: "assist"`), brief, `digest.md`, login and brief checks, stall detection, "Start again", context refresh, backup provider, `AssistPause`. Called from `Floor::assist_tick`. |
| `assist_updates` | Takes `Meetings::take_live_news()`, builds the update with `core::send_decision` (Fast or Calm), types it as a `meeting` queue item, writes `turn` lines, handles `AssistAsk`. |
| `assist_intake` | Takes the assistant's outbox file addressed to `meeting` (called by `router.rs` before the message parse), refuses everything else it writes, writes `suggestions.jsonl`, `AssistMark`/`AssistClear`, keeps the `live` block of `meeting.json`. |

**Single writer of `transcript.jsonl`.** The live pass appends live lines while recording. At the stop, `begin_finish` stops the pass and `tick_finishing` waits for it to end (10 s limit) before the final pass replaces the file. Two writers never run at once. The same rule for `suggestions.jsonl`: only `assist_intake` and `assist_updates` (turn lines) write it, both on the engine thread.

**Duty exemptions.** An agent with `duty: "assist"` (`AgentRecord::is_assist()`) is not counted in the temps cap or `running_temps`, runs outside the temps switch, is exempt from token budgets and not counted to the floor budget (`budget.rs`), and from the breaker rules `loop`, `repeat` and `spend` (`breaker.rs`, `guard.rs`); only `storm` applies and it calls `assist_storm`. The name `meeting` is reserved as an address and agent name. The assistant may write only to `meeting` (no spawn or agent requests, no mail to agents or the user).

**The overlay window boundary.** The suggestions window is a second window of the `iced::daemon` in `am-app` only. It draws from `app.media.assist` (the same state as the panel) and sends the same `MediaCmd::AssistMark`. The engine knows nothing about it: its place lives in `app.json` key `overlay`, written by the UI (`overlay.rs::save_place`, other keys kept). The engine's `TabStore::save` writes back only the `extra` keys it changed itself, so it never overwrites `overlay`. The one Windows call is in `win.rs` (`cfg(windows)`, no-op elsewhere).

**Without `media`.** `assist_off.rs` has the same `impl Floor` entry points as `assist.rs` and `assist_intake.rs`; commands answer `AssistEvent::Refused("built without recording")`, ticks do nothing.

## 11. Remote control bots (M28 / v0.2.3)

The Telegram, Discord, and Slack remote-control bots run **in-process** inside `am-engine` (there is no separate Windows service or IPC boundary in v0.2.3).

- **Threads and runtime (`bots/mod.rs`, `bots/service.rs`):** `BotHub` owns the app-wide control lane (`BotCommand` / `BotEvent`, bounded channel of 128). `BotHub::start` spawns a dedicated `bot-storage` thread (`service::run`) which is the single owner of bot storage and credentials, and a `bot-network` thread running a Tokio `current_thread` runtime for the async platform adapters (`telegram.rs`, `discord.rs`, `slack.rs`). Neither `bot-network` nor Iced touches floors or the keyring directly.
- **Credential boundary (`bots/api.rs`, `bots/storage.rs`):** Credentials typed in masked Iced fields (`plain_input(...).secure(true)`, excluded from undo history) travel to the engine in `BotSecret` (no `Clone`, `Display`, or `Serialize`, `[redacted]` in `Debug`, zeroed on `Drop` via `black_box`). `storage.rs` wraps `Arc<dyn SecretStore>` under accounts `bot/{platform}/{id}/{token|app}` and `bot/local/{hash}/hmac`. These slots are never registered in `AppState.secret_names` and are unreachable through `am-helper`, agent environments, logs, or replies. **Known limitation (AMN-205):** on Windows, `SecretStore` uses Windows Credential Manager, which follows the caller's logon session; another program running as the same Windows user can read Credential Manager on purpose. The `Arc<dyn SecretStore>` trait boundary is preserved so an isolated service can be added later.
- **Sealed storage and audit (`bots/storage.rs`):** Under `%APPDATA%\AgentMonitor\bots\` (rejecting relative paths, symlinks, and `.agentmonitor` paths; protected by exclusive `fs4` lock `owner.lock`), `connections.json` stores cards, grants, cursors, replay `seen` keys, sessions, and reply routes wrapped in `Signed { version: 1, state, mac }` with HMAC-SHA256 (`subtle::ConstantTimeEq`). Corrupt, tampered, or future-version files fail closed (`Invalid bot storage`). `audit.jsonl` (1 MiB rotating, 3 backups) records every admission and rejection before replies; audit write failure halts admission.
- **Zero-work local commands vs. queue submissions (`bots/commands.rs`, `bots/engine.rs`, `bots/receipts.rs`):** Read-only commands (`/projects`, `/use`, `/agents`, `/agent`, `/board`, `/limits`, `/usage`, `/queue`, `/help`) and `/cancel` read a monotonic-stamped RAM snapshot from `Bridge` without writing to any PTY or creating queue/job work. Write commands (`/send`, `/ask`, `/summary`) are operator-only, enforce a 4,000 UTF-8 byte cap and input screening, and enqueue `QueueItem::prompt(QueueSource::User, wrapped)` with `Delivery::Idle` (never `Steer`, `top`, `prd_id`, or permission-prompt bypass). US-6 reply routing hooks `finish_agent_post` after `chat_append` (excluding `chat_mirror_done`), requiring an exact 32-hex `in_reply_to`, matching project/agent/instance, live `Delivered` proof, and active operator grant, consuming the route atomically (`Phase::Closed`).
