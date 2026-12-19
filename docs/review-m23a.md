# Review: Milestone 23a (Composer Width, Folder Tab Status, Cancel Turn, AMN-67, AMN-80, AMN-82)

Reviewer: `m23a-review`, 2026-12-19, card `AMN-83` (task `M23a-R01`). Read-only on product code and real-tree tests.
Scope: uncommitted M23a changes across `am-core`, `am-engine`, and `am-app` against `plan-m23a.md` (with sections 10 and 11 overriding earlier sections), `test-report-m23a.md` (including "Fix of M23a.7c" and "AMN-82"), `spike-cancel-keys.md`, `review-m23-scope.md` (G3, G4, G14–G16), and `architecture.md`.

## Verdict: BLOCKED

Five must-fix defects were found and verified by code inspection and scratch-copy probe tests:

- **M23aR-1 (AMN-82):** `reconcile_open_questions` and `is_question_dialog` drop the Claude question-dialog hold and type queued messages into an open dialog (on the multi-question Review/Submit tab, on a narrow terminal that wraps `esc to cancel`, on a long custom answer, or after `10 * interrupt_idle`).
- **M23aR-2 (M23a.7b):** `am-app` did not pick up the `M23a-S01` spike results for `opencode`, `opencode-go`, and `codex`, leaving Cancel **disabled by default** in the GUI for all three verified providers and showing the wrong candidate key (`esc` instead of `esc+esc`) for OpenCode in Providers settings.
- **M23aR-3 (M23a.7e / G4):** `esc+esc` (OpenCode) sends the second `0x1b` after 200 ms without re-reading the screen or checking whether a permission/question/modal dialog opened or the turn ended in between.
- **M23aR-4 (M23a.7e / M23a.7c):** Mid-cancel races: (a) `can_deliver` and `interrupt_for_forced` ignore `cancels.is_pending`, allowing a Steer / `Delivery::Now` to inject mid-cancel or send a second `Esc` on `Interrupt` providers (e.g., Codex -> Rewind); (b) `stop_session` does not clear `cancels.pending` or `cancels.dirty_input`, so `RestartAgent` during a pending cancel leaks the old cancel onto the freshly started session.
- **M23aR-5 (AMN-80 / M23a.7c):** `stop_session` resets `rt.quiet_turn_open = false` without emitting `TurnEdge::End { end: "exit" }`, leaving `activity.rs`'s `open_turn` open across a mid-turn restart on screen providers so the restarted session's first turn has its `turn-start` silently dropped and merges into the old turn.

Everything else (M23.4 responsive toolbar, M23.6 folder tab working/idle + 3 s hold, AMN-67 L1 one-retry cap, `am-core` queue/message/eventlog changes, and `cancel_real` Claude/agy suites) is cleanly designed. Nine should-fix items are listed below (top item: `PromptRestored` overwriting an in-progress draft).

---

## Must-fix

### M23aR-1: Claude question-dialog hold releases prematurely and types into an open dialog (AMN-82)
- **Where:** `am-engine/src/runtime.rs:1390-1427` (`Runtime::reconcile_open_questions`), `am-engine/src/provider_screen.rs:553-583` (`is_question_dialog`).
- **Broken criterion:** AMN-82 & Feature 15 — nothing may be typed while a Claude question dialog (`AskUserQuestion` / `ExitPlanMode`) is open, for any length of time.
- **Concrete sequences:**
  1. **Single non-matching quiet read after `saw_on_screen` (`runtime.rs:1410-1413`):**
     - `PreToolUse` adds `AskUserQuestion` to `open_questions`; Claude draws the dialog; `reconcile_open_questions` sets `saw_on_screen = true`.
     - While the dialog is still open, any screen state that does not match `is_question_dialog` appears:
       - The user advances to the multi-question **Review / Submit** tab (`Review your answers`, `> 1. Submit answers`, `Enter to confirm · Esc to cancel`): none of the 7 markers in `provider_screen.rs:571-582` match.
       - The terminal is narrow (e.g. Floor Right dock or popout) so `esc to cancel` wraps across two lines (`esc to\ncancel`): `provider_screen.rs:562-565` joins lines with `"\n"` so `footer.contains("esc to cancel")` returns `false`.
       - The user picks `Type something else` and types a multi-line custom answer that pushes the markers above `TAIL_ROWS` (14) or changes the footer.
     - The user pauses typing for `cfg.quiet` (5 s). `reconcile_open_questions` sees `!at_question_dialog(screen)` + `quiet` + `saw_on_screen` and calls `self.open_questions.clear()` **without checking whether Claude returned to its idle prompt (`ScreenState::Ready`, `"declined to answer"`, or bare input box)**.
     - Once `last_tele_at.elapsed() > interrupt_idle` (60 s — the exact AMN-82 incident), `recover_interrupted` (`runtime.rs:700`) flips the agent to `Idle` and `try_deliver` (`floor.rs:1132`) types the queued message straight into the open dialog.
  2. **10-minute unconditional cap (`runtime.rs:1423`):**
     - If `is_question_dialog` never matched (e.g. narrow terminal wrapped `esc to cancel` from the start, so `saw_on_screen == false`), `oldest > cfg.interrupt_idle.saturating_mul(10)` clears `open_questions` unconditionally even when `st != ScreenState::Ready`, and `recover_interrupted` + `try_deliver` types into the open dialog.
- **Probe proof (scratch copy):**
  - `probe_m1a_amn82_submit_page_after_seeing_question_must_not_type_into_dialog` failed with: `queued message was typed into open multi-question Submit dialog! typed="INTRUDER_IN_SUBMIT_DIALOG\r"`.
  - `probe_m1b_amn82_wrapped_footer_10x_cap_must_not_type_into_dialog` failed with: `queued message was typed into open dialog after 10*interrupt_idle! typed="INTRUDER_AFTER_10X_CAP\r"`.
- **Fix:**
  1. In `provider_screen.rs::is_question_dialog`: collapse whitespace/newlines when checking wrapped footer phrases (`"esc to cancel"`, `"enter to select"`, etc.) and add multi-question Submit/Review markers (`"review your answers"`, `"submit answers"`, `"ready to submit"`).
  2. In `runtime.rs::reconcile_open_questions`: only release `open_questions` on Esc-without-hook when there is **positive** evidence Claude is back at its normal input prompt (e.g. `st == ScreenState::Ready` or `"declined to answer"` / `shows_interrupted` + a recognised Claude input box with no dialog markers, and add `"accept edits on"` to Claude `ready` markers so non-bypass modes also classify as `Ready` after Esc). Require 2+ consecutive quiet ticks or a settle window after leaving the dialog to survive transient redraws. Remove the unconditional `oldest > 10 * interrupt_idle` release when `st != ScreenState::Ready` (a genuine open dialog must hold indefinitely; exit/restart/`Stop`/`UserPromptSubmit`/`SessionStart` already clear `open_questions`).

