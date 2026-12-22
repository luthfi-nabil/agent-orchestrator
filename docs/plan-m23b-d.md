# Milestones M23b, M23c & M23d: Groundwork, Agent Sleep & Wake, and Job Handoff

Card `AMN-109`. Written 2026-12-20 by the Planner (`m23bd-plan`).
Scope: `am-core`, `am-engine`, `am-app` (+ `PROTOCOL.md`; no `web-app` parity unless asked).
Baseline codebase: **v0.2.0** (includes M23a + `AMN-67`/`68`/`69`, M24a + M24-HF1/HF2 workflow files & `savedconfig.md`, and M24b moved floor windows with `Engine::start_floor`).
Evidence base: `app/docs/review-m23-scope.md` (G1–G16), `.agentmonitor/board.md` (`## M23` + 2026-12-19 User Decisions 1–6), `app/docs/architecture.md`, `app/docs/plan-m23a.md`, and direct v0.2.0 source inspection.
Claims not yet proven on a live CLI or running app are marked **[U]** (unverified).

**Review gate & shippable split:** This document plans **three independent, shippable milestones** executed strictly in sequence (`M23b -> M23c -> M23d`), each with its own **Tester PASS**, **Reviewer MERGE-READY**, and **Windows Vulkan Whisper installer (`app/scripts/package.ps1`)**:
1. **M23b — Groundwork for Sleep & Handoff:** Non-blocking ordinary agent stop (`am-engine/src/stop.rs`), unified persisted/runtime "not started on purpose" model (`am-core/src/lifecycle.rs`), and the real-CLI resume-by-session-id spike (`M23b-S01`). *(Backend-heavy; minimal UI status plumbing; no Designer mockups required for M23b.)*
2. **M23c — Agent Sleep & Wake (M23.5):** Manual worker sleep, automatic orchestrator (`lead`) idle sleep (Decision 3), background tabs asleep at app start (Decision 4, coordinated with M24b `Engine::start_floor`), fail-closed sleep safety guards, full wake triggers & non-waking app notes, `fleet.json` / `PROTOCOL.md`, and UI. *(Requires Designer mockup `sleep-wake-m23c.html` + user review gate before UI code.)*
3. **M23d — Job Handoff (M23.1 & M23.2):** Orchestrator (`lead`) switch & continue keeping id `lead` (Decision 1), Guardrails One-click vs Automatic fallback reading `AGENTS.md` (Decision 2), crash-safe journaled worker/temp handoff stopping & marking source `handedOffTo` (Decision 6), `"action": "handoff"` in `agent-requests/`, banners (new option appended LAST), and handoff dialog. *(Requires Designer mockup `handoff-m23d.html` + user review gate before UI code.)*

---

## 1. Architecture & Module Placement Rules

Every milestone strictly obeys `app/docs/architecture.md`:
- **Strict crate dependency direction:** `am-core` (pure data, file formats, parsers, rules; zero processes/threads/UI) <- `am-engine` (polling engine thread, PTY orchestration, async helper threads) <- `am-app` (Iced UI).
- **Strict UI screen boundary:** `am-app/src/screens/*.rs` import **ZERO** `am_core` or `am_engine` types — only `crate::model`, `crate::app`, `crate::theme`, `crate::ui`, and dedicated UI state modules (`crate::handoff`, `crate::moved_win`, etc.).
- **No bloat in oversized files:** Do NOT add logic to `Floor::update_runtime` (`runtime.rs`), `floor.rs`, `app.rs`, `engine_backend.rs`, or `fake.rs`. Put every new engine feature in its own module with its own state struct held by `Floor`, wired with 1-line delegation calls in `Floor::handle` / `Floor::tick`.

| Layer | New Dedicated Modules | Existing Modules (Targeted Wiring Only) |
|---|---|---|
| `am-core` | `lifecycle.rs` (M23b: `StopReason`, `should_auto_start`, `derive_stop_reason`)<br>`sleep.rs` (M23c: `SleepPolicy`, `SleepBlocker`, `BgWorkState`, pure idle/guard rules)<br>`handoff.rs` (M23d: `LeadLimitFallback`, `HandoffJournal`, `JournalStage`, `BackupModelSpec`, `parse_lead_backup_models`, `build_continuation_brief`) | `registry.rs` (`sleeping`, `sleep_at`, `handed_off_to`, `handed_off_at`, `handed_off_from` with `#[serde(default)]`)<br>`settings.rs` (`auto_sleep_minutes`, `lead_limit_fallback`)<br>`appstate.rs` (`sleep_background_tabs_on_start`)<br>`layout.rs` (`handoff_journal()`, `handoff_brief()`)<br>`fleet.rs` (`state` values + `stop_reason`, `sleep_at`, `handed_off_to`)<br>`agentreq.rs` (`AgentAction::Handoff` + fields)<br>`eventlog.rs` (`EventKind::{Sleep, Wake, Handoff}`)<br>`errcode.rs` (`sleep.*`, `handoff.*`, `stop.*` codes) |
| `am-engine` | `stop.rs` (M23b: `PendingStops`, `AfterStop`, non-blocking ordinary stop)<br>`sleep.rs` (M23c: `SleepState`, idle tracker, safety guard evaluation, wake coordinator)<br>`handoff.rs` (M23d: `Handoffs`, lead switch, auto-fallback, journaled worker handoff, recovery)<br>`handoff_brief.rs` (M23d: file reader assembling app-built continuation briefs) | `session.rs` (use `stop_session_async`, expose `session_resumable`, wake hook)<br>`floor.rs` (hold `stops`, `sleep`, `handoffs`; split `started` -> `sessions_booted`; `tick()` always runs; 1-line handle arms)<br>`engine.rs` (background tab startup policy, `Cmd::StartFloor` / `Cmd::Activate` coordination)<br>`provider.rs` (`supports_session_resume()`, parse `Stop` `background_tasks`/`session_crons`)<br>`runtime.rs` (forward `Stop` bg-work payload to `SleepState`; handle resume dialog if found in `M23b-S01`)<br>`limits.rs` (respect `should_auto_start`, skip `limit_check_tick` when `lead` asleep, trigger auto-fallback)<br>`guard.rs` (append `"Continue on another model…"` LAST on banners; expose fallback status)<br>`clear.rs` (wake sleeping agent before clear)<br>`composer.rs` (sleeping Steer -> normal queued wake)<br>`queue.rs` (skip `note_wake_after` on sleeping agents; dirty/stopping guards)<br>`router.rs` / `automations.rs` / `webhooks.rs` (wake triggers on real work; app-note non-wake)<br>`agent_requests.rs` (`start` wakes sleeping; `handoff` for workers only)<br>`recovery.rs` (Rule 11: finish/rollback `handoff-journal.json` before `sweep_orphan_copies`)<br>`fleet.rs`, `protocol.rs`, `api.rs`, `activity.rs` |
| `am-app` | `handoff.rs` (M23d UI modal & preview state)<br>`screens/handoff.rs` (M23d Handoff & Lead Switch modals — zero `am_core`/`am_engine` imports)<br>`app/update/handoff.rs` (M23d update handlers)<br>`fake_handoff.rs` (M23d demo simulation) | `model.rs`, `model/guard.rs`, `engine_backend/map.rs`, `guard_map.rs`, `fake/backend.rs`<br>`screens/{floor.rs, floor_win.rs, detail.rs, composer.rs, guardrails.rs, guard_m5.rs, tabs.rs, popout.rs, fleet.rs}`<br>`app/state.rs`, `app/update/{mod.rs, composer.rs, guard.rs, moved_win.rs}` |

---

## 2. Part 1 — M23b: Groundwork for Sleep & Handoff

### 2.1 Live Codebase Audit: What `AMN-68` Already Shipped vs What Remains

Verified in v0.2.0 source:
- **`AMN-68` (`am-engine/src/teardown.rs`, `session.rs:587`)** already implemented non-blocking **temp** teardown via `stop_session_for_teardown` (`stop_session_inner(id, true)` spawns a short-lived thread for `PtySession::kill()` and returns `(Option<Arc<PtySession>>, Option<Receiver<()>>)` polled across `Floor::tick()`).
- **What STILL blocks the engine thread today (`G11`):**
  - `Floor::stop_session(&mut self, id: &str)` (`am-engine/src/session.rs:582`) calls `stop_session_inner(id, false)`, which calls synchronous `PtySession::kill()` (`am-term/src/session.rs:407`: up to **5 s** direct child wait + **2 s** Job Object straggler wait = **up to 7 s per agent** on the single engine thread).
  - Synchronous callers today: `ArchiveAgent`, `RestartAgent`, `StartFreshAgent`, `RemoveAgent`, `edit_agent` (provider/model/cwd change), `clear.rs` restart-clear, `breaker.rs` (`BreakerLevel::Stop`), `poll_brief_tests`, `Floor::close`.
  - Without fixing this, sleeping multiple agents, switching `lead`, or stopping a handoff source would stall **every open folder** on the single engine thread.

### 2.2 Non-Blocking Ordinary Agent Stop (`am-engine/src/stop.rs`)

Add `am-engine/src/stop.rs` owning `pub(crate) struct PendingStops` held by `Floor`:

```rust
pub(crate) enum AfterStop {
    None,
    /// Restart / edit-restart / StartFresh / Clear-restart after the old process tree exits.
    StartSession {
        boot: Option<String>,
        forget_session: bool,
        apply_lead_defaults: bool,
        clear_breaker_and_budget: bool,
        clear_session_missing: bool,
        mark_clear_brief_wait: bool,
        spawn_log_event: Option<&'static str>,
    },
    /// Finish archiving or removing an agent once its process has exited (avoids Windows dir lock).
    FinalizeRemove,
    /// M23d hook: resume a pending handoff once the source agent's process has exited.
    ResumeHandoff { handoff_id: String },
}
```

- **`Floor::stop_session_async(&mut self, id: &str, after: AfterStop)`:**
  - Calls `self.stop_session_inner(id, true)` (reusing the proven `AMN-68` async killer thread; immediately removes terminal handle, closes open activity turn, logs `EventKind::Exit`, cancels pending login/cancel state).
  - If the process had already exited (`kill_done.is_none()`), executes `after` immediately with zero extra tick latency.
  - Otherwise stores a `StopJob { id, session, kill_done, deadline: Instant::now() + self.cfg.stop_exit_timeout, after }` in `self.stops`. If a `StopJob` already exists for `id`, replaces its `after` (keeping the existing kill handle and deadline) so rapid commands never spawn duplicate killers or race.
  - Add `pub stop_exit_timeout: Duration` to `EngineConfig` (default `5 s`; shortened in tests).
