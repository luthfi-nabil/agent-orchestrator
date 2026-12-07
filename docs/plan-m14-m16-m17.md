# Milestones M14, M16 & M17: Queue Proof & Breaker Hardening, Prompt History, Queue Copy, Non-Blocking Failed Queue, and Tab Bar Polish

Card `AMN-9` (Planner). Written 2026-11-20 by the Planner. No user review gate: goes directly to Backend (`AMN-11`), Frontend (`AMN-12`), Tester (`AMN-13`), and Reviewer (`AMN-14`).

**Parallel Spike Hook — M14.3 (`AMN-10`)**: OpenCode / OpenCode Go quota investigation (`app/docs/spike-opencode-quota.md`) runs in parallel under `AMN-10`. If `AMN-10` identifies a compliant, non-API-key quota source (Feature 13), `AMN-11` may append an optional `M14.3` task in `am-engine/src/limits.rs` + `am-core/src/limits.rs` following that spike's recommendation; otherwise `opencode` and `opencode-go` remain `NotApplicable` (`"n/a"`) as documented.

---

## 1. Architecture Boundary & File-Size Rules (Mandatory)

Per `app/docs/architecture.md`:
1. **Layering**: `am-core` (pure data, rules, atomic JSON/file paths) -> `am-engine` (polling thread, PTY/screen/queue runtime) -> `am-app` (Iced UI). Never add `am-engine`/`am-app` deps to `am-core`.
2. **UI isolation**: `am-app/src/screens/*.rs` MUST NEVER import `am_engine` or `am_core` (only `crate::app`, `crate::model`, `crate::composer`, `crate::theme`, `crate::ui`). `am-app` MUST NEVER read or write floor files under `.agentmonitor/` directly — all floor persistence goes through `am-core` + `am-engine`.
3. **1,000-line file ceiling**: Several existing files are already near/over 1,000 lines (`runtime.rs` 1,233; `engine.rs` 1,155; `floor.rs` 1,017; `engine_backend.rs` 1,019; `api.rs` 974; `app.rs` 943). **Do not bloat them**:
   - Create **new** modules: `am-core/src/prompt_history.rs`, `am-engine/src/prompt_history.rs`, and `am-engine/src/submit_proof.rs` (extracting `screen_shows_submit`, `snippet_count`, `screen_proof`, and their unit tests out of `runtime.rs` so `runtime.rs` gets *smaller*).
   - Keep additions to `floor.rs`, `engine.rs`, `api.rs`, `engine_backend.rs`, and `app.rs` to thin one-line dispatch/delegation arms.
4. **Backwards compatibility**: Every new persisted field uses `#[serde(default)]` and loads cleanly from older `app.json` / `queue.json` / missing floor files.
5. **Private build target**: Developers and Tester must use `CARGO_TARGET_DIR=app\target-<purpose>` and delete it before reporting done (CLAUDE.md rule). Never commit.

---

## 2. Detailed Feature Specifications

### 2.1 M14.1 — Queue Submit-Proof + Antigravity `repeat` Circuit Breaker False Positives

#### Empirical Evidence (from `.agentmonitor/log.jsonl` & `agents/lead/activity.jsonl`, 2026-11-20)
- **Phantom 1.5 s turns tripping `repeat`**: On an idle Antigravity (`agy`) orchestrator, `activity.jsonl` recorded four consecutive turns of `1545 ms`, `1623 ms`, `1510 ms`, `1551 ms` (all `src: "screen"`, `by: "unknown"`, `tools: 0` — matching `EngineConfig::screen_quiet = 1500 ms` + one 50 ms tick), immediately followed by `breaker: repeat ("same end-of-turn screen output 5 turns in a row")`.
- **Cascading submit-proof failure**: The forced steer prompt `q-2e9612cdb9` and multiline wake prompts (`q-e0776d59eb`, `q-d5cb2915a6`) all failed after `16388–16480 ms` (`~300 ms paste + 2 × 8000 ms submit_timeout`) with `"no proof the prompt was submitted (hook, screen or acknowledgement) after 2 tries"`, **even while the agent actively ran the turn for 10.6 s afterwards**.

#### Root Causes

**Part A — Submit-proof misses (`am-engine/src/runtime.rs`, `am-engine/src/queue.rs`)**:
1. **Collapsed / horizontally-scrolled paste freezes `snippet_seen = false`**: `send_enter()` computes `f.snippet_seen` once before Enter by counting `f.snippet` (first 24 chars of line 1) in `session.full_text()`. When Antigravity or OpenCode collapses a multiline/long paste to `[Pasted text #1 +N lines]` or scrolls a single-line input box horizontally, `snippet_seen` is `false`. Then `screen_proof(false, ...)` returns `false` *forever*, ignoring both:
   - the CLI transitioning to `ScreenState::Busy` (`esc to cancel`, `Generating...`, `Working...`, `esc interrupt`), and
   - the prompt text subsequently expanding into the transcript history above the input box after Enter.
2. **Hardware `cursor_row` mismatch in TUI apps**: `screen_shows_submit` inspects only `snap.row_text(snap.cursor_row)`. Full-screen Ink/OpenTUI apps (`agy`, `opencode`) often park or hide the hardware cursor outside the input box while rendering a styled cursor inside it.
3. **Non-bracketed multiline paste race + retry resetting `baseline_bytes`**: When `bracketed_paste` is false (`am-term/src/keys.rs`), `\n` becomes `\r` during `inject_begin`, so line 1 starts executing *before* `send_enter` records `baseline_bytes`. Moreover, `retry_or_fail_submit` overwrites `f.baseline_bytes = session.output_bytes()`, discarding output that already happened after try 1.
4. **Premature `Idle` flip while unproven `in_flight` waits for proof**: `detect_quiet_state` flips `rt.state = Idle` and sets `out.turn_finished = true` after 1.5 s (`screen_quiet`) even while an unproven `in_flight` item is still within its 8 s `submit_timeout`.

**Part B — Antigravity `repeat` breaker false positives (`am-engine/src/runtime.rs`, `am-engine/src/breaker.rs`, `am-engine/src/provider_screen.rs`)**:
1. **Invisible PTY bytes trigger phantom 1.5 s turns**: In `detect_quiet_state`, `recently_out = screen_busy || session.since_output().is_some_and(|d| d < cfg.screen_quiet)`. Any cursor blink, focus/CSI sequence, resize, or footer repaint on an already-`Ready` idle screen resets `since_output()` -> transitions `Idle -> Active` -> 1.5 s later transitions `Active -> Idle` -> sets `out.turn_finished = true` -> feeds `on_turn_finished_screen`.
2. **`on_turn_finished_screen` hashes static input-box & footer chrome**: `breaker.rs` takes the last 6 non-empty lines of `session.text()`. On `agy`/`opencode`/`claude`, the bottom 4+ lines are always static chrome (`────`, `>`, `────`, `? for shortcuts · Gemini 4 Argon · medium`), so idle redraws or short outputs hash identically every time.
3. **Non-substantive screen flips increment `turn_text_streak`**: Screen-mode turns where `ScreenState::Busy` was never seen, no `in_flight` prompt was proven, and transcript content above the input box did not change are indistinguishable from genuine repeated turns.

