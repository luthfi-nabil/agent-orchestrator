# Review: M18 (remove archived agents) + M19 (stuck outbox messages)

Reviewer: m18-m19-reviewer (claude-opus-5-5), 2026-11-25, card AMN-21. Read-only: I read the code (`git diff` plus the two untracked test files) and did not build or run it.

## Verdict: **MERGE-READY**

No MUST-FIX. Every acceptance criterion is met. The four SHOULD-FIX items are small, but fix them before relying on M19 day to day. #1 can change the meaning of message text. #2 and #3 can cause message floods or wake loops.

## Acceptance criteria

| AC | Result | Notes |
|---|---|---|
| M18 AC-1 command & guards | PASS | `Floor::remove_agent` (`am-engine/src/floor.rs:470`) refuses lead, unknown and non-archived agents with `floor.agent_remove` before touching anything. `EventKind::Remove` is added; its activity tap is `NotShown`. |
| M18 AC-2 cleanup & persistence | PASS (see S3) | The registry record and `agents/<id>/` are removed. Cleanup matches `remove_temp` and adds breaker, limits, budget and telemetry cleanup. The queue drop is logged before the folder is deleted, so no activity file is written back into the folder afterwards. `emit_view(true)` and the log entry are there. `tasks.json` is untouched. The persistence test reopens the floor. |
| M18 AC-3 UI | PASS | A danger **Remove** button sits next to Restore in the floor archived row and the detail header, and is hidden for lead. The confirm dialog wording is correct. Cancel uses `CloseModal`. `RemoveGo` closes the modal, clears selection and `restart_pending`, and leaves Detail. It goes to `Screen::Agents`: there is no `Screen::Floor`, and editing is a modal. The composer banner was not changed (N4). |
| M18 AC-4 fake backend & tests | PASS | The fake backend removes only archived non-lead agents. Engine tests cover removal, folder deletion, persistence across a restart, and refusal for active, lead and unknown agents. The app has tests for the modal flow and for the fake backend's guards. |
| M19 AC-1 tolerant escapes | PASS (see S1) | `from_str_tolerant` tries a strict parse first, so valid JSON is unchanged. If the repaired text also fails, the original error is returned. Edge cases: `\uXXXX` and invalid `\u`, a trailing backslash at the end of the text, and `\"`/`\\`/`\/` are all handled. The same function is used for messages, spawn requests and agent requests. |
| M19 AC-2 bounce | PASS (see S2, N2) | `fail` sends a bounce through `bounce_to_sender`. It is never sent to app/user, unknown, archived or full-queue senders. A temp `done` that is being torn down uses `fail_quiet`, so it gets no bounce. `refuse_message` sends a bounce unless sender == recipient. No loop is possible: bounces come from `agent-monitor`, which is never bounced to, and a full queue is skipped. |
| M19 AC-3 audit | PASS | I checked `route_outboxes`, `route_file`, `finish_route` and `resolve`. All early exits either retry (partial write under 1.5 s, attachments still being copied) or call `fail`. I found no other silent stall. |
| M19 AC-4 tests | PASS (N3) | The tests cover: a Windows path is delivered, valid escapes are kept, malformed JSON is still rejected, bad JSON and an unknown recipient each send a bounce and land in `.failed/`, and an archived sender gets no bounce. The broadcast test was updated for the bounce. |

## MUST-FIX
None.

## SHOULD-FIX

**S1. `path_like_token` wrongly treats ordinary words ending in a colon as paths** (`am-core/src/message.rs:165`).
- **What it checks:** whether the current token contains any letter followed by `:` (`windows(2).any(alpha, ':')`).
- **Problem:** that matches `Status:`, `Result:` and `https:`, not just drive letters. The check only runs in repair mode, but repair mode is exactly what a message with a Windows path triggers.
- **Example:** `"body":"Result:\nAll pass, see C:\msys64"` is delivered with a literal `\nAll` where a line break should be.
- **Fix:** count a drive only as one letter + `:` + backslash at the start of the token (`^[A-Za-z]:\\`). Optionally also require that the token contains no escape that was already accepted as valid.

**S2. A bounce flood is possible when `mark_failed` cannot move the file** (`am-engine/src/router.rs:297-330`).
- **Problem:** `fail` sends the bounce even when `message::mark_failed` failed, for example because the file is locked on Windows. The outbox file then stays in place, `route_outboxes` fails it again on every tick, and every tick sends a new bounce until the sender's queue reaches `QUEUE_CAP`.
- **Before M19:** the same case only repeated a log line.
- **Fix:** bounce only when `mark_failed` returned `Ok`, or remember which paths were already bounced.

**S3. Removing an agent does not save `usage.json`** (`am-engine/src/floor.rs:513-514`).
- **Problem:** `budgets.file.agent_limits` and `resume_overrides` are changed in memory, but `budgets.dirty` is never set. The stale entries stay on disk until something else marks the budget dirty.
- **Effect:** `unique_id` gives the old slug back, so a new agent created later with the same name (`ann`) inherits the removed agent's per-agent budget and override.
- **Fix:** set `self.budgets.dirty = true;`.

**S4. The bounce text does not fit queue-full or hop-limit refusals** (`am-engine/src/router.rs:322`, `queue.rs:548`).
- **Problem:** the body always says "Fix the problem and write a new, valid JSON file … escape backslashes". When the recipient's queue is full, that invites an immediate resend, which is refused again, which wakes the sender again. That is a wake/token loop for as long as the recipient stays busy. The hop-limit case behaves the same way.
- **Fix:** choose the advice by reason, e.g. "recipient busy: wait, then resend" or "reply chain too long: start a new message without in_reply_to". Keep the JSON/backslash hint only for parse errors.

## NIT

- **N1. Known limits of the escape repair** (document them in the protocol or bounce text):
  - JSON that is valid but wrong, such as `"C:\new\temp"` or `app\target`, never reaches the repair. It is delivered with a newline and tab inside the path.
  - A string ending in a backslash (`"C:\dir\"`) cannot be repaired. It fails and is bounced, which is correct.
  - Adding "use forward slashes" to `PROTOCOL.md` would prevent most of these cases.
- **N2. Bounce rules versus the AC wording:**
  - The AC says no bounce goes to "stopped" senders. Only archived senders are skipped; a bounce to a stopped agent waits in its queue, which is harmless.
  - Bounces come from `agent-monitor`, not `app`. That is consistent with `APP_SENDER`.
  - A bounce from `refuse_message` names `<message id>.json`, not the original outbox file name.
- **N3. Missing tests:**
  - a bounce for a hop-limit refusal and for a queue-full refusal;
  - no bounce for a temp `done` that is being torn down;
  - `repair_invalid_json_escapes` on a lone `\u12` and on a trailing backslash.
- **N4. Composer banner:** the archived banner in the composer has no Remove button (the AC said "if present"). Acceptable.
- **N5. Fake backend parity:** the fake backend refuses silently, while the engine raises the `floor.agent_remove` fault. The UI only shows Remove for valid agents, so this is harmless.
- **N6. Removal is not retried:** `remove_agent` tries `remove_dir_all` once. `remove_temp` retries 5 times at 100 ms. On Windows a briefly locked file leaves the folder behind; a fault is raised, but the record is already gone. The same retry would make this more robust.
- **N7. Old cards point to reused ids:** when a new agent reuses a removed id, old `tasks.json` cards assigned to that id now point to the new agent. This is expected, given the AC that old cards keep their assignee.

## Housekeeping
`app/target-m18-m19-test` exists. It belongs to the running Tester (AMN-20) and was left in place.
