# Code Review — Milestone 24a (Project Workflow File — `AGENTS.md`)

- **Date:** 2026-12-19
- **Task / Card:** `M24a-R01` / `AMN-91`
- **Reviewer:** `m24a-review`
- **Specs checked:** `CLAUDE.md`, `app/docs/architecture.md`, `app/docs/plan-m24.md` (§1, §3–§6, §8, §10, and Orchestrator L1 override), `app/docs/research-subscriptions.md` §7, `app/docs/test-report-m24a.md`
- **Verdict:** **MERGE-READY** (0 must-fix, 6 minor non-blocking should-fix)

---

## Must-Fix (0)

None. Every acceptance criterion `M24a.0a`–`M24a.3f` and the `L1` Claude no-double-load override are satisfied with clean boundaries and test coverage.

---

## Should-Fix (6, non-blocking)

1. **S1 — `compute_post_save_reach` edge cases (`crates/am-app/src/workflow.rs:519-554`):**
   - `has_gemini` includes `|| gemini_bridge.is_some()`, which would assume `GEMINI.md` exists even when `gemini_bridge.action == BridgeAction::Create` and `write_gemini_bridge == false`. Currently dormant because `GEMINI_IMPORT_VERIFIED == false` keeps `gemini_bridge == None`; if D11 is ever enabled, change to `gemini_bridge.is_some_and(|b| b.action != BridgeAction::Create)`.
   - `parent_claude` inspects only `status.summary.parent_file` (the nearest ancestor `CLAUDE.md` or `AGENTS.md`). If a parent folder has `AGENTS.md` and a grandparent has `CLAUDE.md`, Save Review's post-save preview misses the grandparent `CLAUDE.md` trap (the engine's own `scan_workflow` handles it via `facts.parent_claude_md`). Carrying `parent_claude_md` (or a `has_parent_claude_md: bool`) on `WorkflowSummary` closes the preview gap.
   - When `target == WorkflowTarget::DotClaudeMd`, `claude_imports` checks previous `reach` text instead of `core::has_agents_import(&rendered)` on the edited `.claude/CLAUDE.md`.
2. **S2 — Empty `+ Section` warning vs rendered bullet (`crates/am-app/src/app/update/workflow.rs:206-217`, `crates/am-app/src/screens/workflow.rs:1015`, `crates/am-core/src/workflow.rs:503-511`):**
   - Clicking `+ Section` seeds `SectionBody::List { style: Dash, items: vec![String::new()] }`. `SectionBody::is_empty()` returns `true` (showing `"Section has no content; it will be saved as a heading only."`), while `render_body` follows `plan-m24.md` §3.4 literally and emits `"- "` for each item in `items` (rendering `## New section\n\n- ` rather than heading-only). Either initialize `+ Section` with `items: vec![]`, omit all-blank items in `render_body`, or align the warning text.
3. **S3 — Unbounded disk read on `SaveConflict` (`crates/am-engine/src/workflow.rs:570, 609`):**
   - `workflow_save` checks `bytes.len() <= MAX_FILE_BYTES` *after* `std::fs::read(&path)` during conflict checks. If a file grew very large externally between open and save, inspecting `meta.len() > MAX_FILE_BYTES` first (or hashing via a streaming reader) avoids allocating an oversized buffer on the engine thread.
4. **S4 — Half-covered mark visibility after earlier missing-file dismiss (`crates/am-app/src/screens/tabs.rs:141, 283, 415`, `crates/am-app/src/app/view.rs:509` vs `crates/am-app/src/screens/floor.rs:1074`):**
   - `tabs.rs` and `view.rs` gate the half-covered indicator on `wf.half_covered && !wf.dismissed`, whereas `floor.rs` shows the half-covered banner whenever `wf.half_covered && wf.has_any_file`. If a user previously dismissed the missing-file flag and later creates only `CLAUDE.md` on a floor with an `agy` agent, the floor banner displays while the tab/sidebar mark remains hidden.
5. **S5 — Defensive newline sanitization in section titles (`crates/am-core/src/workflow.rs:564, 575`):**
   - `render_body` strips `['\r', '\n']` from list items (`workflow.rs:507`), whereas `render` interpolates `sec.title` directly. Stripping `['\r', '\n']` from `sec.title` guards against malformed headings if a paste or programmatic caller passes a newline.
