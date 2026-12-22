# Milestone 23c Code Review — Agent Sleep & Wake (M23.5)

**Verdict: MERGE-READY** — Zero blocking must-fix findings; 5 minor non-blocking should-fix items (`S1`–`S5`) noted for M23d or a follow-up polish pass.

- **Card:** `AMN-126` (`M23c-R01`)
- **Reviewer:** `m23c-review` (read-only code review)
- **Date:** 2026-12-20
- **Reviewed against:** `app/docs/plan-m23b-d.md` (§1, §3, §6.2, §7.2 `M23c.1a`–`M23c.5e`, §8 OQ1/OQ2 defaults), `app/docs/spike-resume.md` (§2.3, §2.4), `app/docs/review-m23b.md` (`S1`–`S5`), `app/design/sleep-wake-m23c.html`, and `app/docs/architecture.md`.
- **Scope inspected:**
  - `am-core`: `sleep.rs`, `settings.rs`, `appstate.rs`, `errcode.rs`, `eventlog.rs`, `queue.rs`.
  - `am-engine`: `sleep.rs`, `provider.rs`, `provider_screen.rs`, `runtime.rs`, `floor.rs`, `floor/agent_memory.rs`, `engine.rs`, `session.rs`, `stop.rs`, `router.rs`, `queue.rs`, `composer.rs`, `automations.rs`, `webhooks.rs`, `limits.rs`, `limits_tests.rs`, `clear.rs`, `cancel.rs`, `agent_requests.rs`, `fleet.rs`, `protocol.rs`, `meeting.rs`, `chat.rs`, `board.rs`, `tests/sleep_flow.rs`, `tests/floors.rs`.
  - `am-app`: `model.rs`, `bridge.rs`, `composer.rs`, `engine_backend.rs`, `engine_backend/{map,providers}.rs`, `fake/backend.rs`, `fake/sim_more.rs`, `app.rs`, `app/view.rs`, `app/update/{floor,moved_win,popout,tick,composer,settings}.rs`, `screens/{tabs,floor,floor_win,detail,composer,guardrails,fleet,popout}.rs`, `app/sleep_tests.rs`.

---

## Summary

M23c delivers a clean, fail-closed, non-blocking Agent Sleep & Wake implementation across `am-core`, `am-engine`, and `am-app` while resolving `review-m23b.md` items `S1`–`S4` and `S5` item 1:

