# Review: Milestone 4 (Features 6-7: memory, clear with summary, skills)

Reviewer (worker-m4-review), 2026-11-15, card AMN-20. Read-only review against `CLAUDE.md` Features 6-7 and `docs\plan.md` milestone 4 (M4-B01..B04, M4-F01, M4-T01, section 3.5). Read first: `docs\test-report-m4.md`, `docs\review-unfinished-milestones.md` section 1 (R4.1-R4.6). Code read: `am-core/src/memory.rs`, `am-core/src/skills.rs`, the clear, memory and skills paths in `am-engine` (`floor.rs`, `queue.rs`, `protocol.rs`, `agent_requests.rs`, `provider.rs`) and in `am-app` (`app.rs`, `screens/memory.rs`, `screens/skills.rs`, `engine_backend.rs`, `model.rs`). The app was not run and no test was run (read-only job). No product code changed. Nothing committed.

`floor.rs` was being edited by another agent during the review (trust-dialog fix); line numbers are as of the end of the review and may shift. Function names are given with each.

## Verdict: APPROVE WITH FIXES

The file work is sound: the archive is written before the source is trimmed (a crash duplicates, never loses), every write is atomic, the Rules part and headings are never candidates to move, the handoff trim sorts by `_touched_`, archive reads and skill names are checked against path escape, and a skill install is staged and renamed. The UI and the orchestrator use one clear path (`ClearAgent`).

The clear flow has four must-fix defects. All four are in cases the tests did not cover (a busy agent, a stopped agent, a full queue, the dialog against the real engine), so 14 PASS stands but does not show them. **Not merge-ready until M4-R1 to M4-R4 are fixed.** Sign-off also still needs the two manual runs with a real agent (R4.1, R4.2 below).

---

## Must fix before commit

### M4-R1 (medium-high): a busy agent never gets to write its summary
- **Where:** `am-engine/src/floor.rs:1087-1119` (`clear_agent`: `started: Instant::now()` at request time, summary prompt added at the back of the queue), `:1138` (`advance_clear`: `timed_out = flow.started.elapsed() >= timeout`).
- **Scenario:** the user clears an agent that is in the middle of a turn, or has items waiting in its queue (the usual reason to clear: a long task filled the context). The summary prompt waits in the queue. The 180 s clock is already running. At 180 s the prompt is still `Queued`, so it is cancelled, the result is "summary timed out", `handoff.md` gets the "what it was doing is unknown" stamp, and the reset is queued. The reset still waits for the agent to go idle, so the timeout saved no time; it only threw the summary away. F6.3 ("saves a summary first") fails for exactly the agent that needs it.
- **Why tests missed it:** the timeout was tested only with `clear_summary_timeout = 0` on an idle shell.
- **Fix:** start the timeout when the summary item is delivered (proof of submit), not when the clear is requested. Before delivery, wait (the user can cancel the queue item). Add a test: clear while a turn runs longer than the timeout; the summary prompt is still delivered.

### M4-R2 (medium): three cases report "cleared" but the context is not reset
- **Where:** `floor.rs:1123-1127` (`clear_unsummarised`), `:1244-1268` (`finish_clear`: `let _ = rt.queue.add(QueueItem::clear())`), `:734` (`resume = ... saved_session.is_some() && boot.is_none()`), `am-engine/src/queue.rs:33-37` (`reset_queue_for_start` drops an open Clear item).
- **Scenarios:**
  1. **Stopped Claude Code agent.** `finish_clear` puts a Clear item in the queue of a process that is not running. At the next start `reset_queue_for_start` drops it, and the launch resumes the saved session (the session id file is never deleted anywhere). The old context is back. `handoff.md` already says "context cleared", and the log says `method: inject`.
  2. **Full queue.** `clear_agent` falls to `clear_unsummarised("queue full")`, which stamps `handoff.md` and calls `finish_clear`; its `queue.add` fails for the same reason and the error is dropped. Nothing is reset.
  3. **Paused queue.** The stamp is written at once; the Clear item then sits behind the pause for as long as the user leaves it. (The lost summary itself is R4.3.)
