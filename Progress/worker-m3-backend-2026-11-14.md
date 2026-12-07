# worker-m3-backend, 2026-11-14

Milestone 3 backend (Features 4 and 5). Status: done, tests, clippy `-D warnings` and fmt green.

## Tasks

| Task | Result | Where |
|------|--------|-------|
| M3-B01 `tasks.json` model, lock, ticket keys, prefix, assignee kept on done | PASS | `am-core/src/board.rs`, `am-engine/src/board.rs` |
| M3-B02 `board.md`: read for all, only `lead` writes, other edits reverted and logged | PASS | `am-engine/src/board.rs` |
| M3-B03 `humanQA`: open asks, answer on the card, answer sent to the asking agent | PASS | `am-engine/src/board.rs` |
| Generated PROTOCOL.md text for agents | PASS | `am-engine/src/protocol.rs` |

Tests: 12 unit tests in `am-core/src/board.rs`, 1 in `am-engine/src/board.rs`, 9 integration tests in `am-engine/tests/board_flow.rs` (keys and counter restart, user create and move, assignee restored, bad file, plan revert, question round trip with options, ask from a gone agent, prefix change, protocol text).

## Behaviour (decisions)

- `tasks.json` accepts `[cards]` or `{ "tasks" | "cards" | "items": [cards], ...other }`; the shape is kept on save. A new file is `{"tasks": []}`. Unknown fields on cards and entries are kept. Status is read leniently (`In Progress` is `doing`; unknown becomes `todo`).
- Normalised whenever the file changes (scan every 5 ticks, about 250 ms): cards without `id` get `<prefix>-<n>`; the counter (`settings.json` `nextTicket`) always passes the highest existing number; a later duplicate key is re-keyed; a missing `askedAt` is filled. All under `tasks.json.lock` (re-read, apply, atomic write).
- Assignee: the app never clears it. If a writer drops it on a `done` card, the previous assignee is put back (logged `board`).
- Key prefix: `SetKeyPrefix` (2-6 letters or digits, starts with a letter). Old keys never change; the counter continues.
- Asks: an entry with no `a` is open on any card status except `done`. Recipient = `from`, else card assignee, else `lead`; a gone or archived agent falls back to `lead`.
- Answer: saved in the entry (`a`, `answeredAt`, `chosen`, and `answerMessage` = id of the inbox message). The message is from `user`, act `inform`, `work` = card key, so it rides the M2 queue (wake when idle, one confirmed delivery). The app does not move the card out of `blocked`; the agent does (PROTOCOL says so).
- `board.md`: the app keeps the last accepted text in `.agentmonitor/.board.md.approved`. A change is attributed from hook telemetry (a Write/Edit/MultiEdit, or a Bash/PowerShell write, naming `board.md`). Another agent's write is reverted, the rejected text is kept in `.agentmonitor/board-rejected/`, the agent and `lead` get an app message, log kind `plan-revert`. A change with no foreign write seen is accepted (lead or the user). Without hooks (generic providers) a revert happens only when exactly one such agent is busy and `lead` is not. The app cannot stop the write, only undo it.
- New log kinds: `board`, `ask`, `answer`, `plan-revert`.

## API for the frontend (`am-engine`, `api.rs`)

Commands (`EngineCommand`):
- `BoardCreate { title, status, assignee: Option<String>, priority: Option<i64>, deps: Vec<String> }`
- `BoardMove { card, to: Status }` (Status is `am_core::board::Status`: Todo, Doing, Blocked, Done)
- `BoardEdit { card, patch: CardPatch }` (`CardPatch { title, assignee: Option<Option<String>>, priority: Option<Option<i64>>, deps }`)
- `SetKeyPrefix(String)`
- `AnswerAsk { card, index, text, chosen: Vec<usize> }` (`index` = position in the card's `humanQA`; text may be empty when options are chosen)
- `Refresh` now also re-sends the board and the plan.

Events (`EngineEvent`):
- `Board(Box<BoardView>)`: `{ cards: Vec<Card>, key_prefix, next_ticket, asks: Vec<AskView>, open_asks, error: Option<String> }`. Sent at floor open, on any change to `tasks.json`, after commands, and when an answer's delivery state changes. `asks` lists every question of every card: open ones first (oldest first), then answered (newest first). Filter by `AskView.agent` for an agent's tab; `open_asks` is the badge.
- `AskNew(AskView)`: a new open question appeared (not sent for the ones present at open).
- `Plan(PlanView)`: `{ text, reverts: Vec<PlanRevert { time, agent, kept_at }> }`. Sent at open and when `board.md` changes or an edit is reverted.
- `AskView`: `{ card, card_title, card_status, index, agent, from, q (markdown), options: Vec<AskOption{label, detail}>, recommended, multi, asked_at, answer, answered_at, chosen, delivery: Option<AnswerDelivery> }`. `AnswerDelivery`: `Queued | Delivered | Cancelled | Failed(reason)`.
- Card types are in `am_core::board` (`Card { id, title, status, assignee, priority: Option<serde_json::Value>, deps, human_qa: Vec<HumanQa>, extra }`).

Notes for the frontend:
- `am-app/src/engine_backend.rs` now ignores `Board`, `AskNew` and `Plan` (a match arm keeps it compiling); map them into the UI model there.
- The user cannot edit `board.md` from the app (read only panel). Hand edits by the user while an agent without hooks is the only busy one could be reverted; the text is kept in `board-rejected/`.
- Message to the frontend agent was not sent (worker-m3-frontend not on the floor list); this file is the hand-off.

## Not done / open

- No UI wiring (frontend). No real Claude run (per brief). Delivery proof label (`hook` or `screen`) is not on `AskView`; `delivery` only says queued, delivered, cancelled or failed.
