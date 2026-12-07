# Architecture review

Date: 2026-11-15. Reviewer: Architecture Reviewer (temp, card AMN-1).
Scope: `app\crates\` (am-core, am-term, am-engine, am-app), compared with `docs\plan.md` section 2.
Method: line counts, outlines and code reading. No build or test run was needed. Half-done milestone 5 UI code was ignored.

## Verdict: READABLE

The structure is sound and consistent enough to follow as a pattern, so the guide is written: `docs\architecture.md`.

"Readable" here means: a human or an agent can find where a thing lives and add to it without breaking a neighbour. It does not mean free of debt. Four files are too large and one seam is doubled. Section 4 ranks the fixes; two of them should be done while milestone 5 lands, not after.

## 1. Numbers

| Crate | Source lines (src) | Files | Largest file |
|-------|-------------------|-------|--------------|
| am-core | 4,607 | 16 | `board.rs` 893 |
| am-term | 1,211 | 5 | `session.rs` 725 |
| am-engine | 8,772 src + 6,183 tests and examples | 19 + 15 | `floor.rs` 1,958 |
| am-app | 17,682 | 27 | `fake.rs` 2,404 |

About 38,900 lines of Rust in all (am-app is growing while a Frontend temp works on milestone 5). 336 `#[test]` functions.

Files over 1,500 lines (the limit this review used):

| File | Lines | Longest function |
|------|-------|------------------|
| `am-app\src\fake.rs` | 2,404 | `FloorSim::send` 392 |
| `am-app\src\app.rs` | 2,257 | `App::update` 692 (117 match arms) |
| `am-app\src\engine_backend.rs` | 2,137 | `poll` 168, `send` 157 |
| `am-engine\src\floor.rs` | 1,958 | `update_runtime` 367, `handle` 169, `start_session_now` 143 |

`am-app\src\model.rs` is next at 1,223 (it was 976 when this review started and grew during it). The other 62 source files are under 1,000 lines; 49 of 67 are under 600.

## 2. What is good (evidence)