#### Concrete Fixes

1. **New module `am-engine/src/submit_proof.rs`** (move `snippet_count`, `screen_proof`, `screen_shows_submit` + existing tests out of `runtime.rs`):
   - Extend `InFlight` in `runtime.rs` with:
     - `pub paste_baseline_bytes: u64` (captured at `inject_begin` in `try_deliver`, **never** overwritten on retry).
     - `pub was_busy_before: bool` (true when `provider.screen_state(&pre_screen) == ScreenState::Busy` or `steer_method == Some("join")`).
     - `pub history_before: usize` (occurrences of `snippet` in `provider_screen::transcript_text(provider, &full_text)` before paste).
     - `pub screen_before: String` (visible screen text before paste, for change detection).
     - `pub had_steer_hold_before: bool` (whether `sending to agent...` / `press up to edit queued messages` / `alt+m to send immediately` was already on screen before paste).
   - Pure proof evaluator `pub(crate) fn evaluate_screen_proof(ctx: &ScreenProofCtx) -> bool` supporting four clean, false-positive-safe paths (for `caps.screen_detection` providers vs generic shells):
     1. **Busy-transition proof** (`caps.screen_detection && !was_busy_before`): `output_bytes > paste_baseline_bytes` AND `screen_state == ScreenState::Busy`. (Never fires on a `join` Steer because `was_busy_before == true`.)
     2. **Transcript-history appearance proof** (`caps.screen_detection`): `output_bytes > paste_baseline_bytes` AND `!snippet.is_empty()` AND `snippet_count(&transcript_above_input, &snippet) > history_before`. Works even when the input box collapsed `[Pasted text #1]` or scrolled horizontally before Enter!
     3. **Steer-join proof** (`caps.screen_detection && was_busy_before`): `output_bytes > paste_baseline_bytes` AND (`(!had_steer_hold_before && has_steer_hold_marker(&screen))` OR `snippet_count(&transcript_above_input, &snippet) > history_before`).
     4. **Classic input-cleared proof** (generic / non-screen CLIs and fallback): `output_bytes > baseline_bytes && snippet_seen && !snippet.is_empty() && !input_area_contains_snippet` (for non-screen CLIs, `input_area` is `snap.row_text(snap.cursor_row)`; for screen CLIs, the bottom `INPUT_BOX_ROWS` rows).
   - **R1 safety invariant preserved**: A collapsed `[Pasted text #1]` sitting unsent in a `Ready` input box has `screen_state == Ready`, `snippet_seen == false`, and `history_count == history_before` -> `evaluate_screen_proof` returns `false`!
   - In `retry_or_fail_submit`: keep `paste_baseline_bytes` intact; only update `f.at` and `f.retried = true` (do not discard post-paste output evidence).

2. **Transcript extraction & busy markers in `am-engine/src/provider_screen.rs`**:
   - Add pure helper `pub fn transcript_tail(provider: &str, screen: &str, max_lines: usize) -> String`:
     - Strips trailing input-box and footer chrome rows (for providers with `markers.verified || !markers.ready.is_empty()`): removes bottom lines matching ready markers (`? for shortcuts`, `ctrl+p commands`, `type your message`, `add a follow-up`), pure horizontal rule lines (all `─━═-_`), bare prompt lines (`>`, `❯`, `›`, `┃`, `╹...`), and model/status footer lines; then takes the last `max_lines` (default `10`) non-empty content lines.
     - For generic/unverified CLIs (`cmd.exe`, custom shells) where `markers.ready.is_empty()`, preserves existing behavior (last `max_lines` non-empty lines) so `guardrails_extra.rs` (`FIXED_SCREEN_SAMPLE`) continues passing unchanged.
   - Add pure helper `pub fn has_steer_hold_marker(screen: &str) -> bool` checking bottom `TAIL_ROWS` (case-insensitive) for `"sending to agent..."`, `"press up to edit queued messages"`, `"alt+m to send immediately"`.
   - Expand `markers_for("antigravity").busy` with safe active-turn markers: `"thinking..."`, `"sending to agent..."` (keep `"1 task(s)"` OUT because background daemons can show it while idle).

3. **Eliminate phantom 1.5 s turns in `am-engine/src/runtime.rs` & `am-engine/src/breaker.rs`**:
   - Add fields to `Runtime`:
     - `pub last_idle_screen: String` (visible `session.text()` snapshot when idle).
     - `pub last_idle_tail: String` (`transcript_tail` snapshot when idle).
     - `pub turn_saw_busy: bool` (true if `ScreenState::Busy` seen or a proven `in_flight` prompt ran during the active stretch).
   - Add `pub turn_substantive: bool` to `TurnOutcome` (default `false`; `Telemetry::Stop` always sets `turn_finished = true; turn_substantive = true;`).
   - In `Runtime::detect_quiet_state`:
     - While `self.in_flight.as_ref().is_some_and(|f| !f.proven)`: keep `self.state = AgentState::Active` and return early (do NOT prematurely flip to `Idle` or emit `turn_finished` during the 8 s submit-proof window!).
     - When `screen_mode` is true and `self.state == AgentState::Idle` and `!screen_busy` and `!recently_inj` and `self.in_flight.is_none()`:
       - Compute `tail = provider_screen::transcript_tail(provider.name(), screen)`.
       - If `st == ScreenState::Ready` and (`screen == self.last_idle_screen` || `tail == self.last_idle_tail`): **stay `Idle`**! Ignore raw ANSI/cursor/footer redraw bytes completely — zero phantom `TurnEdge::Start`/`End` and zero `turn_finished`!
     - While `Active`, if `screen_busy || self.in_flight.as_ref().is_some_and(|f| f.proven)`, set `self.turn_saw_busy = true`.
     - On `Active -> Idle` transition (`was_active` and quiet):
       - Compute `tail = provider_screen::transcript_tail(provider.name(), screen)`.
       - `let had_proven = self.in_flight.as_ref().is_some_and(|f| f.proven);`
       - `let content_changed = !tail.is_empty() && tail != self.last_idle_tail;`
       - `let substantive = had_proven || self.turn_saw_busy || (!screen_mode && content_changed);`
       - Update `self.last_idle_screen`, `self.last_idle_tail`, reset `self.turn_saw_busy = false`.
       - Set `out.turn_finished = true; out.turn_substantive = substantive;`.
   - In `Floor::apply_guard_turn_outcome` (`am-engine/src/guard.rs`):
     - Call `self.on_turn_finished_screen(id, &rec.provider)` ONLY when `out.turn_finished && out.turn_substantive`!
   - In `Floor::on_turn_finished_screen` (`am-engine/src/breaker.rs`):
     - Use `provider_screen::transcript_tail(provider, &screen, 10)` instead of raw bottom 6 lines. If empty, return without incrementing `repeat`.

---

### 2.2 M14.2 — Prompt History (Per-Agent & Chat Composer Recall, Persisted Across Restart)

