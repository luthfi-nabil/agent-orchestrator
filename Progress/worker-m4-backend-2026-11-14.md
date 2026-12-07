# Backend Developer (worker-m4-backend), 2026-11-14: milestone 4 (memory and skills)

Status: M4-B01..B04 done in `am-core` and `am-engine`. `cargo test -p am-core -p am-engine -p am-term`, `clippy -D warnings` (same crates) and `fmt --check` are green. Private target dir `target-m4b`. No board code changed.
`am-app` does not build right now only because the frontend's `screens/memory.rs` and `screens/skills.rs` do not exist yet (not my files). My only `am-app` edit: `engine_backend.rs` ignores the three new events so the match compiles.

## Behaviour
- **Memory cap (B01).** Rules part (any `## ` heading containing "Rules"), title and headings never move. Notes = bullet entries (with continuation lines) or the prose body of a `##` section without bullets; oldest = first in file. Over `memoryCapBytes` (default 32 KB, setting in `settings.json`) the oldest notes move until the file is at 75% of the cap. Moved text goes word for word to `memory-archive-raw.md` (then `-2`, `-3` past 256 KB), each chunk behind a `<!-- archived <iso> | source | section -->` line. `memory-archive.md` gets one index line per chunk: `- <iso> | <source> | <raw file> | <first words> | <n> bytes`. The raw archive is written before the source is rewritten (crash gives a duplicate, never a loss).
- **Handoff trim (B02).** Sections are `## ` headings. Newest 12 by `_touched:_` stay (no timestamp = oldest; tie = later in file); the rest go to the same archive, source `handoff.md`.
- **Auto trim.** Every agent, at floor open and every 60 s (`EngineConfig::memory_check_every`), and after a clear. Log kind `memory-archive`.
- **Clear with summary (B03).** `ClearAgent` (UI) and the lead's `{"action":"clear"}` request share one path: queue an app prompt asking the agent to update `handoff.md` and `memory.md` (log `clear` stage `summary`); when that turn ends (item delivered and agent idle), or it fails or is cancelled, or `clear_summary_timeout` (3 min) passes, the app stamps a `## context-clear |` section in `handoff.md` if the agent did not touch it, trims both files (stage `summary-done`, `result`, `stamped`), then does the reset as before (inject `/clear` and queue the start brief, or restart the process for providers without an in-session clear). A not-running agent, a paused queue or a full queue skip the prompt and stamp at once.
- **Skills (B04).** Folder with `SKILL.md` (frontmatter `name`, `description`); name = frontmatter name else folder name (letters, digits `- _ .`). Copied to `agents\<id>\.claude\skills\<name>\` through a staging folder; refuses duplicates unless `replace`; refuses folders over 500 files or 8 MB; skips links and `.git`. Remove only by listed name (no path traversal).

## API for the frontend (`am_engine`)
Commands (`EngineCommand`):
- `ClearAgent(id)`: now summary first (see above). Clear button and orchestrator both use it.
- `ReadMemory(id)`, `CompactMemory(id)` (Compact now), `ReadArchive { agent, file }`, `SetMemoryCap(bytes)` (min 2048; saved; trims all agents).
- `ListSkills(id)`, `InstallSkill { agent, source: PathBuf, replace }`, `RemoveSkill { agent, name }`.
Events (`EngineEvent`):
- `Memory(Box<MemoryEvent { agent, view: am_core::memory::MemoryView }>)`: `view` = `memory`, `memory_bytes`, `cap_bytes`, `rules`, `handoff`, `handoff_sections[{title, touched}]`, `archive_index[{time, source, file, title, bytes}]`, `archive_files[]`. Sent for `ReadMemory`, after any trim that moved something, and after `SetMemoryCap`/`CompactMemory` (always).
- `ArchiveText(ArchiveText { agent, file, text })`: answer to `ReadArchive` (only names in `archive_files` are accepted, else `Error`).
- `Skills(SkillsView { agent, support: Verified|Unverified, skills[{name, description, path, bytes}] })`: after `ListSkills`, install, remove. Show a note when `support` is `Unverified`.
- Failures (bad folder, duplicate, bad name) arrive as `EngineEvent::Error(text)`.
Config: `EngineConfig::clear_summary_timeout`, `memory_check_every`. Log kinds added: `memory-archive`, `skill`; `clear` now has stages `summary`, `summary-done` and then `method`.
Pure helpers for tests or UI: `am_core::memory::{view, compact, enforce_memory_cap, trim_handoff, stamp_clear_summary, read_archive_index}`, `am_core::skills::{list, install, remove, support_for}`.

## Tests
`am-core` `memory.rs` and `skills.rs` unit tests (Rules never move, archive verbatim and index, rollover, 13th handoff section, stamp, skill round trip, bad names). `am-engine/tests/memory_skills.rs` (6): clear order summary then reset and stamp; no stamp when the agent saved its handoff; lead clear request path; engine trims oversized memory; 13th handoff section moved; skills round trip per agent. Existing clear tests still pass.

## Unverified
- Which skills folder providers other than Claude read (all stored in `.claude\skills`, `support = Unverified`); whether Claude Code loads skills from an `--add-dir` agent folder.
- The summary step with a real Claude agent (no real runs, per brief): the shell stand-in never answers the prompt, so the stamp path was exercised, not "agent saves in time".
- `cargo test --workspace` and `clippy` for `am-app`: blocked by the frontend's missing screen files at the time of writing.
