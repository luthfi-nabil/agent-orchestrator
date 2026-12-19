# M23 scope review (before planning)

Reviewer: `m23-review` (Opus 5.5), 2026-12-18. Card AMN-70. No product code was changed.

## 1. Verdict: POSSIBLE WITH CHANGES

All seven items can be built on the current architecture. Four statements on the board must change first:

1. "Wake with the earlier conversation intact" is true today only for Claude.
2. "Promote another agent to lead" does not fit the code. Keep the id `lead` and change its provider and model.
3. The summary step cannot run in the case that matters most, a lead at its usage limit.
4. After a cancel, Claude's cancelled message would be typed again by the app.

Split the milestone into four parts (section 5). The whole is too large for one pass.

**How this was checked.** "Code" = read in the source. "Probe" = I ran the CLI in a scratch terminal. "Inferred" = not proven. No build of the app, no test run, no screenshot. Paths are under `app\crates\`; `engine\` means `am-engine\src\`.

## 2. Items

| Item | Verdict | Reuse | Missing or wrong | Main risk | Size |
|---|---|---|---|---|---|
| M23.1 handoff (engine) | Possible with changes | `engine\lead_model.rs:14,71`, `engine\floor\agent_memory.rs:6` (`edit_agent`), `engine\floor.rs:703,714`, `engine\clear.rs`, `engine\agent_requests.rs` | Switching the lead's provider and model mostly exists. Missing: app-built brief, pause clean-up, transfer journal, a lasting "handed off" state | Work done twice after a crash or restart | L (lead switch alone: M) |
| M23.2 handoff (UI) | Possible | Orchestrator banner, `engine\guard.rs:343-517`; agent form | Banner answers are matched by index, so a new option must go last | Wrong action if an option is inserted in the middle | M |
| M23.3 tests, review | Possible | Existing engine tests and fake backend | No crash-in-the-middle, resume or cancel-key tests listed | False PASS from fakes only | M |
| M23.4 composer width | Possible | `am-app\src\screens\composer.rs:467-477` | Cause confirmed in code. Chat has the same fault; the popout is also affected | M21.1 narrow layout breaks again | S |
| M23.5 sleep and wake | Possible with changes | `stop_session`, `start_session` (`engine\session.rs:363,546`), queue and inbox files | Only Claude resumes; nothing starts a stopped agent when a message arrives; "idle" is not enough to stop a process | Background work killed; conversation lost | L |
| M23.6 tab status | Possible | `running_in`, `am-app\src\app.rs:476`; background snapshots, `app.rs:517-526` | Does not depend on M23.5 | Flicker; an agent at a permission prompt reads as idle | S |
| M23.7 cancel | Possible with changes | `interrupt_for_forced`, `engine\queue.rs:892` | No cancel key per provider; the app re-queues the cancelled message | Message typed again; leftover text in the input box | M |

## 3. Mistakes and gaps, most serious first

### G1. Only Claude keeps its conversation across a stop (M23.5)
- Code: `engine\session.rs:363` resumes only when the provider uses telemetry and a session id was saved. Only Claude does both. The resume arguments in the provider registry are not used for the others, although their capabilities say "resume". They start fresh with a new brief, which also costs tokens.
- Probe: `agy --continue` did bring back its conversation, so the CLI can do it. The help of agy (`--conversation <id>`) and opencode (`--session <id>`, "or to create if it does not exist") offers resume by id. Resume by id was not tried.
- "Continue the last session" is unsafe: agents sharing a folder could get each other's conversation.
- **Board text:** "Automatic sleep applies only to providers with a tested resume by session id (today: Claude). Other providers stay awake until a spike passes; the user may put them to sleep by hand after a warning that the conversation is lost."

### G2. Idle does not mean nothing is running (M23.5)
- The lead's own telemetry has `Stop` events whose `background_tasks` list still holds running shells, for example an installer build. Stopping the process kills the whole tree (`am-term\src\session.rs:407`), so such a build would die.
- The app does not read `background_tasks` or `session_crons` (code search: no use).
- Claude at a permission prompt or a question turns Idle after about 60 s (`engine\runtime.rs:1194`). The markers for Claude's permission prompt are unverified and there is none for the question dialog.
- **Board text:** "Never sleep an agent whose last Claude `Stop` event lists background tasks or session crons, or whose screen shows a permission prompt, question or other dialog. If this cannot be determined, do not sleep it."

### G3. The app would repeat a cancelled message (M23.7, AMN-67)
- Probe: Esc in Claude 2.1.352 stopped the running command in under 1 s. No `Stop` and no failure hook arrived.
- Code: the agent therefore stays Active for about 60 s. Then `recover_interrupted` (`engine\runtime.rs:1194-1226`) puts the same messages back at the **front** of the queue.
- On screen providers a cancel is recorded as a normal `stop`, and the messages are filed as done.
- AMN-67 looks like the same path (inferred): on 2026-12-17 from 07:31 to 07:39 the log shows nine wakes of the lead about 61 s apart.
- **Board text:** "Cancel has its own path: mark the turn cancelled, press the key, confirm that the turn ended, log `interrupted`, and do not re-queue its messages. The same re-queue rule is corrected for AMN-67."

### G4. Esc has side effects (M23.7)

| Situation | Result |
|---|---|
| Claude, running command | Cancelled, "Interrupted" (probe) |
| Claude, Esc 0.6 s after Enter | Turn cancelled and the **prompt text is put back in the input box** (probe). The next delivery would be added to it (inferred) |
| Claude, permission prompt | Prompt rejected and the turn ended (probe) |
| Claude, two Esc at idle, 0.8 s apart, empty input | No visible effect (probe). A faster pair was not tested |
| agy 1.6.0, running command | Cancelled, "Interrupted" (probe) |
| agy, two Esc at idle | **Opens "Rewind Conversation"** (probe). A later Enter would act in that dialog (inferred) |
| opencode | **Not tested.** My probe failed to start it three times. The screen says "esc interrupt" |
| gemini, codex, cursor | Not tested. Screen text names Esc, and for cursor also Ctrl+C |

- **Board text:** "Each provider gets an editable cancel key. Press it once, only while the agent is working and no prompt is on screen. Never repeat it without reading the screen again. Afterwards check that the input box is empty before the queue continues. The button is off for providers whose key is untested."

### G5. A limited lead cannot write its own summary or request (M23.1)
- Code: `engine\clear.rs:28-38` asks for a summary only when the agent is alive and not paused. `engine\agent_requests.rs:115` refuses every request that targets the lead.
- **Board text:** "The app builds the continuation brief from files (handoff, memory, activity, board, cards, queue). A summary by the agent is an extra, used only when it is running and not paused, with a time limit that includes the wait in the queue. `"action":"handoff"` is for workers only; the lead is switched by the user."

### G6. "Promote another agent to lead" (M23.1)
- Code: `LEAD_ID` is used across about 20 engine files for rights, routing, spawning, board writes and notes. Moving it would be a rewrite with no gain.
- Path (a) keeps the id, so memory, handoff, queue, inbox, cards, temps and rights stay in place. Only the CLI conversation is lost.
- **Board text:** remove "another agent promoted/taking over `lead`" and "promoting". Write: "The orchestrator always keeps the id `lead`. It can change provider and model, and it can take over a worker's job."

### G7. A switched lead can stay paused (M23.1)
- Code: `edit_agent` keeps the old provider's `Limit` pause. If the new provider reports no limits (gemini, codex, cursor, opencode), the pause lasts until the old reset time (`engine\limits.rs:257-279,625`). `BreakerStop` is cleared only by Restart.
- **Board text:** "A switch clears `Limit` and `BreakerStop`, removes the agent from the refused-start list, and then checks the new provider's own limit. User and budget pauses stay."

### G8. A handoff can fail half way and run work twice (M23.1)
- The inbox files are the truth and the queue is rebuilt from them. Moving only one of the two brings messages back or loses them. Attachments and the message index must move too; recovery deletes attachment copies without an owner.
- A source agent that is only stopped starts again at app start or after a limit reset, resumes its conversation, and repeats the work.
- Answers to open questions go to the original asker (`engine\board.rs:216`). Missions and webhooks also keep the old target.
- The assignee rule is not a problem: `am-core\src\board.rs:322` only restores an emptied assignee on a done card.
- **Board text:** "Order: stop the source, save a lasting `handedOffTo` mark, write a journal, move inbox files with their queue items and attachments, reassign open cards and questions, start the target. Recovery finishes or undoes an open journal. An item already being delivered, and start, clear and meeting items, are never moved. A marked source is not started automatically. The dialog lists missions and webhooks that still point to the source."

### G9. A finished temp has nothing left to hand off (M23.1)
- Code: `engine\spawner.rs:293-418` removes its folder, queue and worktree; at most a branch is left.
- **Board text:** "A temp can be handed off only before it reports `done`. The target keeps the temp's parent for the final report."

### G10. Waking is new work, and some messages must not wake (M23.5)
- Code: `can_deliver` (`engine\queue.rs:590`) returns false without a process. Messages, missions (`automations.rs:644`) and webhooks are stored safely, then wait for good.
- App notes would defeat sleep: the limit check can message the lead every 5 minutes.
- Steer is refused for a stopped agent (`engine\composer.rs:299`).
- A temp's `done` message must wake a sleeping lead.
- **Board text:** "Messages from the user, agents, missions and webhooks, and a temp's `done`, wake the agent. App status notes wait until it is awake. Steer to a sleeping agent becomes a normal message. A failed wake shows its reason and is not retried in a loop."

### G11. Stopping blocks the whole app engine (M23.5, AMN-68)
- Code: `kill()` can wait 5 s + 2 s on the one engine thread. Ten agents going to sleep together could freeze every folder.
- **Board text:** "AMN-68 (stop without blocking) is done before M23.5."

### G12. Sleep must be a saved state (M23.5)
- Code: `start_all` (`engine\floor.rs:270`) starts every non-archived agent, also in background tabs. A stopped agent shows as idle in the floor view and "stopped" in `fleet.json`. Clear on a stopped agent deletes its saved session without a summary.
- A background folder must still run its clock, or its missions, webhooks and inboxes stop.
- **Board text:** "`sleeping` is saved per agent, skipped by `start_all`, and shown in `fleet.json`, PROTOCOL.md and the UI. Background folders keep ticking. Clear wakes the agent first. The clock counts from the last turn end, delivery or key press, whichever is latest."

### G13. Waking Claude is not always free or silent (M23.5)
- Code: resume types no start prompt. But the lead's telemetry at resume reports an expired prompt cache after 4 h, with 102,318 context tokens to write again. At about 3 minutes it was not expired. The value at 30 minutes is unknown.
- The Claude program contains a "Resume from summary / Resume full session as-is" question. When it appears is unknown; if it does, it would block the wake.
- **Board text:** "The spike checks a resume after 30 minutes and after several hours with a large conversation, including this question."

### G14. Composer fix: more places, and not a simple spacer (M23.4)
- Code: two shrink-to-fit groups in a wrapping row pack to the left. The Chat composer has the same pattern (`am-app\src\screens\chat.rs:1291`). `composer::view` is also used in the popout (`popout.rs:203`).
- In Iced 0.14 a fill spacer in a wrapping row takes a full line, so the layout must choose by width.
- **Board text:** "Covers Floor, Detail, popout and Chat. Wide: tools left, Send right, on one row. Narrow: today's wrapped layout."

### G15. Tab status (M23.6)
- Code: the board is right that the pill counts all non-archived agents. Background tabs do receive new snapshots (`engine_backend.rs` pushes each changed folder; `app.rs:524` stores it). Not observed in the running app.
- **Board text:** "Working = at least one agent is in a turn, temps included. Hold 'working' for about 3 s after the last turn to avoid flicker. Sleeping agents are not a failure. M23.6 does not wait for M23.5."

### G16. Pausing after a cancel also blocks Steer (M23.7)
- Code: a user pause refuses Steer (`engine\composer.rs:322`).
- **Board text:** "After a cancel the queue is paused with its own reason. Send and Steer by the user lift that pause; other items wait for Resume."

## 4. Decisions for the user

| # | Question | Recommended |
|---|---|---|
| 1 | May the orchestrator keep its id and only change provider and model, instead of promoting another agent? | Yes |
| 2 | Switch a limited orchestrator automatically, or with one click? | One click first |
| 3 | Agents on providers that cannot resume yet: sleep automatically? | No; by hand, with a warning |
| 4 | At app start, leave agents of background tabs asleep? | Yes; they wake on a message or the button |
| 5 | After a cancel, what happens to the cancelled message? | Not sent again; offer "Send again" |
| 6 | After a handoff, what happens to the old agent? | Stopped and marked, not archived |

## 5. Order and split

The board order should change: M23.6 does not need M23.5, and AMN-67 and AMN-68 come before sleep.

1. **M23a, quick fixes:** M23.4, M23.6, then M23.7 with AMN-67 (same re-queue code). Short key test for opencode, gemini, codex and cursor first.
2. **M23b, groundwork:** AMN-68, and one shared design for "not started on purpose" (sleeping, handed off, stopped by breaker, refused by limit). Resume test per provider.
3. **M23c, sleep and wake:** M23.5, Claude first.
4. **M23d, handoff:** switch the lead and continue, with its banner button; then worker to worker.

If the lead running out of quota is the bigger pain, "switch the lead and continue" can move up to directly after M23a. It needs G5 and G7, not the transfer journal.

AMN-69 stays separate, but its tests must run again after M23b because stop and start change. M23.3 applies to each part; the installer is built after each validated part. The mockups still need the user's approval before UI code starts.

Interactions to specify in the plan: a paused agent does not sleep or wake by itself; cancel is off while sleeping; a handoff from a sleeping agent does not wake it; a handoff to a sleeping agent does.

## 6. Not verified

- Cancel keys of opencode, gemini, codex and cursor; resume by id on any provider except Claude.
- The composer gap and the tab status on screen.
- Memory freed by sleeping.
- The probes used small real turns on Claude Haiku and agy, and accepted agy's trust question for one scratch folder.
