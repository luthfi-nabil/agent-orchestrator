# Review: milestone 6, composer (Feature 16, card AMN-22)

Reviewer: worker-m6-review (Opus 5.5, fallback for Gemini Argon at 99%). Date: 2026-11-15.
Against: `docs/plan.md` section 3.10 (tasks M6-B01..B05, M6-F00..F03, criteria F16.1-F16.7), `docs/architecture.md`, `docs/spike-steer.md`.
Inputs read: `Progress/Backend-Developer-M6-2026-11-15.md`, `Progress/Frontend-Developer-M6-2026-11-15.md`. `docs/test-report-m6.md` did not exist when this review was finished.

## Verdict: APPROVE WITH FIXES

The design holds. The composer is its own module with its own state (`am-engine/src/composer.rs`, `struct Composer` on `Floor`; `am-app` `composer.rs`, `composer_map.rs`, `screens/composer.rs`, `app/update/composer.rs`). `floor.rs` only gained the field, two dispatch arms and two tick calls. Copying runs on a helper thread, failed copies are removed, names are cleaned, old files load unchanged, and only `lead` may Steer through the file protocol.

Four defects must be fixed before the card is merge-ready (M6-1..M6-4). Each fix is small. 15 later items are listed as M6-R1..M6-R15 for milestone 9.

**Tests run by the reviewer** (`CARGO_TARGET_DIR=target-m6be4`, `--test-threads=1`): `am-engine --test m6_composer` 7/7 passed; `am-engine` lib `composer::` 6/6 passed; `am-core attachment` 9/9 passed. Build warning: `queue_add` and `queue_edit` are never used (M6-R10). UI tests were not re-run (the Frontend report says 94 passed).

## Must fix (blocks merge-ready)

