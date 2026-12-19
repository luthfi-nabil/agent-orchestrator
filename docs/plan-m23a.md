# Milestone 23a: Quick UI Fixes, Folder Tab Status, and Cancel Turn (+ AMN-67)

Card `AMN-71`. Written 2026-12-18 by the Planner (`m23a-plan`).
Scope: `am-core`, `am-engine`, `am-app` (no `web-app` parity unless asked).
Evidence base: `app/docs/review-m23-scope.md` (G3, G4, G14, G15, G16), `app/docs/architecture.md`, direct source reads, and `.agentmonitor` event logs.
Claims not confirmed in code or logs are marked **[U]** (unverified).

**Review gate:** Wait for the user to approve this plan and the Designer's mockups (`app/design/composer-m23a.html`, `app/design/folder-tabs-m23a.html`, card `AMN-72`) before starting UI code. The short cancel-key spike (`M23a-S01`) and backend work can start once the user approves the plan.

## 1. Goal

Deliver three quick fixes and one closely linked engine bug fix in one small, validated milestone:

1. **M23.4 — Prompt/Send toolbar width:** Tools sit flush left and Send/Steer/Cancel controls sit flush right on one row when wide, with zero dead gap on the right; narrow panes keep today's wrapped M21.1 layout with no clipping or overlap. Covers Floor (docked pane and terminal drawer), Detail, popout, and Chat (main and thread).
2. **M23.6 — Folder tab idle/working status:** Replace the `"● n"` agent-count pill on every folder tab with **working** (at least one non-archived agent, temps included, is in a turn) or **idle** (otherwise), with a **3 s hold** against flicker after the last turn ends. Starting, recording, and failed/question/unread marks stay. No pop-up.
3. **M23.7 + AMN-67 — Cancel button and no auto-requeue on interrupted turns:** Add a **Cancel** button in the composer backed by a per-provider editable cancel key, safe single-press interruption, fast turn-end detection even when Claude sends no `Stop` hook, Esc side-effect guards, a dedicated `cancelled` queue pause that user Send/Steer lifts, and a **"Send again"** option (Decision 5 default). Fix `recover_interrupted` not to re-queue interrupted messages, which also fixes **AMN-67** (confirmed in logs).

---

## 2. M23.4 — Prompt/Send Toolbar Width

### 2.1 Confirmed Cause in Code

| Where | Confirmed fact |
|---|---|
| `am-app/src/screens/composer.rs:467-476` | Outer toolbar is `row![container(tools.wrap()...).width(Length::Shrink), container(controls).width(Length::Shrink)].spacing(SP_2).align_y(Alignment::End).wrap().vertical_spacing(SP_2)`. Both children shrink to fit and pack to the left, leaving empty space on the right. |
| `am-app/src/screens/chat.rs:1289-1298` | Chat and Thread composers use the exact same `Shrink` + `Shrink` wrapping-row pattern (`left` + `send`). |
| `iced_widget-0.14.2/src/row.rs:419,452-479` (`Cargo.lock:1912`) | **Iced 0.14 wrapping-row limit:** `Wrapping::layout` lays out every child against `child_limits = limits.loose()` (max width = full row width) and breaks when `x + child_size.width > max_width`. A `Space::new().width(Length::Fill)` resolves to the full line width and forces `controls` onto a second line even on wide windows; two `Shrink` children pack left. |
| All 5 composer call sites | 1. Floor docked pane: `am-app/src/screens/floor.rs:694`<br>2. Floor terminal drawer: `am-app/src/screens/floor.rs:867`<br>3. Agent Detail (Terminal tab): `am-app/src/screens/detail.rs:309`<br>4. Popout terminal window: `am-app/src/screens/popout.rs:203`<br>5. Chat main & Thread reply box: `am-app/src/screens/chat.rs:1289-1298` |

### 2.2 Design

- Use Iced's built-in `iced::widget::responsive` (`iced_widget-0.14.2/src/responsive.rs:51-60, 79-99`) with `.width(Length::Fill).height(Length::Shrink)`.
  - Verified in `responsive.rs:85-97`: `limits.max().width` supplies the exact inner width of whichever pane/window hosts the composer (Floor split pane, drawer, Detail, popout, Chat, or Thread), and `.height(Length::Shrink)` resolves height to the child's intrinsic height so it never steals vertical space from the terminal or chat feed.
- Add one shared layout helper in `am-app/src/screens/composer.rs`, called by both `screens/composer.rs` and `screens/chat.rs`:
  - Pure threshold helper `pub(crate) fn toolbar_wide_threshold(has_voice: bool, has_cancel: bool, is_chat: bool) -> f32` (exact px values aligned with Designer mockup `composer-m23a.html` and verified by screenshot **[U]**):
    - Base tools width: `~310 px` without Voice (`+ File or image`, `+ Folder`, `↺ History` + gaps), `+120 px` when Voice + shortcut hint is shown.
    - Controls width: Chat (`➤ Post`/`➤ Reply` 100 px) = `~110 px`; Agent composer (`Send|Steer` + `➤ Send`) = `~230 px`; `+90 px` when the Cancel button is present.
    - Threshold = `tools_est + controls_est + SP_2` (e.g., ~740 px agent + voice + cancel, ~620 px agent + cancel without voice, ~540 px chat + voice, ~420 px chat without voice; exact values verified on GPU screenshots).
  - **When `size.width >= threshold` (wide):**
    `row![tools, Space::new().width(Length::Fill), controls].spacing(SP_2).align_y(Alignment::Center).width(Length::Fill)` — tools flush left, controls flush right, one row, zero dead gap.
  - **When `size.width < threshold` (narrow):**
    Keep today's M21.1/S3 wrapped layout:
    `row![container(tools.wrap().vertical_spacing(SP_2)).width(Length::Shrink), container(controls).width(Length::Shrink)].spacing(SP_2).align_y(Alignment::End).wrap().vertical_spacing(SP_2)` — tools wrap onto lines as needed, controls stay at natural width and drop onto their own row below ~400 px without clipping or overlap.
  - Keep `effect` ("delivers when idle" / "delivers now · ...") on its own full-width line underneath as today (`composer.rs:477`, `chat.rs:1299`).

---

## 3. M23.6 — Folder Tab Idle / Working Status

### 3.1 Confirmed Cause in Code

| Where | Confirmed fact |
|---|---|
| `am-app/src/screens/tabs.rs:107-111` | `stats()` computes `running = f.agents.iter().filter(\|a\| !a.is_archived()).count()`, counting every non-archived agent (idle, active, stopped) instead of agents currently in a turn. |
| `am-app/src/screens/tabs.rs:141-150` | `badges()` draws `pill("● {n}", ...)` from `s.running`, used in both the tab bar (`tabs.rs:254`) and the overflow dropdown (`tabs.rs:377`). |
| `am-app/src/app.rs:476-483` | `App::running_in(i)` already filters `a.state == AgentState::Active` (used for close-tab confirmation). |
| `am-app/src/engine_backend.rs:833-866, 1048-1051` and `am-app/src/app.rs:518-526` | Background tabs do receive live `EngineEvent::Floor` snapshots (`apply_floor` saves `self.tabs[i].snap = Some(snap)` for `i != self.active`). Live visual refresh on an unselected tab in the running app is **[U]** until manual check. |
| Known limit (unchanged in M23a) | An agent waiting at a permission prompt on a screen provider drops to `Idle` after `screen_quiet` (`runtime.rs:1106,1135`); on Claude it stays `Active` until `interrupt_idle` (60 s). |