1. **Core sleep rules, settings & error codes (`am-core`):** `am-core/src/sleep.rs` implements all 10 fail-closed sleep safety guards (`evaluate_sleep_safety` + `SleepBlocker` + `BgWorkState` defaulting to `Unknown`), `DEFAULT_AUTO_SLEEP_MINUTES = 30`, and `is_idle_due`. `FloorSettings::auto_sleep_minutes` (camelCase `autoSleepMinutes`, default `30`, `0` = Off) and `AppState::sleep_background_tabs_on_start` (`sleepBackgroundTabsOnStart`, default `true`) preserve full backward-compatible serde loading with unit tests. All 4 error codes (`sleep.blocked`, `sleep.save`, `sleep.wake_failed`, `sleep.settings_save`) are registered in `errcode.rs`, and `EventKind::{Sleep, Wake}` serialize in kebab-case.
2. **`Stop` hook bg-work parser & Claude resume dialog (`am-engine`):** `provider.rs::parse_stop_bg_work` implements the exact `spike-resume.md` §2.4 contract (`background_tasks` / `session_crons`: either non-empty => `Active`, both present `[]` => `None`, either missing/non-array => `Unknown`). `runtime.rs` resets `bg_work = None` on `SessionStart` (`startup`/`resume`/`clear`) and `reset_queue_for_start`, marks `Unknown` on `Prompt`/`Tool`/`recover_interrupted`, and updates from `Stop`. `provider_screen.rs` (`startup_prompt`, `option_rows`, `startup_cursor`) + `StartupDialogs` (`runtime.rs`) handle Claude's `"Resume from summary"` / `"Resume full session as-is"` dialog and log `EventKind::Wake { "dialog": "resume-full" }` (verified `rt.brief_confirmed = false` & `rt.startup.reset()` on resume in `start_session_now` so the handler runs on resume). `Floor::update_runtime` remains clean with a single delegation `self.sleep_observe_outcome(id, &out)` in `finish_turn_effects`.
3. **Sleep & wake coordinator and engine wiring (`am-engine/src/sleep.rs`):**
   - **Decision 3:** Only `lead` auto-sleeps (`sleep_tick` checks `LEAD_ID` only) using `min(recorded, since_user_input())`, including in the front tab. Permanent workers sleep manually only; temps and meeting assistants are refused (`TempOrAssist`). Resumable sessions resume by explicit per-agent session ID (`supports_session_resume() && saved_session.is_some() && boot.is_none()`, never `-c`); non-resumable `lead` wakes with `protocol::lead_wake_prompt` (`handoff.md` + `memory.md` + `board.md` path + optional workflow file); non-resumable manual sleep emits `SleepEvent::NeedsConfirm` unless `force_non_resumable: true`.
   - **Decision 4 + M24b:** With `sleep_background_tabs_on_start = true`, `Engine::open_inner` keeps background tabs `BackgroundDeferred` (zero spawned CLI processes) while `Floor::tick()` keeps ticking missions/webhooks/outboxes/inboxes. Incoming work selectively wakes only the target agent (`deferred_awake`); `Engine::activate` and M24b `Engine::start_floor` call `f.start_all()`, waking remaining `BackgroundDeferred` agents while skipping persisted `sleeping: true`, `handedOffTo`, `BreakerStop`, and `archived` agents, and `start_floor` preserves `saved.active`.
   - **Wake triggers, Steer, Clear, quiet notes, pauses, anti-loop, Start all:** User Send/Chat/Ask-answer, agent non-`note` messages, missions, HTTP webhooks, temp `done`, and `lead` `"start"` requests wake sleeping targets. `Delivery::Now` (`Steer`) in both `composer_send` and `queue_steer` converts to `Delivery::Idle` with `wake_note` and lifts `PauseKind::Cancelled` (`blocks_steer()` allows `Cancelled`). `ClearAgent` on a sleeping agent sets `pending_clear` and wakes first, entering `ClearStage::Summary` once ready without wiping an unsummarised session. App notes (`Act::Note` / `send_app_note`), `note_wake_after` aging, and 5-minute `limit_check_tick` never wake sleeping agents and deliver once on the next wake. Paused agents never auto-sleep or auto-wake; failed wakes populate `wake_failed`, emit `WakeFailed` + `sleep.wake_failed`, never retry in a loop, and recover on manual `WakeAgent`/`StartAllAgents`; `StartAllAgents` excludes temps, assistants, archived, handed-off, breaker-stopped, and paused agents.
4. **`review-m23b.md` `S1`–`S5` fixes verified:**
   - **`S1`:** `floor/agent_memory.rs::edit_agent` checks `self.stops.has_start_session(id)` instead of `is_stopping(id)` (+ unit test `s1_edit_agent_during_non_restart_stop_does_not_restart`).
   - **`S2`:** `PendingStops::has_finalize_remove(id)` added and enforced in `floor.rs::{remove_agent, RestoreAgent, RestartAgent, StartFreshAgent}` and `merge_after_stop` (+ unit test `s2_restore_and_duplicate_remove_refused_while_finalize_remove_pending`).
   - **`S3`:** `stop.rs::merge_after_stop` preserves `forget_session`, `clear_session_missing`, `apply_lead_defaults`, `clear_breaker_and_budget`, `mark_clear_brief_wait`, and `FinalizeRemove`, and `StartFreshAgent` calls `forget_session` up front (+ unit test `s3_edit_during_start_fresh_preserves_forget_and_clear_session_missing`).
   - **`S4`:** `agent_requests.rs::run_agent_request` `AgentAction::Start` guards `has_finalize_remove` and `is_stopping` and routes sleeping targets through `wake_agent_for_request` (+ unit test `s4_start_request_while_stopping_fails_instead_of_marking_done_and_wakes_sleeping`).
   - **`S5` item 1:** `Provider::ClaudeCode` `"Resume session"` fact updated to `Cap::Yes("--resume <id>")` in both `engine_backend/providers.rs` and `fake/seed.rs` (+ assertions in `providers.rs` and `sleep_tests.rs`).