| # | Where | Defect | Failure | Fix |
|---|-------|--------|---------|-----|
| M6-1 | `am-engine/src/composer.rs:32` `purge_old_drafts`; `am-app/src/attach.rs:61` `cleanup_old_drafts` | Plan 3.10 "Draft files": files older than one day are removed at app start. Both functions exist, but nothing calls either one. | Pasted images whose chips were removed, or drafts left when the app closed, stay in `%TEMP%\AgentMonitor\drafts\` for good. | Call one of them once at app start (engine start is enough) and delete the other. Also keep a single `drafts_dir()`: one is at `am-app/src/composer.rs:262` and one at `am-engine/src/composer.rs:27`. `copy_all` relies on the two paths being the same (`src.starts_with(drafts)`, line 186) to clear `source` and remove the draft. |
| M6-2 | `am-engine/src/queue.rs:283-296` `queue_cancel` | It calls `delete_copies(agent, item)` with the queue item id only. An agent's message keeps its copies under `attachments\<message id>\` (`router.rs` `PendingRoute.msg_ids`, `composer.rs:594`). `composer_sweep` (`composer.rs:618-636`) only looks at `q-*` folders. | When a `Messages` item with attachments is cancelled, its copies are never deleted. The plan says "The copies of an agent's message are deleted when the message is cancelled" (F16.4d). The same leak happens for a forced message expired by `expire_forced`. | In `queue_cancel` and `expire_forced`, also call `delete_copies(agent, mid)` for every id in `done.message_ids`. Add a test to `m6_composer.rs`: send an agent message with a file, cancel the item, and check that the folder is gone. |
| M6-3 | `am-engine/src/queue.rs:715-755` `expire_forced` | It logs `steer` with `"source": "user"` and emits `ComposerEvent::SteerFailed` for every expired `delivery: now` item. That includes the orchestrator's Steer messages and the app's own breaker messages. | `app/update/composer.rs:189-196` then clears the user's `sending` state, switches the user's box to Steer, and shows "could not be typed within 60 seconds" for a message the user never sent. If the user is sending at that moment, the box unlocks early. `log.jsonl` names the wrong source. | Use `item.source` for the event. Emit `SteerFailed` only for `QueueSource::User` with `QueueKind::Prompt`. For a lead or app item, log `queue-fail` and `steer` only. |
| M6-4 | `am-app/src/app/update/queue.rs:37-55`, `screens/queue.rs:257` | The Queue tab's edit dialog can remove attachments but cannot add them. It also detects a change by length only (`changed = atts.len() != edit_atts_before`, line 41). | F16.5a ("edit: text, add and remove attachments") and M6-F03 are not met. Once adding exists, removing one and adding one keeps the length the same, so the change would be dropped silently. | Add an "Attach" button to the dialog that reuses `attach::pick_files` and `pick_folder`, and validate it the same way as the composer chips. Compare the list of paths, not the count. The engine side (`composer_edit`, `composer.rs:426-498`) already handles both adding and removing. |

## Later (milestone 9 hardening)

| # | Where | Finding | Fix |
|---|-------|---------|-----|
| M6-R1 | `am-engine/src/queue.rs:241-250` `queue_steer`; `api.rs:226-231` | `EngineCommand::QueueSteer` is documented as the short form of `QueueAdd { delivery: Now }`, but it skips `steer_refusal`: an archived agent, a paused queue or an unconfirmed brief still gets the item. The UI does not use it (`composer_map::steer` sends `QueueAdd`), so this does not affect the app today. | Route it through `composer_send(agent, text, vec![], Delivery::Now)`. |
| M6-R2 | `am-app/src/app/update/composer.rs:30-33` | `ComposerMsg` carries no agent id, so every action goes to `self.selected`. Results that arrive later (`Picked`, `PickedFolder`, `PastedImage`, `PastedText`) land on whichever agent is selected when they arrive. The drawer composer (`screens/floor.rs:741`) draws agent `a` but writes to `selected`, and the two can differ once another row is clicked while the drawer is open. | Put the agent id into `ComposerMsg` (or into the `Task` result) and use it instead of `selected`. |
| M6-R3 | `am-app/src/attach.rs:30-52`, `app/update/composer.rs:72-81` | Every Ctrl+V in the box starts PowerShell to look for an image before plain text is pasted. That adds a visible delay to every text paste and blocks an executor thread. The pasted file name has one-second resolution (`%H%M%S`), so two pastes in the same second overwrite one draft file and both chips point to it. | Use `arboard` plus `image` as planned (M6-F02). Use milliseconds or a short unique id in the name. |
| M6-R4 | `am-app/src/composer.rs:27-29`, `am-engine/src/protocol.rs:38` | The UI limits are constants, while the engine reads `settings.attachment_limits`, and the `PROTOCOL.md` text hard-codes 10 / 25 MB / 100 MB. If the setting changes, the UI accepts chips the engine refuses, or the reverse. | Send the limits to the UI in the settings snapshot and build the protocol text from them. |
| M6-R5 | `am-engine/src/composer.rs:618-636` `composer_sweep` | The sweep only removes `q-*` folders. Message copies (owner = message id) are removed only on cancel (after M6-2) or when the agent is removed. A long-lived agent's `attachments\` folder keeps growing. Milestone 7 may tie these copies to the inbox post. | When the shared inbox lands, delete message copies when the message's queue item leaves the finished list. |
| M6-R6 | `am-engine/src/composer.rs:539`, `553-558` | If the helper thread panics (`Disconnected`), the result is "the copy was interrupted", but the folders in `job.dirs` are not removed. | On `Err`, remove `job.dirs` before emitting `CopyFailed`. |
| M6-R7 | `am-engine/src/composer.rs:484-497`, `523` | An edit that copies files can finish after the item has started delivering. `edit_now` then refuses, but the new copies stay in the item folder until the item is trimmed. Edit refusals arrive as `ComposerEvent::Refused`, so they show in the composer box, not in the Queue edit dialog. | On a refused edit, delete the fresh copies. Show the refusal in the dialog. |
| M6-R8 | `am-engine/src/queue.rs:253-266` `add_forced_item` | The `queue-add` log for a Steer has no `attachments` count (the plan says `queue-add` data gains it). `add_forced` also bypasses `QUEUE_CAP`, so user Steers are not capped. | Add the count. Cap user Steers, or document why they are exempt. |
| M6-R9 | `am-engine/src/provider_registry.rs:125, 770, 786, 793` | The Alt key bytes are raw ESC (0x1B) characters inside `b"..."` literals. The bytes are correct, but they are invisible in editors and diffs (they read as `b"m"`). | Write `b"\x1bm"` and `b"\x1bx"`. |
| M6-R10 | `am-engine/src/queue.rs:217` `queue_add`, `queue_edit` | Dead code since `QueueAdd` and `QueueEdit` moved to the composer (compiler warning). | Remove both. |
| M6-R11 | `am-app/src/composer.rs:14-25` `off_reason` | The plan's "Disabled" row also covers a stopped or not-started agent. `off_reason` only checks archived, not logged in and brief unconfirmed. Send to a stopped agent queues the message, and only Steer is refused (by the engine). | Add stopped and not started, using the agent's session state. |
| M6-R12 | `am-engine/src/runtime.rs:383-400` `send_pending_key` | Alt+M after Enter has unit tests only (Backend gap). Antigravity Steer has not been proven end to end through the app. | M6-T03 manual run: one Steer into a busy agy agent. |
| M6-R13 | UI | Gaps the Frontend Developer listed: chips have no image thumbnails, the Providers table has no mid-turn column, the queue history shows 20 (the plan and mockup say 30), there was no pixel comparison with `design/composer.html`, and drag and paste have not been tried in a real window. | Designer and Tester parity pass. |
| M6-R14 | `am-app/src/app/update/composer.rs:97-108` `CancelSteer` | It cancels the first open item with `steer`. That can be the orchestrator's Steer message or an item already delivering, which the engine refuses. | Pick the first `Queued` user-source steer item. |
| M6-R15 | `am-engine/src/queue.rs:715-735` `expire_forced` (from milestone 5) | An expired forced item is set to `Cancelled`, but plan 3.10 says `failed`. For a forced `Messages` item, the message ids are not marked cancelled in the inbox and index. | Use `mark_failed` without pausing (or update the plan). File the message ids as `queue_cancel` does. |

## Criteria check (code reading; the Tester owns pass or fail)

| Criterion | Reading |
|-----------|---------|
| F16.1 | Met. The composer is mounted under the floor pane, agent detail and drawer terminals, and the Queue tab's add box was removed. |
| F16.2a, 2b, 2h | Met (`composer_send`, `add_forced_item`; the switch returns to Send in `clear_after_send`). |
| F16.2c, 2d | The code path is in place: `join`, plus the send key one second after Enter. Live proof is pending (M6-T03, M6-R12). |
| F16.2e | Met (`interrupt_for_forced`; `midTurnInput` and `midTurnSendKey` settings round-trip). |
| F16.2f | Hold and refusals are met (`steer_hold`, `steer_refusal`). The 60-second failure reaches the composer, but M6-3 sends it to the wrong owner. |
| F16.2g | Met (`router.rs:158`, `steer-denied`; covered by a test). |
| F16.3a-3e | Met in code. Drag and paste have not been tried by hand. |
| F16.3f | Met in the UI and the engine (M6-R4: the two sets of limits can drift apart). |
| F16.4a, 4b | Met (copies go to `attachments\<owner>\`; `prompt_block` lists kind, path and size). |
| F16.4c | `--add-dir` covers the agent folder and the floor (`provider.rs:429-432`, `provider_registry.rs:270`). Manual check pending. |
| F16.4d | Not met for message copies (M6-2). Queue items are met (cancel, sweep, temp teardown removes the agent folder). |
| F16.5a | Not met: the edit dialog cannot add attachments (M6-4). |
| F16.5b, 5c | Met (`start_route_copies`, `route_fail` sends the file to `.failed`, `lead` `now`). |
| F16.6 | Met (`attachment.rs` tests for pre-M6 files and save/load). |
| F16.7 | Met. The `source` in the expiry `steer` event is wrong (M6-3). |

## Fixes (worker-m6-fix, 2026-11-16)

| Finding | Change | Test |
|---|---|---|
| M6-1 | Engine start calls `composer::purge_old_drafts(DRAFT_MAX_AGE)` (`engine.rs`); app `cleanup_old_drafts` removed; app `drafts_dir()` delegates to the engine's. | `m6_composer.rs::engine_start_purges_old_drafts_only` |
| M6-2 | `queue_cancel` and `expire_forced` also delete copies for every id in `message_ids`. | `m6_composer.rs::cancelling_an_agent_message_deletes_its_attachment_copies` |
| M6-3 | `expire_forced` logs the item's own `source`; `SteerFailed` only for `QueueSource::User` + `QueueKind::Prompt`. | `m6_composer.rs::an_expired_app_steer_does_not_reach_the_users_composer`, `an_expired_user_steer_still_returns_its_text` |
| M6-4 | Queue edit dialog: "＋ File or image" and "＋ Folder" buttons (`attach::pick_files`/`pick_folder`), chips validated like the composer (refused chip blocks Save); change detected by comparing path lists, not count. | `update/queue.rs::edit_adds_an_attachment_and_a_swap_of_equal_length_is_saved`, `edit_with_a_refused_chip_does_not_save` |

Tests (`CARGO_TARGET_DIR=target-m6fix`, `--test-threads=1`): am-app 96, am-engine lib 92, m6_composer 11, am-core 133+22+1, all pass. Not run: `am-engine/tests/automations_flow.rs` (milestone 8, does not compile; not part of this job).