- **Fix:** (1) for an agent that is not running, delete the saved session id so the next start is fresh, and queue nothing; (2) the app's own Clear item must not be refused by the cap, and a failed add must be reported (`Error` event and log); (3) write the stamp only when the reset is actually typed, or word it "clear requested". Tests for all three.

### M4-R3 (medium): the Clear dialog says "Cleared" after 4 seconds while the summary is still being written
- **Where:** `am-app/src/app.rs:853-894` (`advance_clear`), against `floor.rs:1103-1106` (the summary is a `QueueItem::prompt`, kind Prompt).
- **Scenario:** the dialog decides progress by looking for an open queue item of kind `Clear`. During the summary step there is none (the summary is a Prompt item; the Clear item is only added after the summary turn). So `open` is false, and after 4 s `finished` is true: the dialog shows "Cleared <name>", all three steps done, and a context figure that is the old one. The agent may still be writing for up to 3 minutes and the context is not reset yet. In the stopped-agent case of M4-R2 the opposite happens: the Clear item never leaves, and the dialog stays on "Clearing…" for ever.
- **Fix:** the engine should say where the clear is. Add an event (or a field in the agent view) with the stage: `summary`, `reset`, `brief`, `done`, plus the result text (`summary saved`, `timed out`, `stamped`). The dialog reads that instead of guessing from the queue. This also delivers R4.5.

### M4-R4 (medium): work that arrives during the summary runs after it, then is wiped
- **Where:** `floor.rs:1259` (`finish_clear`: `rt.queue.add(QueueItem::clear())`, back of the queue).
- **Scenario:** while the agent writes its summary, a message from another agent or a user prompt is queued. When the summary turn ends, the Clear item is added behind it. The agent does that work in the old context, after the summary, and is then cleared. What it did is in neither `handoff.md` nor the new context.
- **Fix:** `add_front` for the Clear item (the method exists and is used for the brief), so the reset follows the summary directly and later items wait for the new brief, as plan 3.6 says.

---

## Later (log as tasks; not blocking)

