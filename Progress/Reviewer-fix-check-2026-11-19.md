# Reviewer fix-check, 2026-11-19

Status: done (Antigravity temp, Opus 5.5). Read-only review of the MF-1..MF-3 fix. No build, no code change.

- Output: `app/docs/review-2026-11-19c.md`. Verdict: APPROVE WITH FIXES.
- MF-1, MF-2, MF-3: fixed and tested, and the tests fail on the old code.
- New must-fix N-1: `lead_defaults_pending` lives only in memory (`floor.rs:40`, `lead_model.rs:42`). A `SetLeadModel` is lost when the app closes before a restart. Save the flag or write lead edits to `leadModel`. Fix it before the lead-model UI lands.
- Later: N-2 (repeat Down can race a slow CLI), N-3 (`SessionStart` or a ready frame ends answering between two dialogs, [U]), N-4 to N-8 (generic yes-row cursor, flag cleared on a failed edit, dead `StartupKeys`, wiring tests, `runtime.rs` now 1286 lines).
- Fix scope: only the 5 am-engine files, plus `review-2026-11-19b.md` Fixes and the Progress note.