#### Storage & Layout (`am-core`)
- **Paths (`am-core/src/layout.rs`)**:
  - `AgentLayout::prompt_history(&self) -> PathBuf` -> `<project>\.agentmonitor\agents\<id>\prompt-history.json`
  - `FloorLayout::chat_prompt_history(&self) -> PathBuf` -> `<project>\.agentmonitor\chat\prompt-history.json`
- **Data Model (`am-core/src/prompt_history.rs`, NEW)**:
  ```rust
  pub const PROMPT_HISTORY_CAP: usize = 200;

  #[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
  #[serde(rename_all = "camelCase", default)]
  pub struct PromptHistory {
      /// Sent prompts in chronological order (oldest first, newest last).
      pub entries: Vec<String>,
  }
  ```
- **Pure Rules**:
  - `PromptHistory::push(&mut self, text: &str) -> bool`:
    - `let trimmed = text.trim();` if `trimmed.is_empty()` return `false`.
    - Deduplicate (move-to-most-recent / `erasedups`): `self.entries.retain(|e| e != trimmed); self.entries.push(trimmed.to_owned());`.
    - Enforce cap: if `self.entries.len() > PROMPT_HISTORY_CAP`, drain oldest from front (`let drop = self.entries.len() - PROMPT_HISTORY_CAP; self.entries.drain(..drop);`).
    - Return `true`.
  - `PromptHistory::load(path: &Path) -> Result<Self>`: missing file returns `Ok(Self::default())`; reads JSON via `fsutil::read_json`.
  - `PromptHistory::save(&self, path: &Path) -> Result<()>`: atomic write via `fsutil::atomic_write_json`.
- **Recovery (`am-engine/src/recovery.rs`)**: Add `prompt-history.json` (per agent + chat) to `quarantine_corrupt` so a damaged file is safely quarantined instead of failing load.