6. **S6 — Minor UI lifecycle & style nits:**
   - `app/update/workflow.rs:647-709`: `WorkflowNote::Saved` sends a follow-up `WorkflowOpen` to refresh metadata; if the user edits immediately before `Loaded` arrives, `Loaded` overwrites that edit (gating or returning refreshed metadata in `WorkflowSaveResult` avoids the tiny race).
   - `app.rs:499` (`close_tab`): does not prune `self.workflow_ui.remove(&id)` (same pattern as `chat_ui`/`activity_ui`; harmless since `FloorId` is monotonic).
   - `fake_workflow.rs:93`: `DemoWorkflow::status` filters `!a.is_archived()` without `!a.assist` (unlike real `am-engine/src/workflow.rs:332` and `fake_workflow.rs:229`).
   - `app/update/workflow.rs:497`: constructs `am_engine::WorkflowSaveRequest` directly instead of through `crate::bridge` or `crate::cmd` (minor style drift from `architecture.md` §1; `screens/workflow.rs` itself has zero `am_core`/`am_engine` imports).

---

## Detailed Answers to Review Questions (1–6)

### 1. Byte-exactness & safety (`M24a.2a`, `2b`, `2e`, `3a`, `3b`)
- **Unedited sections & BOM/CRLF/trailing newline (`am-core/src/workflow.rs:144-194, 386-470, 534-596`):**
  - `parse()` strips `\u{FEFF}` into `has_bom`, preserves exact raw slices (`rest[raw_start..raw_end]`) contiguously across `ranges`, detects dominant EOL (`detect_eol`), and records `ends_with_newline`.
  - `render()` restores `\u{FEFF}` when `has_bom`, emits `sec.raw` verbatim whenever `!sec.dirty && !sec.title_dirty && !sec.raw.is_empty()`, and for rename-only (`!sec.dirty && sec.title_dirty && !sec.raw.is_empty() && sec.level > 0`) splices only the first line preserving its exact `\r\n` or `\n` ending and copying `rest` byte-for-byte (`workflow.rs:552-570`).
  - Verified `crates/am-core/tests/fixtures/example_claude.md` has the exact same SHA-256 (`C6563D47FAB8B1D4B9ACC0FDB320BD8A10AA0C94749AC8BFDB6AC14FD119E534`) as the user's attached `CLAUDE.md`, and unit tests verify the 7-section breakdown and byte-exact round-trip across all edge fixtures (`workflow.rs:1336-1475`).
- **Fenced code blocks (`am-core/src/workflow.rs:198-242, 409-423`):**
  - `parse_fence_opener` enforces CommonMark 0–3 leading spaces, 3+ backticks (with no backticks in info string) or 3+ tildes. `is_fence_closer` requires 0–3 leading spaces, `>= min_len` of the same fence char, and only spaces/tabs afterwards. Headings inside fences are never split; `parse_heading` splits only `# ` and `## ` at column 0 (`workflow.rs:244-252`).
- **Heading separation on delete/add/reorder (`am-core/src/workflow.rs:525-530, 546-548, 566-568, 585-592`):**
  - `ensure_separation_before_next` appends `eol_str + eol_str` whenever a non-last unedited or renamed section does not end with `\n`. Edited/new non-last sections always append `eol_str + eol_str` (unless `level == 0 && body_out.is_empty()`). Headings cannot concatenate onto a previous line.
- **1 MiB / UTF-8 / SHA-256 conflict / `atomic_write` (`am-engine/src/workflow.rs:465-665`, `am-core/src/fsutil.rs:12-45`):**
  - `workflow_open` refuses `meta.len() > MAX_FILE_BYTES` before reading and refuses invalid UTF-8 (`String::from_utf8`), emitting `workflow.open` fault + `WorkflowOpenResult::Refused`.
  - `workflow_save` runs conflict checks before writing a single byte: `expect_hash: None` conflicts if `path.exists()`; `expect_hash: Some(expected)` conflicts if `!path.exists()` or `sha256_hex(&disk_bytes) != expected` — emitting `SaveConflict` and returning without writing.
  - Authoritative `render(&req.doc)` runs in the engine, checks `rendered.len() as u64 > MAX_FILE_BYTES`, and writes via `fsutil::atomic_write` (temp file in same folder, `sync_all`, rename with retry, temp cleanup on failure). Failures emit `workflow.save` fault + `SaveFailed`.

### 2. Parent-folder safety & provider reach (`M24a.1a`, `1c`, `3c`, `3e`, `3f`, `L1`)
- **Zero writes outside project root (`am-core/src/workflow.rs:20-24`, `am-engine/src/workflow.rs:131-244, 672-699, 745-774`):**
  - `WorkflowTarget` is a closed 3-variant enum (`AgentsMd`, `ClaudeMd`, `DotClaudeMd`) — no arbitrary paths accepted.
  - `scan_project_paths` collects `agents_md`, `claude_md`, `gemini_md` exclusively from `read_dir(root)` and `dot_claude_md` from `root/.claude`. Ancestor walking populates only `facts.parent_claude_md` / `facts.parent_file` (never writable targets).
  - `workflow_save` writes main target via `resolve_workflow_path(req.target)`, Claude bridge via `resolve_workflow_path(WorkflowTarget::ClaudeMd)`, and Gemini bridge via `scanned.gemini_md` or `root.join("GEMINI.md")`. Neither `workflow_save` nor `plan_bridge` can ever write to a parent folder.