### 3.2 Design

- **Working predicate** (pure helper in `am-app/src/screens/tabs.rs` or `app/state.rs`):
  - `pub(crate) fn floor_is_working(f: &FloorSnapshot) -> bool`: true iff any non-archived agent (regular, lead, temp, or meeting assistant) has `a.state == AgentState::Active`.
  - Otherwise **idle** (stopped, paused, and future sleeping agents are idle, never counted as failed).
- **3 s hold against flicker** (`pub(crate) const TAB_WORKING_HOLD: Duration = Duration::from_secs(3)`):
  - Add two fields to `Tab` (`am-app/src/app/state.rs:552`):
    - `pub working_now: bool` (false at init)
    - `pub working_hold_until: Option<Instant>` (None at init)
  - Pure method `Tab::observe_working(&mut self, working: bool, now: Instant)`:
    - If `working`: `self.working_now = true; self.working_hold_until = None;`
    - Else if `self.working_now`: `self.working_now = false; self.working_hold_until = Some(now + TAB_WORKING_HOLD);` (starts the 3 s hold on the exact `working -> idle` edge, regardless of how long the turn ran).
    - Else: if `self.working_hold_until.is_some_and(|u| now >= u)`, clear it to `None`.
  - Pure method `Tab::is_working_at(&self, now: Instant) -> bool`:
    - `self.working_now || self.working_hold_until.is_some_and(|u| now < u)`.
  - Call `self.tabs[i].observe_working(floor_is_working(&snap), Instant::now())` inside `App::apply_floor` (`app.rs:518`, covers BOTH active and background tabs).
  - On `Message::Tick` (`app/update/tick.rs`, every 66 ms), expire any `working_hold_until <= now` across all tabs so the tab switches from `working` to `idle` promptly when the 3 s hold finishes.
- **Tab rendering** (`am-app/src/screens/tabs.rs`):
  - Replace the `"● n"` pill in `badges()` (`tabs.rs:141-150`) with the Designer's working/idle mark from `folder-tabs-m23a.html` (default until mockup finalizes exact copy/dot: `"● working"` in `t.state_active` / `t.state_active_weak`, `"○ idle"` in `t.text_faint` / `t.bg_raised`).
  - **No pop-up** on the status pill (no tooltip or dropdown popover added).
  - Keep all other marks intact: `"starting…"` when `!tab.ready`, recording pill when `app.records_in(i)`, combined failed/question/unread badge (`combine_notifications`), and the pinned `✕` close button.
  - Confirm `failed` count in `tabs.rs:112-120` still counts only `a.queue.failed > 0 || a.queue.pause == QueuePause::AfterFailure || !matches!(a.health, Health::Ok | Health::LoginChecking)` (so idle, stopped, paused-by-user, paused-after-cancel, and future sleeping agents are never marked failed).
  - Adjust `tab_title_max_chars` (`tabs.rs:97-103`) if `"working"` is wider than `"● 2"`, so the close button `✕` is never clipped inside `TAB_W` (190 px).

---

## 4. M23.7 (Cancel Button) + AMN-67 (Re-queue Bug)

### 4.1 Confirmed Causes in Code and Logs

| Where | Confirmed fact |
|---|---|
| `am-engine/src/api.rs:407`, `am-core/src/queue.rs:457-467` | `QueueCancel` cancels only `Queued` or `Failed` items (`Delivering` is refused). There is no `CancelTurn` command. |
| `am-engine/src/queue.rs:892-930` | `interrupt_for_forced` hard-codes `b"\x1b"` for `MidTurnInput::Interrupt` Steer only. `ProviderSetting` (`provider_registry.rs:24-59`) and `Spec` (`provider_registry.rs:111-139`) have no `cancel_key` or `cancel_verified`. `parse_send_key` (`provider_registry.rs:62-74`) does not parse `ctrl+<key>`. |
| `am-engine/src/runtime.rs:1194-1226` | `Runtime::recover_interrupted` waits `cfg.interrupt_idle` (60 s, `api.rs:129`) when a telemetry provider has no `Stop` hook, then calls `finish_turn_interrupted()` and re-queues the turn's inbox messages at the front: `self.queue.add_forced(QueueItem::messages(QueueSource::Agent, ids), true)` (`runtime.rs:1221-1222`). |
| `am-engine/src/runtime.rs:1154-1182` | On screen providers, a cancelled turn falls into normal `detect_quiet_state` -> `TurnEdge::End { end: "stop" }` and files its messages in `inbox/.done/` (`out.done_ids`), losing the fact that it was interrupted. |
| `am-engine/src/composer.rs:299-327`, `am-core/src/queue.rs:552-556`, `am-app/src/screens/composer.rs:578-584` | `steer_refusal` rejects Steer whenever `queue.blocks_all()` is true (every `PauseKind` except `Constrain`). A normal `PauseKind::User` after cancel would therefore block Steer (`G16`). |
| **AMN-67 — CONFIRMED in `.agentmonitor` logs** (not inferred) | Checked `.agentmonitor/log.jsonl`, `.agentmonitor/agents/lead/activity.jsonl` (seq 1872–1900, turns 508–516), and `.agentmonitor/agents/lead/.telemetry/events.jsonl` on 2026-12-17 `07:31:23Z`–`07:39:39Z`:<br>1. At `07:31:23.894Z`, `lead` received app message `2026-12-17T07-31-23-891Z-6440c39fef99` (`source: "app"`, item `q-3eae67e60f`).<br>2. Claude fired `UserPromptSubmit` (`07:31:24.591Z`) and `statusline` (`07:31:25.502Z`, `five_hour.used_percentage: 100`), then emitted **no `Stop` hook**.<br>3. Every ~61 s (`ms: 60908..60994` = `interrupt_idle` 60 s + tick/submit), `recover_interrupted` ended the turn with `end: "interrupted"`, `tokens: 0`, `tools: 0`, and re-queued the same message ID as `QueueSource::Agent` — visibly flipping `source` from `"app"` (turn 508) to `"agent"` (turns 509–516, `q-bfa7c86d5d`..`q-f2f89854fe`), retyping the same message 9 times until the 5h window reset at `07:40:00Z`.<br>*Second clause of AMN-67 ("limit-check notes every 5 min for a temp whose work is done"):* `log.jsonl` confirms temp `m11-fix3` was paused by its Antigravity limit from `06:04:03Z` until `10:39:19Z` before it could send `act: "done"` at `10:39:37Z`; the engine had no signal it was finished. The 5-minute limit-check note (`limits.rs`) is separate from `recover_interrupted` and is **not** changed in M23a (see OQ5). |

### 4.2 Per-Provider Cancel Key & Untested Providers

Extend `parse_send_key` in `am-engine/src/provider_registry.rs:62-83` (or add `parse_key_spec` / `key_spec_text`) to support `esc` (`0x1b`), `ctrl+<a..z>` (`0x01..0x1a`, e.g. `ctrl+c` = `0x03`), `alt+<k>`, `"none"`/`"off"` (explicitly disabled -> empty bytes), and literal text.

