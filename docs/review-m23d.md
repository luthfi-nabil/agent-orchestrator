# Milestone 23d Code Review — Job Handoff (M23.1 & M23.2)

**Verdict: MERGE-READY** — All findings from the initial review (`AMN-130`) are resolved and verified in the Second Review (`AMN-132`): blocking must-fix `M23dR-1` (`am-engine/src/handoff.rs` & `floor.rs`) and all 6 non-blocking should-fix items (`S1`–`S6`) are fixed cleanly with genuine regression tests and clean hygiene.

- **Cards:** `AMN-130` (`M23d-R01`, initial review — BLOCKED) → `AMN-131` (fixes) → `AMN-132` (`M23d-R02`, second review — **MERGE-READY**)
- **Reviewers:** `m23d-review` (initial), `m23d-review2` (second review; read-only)
- **Date:** 2026-12-21
- **Reviewed against:** `app/docs/plan-m23b-d.md` (§1, §4, §6.3, §7.3 `M23d.1a`–`M23d.5e`, §8 OQ3/OQ4 defaults), `app/design/handoff-m23d.html`, `app/docs/review-m23c.md` (`S1`–`S5`), and `app/docs/architecture.md`.
- **Scope inspected:**
  - `am-core`: `handoff.rs`, `settings.rs`, `layout.rs`, `registry.rs`, `agentreq.rs`, `errcode.rs`, `queue.rs`, `limits.rs`.
  - `am-engine`: `handoff.rs`, `handoff_brief.rs`, `guard.rs`, `recovery.rs`, `agent_requests.rs`, `protocol.rs`, `floor.rs`, `stop.rs`, `composer.rs`, `queue.rs`, `sleep.rs`, `breaker.rs`, `limits.rs`, `session.rs`, `api.rs`, `tests/handoff_flow.rs`, `tests/sleep_flow.rs`.
  - `am-app`: `handoff.rs`, `model.rs`, `model/guard.rs`, `guard_map.rs`, `engine_backend.rs`, `engine_backend/map.rs`, `fake_handoff.rs`, `app.rs`, `app/state.rs`, `app/view.rs`, `app/update/{handoff,floor,moved_win,popout,tick}.rs`, `screens/{handoff,floor,floor_win,detail,popout,composer,guardrails,guard_m5,tabs}.rs`, `app/handoff_tests.rs`, `app/sleep_tests.rs`.

---

## Summary

Overall M23d is cleanly architected across dedicated `am-core/src/handoff.rs`, `am-engine/src/handoff_brief.rs`, `am-engine/src/handoff.rs`, `am-app/src/handoff.rs`, `am-app/src/screens/handoff.rs`, `am-app/src/app/update/handoff.rs`, and `am-app/src/fake_handoff.rs` modules with zero bloat in `Floor::update_runtime` and zero `am_core`/`am_engine` imports in any M23d-touched `screens/*.rs`. Almost all criteria pass cleanly, including Lead switch, Automatic `AGENTS.md` fallback, banner LAST option indexing, `review-m23c.md` `S1`–`S5`, `record_wake_failed` View-before-WakeFailed ordering, and `sleep_tests.rs` `TempDirsGuard`.

One blocking bug (`M23dR-1`) prevents `MERGE-READY`: handing off a worker to an **already-running existing target** (e.g., `lead` or another active worker currently delivering a turn) invokes `Queue::load` in `execute_step4_move_files` and `sync_runtime_queues_after_step4`, which runs crash-recovery mutation on the target's live `ItemState::Delivering` item—rewinding it to `Queued` (causing duplicate delivery) or failing a live Steer with `"app closed"`—and similarly runs `Queue::load` before `recovery::prove_interrupted` during `Floor::open()`.

---

## Must-Fix Findings (Blocking)

### `M23dR-1`: `execute_step4_move_files`, `sync_runtime_queues_after_step4`, and `recover_worker_journal` use `Queue::load` instead of `Queue::load_raw` (and live Step 4 does not flush `qdirty` first)
- **Locations:**
  - `crates/am-engine/src/handoff.rs`: `run_worker_journal_live`, `sync_runtime_queues_after_step4`, `execute_step4_move_files`, `recover_worker_journal`
  - `crates/am-engine/src/floor.rs`: `Floor::open` (`recover_handoff` vs `prove_interrupted`)
