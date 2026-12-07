# Frontend Developer, M11-F01 overlay spike, 2026-11-18

Done. Report `app\docs\spike-overlay.md`; code `app\spikes\overlay\` (standalone crate: `spike-overlay` and `grab` binaries, `capture-test.ps1`); evidence `app\docs\spike-overlay\`; `plan-m11.md` corrected (section 2.11, "How a second window is built", dependency table, risks 5 and 6).

Result: two windows on Iced 0.14 `daemon` work; see-through, always on top, no taskbar button, drag, corner resize, Lock (click-through), no focus steal (with steps), and hiding from capture all work and hiding combines with see-through (4 capture paths). Not run: Teams/Meet/snipping tool/OBS, mixed DPI (all 3 screens 100 %), exclusive full screen.

Incident: the first test run closed the user's own Notepad windows (taskkill by name). Fixed (the test spawns its own stand-in window). Reported to michael-mwlmy7ji.

Nothing committed. Memory guard: free RAM was 4.5 to 5.3 GB at every build.