1. **Crate boundaries hold.** `am-core` depends on no sibling. `am-term` depends on no sibling. `am-engine` depends on core and term. `am-app` depends on all three. Cargo forbids a cycle, and the "must not hold" column of plan 2.1 is respected: no Iced type in the engine, no process or network code in core.
2. **Screens are clean.** Files in `am-app\src\screens\` import only `app`, `model`, `theme` and `ui`. A search for `am_core::`, `am_engine::` and `am_term::` in `screens\`, `app.rs`, `model.rs`, `ui.rs` and `term.rs` finds one use (`am_core::appstate::same_folder` in `app.rs`). The UI reads no floor file: the only `std::fs` call outside tests is one `canonicalize`.
3. **One seam between UI and engine.** `bridge.rs` (223 lines) defines `Backend`, `EngineCommand` and `EngineEvent`. The real engine and the demo data both sit behind it, so every screen runs without a CLI (`AM_DEMO=1`).
4. **Module docs everywhere.** 65 of 67 source files open with a `//!` comment that says what the module does, often with the plan section and the review item it answers. Missing: `am-core\src\error.rs`, `am-app\src\screens\mod.rs`.
5. **Engine modules match the feature words.** `queue`, `router`, `spawner`, `board`, `brief`, `trust`, `git`, `hook`, `provider*`. A newcomer can guess the file from the feature.
6. **File writes are centralised.** `am-core\src\fsutil.rs` has `atomic_write`, `atomic_write_json`, `read_json` and `append_line`. Outside tests, one direct `fs::write` remains (`appstate.rs:271`).
7. **Paths are centralised.** `am-core\src\layout.rs` names every file of a floor. No path string is built elsewhere in the engine code read.
8. **Tests sit in the right places.** Pure rules are unit tested beside the code in am-core (board 16, queue 10, message 9). Flows are integration tested in `am-engine\tests\` against a real pseudo-terminal. The adapter has its own round-trip tests.
9. **Comments say why.** Example: `InFlight.snippet_seen` explains the false positive it prevents and cites review item R1.

## 3. What is weak (evidence)

1. **Four oversized files hold the hottest code** (table above). `update_runtime` mixes five jobs in 367 lines: tail telemetry, derive state, prove a submit, finish a turn, handle exit. `App::update` is one 692-line match. Reviewers already noted that line numbers in `floor.rs` move while several temps edit it (worker-m4-review memory).
2. **The command and view types exist twice.** `am_engine::api::EngineCommand` (about 40 variants) and `am_app::bridge::EngineCommand` (about 35 variants) are near copies with small renames (`Archive` vs `ArchiveAgent`, `allowed/cap` vs `enabled/max`). `engine_backend.rs` maps them by hand: `send` is 157 lines, mostly one-to-one. `model.rs` has 45 view types that mirror `api.rs` views, mapped by about 25 small `map_*` functions. One new command touches about 10 places (section 5).
3. **`Floor` is one large object.** Seven `impl Floor` blocks in seven files share all its fields (`registry`, `rts`, `settings`, `qdirty`, ...). The files split the code but not the state, so any module can change any field. Milestone 5 (breaker, budgets, fleet file, limits meter) is not in the engine yet and will add to `tick` and `update_runtime` unless it gets its own types.
4. **Business rules in the UI crate.** Provider detection on PATH and login checks run in `engine_backend.rs` (`check_provider`, `find_on_path`, `run_shell`), and the real backend imports `run_provider_checks` from `fake.rs`. "Add to top" is done by the adapter remembering `pending_top` and moving the item after the engine reports it. Plan 2.1 says am-app must not hold business rules.
5. **The demo backend is a second engine.** `fake.rs` re-implements queue, board, clear and provider behaviour in 2,404 lines. Every feature must be written twice or the demo drifts.
6. **Errors lose their context.** The engine reports failures as `EngineEvent::Error(String)`: no code, no agent id, no severity. There are 93 `let _ =` discards in am-engine (24 in `engine.rs`, 17 in `floor.rs`). `tracing` is a dependency of am-engine and is used 0 times. am-core is good here: one `thiserror` enum with the path on every I/O error.
7. **Plan section 2 no longer describes the code.**

   | Plan says | Code does |
   |-----------|-----------|
   | Engine is async (tokio) | One engine thread, `tick()` on a timer; tokio only for one channel type |
   | File watchers with `notify` | Polling: scans every `scan_every` ticks; `notify` is not a dependency |
   | `alacritty_terminal` | `vt100` (the stated fallback) |
   | Modules `supervisor`, `memory`, `skills`, `eventlog`, `breaker`, `budget`, `fleet` | Supervisor and clear flow live in `floor.rs`; memory, skills and event log rules live in am-core; the last three do not exist yet |
   | `EngineEvent` stream as an Iced `Subscription` | A 66 ms UI tick calls `Backend::poll()` |

   None of these is wrong. A reader who trusts the plan is misled.
8. **Test helpers are copied.** `tmp`, `cfg`, `shell_cmd` and `project` are redefined in 8 of 10 files in `am-engine\tests\`. Three test files are named after a milestone (`m4_extra.rs`, `m4_fix.rs`, `engine_extra.rs`), not after the feature they cover.
9. **Small items.** `#![allow(dead_code)]` covers all of am-app, so dead code is invisible. `now_iso` is defined in `am-core\src\registry.rs`, `am-core\src\queue.rs` (`now`) and `am-engine\src\floor.rs`. `EngineHandle` (milestone 1 single-floor wrapper) is still public.

## 4. What should change, ranked

Effort: S under half a day, M one to two days, L more. Risk is the chance of breaking working behaviour.