- **Criteria impacted:** `M23d.3a`, `M23d.3b`, `M23d.3c`
- **Problem:**
  1. **Live handoff to a busy existing target corrupts its in-flight turn:** `Queue::load` (`am-core/src/queue.rs`) is specifically the crash-recovery loader: for every item with `state == ItemState::Delivering` and `proof.is_none()`, it rewrites `Delivery::Now` (Steer) to `ItemState::Failed { error: Some("app closed") }` and rewrites every other `Delivering` item back to `ItemState::Queued`. During a live worker handoff to an existing running target (e.g. `lead` or another worker currently mid-turn with `rt.in_flight = Some(...)`), `run_worker_journal_live` calls `execute_step4_move_files` (which calls `Queue::load(layout, &journal.target)` and saves the mutated queue to disk) and then `sync_runtime_queues_after_step4` (which calls `Queue::load(&self.layout, &journal.target)` again and overwrites `rt.queue = q`). This mutates the live target's in-flight `Delivering` item into `Queued` (triggering duplicate delivery) or `Failed("app closed")` while `rt.in_flight` still points to it.
  2. **Unflushed in-memory queue mutations on `target`/`source` can be lost:** `run_worker_journal_live` calls `execute_step4_move_files` (which reads `agents/<target>/queue.json` from disk) without flushing `self.qdirty` first, then replaces `rt.queue` with what was read from disk. Any queued item added to `target` in the same tick before handoff completes would be dropped.
  3. **Crash recovery bypasses Rule 2 `prove_interrupted`:** In `Floor::open()`, `recovery::recover_handoff` runs *before* `recovery::prove_interrupted`. Because `execute_step4_move_files` and `recover_worker_journal` (`StartingTarget`) call `Queue::load` and `save()` on `target` (and `source`), any unrelated `Delivering` item on `target` whose hook/ack proof was recorded just before the crash is prematurely rewritten to `Queued` or `Failed("app closed")` and persisted before `prove_interrupted` can check `telemetry/events.jsonl` or `.ack` to mark it `Delivered`.
- **Required Fix:**
  1. Call `self.flush_queues()` in `run_worker_journal_live` (or `complete_worker_handoff`) immediately before `execute_step4_move_files` so disk `queue.json` reflects all in-memory queue items on `target` and `source`.
  2. Replace `Queue::load` with `Queue::load_raw` in `execute_step4_move_files` (both `dst_q` and `src_q`), `sync_runtime_queues_after_step4`, and `recover_worker_journal` (`StartingTarget`), so live `Delivering` items on an active target are preserved untouched and interrupted `Delivering` items remain intact for Rule 2 `prove_interrupted` during `Floor::open()`.
  3. Add a regression test in `crates/am-engine/tests/handoff_flow.rs` that hands off a worker to an existing target currently in the middle of a `Delivering` turn (and optionally a Rule 11 crash-recovery test where `target` has a provable `Delivering` item), verifying the target's `Delivering` item stays `Delivering` (live) / becomes `Delivered` via `prove_interrupted` (recovery) with zero duplicate delivery and no `"app closed"` error.

---

## Should-Fix Findings (Non-Blocking)

