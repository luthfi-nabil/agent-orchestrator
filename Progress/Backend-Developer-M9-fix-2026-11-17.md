# Backend Developer, M9 fix pass (worker-m9-fix) — 2026-11-17
Build folder `app/target-m9fix`, `cargo -j 4`.
## H1a/H1c — DONE (file), partly open
`docs/backlog.md` written (all 81 items + M6 findings, test named or reason given; gaps listed). M7/M8 review files do not exist: H1c stays open. H6a recorded as known Iced 0.14 gap.
## H9e — DONE
Engine integration tests share `tests/common` (tmp, shell_cmd, cfg, project); local copies removed or renamed to feature-specific names (`board_project`, `memory_cfg`, `project_capped`, ...). Files renamed: m4_extra→memory_extra, m4_fix→clear_flow, m5_extra→guardrails_extra, m6_composer→composer_flow, m6_tester_extra→composer_extra, m78_tester→automations_commands; src m8b_tests→automation_commands_tests.
## H2c — DONE
All `let _ =` in non-test code of am-engine/am-core carry a `harmless:` comment (same line or line above); 12 that lacked the word fixed.
## H2b — DONE (see note)
New code `automations.save` (persist failures no longer share `automations.rejected`), `skills.migrate` (skill move no longer shares `skills.install`); approval/webhook/guard card moves use `board.card_move`. Tests: `tests/error_codes_all.rs` (4; raise 13 codes by real triggers), `src/error_codes_tests.rs` (every code of the table reaches the Fault event and one log line; every code is raised by source). Note: disk-failure/panic codes are proven through `Floor::fault`, not by a failing disk.
## H7a — DONE
`docs/test-criteria-map.md`: one row per plan.md section 6 code for milestones 1-8 (from the test reports); no blank row. PARTLY rows need a person at the window or a real CLI.
## H2f — code + test written (`tests/engine_stopped.rs`, `EngineConfig.test_panic`); run result below
## H6d — engine side written: `EngineCommand::Retry(RetryTarget::{Board,Automations,Memory})`, `Floor::retry`, `Automations::reload`; UI side next
## H9a — core automation.rs/board.rs tests moved to `*_tests.rs` (839 / 749 lines); am-app fake.rs split into fake/{sim_more,backend}.rs (895 lines). floor.rs and api.rs after M12.
## H2f — DONE: `tests/engine_stopped.rs` passes (EngineStopped with first line within 2 s; shutdown does not hang). `EngineConfig.test_panic`.
## H2b — also found+fixed 4 dead codes: `composer.copy` now raised on a failed copy; `limits.save` via `Floor::save_limits`; `engine.panic` / `engine.slow_tick` carry `code=` in the tracing line; scan test `error_codes_tests` passes.
## H6d — DONE (engine test `tests/retry.rs`, 3 pass): UI `Message::Retry`, buttons on the board read-error callout, memory "Reading" state, automations "Loading" state; demo backend maps Retry.
## Note: clear_flow (4), composer_extra (3), engine_extra (1), activity_flow (1) fail with "timed out waiting for: brief/boot typed" in the shared tree; changes in queue/runtime/session/provider (M12) suspected; reported to worker-m12-backend.
## H9a/H7b — DONE: floor.rs split (floor/agent_memory.rs, 941), api.rs split (api/board_guard.rs, 894); cargo fmt clean; clippy -D warnings clean workspace-wide. Full test run: all pass except one load flake in queue_flow (passes alone).