| # | Refactor | Effort | Risk | When |
|---|----------|--------|------|------|
| 1 | **New milestone 5 engine code goes in its own modules with its own state**: `breaker.rs`, `budget.rs`, `fleet.rs`, `limits.rs`, each a struct owned by `Floor` with a `tick(&mut self, ctx)` method. Nothing new is added to `update_runtime`. | S (a rule, no rewrite) | Low | **Before milestone 5 backend continues** |
| 2 | **Split `update_runtime`** into `read_telemetry`, `apply_telemetry`, `check_submit_proof`, `finish_turn_effects`, `handle_exit`; move them with `Runtime` into `runtime.rs`. Move the clear flow (`clear_agent` to `finish_clear`, about 270 lines) to `clear.rs` and session start and login (about 370 lines) to `session.rs`. `floor.rs` drops to about 900 lines. | M | Medium: the proof and turn logic is subtle. Move code first with no edits, run the three PTY suites with `--test-threads=1`, then split. | **Before the composer's Steer** (it changes this exact code) and before the breaker hooks in |
| 3 | **Split `App::update`** by area, the way `update_form`, `update_new_card` and `update_compose` already do: `update_tabs`, `update_queue`, `update_board`, `update_memory`, `update_providers`, each in a file under `am-app\src\update\`. Group `Message` into nested enums (`Message::Queue(QueueMsg)`). | M | Low: mechanical, the compiler checks every arm | Before the composer UI (Feature 16) |
| 4 | **Remove the doubled command type.** Let the UI send `am_engine::EngineCommand` directly; keep `model.rs` view types only where the UI needs a different shape. Deletes about 150 lines of `send` and the rename traps. UI-only commands (`TermInput`, `TermResize`, `WatchTerminal`) become `Backend` methods. | M | Medium: touches `fake.rs` and every screen that builds a command | After milestone 5, before Feature 17 |
| 5 | **Move provider checks into am-engine** (`provider_login.rs` already exists) and publish results as an event; delete `pending_top` by giving `QueueAdd` a `top` flag in the engine. | S | Low | With item 4 |
| 6 | **Typed engine errors**: `EngineEvent::Error { agent: Option<String>, code, text }`; replace `let _ =` on file writes with a logged warning (use `tracing`, or drop the dependency). | S to M | Low | Hardening milestone |
| 7 | **Shrink `fake.rs`**: move seed data to `fake_seed.rs`, keep behaviour minimal (accept the command, change the snapshot). Do not re-implement engine rules there. | M | Low | Hardening milestone |
| 8 | **Shared test support**: `am-engine\tests\common\mod.rs` with `tmp`, `cfg`, `shell_cmd`, `project`, wait helpers. Rename `m4_extra.rs`, `m4_fix.rs`, `engine_extra.rs` by feature. | S | Low | Any time; the Tester can do it |
| 9 | **Update plan.md section 2** to the table in 3.7, or point it at `architecture.md`. | S | None | Now (Planner) |

Items 1 and 2 are the ones that matter for milestone 5. Items 3 to 5 matter for Features 16 and 17. The rest can wait for hardening.

## 5. Walkthrough: where the composer (Feature 16) plugs in

Followed through the code to count the touch points. Today's path for the nearest feature, "add a prompt to the queue", is the model.

| Step | File | Change |
|------|------|--------|
| 1 | `am-core\src\queue.rs` | `QueueItem` gains `attachments: Vec<Attachment>` and `delivery: Idle or Now` (serde default, so old `queue.json` still loads) |
| 2 | `am-core\src\layout.rs` | `AgentLayout::attachments()` path for the copies |
| 3 | `am-core\src\message.rs` | `MessageDraft` gains `attachments` so agents can send them through the file protocol |
| 4 | `am-core\src\eventlog.rs` | `EventKind::Steer` |
| 5 | `am-engine\src\api.rs` | `EngineCommand::QueueAdd` gains `attachments` and `delivery`; `QueueItemView` shows them |
| 6 | `am-engine\src\floor.rs` | `handle` arm passes them on |
| 7 | `am-engine\src\queue.rs` | `queue_add` copies files into the floor; `can_deliver` and `try_deliver` get the Steer path (join the turn or interrupt, per provider); `queue_cancel` deletes the copies |
| 8 | `am-engine\src\provider.rs` | Trait method: can this CLI take typed input mid-turn, and how does it take an image |
| 9 | `am-engine\src\protocol.rs` | Prompt text lists attachment paths |
| 10 | `am-app\src\bridge.rs` | Same new fields on the UI's copy of `QueueAdd` |
| 11 | `am-app\src\model.rs` | `Attachment`, `Delivery` view types |
| 12 | `am-app\src\engine_backend.rs` | Map the command in `send`; map the item in `map_queue` |
| 13 | `am-app\src\fake.rs` | Accept the command, show chips in the demo |
| 14 | `am-app\src\app.rs` | `Message` variants (text, mode, add or remove chip, send), arms in `update`, composer state on `Tab` |
| 15 | `am-app\src\screens\composer.rs` (new) and `detail.rs` | The box under the terminal |
| 16 | `am-engine\tests\queue_flow.rs` | Flow tests: queued with attachment, Steer on idle, Steer on busy, cancel deletes copies |

Finding: the route is clear and every step has an obvious home, which supports the verdict. It is also 16 touch points in 13 files, 4 of them (steps 10 to 13) only because the command and view types are doubled, and step 7 lands in the delivery code that item 2 above asks to split first.

## 6. Not checked

- No `cargo build`, `cargo test` or `cargo clippy` run: this review judged structure, not correctness. Test results are in `test-report-m1.md` to `test-report-m4.md`.
- `am-app\src\screens\guardrails.rs` and other milestone 5 UI in progress.
- `design\` mockups and the examples under `examples\`.