#### Engine <-> UI Contract (`am-engine` <-> `am-app`)
- Target key convention (reuses `am-app`'s existing `CHAT_KEY = "chat"`):
  - An agent id (e.g. `"lead"`, `"api-dev"`) -> `layout.agent(id).prompt_history()`.
  - `"chat"` -> `layout.chat_prompt_history()`.
- **`am-engine/src/api.rs`**:
  - `EngineCommand::PromptHistoryLoad(String)` (target: agent id or `"chat"`).
  - `EngineEvent::PromptHistory { target: String, entries: Vec<String> }`.
- **`am-engine/src/prompt_history.rs` (NEW)**:
  - `Floor::prompt_history_load(&mut self, target: &str)`: loads from disk (or default empty on missing) and emits `EngineEvent::PromptHistory { target, entries }`.
  - `Floor::record_prompt_history(&mut self, target: &str, text: &str)`: loads/caches, calls `push(text)`, atomically saves, and emits `EngineEvent::PromptHistory { target, entries }`.
  - Call `record_prompt_history(agent, text)` in `Floor::finish_add` (`am-engine/src/composer.rs`) whenever `item.source == QueueSource::User && item.kind == QueueKind::Prompt` (covers both **Send** and **Steer**!).
  - Call `record_prompt_history("chat", &text)` in `Floor::chat_post` (`am-engine/src/chat.rs`) whenever the user posts in Chat (top-level or thread reply).
- **`am-app/src/bridge.rs`**:
  - Add `EngineEvent::PromptHistory { floor: FloorId, target: String, entries: Vec<String> }`.
  - Forward in `engine_backend.rs` `poll()` and implement in `fake/sim_more.rs` (with 2–3 seeded history entries for demo agents in `fake/seed.rs`).

#### Frontend Navigation, Multiline Rules & UX (`am-app`)
- **State (`am-app/src/composer.rs`)**:
  - On `ComposerUi`:
    - `pub history: HashMap<(FloorId, String), Vec<String>>` (oldest -> newest).
    - `pub history_requested: HashSet<(FloorId, String)>` (tracks lazy load per floor/target).
  - On `Draft`:
    - `pub history_idx: Option<usize>` (`None` = live draft; `Some(i)` = browsing `history[i]`).
    - `pub history_stash: Option<String>` (unsent draft text saved when entering history browsing).
    - `pub history_pristine: bool` (`true` while user has not edited or moved cursor inside a recalled multiline entry).
    - `pub history_open: bool` (compact recent-prompts picker popover).
  - Add `ComposerMsg` variants: `HistoryPrev`, `HistoryNext`, `HistoryToggle`, `HistoryPick(usize)`.
- **Lazy loading**:
  - Trigger `EngineCommand::PromptHistoryLoad(agent)` on `App::select(...)` (when not yet in `history_requested`) and `EngineCommand::PromptHistoryLoad("chat")` in `App::chat_ensure_loaded()`.
- **Keybinding Rules (Iced `0.14.0` `text_editor`)** in `screens/composer.rs` (and `screens/chat.rs`):
  - Precompute before `.key_binding(move |kp| ...)`:
    - `let cursor = draft.text.cursor();`
    - `let no_sel = cursor.selection.is_none();`
    - `let on_first_line = cursor.position.line == 0;`
    - `let on_last_line = cursor.position.line + 1 >= draft.text.line_count().max(1);`
    - `let browsing = draft.history_idx.is_some();`
    - `let pristine = draft.history_pristine;`
    - `let has_history = !hist.is_empty();`
  - **Up arrow (`Named::ArrowUp`)** when focused & no selection:
    - With `Alt` only (`kp.modifiers.alt() && !kp.modifiers.control() && !kp.modifiers.shift()`) -> always `HistoryPrev` (works from any line of a multiline draft!).
    - With no modifiers (`kp.modifiers.is_empty()`) AND `has_history` AND `(on_first_line || pristine)` -> `HistoryPrev`.
    - Otherwise -> `Binding::from_key_press(kp)` (normal multiline cursor movement up!).
  - **Down arrow (`Named::ArrowDown`)** when focused & no selection:
    - With `Alt` only -> always `HistoryNext`.
    - With no modifiers AND `browsing` AND `(on_last_line || pristine)` -> `HistoryNext`.
    - Otherwise -> `Binding::from_key_press(kp)` (normal multiline cursor movement down!).
- **Browsing State Machine (`Draft::history_prev` / `history_next` / `history_pick` in `am-app/src/composer.rs`)**:
  - `HistoryPrev`:
    - Empty history -> no-op.
    - `None` -> `stash = Some(self.text.text())`, `idx = Some(hist.len() - 1)`.
    - `Some(i)` -> `idx = Some(i.saturating_sub(1))`.
    - Set `self.text = Content::with_text(&hist[idx])`, `history_pristine = true`, `notice = None`.
  - `HistoryNext`:
    - `None` -> no-op.
    - `Some(i)` where `i + 1 < hist.len()` -> `idx = Some(i + 1)`, `self.text = Content::with_text(&hist[i + 1])`, `history_pristine = true`.
    - `Some(i)` where `i + 1 >= hist.len()` -> `idx = None`, restore `self.text = Content::with_text(&self.history_stash.take().unwrap_or_default())`, `history_pristine = false`.
  - On `ComposerMsg::Edit(action)`:
    - If `action.is_edit()` -> reset `history_idx = None; history_stash = None; history_pristine = false;` (user is now editing the text as a live draft).
    - If cursor move/click (`!action.is_edit()`) -> set `history_pristine = false` (so Up/Down moves inside a recalled multiline prompt until reaching line 0 / last line).
  - On `clear_after_send()`: reset `history_idx = None; history_stash = None; history_pristine = false; history_open = false;`.
  - **Compact History Popover**: Add a subtle `↺` (`History`) ghost button in the composer bottom-left bar (enabled when `!hist.is_empty()`); clicking toggles a scrollable list (newest first, capped to 220 px max height, styled identically to `draft.picker` in `screens/chat.rs`) where clicking an entry loads it via `HistoryPick(idx)` and closes the popover. Escape closes it.

---

### 2.3 M14.4 — Queue Item Copy Button

#### Full-Text Fidelity (`am-app/src/model/queue.rs` & `am-app/src/engine_backend/map.rs`)
- `QueueItem` in `am-app/src/model/queue.rs`:
  - Add `pub copy_text: Option<String>` (default `None`).
  - Add `pub fn copy_text(&self) -> &str { self.copy_text.as_deref().unwrap_or(&self.text) }`.
- In `am-app/src/engine_backend/map.rs` (`map_queue`):
  - For `QueueKind::Prompt | QueueKind::Brief`: `it.text` is already the **full untruncated prompt text** (while the UI row displays `ellipsize(&it.text, 110)`). Keep `copy_text: None` so `copy_text()` returns the full `it.text`.
  - For `QueueKind::Messages`: `it.text` is `None` (so `item.text` holds `"N message(s)"`). Construct `copy_text: Some(...)` by joining the full subject + body of each message in `it.message_ids` found in `index` (falling back to `None` if index has none).

#### UI & State (`am-app/src/screens/queue.rs`, `am-app/src/app/state.rs`, `am-app/src/app/update/queue.rs`)
- Add `Message::QueueCopy { agent: String, item: String }`.
- Add to `QueueUi`:
  - `pub copied: Option<(String, u64)>` (`(item_id, self.ticks)` for ~2 s `"Copied"` label feedback, ~30 ticks at 66 ms).
  - `pub last_copied: Option<String>` (records the exact string written to clipboard — enables deterministic verification in `FakeBackend` unit tests without depending on the OS clipboard).
- In `update_queue`:
  - Find `item` in `q.items`, `q.now`, or `q.history` for `agent`.
  - Extract `let text = it.copy_text().to_owned();`.
  - If `!text.is_empty()`: set `self.queue_ui.copied = Some((item, self.ticks))`, `self.queue_ui.last_copied = Some(text.clone())`, and return `iced::clipboard::write(text)`.
- In `screens/queue.rs`:
  - Widen `W_ACT` from `300.0` to `356.0` (and update `W_AGE_STATE_ACT` to `64.0 + 190.0 + 356.0 + 16.0` = `626.0`) so `[Retry] [Copy] [⤒] [▲] [▼] [Edit] [Cancel]` fit cleanly with zero clipping.
  - Render `Copy` (or `Copied` while active for `<= 30` ticks) on **every** open queue item — **Queued, Delivering, AND Failed** — and also on **History** rows (delivered/cancelled) so users can inspect or reuse any prompt.

---

### 2.4 M16 — Configurable Non-Blocking Failed Queue Items

#### Configuration & Persistence (`app.json`, App-Wide)
- **`am-core/src/appstate.rs` (`AppState`)**:
  ```rust
  /// M16: when true, a failed queue delivery stays marked Failed without pausing or blocking
  /// subsequent queued items. Default false (preserves Feature 12 pause-on-failure).
  #[serde(default, rename = "queueContinueOnFailure")]
  pub queue_continue_on_failure: bool,
  ```
- **`am-engine/src/api.rs` (`EngineConfig` & `AgentView`)**:
  - `EngineConfig`: add `pub queue_continue_on_failure: bool` (default `false`).
  - `AgentView`: add `pub queue_failed: usize` (number of open `ItemState::Failed` items in the agent's queue, populated in `Floor::view`).
- **`am-engine/src/engine.rs`**:
  - Mirror the exact pattern of `trust_folders`:
    - `Engine` holds `queue_continue_on_failure: AtomicBool`.
    - `Engine::start_with_state` reads `cfg.queue_continue_on_failure = state.queue_continue_on_failure;`.
    - `TabStore::save` **MUST** copy `disk.queue_continue_on_failure = self.state.queue_continue_on_failure;` onto the reloaded `disk` state before saving!
    - Expose `Engine::queue_continue_on_failure(&self) -> bool` and `Engine::set_queue_continue_on_failure(&self, on: bool)` (updates atomic, persists `app.json`, sends `Cmd::SetQueueContinueOnFailure(on)`).
    - In engine loop handling `Cmd::SetQueueContinueOnFailure(on)`:
      - Updates `cfg.queue_continue_on_failure = on`.
      - For every open `Floor`: updates `f.cfg.queue_continue_on_failure = on`, logs `EventKind::Settings` (`{"key": "queueContinueOnFailure", "value": on}`), and **when `on == true`**, clears any existing `PauseKind::DeliveryFailed` pause on each agent (via `f.pause_remove(&id, PauseKind::DeliveryFailed)`) so previously blocked queues immediately resume dispatching subsequent `Queued` items while leaving `Failed` items marked `Failed` (and leaving `User`/`Budget`/`Limit`/`Constrain`/`BreakerStop` pauses intact!).

#### Core Queue & Engine Delivery Semantics (`am-core/src/queue.rs`, `am-engine/src/queue.rs`, `am-engine/src/runtime.rs`)
1. **`am-core/src/queue.rs`**:
   - Add `pub fn failed_count(&self) -> usize` counting `ItemState::Failed`.
   - Add `pub fn next_deliverable_with(&self, skip_failed: bool, allow: impl Fn(&QueueItem) -> bool) -> Option<&QueueItem>`:
     - Returns `None` if `self.blocks_all()` or any item is `ItemState::Delivering` (preserves one-item-per-turn invariant).
     - Forced (`Delivery::Now && ItemState::Queued`) items still go first.
     - Iterates open items:
       - `ItemState::Failed`: if `skip_failed` -> `continue`, else -> `return None`.
       - `ItemState::Queued`: if `!constrained || allow(i)` -> `return Some(i)`.
       - Any other state -> `return None`.
   - Keep `next_deliverable()` and `next_deliverable_where(allow)` calling `next_deliverable_with(false, allow)` (100% backwards-compatible).
2. **`am-engine/src/queue.rs` & `runtime.rs`**:
   - `Runtime::fail(&mut self, reason: &str, pause_on_failure: bool) -> Option<Value>`:
     - Always calls `self.queue.mark_failed(&f.item_id, reason)` and resets `self.state = AgentState::Idle`.
     - Calls `self.queue.pause(Some(reason.to_owned()))` **only when `pause_on_failure` is `true`**.
     - Includes `"paused": pause_on_failure` in the returned `submit_logs` JSON; `finish_turn_effects` emits `EventKind::Pause` only when `data["paused"] == true` (still emits `EventKind::QueueFail`, `EventKind::Submit`, and `self.fault("queue.delivery_failed", ...)`).
   - `Floor::try_deliver` write-error path (`inject_begin` `Err`): only calls `rt.queue.pause(...)` when `!self.cfg.queue_continue_on_failure`.
   - `Floor::can_deliver` & `Floor::try_deliver`: call `rt.queue.next_deliverable_with(self.cfg.queue_continue_on_failure, |i| held.allows(i))`.
   - `Floor::queue_resume`: auto-retry `Failed` items **only** when `had_failed` (`PauseKind::DeliveryFailed` was set) OR `!self.cfg.queue_continue_on_failure`. In non-blocking mode, manually pausing and resuming a queue (`PauseKind::User`) must NOT silently auto-retry failed items!
   - `Floor::queue_retry`: retries the targeted failed item (`rt.queue.retry(item)`). When `!self.cfg.queue_continue_on_failure`, calls `rt.queue.resume()` as before; when `self.cfg.queue_continue_on_failure`, calls `rt.queue.remove_pause(PauseKind::DeliveryFailed)` so an explicit `PauseKind::User` is preserved.

#### Frontend Bridge, Model & UI (`am-app`)
- **`am-app/src/bridge.rs`**:
  - Add `fn queue_continue_on_failure(&self) -> bool { false }` and `fn set_queue_continue_on_failure(&mut self, _on: bool) {}` to `Backend` trait.
  - Implement in `EngineBackend` (delegating to `self.engine`) and `FakeBackend` (in-memory bool, wired into `q_step` so when enabled, `q_step` picks the first `QueueState::Queued` item skipping `Failed` items and does not set `QueuePause::AfterFailure` on failure).
- **`am-app/src/model/queue.rs` (`QueueSummary`)**:
  - Add `pub failed: u32` to `QueueSummary` (computed in `QueueView::summary()` as count of `QueueState::Failed` items, and mapped from `AgentView::queue_failed` in `engine_backend/map.rs`).
- **UI visibility when failed items exist without pausing**:
  - `screens/floor.rs` (`queue_cell`): `let failed = q.failed > 0 || q.pause == QueuePause::AfterFailure;` -> show `! {count} · {waiting}` in danger tint.
  - `screens/detail.rs` (Queue tab badge): danger tint when `q.failed > 0 || q.pause == QueuePause::AfterFailure`.
  - `screens/tabs.rs` (`stats`): count agent as failed when `a.queue.failed > 0 || a.queue.pause == QueuePause::AfterFailure || !matches!(a.health, Health::Ok | Health::LoginChecking)`.
  - `screens/queue.rs`:
    - Compute `next_queued_idx = (!paused && (app.queue_continue_on_failure || q.failed().is_none())).then(|| q.items.iter().position(|i| i.state == QueueState::Queued)).flatten()`. Show `"next · when idle"` for `Some(idx) == next_queued_idx` (instead of hardcoded `idx == 0`!).
    - Update the failed-item Danger callout:
      - When `q.pause == QueuePause::AfterFailure`: keep existing pause warning copy.
      - When `q.pause != QueuePause::AfterFailure` and `failed_count > 0`: show `"{n} item(s) failed delivery. Non-blocking mode is on, so subsequent queued items continue delivering. Use Retry, Copy, or Cancel on each failed item."`
    - Keep `Retry`, `Copy`, and `Cancel` buttons active on every `Failed` item row, with `Reason: <error>` shown underneath its preview.
    - **Setting Toggle (two places, backed by `App::queue_continue_on_failure` & `Message::QueueContinueOnFailure(bool)`)**:
      1. **Queue screen (`screens/queue.rs`)**: compact switch `"Continue on failure"` in the Queue header controls (next to Pause/Resume) with tooltip `"App-wide setting (app.json): failed items stay marked Failed with Retry while subsequent queued items keep delivering."`
      2. **Providers / Settings screen (`screens/providers.rs`)**: add a second switch row inside the app-wide settings panel right beneath `"Pre-trust agent folders (Claude Code)"` (`"Continue queue on failed delivery"` + clear on/off description).

---

### 2.5 M17 — Tab Bar: Keep Close Button Visible & Combine Tab Notifications

#### Root Cause (`am-app/src/screens/tabs.rs`)
1. Tabs are fixed width `TAB_W = 190.0` (174 px inner width), and `container(inner)` lacked `.width(Length::Fill)`.
2. Tab title (`ellipsize(&tab.name, 16)`) and up to 4 separate badge pills (`● N`, `✉ N`, `? N`, `! N`) were all `Length::Shrink` placed before `grow()` and `close`, exceeding 174 px and pushing the `✕` close button off the right edge where it was clipped and unclickable.

#### Concrete Fix (`am-app/src/screens/tabs.rs`)
1. **Combine all notification types into ONE unified notification badge**:
   - Extract pure testable types and helpers in `screens/tabs.rs`:
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
     pub(crate) struct TabStats {
         pub running: usize,
         pub ask: usize,
         pub failed: usize,
         pub unread: usize,
     }

     #[derive(Debug, Clone, Copy, PartialEq, Eq)]
     pub(crate) enum NotifySeverity {
         Danger, // failed > 0
         Accent, // ask > 0 || unread > 0
     }

     #[derive(Debug, Clone, PartialEq, Eq)]
     pub(crate) struct CombinedNotify {
         pub total: usize,
         pub severity: NotifySeverity,
         pub badge_text: String, // "! 6" (Danger) or "5" (Accent), capped at "99+" / "! 99+"
         pub tooltip: String,    // e.g. "1 failed · 2 questions · 3 unread"
     }
     ```
   - `pub(crate) fn combine_notifications(s: TabStats) -> Option<CombinedNotify>`:
     - `total = s.failed + s.ask + s.unread`. Returns `None` when `total == 0`.
     - `count_str = if total > 99 { "99+".to_string() } else { total.to_string() }`.
     - `severity`: `Danger` if `s.failed > 0`, else `Accent`.
     - `badge_text`: `format!("! {count_str}")` when `Danger`, `count_str` when `Accent`.
     - `tooltip`: joins only non-zero segments with `" · "`: `"{n} failed"`, `"{n} question(s)"`, `"{n} unread"`.
   - Render in `badges(app, i)`:
     - Keep the compact running status indicator (`● {s.running}`) + optional recording pill (`rec.tab_mark()`, which already widens the tab by `+96.0 px`).
     - Replace the 3 separate `unread` / `ask` / `failed` pills with **at most ONE** combined notification pill wrapped in `iced::widget::tooltip(..., label(notify.tooltip, TS_XS, t.text), tooltip::Position::Bottom)` styled with `(t.danger, t.danger_weak)` for `Danger` and `(t.accent, t.accent_weak)` for `Accent`.
     - `TabMenu::More` dropdown reuses `badges(app, i)` and gets the same clean unified badge + tooltip.

2. **Pin Close (`✕`) button on the right; shrink/truncate tab title first**:
   - Define `const CLOSE_W: f32 = 22.0;` (fixed, non-shrinkable).
   - Pure helper `pub(crate) fn tab_title_max_chars(has_notify: bool, ready: bool) -> usize`:
     - Returns `10` when `!ready` or `has_notify`, `14` otherwise (keeps ellipsis clean and readable).
   - Build the tab `inner` row strictly bounded to `Length::Fill`:
     ```rust
     let title = container(
         label(ellipsize(&tab.name, max_chars), TS_SM, fg)
             .wrapping(iced::widget::text::Wrapping::None),
     )
     .width(Length::Fill)
     .clip(true);

     let close = button(
         container(label("✕", TS_XS, t.text_faint))
             .center_x(Length::Fill)
             .center_y(Length::Fill),
     )
     .width(Length::Fixed(CLOSE_W))
     .height(Length::Fixed(22.0))
     .padding(0)
     .style(move |_, s| {
         let mut st = button_style(&t, Btn::Ghost, s);
         st.border.width = 0.0;
         st
     })
     .on_press(Message::TabClose(key));

     let inner = row![title, badges(app, i), close]
         .spacing(SP_1)
         .width(Length::Fill)
         .align_y(Alignment::Center);
     ```
   - Ensure `container(inner)` has `.width(Length::Fill)` and `.padding(Padding::from([0.0, SP_1]))` (so inside `TAB_W = 190.0`, inner width = `182.0 px`: `close` takes `22 px`, `● N` takes `~30 px`, combined notify pill takes `<= 40 px`, 2 gaps of `SP_1` take `8 px` -> `<= 100 px` fixed/shrink, leaving **`>= 82 px`** guaranteed for `title`, and `title`'s `Length::Fill + clip(true)` absorbs all remaining space so `close` can **never** be pushed off-screen regardless of folder name length or notification counts!).

---

## 3. Task Breakdown

### Backend Tasks — Card `AMN-11` (`backend-developer`)

| ID | Milestone | File(s) | Concrete Changes |
|---|---|---|---|
| **B01** | M14.1 | `app/crates/am-engine/src/provider_screen.rs` | Add `transcript_tail(provider, screen, max_lines)` (strips input-box/footer chrome on screen-verified providers; preserves plain-shell behavior), `has_steer_hold_marker(screen)`, and safe Antigravity busy markers (`"thinking..."`, `"sending to agent..."`). Add unit tests with captured `AGY_*`, `OPENCODE_*`, `CLAUDE_*`, and plain-shell screens. |
| **B02** | M14.1 | `app/crates/am-engine/src/submit_proof.rs` (NEW), `app/crates/am-engine/src/lib.rs`, `app/crates/am-engine/src/runtime.rs`, `app/crates/am-engine/src/queue.rs`, `app/crates/am-engine/src/floor.rs` | Extract `snippet_count`, `screen_proof`, `screen_shows_submit` + tests from `runtime.rs` into `submit_proof.rs`. Implement `evaluate_screen_proof` covering busy-transition, transcript-history expansion, steer-join, and classic input-cleared proofs while preserving R1 collapsed-paste safety. Extend `InFlight` with `paste_baseline_bytes`, `was_busy_before`, `history_before`, `had_steer_hold_before`; capture in `try_deliver`; keep `paste_baseline_bytes` intact across `retry_or_fail_submit`. Add unit tests for collapsed paste (unsent vs submitted->busy vs submitted->history), horizontal scroll, steer-join, and generic shell. |
| **B03** | M14.1 | `app/crates/am-engine/src/runtime.rs`, `app/crates/am-engine/src/breaker.rs`, `app/crates/am-engine/src/guard.rs` | Add `last_idle_screen`, `last_idle_tail`, `turn_saw_busy` to `Runtime` and `turn_substantive` to `TurnOutcome`. Guard `detect_quiet_state` against unproven `in_flight` premature Idle and against invisible PTY repaints on an idle `Ready` screen; mark `turn_substantive` accurately (`Telemetry::Stop` always `true`; quiet/screen mode requires proven `in_flight`, `turn_saw_busy`, or generic-mode content change). Update `apply_guard_turn_outcome` to gate `on_turn_finished_screen` on `out.turn_finished && out.turn_substantive`, and update `on_turn_finished_screen` to hash `provider_screen::transcript_tail(provider, &screen, 10)`. Add unit tests verifying 5 idle 1.5 s repaints do NOT trip `repeat` while 5 genuine repeated turns DO trip `repeat`. |
| **B04** | M14.2 | `app/crates/am-core/src/prompt_history.rs` (NEW), `app/crates/am-core/src/layout.rs`, `app/crates/am-core/src/lib.rs`, `app/crates/am-engine/src/recovery.rs` | Add `PromptHistory` (`entries`, `PROMPT_HISTORY_CAP = 200`, `push` with trim + move-to-most-recent dedup + cap, `load`, `save`). Add `AgentLayout::prompt_history()` and `FloorLayout::chat_prompt_history()`. Add `prompt-history.json` to `recovery::quarantine_corrupt`. Add unit tests in `am-core`. |
| **B05** | M14.2 | `app/crates/am-engine/src/prompt_history.rs` (NEW), `app/crates/am-engine/src/lib.rs`, `app/crates/am-engine/src/api.rs`, `app/crates/am-engine/src/floor.rs`, `app/crates/am-engine/src/composer.rs`, `app/crates/am-engine/src/chat.rs` | Add `EngineCommand::PromptHistoryLoad(String)` and `EngineEvent::PromptHistory { target, entries }`. Implement `Floor::prompt_history_load` & `Floor::record_prompt_history` in `am-engine/src/prompt_history.rs`, wire 1-line arm in `floor.rs`, and call `record_prompt_history` from `composer.rs::finish_add` (for `QueueSource::User` `QueueKind::Prompt`) and `chat.rs` (user chat posts). Add flow test verifying persistence across floor reopen. |
| **B06** | M16 | `app/crates/am-core/src/appstate.rs`, `app/crates/am-core/src/queue.rs` | Add `queue_continue_on_failure: bool` (`#[serde(default, rename = "queueContinueOnFailure")]`) to `AppState` with round-trip & legacy-JSON tests. Add `Queue::failed_count()` and `Queue::next_deliverable_with(skip_failed, allow)` (keeping `next_deliverable` / `next_deliverable_where` unchanged with `skip_failed = false`). Add unit tests for blocking vs non-blocking selection, `Delivering` mutual exclusion, `Constrain` interaction, and `retry`. |
| **B07** | M16 | `app/crates/am-engine/src/api.rs`, `app/crates/am-engine/src/engine.rs`, `app/crates/am-engine/src/floor.rs`, `app/crates/am-engine/src/queue.rs`, `app/crates/am-engine/src/runtime.rs` | Add `queue_continue_on_failure` to `EngineConfig`, `queue_failed` to `AgentView`, `Cmd::SetQueueContinueOnFailure`, `Engine::queue_continue_on_failure` / `set_queue_continue_on_failure`, and `TabStore::save` persistence. Update `Runtime::fail`, `try_deliver`, `can_deliver`, `finish_turn_effects`, `queue_resume`, and `queue_retry` per §2.4. Turning the setting ON clears active `PauseKind::DeliveryFailed` pauses on open floors without touching `User`/guardrail pauses. Add flow tests in `am-engine/tests/queue_flow.rs` (or new `queue_nonblocking_flow.rs`). |
| *(B08)* | *(M14.3)* | *(Pending `AMN-10` spike)* | *Optional hook: only if `app/docs/spike-opencode-quota.md` finds a compliant non-API-key quota source.* |

---

### Frontend Tasks — Card `AMN-12` (`frontend-developer`)

| ID | Milestone | File(s) | Concrete Changes |
|---|---|---|---|
| **F01** | M14.2 | `app/crates/am-app/src/bridge.rs`, `app/crates/am-app/src/engine_backend.rs`, `app/crates/am-app/src/fake.rs`, `app/crates/am-app/src/fake/seed.rs`, `app/crates/am-app/src/fake/sim_more.rs` | Add `EngineEvent::PromptHistory { floor, target, entries }` to `bridge.rs`, forward in `engine_backend.rs`, and implement in `FakeBackend` (seed demo prompts, record on `QueueAdd` / `ChatPost`, answer `PromptHistoryLoad`). |
| **F02** | M14.2 | `app/crates/am-app/src/composer.rs`, `app/crates/am-app/src/app/update/composer.rs`, `app/crates/am-app/src/app/update/tick.rs`, `app/crates/am-app/src/app/update/nav.rs`, `app/crates/am-app/src/app/update/chat.rs`, `app/crates/am-app/src/app.rs`, `app/crates/am-app/src/screens/composer.rs`, `app/crates/am-app/src/screens/chat.rs` | Add `history`, `history_requested` to `ComposerUi` and `history_idx`, `history_stash`, `history_pristine`, `history_open` + `ComposerMsg::{HistoryPrev, HistoryNext, HistoryToggle, HistoryPick}` to `composer.rs`. Wire lazy `PromptHistoryLoad` on agent select / chat load, `EngineEvent::PromptHistory` in `tick.rs`, Up/Down + Alt+Up/Alt+Down multiline-safe keybindings in `screens/composer.rs` (and `screens/chat.rs`), and compact `↺` History popover. Add unit tests covering Up/Down stepping, stash/restore, multiline preservation, edit reset, and per-agent isolation. |
| **F03** | M14.4 | `app/crates/am-app/src/model/queue.rs`, `app/crates/am-app/src/engine_backend/map.rs`, `app/crates/am-app/src/app/state.rs`, `app/crates/am-app/src/app/update/queue.rs`, `app/crates/am-app/src/screens/queue.rs` | Add `copy_text: Option<String>` + `QueueItem::copy_text()` (populate full message text for `Messages` items in `map_queue`, full `text` for prompts/briefs). Add `Message::QueueCopy`, `QueueUi::{copied, last_copied}`, widen `W_ACT` to `356.0` (`W_AGE_STATE_ACT = 626.0`), render `Copy`/`Copied` button on all open items (including `Failed`) and history items, write via `iced::clipboard::write`. Add tests in `app/update/queue.rs` using `FakeBackend` for queued, failed, and long (>110 chars) prompts. |
| **F04** | M16 | `app/crates/am-app/src/bridge.rs`, `app/crates/am-app/src/engine_backend.rs`, `app/crates/am-app/src/engine_backend/map.rs`, `app/crates/am-app/src/fake/backend.rs`, `app/crates/am-app/src/fake/sim_more.rs`, `app/crates/am-app/src/model/queue.rs`, `app/crates/am-app/src/app.rs`, `app/crates/am-app/src/app/state.rs`, `app/crates/am-app/src/app/update/settings.rs`, `app/crates/am-app/src/screens/queue.rs`, `app/crates/am-app/src/screens/providers.rs`, `app/crates/am-app/src/screens/floor.rs`, `app/crates/am-app/src/screens/detail.rs` | Add `queue_continue_on_failure` / `set_queue_continue_on_failure` to `Backend`, `EngineBackend`, `FakeBackend`, and `App` (`Message::QueueContinueOnFailure(bool)`). Add `failed: u32` to `QueueSummary` and update `queue_cell`, `detail.rs` Queue tab badge, `screens/queue.rs` `next_queued_idx` + non-blocking callout + inline toggle switch, and `screens/providers.rs` app-wide toggle switch. Update `FakeBackend::q_step` to simulate non-blocking failed items. Add tests in `fake/tests.rs` & `app/update/queue.rs`. |
| **F05** | M17 | `app/crates/am-app/src/screens/tabs.rs` | Implement `TabStats`, `NotifySeverity`, `CombinedNotify`, `combine_notifications`, `tab_title_max_chars`. Replace separate `unread`/`ask`/`failed` pills with a single combined notification pill + hover tooltip breakdown; update `stats()` to include `a.queue.failed > 0`. Pin `close` (`✕`) button at `Length::Fixed(22.0)` on the right, wrap title in `container(...).width(Length::Fill).clip(true)` with `Wrapping::None`, and bound `container(inner)` + `inner` to `Length::Fill`. Add unit tests in `screens/tabs.rs` covering notification combination, severity precedence, 99+ cap, tooltip formatting, title truncation budget, and panic-free `bar()`/`menu_layer()` rendering with long folder names + all notification types active. |

---

## 4. Acceptance Criteria — Cards `AMN-13` (Tester) & `AMN-14` (Reviewer)

Run PTY integration suites with `--test-threads=1` and a private `CARGO_TARGET_DIR=app\target-<purpose>` (delete before reporting done).

| Code | Area | Criterion | Verification |
|---|---|---|---|
| **AC-1** | M14.1 | **Collapsed/wrapped paste submit-proof succeeds on screen providers**: When an Antigravity or OpenCode screen collapses a paste (`[Pasted text #1]`) or scrolls horizontally before Enter, submission is still proven (`proof = "screen"`) once the CLI transitions to `ScreenState::Busy` (from idle) OR the snippet expands into transcript history above the input box. | Unit tests in `am-engine/src/submit_proof.rs` + flow test in `am-engine/tests/queue_flow.rs`. |
| **AC-2** | M14.1 | **Unsent collapsed paste still fails safely (R1 invariant)**: A collapsed `[Pasted text #1]` sitting in a `Ready` input box with no busy transition and no history expansion is NOT proven, retries once, and fails on timeout. Steer `join` into an already-busy turn requires new steer-hold marker or history appearance (not pre-existing `Busy`). | Unit tests in `am-engine/src/submit_proof.rs`. |
| **AC-3** | M14.1 | **No `repeat` false positives on idle/chrome repaints**: 5+ consecutive PTY output bursts (1.5 s quiet intervals) on an idle Antigravity/OpenCode `Ready` screen (cursor blinks, footer redraws, static input-box chrome) produce 0 phantom turns and 0 `repeat` breaker trips. | Unit tests in `am-engine/src/runtime.rs` & `provider_screen.rs`. |
| **AC-4** | M14.1 | **Genuine stuck loops still trip `repeat` at threshold**: 5 consecutive substantive turns (both hook-based `UserPromptSubmit`/`Stop` and screen-mode busy->idle turns) producing identical transcript output above the input box still trip `repeat` (`Steer`), and 4 turns do not. | Existing `guardrails_extra.rs` + new screen-mode unit/flow test. |
| **AC-5** | M14.2 | **Prompt history persistence, deduplication & cap**: Sent user prompts (both Send and Steer, plus Chat posts) persist atomically in `.agentmonitor/agents/<id>/prompt-history.json` (and `chat/prompt-history.json`), survive app/floor restart, ignore blank text, deduplicate by moving repeats to most recent, and cap at 200 entries. | Unit tests in `am-core/src/prompt_history.rs` + reopen flow test in `am-engine`. |
| **AC-6** | M14.2 | **Composer Up/Down recall & multiline safety**: Pressing Up on line 0 steps backwards through that agent's history while stashing the live draft; pressing Down at the end (or while pristine) steps forward and restores the stashed draft; pressing Up/Down in the middle of a multiline draft moves the cursor normally without clobbering text; `Alt+Up`/`Alt+Down` and the `↺` History popover recall from anywhere; editing recalled text exits browsing cleanly; histories stay isolated per agent. | Unit tests in `am-app/src/composer.rs` & `am-app/src/app/update/composer.rs` (with `FakeBackend`). |
| **AC-7** | M14.4 | **Queue item Copy button copies full prompt text**: Every open queue item (Queued, Delivering, **and Failed**) plus History items shows a Copy button that writes the **full untruncated prompt text** (e.g. >150 chars, multiline) — not the truncated preview — to the clipboard, shows brief `"Copied"` feedback, and works for failed items in `FakeBackend`. | Unit tests in `am-app/src/app/update/queue.rs` & `am-app/src/engine_backend/tests.rs`. |
| **AC-8** | M16 | **Non-blocking failed queue setting persistence & backwards compatibility**: `queueContinueOnFailure` defaults to `false`, persists in `app.json` (including across `TabStore::save`), loads cleanly from pre-M16 `app.json` files without the key, and is exposed in both Queue UI and Providers/Settings UI. | Unit tests in `am-core/src/appstate.rs`, `am-engine/src/engine.rs`, and `am-app/src/fake/tests.rs`. |
| **AC-9** | M16 | **Non-blocking delivery & Retry vs blocking preservation**: When `queueContinueOnFailure == false`, a failed item pauses the queue (`PauseKind::DeliveryFailed`) and blocks subsequent items (unchanged). When `queueContinueOnFailure == true`, a failed item stays visibly marked `Failed` with reason + active Retry/Copy/Cancel buttons, does NOT pause the queue, and subsequent `Queued` items continue delivering FIFO (respecting one-item-per-turn and `Constrain`). Clicking Retry re-enqueues the failed item; manually pausing & resuming (`PauseKind::User`) does not silently auto-retry failed items; turning the toggle ON clears an existing `DeliveryFailed` pause immediately. | Unit tests in `am-core/src/queue.rs`, flow test in `am-engine/tests/`, and UI/fake tests in `am-app`. |
| **AC-10** | M16 | **Failure visibility without queue pause**: When an agent has failed queue items in non-blocking mode (`queue.pause == Running`, `queue.failed > 0`), the floor agent row (`! N · waiting`), Detail Queue tab pill, Queue screen callout, and Tab bar combined notification badge all still flag the failure in danger styling. | Unit tests in `am-app` (`map.rs`, `screens/tabs.rs`, `app/update/queue.rs`). |
| **AC-11** | M17 | **Unified tab notification badge + tooltip**: Each tab combines `failed`, `ask`, and `unread` counts into at most ONE notification pill (`! N` danger when `failed > 0`, `N` accent otherwise, capped at `99+`, hidden when 0) with a tooltip listing each non-zero category (`"1 failed · 2 questions · 3 unread"`), both in the tab bar and in the `⋯` overflow menu. | Unit tests in `am-app/src/screens/tabs.rs`. |
| **AC-12** | M17 | **Tab close (`✕`) button always visible & pinned**: With long folder names (e.g. 40+ chars) and active running/notification/recording badges, the tab title shrinks/truncates first inside `Length::Fill + clip(true)` while the `✕` close button stays pinned on the right at fixed `22 px` width and is never clipped or pushed out of view. | Unit/render tests in `am-app/src/screens/tabs.rs` + visual layout review. |
| **AC-13** | All | **Architecture & hygiene**: No `am_engine`/`am_core` imports in `am-app/src/screens/*.rs`; no floor file access in `am-app`; no file crosses 1,000 lines due to new feature logic (`submit_proof.rs` and `prompt_history.rs` extracted); `cargo test --workspace` passes (PTY suites `--test-threads=1`); no leftover `app/target-*` dirs; zero git commits. | Reviewer (`AMN-14`) static check + Tester (`AMN-13`) test report. |

---

## 5. Edge Cases & Reviewer Checklist (`AMN-14`)

1. **`TabStore::save` trap (`am-engine/src/engine.rs`)**: Confirm `disk.queue_continue_on_failure = self.state.queue_continue_on_failure;` is copied in `TabStore::save()` so saving tabs/providers never wipes `queueContinueOnFailure` from `app.json`.
2. **Steer `join` false-proof trap (`submit_proof.rs`)**: Confirm busy-transition proof is disabled when `was_busy_before == true` (otherwise a Steer typed into a busy Antigravity turn would falsely self-prove immediately without Enter taking effect).
3. **`guardrails_extra.rs` compatibility**: Confirm `Telemetry::Stop` sets `turn_substantive = true` and `transcript_tail` preserves non-chrome lines for generic/plain-shell terminals so the existing 5-turn hook `repeat` test passes unchanged.
4. **User pause vs failed item on Resume (`am-engine/src/queue.rs`)**: Confirm `queue_resume` does not silently retry `Failed` items when `queue_continue_on_failure == true` and only `PauseKind::User` was active.
5. **Multiline composer editing (`screens/composer.rs`)**: Confirm Up/Down moves cursor normally inside a 3-line draft when cursor is on line 1 (middle line) and selection is non-empty.
6. **Copy button full text (`screens/queue.rs`, `map.rs`)**: Confirm Copy copies `it.copy_text()` (full text), NEVER `ellipsize(&it.text, 110)` or `v.preview`.
7. **Tab bar container width (`screens/tabs.rs`)**: Confirm both `container(inner)` and `inner` have `.width(Length::Fill)` and `title` has `.width(Length::Fill).clip(true)` before `badges` and fixed-width `close`.