### M23aR-2: `am-app` leaves Cancel disabled by default for verified `opencode`, `opencode-go`, and `codex`, and suggests wrong key `esc` for OpenCode (M23a.7b)
- **Where:** `am-app/src/model.rs:178-194` (`Provider::default_cancel_key`, `Provider::cancel_verified_builtin`), `am-app/src/engine_backend/providers.rs:171-216` (`load_providers`), `am-app/src/screens/providers.rs:757-786` (`cancel_panel`), `am-app/src/screens/composer.rs:451-480`.
- **Broken criterion:** M23a.7b — Cancel button must be enabled by default for verified providers (`claude`, `antigravity`, `opencode`, `opencode-go`, `codex` per `spike-cancel-keys.md`).
- **Concrete sequence:**
  1. `am-engine/src/provider_registry.rs:267-337` marks `opencode` (`esc+esc`), `opencode-go` (`esc+esc`), and `codex` (`esc`) as `cancel_verified: true`.
  2. `am-app` does not read those values from `ProviderRegistry::infos()`; instead `engine_backend/providers.rs:177` builds `ProviderConfig::defaults(p)` from `am-app/src/model.rs:178-194`, which still has `cancel_verified_builtin` returning `true` **only** for `ClaudeCode | Antigravity` and `default_cancel_key` returning `"esc"` for `OpenCode | OpenCodeGo`.
  3. On a default `app.json`, `load_providers` produces `cancel_enabled = false`, `cancel_verified = false`, `cfg.cancel_key = ""` for `opencode`, `opencode-go`, and `codex` (asserted in the outdated test at `engine_backend/providers.rs:282-289`).
  4. In the real app, `screens/composer.rs:452,461` disables the `■ Cancel` button for active OpenCode, OpenCode Go, and Codex agents with tooltip `"Cancel key not tested for OpenCode — configure in Providers settings"`.
  5. Opening Providers -> OpenCode shows `(candidate: esc)` (`screens/providers.rs:775`); if the user saves `esc`, they overwrite OpenCode's working built-in `esc+esc` with single `esc`, which `spike-cancel-keys.md` proved does not stop OpenCode.
- **Fix:** Update `Provider::default_cancel_key` (`OpenCode | OpenCodeGo => "esc+esc"`) and `Provider::cancel_verified_builtin` (`ClaudeCode | Antigravity | OpenCode | OpenCodeGo | Codex => true`) in `am-app/src/model.rs` (or better, pull built-in cancel defaults from `am_engine::ProviderRegistry` in `engine_backend/providers.rs` so the two can never drift), and update `engine_backend/providers.rs:270-321` tests accordingly.

### M23aR-3: OpenCode `esc+esc` sends the second `Esc` blindly after 200 ms without re-checking screen or dialogs (M23a.7e / G4)
- **Where:** `am-engine/src/cancel.rs:349-358` (`Floor::cancel_tick`, `CancelPhase::WaitingEnd { second_key_due }`).
- **Broken criterion:** M23a.7e, `review-m23-scope.md` G4 ("Never repeat it without reading the screen again"), Feature 15 / AMN-82 (never send keys into a permission prompt, question dialog, modal dialog, or idle agent).
- **Concrete sequence:**
  1. On `opencode` / `opencode-go` (`cancel_key = b"\x1b\x1b"`) or any provider configured with `esc+esc`, user clicks Cancel. `cancel_turn` sends Esc #1 (`0x1b`) and sets `second_key_due = Some((now + 200ms, [0x1b]))`.
  2. Within the 200 ms gap, a permission prompt, question dialog, or modal dialog opens, OR the turn ends naturally (`ScreenState::Ready` / `Telemetry::Stop`).
  3. At `t >= due`, `cancel_tick` (`cancel.rs:352-357`) executes `let _ = session.write_raw(bytes)` without reading `session.text()` or checking `at_permission_prompt`, `at_question_dialog`, `is_modal_dialog`, `open_questions`, or `telemetry_stop_seen`/`ScreenState::Ready`.
  4. Esc #2 is injected directly into the open dialog or idle prompt.
- **Probe proof (scratch copy):** `probe_m3_opencode_esc_esc_must_not_send_second_esc_when_permission_prompt_opens` failed with: `esc+esc blindly sent Esc #2 while PermissionPrompt was open! esc_count=2, bytes=[27, 27]`.
- **Fix:** At `cancel.rs:352-358`, when `Instant::now() >= *due`, read `session.text()` and `rt.open_questions`:
  - If `p.telemetry_stop_seen` or (`caps.screen_detection` and (`screen_state == ScreenState::Ready` or `shows_interrupted`)): clear `second_key_due = None` without writing Esc #2 (turn already ended).
  - If `!rt.open_questions.is_empty()` or `provider.at_permission_prompt(&screen)` or `provider.at_question_dialog(&screen)` or `is_modal_dialog(&rec.provider, &screen)`: abort the pending cancel without writing Esc #2 and emit `CancelRefused` (or `CancelFailed` explaining a dialog opened).
  - Otherwise write Esc #2 once and set `*second_key_due = None`.