- **`GEMINI_IMPORT_VERIFIED = false` honoured (D11):**
  - Constant set to `false` (`am-core/src/workflow.rs:15`) matching `research-subscriptions.md` §7.3 (`S01b` `[U]`).
  - Gated in `bridge_previews` (`am-engine/src/workflow.rs:304`), `workflow_save` (`workflow.rs:682-685` — refuses write even if a request sets `write_gemini_bridge: true`), `compute_reach` (`am-core/src/workflow.rs:1265-1276` -> `Unverified`), and UI (`app/update/workflow.rs:430-436`, `screens/workflow.rs:1410`).
- **L1 Claude no-double-load & all-provider start brief (`am-engine/src/workflow.rs:248-272`, `protocol.rs:162-235`, `session.rs:368-373`, `clear.rs:264-268`, `spawner.rs:274-286`, `runtime.rs:640-653`):**
  - `workflow_path_for_agent` returns `None` for Claude whenever `claude_imports_agents` is true (either `CLAUDE.md` or `.claude/CLAUDE.md` imports `@AGENTS.md`) or when only `CLAUDE.md`/`.claude/CLAUDE.md` exists (`agents_md` is `None`); returns `Some(<root>/AGENTS.md)` for Claude when `AGENTS.md` exists and local `CLAUDE.md` does not import it (bridge off).
  - All other providers (`antigravity`, `codex`, `opencode`, `opencode-go`, `gemini`, `cursor`, `custom`) get `primary_workflow_path()` (`AGENTS.md` -> `CLAUDE.md` -> `.claude/CLAUDE.md`, project root only per OQ3).
  - Wired at all four start/temp/clear prompt call sites: fresh session start (`session.rs:369-373`, skipped on `--resume`), restart-based clear (`clear.rs:264-268`), injected `/clear` (`runtime.rs:640-653`), and temps (`spawner.rs:274-286`, passing full project-root path so isolated git worktree temps receive it).
  - Meeting assistant (`assist.rs:562, 960`) passes its own custom prompt closure and is completely untouched.
- **Root scan & fixed matchers (`M24a.1a`):**
  - `am-core/Cargo.toml` adds zero dependencies (no `regex` crate). Matchers use `eq_ignore_ascii_case`. `GEMINI.md`, `CLAUDE.local.md`, and `.agentmonitor/*` do not silence the flag.

### 3. Dismiss persistence & `TabStore::save` race (`M24a.1d`)
- `workflow_dismiss_flag` (`am-engine/src/workflow.rs:411-438`) acquires `lock_app_json()` across `AppState::load` -> `set_workflow_flag_dismissed` -> `AppState::save`, matching `approval.rs:714` and never writing into the project folder.
- `TabStore::save` (`am-engine/src/engine.rs:100-123`) holds `lock_app_json()`, loads disk state, writes back only engine-owned keys (preserving `disk.workflow_flag_dismissed`), and updates `self.state.workflow_flag_dismissed = disk.workflow_flag_dismissed` (line 122).
- Audited every `AppState::save` writer across `am-engine` and `am-app` (`approval.rs`, `engine.rs`, `secrets.rs`, `workflow.rs`, `overlay.rs`): all hold `lock_app_json()` and preserve `workflow_flag_dismissed`.
- `AppState.workflow_flag_dismissed` (`am-core/src/appstate.rs:56-57, 196-210`) uses `#[serde(default, rename = "workflowFlagDismissed")]` and `same_folder` comparison (unit-tested for pre-M24 `app.json` compatibility).

### 4. Queued re-read note (`M24a.3d`)
- `workflow_save` (`am-engine/src/workflow.rs:701-715`) iterates `running_workflow_agent_ids()` (`workflow.rs:274-282`), which strictly filters `!r.archived && !r.is_assist()` and `rt.alive()` (so stopped, archived, tearing-down, and meeting-assistant agents are excluded).
- Enqueues `QueueItem::prompt(QueueSource::App, note)` (which sets `kind: QueueKind::Prompt`, `source: QueueSource::App`, `delivery: Delivery::Idle` in `am-core/src/queue.rs:188-217`) via `rt.queue.add_forced(..., false)` (appended to end of open items, marked `qdirty` so persisted to `queue.json`).
- Never restarts any session, never uses `Delivery::Now`, and goes through ordinary `can_deliver` / `next_deliverable_with`, respecting user/limit/budget/failure pauses, active turns, pending cancels, and AMN-82 question dialogs.

