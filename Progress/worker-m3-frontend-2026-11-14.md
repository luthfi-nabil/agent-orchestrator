# worker-m3-frontend: 2026-11-14

## Done (M3-F01, M3-F02, Features 4-5 UI)
- `Screen::Board`, `Screen::Plan`, `Screen::Ask` in `am-app`; sidebar items with open-card count and the "? n" ask badge; tab-bar ask badge now reads `board.open_asks()`.
- `screens/board.rs`: four columns, cards (key, priority, assignee, deps, ask flag), ← → move buttons, detail pane (title edit, Status / Assignee / Priority lists, deps links, questions, history from the questions), assignee filter, text filter, "Show older done cards", New card dialog (next key shown, unknown dep keys refused), ticket prefix dialog (2-6 chars, starts with a letter).
- `screens/plan.rs`: `board.md` read only, Rendered / Source switch, banner naming lead as the only writer, "Ask lead to change…" (opens the compose dialog to lead), refused-edits list, empty and no-orchestrator states.
- `screens/ask.rs`: open asks oldest first, answered history, search, markdown question, options (single / multi, suggested tag), quick replies, answer box (Ctrl+Enter sends), answered view with delivery state, empty state.
- `screens/md.rs`: small markdown renderer (headings, lists, quotes, fenced code; inline marks stripped).
- Model: `BoardData`, `CardView`, `AskItem`, `PlanData` on `FloorSnapshot`. New `EngineCommand`s: `BoardCreate/Move/Edit`, `SetKeyPrefix`, `AnswerAsk`.
- Real engine path (`engine_backend.rs`): maps `EngineEvent::Board` / `Plan` into the snapshot and the five commands onto `am_engine::EngineCommand` (worker-m3-backend's `api.rs`). Compiles; not exercised against a live `tasks.json` by a test.
- `app\.gitignore`: added `target-*/`.
- Checks: `cargo test -p am-app` 35 pass (new: md parsing, prefix rules, priority labels, board create/move keeps assignee, answer round trip), clippy -D warnings, fmt clean. Screenshots checked (demo backend, dark): board, board with detail, new card dialog, plan, ask me.

## Runs on the demo backend only
- Everything under `AM_DEMO=1` uses `fake.rs` seed data (cards, asks, plan). Demo answers go to "queued" and unblock the card at once.
- History in the card detail is built from the card's questions; the log.jsonl events (decision 4) are not read by the UI yet.
- Not done: raw JSON view in the card detail, "tasks.json changed on disk" notice (the real engine just re-sends the board), write/preview tabs in the answer box (one editor), light theme not screenshotted.

## Dev aids
`AM_VIEW=board|plan|ask|newcard|card` (card opens APP-18, demo only).

## Next
Tester M3-T01 against the real engine; Reviewer. Wire card history to the event log when the engine exposes it.
