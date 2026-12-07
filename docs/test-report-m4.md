# Test report, milestone 4 (Features 6 and 7)

Tester: worker-m4-test, 2026-11-14. Checked on the **real engine** (`EngineHandle` on scratch floors, a plain shell as the fake agent; `EngineBackend` for the am-app mapping). Demo backend not used for any verdict. No real Claude runs. Board code untouched.

## Result

**14 PASS, 0 FAIL, 4 NOT TESTED** (all NOT TESTED need a real agent or a human look). No product bugs found; 5 observations below.

Checks: `cargo test --workspace -- --test-threads=1` all green (306 tests), `clippy --workspace --all-targets -D warnings` clean, `fmt --check` clean (target dir `target-m4t`).

## New tests (Tester)

`crates/am-engine/tests/m4_extra.rs`, 9 tests, all pass: clear with paused queue; clear summary timeout; clear of unknown agent; `SetMemoryCap` (clamp, persist, trim); Compact now; Rules-only file over cap + unicode verbatim archive; handoff newest 12 by `_touched_` not file order; archive survives engine restart; skills edge cases. Existing M4 tests re-run: `memory_skills.rs` 6, `am-core` memory/skills unit tests, `am-app` `m4_memory_and_skills_round_trip_through_the_engine`.

## Criteria

| Code | Criterion | Verdict | How checked |
|------|-----------|---------|-------------|
| F6.1 | Rules part never moved | PASS | engine trims 60-bullet file to the cap, rule bullet kept; Rules-only file 3x over cap left byte-identical and no archive made; Rules, title, headings stay (unit + `m4_extra`) |
| F6.1 | Handoff newest 12 kept | PASS | 13 sections: oldest by `_touched_` moved (`memory_skills`); 14 sections written newest-first in file: the two oldest by time moved, not the last in file (`m4_extra`); untimed = oldest (unit) |
| F6.2 | Over cap, oldest notes move to archive | PASS | file trimmed to <= cap, oldest first, newest kept, log `memory-archive`; cap 2048 min enforced; rollover to `-2` past 256 KB (unit) |
| F6.2 | Moved word for word | PASS | raw archive contains the exact bullet text; unicode, double spaces, tab, emoji byte-exact (`m4_extra`) |
| F6.2 | Archive index | PASS | `memory-archive.md` line per chunk (time, source, file, first words, bytes); `MemoryView.archive_index` filled; `ReadArchive` returns text; names outside `archive_files` (`../registry.json`) refused |
| F6.2 | Cap is a setting | PASS | `memoryCapBytes` in `settings.json` honoured; `SetMemoryCap(10)` clamped to 2048, saved, all agents trimmed, view reports it; Compact now always returns a view |
| F6.x | Memory and archive survive restart | PASS | engine reopened on same floor: index and Rules read back, raw file intact |
| F6.3 | Clear saves summary first, then resets (UI path) | PASS | `ClearAgent` log order `summary` < `summary-done` < reset (`restart`/`inject`); new PTY session; summary prompt not left in queue; app stamps `## context-clear` only if agent did not touch handoff (both cases). UI `ClearGo` -> `Command::Clear` -> `ClearAgent` by code read (`app.rs:1116`, `engine_backend.rs:1208`) |
| F6.3 | Orchestrator request path | PASS | lead `{"action":"clear","agent":"Ann"}` moves to `.done` and logs `summary-done` (same path) |
| F6.3 | Timeout | PASS (short timeout) | `clear_summary_timeout = 0`: result "summary timed out", reset happens, prompt cancelled. Default 180 s checked by reading config only, not waited |
| F6.3 | Skip paths | PASS | paused queue: no summary prompt, result mentions "paused", stamp written, reset done; unknown agent: no-op |
| F7.1 | Install | PASS | folder with `SKILL.md` copied to `agents\<id>\.claude\skills\<name>\`; name from frontmatter; description read; `support = Unverified` for non-Claude provider |
| F7.1 | List per agent | PASS | Ann has 1, Bob has 0; removing Ann's leaves Bob's file |
| F7.1 | Remove | PASS | by listed name; folder gone; `../../memory.md` refused and file survives; removing a missing skill gives `Error` |
| F7.1 | Refusals | PASS | missing folder, no `SKILL.md`, frontmatter name `../../evil`, duplicate without `replace`: all `Error`, nothing written outside; `replace=true` overwrites (new description) |
| F6.3 | Agent saves the summary in time (real agent) | NOT TESTED | needs a real CLI; shell stand-in never answers, only the stamp path ran |
| F7.1 | Claude Code loads skills from the agent folder | NOT TESTED | unverified by backend too |
| F6.1/F7.1 | Memory, Skills, Clear dialog look in the UI | NOT TESTED | no screenshot run against the real engine; only the round-trip test |
| F7.1 | Size limits (500 files, 8 MB), links skipped | NOT TESTED | unit tests of backend only, not re-run through the engine |

## Observations (not bugs)

1. A summary prompt that is delivered but whose turn never ends relies on the 180 s timeout; with a real agent that is a 3 minute wait with no UI step shown.
2. A memory file whose Rules part alone is over the cap stays over the cap (by design; the UI shows size against cap).
3. Rules detection is "any `## ` heading containing Rules": a note heading like "## Rules of thumb" would be pinned too.
4. Skills for providers other than Claude are copied to `.claude\skills` with `Unverified` support; nothing proves they read it.
5. Clear while the agent's queue is full stamps at once (code read, not run).