Add to `ProviderSetting` (`#[serde(default, skip_serializing_if = "String::is_empty")]`):
- `pub cancel_key: String` (`"cancelKey"` in `app.json`). Empty = built-in default. `"none"` = explicitly disabled. Any other valid key string = user override (also enables the Cancel button for that provider even if its built-in key was untested).

Add to `Spec` (`provider_registry.rs`), `Provider` trait (`provider.rs`), and `ProviderInfo` (`provider_registry.rs`):
- `Spec`: `cancel_key: &'static [u8]`, `cancel_verified: bool`.
- `Provider` trait: `fn cancel_key(&self) -> Vec<u8>` and `fn cancel_supported(&self) -> bool`.
- `ProviderInfo`: `pub cancel_key: String`, `pub cancel_verified: bool`, `pub cancel_enabled: bool`.

| Provider | Built-in `cancel_key` | Verified status | Button enabled by default | Notes |
|---|---|---|---|---|
| `claude` | `"esc"` (`0x1b`) | **Verified** (G4, Claude 2.1.352) | **Yes** | Stops running command in <1 s, prints `"Interrupted"`; no `Stop` hook. |
| `antigravity` (`agy`) | `"esc"` (`0x1b`) | **Verified** (G4, agy 1.6.0) | **Yes** | Stops running command, prints `"Interrupted"`. Two Esc at idle opens `"Rewind Conversation"`. |
| `opencode` | `"esc"` (`0x1b`) **[U]** | **Untested** (probe failed 3x, G4) | **No** (until `M23a-S01` passes) | Screen shows `"esc interrupt"` (`provider_screen.rs:131`). |
| `opencode-go` | `"esc"` (`0x1b`) **[U]** | **Untested** | **No** (until `M23a-S01` passes) | Same `opencode mini` binary. |
| `gemini` | `"esc"` (`0x1b`) **[U]** | **Untested** (G4) | **No** (until `M23a-S01` passes) | Screen shows `"esc to cancel"` (`provider_screen.rs:121`). |
| `codex` | `"esc"` (`0x1b`) **[U]** | **Untested** (not installed, G4) | **No** (until `M23a-S01` passes) | Screen marker `"esc to interrupt"` (`provider_screen.rs:145`). |
| `cursor` | `"ctrl+c"` (`0x03`) **[U]** | **Untested** (not installed, G4) | **No** (until `M23a-S01` passes) | Screen marker `"ctrl+c to stop"` / `"esc to stop"` (`provider_screen.rs:154`). |
| `custom` | `""` | User setting | **No** (on if user sets `cancel_key`) | Generic CLI; user configures in Providers settings. |

