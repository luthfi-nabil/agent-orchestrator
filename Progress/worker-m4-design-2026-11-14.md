# Designer (worker-m4-design) — 2026-11-14

## Task
M4-D01: Memory and Skills tabs plus the Clear flow, milestone 4 (Features 6-7). The user pre-approved milestone 4 designs, so the Designer picked the defaults.

## Done
- `app/design/agent-detail.html`: Memory and Skills tabs turned on. Clear… opens a dialog. New mockup states sit in a bottom-left toolbar: Memory near cap / just archived / new agent, Clear flow, Clear timed out. Hash links: `#memory`, `#skills`, `#clear`.
  - **Memory tab** shows:
    - Files on the left, each with its size against the cap: memory.md, handoff.md, memory-archive.md (the index), and raw-1 and raw-2.
    - memory.md as sections. Rules are pinned and locked; notes run oldest first, with a "moves next" marker.
    - handoff.md newest first, showing 12 of 12; the oldest is marked "moves out at #13".
    - The archive index table. Clicking a row opens the raw file at that section, word for word.
    - A Sections / Source switch, plain-text search across all files, and a dialog to change the cap.
  - **Clear dialog** has four states:
    - Confirm: shows the context, when the clear runs, the 3 steps, and what to do on timeout.
    - Live steps: summary → /clear → brief. The header badge shows progress.
    - Done: what was saved, and context before and after.
    - Timed out: the context is kept. Options are wait, open terminal, or clear without a summary.
  - **Skills tab** has:
    - The installed list, with source tags (app / folder / catalogue) and flags (next start, update).
    - Details, files, SKILL.md and loaded state.
    - Install from a folder, with checks: valid, name taken, no SKILL.md.
    - Install from the catalogue: a library folder plus skills other agents on this floor have.
    - Remove with a confirm. The app's own skill is locked.
- `app/design/mock-memory.js` (new): sample data and behaviour for the three parts above.
- `app/design/styles.css`: new "MILESTONE 4 additions" block at the end.
- `app/design/index.html`: Milestone 4 screen cards, M4 tags in the state language, and 16 M4 decisions.
- Fixed a regression from milestone 3: the global `.detail` rule (board side panel, 360 px) squashed agent-detail.html, so the Terminal, Messages and Queue tabs were only about 140 px tall. Fixed with an override in the page's own `<style>`.

## Verified
- Served over local http and driven with Playwright at 1440×900. Checked: Memory near cap and just archived, archive row opening the raw file at its section, handoff showing 12 sections, search ("half-even" gives 2 hits), Skills detail, the catalogue install dialog, the clear flow to done (badge and context update), the clear timeout path, and that the Queue tab still renders. No console errors other than a favicon 404.
- `app/.playwright-mcp` was deleted afterwards.

## Not verified
- Light theme was not checked by screenshot.
- Whether Claude Code loads newly installed skills during a running session. The design assumes "next start or clear".
- Skills for providers other than Claude Code are not drawn (decision 16).

## Next
- Frontend Developer: M4-F01 from these mockups. Backend Developer: M4-B01 to B04. The 256 KB size for a new raw archive file is a Designer default that the plan should confirm.
