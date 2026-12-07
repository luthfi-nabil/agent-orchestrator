# Reviewer (Fable), 2026-11-15

## Done
- Review of every unfinished milestone written: `app\docs\review-unfinished-milestones.md` (227 lines, 24 questions for the user, revisions per milestone, top 5).
- Covered: M4 memory and skills, M5 guardrails and monitoring, Feature 16 composer, Feature 17 shared inbox, Feature 10 automations and hardening, Feature 18 meeting recorder, Feature 19 meeting assist, plus items that cut across all of them.
- Read: CLAUDE.md, plan.md (sections 1, 4-8), test-report-m4.md, spike-providers.md token table, M5 design decisions in design\index.html, composer-reference.png, Orchestrator-2026-11-14.md, a skim of the crates.

## Not done (by brief)
- No code, plan or spec changed. No builds or tests run. M1-M3 not re-reviewed. The three M5 mockup HTML files were not opened in full; their 13 decisions were read from design\index.html.

## Top findings
1. plan.md has no tasks or criteria for Features 16-19 or the trust-dialog criterion; build order in CLAUDE.md and the orchestrator's notes disagree.
2. Breaker "steer" cannot reach a looping agent through the idle-only queue; forced delivery must be built in M5 and reused by the composer.
3. Budgets: which tokens count, which period, and providers with no token figures are undefined.
4. One transcription decision (engine, languages, hardware, video or not) drives Features 16, 18, 19.
5. M4 needs two manual checks with a real agent before sign-off (skill loading, clear summary).

## Next step
- Orchestrator puts the 24 questions to the user; Planner updates plan.md from the answers and the revisions.