- **`Floor::stop_tick(&mut self)`:** Called every `Floor::tick()` right after `self.teardown_tick()`. Polls `kill_done.try_recv()` and `session.is_exited() && job_process_count().is_none_or(|c| c == 0)` (or timeout). On completion, removes the job and runs `execute_after_stop(id, after)`.
- **Guards while `self.stops.is_stopping(id)`:**
  - `start_session`, `can_deliver`, `clear_agent`, `cancel_turn` refuse or defer while `is_stopping(id)` so a new PTY never launches into the same folder while the old process tree is still exiting.
  - `AgentView.stopping: bool` (`#[serde(default)]`) lets the UI show `"stopping…"` cleanly.
- **`Floor::drain_stops_on_close(&mut self)`:** Called on `Floor::close()` (alongside `drain_teardowns_on_close()`) with a bounded wait so app shutdown still terminates every child tree cleanly without leaving orphans.
- **Keep `AMN-68` & `AMN-69` clean:** Temps continue using `teardown_start` (`Teardowns`), never `PendingStops`. After M23b lands, re-run `AMN-69` (`assist_flow`, `assist_updates_flow`) and `AMN-68` (`teardown::tests`, `engine_flow`) suites per `review-m23-scope.md` §5.

### 2.3 Unified Persisted & Runtime Model for "Not Started On Purpose" (`am-core/src/lifecycle.rs`)

**Confirmed v0.2.0 gaps fixed here:**
- `Floor::view()` (`floor.rs:431`) maps every `!running` non-archived agent to `AgentState::Idle` (indistinguishable from a running idle agent!).
- `fleet.rs:64` maps every `!running` non-archived agent to `"stopped"`.
- `Floor::start_all()` (`floor.rs:270`) starts every `!a.archived` agent — ignoring breaker-stopped, sleeping, or handed-off agents.
- `Floor::tick()` (`floor.rs:1099`) begins with `if !self.started { return; }` — blocking ticks on background floors whose sessions have not started yet (`G12`).

**Design:**
1. **Persisted fields on `AgentRecord` (`am-core/src/registry.rs`):** All `#[serde(default, skip_serializing_if = ...)]` so existing `registry.json` files load untouched:
   - `pub sleeping: bool` (`false` default)
   - `pub sleep_at: Option<String>` (ISO timestamp)
   - `pub handed_off_to: Option<String>` (`"handedOffTo"`)
   - `pub handed_off_at: Option<String>` (`"handedOffAt"`)
   - `pub handed_off_from: Option<String>` (`"handedOffFrom"`)
   - Add `Registry` helpers `set_sleeping(&mut self, layout, id, sleeping, at)` and `set_handed_off(&mut self, layout, id, to: Option<String>, at: Option<String>)`, writing atomically.
2. **Single truth enum & predicates in `am-core/src/lifecycle.rs`:**
   ```rust
   #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
   #[serde(rename_all = "kebab-case")]
   pub enum StopReason {
       Sleeping,
       HandedOff,
       BreakerStop,
       LimitRefused,
       NotLoggedIn,
       StartFailed,
       BackgroundDeferred,
       Exited,
   }
   ```
   - `StopReason::is_intentional(self) -> bool`: true for `Sleeping | HandedOff | BreakerStop | LimitRefused | BackgroundDeferred`.
   - `StopReason::is_failure(self) -> bool`: true for `NotLoggedIn | StartFailed` (used by tab notification badge so sleeping/handed-off/background-deferred are NEVER counted as failures, `G15`).
   - `pub fn should_auto_start(rec: &AgentRecord, has_breaker_stop: bool) -> bool`:
     `!rec.archived && !rec.sleeping && rec.handed_off_to.is_none() && !has_breaker_stop`
   - `pub fn derive_stop_reason(rec: &AgentRecord, running: bool, sessions_booted: bool, has_breaker_stop: bool, limit_refused: bool, not_logged_in: bool, has_start_error: bool) -> Option<StopReason>`:
     Returns `None` when `rec.archived || running`. Otherwise deterministic priority:
     `HandedOff` > `Sleeping` > `BreakerStop` > `LimitRefused` > `NotLoggedIn` > `StartFailed` > `(!sessions_booted => BackgroundDeferred)` > `Exited`.
3. **Always-ticking floors (`Floor::sessions_booted`):**
   - Rename `Floor::started` -> `Floor::sessions_booted: bool`.
   - **Remove** `if !self.started { return; }` from `Floor::tick()` (`floor.rs:1099`)! Every open floor (foreground or background) now ticks continuously so its missions, webhooks, outboxes, inboxes, limit pollers, and teardowns always run (`G12`).
   - `Floor::start_all()` checks `if self.sessions_booted { return; }`, sets `self.sessions_booted = true`, and starts ONLY agents where `should_auto_start(rec, has_breaker_stop)` is true.
   - `limits::retry_refused_starts()` (`limits.rs:331`) also checks `should_auto_start` so a limit reset never auto-starts a sleeping, handed-off, or breaker-stopped agent.
   - `Engine::start_floor` (M24b) and `Engine::activate` both invoke `f.start_all()`, which automatically honors `should_auto_start`.
