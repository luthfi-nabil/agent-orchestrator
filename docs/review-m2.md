# Review: Milestone 2 (Features 9, 12-15) — COMPLETE

Reviewer (worker-m2-review), 2026-11-14. Read-only review against `CLAUDE.md` Features 9 and 12-15 and `docs\plan.md` sections 3.6-3.8 and the milestone 2 task table. Inputs read first: `docs\test-report-m2.md`, `docs\review-m1.md`, `Progress\worker-m2-fix-2026-11-14.md`. No product code changed. Nothing committed.

First session stopped PARTIAL at Claude 5-hour usage 88%. **Completed 2026-11-14 by worker-m3-review** (section "Completion" at the end).

## Verdict (final): APPROVE

R1, the only must-fix, is fixed and has unit tests (worker-m2-r1). The leftover scope was reviewed (see "Completion"); it adds later items R10-R12 and no new must-fix. Earlier provisional verdict was APPROVE WITH FIXES.

The queue, floor map and provider registry follow the plan closely. Floors are well isolated: one engine thread, per-floor `Floor` state, per-floor OS file lock (`am-core/src/floorlock.rs`), per-floor terminal and index maps. No cross-floor race was found. One must-fix: the screen proof of submit can confirm a prompt that was never submitted, and the agent's messages are then filed as handled and lost.

