# Agent Monitor: plan for milestone 9, hardening and release

Planner (worker-m9-plan), 2026-11-15, card AMN-25. Plan only: no code, no mockups. Same shape as `plan.md` section 3.10 and its milestone 6 task list. `plan.md` is not edited here; the orchestrator merges the pointers (section 10).

Read for this plan: `CLAUDE.md`, `plan.md` (sections 2, 3.6 to 3.10, 4, 5, 6), `architecture.md`, `architecture-review.md`, `review-unfinished-milestones.md` (Q1 to Q24), `review-m1.md` to `review-m5.md`, `test-report-m1.md` to `test-report-m5.md`, `run.md`, and the memory notes of the earlier Planners, Reviewers and the Tester. A short search of the code on 2026-11-15 gave the "Seen" column of the backlog (Appendix A).

## 1. Scope

Milestone 9 comes after milestones 6 (composer), 7 (shared inbox) and 8 (automations). It adds no feature. It ends when:

1. every parked review and test finding is fixed, or closed with a written reason (Appendix A);
2. the app survives a crash or a kill with no lost message and no leftover process;
3. the oversized files are split and errors carry a code and an agent;
4. every acceptance criterion of `plan.md` section 6 has a pass or fail in one final table;
5. a portable folder for Windows runs the app with no installer and no Rust on the PC (user decision Q20);
6. the user docs describe the app as built.

Not in milestone 9: Slack (not in version 1), an installer, other operating systems, an auto-updater, Features 18 and 19 (milestones 10 and 11).

**User decisions that bind this milestone**

| Decision | Source | Effect here |
|----------|--------|-------------|
| Release is a portable folder, Windows only | Q20 | Section 2.5; plan assumption A1 (other systems) is dropped |
| Skills on other providers stay "Unverified"; check each provider in hardening | Q3 | Section 2.6, task M9-B08 |
| No skill catalogue in version 1; a folder picker instead | Q4 | Picker is built; the mockups still draw the catalogue (M9-D01) |
| No API key for any provider | Feature 13 | Checked again on the release build (H4f) |
| Never commit; all code under `app\` | `CLAUDE.md` | The package script writes to `app\dist\`, which git ignores |

## 2. Design

### 2.1 The backlog is one list

Parked items sit in ten files today (review R0.3). Appendix A is the full list: 81 items, each with its source, what a code search showed on 2026-11-15, and the task that owns it. Documentation copies it to `docs\backlog.md` (M9-DOC01) and keeps the status column current. Rules:

- A task starts by checking that each of its items is still open. Line numbers in the reviews are old; find the function by name.
- An item already fixed gets a test if it has none, then status `done (found fixed)`.
- An item the owner decides not to fix needs one line of reason and the Reviewer's yes. Status `closed, not fixed`.
- Findings from the milestone 6, 7 and 8 reviews are added to the same file when they exist (section 2.10).

### 2.2 Typed errors and an app log (architecture review item 6)

Today the engine reports `EngineEvent::Error(String)`: no agent, no code. `tracing` is a dependency and is used 0 times. There are 113 `let _ =` in `am-engine\src`.

New record in `am-engine\src\api.rs`, plain data:

```json
{ "code": "queue.full", "severity": "warn | error", "agent": "<id or null>",
  "text": "cannot add a prompt for builder: queue is full (100 items)", "time": "<ISO 8601>" }
```

| Part | Rule |
|------|------|
| `code` | `<area>.<what>`, lowercase. Areas are the engine module names: `queue`, `router`, `session`, `spawner`, `board`, `memory`, `skills`, `clear`, `provider`, `trust`, `budget`, `limits`, `breaker`, `composer`, `chat`, `automations`, `secrets`, `floor`, `engine`. The list of codes is a `const` table in a new `am-core\src\errcode.rs`, with a unit test that no code is used twice. |
| `severity` | `error`: what the user asked for did not happen. `warn`: the app carried on (a file could not be removed, a retry was needed). |
| Where it goes | `EngineEvent::Error(ErrorView)` to the UI; one `error` event in `log.jsonl` (new kind, group "app") with the same fields, masked like every event. |
| `let _ =` | Each one in `am-engine` and `am-core` is one of three things: (a) a write of user or floor data: replaced by a reported `warn` or `error`; (b) harmless, with a comment that says why (a kill on a process that already ended); (c) removed. The count of class (a) at the end is 0. |
| App log | `tracing` with a file writer: `%APPDATA%\AgentMonitor\logs\app-<date>.log`, 7 files kept. Needed because the release build has no console. It holds start-up, panics, engine warnings and helper thread failures; never a secret (the same mask table as `log.jsonl`) and never terminal content. |
| Panic | A panic hook writes the message and backtrace to `%APPDATA%\AgentMonitor\logs\crash-<time>.txt`. A panic on the engine thread reaches the UI as a red banner ("The engine stopped: <first line>. Restart the app.") instead of a window that looks alive and does nothing. |

UI: an error is a toast with the agent's name and the text; "Details" shows the code and time. The newest 50 errors of a floor are listed in a drawer opened from the status bar (count badge). Design: M9-D01.

### 2.3 Crash safety and restart recovery

"Crash" means: the app is killed (Task Manager, power loss, a panic) at any moment. The floor files are the truth, so recovery is a pass over the files when a floor opens. New engine module `am-engine\src\recovery.rs`: `fn recover(layout, registry) -> RecoveryReport`, called once from `Floor::open` before the first tick. It owns no state after that. Each step is logged as one `recovery` event (new kind, group "app") and the report is shown once (section 2.8).

| # | What can be left behind | Recovery rule |
|---|-------------------------|---------------|
| 1 | Outbox file copied to the inbox but not yet moved to `outbox\.sent\` | The message id is derived from the outbox file, so a second delivery would write the same inbox name. Delivery checks `inbox\` and `inbox\.done\` for the id first and only moves the outbox file. No duplicate wake. |
| 2 | Queue item in state `delivering` | Becomes `queued` again unless its proof exists (hook line, ack file); then `delivered`. Exists since milestone 2 (`recover_interrupted`); re-tested here for every item kind, `delivery: now` included. A Steer that was in flight is `failed` with reason "app closed", not retyped. |
| 3 | Temp half torn down: registry entry without a folder, folder without an entry, worktree left in `worktrees\`, branch left in git | Entry without folder: removed, `temp-done` logged with `recovered: true`. Folder or worktree without entry: removed only if its name matches a temp id found in `log.jsonl`; anything else is left and reported. |
| 4 | Attachment copies half written, or copies whose owner (queue item, message, chat post) no longer exists | Removed. Draft files in `%TEMP%\AgentMonitor\drafts\` older than one day: removed (exists since milestone 6). |
| 5 | Temp files of atomic writes (`*.am-tmp-*`, `.tmp`) and skill staging folders (`.installing-*`, M4-R10) | Removed when older than 10 minutes. |
| 6 | Clear flow cut off between summary and reset | The `handoff.md` stamp says "context clear requested"; the Clear item is still first in `queue.json`, so the reset runs after the restart. Tested, no new code expected. |
| 7 | CLI processes still running after the app died | Each agent's CLI runs in a Windows Job Object that ends its processes when the app's handle closes (`am-term`). Verified by test H3d; the login check and the limits poll get the same treatment (M2-R6). |
| 8 | `usage.json`, `limits.json`, `tasks.json`, `registry.json`, `app.json` half written | Cannot happen (temp file then rename). A file that does not parse is renamed `<name>.corrupt-<time>`, a default is used, and an `error` is shown. No file is ever silently replaced by an empty one. |
| 9 | Floor `.lock` left by a dead app | The lock is an OS file lock and dies with the process. A second running app on the same floor still gets "already open". |
| 10 | Mission run or webhook request in flight (milestone 8) | Filled in from the milestone 8 plan: a run that was started but has no result is marked "interrupted", never run twice. |

One app at a time: a second start of `agent-monitor.exe` finds a named mutex, brings the first window to the front and exits (open question OQ7). `app.json` therefore has one writer.

### 2.4 Structure: finish the refactors (architecture review items 3 to 9)

State on 2026-11-15 (line counts from the working tree, milestone 6 in progress):

| File | Lines | Target | Task |
|------|-------|--------|------|
| `am-app\src\fake.rs` | 2,914 | under 800 behaviour + seed data in `fake_seed.rs`; no engine rule re-implemented | M9-F01 |
| `am-app\src\engine_backend.rs` | 2,209 | a folder `backend\`: `mod.rs` (the `Backend` impl), `send.rs`, `poll.rs`, `map_floor.rs`, `map_queue.rs`, `map_board.rs`, `map_guard.rs`, `map_chat.rs`; each under 800 | M9-F00 |
| `am-app\src\app.rs` | 1,908 | under 1,000: the split into `app\update\*.rs` exists (12 files); move what is left (state structs, tests) out | M9-F00 |
| `am-app\src\model.rs` | 1,852 | a folder `model\` by area, each under 800 | M9-F00 |
| `am-app\src\screens\guard_m5.rs` | 1,095 | split by panel | M9-F00 |
| `am-engine`, `am-core` | largest 893 | no file over 1,000 at the end | M9-B06 checks |

Other structure work:

- **Doubled command type** (items 4 and 5): planned as the first task of milestone 7. If milestone 7 did it, milestone 9 only checks it. If not, it is done here before any other frontend task (M9-F00 grows; the Planner of milestone 7 says which).
- **Provider checks in the UI crate** (item 5): PATH and login checks move to `am-engine\src\provider_login.rs`; `pending_top` in the adapter is replaced by a `top` flag on `QueueAdd`. Same condition as above.
- **`#![allow(dead_code)]`** on all of `am-app`: removed; dead code is deleted, not silenced one item at a time.
- **Test support** (item 8): `am-engine\tests\common\` exists. Every suite uses it; `m4_extra.rs`, `m4_fix.rs`, `m5_extra.rs`, `m6_composer.rs` and `engine_extra.rs` are renamed after what they cover (`clear_flow.rs`, `memory_flow.rs`, `guardrails_extra.rs`, `composer_flow.rs`, `agents_flow.rs`). The pseudo-terminal suites run one at a time by a script, not by remembering a flag (M2-R12).
- **Plan section 2 against the code** (item 9): Documentation writes the corrected text; the orchestrator merges it into `plan.md`.

No behaviour changes in M9-F00, M9-F01 and M9-T01. Proof: the test count before and after is the same or higher, and all pass.

### 2.5 Release: a portable folder for Windows (Q20)

**What the user gets**

```
AgentMonitor-1.0.0-win-x64\
  agent-monitor.exe        the app (windowed, no console)
  am-helper.exe            console helper: hook, secret
  README.txt               10 lines: unzip anywhere, start agent-monitor.exe, where data lives, how to remove
  VERSION.txt              version, git commit, build date, Rust version
  THIRD-PARTY.txt          licences of the crates in the build
  docs\                    the user guide (section 2.9), as .md