- **`S1` (`crates/am-engine/src/handoff.rs::handoff_worker`):** For `HandoffTarget::New(new_agent)`, pre-flight validation checks empty `name` and existing `cwd`, but does not check `am_core::chat::is_reserved_name(&new_agent.name)`. If the user or `agent-requests` requests a reserved name (e.g. `"user"`, `"lead"`, `"chat"`), `handoff_worker` emits `Started`, returns `Ok(())` (so `agent-requests` moves the file to `.done/`), stops `source`, and only fails later in Step 2 (`Registry::add`), leaving `source` stopped and un-handed-off. Validating `is_reserved_name` in pre-flight prevents stopping `source` on an invalid new-target name.
- **`S2` (`crates/am-engine/src/guard.rs::guard_view` & `crates/am-engine/src/handoff.rs::read_lead_backup_models`):** `Floor::tick()` calls `self.emit_guard(false)` -> `guard_view()` -> `read_lead_backup_models()` on **every tick** (~10–20×/sec per open floor), performing synchronous `fs::metadata` + `fs::read_to_string` + full Markdown parsing on the single engine thread. Caching parsed backup models in `Handoffs` (keyed on `(path, modified, len)` or refreshed during `scan_workflow` / `WorkflowStatus` / `Refresh`) eliminates repeated per-tick disk reads.
- **`S3` (`crates/am-app/src/handoff.rs::antigravity_group_for_model`):** The UI mirror of Antigravity model-to-group mapping omits `g1-pro` (`Gemini 4 Argon`), `haiku`/`fable`/`o1`/`o3` (`Claude and GPT models`), and `orchestrator` (`Gemini Models`) that `am_core::limits::agy_group_for_model` matches. Aligning the patterns ensures accurate group-level limit meters in `Modal::HandoffLead` and Guardrails for all Antigravity models.
- **`S4` (`crates/am-app/src/screens/popout.rs::window`):** Clicking `"Open <tid> →"` in `handed_off_terminal_placeholder` or `screens/composer.rs` handed-off notice inside a PopOut window emits unmapped `Message::OpenDetail(tid)`, which targets the main window's active floor rather than `p.floor` when the PopOut belongs to a moved floor window (`screens/floor_win.rs` already maps `Message::OpenDetail` -> `FloorWinMsg::SelectAgent`). Adding a `Message::PopOpenDetail(String)` arm (or focusing `p.floor`) keeps PopOut handoff links strictly floor-scoped.
- **`S5` (`crates/am-app/src/screens/floor.rs::status_badge`):** `status_badge` checks `a.stopping`, then `a.is_sleeping()`, then `a.health.label()`, falling through to `state_badge` only when `health == Health::Ok`. If an agent was handed off while `health == Health::LimitReached` or `NotLoggedIn`, the Detail header renders `"limit reached to <target>"` instead of `"↗ handed off to <target>"`. Checking `if a.is_handed_off() { return handoff_badge(t); }` before `a.health.label()` fixes it.
- **`S6` (`crates/am-engine/src/agent_requests.rs::run_agent_request`):** `AgentAction::Start` and `AgentAction::Restart` do not check `rec.handed_off_to.is_some()`, so `lead` could start a handed-off worker via `agent-requests/` with `handedOffTo` still persisted on disk (whereas manual UI `WakeAgent` refuses and routes through confirmation + `ClearHandedOffAndStart`). Refusing `Start`/`Restart` for handed-off workers (or documenting/clearing explicitly) keeps `handedOffTo` semantics uniform.

---

## Acceptance Criteria Checklist (`plan-m23b-d.md` §7.3)