### 5. UI architecture & correctness (`M24a.1b`, `2c`, `2d`, `2f`, `3f`)
- **Strict boundary (`M24a.2f`):** Verified via `Select-String` that `crates/am-app/src/screens/workflow.rs` has **zero** `am_core` or `am_engine` imports, and `am-app` workflow modules perform **zero** direct workflow file reads/writes (only `open::that(path)` in `app/update/workflow.rs:175` for external editor launch).
- **Tab badge (`crates/am-app/src/screens/tabs.rs:118-183, 275-346, 411-438`):**
  - Placed in `badges()` directly **after** the M23.6 `● working`/`idle` pill (`tabs.rs:313-325`) and **outside** M17 `combine_notifications` (`tabs.rs:326-344`, never inflating failed/ask/unread counts).
  - Keeps `TAB_W = 214.0`, shrinks title character budget (`14->11`, `10->8`) via `tab_title_max_chars_with_workflow`, clips `title`, and keeps `close` (`✕`) pinned at `Length::Fixed(CLOSE_W)` (`22.0`) so `✕` never clips at 20 tabs.
  - Background tab workflow status updates propagate via both `engine_backend.rs:1030-1036` and `app/update/workflow.rs:535-538`.
- **Floor banner, dismissed chip, half-covered strip (`crates/am-app/src/screens/floor.rs:105-158, 184-251, 1072-1173`, `screens/welcome.rs`):**
  - Missing + not dismissed: shows banner with parent-folder note when `parent_file.is_some()`, **Create workflow**, and **Dismiss**.
  - Missing + dismissed: hides tab mark and banner; shows quiet `"Workflow: none · Create"` button in header and `"Show workflow flag again"` in floor `⋯` menu.
  - File exists + OK: shows quiet `"✓ Workflow: <name>"` button.
  - File exists + half-covered: shows `"<name> does not reach every agent in this folder."` + inline `reach_strip` + **Create AGENTS.md** / **Fix / Edit**.
  - Absent from `screens/welcome.rs`.
- **Save Review live Read-by (`crates/am-app/src/screens/workflow.rs:1302-1566`, `workflow.rs:495-571`):**
  - Toggling `ToggleClaudeBridge` / `ToggleGeminiBridge` updates `SaveReviewState` and recomputes `compute_post_save_reach` live on every view render.
- **Conflict Reload / Compare (`screens/workflow.rs:297-342, 1237-1300`, `app/update/workflow.rs:156-168, 416-420, 711-718`):**
  - `SaveConflict` closes the Save Review modal, disables saving (`can_save() == false`), displays conflict banner with **Reload (lose edits)** and **Compare** (`doc_diff_hunks(disk, &mine, 3)`).
- **Per-floor unsaved-edit preservation (`app/state.rs`, `app.rs:399-436`, `app/update/workflow.rs:20-54`):**
  - `App::workflow_ui` is `HashMap<FloorId, WorkflowUi>`, untouched by `save_view()` / `restore_view()` / `activate()`, and `ensure_workflow_screen_loaded()` preserves dirty/open drafts when navigating away and back to `Screen::Workflow`.

### 6. Impact on M23a, M11, and ordinary agent delivery/restart
- **M23a (Cancel, AMN-82, tab working/idle):** `cancel.rs`, `provider_screen.rs`, `screens/composer.rs`, `can_deliver`, `interrupt_for_forced`, and `tabs.rs` working/idle + 3 s hold logic are untouched. Queued workflow re-read notes obey all M23a cancel and AMN-82 question-dialog holds.
- **M11 (Meeting assistant):** `assist.rs` uses custom prompts and never calls `protocol::start_prompt` or `protocol::temp_prompt`; `am-engine/src/workflow.rs` excludes `is_assist()` from both `running_workflow_agent_ids()` and `scan_workflow()` floor reach.
- **Ordinary agent delivery/restart:** Resumed sessions (`resume == true`) are untouched; fresh starts, temps, and post-clear briefs cleanly include `workflow_path_for_agent` with L1 Claude no-double-load; `EventKind::Workflow` maps to `Tap::NotShown` in `activity.rs:46` so agent activity timelines stay clean; `workflow.*` error codes (`workflow.open`, `workflow.save`, `workflow.bridge`, `workflow.dismiss`) are registered in `am-core/src/errcode.rs:251-270` and raised in `am-engine/src/workflow.rs`.

---

## What Was Not Checked

- **Full workspace test suites / clippy / fmt:** Not re-run in this review per brief (quota conservation; just passed with 0 warnings / 0 failures in `app/docs/test-report-m24a.md` on this exact tree).
- **Live GUI interactive rendering & real CLI probes:** Relied on code inspection plus `app/docs/test-report-m24a.md` (which captured `01-floor-flag-banner-dark.png` and verified live `agy` `1.6.0` + `M24a-S01` Claude `2.1.353` `[V]` results; interactive/light-theme GUI shots and live `claude` re-probe were not run in `M24a-T02`/`T03`).
- **Scratch probe builds:** None needed because no concrete must-fix defects were found.
