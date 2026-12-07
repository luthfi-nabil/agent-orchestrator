# worker-m3-review (Reviewer, temp), 2026-11-14

Done:
- `app\docs\review-m3.md`: milestone 3 verdict **APPROVE WITH FIXES**.
  - Must fix before commit: M3-R1 (BUG-M3-1 fix misses an ask the agent wrote without `askedAt`: the app re-stamps it on the stale write and the answer key no longer matches), M3-R2 (a stale write without the app-assigned key gives the card a new key; assignee and answer are lost).
  - Later: M3-R3 to M3-R11 (last_raw race, plan touches never expire and match `dashboard.md`, answer addressed by index only, no resend when delivery fails, draft lost on refusal, `askedAt: ""` from create, revert message storm, unknown status word lost, UI follow-ups).
- `app\docs\review-m2.md` completed: final verdict **APPROVE** (R1 fixed). Added later items R10 (brief through `cmd.exe /c` shim fallback, plausible), R11 (login terminal keeps API keys), R12 (PTY test suites flaky under load).
- Checks: clippy `-D warnings` clean (second run); all tests pass, three PTY suites only when run serially.

Not done: L9 (permanent agent model) not checked; no GUI rendering check. M4 code not reviewed (out of scope).
Quota at start: Claude 5-hour 55%.