| Code | Criterion | Verdict | Notes |
|---|---|---|---|
| **M23d.1a** | Lead switch keeps id `lead`, `memory.md`, `handoff.md`, `queue.json`, `inbox/`, cards, running temps, and floor rights; only `provider`/`model` change and saved `session-id` is cleared | **PASS** | `handoff.rs::finish_lead_handoff`, `handoff_flow.rs::lead_switch_preserves_identity_and_clears_limit_breaker_keeping_user_and_budget`. |
| **M23d.1b** | Lead switch clears `PauseKind::Limit`, `PauseKind::BreakerStop` (+ `reset_breaker`), `limits.refused`; pre-checks target limit before mutating/stopping; keeps `PauseKind::User` & `PauseKind::Budget`; re-runs `enforce_limits()` | **PASS** | Verified in `handoff.rs::handoff_lead_inner`, `finish_lead_handoff`, `breaker.rs::reset_breaker`, and `handoff_flow.rs`. |
| **M23d.1c** | App-built continuation brief from `handoff.md`, `memory.md` (`## Rules` + tail), `activity.jsonl`, `board.md`, open `tasks.json` cards/asks, pending queue/inbox, running temps, and user note | **PASS** | `handoff_brief.rs::build_lead_handoff_brief` + `am-core/src/handoff.rs::{extract_memory_rules_and_tail, build_continuation_brief}`. |
| **M23d.1d** | Optional summary runs ONLY when alive, awake, and unpaused, with bounded timeout (`handoff_summary_timeout`) starting at enqueue (includes queue wait) | **PASS** | `handoff.rs::handoff_lead_inner`, `handoff_worker`, `tick_handoffs`, and `lead_switch_summary_timeout_includes_queue_wait_and_preserves_budget_pause`. |
| **M23d.1e** | Real-CLI orchestrator switch test | **DEFERRED TO TESTER** | Live CLI execution is owned by `m23d-test` (`AMN-129`); engine boot-prompt and `handoff-brief.md` paths verified clean by inspection. |
| **M23d.2a** | Guardrails `lead_limit_fallback` (`OneClick` default \| `Automatic`) persists in `settings.json`; legacy files default to `OneClick` | **PASS** | `am-core/src/settings.rs` (`leadLimitFallback`), `guard_map.rs`, `handoff_tests.rs`. |
| **M23d.2b** | Deterministic `parse_lead_backup_models` (code-fence safety, explicit directive priority over `Model reference` table, ignores `none`/`-`/`n/a`, canonicalizes & validates) | **PASS** | `am-core/src/handoff.rs` + unit tests; workflow priority order `.agentmonitor/savedconfig.md` -> `AGENTS.md` -> `CLAUDE.md` -> `.claude/CLAUDE.md` verified in `handoff.rs::read_lead_backup_models`. |
| **M23d.2c** | Under `Automatic`, idle limited `lead` switches to first available un-limited backup with 10m cooldown & 3/hr anti-ping-pong cap | **PASS** | `handoff.rs::tick_lead_auto_fallback` + `automatic_lead_fallback_parses_agents_md_handles_none_and_anti_ping_pong`. |
| **M23d.2d** | Under `Automatic`, no defined/available backup never guesses or loops; degrades cleanly to One-click banner with `lead_fallback_status` | **PASS** | Verified in `handoff.rs::tick_lead_auto_fallback`, `screens/guard_m5.rs::banner`, `screens/guardrails.rs::lead_fallback_panel`, `handoff_flow.rs`, and `handoff_tests.rs`. |
| **M23d.3a** | Exact 7-step crash-safe worker handoff order (non-blocking stop, `handedOffTo` not archived, journal, idempotent moves with attachment path rewriting, board reassignment, target start/wake, journal delete) | **PASS** *(fixed in AMN-131)* | `run_worker_journal_live` now calls `self.flush_queues()` before `execute_step4_move_files`; `execute_step4_move_files` and `sync_runtime_queues_after_step4` use `Queue::load_raw`, preserving a live busy target's `Delivering` item (`live_handoff_to_busy_existing_target_preserves_delivering_and_unflushed_queue`). |
| **M23d.3b** | Excludes `Delivering` (snapshotted before stop), `Brief`, `Clear`, `Meeting`, `Delivered`, `Cancelled`, `Failed`; Done cards keep `source`; open `humanQA` routes answers to `target` | **PASS** | Verified in `begin_worker_stop`, `complete_worker_handoff`, `execute_step5_reassign_board`, and `handoff_flow.rs`. |
| **M23d.3c** | Crash-in-the-middle recovery Rule 11 (`Stopping` rollback; `MovingFiles`/`ReassigningBoard`/`StartingTarget` idempotent finish before `sweep_orphan_copies` & `start_all`) | **PASS** *(fixed in AMN-131)* | `Floor::open()` runs `prove_interrupted` before `recover_handoff` (preserving pre-crash `queue.json` mtime for Rule 2 hook proof) while `recover_worker_journal` & `execute_step4_move_files` use `Queue::load_raw` and still run before `count_interrupted`, `sweep_orphan_copies`, and `start_all` (`crash_recovery_moving_files_preserves_targets_provable_delivering_item_for_rule2`). |
| **M23d.3d** | Temps handoffable only before `done` (refused once tearing down); preserves `parent` (and `worktree.json`/branch/cwd when `New`) | **PASS** | Verified in `handoff.rs`, `floor.rs::running_temp_count`, and `temp_handoff_before_vs_after_done_preserves_parent_and_worktree`. |
| **M23d.3e** | `"action": "handoff"` in `agent-requests/` works for workers (existing or new), strictly refuses `lead`, documented in `PROTOCOL.md` | **PASS** | `am-core/src/agentreq.rs`, `am-engine/src/agent_requests.rs`, `am-engine/src/protocol.rs`, `handoff_flow.rs`. |
| **M23d.3f** | Sleeping source stays asleep (never woken); sleeping target wakes | **PASS** | Verified in `begin_worker_stop`, `run_worker_journal_live`, `recover_worker_journal`, and `sleeping_source_stays_asleep_sleeping_target_wakes_preview_and_clear_handed_off`. |
| **M23d.3g** | `HandoffPreview` & UI dialog list every mission & webhook targeting `source` (OQ4 default) | **PASS** | `handoff.rs::handoff_preview`, `screens/handoff.rs::worker_modal_with`, `handoff_flow.rs`, `handoff_tests.rs`. |
| **M23d.4a** | Banner option `"Continue on another model…"` appended STRICTLY LAST (`idx=2` Limit/BreakerStop, `idx=3` Budget); existing indices preserved on banners & Ask cards; emits `OpenLeadModal` keeping pause/card open | **PASS** | `guard.rs::{sync_orch_banner, is_orch_banner_handoff_option, handle_orch_banner_answer}`, `floor.rs::answer_ask_checked_full`, `handoff_flow.rs`. |
| **M23d.4b** | Marked `handedOffTo` never auto-starts on restart/`start_all`/`start_floor`/limit reset/`StartAllAgents`/`WakeAgent`; manual Start confirms -> `ClearHandedOffAndStart` | **PASS** | Verified in `lifecycle.rs`, `handoff.rs::clear_handed_off_and_start`, `sleep.rs`, `screens/handoff.rs::start_handed_off_modal_with`, `handoff_flow.rs`, and `handoff_tests.rs`. |
| **M23d.5a–e** | UI controls, Guardrails fallback panel + Workflow nav, `Modal::HandoffLead` & `Modal::HandoffWorker`, handed-off badge/jump, M24b multi-window `FloorId` routing, zero `am_core`/`am_engine` imports in `screens/*.rs` | **PASS** | Verified across all M23d screens, `app/update/handoff.rs`, `app/update/{floor,moved_win,popout,tick}.rs`, `handoff_tests.rs` (6 genuine non-vacuous tests), and static import scan. (Minor PopOut `OpenDetail` & `status_badge` items noted in `S4`/`S5`.) |

