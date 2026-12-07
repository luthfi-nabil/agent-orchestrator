# Test report, milestone 9 (hardening, AMN-25)

Tester worker-m9-tester, 2026-11-17. Debug build: `CARGO_TARGET_DIR=target-test cargo test --workspace --no-fail-fast -j 4 -- --test-threads=1` (log `Progress/m9test-run.log`). The M12 activity work was in flight in the same tree during the run.

## Automated run
683 passed, 1 failed. The failure is a load flake in `chat_flow` and moves between runs (`an_agent_post_to_the_user_wakes_nobody...` in run 1, `answering_a_card_question_from_the_thread...` in run 2). Each passes alone. The test asserts the outbox/queue state before the engine has finished filing; it should wait for the final state. No code fix made.
Added `crates/am-engine/tests/error_codes_more.rs` (2 tests, 5 codes: queue.unknown_agent, queue.empty_prompt, automations.no_mission, webhooks.no_webhook, spawner.not_temp). Pass. No source file was changed.

## Per criterion
| Code | Result | Evidence |
|---|---|---|
| H1a | FIXED (2026-11-17) | `docs/backlog.md` written: 81 rows + M6 findings, each with a test name or a reason; open gaps listed at the end of the file (M2-R12, M3-NT2, M4-R12, M6-R7/R8/R12, doc tasks) |
| H1b | NOT RUN | needs the backlog file; BE/FE notes name tests for most fixes |
| H1c | PARTLY FIXED | M6 findings are in `backlog.md`; `review-m7.md` and `review-m8.md` do not exist, so M7/M8 rows are still to be added |
| H2a | PASS (partly) | `Fault` with code, severity, agent, text proven for 6 codes |
| H2b | FIXED | `tests/error_codes_all.rs` (4 tests, 13 codes by real triggers), `tests/error_codes_more.rs` (5), `error_codes_tests` in am-engine (every one of the 65 codes reaches the Fault event and one log line; every code is raised by source). Found and fixed 4 dead or shared codes: `composer.copy` now raised, `limits.save` through `Floor::save_limits`, `engine.panic` / `engine.slow_tick` tagged in tracing, new `automations.save` and `skills.migrate` so no code serves two failures. Disk-failure codes are proven through `Floor::fault`, not by a failing disk |
| H2c | FIXED | every `let _ =` in non-test am-engine / am-core code has a `harmless:` comment (same line or line above); 12 lacked the word |
| H2d | PASS (partly) | one `error` log line per fault proven; masking in `app-<date>.log` not seen |
| H2e | NOT RUN | no test found |
| H2f | FIXED | `tests/engine_stopped.rs::a_panic_on_the_engine_thread_sends_engine_stopped_within_two_seconds` (`EngineConfig.test_panic`); the UI banner has its own am-app test |
| H3a | PASS | recovery tests in the full run |
| H3b | PASS | queue load / recovery tests pass |
| H3c | NOT RUN | needs the test-only switch in `EngineConfig` (M9-T03); not built |
| H3d | NOT RUN | real-process kill test not written |
| H3e | PASS (partly) | orphan sweep in recovery tests |
| H3f | PASS (partly) | `app.json`, `limits.json` quarantine tested by BE; floor files not checked |
| H3g | PASS (partly) | recovery event per step tested; UI notice not seen |
| H3h | PASS | packaged exe from a path with spaces: second start exit 0, one process left; `single_instance` tests pass |
| H4a | PASS (partly) | existing `dist\` has folder, zip and SHA-256 (matches). `package.ps1` not re-run: release LTO build too heavy for this PC |
| H4b | PASS | `objdump`: agent-monitor.exe is GUI subsystem; am-helper.exe is console |
| H4c | PARTLY | ran from a path with spaces; other drive and moved folder not tested (one drive) |
| H4d | PASS | `dumpbin` absent; `objdump` shows Windows system DLLs only |
| H4e | PARTLY | `VERSION.txt` 0.1.0 / f47c10f / 2026-11-16; debug window caption has no version; About and `app-start` not read |
| H4f, H4g, H4h, H4i | NOT RUN | not tried on the packaged app |
| H5a | PASS | `docs/spike-skills-providers.md` per provider with versions and "not run" reasons |
| H5b | NOT RUN | needs a real agent (quota) |
| H5c | PASS | `skills_per_provider.rs`, plan_tests pass |
| H5d | PASS (partly) | custom mid-turn test passes; screen not viewed |
| H6a | FAIL | no focus ring; Tab reaches text boxes only (Iced 0.14 limit, per FE) |
| H6b | PARTLY | shortcut unit tests pass; F1 and Ctrl+K sent by SendKeys did not reach the window (focus stayed on another app), so not seen on screen |
| H6c | PASS (partly) | `empty_state` helper; welcome screen on demo start |
| H6d | FIXED | `EngineCommand::Retry(RetryTarget::{Board, Automations, Memory})`; tests `tests/retry.rs` (3) and am-app `retry_tests`; Retry buttons on the board read-error callout, the memory "Reading" state and the automations "Loading" state. Other screens load from files the app writes and have no unreadable state |
| H6e | PARTLY | window state saved (winstate tests); sidebar width not built |
| H6f, H6g | NOT RUN | not inspected |
| H7a | FIXED | `docs/test-criteria-map.md`: one row per plan.md section 6 code, milestones 1 to 8, none blank |
| H7b | FIXED | `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean (a few `allow` with a reason: large enum variants, too many arguments in two am-app functions, test-only lints). The icon resource warning of the build script remains (windres missing on this PC) |
| H7c | PASS (debug) / NOT RUN (release) | 683 pass; `scripts\test.ps1` does not exist |
| H7d, H7e, H7f | NOT RUN | `manual-run-m9.md`, `manual-checklist.md` not written; no 2-hour soak |
| H7g | PASS | this file |
| H8a-H8d | NOT RUN | docs not inspected |
| H9a | PARTLY FIXED | every non-test file is under 1,000 lines (`fake.rs` 895, `automation.rs` 839, `board.rs` 749, `floor.rs` 941, `api.rs` 894; tests moved to `*_tests.rs`). 68 functions are over 100 lines (Iced `view` builders and command dispatchers); listed as an exception in `backlog.md` |
| H9b | PASS | no crate-level `allow(dead_code)` in am-app |
| H9c | PASS (partly) | one `EngineCommand` type; backend rule check not done |
| H9d | PASS (partly) | `AM_DEMO=1` starts; other screens not visited |
| H9e | FIXED | engine integration tests use `tests/common` (tmp, shell_cmd, cfg, project); the six files named after a milestone are renamed (`memory_extra`, `clear_flow`, `guardrails_extra`, `composer_flow`, `composer_extra`, `automations_commands`); `m8b_tests.rs` is `automation_commands_tests.rs`. Local project builders with different settings are named by feature (`board_project`, `project_capped`, `clear_project`, `named_project`) |