AgentMonitor-1.0.0-win-x64.zip
AgentMonitor-1.0.0-win-x64.zip.sha256
```

**Rules**

| Topic | Rule |
|-------|------|
| Two programs (L11, L10) | `agent-monitor.exe` is built with `windows_subsystem = "windows"`: started from Explorer it opens no console. The helper modes move to a second small binary, `am-helper.exe` (new crate `am-helper`, depends on `am-core` only): `am-helper hook <event>` and `am-helper secret run NAME -- <cmd>`. It starts in milliseconds, which also removes the slow-hook retry of L10. `agent-monitor hook ...` keeps working for one version: it forwards to the same code. |
| Helper path | The generated per-agent CLI settings (`provider-settings.json`) name the helper by absolute path, found beside the running `agent-monitor.exe`. They are rewritten at every agent start, so a folder that was moved works after the next start. A missing helper is an `error` at app start ("am-helper.exe is missing beside the app"), not a silent loss of telemetry. |
| No install step | Nothing is written outside the unzipped folder at "install" time. No registry key, no service, no PATH change, no file association. |
| Where data lives | Unchanged: floors in `<project>\.agentmonitor\`, app state in `%APPDATA%\AgentMonitor\`, secrets in Windows Credential Manager. The portable folder itself holds no user data, so it can be replaced by a newer one (OQ2). |
| No extra runtime | Static C runtime (`-C target-feature=+crt-static` in `app\.cargo\config.toml`), so no Visual C++ redistributable. `dumpbin /dependents` on both programs lists only DLLs that ship with Windows 10 and 11. |
| Release profile | `[profile.release]` exists in `Cargo.toml`; set and record: `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "unwind"` (the panic hook of section 2.2 needs it), `debug = false`. |
| Version | One version in the workspace `Cargo.toml` (`0.1.0` today, `1.0.0` at release, OQ9). A `build.rs` in `am-app` stamps the git commit and build date. The version shows in the window title, the About dialog, `VERSION.txt` and the `app-start` event. |
| Icon and file properties | Own art (clean-room rule): `app\assets\icon.ico`, set as the program icon and the window icon with a build script (`winresource`). File properties carry the name and version. |
| Signing | None. Windows SmartScreen may warn on the first start; `README.txt` says so (OQ3). |
| Updates | By hand: unzip the new folder, delete the old one. No network call of any kind is made by the app itself. |
| Older floors | A floor made by any earlier build opens in the release build: every saved type has `serde(default)` on newer fields. Tested with stored floors from milestones 1 to 8 (`am-engine\tests\fixtures\floors\`). |
| Remove | Delete the folder. `README.txt` lists the three data places for a full clean-up. |
| Package script | `app\scripts\package.ps1`: checks a clean `cargo fmt` and `clippy`, runs the release build, builds the folder and the zip in `app\dist\`, writes the SHA-256, runs `dumpbin`, prints the sizes. `dist\` is added to `.gitignore`. The script never commits or tags. |
| Graphics | Iced draws through the GPU. On a PC where that fails the app falls back to the software renderer instead of a blank window; the choice can be forced with the environment variable `AM_RENDERER=software` (documented in troubleshooting). |

### 2.6 Skills on every provider (Q3) and the custom provider's mid-turn setting

**Skills.** Today a skill is copied to `agents\<id>\.claude\skills\<name>\` for every provider and marked "Unverified" for all but Claude Code. Claude Code is proven (`test-report-m4.md`, run R4.1: loaded through `--add-dir`). For the others nothing shows they read that folder.

Step 1 is a spike, not code: `docs\spike-skills-providers.md` (M9-B08). For each provider installed and logged in on this PC (Antigravity, OpenCode; Gemini, Codex and Cursor only if they can run by then): where the CLI looks for skills or rule files, whether a folder outside the working folder can be added, and one run with a marker skill (the `zebra-ritual` method of R4.1: the agent must repeat a marker that exists only in the skill). The answer per provider is one of three:

| Result | What the app does |
|--------|-------------------|
| Reads skills from a folder | New field `skillsDir` in the provider's capability record (relative to the agent folder, for example `.claude\skills`); install, list and remove use it; support shows "Verified (<CLI version>)". Existing skills of that provider's agents are moved once, with a `skills` log event. |
| Reads no skills, or only from the working folder | Install is off for agents on that provider with the reason shown ("<CLI> does not load skills from the agent folder"). Skills already copied stay listed as "not loaded by this CLI" and can be removed. The app never writes into the user's working folder. |
| Could not be run (not installed, login refused) | Stays "Unverified", as today, with the date of the check. |

`skillsDir` is editable on the Providers screen like the other capability fields, so the user can correct it after a CLI update. The `custom` provider gets `skillsDir` empty (install off) until the user sets it.

**Custom provider: `midTurnInput` and `midTurnSendKey`.** Milestone 6 made both fields part of the capability record and editable per provider (M6-B04, M6-F03). The gap named in the milestone 5 backend report is the `custom` provider: it had no way to set them. Milestone 9 closes it end to end (M9-B09, M9-F06): the two fields save to `app.json` for `custom`, reach the engine with no restart, are used by the next Steer, and each custom command the user defines can carry its own values. Default stays `interrupt` with no send key. A test drives the fake provider through both values.

### 2.7 On-disk changes in milestone 9

Every new field has a default; files written by earlier builds load unchanged.

| Where | Change |
|-------|--------|
| `%APPDATA%\AgentMonitor\logs\` | New: `app-<date>.log` (7 kept), `crash-<time>.txt` |
| `%APPDATA%\AgentMonitor\app.json` | Window state gains `maximized`, `monitor`, `sidebarWidth`; provider records gain `skillsDir`; `custom` gains `midTurnInput`, `midTurnSendKey` when missing |
| `<floor>\log.jsonl` | New kinds `error` and `recovery` (group "app") |
| `<floor>\*.corrupt-<time>` | A file that did not parse, kept for the user |
| `agents\<id>\<skillsDir>\` | Skills folder per provider (section 2.6); `.claude\skills` stays the default |
| `am-engine\tests\fixtures\floors\m1` ... `m8` | Stored floors for the upgrade test |
| `app\dist\`, `app\scripts\package.ps1`, `app\assets\icon.ico`, `app\.cargo\config.toml` | Release build |
| New crate `am-helper` | Console helper binary |

### 2.8 UI work (screens)

No new screen. Changes go on the existing ones; the Designer draws them first (M9-D01).

| Area | What |
|------|------|
| Keyboard | Every action reachable without a mouse. Tab and Shift+Tab move focus in reading order with a visible focus ring; Enter activates; Esc closes a dialog or drawer. Shortcuts: `Ctrl+1..9` screens, `Ctrl+Tab` and `Ctrl+Shift+Tab` folder tabs, `Ctrl+T` open folder, `Ctrl+W` close tab (with the existing confirmation), `Ctrl+N` new agent, `Ctrl+K` jump to an agent by name, `Ctrl+L` focus the composer, `F1` shortcut sheet. Keys typed while the terminal pane has focus still go to the CLI (assumption B4); `Ctrl+Shift+F` stays the terminal search. A dialog keeps focus inside itself. |
| Empty states | One for every list: no folder open, no agents, empty queue, empty board column, no questions, no memory notes, no skills, no events for this filter, no chat posts, no missions, no webhooks, no secrets. Each says what the thing is and has the one button that fills it. |
| Error states | A screen whose data could not be read shows the reason and "Retry", never a blank area. Provider not installed, not logged in, brief unconfirmed, helper missing, floor already open, file corrupt (section 2.3 rule 8). |
| Errors | Toast and error drawer of section 2.2. |
| Recovery notice | After a start that recovered something: one dismissible line ("Recovered after the last close: 2 queued items, 1 temp removed") with "Show" opening the event log filtered to `recovery`. |
| Window | Size, position, maximised state and sidebar width come back after a restart. A saved position that is off every connected screen is moved onto the main screen. Smallest window size 1100 x 700; under it the layout scrolls instead of overlapping. |
| About | Version, commit, build date, data folders (each with "Open"), link to the user guide in the folder. |
| Backlog UI items | Listed in Appendix A under M9-F02: the "Find" button on every terminal header, skill name rule, archive view refresh, handoff order, Ask draft kept until saved, question id on an answer, "not sent, Resend" on an answer, new card column choice, card deps, "clear without a summary?" question, the per-provider API key note. |
| Mockup clean-up | The skill catalogue is removed from `agent-detail.html`, `index.html`, `mock-memory.js` (Q4). |

### 2.9 User docs

Written by Documentation from the app as built, in `app\docs\user\`, copied into the portable folder. Plain language, one screenshot per screen (taken from the demo backend, `AM_DEMO=1`).

| File | Holds |
|------|-------|
| `getting-started.md` | Unzip, first start, open a folder, the orchestrator, first agent, what "subscription CLI, no API key" means |
| `agents-and-providers.md` | Create, archive, restore; the seven providers, what is verified on which CLI version, login check, brief check, trust setting |
| `talking-to-agents.md` | Composer (Send, Steer, attachments), queue, chat (shared inbox), Ask me |
| `board.md` | Kanban, ticket keys, plan board, questions |
| `memory-and-skills.md` | `memory.md`, Rules, archive, handoff, clear; skills per provider |
| `guardrails.md` | Breaker levels, budgets, usage-limits meter, pause reasons, fleet file |
| `automations.md` | Missions, pending runs, webhooks on 127.0.0.1 and running a tunnel, approval setting, secrets |
| `files-reference.md` | Every file of a floor and of `%APPDATA%\AgentMonitor\`, who writes it; the message format; for people who write their own agents |
| `troubleshooting.md` | The symptoms table of `run.md` grown to the real cases; where the logs are; how to reset a floor |
| `shortcuts.md` | The key list of section 2.8 |

Also rewritten: `docs\run.md` (it still says "no code exists yet"), `docs\architecture.md` (new modules, typed errors, the helper crate), and the text for `plan.md` section 2.

### 2.10 Placeholder: findings from the milestone 6, 7 and 8 reviews

Not known when this plan was written (milestone 6 is being built; 7 and 8 are being planned). The orchestrator adds them here and to `docs\backlog.md` when each review is done, as rows of this table. Two tasks hold them: **M9-B12** (backend) and **M9-F07** (frontend); the Tester covers them in M9-T02.

| ID | Source | Finding | Owner | Status |
|----|--------|---------|-------|--------|
| (M6-R..) | `docs\review-m6.md`, `docs\test-report-m6.md` | to be added | | |
| (M7-R..) | `docs\review-m7.md`, `docs\test-report-m7.md` | to be added | | |
| (M8-R..) | `docs\review-m8.md`, `docs\test-report-m8.md` | to be added | | |

Already known and expected in those rows: the unverified `interrupt` providers of milestone 6 (Gemini, Codex, Cursor), and the plan note that milestone 7 may move attachment ownership from the queue item to the chat post (recovery rule 4 must follow it).

## 3. Tasks

Owner short names as in `plan.md` section 5: **DES** Designer, **BE** Backend Developer, **FE** Frontend Developer, **TST** Tester; also **DOC** Documentation and **REV** Reviewer. Criteria codes: `H1` to `H9` are defined in section 6; `F..` codes are those of `plan.md` section 6. Backlog ids are those of Appendix A.

| ID | Owner | Task | Depends on | Criteria |
|----|-------|------|------------|----------|
| M9-D01 | DES | Mockups for milestone 9: the list in section 5 (new `design\states.html`, `design\shortcuts.html`; changes to `agent-detail.html`, `floor.html`, `providers.html`, `board.html`, `ask-me.html`, `index.html`, `mock-memory.js`). | none | H6a-H6g |
| M9-B01 | BE | Queue, router, breaker and guard fixes: M2-R2, M2-R3, M2-R4, M4-RR1, M4-RR2, M4-RR4, M5-R1, M5-R3, M5-R4, M5-R5, M5-R6; check L1, L4, L7 and T1-S1 and close or fix each. | none | H1a, F6.3, F8.1b, F8.1h, F8.5, F11.2c, F12.3, F12.5 |
| M9-B02 | BE | Engine and floors: one shared limits state for all open floors (M5-R2); folder reserved under the lock when a floor opens (M2-R5); tick time per floor measured and logged when a tick passes 100 ms (M2-R7); one `now_iso`; `EngineHandle` no longer public. | none | H1a, F8.4d, F8.4f, F14.1 |
| M9-B03 | BE | Board fixes: M3-R3, M3-R4, M3-R5 (engine part: `AnswerAsk` carries the question's `askedAt` and is refused when it does not match), M3-R6 (an answer that could not be sent is kept as "not sent" and can be resent), M3-R8, M3-R9, M3-R10. | none | H1a, F4.1, F4.3, F5.2 |
| M9-B04 | BE | Memory and skills fixes: M4-R5, M4-R6, M4-R8, M4-R9, M4-R10, M4-R11 (engine side), M4-R13, M4-R14, M4-R15, M4-R16, R4.4 (exact Rules heading, core and one shared function for the UI). | none | H1a, F6.1, F6.2, F6.3, F7.1 |
| M9-B05 | BE | Windows and process safety: M2-R10 (no free text on a `cmd.exe` line), M2-R6 (login check and limits poll in a Job Object, pipes read with a timeout), M2-R11 (login terminal without API key variables), M2-R8 and M2-R9 (state the rule; report the CLI's sign-in mode where it prints one), M4-RR3, L5, L6, L9, L12. | none | H1a, H3d, F13.2, F15.3, F15.6 |
| M9-B06 | BE | Typed errors and the app log (section 2.2): `errcode.rs`, `ErrorView`, `error` event kind, every `let _ =` sorted into the three classes, `tracing` to a file, panic hook, engine-thread panic reported to the UI; `//!` header on the two files that lack one; no file over 1,000 lines in `am-engine` and `am-core`. | M9-B01 to M9-B05 (it touches every module) | H2a-H2f, H9a |
| M9-B07 | BE | Crash safety (section 2.3): new `recovery.rs` with the ten rules, the `recovery` event, the report to the UI, corrupt-file handling, one running app (named mutex). | M9-B01; beside M9-B06 | H3a-H3h |
| M9-B08 | BE | Skills per provider (section 2.6): first the spike `docs\spike-skills-providers.md`; then `skillsDir` in the capability record, install, list and remove through it, the three outcomes, the one-time move. | spike: none. Code: M9-B04 | H5a-H5c |
| M9-B09 | BE | Custom provider: `midTurnInput` and `midTurnSendKey` saved, loaded, applied with no restart, per custom command; test with the fake provider for `join`, `join` + key, `interrupt`. | none | H5d, F16.2e |
| M9-B10 | BE | Release build (section 2.5): new crate `am-helper` (hook, secret) and the forward from `agent-monitor hook`; windowed subsystem (L11, L10); helper path in generated settings; release profile; static runtime; version stamp; icon and file properties; `scripts\package.ps1`; `.gitignore` entry for `dist\`; software renderer fallback. | M9-B06 | H4a-H4i |
| M9-B11 | BE | Only if milestone 7 did not do it: remove the doubled command type and move provider checks into the engine (architecture review items 4 and 5). Otherwise: check and close. | first, before M9-F00 | H9c |
| M9-B12 | BE | Backend findings of the milestone 6, 7 and 8 reviews (section 2.10). | those reviews | H1c |
| M9-F00 | FE | Refactor, no behaviour change (section 2.4): `app.rs` under 1,000 lines, `engine_backend.rs` into `backend\`, `model.rs` into `model\`, `guard_m5.rs` split, `#![allow(dead_code)]` removed. All `am-app` tests stay green. | M9-B11 if it is needed | H9a, H9b |
| M9-F01 | FE | Shrink the demo backend: seed data in `fake_seed.rs`, behaviour under 800 lines, no engine rule copied; provider checks no longer imported from it. | beside M9-F00 | H9a, H9d |
| M9-F02 | FE | UI backlog: M5-R7, M4-R7, M4-R11 (UI lock removed), M4-R12, M4-R17, M3-R5 (UI part), M3-R6 ("not sent", Resend), M3-R7, M3-R11 (column choice in New card, deps in Edit card, sender and proof label on Ask me), R4.3 ("clear without a summary?"), M2-R8 note on the Providers screen. | M9-F00, M9-D01, command shapes of M9-B03 and M9-B04 | H1a, H1b |
| M9-F03 | FE | Errors in the UI: toast with agent and text, "Details" with code and time, error drawer with a count, the engine-stopped banner. | M9-F00, M9-D01, M9-B06 | H2a, H2f |
| M9-F04 | FE | Keyboard: focus order and ring on every screen and dialog, the shortcuts of section 2.8, the shortcut sheet on `F1`. | M9-F00, M9-D01 | H6a, H6b |
| M9-F05 | FE | Empty and error states on every screen; window state restore with the off-screen guard and the smallest size; About dialog; recovery notice. | M9-F00, M9-D01; notice needs M9-B07 | H6c-H6g |
| M9-F06 | FE | Providers screen: skills folder with its verified mark and date per provider; mid-turn input and send key editable for `custom`. Skills tab: install off with the reason where the provider does not load skills. | M9-B08, M9-B09, M9-D01 | H5b, H5c, H5d |
| M9-F07 | FE | Frontend findings of the milestone 6, 7 and 8 reviews (section 2.10). | those reviews | H1c |
| M9-T01 | TST | Test support, no behaviour change: every engine suite uses `tests\common\`; the five suites named after a milestone are renamed after their feature; `scripts\test.ps1` runs the pseudo-terminal suites one at a time with a private target folder and prints one table (M2-R12). | none | H9e |
| M9-T02 | TST | One or more tests per backlog fix, following each finished BE and FE task; the two NOT TESTED board rows (M3-NT1, M3-NT2). Each row of `docs\backlog.md` gets the name of its test. | each fix task | H1a, H1b |
| M9-T03 | TST | Crash tests: the engine is killed at set points (a test-only switch in `EngineConfig`) for each rule of section 2.3, then the floor is opened again; one test that kills the real process and checks no CLI process is left. | M9-B07 | H3a-H3h |
| M9-T04 | TST | Full automated regression: stored floors of milestones 1 to 8 open in the new build; every criterion of `plan.md` section 6 (F1.1 to F17.x, F10.x; not F16.8, F18, F19) mapped to its tests in one table; `fmt`, `clippy -D warnings`, zero compiler warnings; the suites pass on the release build too. | all BE and FE tasks | H7a-H7c |
| M9-T05 | TST | Manual run with real CLIs from PowerShell, script `docs\manual-run-m9.md`, with a quota budget stated before the run (section 7): every installed and logged-in provider does start, brief proof, one queued prompt, one Steer, one message between agents, one clear, one skill, limits meter. Providers that cannot run are listed as not run with the reason. | release candidate from M9-B10 | H7d, H5a |
| M9-T06 | TST | Checklist by hand on the packaged build, `docs\manual-checklist.md`: every row that an earlier report marked NOT TESTED for want of a person at the window (GUI-NT), the keyboard pass, empty and error states. The Tester prepares it and runs what it can from screenshots; the user runs the rest (about 30 minutes). | release candidate | H7e, H6a |
| M9-T07 | TST | Soak and speed on the release build with the fake provider: 2 hours, 8 folder tabs, 3 agents each, messages flowing; memory and handle count flat after the first 15 minutes; no engine tick over 250 ms; log rotation happens. | release candidate | H7f |
| M9-T08 | TST | Release check and the final report `docs\test-report-m9.md`: the portable folder from a path with spaces and from another drive, no console window, `dumpbin` list, helper found after the folder is moved, second start, checksum; then the final pass or fail table per criterion. | M9-T04 to M9-T07 | H4a-H4i, H7g |
| M9-DOC01 | DOC | `docs\backlog.md` from Appendix A; kept current at each hand-off; milestone 6 to 8 findings added when they arrive. | none | H1a |
| M9-DOC02 | DOC | User guide in `docs\user\` (section 2.9) with screenshots from the demo backend. | UI tasks done | H8a, H8b |
| M9-DOC03 | DOC | `run.md` rewritten; `architecture.md` brought up to date; corrected text for `plan.md` section 2 and for the fleet file fields (architecture review item 9, OBS-M5-01); assumptions A1 to A10 and B1 to B8 marked decided or accepted by use (R0.4). The orchestrator merges the `plan.md` parts. | M9-B06, M9-B10 | H8c, H8d |
| M9-R01 | REV | Review of the whole milestone against this plan: every backlog row, the refactors, the release folder. Blocks merge-ready until its must-fix list is empty. | M9-T08 | all |

33 tasks: 1 Designer, 12 Backend, 8 Frontend, 8 Tester, 3 Documentation, 1 Reviewer.

## 4. Order and what runs side by side

```
Wave 1 (start together)
  DES  M9-D01
  BE   M9-B11 (only if needed), then M9-B01 | M9-B02 | M9-B03 | M9-B04 | M9-B05 side by side; M9-B08 spike; M9-B09
  FE   M9-F00 | M9-F01
  TST  M9-T01
  DOC  M9-DOC01