Checks:
- `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`: started with a private target folder; **result not seen before the stop**. The Tester and worker-m2-fix both report them green (215+4 tests, clippy clean).
- Clean room: no leftover legacy names in the code (`god` alias gone, L12 done; the only `"god"` left is in a test, `am-engine/tests/provider_wiring.rs:438`). Not checked: assets and `design\`.

## Folded-in M1 "L" items (plan milestone 2)
| L | Status found |
|---|---|
| L1 temp `done` delivered before teardown | done: `router.rs:47-80` finishes the temp, appends the note, then delivers; a `done` to an unknown address goes to the parent or `lead` |
| L2 `.agentmonitor/` in `.git\info\exclude` | done: `floor.rs:241`, `git.rs:23`, tested |
| L3 12-hex ids, `create_new` | done: `am-core/src/message.rs:94-129` |
| L7 no injection at a permission prompt | done: `queue.rs:452-457` (`at_permission_prompt`) |
| L8 engine owns the message index | done: engine `engine.rs:514`; `am-app` reads no floor files outside tests (only a `canonicalize` at `app.rs:734`) |
| L9 permanent agent model | not checked (out of time budget; no test failure points at it) |
| L10 retry Enter replaced by proof | done: `floor.rs:1185-1210` |
| L12 drop `god` | done |

---

## Must fix before commit

### R1 (medium): screen proof can confirm a prompt that was never submitted; its messages are then lost
- **Status: FIXED (2026-11-14, worker-m2-r1).** `InFlight` now holds `snippet_before` (occurrences of the prompt's first line in the full terminal text before the paste) and `snippet_seen` (set just before Enter when the count rose). `screen_proof()` accepts only `snippet_seen && !row.contains(snippet)` (plus output since Enter, as before). A collapsed paste placeholder is never seen, so it falls back to the ack file or the 2-try timeout. Counting ignores whitespace (wrapped lines) and uses the whole history, so a plain shell that runs each pasted line at once still counts as seen. **Verified:** new unit tests `screen_proof_collapsed_paste_is_not_proof`, `screen_proof_repaint_with_nothing_submitted`, `screen_proof_accepts_seen_then_gone`, `snippet_seen_across_a_wrapped_line` in `floor.rs`; `cargo test --workspace` all pass (incl. 23 engine_extra), `clippy --all-targets -D warnings` and `fmt --check` clean. Not run: a live agy/opencode check; no fake-CLI integration test for the placeholder case (unit level only).
- **Where:** `crates/am-engine/src/floor.rs:1458-1466` (`screen_shows_submit`), used at `floor.rs:1163-1183`; snippet built at `queue.rs:504-511`.
- **Problem:** for every provider without hooks (`agy`, `gemini`, `opencode`, `codex`, `cursor`, `custom`) proof is "any output since Enter, and the first 24 characters of the prompt are not on the cursor row". It never checks that the snippet *was* on the cursor row before Enter.
- **Failure scenario:** a TUI collapses a long paste into a placeholder (for example "[Pasted text +20 lines]"), or hides its cursor on another row, or the wake text's first line wraps. The snippet is then never on the cursor row. Enter is swallowed (the CLI was still loading, or a dialog took it), a spinner or status repaint writes a few bytes, and the item is marked `delivered`. When the screen goes quiet, `finish_turn` (`floor.rs:1288-1293`) returns the wake's message ids and they are filed as handled. The agent never saw them; nothing is retried; the user sees "delivered". This breaks F12.5 ("each delivery is confirmed").
- **Fix:** record at paste time whether the snippet is visible on the input row (or anywhere on screen). Accept screen proof only when it was seen before Enter and is gone after, plus output or `ScreenState::Busy`. When the snippet was never seen, do not use screen proof: rely on the ack file or let the item time out and fail. Add an engine test with a fake CLI that shows a placeholder instead of the pasted text and ignores Enter.

---

## Later milestone (log as tasks; not blocking)

| # | Sev | Where | Problem | Fix |
|---|-----|-------|---------|-----|
| R2 | low | `queue.rs:70-84` (`Runtime::fail`) | A failed item sets the agent `Idle` unconditionally. In telemetry mode, if the prompt was in fact submitted but the hook line was lost, the agent is busy; after the user presses Resume the next item is typed into a running turn. | Leave the state to telemetry / quiet detection; set Idle only in quiet mode. |
| R3 | low | `floor.rs:1328-1354` | A queued brief retry that fails sets `brief_report`, and the brief tracker's own `Failed` sets it again later: the lead can get two "unconfirmed brief" messages for one agent. | Report once per brief (flag on the runtime). |
| R4 | low | `am-core/src/queue.rs:288-318` (`move_item`) | Assumes queued items are contiguous. `add_front` (brief, clear, re-printed wake) inserts at index 0 ahead of a `Delivering`/`Failed` item, so Up/Down can hop a queued item over a failed one. | Move only among queued items by skipping non-queued positions. |
| R5 | low | `engine.rs:257-300` (`open_inner`) | Check-then-act: the duplicate and tab-cap checks release the lock before the floor is pushed. Two opens of the same folder at once both pass; the second fails on the file lock with "already open in another window" instead of `AlreadyOpen`, and the tab cap can be passed by one. | Reserve the folder key in `floors` (or a pending set) under the same lock. |
| R6 | low (plausible) | `provider_login.rs:87-104` | `wait_with_output` after `try_wait` reads the pipes to EOF; if the CLI (through a `.cmd` shim) left a grandchild holding stdout, the login thread blocks. On timeout `child.kill()` ends only the direct child (`cmd.exe`), leaving the CLI running. Not reproduced. | Read the pipes on helper threads with the same timeout; run the check inside a Job Object (as `am-term` does) and terminate the job. |
| R7 | low | `engine.rs:150-240` | All floors tick on one thread. Any slow floor step (`Floor::open`, `start_all`, `close` waiting for a job to empty, git worktree) stalls every other floor's queue delivery and UI events. Correct, but a responsiveness risk with 8 tabs. | Measure tick time per floor in the event log (M5); split later if needed. |
| R8 | low | `floor.rs:755-761`, `provider_registry.rs:261` | A provider-level `allow_api_keys` keeps API keys for every agent on that provider even when the agent's own setting is off. The plan says "per-agent opt-out". | Document it on the Providers screen, or require the agent setting too. |
| R9 | info | F13.2 | Env stripping does not cover keys a CLI reads from its own files (for example a `.env` file or a settings file holding an API key). | Login check could report the CLI's auth mode where it prints one (milestone 7). |

## Not reviewed in the first session (done below, see "Completion")
- `cargo test` / `clippy` result of this run.
- `am-app`: tab bar, Queue tab, Providers screen (`screens/tabs.rs`, `queue.rs`, `providers.rs`, `engine_backend.rs`), including whether the UI still reads floor files (L8).
- `provider_screen.rs` markers per provider; `provider_registry.rs` launch lines and quoting (command injection through settings); `brief.rs` long-brief file path.
- `spawner.rs` / `router.rs`: temps per floor, L1, L3, queue drop at teardown.
- `appstate.rs` tab restore and `app.json` writes; `TestBrief` / `LoginInTerminal` (`cmd /c start` argument quoting).

## Completion (worker-m3-review, 2026-11-14)

The "Not reviewed" list above, item by item:

| Item | Result |
|------|--------|
| `cargo test` / `clippy` | Clippy `-D warnings` clean (second run). Tests: all M1-M2 suites pass; `engine_extra`, `engine_flow`, `provider_wiring` time out under parallel load and pass 23/23, 14/14, 13/13 with `--test-threads=1` (load flakiness, see R12). |
| `am-app` tab bar, Queue tab, Providers screen, L8 | No floor file reads in the UI (L8 done). Provider version and login checks run on a helper thread (`engine_backend.rs:164`), not on the UI thread. No defect found in a code read; real Iced rendering not exercised (no GUI driver). |
| `provider_screen.rs` markers | Not re-read line by line; covered by `provider_wiring` tests (permission prompt, brief code), which pass. |
| `provider_registry.rs` launch lines and quoting | Arguments are passed as a vector (no shell) when the CLI resolves to an `.exe`. One plausible risk when it does not: R10. |
| `brief.rs` long brief | Over 1500 characters the brief goes to `brief.md` and the launch line only points to it (`brief.rs:15-94`). OK. |
| `spawner.rs` / `router.rs` (L1, L3, queue drop) | L1 and L3 done (table above). A temp's open queue items are dropped and logged at teardown (`spawner.rs:263-285`). OK. |
| `appstate.rs` tab restore, `app.json` | Atomic write (`appstate.rs:93`); tabs in order plus `active`; closing picks the neighbour (`:121-134`). OK. |
| `TestBrief` / `LoginInTerminal` quoting | `LoginInTerminal` runs the user's own login command through `cmd /c start ... cmd /k <command>` (`floor.rs:1726-1731`). The command comes from the user's settings, so this is not an injection path. See R11. |

### Later items added

| # | Sev | Where | Problem | Fix |
|---|-----|-------|---------|-----|
| R10 | low-med (plausible, not reproduced) | `am-engine/src/provider.rs:218-225`, `provider_registry.rs:245-255` | When a `.cmd`/`.bat` shim cannot be resolved to its `.exe`, the CLI is started as `cmd.exe /c shim.cmd <args>` with the start brief as a positional or flag argument. `cmd.exe` re-parses that line: a `"` in the brief (goal text, or a temp objective written by the orchestrator) ends the quoting and a following `&`, `|` or `>` runs as a command; `%NAME%` expands even inside quotes. | When the program is `cmd.exe`, never put free text on the line: always use the `brief.md` file path route; or escape for cmd (`^` before metacharacters, double `%`). Add a test with a brief holding `" & echo x`. |
| R11 | info | `floor.rs:1715-1739` | The login terminal inherits the app's full environment, including any API key variables that agents have stripped (F13.2). Harmless for a login, but a CLI may prefer the key and report "logged in" by key, not by subscription. | Remove the same API key variables in the login terminal. |
| R12 | low | `am-engine/tests/engine_extra.rs:92-100` and the other PTY suites | 25 s waits fail when other builds run at the same time (10 failures in one parallel run, 0 when serial). A flaky suite hides real regressions. | Longer timeout under load, or run the PTY suites with one thread (for example a `[[test]]` harness setting or a note in `run.md`). |

### Final must-fix list
None open. R1 fixed.
