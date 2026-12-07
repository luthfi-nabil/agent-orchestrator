# Test report, milestone 3 (Features 4 and 5)

Tester: worker-m3-test, 2026-11-14. Checked on the **real engine** (`EngineHandle` on scratch floor folders with a plain shell as the fake agent; `EngineBackend` for the am-app mapping). The demo backend (`AM_DEMO`) was not used for any verdict. No real Claude runs.

## Result

**18 PASS, 1 FAIL (BUG-M3-1), 4 NOT TESTED.** Floor state of the shared tree while testing: M4 work in progress (memory/skills) broke `clippy` and one M4 test; see "Checks".

## New tests (added by the Tester)

- `crates/am-engine/tests/board_extra.rs`: 13 tests (12 pass, 1 `#[ignore]`d for BUG-M3-1).
- `crates/am-app/src/engine_backend.rs`, `m3_board_plan_and_asks_map_to_the_snapshot_and_commands_round_trip`: 1 test (pass).
- Existing M3 tests by the backend developer (`board_flow.rs`, 9 tests, `am-core/src/board.rs` unit tests) re-run: all pass.

## Criteria

| Code | Criterion | Verdict | How checked |
|------|-----------|---------|-------------|
| F4.1 | Kanban todo/doing/blocked/done stored as JSON | PASS | fake agent writes `tasks.json` (object and bare-array shapes, words like `WIP`, `On hold`, `Closed`, unknown status): all land in the 4 columns, shape and unknown fields kept (`f4_1_a_bare_array...`, `f4_1_statuses...`) |
| F4.1 | App assigns ticket keys `AMN-1`... | PASS | keys given to key-less cards; sequence continues after app restart (`board_flow`); duplicate key re-keyed, counter passes the highest (`f4_1_duplicate_keys...`); refused create burns no number |
| F4.1 | Prefix setting | PASS | `SetKeyPrefix("inv")` -> `INV`, old keys unchanged, `1x` refused (`board_flow`); mapped to `ticket_prefix` in the UI snapshot (am-app test) |
| F4.1 | User create / move / edit from the UI | PASS | `BoardCreate/Move/Edit` on the engine and through `EngineBackend`; edit sets and clears assignee and priority; empty title and unknown card give an `Error` event |
| F4.1 | Bad `tasks.json` | PASS | half-written file reports `error`, last good board stays, recovers (engine test, am-app test) |
| F4.2 | Assignee kept after done | PASS | user move to done and back (`f4_2_assignee_survives...`); agent drops the assignee on a done card, app restores it (`board_flow`) |
| F4.3 | `board.md` readable by all | PASS | `Plan` event on open and on change; reaches `FloorSnapshot.plan` (am-app test) |
| F4.3 | Only the orchestrator writes it | PASS (limits below) | hook-attributed Write by `ann`: reverted, rejected text kept, log `plan-revert`, `ann` and `lead` messaged (`board_flow`); Bash append naming `board.md`: reverted (`f4_3_a_shell_write...`); write to another file: no revert; hand edit with no agent seen: accepted and shown |
| F4.3 | Plan board read only in the UI | PASS | no edit command exists; panel has only "Ask lead to change..." (code read of `screens/plan.rs`) |
| F5.1 | Open ask shown with badge | PASS | `Board.asks` / `open_asks`; ask on a done card is not open; open first, oldest first; missing `askedAt` stamped; maps to `AskItem` with options, recommended, agent (am-app test) |
| F5.1 | Ask routing | PASS | `from` agent, else assignee, else lead; gone or archived agent falls back to lead (`board_flow`, `f5_2_ask_from_an_archived_agent...`) |
| F5.2 | Answer saved on the card | PASS | `a`, `answeredAt`, `chosen`, `answerMessage`; option picks use the label; multi picks joined `A; C`; free text wins next to a pick |
| F5.2 | Answer sent to the asking agent | PASS | inbox message from `user`, `work` = card key, one per answer, `AnswerDelivery` Queued/Delivered mapped to `AskDelivery` |
| F5.2 | Bad answers refused | PASS | empty, option out of range, two picks on a single question, question index out of range, unknown card, second answer: each gives an `Error`, nothing saved |
| F5.2 | Answer survives later file writes | **FAIL** | BUG-M3-1 |
| Protocol | Generated PROTOCOL.md names the board, `humanQA`, `board.md` rules | PASS | `board_flow` |
| Log | `board`, `ask`, `answer`, `plan-revert` log kinds | PASS | `board` and `plan-revert` asserted; `ask` and `answer` written in code, not asserted separately |
| am-app | `engine_backend.rs` mapping | PASS | priority clamp 1..3, non-number priority -> none, status words, deps, options, recommended, delivery, error, plan text, `ticket_prefix`, `next_ticket` |
| Quota | Provider quota < 90% | PASS | Claude 5 hour 29% at start |

### NOT TESTED

- Answer typed into a **live** agent terminal when idle (needs a real CLI; the engine test only checks the inbox message and queue state). Covered by M2 queue tests with a shell.
- Delivery `Failed(reason)` and `Cancelled` states for answers (queue paths are tested in M2; no M3 test forces them).
- Real Iced rendering of the Board, Plan and Ask screens (no GUI driver; the frontend checked screenshots on the demo backend only). UI logic (`md.rs`, prefix rules, dialogs) has unit tests from the frontend.
- Revert of a `board.md` write by an agent **without hooks** (generic providers): only the single-busy-agent heuristic exists; not exercised.

