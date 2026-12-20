# Code Review — M24-HF2 (Workflow file replication, persistent sidebar yellow flag, tab flag removal, `###` sub-sections)

- **Date:** 2026-12-20
- **Card:** `AMN-105`
- **Reviewer:** `m24hf2-review` (read-only code review; no product or test files modified)
- **Specs & Evidence Reviewed:**
  - `D:\Koding\AgentMonitor\.agentmonitor\board.md` (§ M24-HF2)
  - `D:\Koding\AgentMonitor\app\docs\architecture.md`
  - `D:\Koding\AgentMonitor\app\docs\test-report-m24hf2.md` (`AMN-104`, Tester **PASS**: `fmt`, workspace & `--no-default-features` `clippy -D warnings`, `am-core` 358, `am-engine --test workflow_flow` 9, `am-engine --lib` 375, `am-app --bins` 537)
  - All 16 modified files across `am-core`, `am-engine`, and `am-app`

## Verdict: **MERGE-READY**

**0 must-fix findings · 6 minor non-blocking should-fix findings (`S1`–`S6`).**

All five M24-HF2 acceptance criteria are cleanly implemented with strong file-safety invariants (atomic writes, pre-write SHA-256 conflict checks, zero auto-overwrite of existing files, strict project-root containment, zero Claude/agy double-load, byte-exact round-trip of unedited sections including `###` sub-sections and `example_claude.md`, and strict M24a.2f UI boundary compliance).

---

## 1. Focus-Area Verification

### 1.1 `am-core` (`workflow.rs`, `layout.rs`, `errcode.rs`)
- **`###` parsing & byte-exact round-trip:** `parse_heading` splits `# ` (1), `## ` (2), and `### ` (3) strictly at column 0 outside CommonMark backtick/tilde code fences (`parse_fence_opener` / `is_fence_closer`). `####`+ remains inside the section body and sets `kept_verbatim = true` via `is_sub_heading` (`hashes >= 4`). `parse_body` only attempts `try_parse_flat_list` when `level <= 2`, guaranteeing `level == 3` always parses as `SectionBody::Description` while a parent `##` section's pre-`###` body parses as `SectionBody::List` when flat (verified on `example_claude.md`: `## Agents` is a 7-item Dash `List` and `### Model reference (user, 2026-11-16)` is a `level == 3` `Description`, round-tripping byte-for-byte identically).
- **Subtree helpers:** `section_subtree_range`, `parent_section_index`, `move_section_up`, `move_section_down`, `remove_section_subtree`, and `add_subsection` cleanly handle orphan `###` sections (returning `None` for `parent_section_index` and keeping moves bounded), moving `##` subtrees with all `###` children, keeping `###` moves strictly within their owning `##` parent, and respecting `min_idx`.
- **Replication rules & reachability:** `needed_replica_targets` includes `GeminiMd` strictly when a `gemini` agent is present and maps `antigravity` only to `AgentsMd` (preventing `agy` double-load). `plan_replica` cleanly maps to `Create` / `UpToDate` / `Update` / `SkipDiverged`. `compute_reach` recognizes both full-file replication (`claude_matches_agents`, `gemini_matches_agents`) and legacy `@AGENTS.md` imports (`claude_imports_agents`, `gemini_imports_agents`).
- **Layout & error codes:** `FloorLayout::saved_config_md()` derives `.agentmonitor/savedconfig.md`; `errcode.rs` registers `"workflow.replicate"` (`Warn`) following the unique lowercase `<area>.<what>` convention.

