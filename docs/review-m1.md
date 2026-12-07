# Review: Milestone 1 (Features 1-3)

Reviewer (worker-review-m1), 2026-11-12. Read-only review of `app\crates\*` against `CLAUDE.md` (Features 1-3, Rules) and `docs\plan.md` (sections 2-3, milestone 1 tasks). Also read `docs\test-report-m1.md` and the `Progress\` notes. No product code was changed. Nothing committed.

## Verdict: APPROVE WITH FIXES

The slice is well built: clear crate boundaries, atomic writes, single-writer rules respected, good test coverage (real PTYs in the engine tests). Six issues must be fixed before the user commits. Most are Windows process and terminal-input risks that the tests do not exercise.

Checks I ran:
- `cargo test --workspace`: 122 passed, 0 failed, 0 ignored.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo fmt --all -- --check`: clean.

Clean room: Names, the theme and the folder layout are the project's own. One leftover name is listed as L12.

---

## Must fix before commit

### M1 (high): stopping an agent kills only the top process; its children keep running
- **Status:** **FIXED** (2026-11-12). Per-session Job Object nested under the app-wide job (`am-term/src/job.rs`); `PtySession::kill` terminates the job, then waits for the child and the job to empty. Verified: `session::tests::kill_ends_the_whole_process_tree` (cmd + ping both gone, job count 0). Not done: the child is not spawned suspended, so a grandchild started in the first milliseconds could escape; the job is assigned right after spawn.
- **Where:** `crates/am-term/src/session.rs:297` (`kill` calls `ChildKiller::kill`, which is TerminateProcess on the direct child), `crates/am-engine/src/winjob.rs:47` (one app-wide job with KILL_ON_JOB_CLOSE, used only when the app exits), `crates/am-engine/src/floor.rs:399` (`stop_session`).
- **Failure scenario:** a Claude agent is running a tool (a `cargo build`, a shell, an MCP server) when the user archives or restarts it, or when a temp sends `done`. `claude.exe` dies, but its child processes keep running until the app closes. Then:
  - (a) For a temp, `git worktree remove --force` and `remove_dir_all` (`spawner.rs:248`, `spawner.rs:262`) fail on Windows because the orphans hold files open. The report says "could not be cleaned up" and the agent folder is left behind.
  - (b) On `RestartAgent` (`floor.rs:448`), `start_session` runs straight away with `--resume <same session id>` while the old process tree may still be exiting.
  - (c) If the `.cmd` fallback is used (`provider.rs:125`, `cmd.exe /c claude.cmd`), killing `cmd.exe` leaves the whole CLI running headless and still using quota.
- **Fix:** give each agent its own Job Object. Assign the child to it, and on stop call `TerminateJobObject`, then wait for the job to empty (or for the child to exit, up to a few seconds) before restarting or tearing down. Spawn the child suspended (or assign it before it can start children) so early grandchildren do not escape the job. Nest the per-agent jobs under the app-wide job so a crash still kills everything.

### M2 (high): injected text is not sanitised, so a message body can drive the agent's terminal
- **Status:** **FIXED**. `keys::sanitize_paste` strips ESC, C0 (except `
`, `	`), DEL and C1 controls; `paste_bytes` always applies it. Verified: `keys::tests::paste_cannot_escape_bracketed_mode_or_inject_controls` (`ESC[201~`, Ctrl+C, Shift+Tab, CR).
- **Where:** `crates/am-term/src/keys.rs:128` (`paste_bytes`), called by `session.rs:254` with wake text built from message bodies (`protocol.rs:130`, `message.rs:245`).
- **Failure scenario:** another agent (or, in milestone 6, a Slack or webhook message) sends a body that contains `ESC[201~`. That sequence closes the bracketed paste early. Everything after it is then read as typed keys, for example `\x03` (Ctrl+C, which interrupts or exits the CLI), `ESC[Z` (Shift+Tab, which changes the permission mode) or `\r` (which submits a partial prompt). Without bracketed paste, raw control characters are written straight through.
- **Fix:** before pasting, remove `ESC` and every C0 control character except `\n` and `\t` (and remove C1 controls) from the injected text. Add a unit test with `\x1b[201~` and `\x03` in a body.