5. **`am-app` UI, boundaries & M24b multi-window isolation:**
   - Static audit confirmed **zero** `am_core`/`am_engine` imports in all M23c-touched `screens/*.rs`.
   - Every Sleep, Start, StartAll, RetryStart, SleepConfirm, and Composer action in `screens/floor.rs`, `screens/floor_win.rs`, `screens/detail.rs`, and `screens/popout.rs` routes strictly to its owning `FloorId` (verified across `app/update/{floor,moved_win,popout,composer}.rs` and `app/sleep_tests.rs`).
   - `screens/tabs.rs` renders `☽ N` in place of `idle` on background tabs (preserving M24-HF2 `8`/`12` tab title budget and workflow flag removal, M23.6 `● working` pill precedence, and M23b `is_tab_failure` non-failure semantics).
   - Non-resumable `SleepConfirm` modal (`Modal::SleepConfirm` + `MovedModal::SleepConfirm`), Guardrails Sleep panel (presets + `1..480` custom + non-resumable `lead` note + background tabs toggle), and Composer sleeping/failed-wake notices & disabled Cancel (`"Agent is sleeping"`) match `sleep-wake-m23c.html`.
   - All assertions in `am-engine/tests/sleep_flow.rs` (9 tests), `am-engine/tests/floors.rs`, and `am-app/src/app/sleep_tests.rs` (8 tests) are genuine and non-vacuous.

---

## Acceptance Criteria Checklist (`plan-m23b-d.md` §7.2)