| # | Sev | Where | Problem / scenario | Fix |
|---|-----|-------|--------------------|-----|
| M4-R5 | low-med | `am-core/src/memory.rs:271-312, 382-419`; timer at `floor.rs:1284-1298` | The 60 s trim reads `memory.md` / `handoff.md`, then replaces the file, with no lock and no check that the file is unchanged. It runs for every agent, also mid-turn. A note the agent writes between the read and the replace is lost silently. The other way round, an agent that writes back its own older copy restores notes that were already archived (duplicates in the archive). | Skip the timed trim while the agent is active; before the replace, compare the file with what was read and retry if it changed. |
| M4-R6 | low-med | `memory.rs:356-367` (`touched_key`) | Only full RFC 3339 or a bare date parse. `2026-11-14T10:00`, `2026-11-14 10:00` or `... UTC` count as "no time" = oldest, so the section the agent just wrote is the first to be archived. `PROTOCOL.md` only says "ISO time". | Accept date-time without zone or seconds and a space separator; for a value that still does not parse, rank by file position instead of oldest; give the exact format in `PROTOCOL.md`. |
| M4-R7 | low-med | `am-app/src/screens/skills.rs:16-42, 62-65` against `am-core/src/skills.rs:170-183` | The UI checks and names the skill by **folder name**; the engine installs under the **frontmatter `name`**. Folder `my-skill` with `name: pdf-tools`: the UI says "installs as my-skill", it installs as `pdf-tools`; if `pdf-tools` exists the UI offers Install, the engine refuses, and the typed path is already cleared (`app.rs:1197`). A folder name with a space or a dot is refused by the UI although the engine would accept it. | The UI uses `am_core::skills::parse_frontmatter` and `valid_name` (one rule); keep the path until the engine confirms. |
| M4-R8 | low | `skills.rs:179-184`; hint text `screens/skills.rs:99, 282` | `.claude\skills` is created at the first install. Claude Code watches skill folders live, but a skills folder that did not exist at session start needs a restart (see R4.1). So the first skill of a running agent is not seen, and "after a clear" in the hint is wrong: a Claude clear types `/clear`, it does not restart. | Create `.claude\skills` when the agent folder is made; hint: "loads right away; the first skill needs a restart" or restart on first install. |
| M4-R9 | low | `skills.rs:53-74` (`parse_frontmatter`) | A block description (`description: \|` or `>`, common in real skills, including the hive's own) is read as the text "\|". | Read the indented lines that follow as the value. |
| M4-R10 | low | `skills.rs:102-123, 185-195, 205-214` | (a) A `.installing-<name>` folder left by a crash holds a `SKILL.md`, so it is listed as a skill (and may be loaded by the CLI); it cannot be removed (name starts with a dot). (b) Any hand-made folder with a name outside `valid_name` is listed but not removable. (c) Replace deletes the old skill, then renames: a failed rename loses the skill. | `list` skips names that fail `valid_name` and sweeps old staging folders; replace by renaming the old folder aside first. |
| M4-R11 | low | `screens/skills.rs:189` | "capabilities" is locked in the UI only. The app installs no such skill (only the demo data has one), and the engine's `RemoveSkill` does not refuse it. A user skill with that name cannot be removed from the UI. | Drop the lock, or seed the skill and enforce the lock in the engine. |
| M4-R12 | low | `app.rs:1145-1154, 926` | Raw archive text is cached per file and fetched only when missing. After a later trim adds to the same file, the "word for word" view is stale until the app restarts. | Drop the cached text of an agent when its `Memory` event arrives, or always re-read on open. |
| M4-R13 | low | `floor.rs` `InstallSkill`, `RemoveSkill`, `ReadArchive` arms (about `:942-992`) | Unlike `ReadMemory` and `ListSkills`, these do not check that the agent is in the registry; an unknown id creates `agents\<id>\.claude\skills`. Reachable only by a wrong id from the UI today. | Same registry check as the read commands. |
| M4-R14 | low | `am-engine/src/protocol.rs:20-22` | Agents are not told the rules the trim relies on: new notes go at the end (the top is "oldest" and moves first), where moved text goes (`memory-archive-raw*.md`, index `memory-archive.md`), and the cap. An agent that adds new notes at the top loses its newest first. | Three lines in the generated `PROTOCOL.md`. |
| M4-R15 | low | `memory.rs:136-147` (`parse_memory`) | A `### ` sub-heading is not a heading for the parser: it is glued to the note above and moves with it, leaving its own bullets without a heading. A `## ` line inside a code block in a note is taken as a heading. | Treat `### ` as fixed text; track code fences. |
| M4-R16 | low | `floor.rs:1182-1194` (`write_clear_summary`), `memory.rs:440-463` | (a) An error from the stamp is swallowed (`unwrap_or(false)`) and logged as `stamped: false`, which reads as "the agent saved it". (b) "Touched since the request" is also true when the app's own handoff trim rewrote the file. (c) Each clear without a summary adds a `context-clear` section; several in a row push real work sections out of the 12. | Log the error; compare content, not time, or skip the trim during a clear; replace an existing `context-clear` section instead of adding one. |
| M4-R17 | info | `screens/memory.rs:301-320`, `model.rs:964` | Handoff view: "newest first" is reverse file order, not by `_touched_`; the "moves out at #13" tag is on the first section in the file, not the oldest by time; two sections with the same title show the first body twice. `is_rules_heading` is duplicated in the UI (change with R4.4). | Sort and tag by the same key as `trim_handoff`; match bodies by position. |

## Earlier findings R4.1-R4.6 (confirm or refine)

| # | Status | Note |
|---|--------|------|
| R4.1 skills not proven to load | **Refined, lower risk; manual run still needed.** | The launch passes `--add-dir <agent folder>` (`am-engine/src/provider.rs:403-404`). Claude Code's skills documentation, read through a third-party mirror (context7 `/pjbrito/claude-code-docs`), says `.claude/skills/` in an `--add-dir` folder is loaded, with live reload, and that a skills folder created after session start needs a restart (M4-R8). Not verified on this PC. The install location looks right; no change proposed until the manual run says otherwise. |
| R4.2 clear never ran with a real agent | **Confirmed, more important now.** | The manual run should include a clear of a **busy** agent (M4-R1) and of a **stopped** agent (M4-R2). |
| R4.3 summary skipped silently (paused or full queue) | **Confirmed, and worse:** | in those cases the reset itself may not happen (M4-R2 cases 2 and 3). A stopped agent is a third skip case. |
| R4.4 Rules detection too loose | **Confirmed.** | `memory.rs:81-83`, same rule copied in `am-app/src/model.rs:964`. Besides pinning a note section by accident, any section with "rules" in its title escapes the cap. Fix both places. |
| R4.5 dialog shows no progress | **Confirmed; the real defect is M4-R3** | (a false "Cleared", not only missing progress). |
| R4.6 skill limits tested in core only | **Refined:** | `skills.rs` has **no** unit test for the 500 file / 8 MB limits, the depth limit, or link and `.git` skipping; the test report's "unit tests of backend only" does not match the file. Add core tests as well as the engine test. The code itself reads correct (`copy_tree`, `:125-160`). |

## Criteria check (code read, on top of the test report)

| Code | Verdict | Note |
|------|---------|------|
| F6.1 Rules never moved | PASS | R4.4 later |
| F6.1 handoff newest 12 | PASS with M4-R6 | a time the parser does not accept is treated as oldest |
| F6.2 over the cap, oldest move, word for word, index | PASS with M4-R5 | lost-update window on the timed trim |
| F6.3 clear saves a summary, then resets (UI and orchestrator) | **FAIL for a busy, stopped, paused or full-queue agent; PASS for an idle one** | M4-R1, M4-R2, M4-R4; dialog M4-R3 |
| F7.1 install, list, remove per agent | PASS (files); loading by the CLI unproven | R4.1, M4-R7, M4-R8 |
| M4-T01 test task | Partly met | no test of clear on a busy agent; no test of skill limits (R4.6) |

## Not done in this review

- No build, test or clippy run (job was "read code, do not run the app"); the tester's 306 green tests were not re-run.
- Quiet-mode providers (no hooks): whether "turn over" can be seen before the agent has written its summary was not traced through `update_runtime`. Worth one test with the shell stand-in.
- Mockup against screen (Memory, Skills, Clear dialog) was not compared; no screenshots exist.

---

## Fixes (worker-m4-fix, 2026-11-15, card AMN-20)

Scope: M4-R1 to M4-R4, R4.3, R4.5, R4.6 and user decision Q4. Not touched: trust and `.claude.json` code (another agent), M4-R5 to R17, R4.4. Nothing committed. Tests: `cargo test` green for am-core (98), am-app (47) and am-engine (170, `--test-threads=1`).

| Finding | Change | Test |
|---------|--------|------|
| M4-R1 busy agent never writes its summary | `ClearFlow.started` is now `Option<Instant>` and is set when the summary prompt reaches `Delivered`, not at the request (`floor.rs` `advance_clear`). Until then the clear waits; the user can still cancel the queue item. | `m4_fix::busy_agent_still_gets_its_summary_turn_after_the_timeout_would_have_passed` (turn longer than the timeout; prompt stays queued, is typed after the turn, result "summary saved") |
| M4-R2.1 stopped agent "cleared" but resumes the old session | New `clear_stopped`: deletes the saved `telemetry\session-id`, stamps `handoff.md`, queues nothing, reports `Done`. `finish_clear` does the same for an agent that died during the summary. | `stopped_agent_forgets_its_saved_session_and_queues_no_reset` |
| M4-R2.2 full queue drops summary and reset | New `Queue::add_forced` (am-core): the app's own summary prompt and Clear item ignore the 100-item cap. No error is swallowed any more (`write_clear_summary` reports a failed stamp as an `Error` event). | `full_queue_still_gets_the_summary_prompt_and_the_reset` |
| M4-R2.3 paused queue: stamp says "cleared" at once | Stamp is worded "context clear requested" (`stamp_clear_requested`); the Clear item is queued first and waits for the resume. | `paused_queue_stamp_says_requested_and_the_reset_is_queued_first` (and the existing paused test) |
| M4-R3 dialog says "Cleared" after 4 s, or never | New `EngineEvent::Clear { agent, stage: Summary/Reset/Brief/Done, result }` sent at every change; the app bridge maps it to `EngineEvent::Clear`; the dialog reads it. The queue guess and the 4 s rule are removed. | `m4_fix::reset_goes_ahead..._and_stages_are_reported` (stage order Summary, Reset, Brief, Done); `am-app clear_dialog_tests::dialog_follows_the_engine_stage_and_does_not_finish_on_its_own`, `stage_of_another_agent_is_ignored` |
| M4-R4 later work runs after the summary, then is wiped | `finish_clear` puts the Clear item at the front (`add_forced(.., true)`); later items wait for the new brief. | `reset_goes_ahead_of_work_that_arrived_during_the_summary...` (Clear before "later work" in the queue) |
| R4.3 summary skipped silently (paused / full) | Full: covered by M4-R2.2. Paused: the result text "queue paused" is shown in the dialog (Summary step line) and logged; no "clear without a summary?" prompt was added (needs a design decision). | as above |
| R4.5 dialog shows no progress / no timed-out state | Dialog shows steps from the engine stage, "Waiting for the summary.", and "Summary step: <result>" (e.g. "summary timed out") while running and when done. | dialog tests above |
| R4.6 skill limits have no unit test | `am-core/src/skills.rs`: tests for exactly 500 files (ok) and 501 (refused, no staging folder left), 8 MB (refused; just under installs), nesting deeper than 8, `.git` and links skipped. | `limit_of_500_files_is_exact...`, `limit_of_8_mb_is_refused...`, `nesting_deeper_than_the_limit_is_refused`, `git_folders_and_links_are_not_copied` |
| Q4 drop the catalogue, add a folder picker | The app never built a catalogue (only the mockups show one). Skills tab: "Browse…" button opens a folder picker (`rfd`) and fills the path field; the hint no longer claims skills load "after a clear". | `clear_dialog_tests::skill_picker_fills_the_path_and_cancel_keeps_it` |

Notes
- Mockups `design/agent-detail.html`, `design/index.html`, `design/mock-memory.js` still show the catalogue; they belong to the Designer and were not edited. Version 1 has no catalogue.
- An agent that is not running now gets no `/clear` and no restart; its next start is a fresh session (session id deleted). Providers with no inject-clear (restart method) are unchanged for a running agent.
- Not verified here: a real Claude Code run (R4.1, R4.2 manual runs stay open).

---

## Re-review 2026-11-15 (Gemini Argon)

- **Reviewer:** Reviewer (`worker-m4-rereview-argon`)
- **Milestone 4 Verdict (AMN-20):** **APPROVE**
- **F15.6 Trust Dialog Verdict (AMN-23):** **APPROVE**
- **Test Verification:** `cargo test -p am-core --lib` (75 passed), `cargo test -p am-engine --lib` (58 passed), `cargo test -p am-engine --test m4_fix -- --test-threads=1` (5 passed), `cargo test -p am-engine --test memory_skills -- --test-threads=1` (6 passed), `cargo test -p am-engine --test provider_wiring f15_6 -- --test-threads=1` (2 passed).

### 1. Verification of M4-R1..R4 and Related Items

| Item | Fixed? | Concrete Evidence (`file:line` & Function) | Test Evidence |
|------|--------|--------------------------------------------|---------------|
| **M4-R1** — Clear on a busy agent never lets it write its summary | **Yes** | `crates/am-engine/src/runtime.rs:94-102` (`ClearFlow.started: Option<Instant>`); `crates/am-engine/src/clear.rs:47-51` (`Floor::clear_agent` initializes `started: None`); `crates/am-engine/src/clear.rs:112-115` (`Floor::advance_clear` sets `flow.started = Some(Instant::now())` only when `item_state == Some(ItemState::Delivered)`, and computes `timed_out = flow.started.is_some_and(\|s\| s.elapsed() >= timeout)`). | `crates/am-engine/tests/m4_fix.rs:248-286` (`busy_agent_still_gets_its_summary_turn_after_the_timeout_would_have_passed`) |
| **M4-R2.1** — Clear on a stopped agent reports "cleared" while keeping old `session-id` | **Yes** | `crates/am-engine/src/clear.rs:32-34` (`Floor::clear_agent` delegates `!alive` to `clear_stopped`); `crates/am-engine/src/clear.rs:59-72` (`Floor::clear_stopped` removes `self.session_id_file(id)`, logs `method: "fresh-start"`, calls `write_clear_summary(..., "agent not running", false)`, and emits `ClearStage::Done` without queueing `/clear`); `crates/am-engine/src/clear.rs:205-210` (`Floor::finish_clear` also deletes `session-id` if the agent stopped mid-summary). | `crates/am-engine/tests/m4_fix.rs:401-424` (`stopped_agent_forgets_its_saved_session_and_queues_no_reset`) |
| **M4-R2.2** — Clear on a 100-item full queue silently drops summary and `/clear` | **Yes** | `crates/am-core/src/queue.rs:229-234` (`Queue::add_forced` bypasses `QUEUE_CAP`); `crates/am-engine/src/clear.rs:46` (`Floor::clear_agent` queues summary via `add_forced(item, false)`); `crates/am-engine/src/clear.rs:223` (`Floor::finish_clear` queues `QueueItem::clear()` at front via `add_forced(..., true)`); `crates/am-engine/src/clear.rs:176-182` (`Floor::write_clear_summary` emits `self.error(...)` on stamp failure instead of swallowing it). | `crates/am-engine/tests/m4_fix.rs:358-397` (`full_queue_still_gets_the_summary_prompt_and_the_reset`) |
| **M4-R2.3** — Clear on a paused queue stamps "context cleared" before reset runs | **Yes** | `crates/am-engine/src/clear.rs:35-37, 76-79, 160-175` (`Floor::clear_unsummarised` -> `Floor::write_clear_summary(..., true)` calls `am_core::memory::stamp_clear_requested` at `crates/am-core/src/memory.rs:450-456` to stamp `"context clear requested"`, then `finish_clear` queues `QueueItem::clear()` at the front via `add_forced(..., true)`). | `crates/am-engine/tests/m4_fix.rs:429-447` (`paused_queue_stamp_says_requested_and_the_reset_is_queued_first`) |
| **M4-R3 & R4.5** — Clear dialog says "Cleared" after 4 s or never; shows no progress or outcome | **Yes** | `crates/am-engine/src/api.rs:295, 303-321` (`EngineEvent::Clear(ClearEvent)` with `ClearStage::{Summary, Reset, Brief, Done}` and `result: Option<String>`); `crates/am-engine/src/clear.rs:54, 67-71, 88-106, 191-197, 208, 226, 231` (`Floor::emit_clear`); `crates/am-app/src/bridge.rs:172-178, 198-204`; `crates/am-app/src/engine_backend.rs:1561-1571`; `crates/am-app/src/app.rs:954-990` (`App::apply_clear` drives `ClearDialog` strictly from engine events; 4 s timer removed); `crates/am-app/src/screens/memory.rs:612-693` (`clear_dialog` renders step states and `Summary step: <result>`). | `crates/am-engine/tests/m4_fix.rs:291-354` (`reset_goes_ahead_of_work_that_arrived_during_the_summary_and_stages_are_reported`); `crates/am-app/src/app.rs:2537-2582` (`clear_dialog_follows_engine_stages_not_a_clock`) |
| **M4-R4** — Later work runs after the summary turn and is then wiped by `/clear` | **Yes** | `crates/am-engine/src/clear.rs:223` (`Floor::finish_clear` enqueues `QueueItem::clear()` at index 0 via `rt.queue.add_forced(QueueItem::clear(), true)` ahead of work that arrived during the summary); `crates/am-engine/src/runtime.rs:255-260` (`Floor::update_runtime` queues the new start brief at the front once `Telemetry::Session { source: "clear", .. }` proves the reset). | `crates/am-engine/tests/m4_fix.rs:291-354` (`reset_goes_ahead_of_work_that_arrived_during_the_summary_and_stages_are_reported`) |
| **R4.1 & R4.2** — Real Claude Code CLI verification (`--add-dir` skill loading & `/clear` flow) | **Yes** | Verified against real Claude Code (`claude-haiku-5-5`) via `crates/am-engine/examples/m4_manual.rs` and documented in `docs/test-report-m4.md:53-75`: `R4.1` confirmed `<agent-dir>/.claude/skills/zebra-ritual/SKILL.md` loaded via `--add-dir` when `cwd` was another temp folder; `R4.2` confirmed `ClearAgent` summary completed in 10.9 s (`stamped: false`) and `/clear` was confirmed by hook in 428 ms. | `docs/test-report-m4.md:53-75` |
| **R4.6** — Unit tests for skill size, file count, depth, and link limits | **Yes** | `crates/am-core/src/skills.rs:277-341` tests exact 500-file boundary and 501-file refusal with no staging leftover, 8 MB boundary refusal, nesting depth > 8 refusal, and `.git` / symlink skipping. | `crates/am-core/src/skills.rs:277-341` |
| **Q4 & Leftover B** — Drop skill catalogue, add folder picker, and accept `"claude-code"` in `support_for` | **Yes** | `crates/am-app/src/screens/skills.rs:80, 100` ("Browse…" button and updated hint text); `crates/am-app/src/app.rs:1322-1338` (`rfd::AsyncFileDialog` folder picker); `crates/am-core/src/skills.rs:34-42` (`support_for` matches `"claude" \| "claude-code" \| "claude_code"`). | `crates/am-app/src/app.rs:2668-2674` (`skill_picker_fills_the_path_and_cancel_keeps_it`); `crates/am-core/src/skills.rs:357-363` |

---

### 2. Review of `trust.rs` (`F15.6` / Card `AMN-23` / `R0.2`)

- **Verdict:** **APPROVE**
- **Implementation Evidence:**
  - **Path key normalization (`crates/am-engine/src/trust.rs:30-47`, `folder_keys`):** Strips `\\?\` verbatim prefixes, trims trailing slashes while preserving drive roots (`D:\`), and emits both native (`D:\a\b`) and forward-slash (`D:/a/b`) keys on Windows so Claude Code matches whichever spelling a build uses.
  - **Scoped JSON merge (`crates/am-engine/src/trust.rs:50-75`, `merge`):** Mutates only `projects["<key>"].hasTrustDialogAccepted = true`; preserves all other top-level keys (`oauthAccount`, `numStartups`, etc.) and per-project fields (`allowedTools`, `mcpServers`, etc.); safely skips non-object project entries; returns `Ok(false)` when all keys are already `true` so no disk write occurs.
  - **`R0.2` lost-update and corruption safety (`crates/am-engine/src/trust.rs:90-135`, `mark_trusted_hooked`):**
    1. Records `stamp(path)` (`(modified, len)`) before reading.
    2. Parses existing JSON and returns `Err` without touching the file if it is malformed (`trust::tests::unparseable_file_is_left_alone`, `:198-206`).
    3. Writes serialized JSON to a unique sibling temp file `.claude.json.am-tmp-<pid>-<uuid>`.
    4. Re-checks `stamp(path) != seen` before replacing; if another process modified `.claude.json` concurrently, deletes the temp file and retries the read-merge-write cycle up to `MAX_TRIES = 8` (`trust::tests::concurrent_writer_is_not_lost`, `:209-233`).
    5. Creates a one-time backup `.claude.json.am-backup` when `seen.is_some() && !bak.exists()`, then atomically renames the temp file over `path`.
  - **Engine & UI wiring:**
    - `crates/am-engine/src/session.rs:302-324` (`Floor::start_session_now`): when `self.cfg.trust_folders && provider.name() == "claude"`, marks `rec.cwd` trusted before `provider.launch_with_brief`, logs `EventKind::Spawn` (`{"event":"folder-trusted","written":changed}`), and reports errors via `self.error(...)` without blocking launch (on-screen trust prompt acceptance in `crates/am-engine/src/runtime.rs:377-384` remains as fallback).
    - `crates/am-engine/src/engine.rs:40, 91, 127-129, 153, 181-186, 497-513`: persists `trustFolders` in `app.json` (default `true`) and broadcasts `Cmd::SetTrust(on)` to open floors.
    - `crates/am-app/src/screens/providers.rs:190-213`, `crates/am-app/src/app.rs:601, 1667-1670`, `crates/am-app/src/engine_backend.rs:1364-1370`, `crates/am-app/src/bridge.rs:240-243`: exposes the "Trust agent folders for Claude Code" toggle on the Providers screen (`Message::ToggleTrustFolders`).
  - **Tests:** 5 unit tests in `crates/am-engine/src/trust.rs:138-234`, setting round-trip test in `crates/am-engine/src/engine.rs:668-688`, 2 integration tests in `crates/am-engine/tests/provider_wiring.rs:413-433`, and UI state test in `crates/am-app/src/app.rs:2585-2592`.

---

### 3. New Findings (Non-blocking)

- **M4-RR1 (low)** — `crates/am-engine/src/runtime.rs:255-260` (`Floor::update_runtime`, `Telemetry::Session { source: "clear", .. }` arm):
  - **Problem:** When `/clear` is confirmed by hook, the post-clear start brief is queued with `let _ = rt.queue.add_front(QueueItem::brief(protocol::start_prompt(&self.layout, r), None));` instead of `add_forced(..., true)`. If the queue is at or above `QUEUE_CAP` (100 open items, as in the `M4-R2.2` full-queue clear scenario), `Queue::add_front` (`crates/am-core/src/queue.rs:221-225`) refuses the item with `Err("queue is full (100 items)")`, silently dropping the new start brief while `rt.clear_brief_wait = 1` immediately transitions `Brief -> Done` on the next tick.
  - **Fix:** Replace `let _ = rt.queue.add_front(QueueItem::brief(...));` at `crates/am-engine/src/runtime.rs:256-259` with `rt.queue.add_forced(QueueItem::brief(protocol::start_prompt(&self.layout, r), None), true);`.

- **M4-RR2 (low)** — `crates/am-engine/src/clear.rs:228-232` (`Floor::finish_clear`, `None` branch for restart-based providers):
  - **Problem:** For providers without an injectable clear command (`provider.clear_text() == None`), `finish_clear` calls `self.stop_session(id); self.start_session(id, Some(protocol::start_prompt(&self.layout, &rec)));` and immediately emits `ClearStage::Done` (`:231`), skipping `ClearStage::Reset` and `ClearStage::Brief` even while the restarted session may still be running its login check or delivering its launch brief.
  - **Fix:** Emit `ClearStage::Reset` before `stop_session`/`start_session` and set `rt.clear_brief_wait = 1` so `Brief` and `Done` fire when the restarted session's brief is actually delivered.

- **M4-RR3 (low)** — `crates/am-engine/src/trust.rs:110-131` (`mark_trusted_hooked`):
  - **Problem:** Two minor Windows filesystem edge cases: (a) if `dir` (the parent directory of `path`, e.g. a custom `claude_config_path` inside a not-yet-created folder) does not exist, `fs::write(&tmp, &body)` fails with `NotFound` because `fs::create_dir_all(dir)` is not called; (b) on Windows, if a concurrent Claude Code process briefly holds `.claude.json` open without `FILE_SHARE_DELETE` during `fs::rename(&tmp, path)` (`:130`), `rename` returns `PermissionDenied` (`os error 5`) immediately instead of retrying within the `0..MAX_TRIES` loop.
  - **Fix:** Call `fs::create_dir_all(dir)?;` before writing `tmp`, and on Windows treat `ErrorKind::PermissionDenied` from `fs::rename(&tmp, path)` as retryable inside the `0..MAX_TRIES` loop (removing `tmp` and sleeping briefly before the next attempt).

- **M4-RR4 (info)** — `crates/am-engine/src/runtime.rs:7` (module imports):
  - **Problem:** Unused import `Provider` (`use crate::provider::{Provider, Telemetry};`) left over from the `floor.rs` split triggers a `#[warn(unused_imports)]` compiler warning.
  - **Fix:** Remove `Provider,` from `crates/am-engine/src/runtime.rs:7`.

