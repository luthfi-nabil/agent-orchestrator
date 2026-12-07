# Resume list for new agents (orchestrator, 2026-11-16 13:15 UTC)

Each paused job, where its state is saved, and the first thing the next agent does. Nothing is committed; all work is in the `app\` working tree.

## Paused development (start a new temp per row, Claude Sonnet 5.5)

| Job | Card | Progress file (read first) | Build folder | Next step |
|---|---|---|---|---|
| Milestone 7 backend | AMN-24 | `Backend-Developer-M7-2026-11-16.md` (section "stopped at 95%") | `target-m7be` | 1) `cargo test -p am-engine -- --test-threads=1`; 2) update `docs\architecture.md` (sections 1, 4, 7 step 5, 9) and the `fake.rs` module comment; 3) M7-B02 provider login checks into `am-engine\provider_login.rs`; 4) M7-B04 chat in the engine (removes `EngineCommand::SendUserMessage`) |
| Milestone 8 backend part 2 | AMN-25 | `Backend-Developer-M8-2026-11-15.md` (section "STOPPED at 95%") | `target-m8be-2` | Fix 4 failing tests in `am-engine\src\m8b_tests.rs` (3: flush the queue before reading it; 1: in `connections.rs` move the `for_target` check inside the `ask && needs_approval` branch), then full `am-core` and `am-engine` test runs |
| Milestone 7 frontend | AMN-24 | `plan-m7.md` tasks M7-F01..F04; mockups `design\chat.html`, `chat-states.html` | new | After the M7 backend is done |
| Milestone 8 frontend | AMN-25 | `plan-m8.md` M8-F01..F04; mockups `design\automations*.html`, `connections.html`; Floor methods to wire are listed at the end of the M8 progress file; `main.rs` branch `am_engine::secrets::run_helper(&args)` | new | After the M8 backend fixes |

## Design queue (one at a time, Fable 5.2, user order 2026-11-16)

1. Milestone 9 mockups: running (worker-m9-design-3).
2. Milestone 11 mockups (`plan-m11.md` M11-D01, decisions in its section 11). Then milestones 10 and 11 go to the user for review.
3. Milestone 12: Planner writes `docs\plan-m12.md` (Feature 20 in `CLAUDE.md`), then the Designer makes its mockups.

## Finished, no resume needed

- Milestone 6: signed off (`docs\review-m6.md` Fixes, `docs\test-report-m6.md`).
- Old temps worker-m4-rereview, worker-m5-backend-2, worker-m5-design-2: their work was replaced long ago and each has reported "released". They can be removed.
- Milestone 6 later items and test gaps go to milestone 9 section 2.10 (listed in the orchestrator handoff, 2026-11-16 02:25 UTC).

## Known problem

Antigravity temps end their turn about 1 second after every prompt and do no work (seen 4 times, last at 12:50 UTC). Do not use them as a fallback until this is fixed.

## Update 2026-11-16 19:40 UTC (PC shut down by user order)

- Milestones 7 and 8: built and tested, 0 FAIL (`docs/test-report-m7.md`, `test-report-m8.md`). Reviews wait for the user.
- Milestone 9 backend: done (`Backend-Developer-M9-2026-11-17.md`, wiring list at its end).
- Milestone 9 frontend: paused; restart a Frontend Developer (Sonnet 5.5) from `Frontend-Developer-M9-2026-11-17.md`, build folder target-m9fe, cargo -j 4.
- Then: M9 Tester, then milestone 12 (plan-m12.md).