| Code | Criterion | Verdict | Notes |
|---|---|---|---|
| **M23c.1a** | Only `lead` auto-sleeps after `auto_sleep_minutes` (default 30m or Off), reset by spawn/turn/delivery/keypress (also front tab); workers manual only; temps/assistants refused | **PASS** | `am-core/src/sleep.rs`, `am-engine/src/sleep.rs::sleep_tick`, `sleep_flow.rs::auto_sleep_applies_to_lead_only_respects_keypress_and_off_setting`, `manual_sleep_persists_survives_restart_refuses_temp_and_confirms_non_resumable`. |
| **M23c.1b** | Non-blocking stop, persists `sleeping`/`sleepAt`, keeps `session-id`/`queue.json`/`inbox/`/`memory.md`/`handoff.md`/cards, survives restart | **PASS** | `sleep_agent` uses `Registry::set_sleeping` + `stop_session_async(id, AfterStop::None)`; verified across restart in `sleep_flow.rs`. |
| **M23c.1c** | Background tabs stay `BackgroundDeferred` at start while ticking; incoming work wakes target only; `activate` & M24b `start_floor` wake `BackgroundDeferred` skipping persisted sleeping/handedOff/BreakerStop/archived & preserving `saved.active` | **PASS** | `engine.rs` (`sleep_background_tabs_on_start`), `floor.rs::start_all`, `floors.rs::background_tabs_stay_asleep_on_restore_and_selective_work_or_activate_or_start_floor_wakes`. |
| **M23c.2a** | All sleep safety guards hold (active, queued/waking, waiting on temp, serving meeting, paused auto, open dialogs) | **PASS** | `am-core/src/sleep.rs::evaluate_sleep_safety` + `am-engine/src/sleep.rs::build_sleep_safety` (verified `meetings.view()` returns `Some` only during active recording/transcription/notes); tested in `sleep.rs` & `sleep_flow.rs`. |
| **M23c.2b** | Claude `Stop` `background_tasks`/`session_crons` blocks sleep; `Unknown` fails closed on auto-sleep | **PASS** | `provider.rs::parse_stop_bg_work` exact §2.4 contract + `runtime.rs` `bg_work` lifecycle + unit & `sleep_flow.rs` tests. |
| **M23c.2c** | Manual sleep on non-resumable provider requires confirmation warning of CLI chat loss (files/queue/inbox kept) | **PASS** | `SleepEvent::NeedsConfirm` -> `Modal::SleepConfirm` / `MovedModal::SleepConfirm` -> `force_non_resumable: true`; tested in `sleep_flow.rs` & `sleep_tests.rs`. |
| **M23c.3a** | Auto-wake on Send/Chat/Ask-answer, agent non-`note` message, mission, webhook, temp `done` | **PASS** | Verified in `composer.rs`, `queue.rs`, `router.rs`, `automations.rs`, `webhooks.rs`, `sleep_flow.rs` (incl. live TCP webhook test). |
| **M23c.3b** | `Steer` on sleeping becomes normal queued (`Delivery::Idle`) wake, lifts `Cancelled`, delivered once | **PASS** | Verified in `composer.rs::composer_send` & `queue.rs::queue_steer` + `sleep_flow.rs` & `sleep_tests.rs`. |
| **M23c.3c** | `Clear` on sleeping agent wakes first, then runs summary-first clear | **PASS** | `clear.rs::clear_agent` sets `pending_clear` + wakes; `sleep.rs::sleep_tick` runs `clear_agent` once `alive && ready`; tested in `sleep_flow.rs`. |
| **M23c.3d** | App notes, `Act::Note`, `note_wake_after`, and 5m `limit_check_tick` do not wake sleeping agents and arrive once on next wake | **PASS** | Verified in `queue.rs::reconcile_inbox`, `limits.rs::limit_check_tick`, `limits_tests.rs`, and `sleep_flow.rs`. |
| **M23c.3e** | Paused agents never auto-sleep/auto-wake; manual Start obeys limit/budget/breaker gates; Cancel disabled while sleeping | **PASS** | Verified in `sleep.rs`, `cancel.rs`, `screens/composer.rs`, `sleep_flow.rs`, `sleep_tests.rs`. |
| **M23c.3f** | Failed wake surfaces reason and never retries in a loop; Claude `"Resume full session as-is"` handled | **PASS** | `wake_failed` sticky guard in `sleep.rs` + `sleep_flow.rs`; `resume-full` matcher in `provider_screen.rs` + `StartupDialogs`. |
| **M23c.3g** | Manual `Start` wakes one; `Start all` wakes sleeping/`BackgroundDeferred` permanents excluding temps/assistants/archived/handed-off/breaker-stopped/paused | **PASS** | `sleep.rs::start_all_sleeping`, `model.rs::start_all_eligible_count`, `sleep_flow.rs`, `sleep_tests.rs`. |
| **M23c.4a** | `fleet.json` reports `"sleeping"` (+ `stopReason`, `sleepAt`); `PROTOCOL.md` documents sleep/wake | **PASS** | `am-engine/src/fleet.rs`, `am-engine/src/protocol.rs` (+ tests in `protocol.rs` & `sleep_flow.rs`). |
| **M23c.4b** | Real-CLI Claude sleep & wake test | **DEFERRED TO TESTER** | Live CLI execution is owned by `m23c-test` (`AMN-125`); code paths (`supports_session_resume`, `--resume <uuid>`, no duplicate brief, `resume-full` dialog) verified clean by inspection. |
| **M23c.5a–e** | UI in Floor, Moved FloorWin, Detail, PopOut, Composer, Tabs, Guardrails matches `sleep-wake-m23c.html`; zero `am_core`/`am_engine` imports in `screens/*`; strict M24b multi-window isolation | **PASS** | Verified across all screens, update handlers, `sleep_tests.rs`, and static import scan. |

