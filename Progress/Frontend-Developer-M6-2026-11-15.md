# Frontend Developer, milestone 6 (composer, card AMN-22), 2026-11-15

Agent: worker-m6-frontend-4 (continues frontend-3, which stopped on quota with no file). Never committed.

## Found at start (from `git status`)
- M6-F00 split of `App::update`: DONE by frontend-3. `app.rs` update() is a dispatcher; arms live in `app/update/*.rs` (11 files). Not yet re-verified by test (engine crate did not compile).
- `am-app/src/composer.rs` (Draft, Chip, limits, tests), `attach.rs` (pickers, clipboard paste), `composer_map.rs`: written, but `model.rs` lacked `AttKind`/`AttachDraft`/`MidTurn`, and `fake.rs` already used `attachments` in `QueueAdd`/`QueueSteer` while `bridge.rs` did not have it -> am-app did not compile.
- No `screens/composer.rs`, no `app/update/composer.rs`, no Message variants.
- am-engine did not compile (backend-3's half-finished `composer.rs`); backend-4 owns it.

## Done (am-app builds, `cargo test -p am-app -- --test-threads=1` = 89 passed, CARGO_TARGET_DIR=target-m6fe4)
- M6-F00 split of `App::update` (frontend-3): dispatcher in `app.rs`, arms in `app/update/*.rs`.
- Types: `model.rs` (`AttKind`, `AttachDraft`, `MidTurn`, `ComposerNote`, `SteerHold`, `QueueItem.attachments/steer`, `QueueView.steer_hold`, `ProviderConfig.mid_turn/send_key`); `bridge.rs` (`QueueAdd.attachments`, `QueueSteer`, `QueueEdit.attachments`, `EngineEvent::Composer`).
- Engine mapping: `composer_map.rs` (add/steer/edit, attachment view, hold, notes) wired into `engine_backend.rs`; provider mid-turn settings load/save through `ProviderSetting.mid_turn_input/mid_turn_send_key`.
- M6-F01 composer box: `screens/composer.rs` (box, Send/Steer switch with labels, send button, refused/held/failed lines), `app/update/composer.rs` (send, answers), `composer.rs` state (drafts per tab+agent). Mounted under the terminal in floor pane, agent detail Terminal tab, terminal screen. Enter sends, Shift+Enter newline, Ctrl+V.
- M6-F02 attachments: pick files, pick folder, paste image (clipboard via PowerShell), drag and drop (window events), chips with limits, refused chip blocks send, remove X.
- Queue tab: add box replaced by a hint line; rows show steer tag and up to 2 mini chips + "+N"; Edit keeps text edit.
- Fake backend emits the composer answer so demo mode works.

- M6-F03: Queue tab chips and steer tag; Providers "During a turn (Steer)" panel (Join / Interrupt first, send key, verified mark), saved through `ProviderSetting.mid_turn_input/mid_turn_send_key`; Queue edit can remove attachments.
- Decision 2: old Message dialog removed (`Modal::Compose`, `ComposeMsg`, `compose_dialog`); the "Message" buttons now open the agent's terminal tab ("Write").
- Tests: `cargo test -p am-app -- --test-threads=1` = 94 passed (7 new flow tests in `app/update/composer.rs`, 6 in `composer.rs`). App started in demo mode for 6 s with no panic.

## Gaps
- No image thumbnails on chips (kind badge IMG/FILE/DIR instead); needs iced `image` feature.
- Providers table has no "Mid-turn text" column (panel only).
- Not compared pixel by pixel against the mockups (no screenshot tool in this session); drag-drop and clipboard paste not exercised in a real window.
- `EngineCommand::SendUserMessage` stays in the bridge, unused by the UI.
- Queue history shows 20 (mockup says 30).
