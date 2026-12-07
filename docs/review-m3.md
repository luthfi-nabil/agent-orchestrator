# Review: Milestone 3 (Features 4-5: task board, plan board, Ask me)

Reviewer (worker-m3-review), 2026-11-14. Read-only review against `CLAUDE.md` Features 4-5 and `docs\plan.md` milestone 3 (M3-B01..B03, M3-F01..F02, M3-T01). Read first: `docs\test-report-m3.md`. Code read: `am-core/src/board.rs`, `am-engine/src/board.rs`, the board wiring in `floor.rs` and `protocol.rs`, and the Board / Ask / Plan handling in `am-app` (`app.rs`, `screens/ask.rs`, `screens/plan.rs`). M4 code (memory, skills) was not reviewed. No product code changed. Nothing committed.

## Verdict: APPROVE WITH FIXES

The design is sound: one locked read-modify-write path for app writes (`with_board`), lenient parsing that keeps the shape and unknown fields, keys that only grow, assignee kept on `done`, asks routed to a live agent with a fallback to `lead`, and the answer sent as a normal queued inbox message. The plan board guard is a best-effort heuristic, which is what the plan asks for. Two must-fix items, both about the BUG-M3-1 fix that is in progress in the working tree.

## Checks (private `CARGO_TARGET_DIR`, working tree at about 15:40)

- `cargo clippy --workspace --all-targets -- -D warnings`: first run failed to compile (`am-app/src/fake.rs:1255`, missing field `proof` in `AskItem`, work in progress by another agent); **second run about 10 minutes later: clean.** Re-run once more right before commit, since the tree is still moving.
- `cargo test --workspace --no-fail-fast`: see "Test run" at the end.
- `#[ignore]` on the BUG-M3-1 test in `board_extra.rs` is already removed in the working tree.

---

## Must fix before commit

### M3-R1 (medium) — FIXED 2026-11-14: the BUG-M3-1 fix misses a stale write when the agent did not write `askedAt`
- **Where:** `am-core/src/board.rs:310-315` (`normalize` stamps a missing `askedAt` with *now*), `:337-377` (`answers_map` / `restore_answers` key on `(card, askedAt, q)`), called from `am-engine/src/board.rs:72-79`.
- **Scenario:** (1) an agent adds an ask without `askedAt` (PROTOCOL.md asks for it, but agents leave fields out); (2) the app stamps `askedAt = T1` on the next scan; (3) the user answers, saved under key `(AMN-1, T1, q)`; (4) the agent writes the file back from its own copy, which has no `askedAt` and no answer; (5) `normalize` runs before `restore_answers` and stamps `T2`; the key no longer matches, the answer is not restored and the ask is open again. This is the BUG-M3-1 failure mode, for the most likely kind of agent.
- **Fix:** match a saved answer by `(card, q text)` when `askedAt` differs or was just stamped (restore first, then stamp; or keep the stamped `askedAt` per `(card, q)` so a re-stamp reuses `T1`). Add a test: ask without `askedAt`, answer, write the original file back, answer still there.

### M3-R2 (medium) — FIXED 2026-11-14: a stale write that drops an app-assigned key gives the card a new key; assignee and answer are both lost
- **Where:** `am-core/src/board.rs:289-309` (`normalize`), `:322-334` (`keep_assignees` by key), `:359-377` (`restore_answers` by key).
- **Scenario:** an agent adds a card with no `id`; the app assigns `AMN-4` (and later the user answers its ask, or the card goes `done` with an assignee). The agent writes back its own old copy with no `id`. `normalize` assigns `AMN-5`. Every keyed memory (`assignees`, `answers`) misses; the board shows a new card `AMN-5`, the answer is gone, messages already sent with `work: AMN-4` point to a key that no longer exists. Same root cause as BUG-M3-1 (stale whole-file writes), so the fix for BUG-M3-1 is incomplete without it.
- **Fix:** before assigning a new key to a key-less card, match it against cards of the previous read that had a key, by title (and by `humanQA[0].q` when present); reuse the old key when exactly one matches. Log `rekey-restored`. Test it next to the BUG-M3-1 test.

---

## Later (log as tasks; not blocking)