---

## `review-m23c.md` Follow-Ups & Hygiene Verification

- **`review-m23c.md` S1:** Verified in `screens/floor.rs::terminal_canvas_ctx`, `sleeping_terminal_placeholder`, and `screens/popout.rs::window` (`a.is_sleeping() || (a.wake_failed.is_some() && a.is_stopped_permanent())` with `"<Name> failed to start"` + `✕` when not sleeping) + `handoff_tests.rs`. **PASS**.
- **`review-m23c.md` S2:** Verified in `am-engine/src/composer.rs::sleeping_steer_pause_refusal`, `composer_send`, and `am-engine/src/queue.rs::queue_steer` + `handoff_flow.rs`. **PASS**.
- **`review-m23c.md` S3:** Verified in `am-engine/src/agent_requests.rs::run_agent_request` (`AgentAction::Start` checks `wake_agent_for_request` `bool` + `wake_failed`/`not_logged_in`/`start_error`) + `handoff_flow.rs`. **PASS**.
- **`review-m23c.md` S4:** Verified in `am-app/src/screens/tabs.rs::tab_status_summary` (includes sleeping count in both working and idle summaries) + `handoff_tests.rs`. **PASS**.
- **`review-m23c.md` S5:** Verified in `am-app/src/app.rs` (`activate`, `open_path`, `remove_tab_silently` clear `guard_ui.sleep_custom` and `guard_ui.sleep_custom_draft`) + `handoff_tests.rs`. **PASS**.
- **`record_wake_failed` ordering (`am-engine/src/sleep.rs`):** `self.emit_view(true)` runs before `self.emit(EngineEvent::Sleep(SleepEvent::WakeFailed { .. }))`. **PASS**.
- **`sleep_tests.rs` scratch cleanup:** `TempDirsGuard` RAII `Drop` cleans up `%TEMP%\am-m23c-fe-*` (and `handoff_tests.rs` cleans up `%TEMP%\am-m23d-fe-*`) even on panic. **PASS**.

