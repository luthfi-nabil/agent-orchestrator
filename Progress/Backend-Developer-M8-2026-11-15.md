# Backend Developer M8 part 1 (card AMN-25)

Restart note: no earlier progress or code existed (checked 2026-11-16).

## Done
- M8-B00 spike: passed. `app/docs/spike-automations.md`, `crates/am-engine/examples/m8_spike.rs`; deps added to am-engine Cargo.toml.

## In flight
- M8-B01 formats (am-core)

## Next
- M8-B06 secrets, M8-B02 missions (CARGO_TARGET_DIR=target-m8be-2, --test-threads=1)

## Update after M8-B01 (2026-11-16)
- M8-B01 done: am-core `automation.rs` (types, store, floor copy, validation, caps, next_due/classify/missed_count/repair_due, floor_key, store_path), `connreq.rs` (strict parse, result), `secretname.rs`; `layout.automations_copy()`, `appstate` 4 keys (+ApprovalSetting), EventKind Secret/Connection, `board::AppQuestion` + `Board::add_app_question`. am-core tests: 133+22 green. guard.rs switch left to M8-B04 (M6 files untouched).
- Next: M8-B06 secrets.rs, then M8-B02 automations.rs.
- M8-B06: secrets.rs (SecretStore trait, KeyringStore, MemoryStore, Secrets manager, run_helper/run_helper_with, UseScanner) done, 11 tests green. Pending: wiring (api commands/view, tick scan), main.rs branch is am-app (forbidden here; Frontend adds one call: am_engine::secrets::run_helper(&args))

## Update 2026-11-16 (end)
- M8-B02 done: `am-engine/src/automations.rs` (Automations, AutomationsView, MissionSave, clock in EngineConfig, floor wiring in tick) + 15 tests in `src/automations_tests.rs` (moved from tests/ because they use pub(crate) Floor fields).
- M8-B06 done: `secrets.rs` + floor secret_save/secret_delete/secrets_view; 11 tests. Frontend adds one branch in main.rs: `am_engine::secrets::run_helper(&args)`.
- All four tasks done. am-core 133+22+1, am-engine lib 92 + all integration tests green (CARGO_TARGET_DIR=target-m8be-2, --test-threads=1). `queue_flow::queue_survives_an_app_restart_including_the_pause` timed out once in the full run, passes alone (flaky, M6 file, untouched).

## Part 2 (2026-11-16, worker-m8-backend-5): B05, B03, B04
- Code written, `cargo build -p am-engine` green (CARGO_TARGET_DIR=target-m8be-2): `approval.rs` (book, Ask me cards via `Board::add_app_question`, Allow/Refuse/Deliver/Drop), `connections.rs` (request scan, orchestrator only, results, 24 h cleanup), `webhooks.rs` (call checks, card, queue item, hold, user Add/Edit/Remove/Rotate/Reveal), `webhook_server.rs` (tiny_http on 127.0.0.1, `WebhookHub::pump` on the engine thread, `Engine::webhook_listener()`), `guard.rs` now uses the board helper, PROTOCOL.md automations part.
- Not edited (m7 owns): api.rs, bridge.rs, engine_backend.rs, fake.rs. No new EngineCommand: new work is reached through pub Floor methods (see below).
- Next: tests (`m8b_tests.rs`), full test run, done message.

## STOPPED at 95% (2026-11-16, worker-m8-backend-5)
Target dir: CARGO_TARGET_DIR=target-m8be-2, --test-threads=1. `cargo build -p am-engine` is green.
**Done (code compiles):** `approval.rs`, `connections.rs`, `webhooks.rs`, `webhook_server.rs` (new, in `crates/am-engine/src`); edits in `automations.rs` (fields app_json/folder/approvals/rates, `spawn_temp_for`, purge refused, `secrets()` pub(crate)), `floor.rs` (scan_connections in scan; approval_answered after answer_ask), `engine.rs` (WebhookHub pumped each loop; `Engine::webhook_listener()`), `guard.rs` (now uses `make_app_card`), `protocol.rs` (automations part), `lib.rs` (modules + `m8b_tests`).
**Tests:** `src/m8b_tests.rs`, 26 tests, 22 pass, 4 fail:
1. `a_valid_call_gets_202...` and the listener test: `queue("lead")` shows 0 automation items after a call: queue not saved to disk (`qdirty` is only flushed in `flush_queues` on tick). Fix: call `r.tick()` (or `self.f.flush_queues()`) before `Queue::load` in the tests, or read `f.rts["lead"].queue`.
2. `a_long_body_goes_to_a_file...`: same cause (`unwrap` on a missing item).
3. `ask_me_first_edits_wait...` line ~395: the rename `e3` is refused, because a waiting edit (e1) for the same mission blocks every other edit (`for_target` non-empty). Decide: only block a second edit that also needs approval; allow no-approval edits (rename, disable) while one waits. Change in `connections.rs` MissionEdit/WebhookEdit: move the `for_target` check inside the `ask && needs_approval` branch.
**Next:** fix those, run `cargo test -p am-core` and `cargo test -p am-engine -- --test-threads=1` (the known flaky `queue_flow::queue_survives_an_app_restart_including_the_pause` is M6), append counts here, send god the done message.
**Frontend must wire (no new EngineCommand added: api.rs is m7's):** Floor methods `webhook_save(WebhookSave)`, `webhook_remove(id)`, `webhook_rotate_secret(id)`, `webhook_reveal_secret(id) -> Option<String>` (send as `WebhookSecret` event, never log), `set_automation_approval(ApprovalSetting)`, `approvals_waiting()`, `automations_view()`; `Engine::webhook_listener() -> ListenerState` for the Connections screen; Ask me answers already route through `AnswerAsk` (floor.rs calls `approval_answered`). The port is read from `app.json` `webhookPort` (about once a second); changing it restarts the listener.

## Part 3 (2026-11-16, worker-m8-backend-7): DONE
- connections.rs: MissionEdit/WebhookEdit now refuse for a waiting earlier change only when the new edit also needs approval (`ask && patch.needs_approval`).
- m8b_tests.rs: `queue()` helper flushes queues first (now `&mut self`); listener test flushes before `Queue::load`.
- Results (CARGO_TARGET_DIR=target-m8be-2, --test-threads=1): m8b_tests 26/26; am-core 151+22+1 green; am-engine lib 119 + all integration tests green (17 binaries, 0 failed). `floors::f14_2_...` failed once in a combined run (25 s timeout under load), passed alone and in the final full run (flaky, M6/M2 file, untouched).
- Frontend wiring list above still applies.