| # | Sev | Where | Problem / scenario | Fix |
|---|-----|-------|--------------------|-----|
| M3-R3 | low-med | `am-engine/src/board.rs:126` | After `with_board` saves, `last_raw` is set from a **second** read of the file. If an agent writes between the save and that read, `last_raw` holds the agent's text but the emitted view is the older board; the next scan sees "unchanged" and skips it. The agent's new card gets no key, its ask is not announced, the UI is stale until some other change. | Set `last_raw` to the exact text `with_board` read or wrote (return it from `with_board`). |
| M3-R4 | low-med | `am-engine/src/board.rs:464-491, 522-545` | Plan-board touches never expire (the `Instant` is stored, never read) and the match is a substring: `touches_plan` fires for `dashboard.md`, `onboard.md`, or any Bash line with `>` that names `board.md` (`grep x board.md 2>/dev/null`). A stale touch from agent X makes a later hand edit by the **user** (no touch) be reverted and blamed on X, and X and `lead` get "your edit was undone" messages. | Expire touches after one or two scans; match the file name as a path component (`/board.md` or `board.md` at the start, end of token); drop `>` when it is a `2>`/`>/dev/null` redirect. |
| M3-R5 | low-med | `am-app/src/app.rs:1450-1468`, `am-engine/src/board.rs:395` | An answer is addressed by `(card, index)` only. If an agent inserts or removes a `humanQA` entry while the user is typing, the index now points at another question and the answer is saved on, and sent as the answer to, the wrong question. | Send the question's `askedAt` (or a hash of `q`) with `AnswerAsk`; the engine refuses when it does not match the entry at `index`. |
| M3-R6 | low | `am-engine/src/board.rs:432-455` | If `deliver` fails, the answer is saved on the card but never sent; the ask is "answered" so it cannot be answered again, and there is no resend. The agent never learns the decision. | Keep `answer_message: None` as "not sent", show "not sent" on the Ask screen with a Resend button, or retry on the next scan. |
| M3-R7 | low | `am-app/src/app.rs:1453-1461` | `AskSend` removes the typed text and picks before the engine confirms. A refused answer (lock timeout "tasks.json is locked", file error) loses what the user typed. | Keep the draft until the board shows the answer saved; clear it then. |
| M3-R8 | low | `am-core/src/board.rs:407` | `create` calls `normalize(prefix, next, "")`: any question added by an agent since the last scan gets `askedAt: ""`. That sorts first, and "" is the answer key (see M3-R1). | Pass the real time. |
| M3-R9 | low | `am-engine/src/board.rs:574-617` | An agent that keeps rewriting `board.md` gets one revert plus two messages (to it and to `lead`) per scan; no back-off. | Rate-limit revert messages per agent (for example one per minute), still revert each time. |
| M3-R10 | low | `am-core/src/board.rs:56-59` | An unknown status word (`review`) is shown as `todo` and the next app save writes `todo`: the agent's word is lost silently. | Keep the original word in `extra` (or log it) when it does not parse. |
| M3-R11 | info | Tester minor findings | New card always `todo`; `deps` not editable from the UI; mockup items not built (raw JSON view, "changed on disk" notice, Write/Preview tabs, card history from `log.jsonl`). | Track as UI follow-ups; none breaks F4/F5. |

## Criteria check (code read, on top of the test report)

| Code | Verdict | Note |
|------|---------|------|
| F4.1 kanban in JSON, app keys | PASS with M3-R2, M3-R3 | |
| F4.2 assignee kept after done | PASS with M3-R2 | key churn defeats it |
| F4.3 plan board only `lead` writes | PASS (best effort) with M3-R4 | cannot be enforced without hooks; behaviour is as planned |
| F5.1 ask on blocked card, Ask me tab | PASS | |
| F5.2 answer saved and sent | PASS after M3-R1, M3-R2; M3-R5, M3-R6 later | |

## Test run

Full run (`--no-fail-fast`, parallel, other agents building at the same time): am-app 39, am-core 68 + 22 + 1, am-engine unit 52, `board_extra` 13 (BUG-M3-1 test no longer ignored, passes), `board_flow` 9, `floors` 9, `memory_skills` 6, `queue_flow` 8, am-term 10: all pass. `engine_extra` (3), `engine_flow` (4) and `provider_wiring` (3) failed, all on the 25 s wait timeout (`engine_extra.rs:100`). Re-run each alone with `--test-threads=1`: **23/23, 14/14, 13/13 pass.** Same load-flakiness the Tester reported; not an M3 regression. Later: make those waits load-tolerant (longer timeout, or run the PTY suites serially in CI).

Note: the BUG-M3-1 test passes because it writes back a copy that *has* `askedAt` and the original key. M3-R1 and M3-R2 are the cases it does not cover.

## Fix note (worker-m3-rfix, 2026-11-14)

M3-R1 and M3-R2 FIXED. `am-core/src/board.rs`: new `card_sigs` and `reuse_keys` (a key-less card gets its old key back when exactly one earlier card matches by title, and by first question when present); `restore_answers` now matches a question with no `askedAt` by card key and text and gives back the saved `askedAt`. `am-engine/src/board.rs` `scan_tasks` order: `reuse_keys`, `restore_answers`, `normalize`, `keep_assignees`; the engine keeps signatures in `BoardState.sigs`. Tests: core `m3_r1_*`, `m3_r2_*` (3), engine `board_extra` `m3_r1_*`, `m3_r2_*`. Workspace tests (serial), clippy `-D warnings`, fmt: green.