---

## Hygiene & Static Audit

- **`cargo fmt --all -- --check`:** Exit `0` (clean).
- **Crate & UI boundaries (`architecture.md`):** Zero `am_core`/`am_engine` imports in `screens/handoff.rs` and all M23d-touched `screens/*.rs`; `Floor::update_runtime` untouched; all new engine/UI state lives in dedicated `handoff*.rs` modules.
- **M24-HF1 console & Explorer hygiene:** Zero `Command::new` calls added in M23d files; `%TEMP%\.agentmonitor` verified absent (`False`).
- **Read-only compliance:** Zero product or test files modified; zero `target*` folders created; zero commits made.

---

## Second Review (`AMN-132`)

- **Verdict:** **MERGE-READY**
- **Reviewer:** `m23d-review2` (focused read-only re-review of `AMN-131` fixes)
- **Date:** 2026-12-21

### Fix-by-Fix Verification

1. **`M23dR-1` (`crates/am-engine/src/handoff.rs`, `crates/am-engine/src/floor.rs`, `crates/am-engine/tests/handoff_flow.rs`) — VERIFIED FIXED**
   - `Floor::run_worker_journal_live` (`handoff.rs:1203`) calls `self.flush_queues()` immediately before `execute_step4_move_files`, ensuring unflushed in-memory queue mutations on both `target` and `source` are persisted before Step 4 reads disk queues.
   - `Queue::load_raw` is used in `execute_step4_move_files` for both `dst_q` (`handoff.rs:1750`) and `src_q` (`handoff.rs:1767`), in `sync_runtime_queues_after_step4` for both `target` and `source` (`handoff.rs:1313, 1320`), and in `recover_worker_journal` (`StartingTarget`, `handoff.rs:1925`). Remaining `Queue::load` fallbacks (`handoff.rs:571, 1082`) are read-only `source` lookups when `rts` is absent and never mutate disk or touch `target`.
   - `Floor::open()` (`floor.rs:146-162`) orders `recovery::prove_interrupted` strictly before `recovery::recover_handoff` (both after `Registry::load` and before `count_interrupted`, `repair_temps`, `sweep_orphan_copies`, `ensure_runtime`, and `start_all`). Critical ordering audit confirms this is sound and necessary: `prove_interrupted` matches `UserPromptSubmit` timestamps against `queue.json` `mtime` before `recover_handoff` saves moved items to `dst_q`, stamps `proof = Some("hook" | "ack")` while keeping `Delivering` state, and `recover_handoff` preserves both proven and unproven `Delivering` items via `Queue::load_raw` (`Queue::add_forced` only inserts at index `0` or `first_finished_index()`). `sweep_orphan_copies` still runs after Rule 11 moves queue items and attachment directories, and new targets created in Step 2 are already persisted in `agents.json` before `MovingFiles` so `Registry::load` covers them too.
   - Regression tests inspected in `crates/am-engine/tests/handoff_flow.rs`:
     - `live_handoff_to_busy_existing_target_preserves_delivering_and_unflushed_queue`: genuine end-to-end test driving `bob` into a live `Delivering` Steer turn, bursting `QueueAdd("BOB_UNFLUSHED_ITEM")` + synchronous `HandoffWorker` from sleeping `ann`, asserting `BOB_IN_FLIGHT_STEER` remains `Delivering` (`error == None`, `attempts == 1`, no `"app closed"`), both queued items are preserved, and subsequent telemetry transitions it cleanly to `Delivered` with `attempts == 1`.
     - `crash_recovery_moving_files_preserves_targets_provable_delivering_item_for_rule2`: genuine crash-recovery test seeding a provable `Delivering` Steer item + post-save `UserPromptSubmit` hook on `bob` alongside an interrupted `MovingFiles` journal, asserting Rule 2 proves `bob`'s item to `Delivered` (`proof == Some("hook")`, `error == None`) while Rule 11 carries `ANN_CARRIED_ON_CRASH` and removes the journal.