## Unverified in version 1
Real-CLI run (H7d, H5b); soak (H7f); kill tests (H3c, H3d); panic banner (H2f); keyboard-only use (H6a); F1 sheet, Ctrl+K and About on screen; packaged API-key check (H4f); moved folder and second drive (H4c); package script re-run; release-build tests.

## Notes
- Run `cargo fmt --all` and clippy after M12 lands (its `activity.rs` files block both).

## Fix pass 2026-11-17 (worker-m9-fix)
Full `cargo test --workspace --no-fail-fast -- --test-threads=1`: all suites pass except `queue_flow::agent_messages_in_a_row_become_one_item_and_cancel_files_them`, which fails under load and passes alone (the known timing flake of the engine tests).

## Retest 2026-11-18 (worker-m12-retest)

Same full run as in `test-report-m12.md`: 904 passed, 0 failed, 2 ignored, no flakes.

| Must-fix | Evidence | Result |
|---|---|---|
| M9-1 interrupted `delivering` item with proof | `a_delivering_item_with_a_submit_hook_line_after_the_save_is_delivered_not_typed_twice`, `a_delivering_brief_whose_code_is_in_the_ack_file_is_delivered` (items carry no `proof` field, so the old code would have re-queued them) | PASS |
| M9-2 login check hang | `the_login_check_does_not_hang_on_a_grandchild_holding_the_pipe`, `the_login_check_reports_the_exit_code_and_both_streams` | PASS |
| M9-3 About/title stamp | `the_title_and_about_carry_the_engine_stamp` | PASS (a release build's title not eyeballed) |
| M9-4 backlog | read `docs/backlog.md`: rows for M6-R2/R3/R4/R11/R13/R14/R15, M7 and M8 present; A5 = "found fixed" | PASS |