### M23aR-4: Mid-cancel races — Steer/`Delivery::Now` triggers double-Esc or mid-cancel injection, and `RestartAgent` leaks pending cancel onto the new session (M23a.7e / M23a.7c)
- **Where:** `am-engine/src/queue.rs:584-635` (`can_deliver`), `am-engine/src/queue.rs:903-944` (`interrupt_for_forced`), `am-engine/src/composer.rs:299-332` (`steer_refusal`), `am-engine/src/session.rs:546-570` (`stop_session`).
- **Broken criterion:** M23a.7e (never double-press Esc; no side-effect dialogs on Codex/Antigravity) and M23a.7c / restart safety.
- **Concrete sequences:**
  1. **Mid-cancel `Delivery::Now` / Steer (`queue.rs:584, 903`):**
     - Turn is running (`in_flight` proven, `state == Active`). User clicks Cancel -> `cancel_turn` writes `0x1b` (Esc #1), clears `rt.interrupt_sent = None`, and inserts into `cancels.pending`.
     - Before cancel finishes (`WaitingEnd` / `ClearingInput`), a `Delivery::Now` item arrives (user Steer, lead `delivery: "now"`, or breaker steer).
     - On `Interrupt` providers (`codex`, `gemini`): `interrupt_for_forced` (`queue.rs:903`) does not check `self.cancels.is_pending(id)`, sees `rt.interrupt_sent.is_none()`, and writes a **second `0x1b`** right on top of Cancel (opening Codex's `Browsing transcript · ↵ rewind` view).
     - On `Join` providers (`claude`, `antigravity`, `opencode`): `can_deliver` (`queue.rs:584`) does not check `self.cancels.is_pending(id)` and injects the Steer mid-cancel, overwriting `rt.in_flight` right before `ClearingInput` (`Ctrl+U`) or `finalize_cancel` wipes/cancels it.
  2. **Restart during pending cancel (`session.rs:546-570`):**
     - User clicks Cancel -> `cancels.pending` holds `id`.
     - User clicks `RestartAgent` (or `StartFreshAgent`, or screen-provider `ClearAgent`). `Floor::handle` (`floor.rs:707-716`) calls `stop_session` and `start_session` synchronously in one command, so `cancel_tick` never observes `!alive`.
     - `stop_session` does not remove `id` from `self.cancels.pending` or `self.cancels.dirty_input`.
     - On the next tick, `cancel_tick` runs the old cancel against the **new** session: sends Esc #2/`Ctrl+U` to the fresh process, cancels its brief if in flight, emits a bogus `TurnCancelled`, and pauses the new session's queue with `PauseKind::Cancelled`.
- **Probe proof (scratch copy):**
  - `probe_m4a_mid_cancel_steer_must_not_send_second_esc_on_interrupt_provider` failed with: `interrupt_for_forced sent a SECOND Esc while CancelTurn was pending! esc_count=2, bytes=[27, 27]`.
  - `probe_m4b_restart_during_cancel_must_not_cancel_new_session` failed with: `RestartAgent did not clear pending cancel; old cancel finalized on new session! bogus_cancel=true, paused_cancel=true`.
- **Fix:**
  1. Return `false` / early-return in `can_deliver` (`queue.rs:584`) and `interrupt_for_forced` (`queue.rs:903`) whenever `self.cancels.is_pending(id)` is true (and optionally refuse user Steer in `steer_refusal` while cancelling).
  2. In `stop_session` (`session.rs:546`), remove `id` from `self.cancels.pending` and `self.cancels.dirty_input`.

### M23aR-5: Mid-turn `RestartAgent` on screen providers leaves `activity.rs` `open_turn` unclosed, dropping `turn-start` for the next turn (AMN-80 / M23a.7c)
- **Where:** `am-engine/src/session.rs:546-570` (`Floor::stop_session`), `am-engine/src/activity.rs:714-717` (`observe_edge`).
- **Broken criterion:** AMN-80 — exactly one `turn-start` and one `turn-end` per turn on screen providers on every path (including restart).
- **Concrete sequence:**
  1. Screen provider (`antigravity`, `opencode`, `codex`) starts a queued turn (`turn 2`); `check_submit_proof` sets `rt.quiet_turn_open = true` and emits `TurnEdge::Start`. `activity.rs` opens `open_turn = Some(turn 2)`.
  2. While `turn 2` is running, `RestartAgent` (or `StartFreshAgent` / screen-provider `ClearAgent`) calls `stop_session` (`session.rs:546`).
  3. `stop_session` sets `rt.exit_logged = true`, calls `rt.reset_queue_for_start()` (setting `rt.quiet_turn_open = false`), and logs `EventKind::Exit`, but **never emits `TurnEdge::End { end: "exit" }`** (unlike `Runtime::handle_exit` at `runtime.rs:855`). `activity.rs` maps `EventKind::Exit` to `SESSION` only (`activity.rs:266`) and leaves `open_turn = Some(turn 2)` open.
  4. The restarted session starts its next turn (its start brief). `check_submit_proof` sees `!rt.quiet_turn_open` and emits `TurnEdge::Start`, which `activity.rs:715` (`if self.open_turn.is_some() { return; }`) **silently drops**.
  5. When that post-restart turn ends, `TurnEdge::End { end: "stop" }` closes the dead process's `turn 2` (with `"stop"` instead of `"exit"` and duration spanning the restart), while the new session's first turn has **zero `turn-start` and zero `turn-end`**.
- **Probe proof (scratch copy):** `probe_m5_amn80_mid_turn_restart_on_screen_provider_records_both_turns` failed with `has_exit_end=false, starts_before=2, starts_after=3, ends_after=3`: `seq 9` (`brief` delivery after restart) was attached to `turn: Some(2)` and `seq 10` closed `turn 2` (`ref: 5`) with `end: "stop"` instead of closing `turn 2` with `"exit"` and recording a new `turn-start`/`turn-end` for the brief.
- **Fix:** In `stop_session` (`session.rs:546`), before `rt.reset_queue_for_start()`, if `log_exit` (or `rt.quiet_turn_open || rt.state == AgentState::Active`), call `self.activity_observe(id, &TurnOutcome { edges: vec![TurnEdge::End { at: now_iso(), end: "exit" }], quiet_mode: true, ..Default::default() })` so any open turn is closed cleanly with `"exit"`.

---

## Should-fix (ranked)

1. **S1 — `PromptRestored` ("Send again") unconditionally overwrites an in-progress draft (`am-app/src/app/update/composer.rs:332-345`):**
   - Typing in the composer clears `d.notice` but leaves `d.cancelled` (with the `[Send again]` button) visible (`app/update/composer.rs:97-99`). Clicking `Send again` emits `PromptRestored`, which unconditionally replaces `d.text` and `d.set_attachments(attachments)` (`app/update/composer.rs:335-338`), silently wiping any text or attachment chips the user was already composing (unlike `SteerFailed` at lines 310-312, which checks `d.text_trimmed().is_empty()`).
   - **Fix:** If `!d.text_trimmed().is_empty() || !d.chips.is_empty()`, do not overwrite silently — either stash/preserve the user's draft (e.g. append with a blank line and merge chips, or warn and refuse overwrite while keeping the draft intact).
2. **S2 — Telemetry `Stop` during a pending cancel records `end: "stop"` instead of `"interrupted"` (`am-engine/src/runtime.rs:927-930, 1044-1048`):**
   - `apply_telemetry_with` pushes `Telemetry::Stop` into `out.tele` at line 927 before matching `Telemetry::Stop if cancelling` at line 1044. `activity.rs:687` then closes `open_turn` with `end: "stop"`, causing `finalize_cancel`'s `TurnEdge::End { end: "interrupted" }` to be dropped (`plan-m23a.md` 4.3 step 4.1 explicitly asks for `"interrupted"`).
   - **Fix:** Skip pushing `Telemetry::Stop` to `out.tele` when `cancelling` is true so `finalize_cancel` closes the turn as `"interrupted"`.
3. **S3 — Stranded messages on Cancel / "Send again" edge cases (`am-engine/src/cancel.rs:482-514, 661-704`, `am-engine/src/queue.rs:448-453`):**
   - **(a)** A `note` riding along on a `Messages` wake (`messages_for_wake`) is filed to `inbox/.cancelled/` by `finalize_cancel`, but `found.message_ids` on the `QueueItem` only holds the waking message, so `resend_cancelled` leaves the note in `inbox/.cancelled/`.
   - **(b)** If `rt.queue.add(new_item)` fails (`cancel.rs:697`, queue full) after `restore_cancelled_to_inbox` moved files back to `inbox/`, those files stay in `inbox/` unqueued because `reconcile_inbox`'s `known` set (`queue.rs:448-453`) still contains the old `Cancelled` item's `message_ids`. Check `open_count() < QUEUE_CAP` before moving files, or roll back on error.
   - **(c)** If a `Join` Steer (`Prompt`) joined a `Messages` turn (`carried_done` non-empty) and the user cancels, `carried_done` messages move to `inbox/.cancelled/` while their original `Messages` item stays `Delivered` and `TurnCancelled` only offers "Send again" for the `Prompt`.
4. **S4 — `recover_interrupted` source and retry-count edge case with `carried_done` (`am-engine/src/runtime.rs:1473-1486`):**
   - If a `Join` Steer (`QueueKind::Prompt`, `QueueSource::User`) joined an active `Messages` turn and that turn stalls without `Stop`, `recover_interrupted` uses the Steer's `f.source` (`User`) instead of the carried messages' source, and checks `interrupt_retried` on the Steer's `f.item_id` (`false`), allowing one extra retry if the carried `Messages` item was already an `interrupt_retried` retry.
5. **S5 — `ClearingInput` treats `InputBoxCheck::Unknown` as empty (`am-engine/src/cancel.rs:425-432`):**
   - After sending `Ctrl+U`, if the screen is mid-redraw and `input_box_has_text` returns `Unknown`, `check == InputBoxCheck::HasText` is `false` so `dirty_input` is not set and no warning is shown (whereas `refresh_dirty_input` at `cancel.rs:310` properly requires `Empty` to clear).
6. **S6 — Providers & Composer copy/UX nits (`am-app/src/screens/composer.rs:471-475`, `am-app/src/screens/providers.rs:757-805`):**
   - When the user explicitly sets `cancel_key = "none"` on a verified provider (e.g. Claude), the disabled Cancel tooltip still says `"Cancel key not tested for Claude Code — configure in Providers settings"` instead of `"Cancel disabled for Claude Code..."`.
   - `screens/providers.rs:757-762` warns about 2x Esc Rewind for Antigravity, but omits Codex (`Browsing transcript · ↵ rewind`); line 782 says `"Never pressed twice automatically"` even for OpenCode (`esc+esc`); quick buttons offer `esc` and `ctrl+c` but not `esc+esc`.
7. **S7 — `Cancels::retained_attachments` and `dirty_input` cleanup (`am-engine/src/cancel.rs:65-73`, `am-engine/src/floor.rs:480-540`):**
   - `Floor::remove_agent` does not remove `id` from `self.cancels.pending`, `dirty_input`, or `retained_attachments`. `retained_attachments` entries also accumulate in memory until restart (harmless in bounded sessions, easy to prune in `composer_sweep` once the item is trimmed).
8. **S8 — `am-engine/tests/queue_flow.rs:341` test synchronization:**
   - Waits only for `EngineEvent::Queue`, then synchronously asserts `r.view().inbox_backlog == 2` before `Floor::tick`'s `emit_view(false)` arrives. Replace with `r.wait("inbox backlog 2", ...)`.
9. **S9 — `am-engine/src/live.rs:1254-1313` pre-existing M11 parallel flake:**
   - Under heavy parallel CPU load, `Speech::waiting_secs` excludes the in-flight job (`am-media/src/speech.rs:292-296`), letting `Behind { seconds: 0 }` arrive before `Fake::transcribe` appends the joined job to `seen.jobs` (or letting job #1 join and drop remaining `pending` near 20 s). Wait on `seen.jobs` / `r.pass.stats()` instead of only `Behind { seconds: 0 }`.

---

## Answers to Review Questions 1–7

### 1. Cancel safety, `esc+esc`, message loss, and leftover input
- **Double press:** Protected against double-click and timeout (`cancel.rs:112-115, 350, 445-461`), **except** for two concrete bugs:
  1. `interrupt_for_forced` (`queue.rs:903-944`) does not check `self.cancels.is_pending(id)`, so a `Delivery::Now` Steer arriving mid-cancel on an `Interrupt` provider (e.g. Codex) sends a **second `0x1b`** (**M23aR-4**).
  2. `cancel.rs:352-358` sends Esc #2 for `esc+esc` without re-checking the screen (**M23aR-3**).
- **Permission prompt, question, modal dialog, or idle agent:** Checked before Esc #1 in `cancel_turn` (`cancel.rs:151-174`: `open_questions`, `at_question_dialog`, `at_permission_prompt`, `is_modal_dialog`, `state != Active && !inject_pending`), plus L2 refusals for `is_assist()`, `Brief`, `Clear`, `Meeting` (`cancel.rs:108-111, 137-150`). However, **NOT re-checked** before Esc #2 in `esc+esc` (`cancel.rs:352-358`, **M23aR-3**), and `RestartAgent` mid-cancel leaks the pending cancel onto the restarted session (**M23aR-4**).
- **OpenCode `esc+esc` 200 ms sequence:** **Unsafe** if a permission/question/modal dialog opens or the turn ends during the 200 ms gap (`cancel.rs:352-358`, **M23aR-3**, proven by `probe_m3`).
- **Can a cancelled message be sent again, lost without a trace, or appended to leftover input text?**
  - **Sent again:** User prompts return text + still-existing attachments via `PromptRestored` (`cancel.rs:501-508, 615-630`, protected from `composer_sweep` by `retained_attachments` at `composer.rs:718-720`). Agent messages restore from `inbox/.cancelled/` back to `inbox/` and re-queue (`cancel.rs:661-718`). `file_cancelled` (`index.rs:161-172`) moves inbox files to `inbox/.cancelled/` so `reconcile_inbox` never silently re-delivers them.
  - **Lost without a trace:** Normal prompt/message cancels are preserved in `queue.json` (`ItemState::Cancelled`), `inbox/.cancelled/`, `log.jsonl` (`EventKind::Cancel`), and `activity.jsonl` (`turn-end: "interrupted"`). Minor edge cases: riding `note`s and `carried_done` messages under a cancelled `Join` Steer are filed to `inbox/.cancelled/` without a "Send again" handle (**S3**).
  - **Appended to leftover input text:** Guarded for verified providers (`claude`, `antigravity`, `opencode`, `opencode-go`) by `input_box_has_text` (`provider_screen.rs:631-699`), single `Ctrl+U` (`cancel.rs:213-221, 388-433`), and `dirty_input` blocking `can_deliver` (`queue.rs:620-622`) until `refresh_dirty_input` (`cancel.rs:294-315`) confirms `InputBoxCheck::Empty`. One small gap: `ClearingInput` ignores `InputBoxCheck::Unknown` (**S5**), and mid-cancel `Join` Steer bypasses the guard (**M23aR-4**).

### 2. AMN-67 (`recover_interrupted`, L1 one-retry cap)
- **Where:** `am-core/src/queue.rs:147-148` (`interrupt_retried`), `am-engine/src/runtime.rs:1434-1513` (`recover_interrupted`), `am-engine/src/runtime.rs:800-818` (`finish_turn_effects`).
- **Normal case (single or multi-message wake):** First unrequested interrupt re-queues `QueueItem::messages(f_source, ids)` with `interrupt_retried = true` at the front (`runtime.rs:1483-1486`), keeping original `source` and all message IDs (including any riding `note`s). On a second interrupt, `f_retried` is `true`, so `mark_failed(&f_id, &reason)` marks the item `Failed` (with `"turn ended twice without an answer"` + screen tail), pauses if `pause_on_failure` (M16), keeps the messages in `inbox/` (not filed in `.done` or `.cancelled`), and logs `QueueFail` + `Pause`. Because `reconcile_inbox` (`queue.rs:448-453`) puts `Failed` items' `message_ids` in `known`, it never creates a duplicate wake.
- **Restart in between:** `interrupt_retried` is serialized in `queue.json` (`am-core/src/queue.rs:147-148`) and preserved across `Queue::load` and `reset_queue_for_start` (`queue.rs:60-89`), so an app or agent restart between retry #1 (`Queued`) and turn #2 still caps at one retry and marks `Failed` on the second interrupt. (Pre-existing behavior: restarting mid-turn while an already-`Delivered` item is running clears `in_flight` while `reconcile_inbox`'s `known` still includes the `Delivered` item, leaving the inbox file un-requeued — not introduced by M23a.)
- **Several messages in one wake:** All `ids` from `finish_turn_interrupted()` stay together in one retry item (`runtime.rs:1481-1486`) and stay in `inbox/` on `Failed`.
- **`carried_done`:** `finish_turn_interrupted` includes `carried_done` (`queue.rs:152, 166`), so messages are not lost, though if a `Join` Steer (`Prompt`, `User`) joined a `Messages` turn, `f_source` becomes `User` and `f_retried` checks the Steer's item id (**S4**). (Also theoretically, if >30 queued items were cancelled during a single running turn, `FINISHED_KEEP = 30` could trim the `Delivered` retry item before `recover_interrupted` checks `f_retried` — very low probability.)

### 3. AMN-80 (one `turn-start` and one `turn-end` per turn on screen providers)
- **Normal queued turn:** `try_deliver` (`queue.rs:813`) sets `Active` without opening `quiet_turn_open`; `check_submit_proof` (`runtime.rs:1142-1148`) sets `quiet_turn_open = true` and emits 1 `TurnEdge::Start { flight: Some(...) }`; `detect_quiet_state` (`runtime.rs:1334`) skips duplicate start because `quiet_turn_open == true`, then on quiet (`runtime.rs:1372-1376`) sets `quiet_turn_open = false` and emits 1 `TurnEdge::End { end: "stop" }`. **OK.**
- **Cancelled turn:**
  - After proof (`quiet_turn_open == true`): `finalize_cancel` (`cancel.rs:484, 516, 535-538`) emits only `TurnEdge::End { end: "interrupted" }` -> 1 start, 1 end. **OK.**
  - After Enter, before proof (`submitted && !quiet_turn_open`): `finalize_cancel` (`cancel.rs:484-491, 529-538`) emits `TurnEdge::Start` then `TurnEdge::End { end: "interrupted" }` -> 1 start, 1 end. **OK.**
  - Pre-Enter paste abort (`!submitted && !quiet_turn_open`): emits only `TurnEdge::End`, which `activity.rs:532` ignores (`open_turn == None`) -> 0 start, 0 end. **OK.**
  - (Telemetry provider where `Stop` arrives during cancel records `"stop"` instead of `"interrupted"`, **S2**.)
- **Failed submit proof:** `check_submit_proof` never sets `quiet_turn_open`; `Runtime::fail` (`queue.rs:135`) resets `quiet_turn_open = false` and `state = Idle` -> 0 start, 0 end. **OK.** (Minor pre-existing edge: if a `Join` Steer fails proof during an already-open turn, `fail` resets `quiet_turn_open = false` without closing `open_turn`.)
- **Restart:** **BROKEN on mid-turn `RestartAgent` / `StartFreshAgent` / restart-`ClearAgent`** (`session.rs:546-570`, `activity.rs:714-717`, **M23aR-5**, proven by `probe_m5`). Process crashes (`Runtime::handle_exit`, `runtime.rs:855-861`) DO emit `TurnEdge::End { end: "exit" }` properly.
- **User typing:** `detect_quiet_state` (`runtime.rs:1334-1340`) sees `!quiet_turn_open && !was_active`, sets `quiet_turn_open = true`, emits 1 `TurnEdge::Start { flight: None }`, and closes with 1 `TurnEdge::End { end: "stop" }` when quiet. **OK.**

### 4. AMN-82 (Claude question dialog hold)
- **Can `reconcile_open_questions` (`runtime.rs:1390-1427`) release while the dialog is still open?** **YES — MUST-FIX (M23aR-1).**
  - Once `saw_on_screen` is set (`runtime.rs:1400-1404`), a **single** quiet screen read (`since_output >= cfg.quiet`, 5 s) that does not match `is_question_dialog` clears `open_questions` at `runtime.rs:1410-1413` without requiring `ScreenState::Ready` or any idle-prompt marker.
  - All four cases asked about can trigger this:
    1. **Multi-question Review/Submit page:** Does not match the 7 markers in `provider_screen.rs:571-582` (proven by `probe_m1a`).
    2. **Narrow/short terminal:** `provider_screen.rs:562-565` joins the last 5 rows with `"\n"`, so wrapping `"esc to cancel"` across lines makes `footer.contains("esc to cancel")` return `false`, and scrolling the footer off does the same.
    3. **Long custom answer in "Type something else":** Multi-line text pushes option markers out of `TAIL_ROWS` (14) or changes the footer; pausing 5 s releases the hold.
    4. **Redraw:** Any transient quiet frame lacking `"esc to cancel"` releases immediately (no consecutive-read debounce).
  - Additionally, `runtime.rs:1423` clears `open_questions` unconditionally after `10 * interrupt_idle` (10 min) even if `st != ScreenState::Ready` (proven by `probe_m1b`).
- **Can the hold block the queue forever?**
  - While the dialog is genuinely open, it **should** hold indefinitely ("for any length of time").
  - Once answered or dismissed: `PostToolUse`, `PostToolUseFailure` (incl. `is_interrupt: true`), `Stop`, `UserPromptSubmit`, `SessionStart`, `handle_exit`, `reset_queue_for_start`, and `finalize_cancel` all clear `open_questions` (`runtime.rs:862, 935-940, 950, 1004, 1038-1039, 1045, 1050`, `queue.rs:65`, `cancel.rs:517`).
  - On Esc-dismissal without a hook, Claude returns to its prompt (`CLAUDE_AFTER_ESC_DECLINED`). Note that in `PermissionMode::Ask` / `AcceptEdits` (not `Bypass`), `CLAUDE_AFTER_ESC_DECLINED` lacks `"bypass permissions on"` and may lack `"? for shortcuts"`, so `classify("claude", ...)` can return `Unknown` instead of `Ready` — which is why the fix for **M23aR-1** should recognise Claude's prompt box / `"declined to answer"` / `"accept edits on"` as post-dismissal return-to-prompt rather than using an unconditional release.

### 5. Impact on ordinary delivery, idle detection, restart, breaker, and meeting assistant (Features 8, 12, 15, 19)
- **Ordinary delivery (F12):** Unchanged when no cancel is pending, no `dirty_input`, no `PauseKind::Cancelled`, and no open Claude question dialog (`queue.rs:584-635`). `PauseKind::Cancelled` is weakest in `PauseKind` ordering (`am-core/src/queue.rs:81-89`), `blocks_all() == true`, `blocks_steer() == false`, lifted by `resume()` and user Send/Steer without touching `Limit`/`Budget`/`User`/`DeliveryFailed`/`BreakerStop`.
- **Idle detection (F15):** `detect_quiet_state` state/substantive/tail logic is unchanged (`runtime.rs:1278-1386`). `recover_interrupted` now additionally holds while `at_permission_prompt` (`runtime.rs:1463`), which safely prevents flipping a permission-waiting Claude agent to `Idle`.
- **Restart:** Impacted by **M23aR-4** (`stop_session` leaks `cancels.pending` / `dirty_input`) and **M23aR-5** (`stop_session` does not close `activity.rs` `open_turn` on screen providers).
- **Breaker (F8):** Unchanged (`am-app/src/guard_map.rs:42` maps `PauseKind::Cancelled => PauseReason::Cancelled`, ordered weakest in `model/guard.rs:38`; `turn_substantive` and `breaker` untouched).
- **Meeting assistant (F19):** Protected — `cancel_turn` refuses `rec.is_assist()` and `QueueKind::Meeting` (`cancel.rs:108-111, 137-150`); composer hides Cancel when `a.assist` (`screens/composer.rs:450`); `recover_interrupted` leaves `Meeting` items untouched (`message_ids` empty).

### 6. UI review (`am-app`)
- **Composer layout threshold (`screens/composer.rs:175-226`, `screens/chat.rs:1245-1306`):** `toolbar_wide_threshold` (`310 + voice(130) + controls(110|225) + cancel(90) + SP_2(8)`) with `responsive(...).width(Fill).height(Shrink)` cleanly switches between single-row flush-right and two-row wrapped layout without stealing height. Even when dynamic tools (recording/transcribing voice pill) exceed the estimate, `container(tools.wrap()).width(Length::Fill)` wraps tools gracefully without crushing controls.
- **3 s tab hold (`app/state.rs:546-604`, `app.rs:523-526`, `app/update/tick.rs:136-139`, `screens/tabs.rs:40-44, 122-254`):** Solid. `floor_is_working` checks `!a.is_archived() && a.state == AgentState::Active` (temps and assistants included); `observe_working` starts the 3 s hold on the exact `working -> idle` edge for both active and background tabs (`apply_floor`); `expire_working_hold` expires on every 66 ms tick; `TAB_W = 214.0`, idle faint pill, hover tooltip (no popup), and non-failure of idle/paused-after-cancel agents all match sections 10–11.
- **Cancel enable/disable rules (`screens/composer.rs:450-480`, `model.rs:178-194`, `engine_backend/providers.rs:171-216`):** **BROKEN for `opencode`, `opencode-go`, `codex` (M23aR-2)** because `am-app/src/model.rs:178-194` still has pre-spike defaults. Other rules (hidden for Chat and meeting assistant; disabled when `off.is_some()`, `state != Active`, or `cancelling`) are right (minor tooltip wording nit for user-disabled `none`, **S6**).
- **Send again (`app/update/composer.rs:219-223, 332-345`, `composer_map.rs:97-108`):** Puts both `text` AND `attachments` (`d.set_attachments(attachments)`) back into the composer box and lifts `PauseKind::Cancelled`, **but unconditionally overwrites any draft text and attachment chips the user is already typing** (**S1**).

### 7. Parallel-only test failures — test timing or product race?
1. **`am-engine/src/live.rs` `live::tests::a_busy_model_is_reported_behind_then_the_oldest_pieces_are_skipped` (`live.rs:1254-1313`):** **Test timing only** (pre-existing M11 test, untouched by M23a). `Speech::waiting_secs` intentionally excludes the currently-executing job (`am-media/src/speech.rs:292-296`). Under parallel CPU contention, once `r.gate.store(true)` runs, the worker can pop the joined job so `waiting_secs()` drops to 0 (`LiveOut::Behind { seconds: 0 }`) **before** `Fake::transcribe` appends that job to `seen.jobs` (`live.rs:881`), failing `live.rs:1311` (`jobs.iter().any(|(len, _)| *len > 12.5)`). Similarly, if `Runner::run` is preempted while `r.feed` pushes the initial 60 s, `submit()` (`live.rs:378`) runs before `report_behind()` (`live.rs:380`) and can join ~28 s into job #1, dropping remaining `pending` near the 20 s threshold once the worker pops job #1.
2. **`am-engine/tests/queue_flow.rs` `agent_messages_in_a_row_become_one_item_and_cancel_files_them` (`queue_flow.rs:341`):** **Test timing / event-ordering assumption only, not a product race.** In `Floor::tick` (`floor.rs:1141-1148`), `flush_queues()` emits `EngineEvent::Queue` before `emit_view(false)` emits `EngineEvent::Floor`. The test waits on `r.queue("ann")` (`queue_flow.rs:325-331`) and immediately calls `r.view()` at line 341 without waiting for `EngineEvent::Floor`; under parallel load the test thread reads the previous `FloorView` (`inbox_backlog` still 0 or 1) before line 1148 runs.

---

## What was not checked

- Full workspace `cargo fmt`, `cargo clippy`, and existing test suites (`am-core`, `am-engine`, `am-app`) were not re-run (the lead was running them concurrently per brief; only targeted scratch-copy probe tests were built and executed in `CARGO_TARGET_DIR=app/target-m23a-review`, which was deleted afterwards along with the scratch copy).
- No real CLI sessions (`claude`, `agy`, `opencode`, `codex`) and no live GUI windows or screenshots were started (the Tester's `test-report-m23a.md`, `spike-cancel-keys.md`, and real Claude 2.1.353 screen captures in `provider_screen.rs` / `cancel_flow.rs` were reviewed instead).
- Pre-existing M11 and M21 diffs in the same uncommitted tree outside M23a scope were not re-reviewed.


---

## Second review (M23a fixes + AMN-67/68/69)

Reviewer: `m23a-review2`, 2026-12-19, card `AMN-87`. Read-only on product code and real-tree tests.
Scope: re-review of all M23a must-fix (`M23aR-1`..`M23aR-5`) and should-fix (`S1`..`S9`) fixes (`AMN-85`, `AMN-86`) plus follow-up fixes `AMN-67` Part 2, `AMN-69` (M11 S17–S21), and `AMN-68` (S4 non-blocking temp teardown) prior to building the Windows installer.

### Verdict: MERGE-READY

Zero must-fix defects found. All five prior must-fix items (`M23aR-1`..`M23aR-5`), all nine prior should-fix items (`S1`..`S9`), `AMN-67` Part 2, `AMN-69` (S17–S21), and `AMN-68` (S4 non-blocking temp teardown) are cleanly implemented and verified by code inspection and automated checks. Three minor non-blocking should-fix items (`S10`–`S12`) are noted below for future cleanup.

### Verification Matrix

| Item | Status | Evidence |
|---|---|---|
| **M23aR-1 (AMN-82)** | **FIXED** | `provider_screen.rs:555-633` (`collapse_ws` in `is_question_dialog` over 6-row footer & 14-row tail; added `"review your answers"`, `"submit answers"`, `"ready to submit"`; added `"accept edits on"` to Claude `ready` markers at line 83; added `claude_prompt_returned` requiring `"declined to answer"` or `shows_interrupted` + horizontal-rule-delimited input box). `runtime.rs:1393-1444` (`reconcile_open_questions` requires positive `prompt_returned` and `clear_quiet_ticks >= 2`, removed unconditional `10 * interrupt_idle` release, keeps `3 * interrupt_idle` only after positive prompt return). Cannot type into an open dialog (Review/Submit, wrapped footer, long custom answer) and releases reliably via hooks (`PostToolUse`/`PostToolUseFailure`/`Stop`/`UserPromptSubmit`/`SessionStart`) or Esc-without-hook across `Bypass`/`AcceptEdits`/`Ask` modes. |
| **M23aR-2 (M23a.7b)** | **FIXED** | `am-app/src/model.rs:178-193` (`default_cancel_key`: `OpenCode | OpenCodeGo => "esc+esc"`, `Codex => "esc"`; `cancel_verified_builtin`: true for `ClaudeCode`, `Antigravity`, `OpenCode`, `OpenCodeGo`, `Codex`). `am-app/src/engine_backend/providers.rs:172-245` pulls built-in cancel defaults and effective `cancel_verified`/`cancel_enabled` directly from `am_engine::ProviderRegistry::infos()`; drift test `model_cancel_defaults_match_engine_provider_registry` (`providers.rs:298-329`) passes. |
| **M23aR-3 (`esc+esc`)** | **FIXED** | `cancel.rs:376-404` (`cancel_tick` in `CancelPhase::WaitingEnd { second_key_due }`): clears `second_key_due` without writing Esc #2 if `telemetry_stop_seen` or (`caps.screen_detection` and `ScreenState::Ready` or `shows_interrupted`); aborts cleanly with `CancelRefused` (`Action::AbortDialog`) without writing Esc #2 if `has_open_questions`, `at_permission_prompt`, `at_question_dialog`, or `is_modal_dialog`. |
| **M23aR-4 (mid-cancel races)** | **FIXED** | `queue.rs:568-570` (`can_deliver`) and `queue.rs:899-901` (`interrupt_for_forced`) return early when `cancels.is_pending(id)`; `composer.rs:333-335` (`steer_refusal`) refuses user Steer while cancelling; `session.rs:565-566` (`stop_session_inner`) clears `cancels.pending` and `cancels.dirty_input` on stop/restart/teardown. |
| **M23aR-5 (AMN-80 restart)** | **FIXED** | `session.rs:594-612` (`stop_session_inner`) sets `close_turn = log_exit || rt.quiet_turn_open || rt.state == AgentState::Active` before `rt.reset_queue_for_start()` and calls `activity_observe` with `TurnEdge::End { end: "exit" }`. `activity.rs:532` (`close_turn`) is a no-op when `open_turn` is already `None`, so screen providers close cleanly and telemetry providers are never double-closed. |
| **S1 (`PromptRestored`)** | **FIXED** | `am-app/src/composer.rs:338-349` (`Draft::merge_attachments` deduplicating by path); `am-app/src/app/update/composer.rs:332-363` preserves non-empty drafts by appending restored text after a blank line and merging unique chips instead of wiping. |
| **S2 (Telemetry `Stop` in cancel)** | **FIXED** | `runtime.rs:928-933` skips pushing `Telemetry::Stop` to `out.tele` when `cancelling` is true, so `finalize_cancel` records `turn-end: "interrupted"`. |
| **S3 (Stranded messages)** | **FIXED** | (a) `queue.rs:778-782` syncs `QueueItem.message_ids = printed` for riding `note`s; (b) `cancel.rs:809-843, 852-909` checks `open_count() + need <= QUEUE_CAP` before moving files and rolls back on `queue.add` error; (c) `CarriedTurn` (`runtime.rs`, `queue.rs:766-774`, `cancel.rs:546-556, 623-629, 697-783`) marks carried `Messages` items `Cancelled` and restores them on `ResendCancelled`. |
| **S4 (`recover_interrupted`)** | **FIXED** | `runtime.rs:1490-1546` checks `interrupt_retried` across both `f_id` and `carried_turns` and preserves each carried turn's original `QueueSource`. |
| **S5 (`ClearingInput` `Unknown`)** | **FIXED** | `cancel.rs:471-478` conservatively sets `dirty_input` and warns whenever `check != InputBoxCheck::Empty`. |
| **S6 (UI copy/quick button)** | **FIXED** | `screens/composer.rs:767-799` (`cancel_tooltip` distinguishes user-disabled `none` from untested providers); `screens/providers.rs:731-860` (`cancel_panel_copy` adds Codex 2x Esc Rewind warning, accurate `esc+esc` hint, `off · disabled by you`, and `esc+esc` quick-pick button). |
| **S7 (`Cancels` cleanup)** | **FIXED** | `cancel.rs:77-87` (`Cancels::remove_agent`, `prune_retained`) called from `floor.rs:522` (`remove_agent`), `teardown.rs:443` (`finalize_teardown`), and `composer.rs:727-728` (`composer_sweep`). |
| **S8 & S9 (Test flakes)** | **FIXED** | `tests/queue_flow.rs:341-347` waits for `r.view()` `inbox_backlog == 2`; `live.rs:1265, 1301-1306` feeds 80 s initial window and waits on `seen.jobs` (`len > 12.5`) alongside `Behind { seconds: 0 }`. |
| **AMN-67 Part 2 (`limits.rs`)** | **FIXED** | `limits.rs:446-481` (`is_limit_check_excluded`): excludes tearing-down, missing, archived agents and temps with `>= 1` assigned card in `tasks.json` (`board.last_view` with `Board::load` fallback) where all assigned cards are `Status::Done`; keeps permanent agents and temps with 0 cards or any open card included. Applied in `limit_check_tick` (`held` line 508, `resume_unannounced` line 518), `resume_from_limit` (line 370), and `enforce_limits_at` (line 813). |
| **AMN-69 (M11 S17–S21)** | **FIXED** | Unified `Option<SentUpdate>` on `assist::Run` (`assist.rs:47-54, 80`), removing `FailStamp`/`rt.failed_at` from `runtime.rs` and assistant reset logic from `queue.rs` (S21); `assist_note_answer` (`assist.rs:1083-1142`) proves unproven in-flight `Meeting` items and settles `run.sent` (S17); `assist_check_delivery` (`assist_redeliver.rs:65-78`) settles `None`/`Cancelled` items and clears stale `DeliveryFailed` pause (S18); `assist_owns_agent` (`assist.rs:371-376`, `assist_off.rs:52-54`) + `floor.rs:715-732` route `RestartAgent`/`StartFreshAgent` on active or tearing-down assistant rows to `assist_restart` (S19); `assist_redeliver.rs:86-93` restricts `Active && !has_in_flight` late proof to providers without telemetry hooks or screen busy markers (S20). Ordinary agents (Feature 12) unchanged. |
| **AMN-68 (S4 non-blocking teardown)** | **FIXED** | `teardown.rs`, `session.rs:550-622`, `spawner.rs`, `router.rs`, `chat.rs`, `assist.rs`, `meeting_notes.rs`, `floor.rs`: zero `thread::sleep` or blocking `PtySession::kill` / `git::finish_worktree` / `remove_dir_all` on the engine thread during normal teardown (bounded 20 ms poll sleep exists only inside `drain_teardowns_on_close` on `Floor::close`). `stop_session_for_teardown` kills off-thread, clears `cancels.pending`/`dirty_input` (M23aR-4), and closes `open_turn` with `"exit"` (M23aR-5); `finalize_teardown` calls `cancels.remove_agent` (S7) and logs `TempDone` after folder & registry removal. `running_temp_count()` (`floor.rs:1186-1192`) frees slots immediately; `unique_temp_id()` (`spawner.rs:151-165`) avoids ID/folder collisions; `Assist::pending_start` (`assist.rs:423-427, 496-503, 899, 1025, 1209`) cleanly defers `assist_begin`/`assist_restart`/`assist_switch_to_backup` while `teardowns.has_assist()` is true; `deliver_teardown_agents` (`router.rs:170-216`) appends the worktree note, falls back to `lead` if parent disappeared, mirrors to Done reports, and calls `teardown_delivery_finished` on every exit path (same for `chat.rs` `DoneToChat`); `Floor::close()` drains in-flight teardowns with a bounded timeout and `Teardowns::drop` joins any worktree worker thread. |

### New Should-Fix (non-blocking)

1. **S10 — Guard `start_session` / `start_all` / `poll_login` against tearing-down IDs (`session.rs::start_session`, `session.rs::poll_login`, `floor.rs::start_all`, `agent_requests.rs`):** Add an early `if self.teardowns.is_tearing_down(id) { return; }` in `start_session` (and skip tearing-down agents in `start_all` / `poll_login`). Currently, if `Floor::open` -> `assist_sweep` leaves a crash-orphaned assistant in `RemovingDir` due to a transient folder lock, `start_all()` could attempt to spawn a session for it before `teardown_tick()` removes it; similarly an explicit `lead` `agent-requests` `start` targeting a tearing-down temp could spawn a session mid-teardown.
2. **S11 — `TeardownOnDone::Stopped` parent fallback and `DoneToChat` quiet failure (`teardown.rs::finalize_teardown`, `chat.rs::finish_chat_copy` / `chat_from_agent` / `finish_agent_post`):**
   - In `finalize_teardown`, if `TeardownOnDone::Stopped { parent }` named a non-`lead` parent temp that itself finished tearing down mid-teardown, `send_app_message(&parent, ...)` drops the notice instead of falling back to `LEAD_ID` (unlike `deliver_teardown_agents`).
   - On `is_temp_done` error paths in `chat.rs`, `fail_outbox` bounces a message into the tearing-down temp's inbox instead of calling `fail_quiet` (harmless since `RemovingDir` deletes the folder right after).
3. **S12 — Minor copy/doc/prune nits:**
   - `screens/composer.rs::cancel_tooltip` formats `esc+esc` as `"sends Esc+Esc once"` / `"Sent Esc+Esc once"`.
   - `queue.rs::reset_queue_for_start` doc comment still mentions `"or meeting update"` even though S21 moved `Meeting` cleanup to `assist_refresh`.
   - `cancels.carried_on_cancel` is cleared on `remove_agent` and `take_carried_if_room`, not pruned in `composer_sweep` if a cancelled item ages past `FINISHED_KEEP` (30).

### What was run

All commands ran in `D:\Koding\AgentMonitor\app` with `PATH` having `C:\msys64\mingw64\bin` first and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m23a-review2` (deleted when done):

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | **PASS** (exit 0) |
| `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** (0 warnings) |
| `cargo clippy -p am-engine --no-default-features -- -D warnings` | **PASS** (0 warnings) |
| `cargo test -p am-core` | **PASS** (`301` unit + `2` `activity_m12` + `1` pre-existing ignored + `8` `assist_m11` + `22` `core_contract` + `9` `meeting_m10` + `1` `smoke` = **343 passed, 0 failed, 1 ignored**) |
| `cargo test -p am-app` | **PASS** (**520 passed, 0 failed, 0 ignored**) |

Not re-run here (just passed on this exact tree per lead's brief): `am-engine --lib` (369) and the 15 `am-engine` integration suites, plus live real-CLI / GUI sessions.
