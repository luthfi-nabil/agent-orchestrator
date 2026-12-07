# Architecture Reviewer: 2026-11-15

Card: AMN-1. Temp: worker-arch-review. Status: **done**.

## Done
- Read the memory of god, the planners, reviewers and backend developers (13 files).
- Measured all four crates (line counts, function sizes, module docs, error handling, test layout) and read the main paths: `floor.rs`, `engine.rs`, `api.rs`, `queue.rs`, `bridge.rs`, `engine_backend.rs`, `app.rs`.
- Compared the code with `app\docs\plan.md` section 2.
- Walked the composer (Feature 16) through the code: 16 touch points in 13 files.
- Wrote `app\docs\architecture-review.md`: verdict **READABLE**, evidence, 9 ranked refactors with effort, risk and timing.
- Wrote `app\docs\architecture.md` (195 lines): crate map, data flow, where changes go, patterns, naming and size rules, how to add a feature, do and do not.

## Verdict in short
READABLE. Crate boundaries hold, screens are clean, every module is documented, file writes and paths are centralised. Debt: four files over 1,500 lines, the command and view types exist twice (engine and UI), `Floor` is one shared object, provider checks sit in the UI crate, engine errors are plain strings.

## For milestone 5
- Before the backend continues: put breaker, budget, fleet and limits in their own engine modules with their own state (review item 1).
- Before the composer's Steer and the breaker hook in: split `update_runtime` and move clear and session code out of `floor.rs` (review item 2).

## Not done
- No build, test or clippy run (structure review only). No code changed.

## Next step
None for this temp. The Planner should update `plan.md` section 2 (review item 9).