Wave 2
  BE   M9-B06 (after B01 to B05) | M9-B07 | M9-B08 code
  FE   M9-F02, M9-F04, M9-F05 (after F00 and D01)
  TST  M9-T02 behind each finished task
Wave 3
  BE   M9-B10 (after B06) | M9-B12
  FE   M9-F03 (after B06), M9-F06 (after B08, B09) | M9-F07
  TST  M9-T03 (after B07)
Wave 4 (release candidate = output of M9-B10 with all fixes in)
  TST  M9-T04, then M9-T05 | M9-T06 | M9-T07, then M9-T08
  DOC  M9-DOC02 | M9-DOC03
Wave 5
  REV  M9-R01, fixes, re-test of what changed, final package
```

Why this order:
- M9-B01 to M9-B05 touch different modules (queue and breaker; engine and limits; board; memory and skills; providers and trust), so they can run in separate worktrees. M9-B06 touches every module and comes after them, or it conflicts with all five.
- M9-F00 comes before every other frontend task for the same reason; M9-F01 touches only the demo backend.
- M9-T01 is done before new tests are written, so new tests use the shared helpers and the new file names.
- Nothing in wave 1 changes what the user sees, so it does not wait for the mockup review (OQ1).

## 5. Mockup work for the Designer (M9-D01)

Own look; no new screen. The skill catalogue goes, everything else is added.

`design\states.html` (new)
1. Empty state of every list in section 2.8, one tile each: title, one sentence, the one button.
2. Error state of a screen: reason, "Retry". Variants: provider not installed, not logged in, brief unconfirmed, helper missing, floor already open, file corrupt.
3. Error toast: agent name, text, "Details" (code, time). Error drawer: newest 50, count badge on the status bar.
4. Engine-stopped banner (red, top of every screen).
5. Recovery notice after a start: one line, "Show", dismiss.
6. About dialog: version, commit, build date, data folders with "Open".
7. "Clear without a summary?" question shown when the agent's queue is paused (R4.3).

`design\shortcuts.html` (new)
1. The shortcut sheet opened by `F1`.
2. The focus ring on a button, a field, a list row, a tab and a card; focus held inside a dialog.

`design\agent-detail.html`, `design\index.html`, `design\mock-memory.js`
1. Skills tab: the catalogue is removed; "Browse…" and the path field stay; a row state "not loaded by this CLI"; install off with its reason.
2. Terminal header: "Find" button (also in `floor.html`).
3. Handoff list in time order with the "moves out next" tag on the oldest.

`design\providers.html`
1. Per provider: "Skills folder" with Verified (version, date), Unverified, or Not supported.
2. The `custom` provider: "Text typed during a turn" and "Key after Enter" editable.
3. One line under "Allow API keys": it applies to every agent on that provider.

`design\board.html`, `design\ask-me.html`
1. New card: column choice. Edit card: dependencies.
2. Ask me: sender, proof label, "not sent" with "Resend".
3. Removed from the mockups (never built, not in version 1, OQ8): raw JSON view, "changed on disk" notice, Write and Preview tabs, card history.

## 6. Acceptance criteria

Milestone 9 has no feature of its own in `CLAUDE.md`, so its criteria use the letter `H` (hardening). The Tester reports pass or fail per letter. Fixes to earlier features are also checked against that feature's own code (`F6.3`, `F8.1b`, ...), listed per task in section 3.

| Code | Check |
|------|-------|
| H1a | Every row of `docs\backlog.md` (Appendix A) is `done` with a named test, `done (found fixed)` with a named test, or `closed, not fixed` with a reason the Reviewer accepted. No row is open |
| H1b | Each fixed item has a test that fails on the code before the fix (shown once in the fix note) |
| H1c | The findings of the milestone 6, 7 and 8 reviews are in the same file under the same rule |
| H2a | Every engine error reaches the UI with a code from the table, a severity, the agent when there is one, and a text that names what failed and for whom |
| H2b | No code is used for two different failures; every code in the table is raised by one test or more |
| H2c | No `let _ =` discards the result of a write of floor or user data in `am-engine` or `am-core`; each one left has a comment that says why it is harmless |
| H2d | Every error is one `error` line in `log.jsonl`; a value registered for masking never appears in it or in `app-<date>.log` |
| H2e | A panic writes `crash-<time>.txt` with the message and backtrace |
| H2f | A panic on the engine thread shows the engine-stopped banner within 2 seconds; the window does not hang |
| H3a | App killed between the inbox copy and the outbox move: after restart the receiver has the message once and is woken once |
| H3b | App killed with an item `delivering`: after restart it is `queued` (no proof) or `delivered` (proof), never lost, never typed twice when proof exists; a Steer in flight is `failed` with reason "app closed" |
| H3c | App killed during a temp teardown, at each of its steps: after restart no registry entry, folder, worktree or branch of that temp is left, and nothing else was removed |
| H3d | App process killed: within 5 seconds no CLI process started by the app is running (agents, login check, limits poll) |
| H3e | Leftover temp files, skill staging folders and attachment copies with no owner are removed at the next start; the user's own files are untouched |
| H3f | A floor file that does not parse is kept as `<name>.corrupt-<time>`, an `error` is shown, and the floor opens with a default for that file |
| H3g | Every recovery step writes one `recovery` event, and the start shows the notice once |
| H3h | A second start of the app brings the first window to the front and exits; `app.json` is unchanged by it |
| H4a | `scripts\package.ps1` builds the folder of section 2.5, the zip and its SHA-256 in `app\dist\` in one run, from a clean checkout, and makes no commit |
| H4b | Started from Explorer, the app opens no console window |
| H4c | The folder runs from a path with spaces and from another drive; after the folder is moved, agents started next still report telemetry (helper path rewritten) |
| H4d | `dumpbin /dependents` on both programs lists only DLLs that ship with Windows 10 and 11 |
| H4e | The version, commit and build date agree in the window title, About, `VERSION.txt` and the `app-start` event |
| H4f | On the release build no API key variable reaches an agent, the login check, the limits poll or the login terminal (F13.2 on the packaged app) |
| H4g | A floor created by each earlier milestone build (stored floors 1 to 8) opens with its agents, queue, board, memory and log intact |
| H4h | A missing `am-helper.exe` is reported at start as an error that names the file |
| H4i | Deleting the folder leaves nothing behind outside the three data places named in `README.txt`; nothing was written to the registry |
| H5a | `docs\spike-skills-providers.md` states, per provider, where skills are read from, with the CLI version, the run that shows it, and "not run" with the reason where it could not be checked |
| H5b | For a provider verified to load skills, an installed skill's marker is repeated by a real agent on that provider; the skill sits in that provider's `skillsDir` |
| H5c | For a provider found not to load skills, install is off with the reason shown; for one that could not be run the label stays "Unverified" with the date |
| H5d | For the `custom` provider, `midTurnInput` (`join`, `interrupt`) and the send key can be set on the Providers screen, survive a restart, and are used by the next Steer with no restart |
| H6a | Every action of every screen can be done with the keyboard alone; focus is always visible; a dialog keeps focus inside and closes on Esc |
| H6b | The shortcuts of section 2.8 work, never fire while the terminal pane has focus (except the terminal's own), and are listed on the `F1` sheet |
| H6c | Every list of section 2.8 has its empty state with the one button that fills it |
| H6d | A screen that cannot load shows the reason and "Retry"; no blank area and no frozen screen |
| H6e | Size, position, maximised state and sidebar width come back after a restart; a position off every screen is moved onto the main screen |
| H6f | At 1100 x 700 no screen has overlapping or cut-off controls |
| H6g | The About dialog shows the version and opens each data folder |
| H7a | One table maps every criterion of `plan.md` section 6 for milestones 1 to 8 to its tests, with pass or fail; none is blank |
| H7b | `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` are clean; the build prints no warning |
| H7c | All suites pass on the debug and the release build, the pseudo-terminal suites through `scripts\test.ps1` |
| H7d | The real-CLI script was run for every installed and logged-in provider; each step has pass, fail or "not run" with the reason; the quota used is stated |
| H7e | The by-hand checklist is filled in for every row; the rows the user ran are marked as such |
| H7f | Soak: 2 hours, 8 tabs, 24 fake agents; memory and handle count after 2 hours within 10 % of the 15-minute mark; no tick over 250 ms; no error event |
| H7g | `docs\test-report-m9.md` holds the final pass or fail per criterion and the list of what is unverified in version 1 |
| H8a | The user guide covers every screen and every setting of the built app; each page was checked against the release build |
| H8b | A person who has not seen the app can go from the zip to a working agent with `getting-started.md` alone (the user confirms) |
| H8c | `run.md` builds, tests and packages the app as written, step by step, on this PC |
| H8d | `architecture.md` names every module and crate that exists and none that does not |
| H9a | No source file over 1,000 lines and no function over 100 lines in the four crates and the helper, tests left out; any exception is listed with its reason |
| H9b | `am-app` builds with no `allow(dead_code)` at crate level |
| H9c | One `EngineCommand` type; `engine_backend` (now `backend\`) holds no rule: no PATH search, no login check, no reordering |
| H9d | The demo backend (`AM_DEMO=1`) still shows every screen with data |
| H9e | No engine test file defines its own copy of `tmp`, `cfg`, `shell_cmd` or `project`; no test file is named after a milestone |

## 7. Risks

| Risk | Effect | Handling |
|------|--------|----------|
| Refactors (M9-F00, M9-F01, M9-B06) change behaviour by accident late in the project | Regressions in features that passed | Move code first with no edits, compile, run the suites, then split; the test count may only rise; these tasks come before the fixes on the frontend side and are reviewed as "no behaviour change" |
| Five backend fix tasks at once on a shared tree | Edit conflicts, moving line numbers | One worktree per task; modules do not overlap (section 4); M9-B06 only after all five are merged |
| The backlog is larger than it looks: 81 items, many "low" | The milestone drags | Each task checks first what is still open (several were already fixed in passing); "closed, not fixed" is allowed with a reason; M3-R11 extras are cut by default (OQ8) |
| Claude weekly window at 84 % on 2026-11-15; Gemini Argon weekly at 99 % | Developers, Reviewer or the real-CLI run stop half way | Model fallback of `CLAUDE.md` (90 % new work to the next model, 95 % write progress and stop); the Reviewer falls back to Opus 5.5; M9-T05 runs after a weekly reset, on the cheapest model of each provider, with a stated cap of 40 turns in all |
| Antigravity developers idled on a large build before (orchestrator's note, milestone 6) | Lost hours | Give the big multi-step tasks (M9-B06, M9-B07, M9-B10, M9-F00) to Claude Sonnet 5.5 when its window allows; Antigravity for the small fix batches, tests and docs |
| Gemini, Codex and Cursor cannot run on this PC (login refused, not installed) | Their adapters, Steer method and skills stay unverified in version 1 | Stated in the final report and the user guide per provider; nothing claims "verified" without a run; the fields are settings the user can correct |
| A CLI does not load skills from a folder outside the working folder | Skills are useless on that provider | Outcome 2 of section 2.6: install off with the reason; the app does not write into the user's working folder |
| The hook helper moves to a second program | Telemetry stops if the path is wrong; old floors point at the old command | The path is rewritten at every agent start; `agent-monitor hook` forwards for one version; H4c and H4h test it |
| Windowed subsystem hides panics and start-up errors | The app "does nothing" with no message | App log file, crash file, engine-stopped banner (section 2.2) |
| Static runtime or thin LTO breaks a dependency (ConPTY, the GPU layer) | Release build fails or misbehaves while debug works | The suites run on the release build too (H7c); soak runs on the release build |
| No signing | SmartScreen warning on first start | Stated in `README.txt`; private use (OQ3) |
| GPU driver problems on another PC | Blank window | Software renderer fallback and `AM_RENDERER=software` |
| Recovery removes something it should not | Lost user files | Recovery removes only what it can tie to the app (a temp id in the log, an owner id, the app's own temp name patterns, age over 10 minutes); everything else is left and reported; H3c and H3e check "nothing else was removed" |
| Milestones 6 to 8 are not reviewed yet | Unknown amount of work in M9-B12 and M9-F07 | Placeholder section 2.10; the orchestrator re-sizes those two tasks when the reviews arrive |
| GUI checks need a person | H6 and H7e cannot be fully automated | UI logic is unit tested with the demo backend; the rest is the 30-minute checklist for the user |

## 8. Open questions (none blocks the start; the default is used until the user says otherwise)

| # | Question | Recommended default |
|---|----------|---------------------|
| OQ1 | Does milestone 9 need the user's review of the mockups before UI code? `CLAUDE.md` keeps the gate for all but Features 16 and 17. | Wave 1 (fixes, refactors, tests) starts at once: it changes nothing the user sees. The UI tasks M9-F02 to M9-F06 start after the user has seen M9-D01, as in milestone 5. |
| OQ2 | Portable folder: keep app state in `%APPDATA%\AgentMonitor\`, or beside the program? | `%APPDATA%`, as today: the folder can be replaced by a new version and nothing is lost. A "data beside the program" switch is left for later. |
| OQ3 | Sign the programs? | No. Private use; the SmartScreen note goes in `README.txt`. |
| OQ4 | One program or two (`agent-monitor.exe` + `am-helper.exe`)? | Two: no console window, faster hooks. |
| OQ5 | A provider that is found not to load skills: turn install off, or copy anyway with a warning? | Turn it off with the reason; keep "Unverified" only for CLIs that could not be run. |
| OQ6 | When to spend quota on the real-CLI run (M9-T05)? | After the next weekly reset, cheapest model per provider, cap 40 turns in all; report the use. |
| OQ7 | One running app at a time? | Yes; a second start focuses the first window. |
| OQ8 | Board extras drawn in the mockups but never built (raw JSON view, "changed on disk" notice, Write and Preview tabs, card history). | Build the column choice and the dependencies field; drop the other four from version 1 and from the mockups. |
| OQ9 | Version number of the first release. | `1.0.0` when milestone 9 passes; milestones 10 and 11 become `1.1.0` and `1.2.0`. |
| OQ10 | Ship with Gemini, Codex and Cursor marked "unverified", or hide them? | Ship them, marked, with the reason on the Providers screen and in the guide. |
| OQ11 | Does milestone 9 run before milestones 10 and 11, as `plan.md` section 4 orders it? | Yes: the release is cut from the core; the meeting features come as later versions and get a short hardening pass of their own. |

## 9. Hand-off

- Designer: M9-D01 (section 5).
- Backend Developer: M9-B11 first if milestone 7 left it; then M9-B01 to M9-B05 side by side, with the M9-B08 spike and M9-B09; then M9-B06 beside M9-B07 and the M9-B08 code; then M9-B10; M9-B12 when the reviews arrive. Read `architecture.md` and section 2.2 before M9-B06.
- Frontend Developer: M9-F00 and M9-F01 at once (no behaviour change); then M9-F02, M9-F04, M9-F05 after M9-D01; M9-F03 after M9-B06; M9-F06 after M9-B08 and M9-B09; M9-F07 when the reviews arrive.
- Tester: M9-T01 at once; M9-T02 behind each task; M9-T03 after M9-B07; M9-T04 to M9-T08 on the release candidate. PowerShell for every CLI probe, a private `CARGO_TARGET_DIR`, one thread for the pseudo-terminal suites.
- Documentation: M9-DOC01 at once; M9-DOC02 and M9-DOC03 on the release candidate.
- Reviewer: M9-R01 last. Check the limits meter before the dispatch: Gemini Argon was at 99 % of its week on 2026-11-15.
- Every agent: check the usage limits before starting; at 95 % write progress to `Progress\` and stop.

## 10. Pointers for the orchestrator to merge into `plan.md` and `CLAUDE.md`

- `plan.md` section 5, "Milestone 9": replace the three-row table with "Planned in `docs\plan-m9.md` (33 tasks, criteria H1 to H9)".
- `plan.md` section 2.1: add the crate `am-helper`; section 2.2: add `recovery` to the module table; section 2.4: the `logs\` folder and the `.corrupt-<time>` rule; section 2.5: event kinds `error` and `recovery`.
- `plan.md` section 6: add a line "H1 to H9: hardening criteria, `docs\plan-m9.md` section 6".
- `plan.md` section 8: the hand-off of section 9 above.
- `CLAUDE.md` Specs: "Milestone 9 plan: `app\docs\plan-m9.md`".

## Appendix A. Backlog (81 items)

"Seen" is what a search of the code showed on 2026-11-15: **open**, **done** (the fix is in the code; needs only a test check), or **check** (not clear from a search; the owner looks first). Sources: `review-m1.md` (L), `test-report-m1.md` (T1), `review-m2.md` (M2-R), `test-report-m2.md` and `-m3.md` (NT), `review-m3.md` (M3-R), `review-m4.md` (M4-R, M4-RR, R4.x), `review-m5.md` and `test-report-m5.md` (M5-R, OBS), `review-unfinished-milestones.md` (R0.x, R10.x, Q), `architecture-review.md` (A).

| ID | Item, short | Seen | Task |
|----|-------------|------|------|
| L1 | Temp killed before delivery; a failed delivery leaves it registered | done | M9-B01 |
| L2 | `.agentmonitor/` not excluded from git | done | M9-B01 |
| L3 | Message id collision overwrites an inbox file | done | M9-B01 |
| L4 | Ping-pong without `in_reply_to` has no bound | done (breaker) | M9-B01 |
| L5 | Registry patch applied field by field; a late error leaves half a change in memory | check | M9-B05 |
| L6 | Agent names that become Windows device names (`con`, `nul`, ...) | open | M9-B05 |
| L7 | Quiet-mode CLI at a permission prompt is taken as idle | check | M9-B01 |
| L8 | UI thread re-reads every inbox file | done | M9-F00 |
| L9 | A permanent agent created by the lead uses the temp default model | check | M9-B05 |
| L10 | Slow hook (it starts the full program) causes a second Enter | open | M9-B10 |
| L11 | Console window when started from Explorer | open | M9-B10 |
| L12 | `god` accepted as a name for the lead (clean-room) | done | M9-B05 |
| T1-S1 | 150 ms between paste and Enter may lose Enter on a long paste | check | M9-B01 |
| M2-R2 | A failed item sets the agent idle even when a hook-mode turn runs | check | M9-B01 |
| M2-R3 | Two "brief unconfirmed" messages for one agent | check | M9-B01 |
| M2-R4 | Move up or down can hop over a failed item | check | M9-B01 |
| M2-R5 | Two opens of one folder race; tab cap can be passed by one | check | M9-B02 |
| M2-R6 | Login check can hang on a grandchild's pipe; kill ends only `cmd.exe` | check | M9-B05 |
| M2-R7 | All floors on one thread; no measure of a slow tick | open | M9-B02 |
| M2-R8 | Provider-level "allow API keys" overrides the agent's own setting | open | M9-B05, M9-F02 |
| M2-R9 | Keys a CLI reads from its own files are not seen | open | M9-B05 |
| M2-R10 | Free text on a `cmd.exe /c` line can run as a command | check | M9-B05 |
| M2-R11 | Login terminal keeps API key variables | check | M9-B05 |
| M2-R12 | Pseudo-terminal suites fail under parallel load | open | M9-T01 |
| M2-NT1 | Gemini, Codex, Cursor never run live | open | M9-T05 |
| M3-R3 | `last_raw` taken from a second read; an agent's write can be skipped | check | M9-B03 |
| M3-R4 | Plan-board touches never expire and match by substring | check | M9-B03 |
| M3-R5 | An answer is addressed by index only; can land on another question | check | M9-B03, M9-F02 |
| M3-R6 | An answer saved but not sent cannot be resent | check | M9-B03, M9-F02 |
| M3-R7 | The typed answer is cleared before the engine confirms | check | M9-F02 |
| M3-R8 | `create` stamps `askedAt: ""` | check | M9-B03 |
| M3-R9 | No back-off on plan-board revert messages | check | M9-B03 |
| M3-R10 | An unknown status word is lost | check | M9-B03 |
| M3-R11 | New card always `todo`; deps not editable; sender and proof label not shown; four mockup extras not built | open | M9-F02 (OQ8) |
| M3-NT1 | Answer delivery `Failed` and `Cancelled` never tested | open | M9-T02 |
| M3-NT2 | Plan-board revert for a provider without hooks never tested | open | M9-T02 |
| M4-R5 | Timed trim can lose a note the agent writes at that moment | check | M9-B04 |
| M4-R6 | `_touched_` time formats other than full ISO count as oldest | check | M9-B04 |
| M4-R7 | Skills UI names by folder, the engine by frontmatter | check | M9-F02 |
| M4-R8 | First skill of a running agent is not seen; hint text | check | M9-B04 |
| M4-R9 | Block description (`\|`, `>`) read as the mark itself | check | M9-B04 |
| M4-R10 | Staging folder left by a crash is listed as a skill; replace can lose the skill | check | M9-B04, M9-B07 |
| M4-R11 | "capabilities" locked in the UI only | check | M9-B04, M9-F02 |
| M4-R12 | Archive view stale after a later trim | check | M9-F02 |
| M4-R13 | Install, remove and read-archive do not check the agent exists | check | M9-B04 |
| M4-R14 | `PROTOCOL.md` does not tell agents the trim rules | check | M9-B04 |
| M4-R15 | `###` headings and `##` inside code blocks misread | check | M9-B04 |
| M4-R16 | Stamp errors swallowed; trim counts as "touched"; several clear sections | check | M9-B04 |
| M4-R17 | Handoff view order and the "moves out" tag | check | M9-F02 |
| R4.3 | Paused queue: no "clear without a summary?" question | open | M9-F02 |
| R4.4 | Any heading with "Rules" in it is pinned (core and UI copy) | open | M9-B04 |
| M4-RR1 | Post-clear brief can be refused by a full queue | open | M9-B01 |
| M4-RR2 | Restart-type clear reports Done before the brief is delivered | check | M9-B01 |
| M4-RR3 | Trust file: missing parent folder; rename refused while the CLI holds the file | open | M9-B05 |
| M4-RR4 | Unused import warning in `runtime.rs` | check | M9-B01 |
| M5-R1 | Live log event to the UI is not masked | open | M9-B01 |
| M5-R2 | Each open floor has its own copy of `limits.json` | open | M9-B02 |
| M5-R3 | Restart while the lead is paused makes a second blocked card | check | M9-B01 |
| M5-R4 | Interrupts counted as tool failures by the storm rule (OBS-M5-03) | open | M9-B01 |
| M5-R5 | Constrain tells the lead by `note`, which does not wake it (OBS-M5-02) | check | M9-B01 |
| M5-R6 | A lead message can carry a held peer message past constrain (OBS-M5-04) | check | M9-B01 |
| M5-R7 | "Find" button missing on some terminal headers (OBS-M5-05) | check | M9-F02 |
| OBS-M5-01 | `fleet.json` fields in `plan.md` 3.9 differ from the code (the code is right) | open | M9-DOC03 |
| R0.3 | Parked items have no single home | open | M9-DOC01 |
| R0.4 | Assumptions A1 to A10, B1 to B8 still "pending" | open | M9-DOC03 |
| R10.5 | Manual script with every installed CLI and its quota cost | open | M9-T05 |
| Q3 | Skills on other providers unverified | open | M9-B08, M9-F06 |
| Q4 | Mockups still draw the skill catalogue | open | M9-D01 |
| MT | `custom` provider cannot set `midTurnInput` and the send key | check | M9-B09, M9-F06 |
| GUI-NT | Rows marked NOT TESTED for want of a person at the window (milestones 1, 3, 4) | open | M9-T06 |
| A3 | `App::update` split (done) but `app.rs` still 1,908 lines | open | M9-F00 |
| A4 | Doubled command type | check (milestone 7) | M9-B11 |
| A5 | Provider checks and "add to top" in the UI crate | check (milestone 7) | M9-B11 |
| A6 | Errors are plain strings; 113 `let _ =`; `tracing` unused | open | M9-B06 |
| A7 | Demo backend is a second engine (2,914 lines) | open | M9-F01 |
| A8 | Test helpers copied; test files named after milestones | open (`common\` exists) | M9-T01 |
| A9 | `plan.md` section 2 differs from the code | open (partly updated) | M9-DOC03 |
| A10 | `#![allow(dead_code)]` on all of `am-app` | open | M9-F00 |
| A11 | `now_iso` defined three times | check | M9-B02 |
| A12 | `EngineHandle` still public | check | M9-B02 |
| A13 | Two files without a `//!` header | check | M9-B06 |