---

## Must-Fix Findings (Blocking)

None.

---

## Should-Fix Findings (Non-Blocking)

- **`S1` (`crates/am-app/src/screens/floor.rs::terminal_canvas_ctx`, `crates/am-app/src/screens/popout.rs::window`):** `sleeping_terminal_placeholder` renders a dedicated `wake_failed` recovery card (reason, `▶ Retry start`, optional `Start fresh`, `Providers →`), but its callers gate it on `if a.is_sleeping()`. In the real engine, a failed wake clears `rec.sleeping = false` and marks `deferred_awake`, so `stop_reason` becomes `StartFailed` or `NotLoggedIn` and `a.is_sleeping()` is `false` — leaving the terminal pane showing the generic `"Waiting for the terminal…"` canvas instead of the wake-failed card (the Composer notice and header buttons still display the reason and `▶ Retry start`). Routing `a.is_sleeping() || (a.wake_failed.is_some() && a.is_stopped_permanent())` into the placeholder (with a non-sleeping header when `!a.is_sleeping()`) will activate that card for live wake failures too.
- **`S2` (`crates/am-engine/src/composer.rs::composer_send`, `crates/am-engine/src/queue.rs::queue_steer`):** When a `Steer` targets a sleeping agent whose queue has a steer-blocking pause (`User`, `Limit`, `Budget`, `BreakerStop`, `DeliveryFailed`), `composer_send`/`queue_steer` calls `self.steer_refusal(agent)`, which checks `rt.session.is_none()` before `rt.queue.blocks_steer()`, emitting `"the agent is not started"` instead of `"the queue is paused (<reason>); resume it first"`. Formatting the refusal directly from `rt.queue.strongest_pause()` gives a clearer reason.
- **`S3` (`crates/am-engine/src/agent_requests.rs::run_agent_request` `AgentAction::Start`):** When waking a sleeping worker via `agent-requests/`, `wake_agent_for_request(&id)` returns `false` on synchronous `not_logged_in` or `start_error` failures, but `run_agent_request` only inspects `self.refused_note(&id)` (which checks `self.limits.refused`). Checking the `bool` return (or `self.sleep.wake_failed.get(&id)`) ensures synchronously failed start requests move to `.failed/` rather than `.done/`.
- **`S4` (`crates/am-app/src/screens/tabs.rs::tab_status_summary`):** Background tabs with sleeping agents show the `☽ N` pill on the tab bar, but hovering the tab still shows `"Idle · all N agents idle"` in `tab_status_summary`. Mentioning the sleeping count in the tooltip would keep pill and tooltip consistent.
- **`S5` (`crates/am-app/src/app.rs::activate` / `screens/guardrails.rs::sleep_panel`):** `guard_ui.sleep_custom` and `guard_ui.sleep_custom_draft` live on `App` rather than per `Tab`, so clicking `Custom` on one folder and switching to another folder keeps the custom input visible on the second folder's Guardrails Sleep panel until a preset is selected. Clearing `sleep_custom` / `sleep_custom_draft` on tab switch aligns the panel with the active folder's `auto_sleep_minutes`.

---

## Hygiene & Static Audit

- **`cargo fmt --all -- --check`:** Exit `0` (clean).
- **M24-HF1 console & Explorer hygiene:** Zero new `Command::new` lines introduced in M23c; `%TEMP%\.agentmonitor` verified absent (`False`).
- **Crate & UI boundaries (`architecture.md`):** Zero `am_core`/`am_engine` imports in all M23c-touched `am-app/src/screens/*.rs`; `Floor::update_runtime` untouched; dedicated `am-core/src/sleep.rs` and `am-engine/src/sleep.rs` modules own sleep logic cleanly.
- **Read-only compliance:** Zero product or test files modified; zero `target*` folders created; zero commits made.
