# worker-m2-core (Backend Developer, core): 2026-11-12, milestone 2 tasks M2-B01 to M2-B07

## Done (all verified with `cargo test -p am-core -p am-engine -p am-term --lib --tests`, clippy `-D warnings` on those crates, `cargo fmt --all -- --check`)
- **M2-B02 queue model** (`am-core`): `queue.rs` (QueueItem, Queue: add, edit, cancel, move, pause, retry, cap 100, finished history 30, atomic `agents\<id>\queue.json`, a `delivering` item loads back as `queued`); L3: message id suffix is 12 hex chars and `write_inbox` claims the file with `create_new` and draws a new id on a clash (signature now `&mut Message`); `inbox\.cancelled\`; new log kinds `floor-open`, `floor-close`, `queue-*`, `submit`, `brief`, `login-check`; `floorlock.rs` (OS file lock on `.agentmonitor\.lock`); `appstate.rs` (`app.json`: tabs, active, recently closed 10, recent folders, limit 8, unknown keys kept).
- **M2-B03 queue module** (`am-engine/src/queue.rs`, `floor.rs`): the wake queue is gone. Every typed prompt is a queue item (user prompt, message batch, brief, clear). Rules of plan 3.6: idle, ready, nothing in flight, typing guard, queue not paused, one item per turn; neighbouring agent messages share one item; a `note` rides the next batch or goes alone after 30 min; cancelled agent messages go to `inbox\.cancelled\`; full queue sends the message back to the sender's `outbox\.failed\`; a temp's queue is dropped and logged at teardown; L1: a failed `done` delivery still removes the temp.
- **M2-B04 commands**: QueueAdd, QueueEdit, QueueCancel, QueueMove, QueuePause, QueueResume (retries a failed head item), QueueRetry. Refusals arrive as `EngineEvent::Error`. Events: `Queue(QueueView)` on open and on every change.
- **M2-B05 submit proof**: after Enter, proof by hook (prompt telemetry), by `agents\<id>\.ack` holding the item's code, or by screen (CLIs without hooks: output started and the first words are no longer on the cursor row). No proof in `submit_timeout` (8 s): one Enter retry, then item `failed`, queue paused, reason shown, `submit` log record. Replaces the timed retry Enter. Interrupt recovery re-queues the printed messages.
- **M2-B01 message index**: `index.rs`; engine keeps every agent's list in memory (shared with the UI through `Engine::messages`), `EngineEvent::MessageUpdate`; inbox folder is re-synced by file names each scan. `inbox_backlog` comes from the index.
- **M2-B06 several floors**: `Engine` (engine.rs) holds floors by `FloorId`, events are `FloorEvent{floor,event}`; open / close / reorder / activate; folder lock; same folder twice gives `AlreadyOpen`; `.agentmonitor/` added to `.git/info/exclude` on open (L2). Old `EngineHandle::open` kept as a wrapper.
- **M2-B07 tab state**: `Engine::start_with_state`, `restore_tabs` (active floor starts first, others one per tick behind it, a tab that cannot open is reported and dropped), `close_floor` (stops only that floor's agents), `reopen_closed`, `recently_closed`.
- New tests: `am-core` (queue 10, appstate 5, floorlock 1, message 2), `am-engine/tests/queue_flow.rs` (8), `tests/floors.rs` (8), git exclude unit test. All M1 tests still pass.

## In flight / next
- Nothing in flight from me. Provider lane (M2-B09 to B11) can now edit `floor.rs` where it needs to (message me first); brief codes and `.ack` proof are ready in the queue (`QueueItem.code`), the brief item is created without a code today.

## Not done / unverified
- `am-app` does not compile until the frontend adds match arms for the new events (`DeliveryStatus::Cancelled`, `EngineEvent::MessageUpdate`, `EngineEvent::Queue`); frontend was told. `cargo test --workspace` and a full `cargo build` therefore wait on that. Terminal history row cache (second half of L8) is in `am-app`, frontend's.
- Screen proof and hook proof are exercised only with a plain shell and scripted telemetry, not against a real Claude Code or `agy` session. The `e2e_claude` example was not run.
- A retry after a failed submit pastes again; text from the first paste may still sit in the CLI's input box (no safe clear key across providers).
- L1 is fixed on the failure path only (a `done` whose delivery fails still removes the temp); the order "deliver, then end the process" is unchanged because the report text needs the teardown result.
- Permission-prompt hold (L7) is not wired: the provider lane adds `at_permission_prompt`; `can_deliver` has the place for it.
- Shared `target\` between three developers locks test executables; run with `CARGO_TARGET_DIR` set to a private folder.
- Quota: Claude quota not reported as over 90%.

## Addendum: provider wiring (AMN-15, after worker-m2-providers left)
- `floor.rs` now starts agents through `ProviderRegistry` (settings from `EngineConfig.provider_settings`, read from the `providers` key of `app.json` by `Engine::start_with_state`). `launch_with_brief`: a CLI that takes a first prompt at launch gets the brief on the launch line (tracked by `BriefTracker`: screen, `.ack`, hook text; one retry as a queue item; then `brief unconfirmed` and a message to the orchestrator); other CLIs get the brief as the first queue item with the one-time code. Nothing but the brief is typed before it is proven.
- Trust dialog on a fresh folder is answered once with Enter when a launch brief is pending (`brief` log event `trust-accepted`).
- `at_permission_prompt(screen)` holds the queue (also trust and sign-in dialogs). Providers with `screen_detection` use Ready/Busy markers plus 1.5 s quiet for idle.
- Login check before the first start, off the engine thread, cached 10 min (`LoginCache::peek/put`); "not logged in" blocks the start (`AgentView.not_logged_in`); `EngineCommand::TestLogin` -> `EngineEvent::LoginChecked`.
- `spec.env_remove` is used for the child; per-agent opt-out `AgentRecord.allow_api_keys` (also in NewAgent / AgentPatch).
- L9: agent created by the orchestrator gets the provider's default model setting (empty = CLI default), not the temp model. L12: `god` alias removed in the router.
- Tests: `tests/provider_wiring.rs` (5): launch brief proof and no queue item, permission-prompt hold, API key stripped / opt-out, L9, no god alias.
- Reds cleared: fmt, clippy (large enum variant, dead code) all clean on am-core / am-engine / am-term.
- Not verified: login check and trust answer against the real `agy`/`gemini` were done by the providers lane in `examples/provider_live.rs` (their report), not re-run by me; the wired path is tested with a fake CLI. The `interrupted_turn...` test passed in every run here, including under the full parallel run; the parallel-load flake they saw is a timing test (1.5 s window) and may recur under heavy build load.
- Frontend still to do: `am-app` needs `allow_api_keys` in its `AgentPatch` literal (engine_backend.rs:1034), an arm for `EngineEvent::LoginChecked`, `god` removed from `RESERVED_IDS` (screens/form.rs:39), and may show `AgentView.brief_unconfirmed / not_logged_in / login_checking`.