### M3 (medium): an agent whose turn is interrupted stays "active" forever and is never woken again
- **Status:** **FIXED**. Telemetry mode: Active with no telemetry for `interrupt_idle` (60 s) and a quiet terminal goes Idle and clears `in_flight`; wake messages stay in `inbox\` and print again. Verified: `interrupted_turn_without_stop_hook_returns_to_idle_and_is_woken_again` (prompt, no Stop, recovers, second message wakes).
- **Where:** `crates/am-engine/src/floor.rs:651` (only `Stop` sets Idle in telemetry mode), `floor.rs:711-737` (an in-flight injection expires only if `!started`), `floor.rs:803` (`can_inject` needs Idle).
- **Failure scenario:** the user presses Esc during a turn (Claude Code does not run the `Stop` hook on a user interrupt), or the CLI fails mid-turn without exiting. The state stays `Active`. A wake that already saw its prompt never expires. No later message is injected until the user types a new prompt by hand. Mail piles up in `inbox\` with no visible reason.
- **Fix:** in telemetry mode, add a fallback. If the state is `Active`, no telemetry has arrived for N seconds (for example 60), and the terminal has been quiet for the quiet window, set Idle and clear `in_flight`. Leave the wake's messages in `inbox\` so they are printed again. Add an engine test that sends a prompt with no `Stop`.

### M4 (medium): inject blocks the engine thread, and user keys can land between the paste and Enter
- **Status:** **FIXED**. `inject_line` is split into `inject_begin` (paste) and `inject_finish` (Enter, sent by `update_runtime` on a later tick); user keys typed in between are held and sent after Enter; the retry Enter now obeys the typing guard. Verified: `session::tests::inject_does_not_block_and_holds_user_keys_until_enter`; the engine thread no longer sleeps.
- **Where:** `crates/am-term/src/session.rs:246-268` (sleeps from 300 ms up to 4.3 s), called from `floor.rs:851` inside `tick()` on the single engine thread. The retry Enter is at `floor.rs:720-728`.
- **Failure scenario:**
  - (a) Five agents are woken in the same tick, and the engine thread stalls for up to about 20 s. UI commands (archive, send message, temps switch) and terminal redraw events wait behind it, so the app looks frozen.
  - (b) The writer lock is released between the paste and the `\r`, and the typing guard is checked only before the paste. If the user types into the pane in that window, their keys are submitted inside the injected prompt. Plan 3.2 says the two "never interleave".
  - (c) The 6 s retry `\r` ignores the typing guard, so it can submit whatever the user is typing at that moment.
- **Fix:** make the inject a two-step state in the tick. Step 1 writes the paste and records the time. Step 2, on a later tick, sends Enter once output is quiet. While step 2 is pending, hold the user's keys for that session (or check `since_user_input` again before Enter). Apply the typing guard to the retry Enter as well.

### M5 (medium): the root `agent-requests\` folder accepts requests from any agent, while `PROTOCOL.md` says other agents are ignored
- **Status:** **FIXED**. Only `agents\leadgent-requests\` is scanned; the floor-root folder is no longer created or read; `PROTOCOL.md` text updated. Verified: `agent_requests_in_floor_root_folder_are_ignored`; the earlier agent-request tests now use the lead folder.
- **Where:** `crates/am-engine/src/agent_requests.rs:270-286` (the floor-root folder is always scanned), `protocol.rs:55` ("Requests from other agents are ignored"). Every Claude agent gets `--add-dir <floor root>` (`provider.rs:273`), so every agent can write there.
- **Failure scenario:** any agent, including a temp, can create permanent agents in any folder with the lead's permission mode (possibly bypass), or clear and restart its peers. The documented rule ("orchestrator only") is not true, which defeats the user's control over the floor. The root `spawn-requests\` has the same exposure, but plan 2.4 allows that.
- **Fix:** scan only `agents\lead\agent-requests\`, and drop the root folder from the scan and from `PROTOCOL.md`. Otherwise, make the doc say anyone can write there. Recommended: lead folder only.

### M6 (medium): `ANTHROPIC_API_KEY` is passed on to the agent CLI (F1.2 "not an API key")
- **Status:** **FIXED**. `ANTHROPIC_API_KEY` and `ANTHROPIC_AUTH_TOKEN` are always in `inherited_env_to_remove()` (also when unset here). Verified: `provider::tests::api_credentials_are_always_stripped_from_child_env`.
- **Where:** `crates/am-engine/src/provider.rs:178` (`inherited_env_to_remove` strips only `CLAUDE_CODE_*`, `CLAUDECODE` and similar).
- **Failure scenario:** if the user has `ANTHROPIC_API_KEY` (or `ANTHROPIC_AUTH_TOKEN`) set in their environment, the CLI uses the key instead of the subscription login, and the user is billed per token without knowing. The test report marked this as "Not checked".
- **Fix:** add `ANTHROPIC_API_KEY` and `ANTHROPIC_AUTH_TOKEN` to the removed variables (an opt-out setting is fine). Add a unit test.

---

## Later milestone (log as tasks; not blocking)

| # | Sev | Where | Problem | Fix |
|---|-----|-------|---------|-----|
| L1 | med | `router.rs:77-80`, `router.rs:103` | The temp `done` path kills the temp before delivery. If every delivery fails, the file goes to `.failed`, but the temp stays registered (dead) and keeps counting toward the temps cap. | Call `remove_temp` on the failure path too, or deliver first and kill after. |
| L2 | med | `spawner.rs:142`, layout | Worktrees live in `<project>\.agentmonitor\worktrees\`, which is inside the repo's working tree, and nothing excludes `.agentmonitor/` from git. A user's `git add -A` in the project picks up the registry, telemetry and inboxes. | Write `.agentmonitor/` to `.git/info/exclude` when a floor opens on a repo, or keep worktrees outside the repo. |
| L3 | med | `message.rs:95`, `fsutil.rs:26` | The message id has a 24-bit random suffix, and `write_inbox` replaces an existing file. A collision silently overwrites a delivered message (the Tester measured about 0.5% per 500-message burst). | Widen the suffix (12 hex characters) or create the file with `create_new` and retry. |
| L4 | low | `router.rs:172` | The hop limit counts only `in_reply_to` chains. Two agents that ping-pong without `in_reply_to` loop without bound. | Covered by the circuit breaker (M4 in the plan). Note it there. |
| L5 | low | `registry.rs:176-213` | `update` changes the in-memory record field by field. A later validation error (bad `cwd`) leaves earlier fields changed in memory but not saved. | Validate the whole patch first, or work on a clone and swap it in. |
| L6 | low | `registry.rs:257`, `spawner.rs:111` | Names that slug to Windows device names (`con`, `nul`, `aux`, `prn`, `com1`-`com9`, `lpt1`-`lpt9`) give an agent folder Windows cannot create. | Append a suffix when the slug is a reserved device name. |
| L7 | low | `floor.rs:684-710` | Generic (quiet-time) adapter: a CLI waiting at a permission prompt goes quiet, is treated as idle, and the wake paste plus Enter answers the prompt. | Look for a prompt marker on screen before injecting, when the dedicated Antigravity adapter is built. |
| L8 | low | `am-app/src/engine_backend.rs:333-357`, `:426-445` | The UI thread re-reads and parses every inbox, `.done` and `.sent` file of every agent every 2 s; the cost grows forever. Terminal history is rebuilt and cloned on every frame where the scrollback length changes. This also departs from plan 2.2 ("the UI never touches floor files"). | Have the engine own the message index and send changes; cache history rows and append to them. |
| L9 | low | `agent_requests.rs:342` | `create` from the lead uses `default_temp_model` for a permanent agent. | Use a default agent model, or require `model`. |
| L10 | low | `floor.rs:720-728` | If the `UserPromptSubmit` hook is slow (the hook starts the full GUI binary; Defender's first scan of a new debug build can take seconds), the retry Enter fires on a prompt that was already submitted. Usually harmless. | Raise the retry delay, or check the screen for the pasted text before resending. |
| L11 | low | `am-app/src/main.rs` | No `windows_subsystem = "windows"`, so opening the app from Explorer also opens a console window. The hook helper mode needs a console, so use a separate small helper binary, or attach the console only in hook mode. | Milestone 7 packaging. |
| L12 | low | `router.rs:145`, `am-app/src/screens/form.rs:39` | Clean room: `god` is accepted as an alias for the lead and is a reserved id. | Drop `god` and keep `lead` and `orchestrator`. |

## Plan deviations (accepted, already recorded)
- `vt100` instead of `alacritty_terminal`, and an in-house terminal widget (decided in M1-B03).
- Polling every 250 ms instead of `notify`. The plan allows a poll fallback, and 250 ms is quicker than the 2 s it allows.
- `--resume <session id>` instead of `-c`, and `--append-system-prompt-file` instead of `--append-system-prompt`. Both are improvements, confirmed in the spike.
- The spike document is `spike-claude-pty.md`; the plan names it `spike-claude-cli.md`. Cosmetic.
- Clear has no summary step yet (planned for milestone 3).
- `agent-requests\` (fix B3) is new and not in plan 2.4. Add it to the plan's on-disk layout.

## Not reviewed in depth
Iced screen code (`screens/*`, `theme.rs`, `fake.rs`) was read only for disk and terminal access, not for layout or design faithfulness. The Designer and the user gate cover that.
