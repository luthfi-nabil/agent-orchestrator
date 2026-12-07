# Orchestrator (Michael), 2026-11-14

## Paused: Claude 5-hour quota at 88% (rule: stop at 90%)
User order: run milestones 2-5, approve all, pause at the limit, resume after the 5-hour reset.
An hourly Automation ("Agent Monitor: resume after quota reset") wakes the orchestrator; it resumes when Claude 5-hour is under 80%.

## Done
- Milestone 1: built, tested, reviewed, fixes in (test-report-m1.md, review-m1.md).
- Milestone 2: built (queue, tabs/floors, 7 providers, brief check, login check), tested (test-report-m2.md, 215+ tests pass), test bugs B1-B4 + F13.3 fixed.
- Milestone 2 review: PARTIAL, provisional APPROVE WITH FIXES (review-m2.md). Must fix R1 (screen proof can mark an unsubmitted prompt delivered on non-Claude providers, floor.rs:1458). Later items R2-R9.

## Next (in order)
1. Backend Developer: fix R1; Reviewer: finish review-m2.md leftovers (listed in the review and Progress/worker-m2-review-2026-11-14.md).
2. Milestone 3 (task board + Ask me): Designer mockups -> Backend + Frontend -> Tester -> Reviewer. User pre-approved.
3. Milestone 4 (memory + skills), then milestone 5 (guardrails + monitoring), same queue.

Nothing committed: milestones 1 and 2 wait in app\ for the user.

## Update 15:37Z: paused again (Claude 5-hour at 82%, too little left for an Opus review)
- Done since 14:25Z: M2 review final APPROVE (R1 fixed). M3 built, tested (test-report-m3.md), reviewed (review-m3.md); BUG-M3-1, M3-R1, M3-R2 fixed. M4 built (backend + frontend), tested (test-report-m4.md: 14 PASS, 0 FAIL, 4 NOT TESTED; 306 tests green). M5 mockups done (guardrails.html, fleet.html, event-log.html).
- Next on resume: (1) M4 review (Opus) -> fixes; (2) M5 backend + frontend (Sonnet) in parallel; (3) M5 test, review, fixes; (4) remove the hourly resume mission; (5) remove temps; tell the user milestones 1-5 wait for commit.
- Later items parked: M2 R10-R12, M3-R3..R11, L4/L5/L6/L11 (milestones 5 and 7), unbuilt mockup parts listed in test reports.
- 16:30Z: user added a new milestone, Feature 16 in CLAUDE.md (composer: Send = queue until idle, Steer = force now; image, voice, file and folder attachments). Runs as milestone 6 after M5; Planner renumbers automations to 7 and hardening to 8. Reference screenshot: app\design\ref\composer-reference.png. Pre-approved by the user.
- 16:40Z: user found the orchestrator's Claude CLI asks 'trust this folder?' in our app. Fix queued first on resume (Feature 15 criterion): pre-write hasTrustDialogAccepted in ~/.claude.json for the agent folder.
- 16:50Z: user added milestone 7, Feature 17 shared chat inbox (user and all agents post tasks, reports, questions; threads; tied to Ask me). Runs after M6. Automations -> M8, hardening -> M9.
- 17:00Z: user added medium milestones F18 meeting recorder and F19 meeting assist (realtime suggestions with detachable transparent window, or after-finished summary). Order: core (F1-F11) + high (F16, F17) first; F18/F19 plan + mockups then go to the user for review; user tests after core.

## Stop on user request (2026-11-15 ~06:10Z)
- User asked to save progress and stop all agents. Stop+save message sent to worker-m4-rereview, worker-m5-backend-2, worker-m5-design-2, worker-m5-frontend-3; each writes Progress/<Role>-2026-11-15.md. Hourly mission m_god_mwg9ge17 switched OFF (enabled:false); turn it back on to resume automatically.
- Done since 2026-11-14: Fable review of unfinished milestones (app/docs/review-unfinished-milestones.md); all 24 user questions answered and written into CLAUDE.md; F15.6 trust fix built (am-engine/src/trust.rs); M4 review (APPROVE WITH FIXES) + must-fixes done + manual checks pass; M5 planned (plan.md M5, spike-limits-meter.md).
- In flight when stopped: M4 re-review (Fable), M5 mockups (M5-D02), M5 backend (B00-B09), M5 frontend (F01-F04 + trust toggle + Skills label). See each Progress file.
- Resume: read those Progress files, restart each piece with a new temp id (worker-<task>-N), then M5 test -> review, then M6 composer plan (Planner Fable, incl. Steer spike).