4. **Shared view & `fleet.json` fields:**
   - `AgentView` (`api.rs`): add `#[serde(default)] pub stopping: bool`, `#[serde(default)] pub stop_reason: Option<StopReason>`.
   - `FleetAgent` (`am-core/src/fleet.rs`):
     - `state` becomes `"archived" | "handed-off" | "sleeping" | "stopped" | "paused" | "active" | "idle"` (`Sleeping` and `BackgroundDeferred` map to `"sleeping"`; `HandedOff` maps to `"handed-off"`; `BreakerStop`/`LimitRefused`/`Exited` map to `"stopped"` unless paused).
     - Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub stop_reason: Option<StopReason>`, `sleep_at: Option<String>`, `handed_off_to: Option<String>`.
   - `am-app` (`model.rs`, `engine_backend/map.rs`, `screens/tabs.rs`, `screens/floor.rs`): mirror `StopReason` & `stopping` in `model.rs` (zero `am_core` imports in `screens/*`), keep tab `failed` count ignoring intentional stop reasons.

### 2.4 Spike `M23b-S01`: Real-CLI Resume-by-Session-ID & Claude `Stop` Hook Audit

**Hard safety rule (`G1`):** Never use "continue last session" (`-c`, `--continue`, `-r latest`, `resume --last`). Multiple agents share one project folder; "continue last" risks cross-agent conversation bleed. Only explicit resume-by-session-id is acceptable.

**Spike procedure (isolated scratch folders, write results to `app/docs/spike-resume.md` and summary table to `app/docs/research-subscriptions.md`):**
1. **Claude Code (`claude --resume <uuid>`):**
   - Two agents in the **same** scratch folder, each with distinct secret codeword (`CODE_A`, `CODE_B`), stopped and resumed by their own UUID -> prove zero cross-agent bleed.
   - Measure resume after **~2 min**, **30+ min** idle, and **2–4+ hours** with a **large conversation** (~60k–120k context tokens, `G13`):
     - Record `statusline` / `SessionStart` / `Stop` telemetry: wall time to ready, `cache_creation_input_tokens` vs `cache_read_input_tokens` (prompt cache expiration cost).
     - Observe whether Claude displays the `"Resume from summary / Resume full session as-is"` prompt (`G13`). If observed, capture exact screen rows, trigger threshold, and keystroke to select full resume.
   - **Claude `Stop` hook audit (`G2`):** Start a background shell task (and a session cron if supported) inside a Claude turn, capture the raw `Stop` hook JSON line in `.telemetry/events.jsonl`, and document the exact JSON field names and types for `background_tasks` and `session_crons` so M23c parses them accurately with fail-closed fallback.
2. **Antigravity (`agy`):** Check `agy --help` for `--conversation <id>` (or equivalent), check how conversation IDs are emitted/stored (log/CLI output/SQLite/files), test resuming two agents in one scratch folder by explicit ID.
3. **OpenCode / OpenCode Go (`opencode`):** Test `--session <id>` (create-or-resume) with two agents in one scratch folder; verify isolation and session persistence across restarts.
4. **Codex (`codex`), Gemini CLI (`gemini`), Cursor (`cursor-agent`):** Check installed status, `--help` resume-by-id flags, and run the two-agent same-folder test for every installed & logged-in CLI; mark uninstalled/blocked CLIs `[U]`.
5. **Engine capability flag:** Add `fn supports_session_resume(&self) -> bool` on `Provider` trait (`am-engine/src/provider.rs`) and `pub resume_by_id: bool` on `Capabilities` / `ProviderInfo`. Set `true` ONLY for providers passing `M23b-S01` (at minimum `claude`; others stay `false` until verified). For any non-Claude provider that passes `M23b-S01` with explicit session-id launch args, document the exact launch/capture contract for M23c.

---

## 3. Part 2 — M23c: Agent Sleep & Wake (M23.5)

### 3.1 User Decisions Incorporated (2026-12-19)

- **Decision 3 (Manual workers; automatic orchestrator only):**
  - Permanent workers are put to sleep **by hand only** (never auto-slept by idle timer).
  - **Only the orchestrator (`lead`)** sleeps automatically after the idle timer (default **30 minutes**, configurable in Guardrails or `Off`), **whatever its provider/model**.
  - *Resume vs non-resumable `lead`:* When `lead` runs on a provider with verified `supports_session_resume()` (Claude, plus any provider passing `M23b-S01`), wake resumes its saved session ID intact. When `lead` runs on a provider without verified resume-by-id, waking `lead` starts a fresh CLI session with a compact wake brief built from `handoff.md` + `memory.md` (and `board.md` path) so it picks up cleanly without losing floor context. *(Confirm exact cut-off text from 2026-12-19 in OQ1 at the user review gate.)*
  - Manual sleep on a non-resumable worker shows a confirmation dialog warning that the current CLI conversation will be lost (while memory, handoff, queue, inbox, and cards are kept).
- **Decision 4 (Background tabs asleep at app start + M24b `Engine::start_floor` coordination):**
  - Add `sleep_background_tabs_on_start: bool` (default `true`) to `AppState` (`app.json`, `"sleepBackgroundTabsOnStart"`) and `EngineConfig`.
  - On `Engine::restore_tabs()`, only the active tab runs `Cmd::Activate` -> `f.start_all()`. Background tabs open with `sessions_booted = false` and are **NOT** pushed onto an automatic background-boot queue in `Engine::start_with`.
  - Background tabs remain **live and ticking** (`Floor::tick()` always runs, §2.3) so their missions, webhooks, outboxes, inboxes, and limits continue functioning while their agents show `StopReason::BackgroundDeferred` (`state: "sleeping"` in `fleet.json`, `☽ sleeping` in UI, zero CLI processes).
  - **Coordination with M24b `Engine::start_floor` and tab activation:**
    - When a message, mission, webhook, or temp `done` arrives for an agent in a background tab, `SleepState` wakes **only that target agent** (other agents in that background tab remain `BackgroundDeferred` / asleep).
    - When the user switches to a background tab (`Engine::activate`) OR moves a background tab to its own window (`Engine::start_floor`, M24b), `f.start_all()` runs for that floor: it wakes `BackgroundDeferred` agents while still skipping persisted `sleeping: true`, `handedOffTo`, `BreakerStop`, and `archived` agents (`should_auto_start`), and leaves `saved.active` untouched on `start_floor` (preserving M24b `floors.rs` guarantees). *(See OQ2 for confirmation vs keeping agents asleep on tab switch until Start/message.)*
    - Floor UI is immediately ready (`tab.ready = true` on initial `FloorView` from `Floor::open`), never stuck on `"Starting…"`.

### 3.2 Fail-Closed Sleep Safety Guards (`am-core/src/sleep.rs`, `am-engine/src/sleep.rs`)

Add pure rules in `am-core/src/sleep.rs` (`SleepConfig`, `BgWorkState`, `SleepBlocker`, `evaluate_sleep_safety`) and stateful engine coordinator in `am-engine/src/sleep.rs` (`struct SleepState` held by `Floor`):

| # | Guard Condition | Auto-Sleep (`lead`) | Manual Sleep | Details |
|---|---|---|---|---|
| 1 | Temp or meeting assistant (`rec.is_temp \|\| rec.is_assist()`) | Blocked | **Refused** | Temps and meeting assistants **never** sleep. |
| 2 | Archived, handed off, already sleeping, stopping, or tearing down | Blocked | Refused / No-op | Unified with `lifecycle.rs`. |
| 3 | Agent active / in a turn (`Active`, `in_flight`, `clear_flow`, `cancels.is_pending`) | Blocked | **Refused** | Never kill an active turn. |
| 4 | Queued or waking work (`Queued`/`Delivering` items or `WakePending` inbox) | Blocked | **Refused** | Must finish pending work first (pure `Batched` app status notes do not block). |
| 5 | Waiting on a running temp (any active non-tearing-down temp with `parent == Some(id)`, or `parent == None` for `lead`) | Blocked | **Refused** | Prevents sleeping while waiting on a spawned temp's report. |
| 6 | Serving a meeting (`meetings.is_active_for(id)` or active recording/notes on floor for `lead`) | Blocked | **Refused** | Never disrupt recording/notes/assist. |
| 7 | Background tasks or session crons (`G2`): last Claude `Stop` event lists non-empty `background_tasks` or `session_crons` | Blocked | **Refused** | Extend `Telemetry::Stop { bg_work: BgWorkState }` in `provider.rs` using exact fields verified in `M23b-S01`. |
| 8 | Permission prompt, question dialog, startup dialog, or modal dialog on screen (`!rt.open_questions.is_empty()`, `at_permission_prompt`, `at_question_dialog`, `is_modal_dialog`, `startup.waiting()`) | Blocked | **Refused** | Prevents losing an unanswered prompt/dialog (`G2`, `AMN-82`). |
| 9 | Paused agent (`rt.queue.is_paused()` — `Limit`, `Budget`, `BreakerStop`, `User`, `DeliveryFailed`, `Cancelled`) | Blocked | Allowed (keeps pauses) | Paused agents never auto-sleep or auto-wake (`review-m23-scope.md` §5). |
| 10 | Unknown safety state (`!rt.ready`, unreadable screen, unverified/malformed `Stop` bg-work field on a hook provider) | **Blocked (fail-closed)** | Allowed with warning | "If unknown, do not sleep it" (`G2`). Note: for non-hook `lead` providers, screen must show `ScreenState::Ready` (not `Busy`/dialog/unknown) before auto-sleeping. |

**Idle Timer Rules (`G12`):**
- Setting in `FloorSettings`: `pub auto_sleep_minutes: u32` (default `30`, `0` = Off; `#[serde(default = "default_auto_sleep_minutes")]`).
- `SleepState` records `last_activity: HashMap<String, Instant>`, refreshed on whichever is latest:
  1. Session spawn (`start_session_now`),
  2. Turn end (`TurnEdge::End` in `finish_turn_effects`),
  3. Prompt/message delivery (`prove` / `send_enter`),
  4. User terminal key press (`session.since_user_input()`),
  5. Manual wake / Start.
- Timer runs for `lead` **also when its tab is the front tab**.
- When `auto_sleep_minutes > 0`, `lead` is alive, `elapsed >= auto_sleep_minutes`, and `evaluate_sleep_safety` returns `Ok(())`: execute sleep (`by: "auto"`).

### 3.3 Sleep & Wake Lifecycle, Triggers, and Anti-Loop Guarantees

**Putting an agent to sleep (`Floor::sleep_agent(id, by, force_non_resumable)`):**
1. Run `evaluate_sleep_safety`. If blocked: for `auto`, silently skip; for `user`, emit `SleepEvent::Refused { agent, reason }` + `fault("sleep.blocked", ...)`.
2. If `by == "user"` and `!provider.supports_session_resume()` and `!force_non_resumable`: emit `SleepEvent::NeedsConfirm { agent, provider }` (UI shows conversation-loss confirmation and re-sends with `force_non_resumable: true`).
3. Persist `rec.sleeping = true`, `rec.sleep_at = Some(now_iso())` in `registry.json` (`Registry::set_sleeping`).
4. Call `self.stop_session_async(id, AfterStop::None)` (non-blocking, keeps `session-id`, `queue.json`, `inbox/`, `memory.md`, `handoff.md`, cards).
5. Clear any `wake_failed` state for `id`, log `EventKind::Sleep { "by": by, "provider": rec.provider, "resumable": provider.supports_session_resume() }`, emit `FloorView` + `fleet.json`.

**Wake Triggers (`Floor::try_wake_for_work(id, trigger)` — `G10`, `G12`):**

| Trigger | Wakes sleeping / `BackgroundDeferred` agent? | Exact behavior |
|---|---|---|
| User Composer **Send** | **Yes** | Queues item, lifts `PauseKind::Cancelled` if present (M23a), clears `sleeping = false`, calls `start_session`. |
| User Composer **Steer** | **Yes** | **Converts `Delivery::Now` -> `Delivery::Idle`** (no `steer_refusal` for sleeping!), queues item, lifts `PauseKind::Cancelled` if present, clears `sleeping = false`, starts session, emits `ComposerEvent::Queued` with sleeping-wake note. |
| User Chat post / Ask-me answer | **Yes** | Delivers inbox message -> wakes target. |
| Agent message (`act != Note`) | **Yes** | Delivered to `inbox/` -> `reconcile_inbox` queues `Messages` item -> wakes target. |
| Temp `act: "done"` report | **Yes** | Explicitly wakes sleeping parent / `lead` (`G10`). |
| Scheduled Mission (`mission_agent_item`) | **Yes** | Queues `QueueSource::Automation` item -> wakes target. |
| Inbound Webhook (`deliver_webhook_call`) | **Yes** | Queues `QueueSource::Automation` item -> wakes target. |
| **Clear (`ClearAgent`)** | **Yes (wakes first)** | If agent is sleeping (`rec.sleeping` or `BackgroundDeferred`), sets `sleep.pending_clear.insert(id)`, wakes agent first; once `rt.ready`, triggers normal summary-first `clear_agent(id)` (`G12`). If wake fails, emits `ClearStage::Done` with reason. |
| Manual **Start** (`WakeAgent(id)`) | **Yes** | Clears `sleeping = false` and `wake_failed`; starts session (does not lift `Limit`/`Budget`/`BreakerStop` pauses — respects existing guardrails). |
| Manual **Start all** (`StartAllAgents`) | **Yes (permanent only)** | Wakes every sleeping / `BackgroundDeferred` permanent agent in the folder (**excludes temps, archived, handed-off, breaker-stopped, and paused agents**). |
| `lead` agent-request `"start"` | **Yes (workers only)** | Clears `sleeping = false` on worker and starts it. |
| **App status notes** (`send_app_note`, `Act::Note`, workflow re-read note, 30m `note_wake_after` aging, 5m `limit_check_tick` when `lead` asleep) | **NO** | Stored in `inbox/` (`Batched`), wait silently until the agent wakes on real work; `reconcile_inbox` skips `note_wake_after` while sleeping; `limit_check_tick` skips while `lead` is sleeping (`G10`). Delivered **exactly once** on next wake. |

**Wake Blockers, Exactly-Once Delivery & Anti-Loop Guarantees:**
- **Paused agents never auto-wake:** If `rt.queue.is_paused()` (`Limit`, `Budget`, `BreakerStop`, `User`, `DeliveryFailed`, `Cancelled` except user Send/Steer lifting `Cancelled`), automatic triggers leave the item safely queued in `queue.json` and do **NOT** start the CLI process.
- **Exactly-once delivery:** Waking starts the CLI (`resume == true` when `supports_session_resume()` & `session-id` exists, so no duplicate start brief is typed; if non-resumable `lead`, boot prompt carries the compact `handoff.md`/`memory.md` wake brief). The queued item stays `ItemState::Queued` until `rt.ready`, then `try_deliver` types it **once** with standard submit-proof.
- **No retry loop on failed wake:** `SleepState` stores `wake_failed: HashMap<String, String>`. If a wake fails (`start_error`, `not_logged_in`, `LimitRefused`, immediate crash before `ready`), `wake_failed` is populated, `EventKind::Wake { "outcome": "failed", "reason": ... }` is logged, `ComposerEvent::WakeFailed` / `AgentView.start_error` shows the reason, and subsequent ticks/messages do **NOT** auto-retry waking that agent until the user clicks Start/Restart/Start fresh or sends a new explicit user prompt after fixing the issue. (For `LimitRefused`, `retry_refused_starts` still handles normal limit reset once the window clears!)
- **Claude `"Resume from summary"` dialog (`G13`):** If `M23b-S01` finds that Claude emits this prompt on resume, add a screen matcher in `provider_screen.rs` + `StartupDialogs` (`runtime.rs`) to answer `"Resume full session as-is"` automatically and log `EventKind::Wake { "dialog": "resume-full" }`.
- **Cancel disabled while sleeping:** `CancelTurn` already requires `rt.alive() && rt.state == AgentState::Active`; UI shows Cancel disabled with tooltip `"Agent is sleeping"`.

### 3.4 `fleet.json`, `PROTOCOL.md`, and UI Updates (M23c)

- **`fleet.json` (`am-core/src/fleet.rs`, `am-engine/src/fleet.rs`):** `state` includes `"sleeping"` (for both `StopReason::Sleeping` and `BackgroundDeferred`); adds optional `stopReason` and `sleepAt`.
- **`PROTOCOL.md` (`am-engine/src/protocol.rs`):** Update `## Floor status: fleet.json` (`state` list adds `sleeping`) and `## Agent requests` (note that `start` wakes a sleeping worker, and non-`note` messages wake sleeping agents automatically).
- **UI (`am-app`, matching `app/design/sleep-wake-m23c.html`):**
  - **Floor (`screens/floor.rs`) & Moved Floor Window (`screens/floor_win.rs`):**
    - Sleeping badge (`☽ sleeping`, muted slate-blue token, never error/red) with sub-label (`asleep 12m` or `background tab`).
    - Per-row `☽ Sleep` (for awake permanent agents) or `▶ Start` (for sleeping/stopped permanent agents; hidden on temps).
    - Header `▶ Start all` button shown when >= 1 permanent agent in the folder is sleeping or `BackgroundDeferred` (excludes temps).
    - Terminal placeholder when sleeping: `"<Name> is sleeping. Send a message or click Start to wake it."` + primary `▶ Start` button (and `Start fresh` secondary if `session_missing`).
  - **Detail (`screens/detail.rs`):** Header adds `☽ Sleep` (when awake permanent) / `▶ Start` (when sleeping/stopped). Non-resumable sleep opens confirmation modal explaining CLI conversation loss vs preserved files.
  - **Composer (`screens/composer.rs`, incl. Floor, Floor Win, Detail, Pop-out):**
    - Sleeping notice bar under box: `"Sleeping — sending wakes this agent automatically. Steer sends as a normal queued prompt."`
    - `Send` and `Steer` remain enabled (Steer tooltip notes `"Wakes sleeping agent as a normal queued prompt"`). `Cancel` disabled (`"Agent is sleeping"`).
    - Failed-wake notice displays reason with `▶ Retry start` button (manual only, no loop).
  - **Guardrails (`screens/guardrails.rs`):** New **Sleep** panel with `Orchestrator auto-sleep` (`Off` / `15m` / `30m` [default] / `60m` / custom minutes) and `Keep background tabs asleep at app start` toggle (default `On`, Decision 4).

---

## 4. Part 3 — M23d: Job Handoff (M23.1 & M23.2)

### 4.1 Orchestrator (`lead`) Switch & Continue (Decisions 1 & 2, G5, G6, G7)

1. **Identity preserved (Decision 1, G6):** The orchestrator **always** keeps id `lead`. Its folder (`agents/lead/`), `memory.md`, `handoff.md`, `queue.json`, `inbox/`, `tasks.json` cards, running temps, and floor rights (`board.md`, `agent-requests/`, `spawn-requests/`, `connections/`) stay intact. Only `provider` and `model` change (and the CLI conversation starts fresh).
2. **Engine command (`EngineCommand::HandoffLead`):**
   ```rust
   EngineCommand::HandoffLead {
       provider: String,
       model: String,
       note: String,
       summarize: bool,
   }
   ```
3. **Exact execution sequence (`am-engine/src/handoff.rs`):**
   - Validate `(provider, model)` with `am_core::models::validate_model`. Refuse (`handoff.invalid_target`) if unknown or identical `(provider, model)` when already healthy and running.
   - **Pre-check new provider's limit (`G7`):** Evaluate `start_blocked_by_limit` for a candidate record with the new `(provider, model)`. If the new target is already at/over its usage limit, refuse (`handoff.target_limited`) and leave current `lead` untouched!
   - **Optional bounded-timeout summary (`G5`):** Only when `summarize == true` AND `lead` is alive, not sleeping, and `!rt.queue.is_paused()`. Queue a summary prompt (`QueueSource::App`) and record `summary_deadline = Instant::now() + self.cfg.handoff_summary_timeout` (default `45 s`, **started immediately at enqueue so the timeout includes queue wait**, `G5`). If `lead` is paused (`Limit`, `BreakerStop`, `Budget`), sleeping, or stopped, **skip summary immediately**.
   - **Non-blocking stop:** If `lead` is alive, call `self.stop_session_async(LEAD_ID, AfterStop::ResumeHandoff { handoff_id })`. Otherwise proceed immediately.
   - **Update record & clear session:** Update `lead`'s `provider` and `model` in `registry.json`, set `sleeping = false`, clear `lead_defaults_pending = false`, call `self.forget_session(LEAD_ID)`.
   - **Pause & refusal cleanup (`G7`):**
     - Remove `PauseKind::Limit`
     - Remove `PauseKind::BreakerStop` and call `self.reset_breaker(LEAD_ID)`
     - Remove `LEAD_ID` from `self.limits.refused`
     - **Keep** `PauseKind::User` and `PauseKind::Budget` untouched!
     - Re-run `self.enforce_limits()` so the new provider's limit rules take effect immediately.
   - **App-built continuation brief (`am-engine/src/handoff_brief.rs` — `G5`):**
     - Built from floor files (works even when the previous `lead` was limited/dead/sleeping):
       1. `agents/lead/handoff.md` (newest sections, capped at 6 KB)
       2. `agents/lead/memory.md` (`## Rules (never moved)` + newest notes tail, capped at 4 KB)
       3. `agents/lead/activity.jsonl` (last 15 turns/tool summaries, capped at 2 KB)
       4. `board.md` path + top/recent summary (capped at 3 KB)
       5. `tasks.json` open cards (`todo`/`doing`/`blocked`) & open `humanQA` questions
       6. Pending `queue.json` & `inbox/` item count/subjects + currently running temps
       7. User's optional note (or auto-fallback reason)
     - Saved atomically to `agents/lead/handoff-brief.md` and referenced in the new session's boot prompt (`protocol::lead_continuation_prompt`) so launch-arg length stays well within OS limits.
   - **Start `lead`:** Call `self.start_session(LEAD_ID, Some(boot))`, log `EventKind::Handoff` (`kind: "lead-switch"`), emit `EngineEvent::Handoff(HandoffEvent::Done { ... })`, `sync_orch_banner()`, `emit_view(true)`, `flush_fleet(true)`.

4. **Guardrails Setting: Limited Orchestrator — One Click vs Automatic (Decision 2):**
   - Persisted in `FloorSettings` (`am-core/src/settings.rs`, `#[serde(default)]`):
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
     #[serde(rename_all = "kebab-case")]
     pub enum LeadLimitFallback {
         #[default]
         OneClick,
         Automatic,
     }
     ```
     Command: `GuardCommand::LeadLimitFallback(LeadLimitFallback)`.
   - **Deterministic `AGENTS.md` / workflow backup parser (`am-core/src/handoff.rs::parse_lead_backup_models`):**
     - Pure function (zero AI, unit-tested). Engine reads the floor's primary workflow file in order: `.agentmonitor/savedconfig.md` -> `AGENTS.md` -> `CLAUDE.md` -> `.claude/CLAUDE.md`.
     - Recognizes two formats in priority order:
       1. **Explicit directive line** (outside code fences):
          `Orchestrator backup: <provider> / <model>[, <provider2> / <model2>...]` (also accepts `Lead backup:` or `Lead fallback:`, case-insensitive; backticks optional).
       2. **Model reference table** (matching this workspace's own `AGENTS.md` `### Model reference` table): markdown table row whose first cell is `Orchestrator` or `Lead` (case-insensitive), parsing ordered `` `provider` / `model` `` pairs across columns (ignoring `none`, `-`, `n/a`).
     - Each entry is canonicalized (`provider_screen::canonical`) and validated against `PROVIDER_NAMES` + `am_core::models::validate_model`.
   - **Automatic execution & fallback behavior when `lead_limit_fallback == Automatic`:**
     - Evaluated in `Floor::tick_handoffs()` whenever `lead` has `PauseKind::Limit` (or is in `limits.refused`) AND `lead` is idle (never interrupts an active turn) AND no handoff is already in progress.
     - Walks the parsed backup list, skipping `lead`'s current `(provider, model)` and any candidate whose login cache is `NotLoggedIn` or whose `start_blocked_by_limit` is `Some(_)`.
     - **Anti-ping-pong guard:** tracks `auto_fallback_log: Vec<(String, String, Instant)>` — never auto-switches back to a `(provider, model)` tried within the last 10 minutes, max 3 automatic switches per hour.
     - **When NO backup model is defined in `AGENTS.md` (or none is available/un-limited):**
       - Never guesses a model and never loops.
       - Leaves the standard **One click** limit banner + blocked Ask card up, logs `EventKind::Handoff { "kind": "lead-auto-skipped", "reason": ... }` once per limit episode, and surfaces the exact reason in `GuardView.lead_fallback_status` so both the banner and Guardrails show: `"Automatic fallback is on, but no available backup model was found in AGENTS.md — choose one manually or define 'Orchestrator backup: provider / model' in Workflow."`

### 4.2 Worker-to-Worker (and Worker-to-Lead) Handoff (Decision 6, G8, G9)

1. **Journaled Crash-Safe Transfer (`am-core/src/handoff.rs`, `am-engine/src/handoff.rs`):**
   - Journal path: `FloorLayout::handoff_journal()` -> `<floor>/handoff-journal.json`.
   - Command:
     ```rust
     EngineCommand::HandoffWorker {
         source: String,
         target: HandoffTarget, // Existing(String) | New(NewAgent)
         carry_queue: bool,     // default true (moves eligible inbox + queue + attachments)
         carry_cards: bool,     // default true (reassigns open cards + open humanQA asks)
         summarize: bool,       // default false when paused/stopped/sleeping
         note: String,
     }
     ```
   - Preview query for UI dialog (`G8`): `EngineCommand::HandoffPreview(String)` -> `EngineEvent::HandoffPreview(HandoffPreviewView)` listing eligible queue/inbox counts, open cards/asks counts, **missions & webhooks still targeting `source`**, source sleeping/paused status, and target candidates.
   - **Pre-flight rules:**
     - Refuses `source == LEAD_ID` (`handoff.use_lead_switch`), `source.archived`, `source.is_assist()`, or `teardowns.is_tearing_down(source)` (**temps are handoffable ONLY before they report `done`**, `G9`).
     - Target (if `Existing`) must exist, `!= source`, `!archived`, `!is_assist()`, `!teardowns.is_tearing_down`, `handed_off_to.is_none()`. (`target == LEAD_ID` IS allowed so `lead` can take over a worker's job, `G6`!)
     - **Temp parent & worktree preservation (`G9`):** If `source.is_temp`:
       - When `target` is `New(new_agent)`: target inherits `parent = source.parent.clone()` (so its final `act: "done"` reports to the original requester!), `is_temp = true` (or inherits `cwd = source.cwd` & `branch = source.branch` if isolated, transferring `worktree.json` cleanly in Step 4 so `source` never tears down the worktree!).
       - When `target` is `Existing(tid)`: records `handed_off_parent` / appends parent reporting instruction in the continuation brief so the target knows who to report completion to.
     - **Sleep interaction rules:**
       - Handoff **from a sleeping source** does **NOT** wake the source (skips Step 0 summary and Step 1 stop immediately).
       - Handoff **to a sleeping target** **DOES** wake the target (clears `target.sleeping = false` and starts it in Step 6).

   - **Exact 7-Step Crash-Safe Order (`G8`):**
     1. **Step 0 (Optional summary):** Only if `summarize && source.alive && !source.sleeping && !source.paused`. Bounded timeout (`handoff_summary_timeout`, includes queue wait).
     2. **Step 1 (Snapshot excluded in-flight IDs + Stop source non-blockingly):**
        - Record any `Delivering` item IDs (`rt.in_flight` + `ItemState::Delivering`) into `excluded_item_ids` BEFORE stopping so an item already being delivered is **never** moved (`G8`).
        - If source is alive, `stop_session_async(source, AfterStop::ResumeHandoff { handoff_id })`.
     3. **Step 2 (Save lasting `handedOffTo` mark — Decision 6):**
        - If `target == New(new)`: create target agent record & folder (`Registry::add`), with `handed_off_from = Some(source)`.
        - Set `source.handed_off_to = Some(target_id)`, `source.handed_off_at = Some(now)`, `source.sleeping = false` (**not archived!**) and atomically save `registry.json`. From this point on, `should_auto_start(source)` is `false` across restarts and limit resets.
     4. **Step 3 (Write journal `handoff-journal.json` atomically):**
        - Enumerate exact deterministic manifests BEFORE moving anything:
          - `move_message_ids`: all `inbox/*.json` in `source` whose id is NOT tied to an excluded `Delivering` item.
          - `move_queue_items`: all `ItemState::Queued` items of kind `QueueKind::Prompt` or `QueueKind::Messages` (**NEVER** `Delivering`, `Brief`, `Clear`, `Meeting`, `Delivered`, `Cancelled`, `Failed` — `G8`).
          - `move_attachment_dirs`: matching `q-<id>` and `<msg_id>` folders under `agents/<source>/attachments/`.
          - `reassign_cards`: all `tasks.json` cards with `status != Status::Done && assignee == Some(source)`.
          - `reassign_asks`: all `(card_id, qa_idx)` where `status != Status::Done && q.is_open() && q.from == Some(source)`.
        - Write journal with `stage: JournalStage::MovingFiles`.
     5. **Step 4 (Move inbox files, queue items, attachments & index — idempotent):**
        - Move each `agents/<source>/inbox/<mid>.json` -> `agents/<target>/inbox/<mid>.json` (atomic copy+rename/unlink; skip if already at target).
        - Move each attachment folder `agents/<source>/attachments/<dir>/` -> `agents/<target>/attachments/<dir>/` (rewrite `Attachment.stored` paths on moved queue items and inbox messages so `sweep_orphan_copies` sees valid owners in `target`!).
        - Append moved `QueueItem`s to `target`'s `queue.json` (deduplicated by item `id` for idempotent crash recovery!) and save `target`'s queue first; then remove moved item IDs from `source`'s `queue.json` and save `source`'s queue.
        - Update `MessageIndex` (drop from `source`, upsert into `target`).
        - If `source.is_temp` and `target` was newly created with worktree: move `worktree.json` to `target`.
        - Update journal `stage: JournalStage::ReassigningBoard`.
     6. **Step 5 (Reassign open cards & open questions — idempotent):**
        - Under `with_board` lock on `tasks.json`: set `assignee = Some(target)` on each card in `reassign_cards` (only if `status != Done` — done cards ALWAYS keep `source`!), and set `q.from = Some(target)` on each open `humanQA` entry in `reassign_asks` so future user answers route to `target` (`G8`, `board.rs:216`).
        - Update journal `stage: JournalStage::StartingTarget`.
     7. **Step 6 (Write continuation brief, start/wake target, delete journal):**
        - Build continuation brief from `source`'s `handoff.md`, `memory.md`, recent `activity.jsonl`, reassigned cards/asks, moved queue summary, and user `note` -> save to `agents/<target>/handoff-from-<source>.md`.
        - Clear `target.sleeping = false` in `registry.json` (wakes sleeping target!).
        - If `target` is already running: enqueue continuation prompt (`QueueItem::prompt(QueueSource::App, ...)`) ahead of the moved items so target reads context first.
        - If `target` is not running: if `target` has a resumable session (existing sleeping agent), enqueue continuation prompt at front and call `start_session(target, None)`; if fresh/new, pass continuation boot prompt to `start_session(target, Some(boot))`.
        - Delete `handoff-journal.json`.
        - Log `EventKind::Handoff` (`kind: "worker"`), emit `HandoffEvent::Done`, `emit_view(true)`, `emit_board()`, `flush_fleet(true)`.

   - **Crash Recovery (`am-engine/src/recovery.rs` Rule 11):**
     - Runs in `Floor::open()` **AFTER** `Registry::load` and **BEFORE** `sweep_orphan_copies` and `start_all`!
     - If `handoff-journal.json` exists:
       - If `stage == JournalStage::Stopping` (crashed before `handedOffTo` was saved and before any moves): delete journal and log Rule 11 rollback (`"discarded unstarted handoff journal"`).
       - If `stage` is `MovingFiles | ReassigningBoard | StartingTarget`: execute the exact idempotent Steps 4–6 (skipping already-moved files/items/cards, writing brief if absent, deleting journal) and log `EventKind::Recovery` Rule 11 (`"completed interrupted handoff from <source> to <target>"`). Zero work lost, zero work duplicated (`G8`)!

2. **`"action": "handoff"` in `agent-requests/` (`am-core/src/agentreq.rs`, `am-engine/src/agent_requests.rs`, `PROTOCOL.md`):**
   - Extend `AgentAction` with `Handoff`.
   - Fields on `AgentRequest`: `agent` (source, required), `to` (optional existing target; if omitted, `name` + `cwd` required to create new target), `note`, `carry_queue` (default `true`), `carry_cards` (default `true`), `summarize` (default `false`), plus creation fields (`name`, `cwd`, `provider`, `model`, `role`, `goal`, `command`, `skip_permissions`).
   - Strictly **workers only** (`id == LEAD_ID` is refused: `"the orchestrator cannot be handed off via agent-requests; only the user switches lead"` — `G5`).
   - Document in `PROTOCOL.md` under `## Agent requests`.

### 4.3 UI & Banner Index Safety (M23.2, G2, Decision 2 & Decision 6)

1. **Orchestrator Banner Option Ordering (`am-engine/src/guard.rs:343-517`):**
   - Existing `handle_orch_banner_answer(option_idx)` and `tasks.json` blocked Ask cards match choices **by 0-based index**.
   - **Rule:** Append `"Continue on another model…"` **STRICTLY LAST** on each orchestrator banner:
     - `PauseKind::Limit`: `[0: "Resume until the window clears", 1: "Keep paused", 2: "Continue on another model…"]`
     - `PauseKind::BreakerStop`: `[0: "Restart", 1: "Keep stopped", 2: "Continue on another model…"]`
     - `PauseKind::Budget`: `[0: "Resume until the window clears", 1: "Raise the limit", 2: "Keep paused", 3: "Continue on another model…"]`
   - Clicking the last option in the UI banner opens `Modal::HandoffLead` directly (keeping the guardrail card open until the switch succeeds and clears the pause!). Choosing that option from the Ask me card emits `EngineEvent::Handoff(HandoffEvent::OpenLeadModal)` so the UI opens the same modal.
   - Note: when `lead_limit_fallback == Automatic` and no backup model is defined in `AGENTS.md`, the Limit banner sub-text shows the inline warning `"Automatic fallback found no available backup model in AGENTS.md"`.
2. **Agent Controls & Handed-off State:**
   - **Lead:** `"Continue on another model"` button in Detail header, Floor terminal bar (and Moved Floor Window terminal bar), and stopped/paused Composer banner.
   - **Workers & running Temps (before `done`):** `"Hand off job"` button in Detail header, Floor row / terminal bar, and stopped/paused Composer banner.
   - **Handed-off source (`a.stop_reason == Some(StopReason::HandedOff)`):**
     - Badge `↗ handed off` + clickable link `"to <target>"` (opens target's Detail).
     - Shown in Floor list (not archived, Decision 6); excluded from `Start all` and auto-start; `Restart` / `Start` remains available (confirming `"Starting <name> clears its handed-off mark — continue?"` so user cannot accidentally duplicate work).
3. **Guardrails Screen (`screens/guardrails.rs` / `screens/guard_m5.rs`):**
   - New **Orchestrator limit fallback** section:
     - Segmented selector: `One click` (default) | `Automatic`.
     - Live status row showing backup chain parsed from `AGENTS.md` (e.g. `Backup models from AGENTS.md: antigravity / Gemini 4 Neon (High)`), or warning `"No backup model defined in AGENTS.md"` with `Edit workflow file →` button navigating to `Screen::Workflow`.
4. **Handoff Modals (`screens/handoff.rs`, matching `app/design/handoff-m23d.html`):**
   - `Modal::HandoffLead`: provider/model pickers (pre-filled with first available `AGENTS.md` backup if any, live limit meter % badge per candidate, red warning if selected candidate is at limit), optional `"Ask current orchestrator for a summary first"` checkbox (disabled with tooltip when paused/stopped/sleeping), optional note, `"What stays"` summary, `Cancel` / `Switch & continue`.
   - `Modal::HandoffWorker`: target mode (`Existing agent` dropdown incl. `lead` vs `New agent` inline fields), carry-over checkboxes (`Queue & inbox (N items)`, `Open cards & questions (M cards, Q asks)`, `Ask source for summary first`), **Missions & webhooks warning callout** listing every automation targeting `source` (`G8`), sleep-interaction note, optional note, `Cancel` / `Hand off job`.

---

## 5. Designer Mockup List (User Review Gate Before UI Code)

| File | Milestone | What It Covers |
|---|---|---|
| `app/design/styles-m23bd.css` | M23c + M23d | Shared tokens & classes for sleeping badge, handed-off badge, handoff modals, Guardrails panels. |
| `app/design/sleep-wake-m23c.html` (+ `.js`) | **M23c** | Floor & Moved Floor Window with `☽ sleeping` badge (`asleep 18m` / `background tab`), per-row `☽ Sleep` / `▶ Start`, header `▶ Start all` (excluding temps), sleeping terminal placeholder, Detail `☽ Sleep`/`▶ Start` + non-resumable conversation-loss confirmation modal, Composer sleeping notice (Send wakes, Steer -> normal queued, Cancel disabled) & failed-wake notice, Guardrails Sleep panel (orchestrator auto-sleep timer + background-tabs-asleep-at-start toggle). |
| `app/design/handoff-m23d.html` (+ `.js`) | **M23d** | Orchestrator Limit & BreakerStop banners with `"Continue on another model…"` LAST (+ auto-fallback-missing-backup inline hint), Guardrails `"Orchestrator limit fallback"` panel (`One click` vs `Automatic` + detected `AGENTS.md` chain / none-defined state), `Continue on another model` (Lead switch) modal with live limit meters, `Hand off job` (Worker/Temp) modal with Existing/New target, carry-over toggles, Missions & Webhooks warning callout, and sleep-interaction notice, Floor & Detail row for a stopped & marked `↗ handed off to <target>` source agent. |

*(M23b has no user-facing visual redesign and does not block on mockups; M23c and M23d UI code waits for Designer mockups + user review gate approval.)*

---

## 6. Disjoint Task Breakdown Per Milestone

Each milestone enforces strict disjoint file ownership between Backend (`am-core/**`, `am-engine/**`, `app/docs/spike-*.md`) and Frontend (`am-app/**`) so Backend and Frontend can run in parallel (each in its own `CARGO_TARGET_DIR=app\target-<id>`). Each milestone ends with **Tester -> Reviewer -> Windows Vulkan Whisper Installer (`app/scripts/package.ps1`)**.

### 6.1 M23b Tasks (Groundwork + Resume Spike)

| ID | Owner | Disjoint Scope & Deliverables | Criteria |
|---|---|---|---|
| **M23b-S01** | BE | Real-CLI resume-by-session-id spike (Claude 2m / 30m+ / large context + `"Resume from summary"` check + `Stop` hook `background_tasks`/`session_crons` JSON audit; agy, opencode, codex, gemini, cursor two-agent same-folder isolation checks). Write `app/docs/spike-resume.md` & update `app/docs/research-subscriptions.md`. | M23b.3a–c |
| **M23b-B01** | BE | `am-core/src/lifecycle.rs` (`StopReason`, `should_auto_start`, `derive_stop_reason`), `registry.rs` persisted fields (`sleeping`, `sleep_at`, `handed_off_to`, `handed_off_at`, `handed_off_from` + serde legacy tests), `fleet.rs` extended `state`/`stop_reason`/`sleep_at`/`handed_off_to`, `errcode.rs` (`stop.*`), `eventlog.rs` (`Sleep`, `Wake`, `Handoff`). | M23b.2a–b |
| **M23b-B02** | BE | `am-engine/src/stop.rs` (`PendingStops`, `AfterStop`, `stop_session_async`, `stop_tick`, `drain_stops_on_close`), `EngineConfig.stop_exit_timeout`, migrate all ordinary `stop_session` callers (`floor.rs`, `agent_memory.rs`, `clear.rs`, `breaker.rs`, `session.rs`), stopping guards in `queue.rs`/`cancel.rs`/`clear.rs`. Add non-blocking stop unit & flow tests (`tests/stop_flow.rs`). | M23b.1a–c |
| **M23b-B03** | BE | Wire `lifecycle.rs` across `Floor` (`started` -> `sessions_booted`, always-ticking `Floor::tick()`), `start_all`, `Engine::start_floor` / `activate`, `limits::retry_refused_starts`, `Floor::view` (`stopping`, `stop_reason`), `fleet.rs`, `Provider::supports_session_resume()` from `M23b-S01`. Flow tests in `tests/floors.rs` & `tests/stop_flow.rs`. | M23b.2c–e, M23b.3c |
| **M23b-F01** | FE | Minimal `am-app` model/bridge/fake plumbing (`model.rs`, `engine_backend/map.rs`, `fake/backend.rs`, `screens/tabs.rs`, `screens/floor.rs`): map `StopReason` & `stopping`, ensure intentional stops are never counted as tab failures, show `"stopping…"` pill while stopping. | M23b.2d, M23b.2e |
| **M23b-T01** | TST | Full workspace suite (`am-core`, `am-engine` `--test-threads=1`, `am-app`, fmt, workspace & `--no-default-features` clippy) + **repeat `AMN-68` & `AMN-69` tests** (`teardown`, `assist_flow`, `assist_updates_flow`) + verify `M23b-S01` real-CLI resume findings -> `app/docs/test-report-m23b.md`. | M23b.* |
| **M23b-R01** | REV | Code review against `plan-m23b-d.md` §2 & `architecture.md` -> `app/docs/review-m23b.md`. On MERGE-READY: build installer (`package.ps1`). | M23b.* |

### 6.2 M23c Tasks (M23.5 Agent Sleep & Wake)

*(Starts after M23b installer + Designer mockup `sleep-wake-m23c.html` user approval.)*

| ID | Owner | Disjoint Scope & Deliverables | Criteria |
|---|---|---|---|
| **M23c-B01** | BE | `am-core/src/sleep.rs` (`SleepConfig`, `BgWorkState`, `SleepBlocker`, pure `evaluate_sleep_safety`), `settings.rs` (`auto_sleep_minutes`, default 30), `appstate.rs` (`sleep_background_tabs_on_start`, default `true`), `errcode.rs` (`sleep.*`), `api.rs` (`SleepAgent`, `WakeAgent`, `StartAllAgents`, `SetAutoSleep`, `SetSleepBackgroundTabs`, `SleepEvent`). | M23c.1a, M23c.2a–c |
| **M23c-B02** | BE | `am-engine/src/provider.rs` & `runtime.rs`: parse Claude `Stop` hook `background_tasks` & `session_crons` into `BgWorkState` (fail-closed `Unknown`), plus any `"Resume from summary"` dialog handler from `M23b-S01`. | M23c.2b, M23c.3f |
| **M23c-B03** | BE | `am-engine/src/sleep.rs` (`SleepState`, idle clock tracking, `sleep_tick`, `sleep_agent`, `wake_agent`, `start_all_sleeping`, failed-wake anti-loop, `pending_clear` wake-first). Wire `engine.rs` (Decision 4 background-tab start policy + M24b `start_floor` coordination), `router.rs` / `queue.rs` / `composer.rs` / `automations.rs` / `webhooks.rs` / `limits.rs` / `clear.rs` / `agent_requests.rs` / `protocol.rs` / `fleet.rs`. | M23c.1b–c, M23c.2a–d, M23c.3a–g, M23c.4a–b |
| **M23c-B04** | BE | Engine integration suite `am-engine/tests/sleep_flow.rs` (auto-sleep `lead` only, worker manual sleep, all 10 safety guards, bg-tasks fail-closed, Decision 4 background tab ticking & selective wake, M24b `start_floor`, all wake triggers, Steer->normal wake, Clear wakes first, app notes & 5m limit check non-waking, exactly-once delivery, failed-wake no-loop, paused blocks auto-sleep/wake). | M23c.1–M23c.4 |
| **M23c-F01** | FE | Bridge, model & FakeBackend (`model.rs`, `engine_backend/*`, `fake/backend.rs`, `app/state.rs`, `app/update/*`) for sleep/wake commands, events, `auto_sleep_minutes`, `sleep_background_tabs_on_start`, non-resumable confirmation modal state. | M23c.5a–d |
| **M23c-F02** | FE | UI (`screens/{floor.rs, floor_win.rs, detail.rs, composer.rs, guardrails.rs, popout.rs, fleet.rs}`) per `sleep-wake-m23c.html`: `☽ sleeping` badge, `☽ Sleep` / `▶ Start` buttons, folder `▶ Start all` (excluding temps), non-resumable confirmation modal, sleeping terminal & composer notices, Cancel disabled while sleeping, Guardrails Sleep panel + `am-app` unit/FakeBackend tests. | M23c.5a–e |
| **M23c-T01** | TST | Full automated suite + **real-CLI Claude sleep & wake test** (resume by session ID retains context, queued message delivered once, no loop on bad binary) + `AM_DEMO` screenshots -> `app/docs/test-report-m23c.md`. | M23c.* |
| **M23c-R01** | REV | Code review against `plan-m23b-d.md` §3 & `architecture.md` -> `app/docs/review-m23c.md`. On MERGE-READY: build installer (`package.ps1`). | M23c.* |

### 6.3 M23d Tasks (M23.1 & M23.2 Job Handoff)

*(Starts after M23c installer + Designer mockup `handoff-m23d.html` user approval.)*

| ID | Owner | Disjoint Scope & Deliverables | Criteria |
|---|---|---|---|
| **M23d-B01** | BE | `am-core/src/handoff.rs` (`LeadLimitFallback`, `BackupModelSpec`, `parse_lead_backup_models`, `HandoffJournal`, `JournalStage`, pure brief builder/truncation), `settings.rs` (`lead_limit_fallback`), `layout.rs` (`handoff_journal()`, `handoff_brief()`), `agentreq.rs` (`AgentAction::Handoff`), `errcode.rs` (`handoff.*`), `api.rs` (`HandoffLead`, `HandoffWorker`, `HandoffPreview`, `GuardCommand::LeadLimitFallback`, `HandoffEvent`, `HandoffPreviewView`). | M23d.1a, M23d.2a–b, M23d.3e |
| **M23d-B02** | BE | `am-engine/src/handoff_brief.rs` (reads `handoff.md`, `memory.md`, `activity.jsonl`, `board.md`, `tasks.json`, `queue.json`, `inbox/`, temps) + `am-engine/src/handoff.rs` Part A: `handoff_lead` (keep `lead` id, check new provider limit, bounded-timeout summary incl. queue wait, non-blocking stop, clear `Limit`/`BreakerStop`/`refused` keeping `User`/`Budget`, start with brief), Automatic fallback in `tick_handoffs` (anti-ping-pong, graceful fallback to One-click when none defined), `guard.rs` banner option appended LAST. | M23d.1a–e, M23d.2a–d |
| **M23d-B03** | BE | `am-engine/src/handoff.rs` Part B + `recovery.rs` Rule 11 + `agent_requests.rs` + `protocol.rs`: crash-safe journaled worker/temp handoff (Steps 0–6: exclude `Delivering`/`Brief`/`Clear`/`Meeting`, non-blocking stop, save `handedOffTo` not archived, move inbox+queue+attachments+index, reassign open cards & open `humanQA` keeping done card assignees, preserve temp `parent`/worktree before `done`, sleep interaction rules, `HandoffPreview` listing missions/webhooks, crash recovery Rule 11 before `sweep_orphan_copies`, `"action": "handoff"` workers-only). | M23d.3a–g, M23d.4a–b |
| **M23d-B04** | BE | Engine integration suite `am-engine/tests/handoff_flow.rs`: lead switch from limit/breaker keeping `lead` id & `User`/`Budget` pauses; target-at-limit refusal; summary timeout incl. queue wait; Automatic fallback parsing `AGENTS.md` + none-defined fallback + ping-pong cap; worker handoff moving inbox/queue/attachments/open cards/open asks; **crash-in-the-middle journal recovery at every stage (`Stopping`, `MovingFiles`, `ReassigningBoard`, `StartingTarget`) proving zero duplicate/lost work**; temp handoff before vs after `done`; sleeping source stays asleep & sleeping target wakes; `"action": "handoff"` worker ok & lead refused; banner option index backward compatibility. | M23d.1–M23d.4 |
| **M23d-F01** | FE | `am-app/src/handoff.rs`, `app/update/handoff.rs`, `fake_handoff.rs`, `model.rs`, `model/guard.rs`, `engine_backend/map.rs`, `guard_map.rs`, `fake/backend.rs`: state & bridge wiring for `HandoffLead`, `HandoffWorker`, `HandoffPreview`, `LeadLimitFallback`, `OpenLeadModal` from Ask-me card. | M23d.5a–d |
| **M23d-F02** | FE | `screens/handoff.rs` (zero `am_core`/`am_engine` imports) + wiring in `screens/{floor.rs, floor_win.rs, detail.rs, composer.rs, guardrails.rs, guard_m5.rs}` per `handoff-m23d.html`: `"Continue on another model"` / `"Hand off job"` controls, banner LAST option opening `Modal::HandoffLead`, Guardrails fallback toggle + `AGENTS.md` detected chain, `Modal::HandoffLead` & `Modal::HandoffWorker` (with missions/webhooks warning & sleep notes), `↗ handed off to <target>` badge + start confirmation. UI/FakeBackend tests. | M23d.5a–e |
| **M23d-T01** | TST | Full automated suite + crash-in-the-middle verification + **real-CLI orchestrator switch test** (Claude -> Antigravity or model switch reading `handoff-brief.md`) + `AM_DEMO` screenshots -> `app/docs/test-report-m23d.md`. | M23d.* |
| **M23d-R01** | REV | Code review against `plan-m23b-d.md` §4 & `architecture.md` -> `app/docs/review-m23d.md`. On MERGE-READY: build installer (`package.ps1`). | M23d.* |

---

## 7. Acceptance Criteria

### 7.1 M23b Criteria (Groundwork)

| Code | Criterion | How Verified |
|---|---|---|
| **M23b.1a** | Stopping any ordinary agent (`Archive`, `Restart`, `StartFresh`, `edit_agent` restart, `BreakerStop`, `Clear` restart) returns from `Floor::handle` / `Floor::tick` in **< 200 ms** even when the child process takes > 1 s to exit (`PendingStops` off-thread kill + cross-tick polling). | `tests/stop_flow.rs` (slow-exiting process + mid-stop command latency check) |
| **M23b.1b** | While an agent is `stopping`, concurrent `start_session`, `can_deliver`, `clear_agent`, and `cancel_turn` never race the dying process; `AfterStop::StartSession` launches only after exit completes (or `stop_exit_timeout` elapses). `Floor::close` drains pending stops within bounded time. | `tests/stop_flow.rs` |
| **M23b.1c** | `AMN-68` temp teardowns and `AMN-69` meeting assistant delivery recovery pass all existing tests with zero regressions. | `teardown::tests`, `assist_flow`, `assist_updates_flow` |
| **M23b.2a** | `AgentRecord` persists `sleeping`, `sleepAt`, `handedOffTo`, `handedOffAt`, `handedOffFrom` with `#[serde(default)]`; legacy v0.2.0 `registry.json` files load identically. | `am-core/src/registry.rs` unit tests |
| **M23b.2b** | `am-core/src/lifecycle.rs` provides one shared `StopReason` & `should_auto_start`: `Floor::start_all`, `Engine::activate`, `Engine::start_floor` (M24b), and `limits::retry_refused_starts` all skip `archived`, `sleeping`, `handedOffTo`, and `BreakerStop` agents. | `am-core/src/lifecycle.rs`, `tests/stop_flow.rs`, `tests/floors.rs` |
| **M23b.2c** | `Floor::tick()` always runs on open background floors even when `sessions_booted == false` (missions, webhooks, outboxes, inboxes continue working). | `tests/floors.rs` |
| **M23b.2d** | `AgentView`, `fleet.json`, and `am-app` expose `StopReason` and `stopping`; intentional stop reasons (`Sleeping`, `HandedOff`, `BackgroundDeferred`) never increment tab `failed` counts. | `am-engine` fleet tests + `am-app` `tabs.rs` unit tests |
| **M23b.2e** | Zero `am_core`/`am_engine` imports in `am-app/src/screens/*`. | Static audit + clippy |
| **M23b.3a** | `app/docs/spike-resume.md` records real-CLI resume-by-session-id probes per provider (two agents in one folder proving zero cross-agent bleed; never "continue last"). | Spike report + real CLI run |
| **M23b.3b** | `app/docs/spike-resume.md` records Claude resume at ~2m, 30m+, and large conversation (cache token cost, wall time, `"Resume from summary"` check) AND exact Claude `Stop` hook JSON payload for `background_tasks` / `session_crons`. | Spike report + real CLI run |
| **M23b.3c** | `Provider::supports_session_resume()` is `true` ONLY for providers passing `M23b-S01`. | `provider_registry.rs` unit tests |

### 7.2 M23c Criteria (Sleep & Wake)

| Code | Criterion | How Verified |
|---|---|---|
| **M23c.1a** | Only `lead` auto-sleeps after `auto_sleep_minutes` (default 30 min, configurable or Off), counted from the latest of spawn, turn end, delivery, or terminal keypress — also in the front tab. Permanent workers never auto-sleep (manual sleep only). Temps and meeting assistants never sleep (manual sleep refused). | `tests/sleep_flow.rs` |
| **M23c.1b** | Sleeping stops the process non-blockingly, persists `sleeping: true` & `sleepAt` in `registry.json`, keeps `session-id`, `queue.json`, `inbox/`, `memory.md`, `handoff.md`, and cards, and survives app restart without `start_all` waking it. | `tests/sleep_flow.rs` |
| **M23c.1c** | At app start (`restore_tabs`), background tabs keep agents asleep (`BackgroundDeferred`) with zero spawned CLI processes while their floors continue ticking (missions/webhooks/outboxes/inboxes). Moving a background tab (`Engine::start_floor`, M24b) or activating it wakes `BackgroundDeferred` agents while leaving `sleeping: true` / `handedOffTo` / `BreakerStop` stopped; incoming work to a background tab wakes ONLY the target agent. | `tests/sleep_flow.rs` + `tests/floors.rs` |
| **M23c.2a** | All sleep safety guards hold: never sleep an agent that is active, has queued/waking work, waits on a running temp, serves a meeting, is paused (`auto`), or has a permission/question/startup/modal dialog open. | `am-core/src/sleep.rs` + `tests/sleep_flow.rs` |
| **M23c.2b** | Never sleep a Claude agent whose last `Stop` event lists non-empty `background_tasks` or `session_crons`; if safety/bg-work state is `Unknown`, fail closed (do not auto-sleep). | `provider.rs` + `tests/sleep_flow.rs` |
| **M23c.2c** | Manual sleep on a non-resumable provider requires confirmation warning that the CLI conversation will be lost (files/queue/inbox kept). | `tests/sleep_flow.rs` + `am-app` tests |
| **M23c.3a** | Sleeping agent wakes automatically on: user Send/Chat/Ask-answer, agent non-`note` message, mission, webhook, and temp `done` report. | `tests/sleep_flow.rs` |
| **M23c.3b** | **Steer** to a sleeping agent becomes a normal queued (`Delivery::Idle`) wake (not refused), delivered **exactly once** when ready. | `tests/sleep_flow.rs` |
| **M23c.3c** | **Clear** on a sleeping agent wakes it first, then runs the normal summary-first clear once ready (does not wipe session unsummarised). | `tests/sleep_flow.rs` |
| **M23c.3d** | **App status notes** (`send_app_note`, `note_wake_after` aging, and 5-minute `limit_check_tick` when `lead` is asleep) do **NOT** wake a sleeping agent; they wait in `inbox/` and arrive once when the agent next wakes on real work. | `tests/sleep_flow.rs` |
| **M23c.3e** | Paused agents (`Limit`, `Budget`, `BreakerStop`, `User`, `DeliveryFailed`) do not auto-sleep or auto-wake; manual Start still obeys limit/budget/breaker gates. Cancel is disabled while sleeping. | `tests/sleep_flow.rs` + `am-app` tests |
| **M23c.3f** | A failed wake (not logged in, bad binary, spawn error) surfaces its reason and is **never** retried in a loop. | `tests/sleep_flow.rs` |
| **M23c.3g** | Manual **Start** wakes one agent; folder **Start all** wakes all sleeping/`BackgroundDeferred` permanent agents in that folder and excludes temps, archived, handed-off, breaker-stopped, and paused agents. | `tests/sleep_flow.rs` |
| **M23c.4a** | `fleet.json` reports `"sleeping"` (+ `stopReason`, `sleepAt`) and `PROTOCOL.md` documents sleeping state & wake behavior. | `fleet.rs` & `protocol.rs` unit tests |
| **M23c.4b** | Real-CLI Claude sleep & wake test resumes by session ID, retains prior context, and delivers a queued wake message exactly once. | Real CLI test in `test-report-m23c.md` |
| **M23c.5a–e** | UI in Floor, Moved Floor Window (`floor_win.rs`), Detail, Pop-out, Composer, and Guardrails matches `sleep-wake-m23c.html` with zero `am_core`/`am_engine` imports in `screens/*`. | `am-app` tests + `AM_DEMO` screenshots |

### 7.3 M23d Criteria (Job Handoff)

| Code | Criterion | How Verified |
|---|---|---|
| **M23d.1a** | Switching `lead` keeps id `lead`, `memory.md`, `handoff.md`, `queue.json`, `inbox/`, `tasks.json` cards, running temps, and floor rights; only `provider`/`model` change and saved `session-id` is cleared. | `tests/handoff_flow.rs` |
| **M23d.1b** | Lead switch clears `PauseKind::Limit`, `PauseKind::BreakerStop` (resetting breaker), and `limits.refused`, checks the **new** provider's limit (refusing switch if target is already limited), and **keeps** `PauseKind::User` and `PauseKind::Budget`. | `tests/handoff_flow.rs` |
| **M23d.1c** | Continuation brief is built by the app from floor files (`handoff.md`, `memory.md`, `activity.jsonl`, `board.md`, `tasks.json`, `queue.json`, `inbox/`, running temps, optional user note) so it works when `lead` is limited, stopped, or sleeping. | `handoff_brief.rs` + `tests/handoff_flow.rs` |
| **M23d.1d** | Optional agent summary runs ONLY when the agent is alive, awake, and unpaused, with a bounded timeout (`handoff_summary_timeout`) that **includes queue wait time**. | `tests/handoff_flow.rs` |
| **M23d.1e** | Real-CLI orchestrator switch test starts `lead` on the new model with `handoff-brief.md` and proves the new session reads and continues from the brief. | Real CLI test in `test-report-m23d.md` |
| **M23d.2a** | Guardrails `lead_limit_fallback` setting (`OneClick` default | `Automatic`) persists in `settings.json` (legacy files default to `OneClick`). | `settings.rs` + `am-app` tests |
| **M23d.2b** | `parse_lead_backup_models` deterministically extracts ordered `(provider, model)` backup pairs from `AGENTS.md` / `savedconfig.md` (explicit `Orchestrator backup:` directive or `Model reference` table row). | `am-core/src/handoff.rs` unit tests |
| **M23d.2c** | Under `Automatic`, a limited idle `lead` switches automatically to the first available un-limited backup model with anti-ping-pong caps (no repeat within 10m, max 3/hr). | `tests/handoff_flow.rs` |
| **M23d.2d** | Under `Automatic` when NO backup model is defined in `AGENTS.md` (or all backups are limited/logged out), the engine does NOT guess or loop — it falls back cleanly to the One-click banner with an explanatory status note. | `tests/handoff_flow.rs` + `am-app` tests |
| **M23d.3a** | Worker handoff follows exact crash-safe order: non-blocking stop source -> persist `handedOffTo` (NOT archived, Decision 6) -> write `handoff-journal.json` -> move inbox + queue + attachments + index -> reassign open cards & open `humanQA` asks -> start/wake target -> delete journal. | `tests/handoff_flow.rs` |
| **M23d.3b** | Items in `Delivering` at handoff start, plus `Brief`, `Clear`, `Meeting`, and finished items are **never** moved. Done cards keep `source` as assignee; open `humanQA` answers route to `target`. | `tests/handoff_flow.rs` |
| **M23d.3c** | **Crash-in-the-middle recovery (Rule 11):** Opening a floor with `handoff-journal.json` at `Stopping`, `MovingFiles`, `ReassigningBoard`, or `StartingTarget` cleanly rolls back (`Stopping`) or idempotently finishes (`MovingFiles`+) BEFORE `sweep_orphan_copies` and `start_all` — zero lost files, zero duplicate queue items, zero orphaned attachments, source never auto-restarts. | `tests/handoff_flow.rs` (4 crash-point tests) |
| **M23d.3d** | Temps can be handed off ONLY before reporting `done` (refused once tearing down); target preserves the temp's `parent` (and worktree if newly created isolated) for the final report. | `tests/handoff_flow.rs` |
| **M23d.3e** | `"action": "handoff"` in `agents/lead/agent-requests/` works for workers (existing or new target) and is refused for `lead`; documented in `PROTOCOL.md`. | `agentreq.rs` + `tests/handoff_flow.rs` |
| **M23d.3f** | Sleep interaction: handoff **from** a sleeping agent does NOT wake it; handoff **to** a sleeping agent DOES wake it. | `tests/handoff_flow.rs` |
| **M23d.3g** | `HandoffPreview` and UI Handoff dialog list every mission and webhook still pointing to `source`. | `tests/handoff_flow.rs` + `am-app` tests |
| **M23d.4a** | Orchestrator banner option `"Continue on another model…"` is appended **LAST** (`idx = 2` on Limit/BreakerStop, `idx = 3` on Budget); all existing option indices (`0`, `1`, `2` on Budget) keep identical behavior on both banners and Ask-me cards. | `guard.rs` unit tests + `tests/handoff_flow.rs` |
| **M23d.4b** | A marked `handedOffTo` source never auto-starts on restart, `start_all`, `start_floor`, or limit reset; manual Start prompts confirmation before clearing `handedOffTo`. | `tests/handoff_flow.rs` + `am-app` tests |
| **M23d.5a–e** | UI controls, Guardrails fallback panel, `Modal::HandoffLead`, `Modal::HandoffWorker`, and handed-off badges match `handoff-m23d.html` with zero `am_core`/`am_engine` imports in `screens/*`. | `am-app` tests + `AM_DEMO` screenshots |

---

## 8. Open Questions for the User Review Gate

1. **OQ1 — Confirm cut-off Decision 3 (M23c sleep rule, answered 2026-12-19):**
   Your 2026-12-19 answer ("agents are put to sleep by hand; only the orchestrator sleeps automatically, whatever its model") was cut off by an incoming message (`AMN-82`). Please confirm:
   - Did you want anything else in that rule?
   - When `lead` runs on a provider whose resume-by-session-id is **not** verified (if `M23b-S01` fails for that provider), should `lead` still auto-sleep after idle and wake using an app-built brief from `handoff.md` + `memory.md` (losing CLI chat history), OR auto-sleep only on providers with verified resume?
   - **Recommended default:** Auto-sleep `lead` on any model (matching your wording): resume by session ID when verified (`M23b-S01`), otherwise wake with a compact brief from `handoff.md` + `memory.md` and show a subtle note in Guardrails.

2. **OQ2 — Decision 4: What wakes a background tab when you click it or move it to its own window (`M24b`)?**
   At app start, background tabs stay asleep (zero CLI processes; missions/webhooks still tick). When you later click that tab or move it to its own window (`Engine::start_floor`), should its non-sleeping agents wake automatically, OR stay asleep until a message arrives or you click **Start** / **Start all**?
   - **Recommended default:** Wake its non-sleeping (`BackgroundDeferred`) agents when you bring the tab to front or move it to its own window; persisted `sleeping: true` agents still stay asleep, and background tabs you never visit stay asleep unless a message/mission/webhook wakes a specific agent.

3. **OQ3 — Decision 2: Guardrails default & behavior when `AGENTS.md` defines no orchestrator backup model:**
   Confirm:
   - Default Guardrails mode for a limited orchestrator is **One click** (user opts into **Automatic** per folder).
   - Under **Automatic**, if `AGENTS.md` defines no backup model (or every listed backup is also at limit / not logged in), fall back cleanly to the **One click** banner with an inline note pointing to the Workflow editor (never guess a random model).
   - **Recommended default:** Yes to both.

4. **OQ4 — Missions & webhooks pointing to a handed-off worker:**
   Should the Handoff dialog only **list** missions and webhooks still targeting the source worker (so you review/update them on the Automations screen), OR also include an opt-in checkbox to retarget them automatically during handoff?
   - **Recommended default:** List them as a warning callout in M23d (`G8`), keeping automation edits explicit on the Automations screen.

5. **OQ5 — Milestone execution order (`M23b -> M23c -> M23d` vs `lead` switch earlier):**
   Should we ship in linear order **M23b -> M23c -> M23d**, OR move **M23d-Lead (orchestrator switch & continue)** ahead of M23c if hitting orchestrator usage limits is the bigger immediate pain (`review-m23-scope.md` §5)?
   - **Recommended default:** `M23b -> M23c -> M23d` (gives M23d full sleep-interaction coverage from day one; if you prefer `lead` switch earlier, M23d-Lead can run right after M23b with zero journal dependency).