**Short key-test task (`M23a-S01`):** Before finalizing `SPECS`, run a 10–15 minute scratch-folder probe on every installed untested CLI (`opencode`/`opencode-go`, `gemini`, `codex`, `cursor`) plus check `Ctrl+U` on Claude and agy:
1. Start a short real turn (e.g. a 10 s command), send the candidate key once, record whether it stops, how fast, and the screen text.
2. Press the key ~0.5 s after Enter to check if prompt text returns to the input box; if it does, test whether `Ctrl+U` clears it cleanly.
3. Press the key twice at idle to check for modal dialogs (like agy's Rewind).
4. Press the key on a permission prompt (if reachable) to confirm refusal/behavior.
5. Write results to `app/docs/spike-cancel-keys.md`. Flip `cancel_verified: true` in `SPECS` only for providers that pass.

### 4.3 Engine Cancel State Machine (`am-engine/src/cancel.rs`)

Keep the cancel state out of `floor.rs` and `runtime.rs` (`architecture.md` section 6): add a new module `am-engine/src/cancel.rs` with `pub(crate) struct Cancels` held by `Floor`.

**Commands & events (`am-engine/src/api.rs`):**
- `EngineCommand::CancelTurn(String)` — request a single cancel key press for the running turn of `agent`.
- `EngineCommand::ResendCancelled { agent: String, item: String }` — re-queue a cancelled prompt or message batch and lift `PauseKind::Cancelled` (Decision 5: "Send again").
- `ComposerEvent`:
  - `TurnCancelled { agent: String, item: Option<String>, can_resend: bool, input_warning: Option<String> }`
  - `CancelRefused { agent: String, reason: String }`
  - `CancelFailed { agent: String, reason: String }`
- `AgentView`: add `#[serde(default)] pub cancelling: bool`.
- `EventKind` (`am-core/src/eventlog.rs`): add `EventKind::Cancel` (mapped `Tap::NotShown` in `activity.rs:34` because `TurnEdge::End { end: "interrupted" }` already writes the `turn-end` record to `activity.jsonl`).
- `EngineConfig` (`am-engine/src/api.rs`): add tunable timeouts so tests can shorten them:
  - `pub cancel_settle: Duration` (default `300 ms`)
  - `pub cancel_quiet: Duration` (default `700 ms`)
  - `pub cancel_timeout: Duration` (default `10 s`)

**Step-by-step flow for `CancelTurn(agent)`:**

1. **Pre-flight checks (refuse with `CancelRefused`, write zero bytes):**
   - Unknown or archived agent, or no alive PTY session (`!rt.alive()`).
   - Provider `!cancel_supported()` or empty `cancel_key()` -> `"cancel is not enabled for <provider>; configure a cancel key in Providers settings"`.
   - Already cancelling (`self.cancels.is_pending(agent)`) -> ignore / refuse (prevents double-press).
   - Not working (`rt.state != AgentState::Active` and `!session.inject_pending()`) -> `"agent is already idle"`.
   - Read live screen (`let screen = session.text()`):
     - If `provider.at_permission_prompt(&screen)` -> `"a permission or dialog prompt is waiting in the terminal; answer or reject it there"`.
     - If `provider_screen::is_modal_dialog(&rec.provider, &screen)` (includes `"rewind conversation"` for Antigravity) -> `"a dialog is open in the terminal; close it there"`.
2. **Pre-Enter paste in flight (`session.inject_pending()`):**
   - Call `session.inject_abort()` (`am-term/src/session.rs:350`) and clear the input box / mark the `Delivering` item `ItemState::Cancelled` without pressing Esc (the turn has not even started yet).
3. **Press the key ONCE (`CancelPhase::WaitingEnd`):**
   - Record snapshot in `Cancels`: `item_id`, `kind`, `source`, `message_ids` (from `in_flight` + `carried_done`), `snippet` (first ~24 chars of the prompt if any, to spot restored text), `sent_at = Instant::now()`.
   - Write `&key_bytes` **once** via `session.write_raw(&key_bytes)`. Clear `rt.interrupt_sent = None`.
   - Log `EventKind::Cancel` `{ "phase": "sent", "provider": ..., "key": ..., "item": ... }`.
   - Emit updated `FloorView` (`cancelling: true`).
4. **How the app knows the turn ended after a cancel (Claude sends NO `Stop` hook):**
   - While `self.cancels.is_pending(id)`, `Floor::update_runtime` **always** reads `session.text()` on every tick, **including for telemetry providers (Claude)** (today `runtime.rs:562` skips `session.text()` when `!quiet_mode`).
   - Turn end is confirmed when ANY of these holds:
     1. **Telemetry `Stop` hook** arrived (`Telemetry::Stop`) — instant confirmation (still routed through cancel finalize so `end: "interrupted"` and cancel pause apply, not normal `"stop"`!).
     2. **Screen confirmation (primary fast path for Claude & screen providers):** `elapsed >= cfg.cancel_settle` (300 ms) **AND** `screen_state != ScreenState::Busy` **AND** `session.since_output().is_none_or(|d| d >= cfg.cancel_quiet)` (700 ms) **AND** (`screen_state == ScreenState::Ready` **OR** `provider_screen::shows_interrupted(provider, &screen)` matching `"interrupted"` / `"request cancelled"` / `"cancelled by user"` in the bottom rows).
     3. **Generic / custom providers (no verified screen markers):** `elapsed >= cfg.cancel_settle` AND `session.since_output().is_none_or(|d| d >= cfg.quiet)`.
     4. **`PostToolUseFailure` with `extra.interrupt == true`** (`provider.rs:186`): corroborated once `!Busy` and quiet for `cfg.cancel_quiet`.
   - **Timeout (`elapsed >= cfg.cancel_timeout`, 10 s):**
     - **NEVER send Esc a second time automatically** (protects agy against Rewind dialog).
     - Clear `Cancels` entry (`cancelling: false`), log `EventKind::Cancel` `{ "outcome": "timeout" }`, emit `ComposerEvent::CancelFailed { agent, reason: "the agent did not stop within 10 s; check its terminal" }`.
5. **Esc side-effect check — leftover prompt text in the input box (`CancelPhase::ClearingInput`):**
   - Confirmed in G4: pressing Esc ~0.6 s after Enter on Claude cancels the turn and **puts the prompt text back into the CLI input box**.
   - Add pure helper `provider_screen::input_box_has_text(provider: &str, screen: &str, cancelled_snippet: Option<&str>) -> InputBoxCheck` (`Empty` | `HasText` | `Unknown`) in `am-engine/src/provider_screen.rs`:
     - Inspects the prompt line (`❯ ...` / `> ...`) inside the bottom `INPUT_BOX_ROWS`.
     - `HasText` if the prompt line contains `cancelled_snippet` (when non-empty), a paste placeholder (`[pasted text` / `<pasted_content`), or non-placeholder text (excluding bare `❯`/`>` and known idle placeholders like `try "` / `type your message` / `ask anything` **[U]**).
     - `Empty` if bare prompt or known idle placeholder. `Unknown` if no prompt row is recognised.
   - When `WaitingEnd` confirms turn end:
     - If `Empty` (or `Unknown` for generic providers with no markers): finalize immediately.
     - If `HasText`:
       - If `provider.clear_input_keys()` is `Some(keys)` (e.g. `Ctrl+U`, `0x15` **[U]** for multiline paste; verified in `M23a-S01`), send it **once**, wait `cfg.cancel_settle` (300 ms), and re-read `session.text()` once.
       - If still `HasText` after that single clear attempt (or `clear_input_keys()` is `None`): set `rt` dirty-input guard (`cancels.mark_input_dirty(id, snippet)`), finalize with `input_warning: Some("Leftover text is still in the terminal input box — clear it in the terminal before sending.")`.
   - **Queue delivery guard (`can_deliver`, `queue.rs:590`):**
     - If `self.cancels.has_dirty_input(id)`: re-read `session.text()`. If `input_box_has_text(...) == Empty`, clear the dirty flag and allow delivery; if still `HasText`, `can_deliver` returns `false` so the next prompt is never concatenated onto leftover text!
6. **Finalizing a confirmed cancel:**
   - Set `rt.state = AgentState::Idle`, `rt.last_active = Some(now_iso())`, `rt.turn_saw_busy = false`.
   - Emit `TurnEdge::End { at: now_iso(), end: "interrupted" }` -> `activity.rs:733` records `turn-end` with `"end": "interrupted"`.
   - **Do NOT re-queue messages:**
     - Take `in_flight` and `carried_done`.
     - If `in_flight` was unproven (`!proven`), mark its queue item `ItemState::Cancelled` (never `Failed` or `Queued`).
     - File all `message_ids` via a new helper `Floor::file_cancelled(id, &ids)` (calls `message::mark_inbox_cancelled` + `index_status(..., DeliveryStatus::Cancelled)` + `emit_post` if linked to chat — exact same logic as `queue.rs:307-317`). Filing them ensures `reconcile_inbox` (`queue.rs:445`) can **never** re-queue them later or after restart.
   - **Pause queue with `PauseKind::Cancelled`:**
     - Add `PauseKind::Cancelled` (`"cancelled"`) to `am-core/src/queue.rs:81` (ordered after `User`).
     - Call `self.pause_add(id, PauseKind::Cancelled, Some("turn cancelled".into()), None)` (logs `EventKind::Pause` with `"reason": "cancelled"`).
   - Log `EventKind::Cancel` `{ "outcome": "cancelled", "item": ..., "messages": ... }`.
   - Emit `ComposerEvent::TurnCancelled { agent, item, can_resend, input_warning }` (`can_resend = true` for `QueueKind::Prompt` and `QueueKind::Messages`; `false` for `Brief`, `Clear`, `Meeting`, or turns with no queue item).

### 4.4 Fixing `recover_interrupted` & AMN-67 (`am-engine/src/runtime.rs:1194-1226`)

Change `Runtime::recover_interrupted` (`runtime.rs:1194-1226`):
- **Remove** lines 1220–1223 (`self.queue.add_forced(QueueItem::messages(QueueSource::Agent, ids), true)`).
- Instead, add `pub cancelled_ids: Vec<String>` to `TurnOutcome` (`runtime.rs:444`). When `recover_interrupted` fires:
  - Set `self.state = AgentState::Idle`, `self.last_active = Some(now_iso())`.
  - Push `TurnEdge::End { at: now_iso(), end: "interrupted" }`.
  - If `self.in_flight.as_ref().is_some_and(|f| f.proven)`, call `out.cancelled_ids.extend(self.finish_turn_interrupted())` and `out.qchanged = true`.
- In `Floor::finish_turn_effects` (`runtime.rs:681`): if `!out.cancelled_ids.is_empty()`, call `self.file_cancelled(id, &out.cancelled_ids)`.
- **How this fixes AMN-67:** When Claude hits 100% usage limit and emits no `Stop` hook, `recover_interrupted` transitions `lead` to `Idle` once after 60 s, logs `turn-end: interrupted`, files the message to `inbox/.cancelled/`, and **never re-queues it** — breaking the 61-second retyping loop completely.
- **Note on existing test:** `am-engine/tests/engine_extra.rs:791` (`interrupted_turn_without_stop_hook_returns_to_idle_and_is_woken_again`) tested the old re-queue path. Update it to assert that `m1` is **not** woken a second time and is filed as cancelled, while a new message `m2` wakes the agent normally.

### 4.5 Queue Pause After Cancel, Send/Steer Lift, and "Send again"

- **`am-core/src/queue.rs`:**
  - `PauseKind::Cancelled` (`name() -> "cancelled"`).
  - `Queue::blocks_all()` stays `any(|e| e.reason != PauseKind::Constrain)` -> `Cancelled` blocks automatic delivery of waiting items (agent mail, other queued prompts, missions, webhooks).
  - Add `Queue::blocks_steer(&self) -> bool`: `self.pause_reasons.iter().any(|e| !matches!(e.reason, PauseKind::Constrain | PauseKind::Cancelled))`.
  - `Queue::resume()` removes `User`, `DeliveryFailed`, **and `Cancelled`**.
- **Lifting `PauseKind::Cancelled` on user Send / Steer (`am-engine/src/composer.rs`, `queue.rs`):**
  - `Floor::steer_refusal` (`composer.rs:318`) uses `rt.queue.blocks_steer()` instead of `rt.queue.blocks_all()`, so a cancel-only pause never refuses Steer (`G16`).
  - When user `composer_send` (`finish_add` in `composer.rs:405`, both Send and Steer) or `queue_steer` (`queue.rs:257`) queues a user item and `rt.queue.has_pause(PauseKind::Cancelled)`, call `self.pause_remove(agent, PauseKind::Cancelled)` (logs `EventKind::Resume` with `"reason": "cancelled"`). Other pauses (`Limit`, `Budget`, `User`, `BreakerStop`, `DeliveryFailed`) stay untouched.
  - Non-user items (agent inbox messages, missions, webhooks, temp `done`) do **not** lift `PauseKind::Cancelled`; they wait for user Send, Steer, Send again, or Resume.
- **`EngineCommand::ResendCancelled { agent, item }` (`am-engine/src/cancel.rs`):**
  - Looks up `item` in `rt.queue.items`:
    - `QueueKind::Prompt`: clones `text` and any still-present `attachments` into a new `QueueItem::prompt(QueueSource::User, text)` and adds it to the queue.
    - `QueueKind::Messages`: restores each `mid` from `inbox/.cancelled/<mid>.json` back to `inbox/<mid>.json` (setting index status back to `WakePending`, updating chat post if linked) and queues a `QueueItem::messages(orig_source, mids)` (preserving original source!).
    - Any other kind or missing item -> `self.fault("queue.op_failed", ...)`.
  - Lifts `PauseKind::Cancelled` via `self.pause_remove(agent, PauseKind::Cancelled)` and emits `ComposerEvent::Queued`.

### 4.6 Frontend UI for M23.7 (aligned with `composer-m23a.html`)

- **Cancel button in `screens/composer.rs`:**
  - Placed in the `controls` group beside `Send|Steer` and `Send` (exact visual style from `composer-m23a.html`, e.g., danger/ghost `"■ Cancel"` or `"Cancelling…"`).
  - Shown in the agent composer (Floor docked, Floor drawer, Detail, popout); **not** shown in the Chat composer.
  - Enabled **only** when: `off.is_none()` AND `a.state == AgentState::Active` AND `!a.cancelling` AND provider `cancel_enabled` is true.
  - Disabled tooltip explains why:
    - `!cancel_enabled` -> `"Cancel key not tested for <provider> — configure in Providers settings"`
    - `a.cancelling` -> `"Cancelling the current turn…"`
    - `a.state != AgentState::Active` -> `"Agent is idle"`
  - Click emits `ComposerMsg::CancelTurn` -> `EngineCommand::CancelTurn(agent)`.
- **Composer notices (`screens/composer.rs:643-776`):**
  - On `ComposerNote::TurnCancelled { item, can_resend, input_warning }`: show notice `"Turn cancelled. Queue paused — Send, Steer, or Resume to continue."` (appending `input_warning` in warn/danger style if present) with buttons:
    - **`Send again`** (when `can_resend` and `item.is_some()`): sends `EngineCommand::ResendCancelled { agent, item }`.
    - **`Resume queue`** (when `q.pause == QueuePause::AfterCancel`): sends `EngineCommand::QueueResume(agent)`.
  - On `QueuePause::AfterCancel`: `steer_blocked()` (`composer.rs:578`) returns `None` so Steer stays enabled! When in Send mode, notice says `"Queue paused after cancel. Send or Steer lifts it; other items wait for Resume."` with a **`Resume queue`** button.
  - On `ComposerNote::CancelRefused` / `CancelFailed`: inline danger/warn notice under the box.
- **Providers screen (`screens/providers.rs`):**
  - Add a **"Cancel running turn"** field inside or directly below `steer_panel` (`providers.rs:648-721`):
    - Label `"Cancel key"`, text input (`ProvField::CancelKey`, mono font, placeholder `"none"`), hint `"Key sent once to cancel a running turn: esc, ctrl+c, alt+k, or none to disable. Saved with the provider (Save)."`
    - Verification tag on the row: `"verified"` (green) for `claude` and `antigravity` (plus any provider passing `M23a-S01`), `"unverified — button off by default"` (warn) for untested providers, `"custom"` for user-edited override.
- **Queue tab & Fleet (`screens/queue.rs`, `model/queue.rs`, `model/guard.rs`, `guard_map.rs`):**
  - Add `QueuePause::AfterCancel` and `PauseReason::Cancelled` (`"paused · cancelled"`).
  - Queue tab header for `QueuePause::AfterCancel`: `"Paused after cancel · Send, Steer, or Resume to continue"` (`t.warn`), with `▶ Resume queue` primary button.

---

## 5. Disjoint File Ownership & Parallel Schedule

Backend owns ONLY `am-core/**`, `am-engine/**`, and `app/docs/spike-cancel-keys.md`. Frontend owns ONLY `am-app/**`. Zero files overlap.

| Owner | Owned files (exact) |
|---|---|
| **Backend (`am-core`, `am-engine`)** | `app/docs/spike-cancel-keys.md` (new)<br>`app/crates/am-core/src/queue.rs`<br>`app/crates/am-core/src/eventlog.rs`<br>`app/crates/am-core/src/message.rs` (add `restore_cancelled_to_inbox` for Send again)<br>`app/crates/am-engine/src/cancel.rs` (new)<br>`app/crates/am-engine/src/lib.rs` (declare `mod cancel`)<br>`app/crates/am-engine/src/api.rs`<br>`app/crates/am-engine/src/provider.rs`<br>`app/crates/am-engine/src/provider_registry.rs`<br>`app/crates/am-engine/src/provider_screen.rs`<br>`app/crates/am-engine/src/runtime.rs`<br>`app/crates/am-engine/src/queue.rs`<br>`app/crates/am-engine/src/index.rs` (add `file_cancelled`)<br>`app/crates/am-engine/src/composer.rs`<br>`app/crates/am-engine/src/floor.rs` (minimal: hold `cancels: Cancels`, wire `CancelTurn` / `ResendCancelled` arms and `AgentView.cancelling`)<br>`app/crates/am-engine/src/activity.rs` (one `EventKind::Cancel => Tap::NotShown` arm)<br>`app/crates/am-engine/tests/engine_extra.rs` (update M3 test)<br>`app/crates/am-engine/tests/cancel_flow.rs` (new) |
| **Frontend (`am-app`)** | `app/crates/am-app/src/screens/composer.rs`<br>`app/crates/am-app/src/screens/chat.rs`<br>`app/crates/am-app/src/screens/tabs.rs`<br>`app/crates/am-app/src/screens/providers.rs`<br>`app/crates/am-app/src/screens/queue.rs`<br>`app/crates/am-app/src/app/state.rs`<br>`app/crates/am-app/src/app.rs` (minimal: call `observe_working` in `apply_floor`)<br>`app/crates/am-app/src/app/update/tick.rs`<br>`app/crates/am-app/src/app/update/composer.rs`<br>`app/crates/am-app/src/app/update/settings.rs`<br>`app/crates/am-app/src/composer.rs`<br>`app/crates/am-app/src/composer_map.rs`<br>`app/crates/am-app/src/guard_map.rs`<br>`app/crates/am-app/src/model.rs`<br>`app/crates/am-app/src/model/queue.rs`<br>`app/crates/am-app/src/model/guard.rs`<br>`app/crates/am-app/src/model/providers.rs`<br>`app/crates/am-app/src/engine_backend/map.rs`<br>`app/crates/am-app/src/engine_backend/providers.rs`<br>`app/crates/am-app/src/fake/backend.rs`, `fake/seed.rs`, `fake/sim_more.rs`, `fake/tests.rs` |

**How both work in parallel in one tree without breaking each other's builds:**
- **Stage 1 (parallel, independent builds):**
  - Backend uses `CARGO_TARGET_DIR=app\target-m23a-be` and runs `M23a-S01` (spike) then `M23a-B01`..`M23a-B05`, testing with `cargo test -p am-core -p am-engine`.
  - Frontend uses `CARGO_TARGET_DIR=app\target-m23a-fe` and builds `M23a-F01` (M23.4) + `M23a-F02` (M23.6) right away — neither touches any enum/struct modified by Backend.
  - *Coordination rule:* Backend lands enum/struct additions (`PauseKind::Cancelled`, `ProviderSetting.cancel_key`, `ComposerEvent` variants, `AgentView.cancelling`) in `M23a-B01` **after** Frontend confirms `F01+F02` tests pass (or Frontend expects those exact names and wires `F03+F04` immediately once `B01` is written).
- **Stage 2:** Frontend implements `M23a-F03` + `M23a-F04` against Backend's types and runs `cargo test -p am-app`.
- **Stage 3:** Tester (`M23a-T01`..`M23a-T04`) -> Reviewer (`M23a-R01`) -> Installer build (`package.ps1`).

---

## 6. Tasks per Owner

### Spike (Backend)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M23a-S01** | BE | Short cancel-key probe in a scratch folder on installed untested CLIs (`opencode`/`opencode-go`, `gemini`, `codex`, `cursor`) plus `Ctrl+U` restored-text clear check on Claude & agy. Write `app/docs/spike-cancel-keys.md`. | M23a.7b |

### Backend Tasks (`am-core`, `am-engine`)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M23a-B01** | BE | Core & API shapes: `PauseKind::Cancelled` + `Queue::blocks_steer()` + `Queue::resume()` update (`am-core/src/queue.rs`); `EventKind::Cancel` (`eventlog.rs`) + `activity.rs` `Tap::NotShown`; `message::restore_cancelled_to_inbox` (`message.rs`); `EngineCommand::{CancelTurn, ResendCancelled}`, `ComposerEvent::{TurnCancelled, CancelRefused, CancelFailed}`, `AgentView.cancelling`, `EngineConfig` cancel timeouts (`api.rs`). Unit tests for `PauseKind::Cancelled` serde, `blocks_all`, `blocks_steer`, `resume`. | M23a.7f, M23a.7g |
| **M23a-B02** | BE | Per-provider cancel key: `parse_key_spec` / `key_spec_text` with `ctrl+<a..z>` and `none` support; `ProviderSetting.cancel_key`, `Spec.{cancel_key, cancel_verified}`, `Provider::{cancel_key, cancel_supported}`, `ProviderInfo.{cancel_key, cancel_verified, cancel_enabled}` (`provider.rs`, `provider_registry.rs`). Apply `M23a-S01` verified results to `SPECS`. Unit tests incl. legacy `app.json` deserialization. | M23a.7a, M23a.7b |
| **M23a-B03** | BE | Screen helpers in `provider_screen.rs`: `shows_interrupted(provider, screen)`, `is_modal_dialog(provider, screen)` (`"rewind conversation"` for Antigravity), and `input_box_has_text(provider, screen, snippet)` (`Empty`/`HasText`/`Unknown`). Unit tests on Claude/agy/opencode screen fixtures. | M23a.7c, M23a.7e |
| **M23a-B04** | BE | Cancel state machine (`am-engine/src/cancel.rs`, `index.rs`, `floor.rs`, `composer.rs`, `queue.rs`, `runtime.rs`): `Cancels` struct; `CancelTurn` pre-flight guards (active, not cancelling, supported key, no permission/modal prompt, `inject_abort` if pre-Enter); single key press; screen-based fast turn-end confirmation even for Claude (`WaitingEnd`); leftover input box check + single `clear_input_keys` + dirty-input `can_deliver` gate; `file_cancelled` (no re-queue); `PauseKind::Cancelled` + Send/Steer lift (`steer_refusal` uses `blocks_steer()`); `ResendCancelled`. | M23a.7c, M23a.7d, M23a.7e, M23a.7f, M23a.7g, M23a.7h |
| **M23a-B05** | BE | Fix `recover_interrupted` (`runtime.rs:1194-1226`) + `TurnOutcome.cancelled_ids`: stop re-queuing messages on timeout, file them via `file_cancelled`, emit `TurnEdge::End { end: "interrupted" }`. Update `tests/engine_extra.rs:791` and add `tests/cancel_flow.rs` covering all M23.7 + AMN-67 flows. | AMN-67a, AMN-67b, M23a.7d |

### Frontend Tasks (`am-app`)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M23a-F01** | FE | M23.4 responsive composer toolbar: add `composer_toolbar` using `iced::widget::responsive(...).width(Fill).height(Shrink)` and `toolbar_wide_threshold` in `screens/composer.rs`; wire into `screens/composer.rs` (covers Floor docked, Floor drawer, Detail, popout) and `screens/chat.rs` (main Chat & Thread). Add headless layout tests at wide (900 px), medium (550 px), and narrow (300 px) widths verifying flush-right wide layout and zero clipping/overlap narrow layout. | M23a.4a, M23a.4b, M23a.4c |
| **M23a-F02** | FE | M23.6 folder tab idle/working: add `working_now` and `working_hold_until` + `observe_working` / `is_working_at` (3 s hold) to `Tab` (`app/state.rs`); call in `App::apply_floor` (`app.rs`) and expire on `Message::Tick` (`app/update/tick.rs`); replace `"● n"` pill in `screens/tabs.rs` with working/idle mark per `folder-tabs-m23a.html`, no pop-up, keeping starting/recording/notify/close intact. Unit tests for active/idle, temps included, background tab updates, 3 s hold timing, and non-failure of idle/paused agents. | M23a.6a, M23a.6b, M23a.6c, M23a.6d |
| **M23a-F03** | FE | Providers screen cancel key (`model.rs`, `model/providers.rs`, `engine_backend/providers.rs`, `app/state.rs`, `app/update/settings.rs`, `screens/providers.rs`, `fake/seed.rs`): add `cancel_key`, `cancel_verified`, `cancel_enabled` to `ProviderConfig`/`ProviderInfo`, `ProvField::CancelKey`, editable input + verification badge in `screens/providers.rs`, Save/Discard/Reset round-trip tests. | M23a.7a, M23a.7b |
| **M23a-F04** | FE | Composer Cancel button, cancel notices, Send again, and Queue pause wiring (`model.rs`, `model/queue.rs`, `model/guard.rs`, `guard_map.rs`, `composer.rs`, `composer_map.rs`, `engine_backend/map.rs`, `screens/composer.rs`, `screens/queue.rs`, `app/update/composer.rs`, `fake/backend.rs`, `fake/sim_more.rs`, `fake/tests.rs`): `QueuePause::AfterCancel`, `PauseReason::Cancelled`, `AgentInfo.cancelling`, `ComposerMsg::{CancelTurn, ResendCancelled}`, `ComposerNote::{TurnCancelled, CancelRefused, CancelFailed}`, Cancel button (disabled states + tooltips), `Send again` & `Resume queue` notice actions, Steer allowed during `AfterCancel`. UI + FakeBackend tests. | M23a.7b, M23a.7f, M23a.7g, M23a.7h |

### Verification Tasks (Tester & Reviewer)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M23a-T01** | TST | Automated suite (`am-core`, `am-engine` with `--test-threads=1`, `am-app`, workspace clippy). | All automated |
| **M23a-T02** | TST | Real-CLI cancel tests on Claude Code and Antigravity (mid-turn Esc, fast idle without Stop hook, Esc ~0.5 s after Enter leftover-text guard, Esc refused on permission prompt, no double-Esc Rewind on agy, Send again & Steer lifting pause). | M23a.7c–h |
| **M23a-T03** | TST | Real-app screenshots of M23.4 (Floor, Detail, popout, Chat at wide / medium / narrow widths) and M23.6 (working vs idle tabs + 3 s hold + background tab + close button). Report in `app/docs/test-report-m23a.md`. | M23a.4a–c, M23a.6a–d |
| **M23a-R01** | REV | Code review against `plan-m23a.md`, `architecture.md`, and acceptance criteria -> `app/docs/review-m23a.md`. | All |

---

## 7. Acceptance Criteria

| Code | Criterion | How verified |
|---|---|---|
| **M23a.4a** | Wide composer (Floor docked, Floor drawer, Detail, popout, Chat, Thread): tools sit flush left and Send/Steer/Cancel (or Post/Reply) sit flush right on one row with no dead gap on the right. | Headless layout unit test + **screenshot (wide)** |
| **M23a.4b** | Medium & narrow composer: wraps cleanly into today's M21.1 layout with zero clipping, crushing, or overlap; controls stay at full width. | Headless layout unit test (300/550/900 px) + **screenshots (medium, narrow)** |
| **M23a.4c** | Composer toolbar height shrinks to its content (does not steal terminal or chat vertical space via `responsive`). | Headless layout unit test + **screenshot** |
| **M23a.6a** | Folder tab shows **working** iff at least one non-archived agent (regular, lead, temp, or assistant) is `Active`; otherwise **idle** (replaces `"● n"`). Idle, stopped, or paused-after-cancel agents are not counted as failed. | Unit test in `tabs.rs` + **screenshot** |
| **M23a.6b** | Tab holds **working** for ~3 s after the last active agent finishes a turn, preventing flicker between back-to-back turns, then transitions to **idle**. | Unit test with deterministic `Instant` (`observe_working` / `is_working_at`) + manual observation |
| **M23a.6c** | Background tabs update their working/idle state live without being selected. | Unit test (`apply_floor` on inactive tab) + manual check |
| **M23a.6d** | Starting (`starting…`), recording, combined failed/question/unread badge, and pinned close (`✕`) button all remain visible and unclipped; no pop-up is added on the status mark. | Unit test (`tab_bar_and_overflow_render...`) + **screenshot** |
| **M23a.7a** | Each provider has an editable `cancelKey` in Providers settings (saved to `app.json`, survives restart, `Discard` and `Reset to defaults` work, legacy `app.json` loads with defaults); supports `esc`, `ctrl+<key>`, `alt+<key>`, `none`. | Unit tests in `provider_registry.rs`, `engine_backend`, `fake/tests.rs` |
| **M23a.7b** | Cancel button is enabled by default for verified providers (`claude`, `antigravity`, plus any passing `M23a-S01`) and **off** by default for untested providers and `custom` until verified or user-configured. Disabled when agent is idle, offline, or already cancelling. | Unit tests in `provider_registry.rs`, `am-app` |
| **M23a.7c** | Clicking Cancel sends the provider's cancel key **once**; on Claude (no `Stop` hook) and screen providers, the app confirms turn end via screen ready/interrupted + quiet (within ~1–2 s, not 60 s) and logs `turn-end: "interrupted"` in `activity.jsonl` and `EventKind::Cancel` in `log.jsonl`. Timeout (10 s) emits `CancelFailed` and **never** presses the key a second time. | Engine flow test (`cancel_flow.rs`) + **real CLI test (Claude & agy)** |
| **M23a.7d** | Cancelled turn's messages are **never** re-queued; inbox files move to `inbox/.cancelled/` (`DeliveryStatus::Cancelled`) so `reconcile_inbox` never re-delivers them. Unproven `Delivering` items become `Cancelled`. | Engine flow test (`cancel_flow.rs`) + **real CLI test** |
| **M23a.7e** | Esc side effects guarded: (1) Cancel is refused with zero bytes sent when a permission/trust/login or Rewind dialog is on screen; (2) double-click or timeout never sends a second Esc (no agy Rewind dialog); (3) leftover text in the CLI input box is detected after cancel, cleared once if supported + verified empty, or else blocks `can_deliver` and warns the user. | Unit tests (`provider_screen.rs`) + flow test (`cancel_flow.rs`) + **real CLI test (Claude 0.6 s after Enter & agy)** |
| **M23a.7f** | After a confirmed cancel, the queue pauses with `PauseKind::Cancelled` (`QueuePause::AfterCancel`). Queued items (agent mail, other prompts, missions) wait; user **Send** or **Steer** (or **Resume queue**) lifts `PauseKind::Cancelled` (without lifting other active pauses like `Limit`/`Budget`); Steer is NOT refused by `PauseKind::Cancelled`. | Unit tests (`am-core/queue.rs`) + flow test (`cancel_flow.rs`) + UI tests |
| **M23a.7g** | After a cancel, the composer offers **"Send again"** for cancelled `Prompt` and `Messages` turns; clicking it re-queues the prompt/messages once and lifts `PauseKind::Cancelled`. | Engine flow test (`cancel_flow.rs`) + FakeBackend UI test |
| **M23a.7h** | Cancel button is present in Floor (docked & drawer), Detail, and popout composers, and absent in Chat. | UI render / FakeBackend tests + **screenshot** |
| **AMN-67a** | `recover_interrupted` (`runtime.rs`) transitions a silent/stuck telemetry turn (e.g. Claude at 100% usage limit with no `Stop` hook) to `Idle`, logs `turn-end: "interrupted"`, files its inbox messages as cancelled, and **never** re-queues or retypes them. | Updated `engine_extra.rs` test + `cancel_flow.rs` |
| **AMN-67b** | After `recover_interrupted` returns the agent to `Idle`, a subsequent new message (`m2`) still wakes the agent normally. | Updated `engine_extra.rs` test |

---

## 8. Test Matrix (Unit vs Flow vs Real CLI / Screenshot)

| Kind | Where | What it proves |
|---|---|---|
| **Unit (`am-core`)** | `am-core/src/queue.rs`, `message.rs` | `PauseKind::Cancelled` ordering/serde, `blocks_all()` vs `blocks_steer()`, `resume()` lifts `Cancelled` but keeps `Limit`/`Budget`, `restore_cancelled_to_inbox`. |
| **Unit (`am-engine`)** | `provider_registry.rs`, `provider_screen.rs`, `cancel.rs` | `parse_key_spec` (`esc`, `ctrl+c`, `alt+m`, `none`), `cancel_supported` for verified vs untested vs user override, `shows_interrupted`, `is_modal_dialog` (Rewind), `input_box_has_text` (snippet / paste placeholder / idle placeholder). |
| **Flow (`am-engine`)** | `tests/cancel_flow.rs`, `tests/engine_extra.rs` (`--test-threads=1`) | Fake telemetry provider (no `Stop` hook) fast cancel via screen; screen provider cancel logs `interrupted` not `stop`; single-press guard; permission-prompt refusal; leftover input box blocks `can_deliver`; `PauseKind::Cancelled` holds agent mail while user Send/Steer lifts it; `ResendCancelled` restores prompt and messages; `recover_interrupted` never re-queues `m1` (AMN-67) while `m2` wakes normally. |
| **UI / Headless (`am-app`)** | `screens/composer.rs`, `screens/tabs.rs`, `fake/tests.rs`, `app/update/composer.rs` | `responsive` wide/medium/narrow bounds (flush right when wide, zero overlap/clip when narrow, shrink height); `Tab::observe_working` / 3 s hold / background tab / temp included / no failure on idle; Providers `cancelKey` save/discard/reset; Cancel button enable/disable states; `TurnCancelled` notice + `Send again` + Steer allowed on `AfterCancel`. |
| **Needs Real CLI** | `M23a-S01`, `M23a-T02` | Key test for `opencode`, `opencode-go`, `gemini`, `codex`, `cursor` (installed ones); Claude Code mid-turn Esc (no `Stop` hook, <2 s Idle); Claude Esc ~0.6 s after Enter (restored prompt text + `Ctrl+U` clear); agy mid-turn Esc (no Rewind dialog); Esc refused at a real permission prompt. |
| **Needs Screenshot** | `M23a-T03` | GPU-rendered layout of composer toolbar at wide (~1200 px), medium (~650 px), narrow (~350 px) in Floor, Detail, popout, and Chat; folder tab working vs idle pill + combined notify badge + pinned `✕` close button. |

---

## 9. Open Questions for the User

Each item has a recommended default. Unless you ask to change it, implementation proceeds on the recommended answer after your approval of the plan and mockups.

| # | Question | Recommended answer |
|---|---|---|
| **OQ1** | **Cancel button visibility for untested providers:** Hide the Cancel button or show it disabled with a tooltip ("Cancel key not verified — configure in Providers settings")? | **Show disabled with tooltip** so the button layout does not jump between agents and users can discover the Providers setting. |
| **OQ2** | **What "Send again" does:** Immediately re-queue the cancelled prompt/messages and lift the cancel pause, or only put the text back into the composer box to edit first? | **Re-queue immediately and lift the cancel pause** (matches Decision 5 "Send again" and works for both user prompts and agent message batches; users who want to edit a prompt first still have `↺ History` / `↑`). |
| **OQ3** | **Leftover text in the CLI input box after Esc:** Try `Ctrl+U` once automatically (and still verify empty before continuing), or never send a clear key automatically and always ask the user to clear it in the terminal? | **Try `Ctrl+U` once only on providers verified in `M23a-S01`, then verify the box is empty; otherwise block delivery and warn.** Prevents silent concatenation without risky unverified keystrokes. |
| **OQ4** | **Unrequested `recover_interrupted` (60 s timeout, e.g. AMN-67 or manual Esc in terminal):** Leave the queue running after filing the interrupted message as cancelled (so the next queued item or a later wake proceeds), or also pause the queue with `PauseKind::Cancelled`? | **Leave the queue running** (only an explicit user Cancel button click pauses the queue). On AMN-67, leaving it running once the limit resets lets the lead resume normal wakes without manual intervention, while never retyping the interrupted message. |
| **OQ5** | **Second clause of AMN-67 ("limit-check notes every 5 min for a temp whose work is done"):** Keep out of M23a (the temp `m11-fix3` was still alive and paused by limit before sending `done`), or also change the 5-minute limit-check note cadence? | **Keep out of M23a** — the 61 s retyping bug is fully fixed here; revisit limit-check note wording/cadence in M23c/M23d when sleep and handoff exist. |

---

## 10. Orchestrator review (lead, 2026-12-18) — these corrections override the sections above

Checked against the code and logs. The causes in sections 2.1, 3.1 and 4.1 hold. Four changes:

- **L1 (must) — AMN-67 must not lose the message.** Section 4.4 files the interrupted turn's messages as cancelled. In the AMN-67 case the CLI never answered (usage limit), so the lead would silently lose the message; after a user's Esc in the terminal the same would happen. Instead, for an interrupted turn the user did NOT cancel with the button: re-deliver its messages **at most once** (as today, front of the queue, original source kept, not `Agent`); a second interrupted turn with the same messages marks the item **Failed** ("turn ended twice without an answer", with the screen tail), so the existing failed-item rule (M16, pause or continue) applies and the messages stay in `inbox/`. The test in `engine_extra.rs:791` keeps its first re-wake and adds: no third typing, item Failed, a new message `m2` still wakes the agent. Only the Cancel button files messages as cancelled. OQ4 is replaced by this rule.
- **L2 — Cancel is refused while the running item is a Brief, Clear or Meeting item**, and the button is not shown for an agent with the meeting assistant duty (its own recovery handles failed turns; plan-m11). A cancel during a brief would leave the agent "brief unconfirmed".
- **L3 — Tab tooltip is allowed.** "No pop-up" means no notification window. A hover tooltip as in `folder-tabs-m23a.html` is fine; follow the mockup.
- **L4 — Order, no guessing at names:** Frontend does F01 and F02 first; F03 and F04 start only after Backend reports B01 and B02 written and `cargo check -p am-engine` passes. Backend tells lead; lead tells Frontend.

## 11. User approval (2026-12-18)

The user approved M23a ("milestone 23 approved") with the plan, section 10 and the mockups. Answers (the orchestrator's recommendations, accepted):
1. **Send again:** a cancelled user prompt goes back into the composer box to edit before sending; cancelled agent messages are re-queued at once. Either way the cancel pause is lifted. (Replaces OQ2.)
2. **User-set cancel key on an untested provider:** Cancel is enabled at once, marked "unverified" in Providers settings.
3. **Tab width:** 214 px (was 190).
4. **Idle tab:** shows the faint "idle" mark, as in the mockup.
5. **Narrow pane:** keep the "■ Cancel" label.
Planner defaults stand for OQ1 (disabled with tooltip), OQ3 (Ctrl+U once only where verified), OQ5 (out of M23a). OQ4 is replaced by section 10 L1.