### 1.2 `am-engine` (`workflow.rs`, `api/workflow.rs`, `floor.rs`, `session.rs`, `spawner.rs`, `clear.rs`, `runtime.rs`)
- **Auto-replication on `scan_workflow`:** Reads the highest-priority existing source (`savedconfig.md` -> `AGENTS.md` -> `CLAUDE.md` -> `.claude/CLAUDE.md`) via `read_bytes_within_cap` (silently skipping unreadable or >1 MiB sources), checks both `scanned.*` and `root.join(...).exists()` so existing files are never overwritten, verifies `dest.starts_with(&root)`, writes via `fsutil::atomic_write`, logs `EventKind::Workflow` (`"action": "auto-replicate"`), and re-scans once (`did_replicate`) with no scan/emit loop. Runs before agent launch in `session.rs`, `spawner.rs`, and `clear.rs`, and after floor/agent mutations.
- **`workflow_open` & `workflow_save`:** Pre-write SHA-256 and existence checks refuse conflicts before writing a byte; `fsutil::atomic_write` automatically creates `.agentmonitor/` (and `.claude/`) parent directories and replaces atomically; `replica_previews` marks diverged files `SkipDiverged` so `workflow_save` only overwrites replicas explicitly included in `req.replicate_targets`.
- **`workflow_path_for_agent`:** Returns `None` for `claude` whenever local `CLAUDE.md` or `.claude/CLAUDE.md` exists (avoiding double-load) and prefers root files (`AGENTS.md` -> `CLAUDE.md` -> `.claude/CLAUDE.md`) over `.agentmonitor/savedconfig.md`.

### 1.3 `am-app` (`screens/tabs.rs`, `app/view.rs`, `screens/floor.rs`, `workflow.rs`, `workflow_map.rs`, `fake_workflow.rs`, `app/update/workflow.rs`, `screens/workflow.rs`)
- **Tab cleanup:** `screens/tabs.rs` has zero workflow flag badges or tooltip lines; `tab_title_max_chars` is restored to `8`/`12`.
- **Floor banner & persistent sidebar flag:** `app/view.rs` keeps a bold yellow `⚑` (`t.warn`) on the sidebar `Workflow` item whenever `!has_any_file || half_covered` regardless of `dismissed`. `screens/floor.rs` hides both missing-config and half-covered banners when `wf.dismissed` is true, omits the quiet `"Workflow: none · Create"` header chip, and keeps `"Show workflow flag again"` active in the floor `⋯` menu.
- **Master config & Save Review:** Creator, initial open, and reload default to `WorkflowTarget::SavedConfigMd`; `file_picker` highlights `.agentmonitor/savedconfig.md` as `"Master config"`; `save_review_modal` displays `"REPLICATE TO PROVIDER FILES"` with `SkipDiverged` unchecked by default, upgrades `UpToDate` -> `Update` when content changes, and dynamically updates `compute_post_save_reach`.
- **`###` child editor & M24a.2f boundary:** `section_nav` indents `###` rows (`14px` + `↳ ` + `### Desc`), enables `+ Sub` on `##`/`###`, and bounds `↑`/`↓` via `can_move_section_up`/`down`. `section_editor` renders the `Under ## ...` breadcrumb, hides the `List` toggle for `level == 3`, and `update_workflow` blocks `ContentKind::List` on `level == 3`. `screens/workflow.rs` has zero `am_core` or `am_engine` imports.

---

## 2. Must-Fix Findings

None.

---

## 3. Should-Fix Findings (Non-Blocking)

1. **`S1` — Half-covered floor banner shows `"Create AGENTS.md"` when `primary_target` is `SavedConfigMd` (`crates/am-app/src/screens/floor.rs::workflow_banner`)**
   - `if wf.primary_target != Some(WorkflowTarget::AgentsMd)` renders `"Create AGENTS.md"` (opening `AgentsMd`) even when `.agentmonitor/savedconfig.md` is the master config and `AGENTS.md` already exists (e.g., `CLAUDE.md` or `GEMINI.md` diverged).
   - **Suggestion:** Match `!matches!(wf.primary_target, Some(WorkflowTarget::AgentsMd | WorkflowTarget::SavedConfigMd))` so `SavedConfigMd` shows `"Fix / Edit"` and opens the master config.

