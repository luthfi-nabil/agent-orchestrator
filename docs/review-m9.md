# Review, milestone 9: hardening and release (card AMN-25)

Reviewer: worker-m9-review (Claude Opus 5.5, fallback for Argon), 2026-11-17. Plan: `plan-m9.md` (tasks M9-*, criteria H1-H9). Inputs: `Progress/Backend-Developer-M9-2026-11-17.md`, `Frontend-Developer-M9-2026-11-17.md`, `Backend-Developer-M9-fix-2026-11-17.md`, `test-report-m9.md`, `backlog.md`, `architecture.md`, `review-m6.md` to `review-m8.md`. Reviewed on the current tree; edits by worker-m7-fix and worker-m8-fix that were in flight are ignored. Review only: no code changed, no tests run by me (the Tester's run stands: 683 pass, 1 load flake).

## Verdict: APPROVE WITH FIXES

The hardening work is broad and mostly sound: typed errors with a code table and a uniqueness test, every `let _ =` sorted, a masked app log and crash file, the engine thread under `catch_unwind` with a banner, a recovery pass that removes only what it can tie to the app, outbox-derived message ids (no double delivery after a kill), one running app, a two-program release with a static runtime and no foreign DLLs, skills per provider backed by a real spike, and the large UI files split with 0 warnings. Four defects must be fixed before merge-ready: two crash and process-safety rules that the backlog and test report mark done but that do not work on the real path (M9-1, M9-2), the release build showing "dev" for its commit and date (M9-3), and an incomplete backlog (M9-4).

Counts: 4 must fix (M9-1 to M9-4), 16 later (M9-R1 to M9-R16). Section "Open findings of milestones 1 to 8" is the M9-F07 / M9-B12 input.

## Must fix

| # | Where | Finding | Failure | Fix |
|---|-------|---------|---------|-----|
| M9-1 | `am-core/src/queue.rs:244-259` `Queue::load`; `am-engine/src/queue.rs:72-97` `prove`; test `am-engine/src/recovery_tests.rs:153-183` | Recovery rule 2 / H3b: "`delivering` becomes `queued` unless its proof exists (hook line, ack file); then `delivered`". `Queue::load` only looks at the item's own `proof` field. The engine sets `proof` and `Delivered` in the same in-memory step (`prove`), so `queue.json` never holds `delivering` with a proof. The proof the plan names (the `UserPromptSubmit` hook line in telemetry, the ack file) is never read. The test writes a `delivering` + `proof` item by hand, a state the engine cannot produce, so H3b reads PASS. | The app is killed after a prompt was typed and submitted (hook line written) but before the next queue save. After restart the item is `queued` again and the prompt is typed a second time: the agent does the task twice. That is the case H3b exists for ("never typed twice when proof exists"). | In the recovery pass (not in `Queue::load`, which `ensure_runtime` also calls), for each `delivering` item look for proof written after the item's `delivering` time: a submit hook line in the agent's telemetry, or the ack file / one-time code for a Brief; mark `delivered` when found. Replace the test with one that writes a `delivering` item without `proof` plus a telemetry submit line, then reopens the floor. |
| M9-2 | `am-engine/src/session.rs:69` and `:183` (`p.check_login(&cmd, &SystemRunner)`); `am-engine/src/provider_login.rs:66-110` `SystemRunner::run` | M2-R6 ("login check can hang on a grandchild's pipe; kill ends only `cmd.exe`") is marked done in `backlog.md`, but only the Providers-screen check and the limits poll were moved to `run_captured` (Job Object, reader threads). The login check that runs before every agent start still uses `SystemRunner`: no Job Object, `child.kill()` ends only the direct child, and `wait_with_output()` after exit reads the pipes to the end. H3d also names the login check. | A provider CLI started through a `.cmd` shim (Claude Code, OpenCode on Windows) leaves a grandchild that keeps stdout open, or hangs: the thread never answers, `login_pending` never clears, and the agent never starts and shows no reason. If the app dies during the check, the grandchild is not in a job and keeps running. | Make `SystemRunner::run` call `run_captured` (same environment removal, same timeout), so every login check runs in the Job Object with bounded pipe reads. Add a test that runs `check_login` through `SystemRunner` on a command that spawns a sleeping grandchild and returns within the time limit. |
| M9-3 | `am-app/src/screens/about.rs:17-28` (`option_env!("AM_GIT_COMMIT")`, `AM_BUILD_DATE`); `am-app/build.rs`; `am-engine/build.rs:24-25`; `am-engine/src/version.rs` | `cargo:rustc-env` from `am-engine/build.rs` applies to the `am-engine` crate only. `am-app/build.rs` sets no such variable, so in `am-app` both `option_env!` calls are always `None`. | In every build, release included, the About dialog shows commit "dev" and build date "dev", and the window title reads "Agent Monitor 0.1.0 (dev)", while `VERSION.txt` and the `app-start` event show the real commit. H4e ("version, commit and build date agree in the title, About, `VERSION.txt` and `app-start`") fails. The Tester saw "(dev)" in a debug caption and marked it PARTLY. | Use `am_engine::version::{VERSION, COMMIT, BUILD_DATE}` in `about.rs` (one source, as the backend's wiring list asked) and delete the `option_env!` copies. Add an `am-app` test that `title_version()` contains `am_engine::version::COMMIT`. |
| M9-4 | `docs/backlog.md`, sections "Milestone 6 review findings" and "Milestone 7 and 8 review findings" | H1a / H1c: every finding of the milestone 6, 7 and 8 reviews is to be a row with a status. The M6 section omits M6-R2, M6-R3, M6-R4, M6-R11, M6-R13, M6-R14 and M6-R15; four of these are still open in the code (see the open-findings table). `review-m7.md` and `review-m8.md` now exist, and the file still says they do not. A5 is marked "gap, not examined" although the checks now live in `am-engine` (`engine_backend/providers.rs:5-31` only calls `check_install_login` on a worker thread). | The backlog, which is the milestone's exit list, says less is open than is. M9-F07 and M9-B12 would close with seven M6 findings never looked at. | Add the seven M6 rows and all M7 (5 + 15) and M8 (6 + 12) rows with owner and status from the table below; set A5 to `found fixed`; record the decisions on the "closed, not fixed" rows this review accepts (section "Accepted as closed, not fixed"). |

## Later (next pass, before the release is cut)

| # | Where | Finding | Fix |
|---|-------|---------|-----|
| M9-R1 | `am-engine/src/recovery.rs:262-277` `repair_temps` | Rule 3 / H3c: a temp's leftover worktree is only reported ("remove it with `git worktree remove`") and its branch is never looked at. H3c asks that no worktree or branch of that temp is left. | Run `git worktree remove --force` and delete the temp's branch (both only for an id found as `temp-start` in the log, as now); report a failure as a `warn`. Test with a real worktree. |
| M9-R2 | `am-engine/src/recovery.rs:290` `sweep_orphan_copies`; `am-engine/src/session.rs:24-31` `ensure_runtime` | Only JSON that does not parse is quarantined. A `queue.json` that parses but does not match the schema (an agent edited it, a field type changed) or cannot be read at that moment makes `Queue::load` fail: the sweep then treats every `q-*` copy of that agent as orphaned and deletes it, and `ensure_runtime` starts an empty queue whose first save overwrites the file. Plan rule 8: no file is silently replaced by an empty one. | On a load error, quarantine the file (as for a parse error) before using a default, and skip the attachment sweep for that agent. |
| M9-R3 | `am-engine/src/engine.rs:150-165` `start_with_state` | A corrupt `app.json` or `limits.json` is renamed and logged to the app log only. The user loses every tab, provider setting and secret name with no message in the window (H3f asks for an `error` shown). | Keep the quarantine results and emit them as `Fault` (`floor.file_corrupt` or a new `app.file_corrupt`) once the UI is connected. |
| M9-R4 | `am-engine/build.rs:27`; `scripts/package.ps1:33-34` | `rerun-if-changed=../../../.git/HEAD` points at `D:\Koding\AgentMonitor\.git\HEAD`, which does not exist (the repository is `app\.git`). Cargo reruns a build script whose watched file is missing on every build, so `am-engine` and everything above it recompile each time. Also: the commit is stamped from a tree that is always dirty here (the user commits later), and "build date" is the commit date. | Watch `../../.git/HEAD` and the ref it names; append `-dirty` when `git status --porcelain` is not empty; stamp the real build date (or rename the field "commit date" everywhere). |
| M9-R5 | `am-app/src/app/update/window.rs:60-64`; `main.rs:44-48, 78-80` | The demo backend (`AM_DEMO=1`) skips the single-instance mutex and starts from a default window, but still writes `%APPDATA%\AgentMonitor\window.json`. A demo run beside the real app (used for the user-guide screenshots, M9-DOC02) overwrites the real window state. | Do not save the window state when `demo` is set. |
| M9-R6 | `am-engine/src/single_instance.rs:67-95` | The second start focuses the first top-level window whose title contains "Agent Monitor", hidden windows included. A browser tab or editor titled "Agent Monitor ..." can be raised instead, and the real window stays behind. | Match the app's own window (class name, or the process id from a value the first instance stores) and skip windows that are not visible. |
| M9-R7 | `am-app/src/faults.rs:44-57, 97-101` | The toast is global: a fault from a background tab pops over the current folder's floor (F14.2: nothing crosses floors). "Clear all" empties the lists of every floor, not the one shown. | Toast only faults of the active floor (count the others on their tab); clear only the active floor. |
| M9-R8 | `am-engine/src/floor.rs:347-367` `fault` | The `error` log line is masked, but `ErrorView.text` and the old `Error(text)` go to the UI unmasked, the same gap M5-R1 closed for log events. With M8-2 (secrets not registered after a restart) masking is also empty in the app log. | Pass `text` through `eventlog::mask_text` before building the `ErrorView`; fix M8-2. |
| M9-R9 | `am-core/src/skills.rs:55-63` `plan_for`; `am-engine/src/floor/agent_memory.rs:76-84` `skills_root` | A `skillsDir` set on the Providers screen is joined under the agent folder without a check. `..` parts leave the folder, and a part such as `C:` replaces the whole path (`Path::join` with a prefix), so install and remove act outside the agent folder. | Accept only relative paths with normal components (no `..`, no prefix, no root); refuse others on save with a reason. |
| M9-R10 | `am-app/src/shortcuts.rs:75-80`, `term.rs:326-327` | `Ctrl+1..9`, `Ctrl+L` and `Ctrl+Tab` are taken from a focused terminal. `Ctrl+L` is the redraw/clear key of most CLIs. H6b: app shortcuts never fire while the terminal has focus, except the terminal's own. | Keep `Ctrl+L` for the CLI (focus the composer with `Ctrl+Shift+L` or `Esc` then `Ctrl+L`), or make the pass-through list a setting; update the `F1` sheet. |
| M9-R11 | 68 functions over 100 lines (`backlog.md`, "H9a") | Accepted for version 1 for Iced `view` builders. Not accepted for the two dispatchers: `floor.rs` `handle` (340 lines) and `fake/sim_more.rs` `send` (526 lines). | Split the dispatchers by command area (as `app/update/*.rs` did for the UI); list the remaining `view` builders by name in `backlog.md`. |
| M9-R12 | `am-engine/src/provider_registry.rs:319-359` `CustomProvider` | M9-B09 built one mid-turn setting for the `custom` provider; the plan also asked for values per custom command. There is one `custom` record per app, so this is accepted as closed, not fixed, if `backlog.md` says so. | Add the row with the reason. |
| M9-R13 | `am-engine/tests/chat_flow.rs`, `queue_flow.rs` | Load flakes that move between runs: assertions on outbox and queue state before the engine has finished filing. | Wait for the final state (poll with a deadline), as the other suites do. |
| M9-R14 | `am-engine/src/api.rs:258`, `floor.rs:365-367`; `am-app/src/engine_backend.rs:828`; `examples/*.rs` | `EngineEvent::Error(String)` is still emitted beside `Fault`; the real UI drops it, the demo backend and the examples still use it. Two paths for one event. | Remove `Error` once the demo backend emits `Fault`; update the examples and the doc comment. |
| M9-R15 | `am-engine/src/applog.rs:127-153` | `crash-*.txt` files are never pruned (only `app-*.log`). | Keep the newest 20 crash files. |
| M9-R16 | Deliverables not yet made | `scripts/test.ps1` (M2-R12, H7c), `docs/manual-run-m9.md` (M9-T05, H7d), `docs/manual-checklist.md` (M9-T06, H7e), the soak (M9-T07, H7f), the kill tests with the `EngineConfig` switch (M9-T03, H3c, H3d), the user guide and doc updates (M9-DOC02, M9-DOC03, H8a-H8d), stored floors `tests/fixtures/floors/m1..m8` (H4g). Not code defects, but the milestone cannot close without them. | Run the remaining Tester and Documentation tasks; re-run `package.ps1` without `-SkipChecks` on the release candidate. |

## Accepted as closed, not fixed

These "closed, not fixed" rows of `backlog.md` are accepted with the stated reason: T1-S1, M2-R2, M2-R9 (the user guide must say it), M2-NT1, OBS-M5-01 (moves to M9-DOC03), A12 (`#[doc(hidden)]`), M3-R11 (the four mockup extras, OQ8). Also accepted: H6a (keyboard focus on buttons, rows and tabs: Iced 0.14 has no focusable buttons; the shortcuts and `Ctrl+K` give a keyboard path), sidebar width in H6e (no drag handle exists), M9-R12 above. Not accepted: A5 as "gap" (it is found fixed, M9-4).

## Criteria still open after this review

| Criterion | State |
|-----------|-------|
| H1a, H1c | Open until M9-4 |
| H1b | Not shown per fix; accepted as the named tests, but no "fails before" proof exists |
| H2d | Open until M8-2 and M9-R8 |
| H2e | Unit test `a_panic_writes_a_crash_file_with_message_and_backtrace` exists (`applog.rs:179`); the test report says NOT RUN by mistake |
| H3b | Fails (M9-1) |
| H3c, H3d | Fail or not run (M9-R1, M9-2, M9-R16) |
| H3f | Partly (M9-R2, M9-R3) |
| H4c, H4f, H4g, H4h, H4i | Not run on the packaged app |
| H4e | Fails (M9-3) |
| H6b | Partly (M9-R10) |
| H7c-H7f, H8a-H8d | Not done (M9-R16) |

## Checked and fine

- Error codes: `am-core/src/errcode.rs` table with a uniqueness test; `Floor::fault` writes one masked `error` line, a tracing line and a `Fault` event; every code raised by source (`error_codes_tests`); `let _ =` in non-test engine and core code carries a `harmless:` reason.
- App log: masked writer, 7 files kept, panic hook writes `crash-<time>.txt` with backtrace (`applog.rs:91-153`); `panic = "unwind"` in the release profile.
- Engine thread under `catch_unwind` with `EngineStopped` within 2 s (`tests/engine_stopped.rs`).
- Recovery rule 1 (`router.rs:124-205`, `:401-430`): the message id is derived from sender, file name, bytes, recipient and modified time; a delivered copy is filed, not delivered again; the `done` chat mirror is de-duplicated by message id (`chat.rs:662`).
- Recovery rules 3 to 5 remove only items tied to the app (logged temp ids, owner ids, own temp names, age over 10 minutes); `.git` and `worktrees` are never entered (`recovery.rs:160-211`).
- One running app: named mutex taken before `app.json` is read (`main.rs:76-88`).
- `run_captured` (`provider_login.rs:414-486`): app job plus own job, terminate on time-out, pipe readers with a 2 s grace; used by the Providers-screen check and the limits poll. `shell_line_is_plain` refuses separators, redirects and line breaks before `cmd /C`.
- Release: `windows_subsystem = "windows"` in release only, `am-helper` console binary, helper path from `hook_program()`, missing helper reported in release (`floor.rs:201`), static CRT for both toolchains, `dist\` git-ignored, `package.ps1` never commits.
- Skills per provider: answers follow the spike; OpenCode and `custom` install off with the reason; one-time move out of `.claude/skills` logged per skill and reported on failure (`skills.migrate`).
- Custom provider mid-turn settings read from the saved setting on each Steer, no restart.
- UI split: `app.rs` 813 lines, `engine_backend/`, `model/`, `guard_m5/`, `fake/`; no crate-level `allow(dead_code)`; no non-test file over 1,000 lines.

## Open findings of milestones 1 to 8 (input for M9-F07 and M9-B12)

FE = frontend (M9-F07), BE = backend (M9-B12), TST/DOC/DES = other owners. "In flight" = being fixed now by worker-m7-fix or worker-m8-fix; not re-checked here.

| ID | Owner | Short | State seen 2026-11-17 |
|----|-------|-------|-----------------------|
| M2-R12 | TST | `scripts/test.ps1` for the pseudo-terminal suites | open |
| M3-NT2 | TST | Plan-board revert without hooks untested | open |
| M4-R12 | FE | Archive view stale after a later trim | open |
| M6-R2 | FE | `ComposerMsg` results (`Picked`, `PastedImage`, ...) carry no agent id; land on whoever is selected (`app/update/composer.rs:84-105`) | open |
| M6-R3 | FE | Every Ctrl+V starts PowerShell before a text paste (`attach.rs:17-22`) | open |
| M6-R4 | FE, BE | Attachment limits are UI constants; engine reads settings; `PROTOCOL.md` hard-codes them (`composer.rs:27-29`) | open |
| M6-R7 | BE | Edit copies left after the item started delivering | open |
| M6-R8 | BE | No attachment count in the Steer `queue-add` log; user Steers not capped | open |
| M6-R11 | FE | `off_reason` does not cover a stopped or not-started agent (`composer.rs:14-25`) | open |
| M6-R12 | TST | Real Steer into a busy agy agent | open (quota) |
| M6-R13 | FE | Chip thumbnails, mid-turn column, history 20 vs 30 | open |
| M6-R14 | FE | Cancel Steer picks the first item with `steer`, not the first `Queued` one (`app/update/composer.rs:129-139`) | open |
| M6-R15 | BE | Expired forced item is `Cancelled`, plan says `failed`; message ids not marked (`queue.rs:764`) | open |
| M7-1 | BE | Post to the user counted by the ping-pong rule | in flight |
| M7-2 | BE | Reply post after a card answer has no deliveries | in flight |
| M7-3 | FE | Read marker set to the newest row; thread replies stay unread | in flight |
| M7-4 | FE | Markdown: inline code, bold, italic, links not drawn | in flight |
| M7-5 | FE | "Open" runs `cmd /C start` with an unescaped file name | in flight |
| M7-R1 to M7-R7, M7-R10, M7-R11, M7-R13 | BE (R10 both) | See `review-m7.md` | in flight or open |
| M7-R8, M7-R9, M7-R12, M7-R14, M7-R15 | FE | See `review-m7.md` | in flight or open |
| M8-1 | BE | Engine `TabStore` rewrites stale `app.json` over secret names and approval setting | in flight |
| M8-2 | BE | `Secrets::register_all` never called: no masking after a restart | in flight |
| M8-3 | BE, FE | Ask me shows approval text from agent-writable `tasks.json` | in flight |
| M8-4 | BE, FE | `PROTOCOL.md` and Connections say `agent-monitor secret run`; packaged app needs the `am-helper.exe` path | in flight |
| M8-5 | BE | Webhook body inlined into a temp objective without the size and marker rule | in flight |
| M8-6 | BE | Approval and hold answers also send the normal card-answer message | in flight |
| M8-R1 to M8-R9, M8-R11, M8-R12 | BE | See `review-m8.md` | in flight or open |
| M8-R10 | FE | Waiting approvals count with a "clear" action | open |
| R0.4, A9, OBS-M5-01 | DOC | Assumptions, `plan.md` section 2, fleet fields (M9-DOC03) | open |
| R10.5, GUI-NT | TST | Manual real-CLI script; by-hand checklist (M9-T05, M9-T06) | open |
| Q4 | DES | Skill catalogue still drawn in `agent-detail.html`, `index.html`, `mock-memory.js` (M9-D01 drew the change as stills only) | open |

## Fixes (worker-m9-m12-fix, 2026-11-17)

| # | Fix | Test |
|---|-----|------|
| M9-1 | New `recovery::prove_interrupted`, run in `Floor::open` before `count_interrupted` and before any queue loads. For each `delivering` item it looks for proof: a `UserPromptSubmit` hook line stamped after `queue.json` was last saved (the file is saved when an item becomes `delivering`), or the Brief's one-time code in the ack file. Found: the item gets `proof` and `Queue::load` makes it `delivered`; otherwise `queued` (a Steer fails) as before. One submit line proves one item. New `Queue::load_raw` reads the file with no rule applied. The recovery report no longer counts proven items as "queued again". | `a_delivering_item_with_a_submit_hook_line_after_the_save_is_delivered_not_typed_twice` (no `proof` field in the file; an old submit line and a later non-submit hook do not count), `a_delivering_brief_whose_code_is_in_the_ack_file_is_delivered` |
| M9-2 | `SystemRunner::run` builds the command as before (same environment removal) and calls `run_captured`: Job Object, reader threads, 2 s pipe grace, terminate at the time limit. `Captured` gained `code`. A time-out still answers `None`. | `the_login_check_does_not_hang_on_a_grandchild_holding_the_pipe` (`cmd /C start /b ping ...`, answer within 8 s), `the_login_check_reports_the_exit_code_and_both_streams` |
| M9-3 | `screens/about.rs` reads `am_engine::version::{VERSION, COMMIT, BUILD_DATE}`; the `option_env!` copies are gone. | `the_title_and_about_carry_the_engine_stamp` |
| M9-4 | `backlog.md`: seven M6 rows added (R2, R3, R4, R11, R13, R14, R15), R7 and R8 aligned with the review; the stale "review files do not exist" section replaced; sections for the M9 and M12 reviews added with every finding and its state; A5 set to `found fixed`. The M7 and M8 later-item sections are kept by their fix owners. | n/a (document) |

Later items M9-R1 to M9-R16 are rows in `backlog.md`.