## Bugs

### BUG-M3-1 (medium): an agent re-saving `tasks.json` from an old copy erases the user's answer
Steps: (1) card AMN-1 `blocked` with an open `humanQA` entry in `tasks.json`; (2) user answers in the app (engine saves `a`, `answeredAt`; message goes to the agent); (3) an agent writes the whole file back from its earlier copy (no `a`); (4) the answer is gone from disk and the ask is open again (`open_asks` rises, the UI shows it unanswered; the answer message is already in the agent's inbox).
Test: `board_extra.rs::f5_2_answer_survives_an_agent_writing_back_a_stale_copy_of_the_file` (`#[ignore]`d so the suite stays green; remove the ignore when fixed).
Expected, suggested: the app keeps a copy of answers it saved (like it does for assignees) and restores `a`/`answeredAt`/`chosen` on a card question with the same `askedAt`; or PROTOCOL.md tells agents to re-read before writing (it may already; the app should not depend on it).

### Minor findings (no ticket needed)

- `BoardCreate` from the UI always creates in `todo`; the engine command takes a status but `am-app` fixes `Todo`. The New card dialog has no column choice.
- `BoardEdit` from am-app cannot edit `deps` (always `None`), although the engine supports it. Deps are editable only by agents.
- `AskView.from` and the delivery proof label (`hook` / `screen`) are not mapped; the Ask screen shows only queued/delivered/cancelled/failed.
- `cargo fmt --all` (run by the Tester) reformats every file of the shared tree, including other agents' in-progress files; no logic changed.

## Mockup features not built (from the frontend note, confirmed against `design\*.html`)

- Raw JSON view in the card detail (`board.html`).
- "tasks.json changed on disk" notice (`board.html`; the engine just re-sends the board).
- Write / Preview tabs in the answer box (`ask-me.html`; one editor).
- Card history from `log.jsonl` (the detail builds history from the card's questions only).
- Light theme of the new screens not screenshotted (frontend note).

## Checks (private `CARGO_TARGET_DIR=target-m3t`)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: **fails only on `am-core/src/memory.rs` (M4, another agent's file in progress): `clippy::manual_strip` twice.** With `-A clippy::manual_strip` the whole workspace, including all M3 code and tests, is clean.
- `cargo test --workspace --no-fail-fast`: all M1-M3 suites pass (am-app 36, am-core 67 + 22 + 1, am-engine unit 52, `board_extra` 12 + 1 ignored, `board_flow` 9, `floors` 9, `provider_wiring` 13, am-term 10). Failures seen:
  - `memory_skills::clear_asks_for_the_summary_first_then_resets_and_stamps_when_untouched`: M4 in progress, not M3.
  - `engine_flow` and `queue_flow` (M2) failed in some runs and passed in others; each passes when rerun alone or with `--test-threads=1` (`queue_flow` 8/8, `engine_flow` 14/14, `engine_extra` 23/23). They time out under CPU load while other agents build at the same time. Flaky under load, not an M3 regression.

## Dev note

`HEAD` moved during the run (a commit landed). Results are for the working tree at about 2026-11-14 15:30.

## Fixes (worker-m3-backend, 2026-11-14)

- **BUG-M3-1: FIXED.** The engine remembers every saved answer (card key, `askedAt`, question text). When a write from an old copy of `tasks.json` leaves a matching question open again, the answer (`a`, `answeredAt`, `chosen`, `answerMessage`) is put back on disk and logged (`board`, `restored`). A question whose text changed counts as new and is not restored. The answer is remembered at the moment it is saved, before the next scan. `f5_2_answer_survives_an_agent_writing_back_a_stale_copy_of_the_file` is un-ignored and passes; unit test `a_stale_copy_cannot_erase_a_saved_answer` added (`am-core/src/board.rs`).
- **Minor: UI create can pick a column: FIXED.** New card dialog has a Column list; `BoardCreate` carries the status (bridge, engine backend, demo backend).
- **Minor: UI can edit deps: FIXED.** Card detail has a "Depends on" text field with Save; keys must exist and differ from the card (error shown otherwise); `BoardEdit` carries `deps`. Test `m3_create_in_a_column_and_edit_deps`.
- **Minor: delivery proof label: FIXED.** The queue item records its proof (`hook`, `screen`, `ack`) when delivered (`QueueItem.proof`); `AskView.proof` and `AskItem.proof` carry it; the Ask screen shows "(proof: hook)" after the delivery line. Shows nothing while queued or when the finished queue item was already trimmed.
- **Minor: `AskView.from` not mapped: NOT FIXED** (not requested; `agent` already names the receiver).
- Checks after the fixes (private target dir): `cargo fmt --all --check` clean, `clippy --workspace --all-targets -D warnings` clean, am-core 68 + 22 + 1, am-engine 52 + `board_extra` 13 + `board_flow` 9 + M2 suites, am-app 44, all pass.