2. **`S2` — Unchecking a missing active-provider replica in Save Review is immediately undone by auto-replication (`crates/am-engine/src/workflow.rs::workflow_save`, `crates/am-app/src/screens/workflow.rs::save_review_modal`, `crates/am-app/src/fake_workflow.rs::DemoWorkflow::handle`)**
   - In Save Review, the user can uncheck a missing target needed by an active floor provider (e.g., unchecking `CLAUDE.md` with a `claude` agent on the floor), and `Read by` previews `Claude ✗ No`. On Save, `workflow_save` omits `CLAUDE.md` from `replicated`, then immediately calls `self.scan_workflow(true)`, which auto-creates `CLAUDE.md` anyway (and `tick_workflow` would recreate it on the next scan). `DemoWorkflow::handle` does not call `auto_replicate` on `WorkflowSave`, creating a minor real-vs-fake behavioral difference.
   - **Suggestion:** Either mark missing active-provider targets in Save Review as `"Auto-created for active agents"` (locked checked) so the UI matches engine behavior, or support explicit opt-out; align `DemoWorkflow::handle` with `workflow_save`.

3. **`S3` — `compute_reach` / `compute_post_save_reach` does not detect `AGENTS.md` diverging from `savedconfig.md` (`crates/am-core/src/workflow.rs::ScanFacts`, `compute_reach`; `crates/am-engine/src/workflow.rs::scan_project_paths`; `crates/am-app/src/workflow.rs::compute_post_save_reach`)**
   - `scan_project_paths` compares `CLAUDE.md` and `GEMINI.md` against `savedconfig.md` (via `claude_matches_agents` / `gemini_matches_agents`), but does not check whether `AGENTS.md` matches `savedconfig.md` (and `compute_reach` only checks `claude_matches_agents`/`gemini_matches_agents` when `has_agents` is true). If `savedconfig.md` is updated while `AGENTS.md` is diverged or unchecked in Save Review, `agy`/`Codex`/`OpenCode` still report `✓ reads AGENTS.md`.
   - **Suggestion:** Track `agents_matches_saved` (or a `has_master = saved_config_md.is_some() || agents_md.is_some()` check) in `ScanFacts` and `compute_post_save_reach` so stale `AGENTS.md` shows `NotRead` symmetrically with stale `CLAUDE.md`/`GEMINI.md`.

4. **`S4` — Repeated `"workflow.replicate"` fault emission on read-only project folders (`crates/am-engine/src/workflow.rs::scan_workflow`)**
   - If auto-replication fails (e.g., read-only project root), `tick_workflow` retries `fsutil::atomic_write` every `workflow_scan_every` and calls `self.fault("workflow.replicate", ...)` on every tick indefinitely.
   - **Suggestion:** Track the last failed `(WorkflowTarget, source_hash)` on `WorkflowState` so a persistent write failure raises one fault per source change instead of spamming the fault drawer and event log.

5. **`S5` — External-modification TOCTOU on `replicate_targets` (`crates/am-engine/src/workflow.rs::workflow_save`)**
   - `workflow_save` validates `expect_hash` only on `req.target`, then unconditionally writes every target in `req.replicate_targets`. If an initially `UpToDate` replica is edited externally between `WorkflowOpen` and `WorkflowSave`, it is overwritten without conflict detection.
   - **Suggestion:** Carry optional per-replica `expected_hash` / `force_overwrite` in `WorkflowSaveRequest` so only targets the user explicitly checked as `SkipDiverged` overwrite externally modified files.

6. **`S6` — Minor UI & doc hygiene (`crates/am-app/src/app/update/workflow.rs`, `crates/am-app/src/screens/workflow.rs`, `crates/am-core/src/workflow.rs`, `crates/am-engine/src/workflow.rs`)**
   - Remove the leftover `#![allow(unused_imports)]` at line 3 of `crates/am-app/src/app/update/workflow.rs` (all imports are used).
   - In `screens/workflow.rs::top_bar`, the `+ savedconfig.md` quick-create button only appears when `ui.status.files.len() > 1`, not when exactly one root file exists (still reachable via the floor `⋯` menu).
   - When a file starts with a `level == 0` Intro preamble followed by `# Title` (`level == 1`) at index 1, `min_idx == 1` exposes `×` on `# Title`, and `remove_section_subtree` deletes `# Title` together with all `##`/`###` sections beneath it; consider locking leading `level <= 1` sections or guarding H1 subtree deletion.
   - Refresh the top-of-file `//!` doc comments in `am-core/src/workflow.rs` and `am-engine/src/workflow.rs` to describe `savedconfig.md`, full-file replication, and `###` sub-sections (they still describe `@AGENTS.md` bridge writes).