## Mockup parts not built (frontend's limits list)

- Clear progress is inferred from the queue; steps 2 and 3 not drawn separately, "timed out" state not drawn (engine resets after 180 s).
- Install takes a typed path (no folder picker); no catalogue install; no per-file listing of a skill.
- Not screenshotted by the frontend: Done state of the Clear dialog, index/raw view, cap dialog, light theme.

## Manual checks (R4.1, R4.2) — 2026-11-15, card AMN-20

Run: real Claude Code CLI, test agent `Probe` on `haiku-5.5` (CLI reported `claude-haiku-5-5`), agent working folder `...\Temp\m4m\work` (empty, elsewhere from the floor `...\Temp\m4m\floor`). Harness: `crates/am-engine/examples/m4_manual.rs` (test-only example, no engine change). Command: `CARGO_TARGET_DIR=target-m4manual cargo run -p am-engine --example m4_manual -- <floor> <work>`. Raw output: `...\Temp\m4m\out.txt`; floor log `...\floor\.agentmonitor\log.jsonl`. Note: the floor's own `lead` agent (sonnet) also started and ran its brief.

### R4.1 Skill loads when the agent's working folder is elsewhere — PASS (loaded: yes)
1. Engine `CreateAgent` (cwd = `work`); agent idle after its start brief at 11.3 s.
2. `InstallSkill` of a test skill `zebra-ritual` (description contains the marker `QUOKKA-7731`) -> `SKILLS EVENT: Unverified ["zebra-ritual"]`; file at `floor\.agentmonitor\agents\probe\.claude\skills\zebra-ritual\SKILL.md`. `work\` stayed empty.
3. `RestartAgent` (resumes the session, `--resume`). Spawn args: `--add-dir ...\agents\probe --add-dir ...\.agentmonitor --append-system-prompt-file ... --settings ...` (no `--add-skills`; the agent folder is passed with `--add-dir`).
4. Asked: "List the names of every skill available to you". Reply in terminal: "The Skill list in this session's latest update contains one skill: zebra-ritual. Its listed description says it replies QUOKKA-7731." Terminal contained `zebra-ritual: true`, `QUOKKA-7731: true`.
- Conclusion: Claude Code loads skills from `agents\<id>\.claude\skills` through `--add-dir`, even with the working folder elsewhere. F7.1 "Claude Code loads skills" now proven.
- Caveats: (a) the skill was installed while the session was live and was picked up as a "latest update" skill list after the restart/resume; a fresh-session start was not run separately. (b) The agent did not invoke the skill (only listed it, said so itself). (c) The `SkillsView.support` shows `Unverified` for provider id `claude-code` in this run; the doc says `Verified` for Claude Code. Likely the check matches a different provider id (`claude`, as the lead's spawn log shows) — worth a look by backend/review, not changed here.

### R4.2 Clear with a real agent: summary lands inside 180 s — PASS (10.9 s)
Command: `ClearAgent("probe")` while the agent was idle. Log lines (`log.jsonl`):
```
21:30:09.251Z clear  probe {"stage":"summary"}
21:30:20.020Z clear  probe {"result":"summary saved","stage":"summary-done","stamped":false}
21:30:20.021Z clear  probe {"method":"inject"}
21:30:20.454Z submit probe {"kind":"clear","outcome":"ok","proof":"hook","ms":428}
```
- Measured: summary prompt to `summary-done` = 10.8 s (harness timer 10.9 s), far under the 180 s timeout; `stamped:false` = the agent wrote the handoff itself, no app stamp needed. Reset delivered by `inject` (`/clear`) with hook proof 0.4 s later.
- `handoff.md` after the clear holds a real agent-written section `## session-1 | Receipt, floor reading, skills reply` with State / Next / Files / Open.
- Not covered: whether the context really emptied after `/clear` (not asked); a long-context agent (this one had a short conversation, so a bigger agent may take longer).