2. **`S1` (`crates/am-engine/src/handoff.rs::handoff_worker`) — VERIFIED FIXED**
   - Pre-flight `am_core::chat::is_reserved_name(&new_agent.name)` check runs at `handoff.rs:796-805` before emitting `HandoffEvent::Started` or stopping `source`.
   - Verified by `handoff_worker_new_reserved_name_fails_preflight_without_stopping_source` (`handoff_flow.rs:1990-2042`) checking `["lead", "user", "chat", "meeting"]` with zero `Started` events and `ann` remaining alive and un-handed-off.
3. **`S2` (`crates/am-engine/src/handoff.rs`, `guard.rs`, `floor.rs`) — VERIFIED FIXED**
   - `BackupModelsCache` on `Handoffs` (`handoff.rs:76-80`) caches parsed models keyed by `(path, modified, len)` fingerprint (`backup_file_fingerprint`), refreshed in `emit_guard` (`guard.rs:674`) and `tick_lead_auto_fallback` (`handoff.rs:1581`), read from cache in `guard_view()` (`guard.rs:668`), and invalidated in `Floor::set_provider_settings` (`floor.rs:599`).
   - Verified by `handoff::tests::read_lead_backup_models_cache_reuses_parsed_result_until_fingerprint_changes` (`handoff.rs:1975-2022`).
4. **`S3` (`crates/am-app/src/handoff.rs::antigravity_group_for_model`) — VERIFIED FIXED**
   - Delegates directly to `am_core::limits::agy_group_for_model` (`am-app/src/handoff.rs:190-198`), staying outside `screens/*.rs` while guaranteeing parity across `g1-pro`, `haiku`, `fable`, `o1`, `o3`, and `orchestrator`.
   - Verified by `handoff::tests::antigravity_group_for_model_matches_core_table` (`am-app/src/handoff.rs:475-505`).
5. **`S4` (`screens/popout.rs`, `app/state.rs`, `app.rs`, `app/update/popout.rs`) — VERIFIED FIXED**
   - Both handed-off placeholder (`screens/popout.rs:197`) and composer notice (`screens/popout.rs:297`) map `Message::OpenDetail(id)` -> `Message::PopOpenDetail(id)`.
   - `update_popout` (`app/update/popout.rs:175-199`) resolves `p.floor`, routing to `FloorWinMsg::SelectAgent(id)` + `gain_focus(win)` when `p.floor` lives in a moved window (zero leakage to Main) or activating `p.floor`'s tab and `Screen::Detail(id)` on Main.
   - Verified by `popout_open_detail_on_moved_floor_never_leaks_to_main` (`app/handoff_tests.rs:604-649`).
6. **`S5` (`crates/am-app/src/screens/floor.rs::status_badge`) — VERIFIED FIXED**
   - Both `status_badge_parts` and `status_badge` (`screens/floor.rs:557-595`) check `a.is_handed_off()` before `a.is_sleeping()` and `a.health.label()`, ensuring handed-off agents with `LimitReached` or `NotLoggedIn` render `"↗ handed off"`.
   - Verified by `screens::floor::tests::status_badge_prefers_handed_off_over_limit_reached_and_not_logged_in` (`screens/floor.rs:1654-1684`).
7. **`S6` (`crates/am-engine/src/agent_requests.rs::run_agent_request`) — VERIFIED FIXED**
   - Both `AgentAction::Restart` (`agent_requests.rs:124`) and `AgentAction::Start` (`agent_requests.rs:138`) refuse agents with `rec.handed_off_to.is_some()` and point to user confirmation / `ClearHandedOffAndStart`.
   - Verified by `agent_requests::tests::s6_start_and_restart_requests_refuse_handed_off_worker` (`agent_requests.rs:413-478`).

### Second Review Hygiene Check

- **`cargo fmt --all -- --check`:** Exit `0`.
- **UI boundary:** Zero `am_core`/`am_engine` imports in any M23d-touched `screens/*.rs` (confirmed via workspace scan).
- **`Floor::update_runtime`:** Untouched by M23d (`git diff -- crates/am-engine/src/runtime.rs` contains only prior M23c changes).
- **Environment & read-only compliance:** `%TEMP%\.agentmonitor` verified absent (`False`); zero product or test code modified; zero `target*` folders created; zero commits made.
