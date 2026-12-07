# Frontend Developer (worker-m4-frontend) — 2026-11-14

## M4-F01: Memory tab, Clear flow, Skills tab (crates/am-app)
- `screens/memory.rs`: Memory tab (file list with sizes, memory.md as sections or source with Rules pinned and "moves first", handoff.md newest first with "moves out at #13", archive index, raw archive files word for word, search across files, size against cap, Refresh / Cap… / Compact now / Clear…), cap dialog (KB, min 2), Clear dialog (confirm, running with 3 steps, done with context before/after, Open handoff.md).
- `screens/skills.rs`: Skills tab (installed list, details, install from a typed folder path with checks: folder, SKILL.md, name rules, name taken → Replace; remove with confirm; app skill `capabilities` locked; warning for providers other than Claude Code).
- Seam: new `EngineCommand`s ReadMemory, CompactMemory, ReadArchive, SetMemoryCap, ListSkills, InstallSkill, RemoveSkill; new `EngineEvent`s Memory, ArchiveText, Skills. `engine_backend.rs` maps them to worker-m4-backend's `am_engine` API (no longer ignored). `fake_mem.rs` is the demo implementation (cap, word-for-word archive, 12-section handoff trim, skills).
- `Message::Clear` now opens the dialog; `ClearGo` sends the engine `ClearAgent`.
- Demo only: `AM_DEMO_OPEN=<folder>` opens a folder at start (for screenshots).

## Checks
- `cargo test -p am-app`: 44 pass (new: cap parse, search, skill source checks, 3 demo memory/skills tests, 1 real-engine round trip for ReadMemory / InstallSkill / RemoveSkill). clippy -D warnings and fmt clean (target dir target-m4f).
- Screenshots (demo, dark): Memory tab, Skills tab, Clear confirm and running dialogs checked.

## Not done / limits
- Clear progress is inferred from the agent's queue (a `clear` item), the engine sends no clear-step event; steps 2 and 3 are not shown separately, and "timed out" is not drawn (the engine resets on its own after 180 s).
- Install takes a typed path (no native folder picker). No catalogue install (design item), no per-file listing of a skill.
- Not screenshotted: Done state of the Clear dialog, index/raw view, cap dialog, light theme. Memory tab against the real engine only via the round-trip test, not by eye.
