# Milestone 25 Code Review — PRD Creator/Editor, PRD Development Mode & Board/Plan PRD Linkage

**Verdict: MERGE-READY** — All blocking findings (`M25R-1`, `M25R-2`) and all 6 non-blocking should-fix items (`S1`–`S6`) fixed in `AMN-116` and verified in Second Review (`AMN-117`).

- **Card:** `AMN-115` (`M25-R01`)
- **Reviewer:** `m25-review` (read-only code review)
- **Date:** 2026-12-20
- **Reviewed against:** `app/docs/plan-m25.md` (`M25.1a`–`M25.3d`, §9 risks, OQ1–OQ5 approved defaults), `app/docs/architecture.md`, M24-HF1 (no-Explorer/no-external-spawn in tests & demo), and M24b multi-window isolation rules.
- **Scope inspected:** Every modified and newly created file across `am-core`, `am-engine`, and `am-app` (including `tests/prd_flow.rs` and `app/prd_tests.rs`).

---

## Summary

The **backend (`am-core` and `am-engine`) is solid and ready**: pure PRD schema/catalog/templates/prompt-wrapper/milestone-matching in `am-core/src/prd.rs` cleanly reuse `am-core::workflow` without modifying `workflow.rs`, `PrdIndex.next_id` is strictly monotonic, all writes are atomic, 1 MiB / UTF-8 and pre-write SHA-256 disk-conflict checks hold, deletion unlinks `tasks.json` via `with_board` and resets `composer_prefs`, delivery-time prompt wrapping in `queue.rs::try_deliver` and `chat.rs::chat_post` keeps `prompt-history.json`, `QueueItemView.preview`, `QueueEdit`, `CancelTurn`/`ResendCancelled`, and `SteerFailed` completely clean of boilerplate, `Floor::update_runtime` is untouched, and `tests/prd_flow.rs` provides strong real-PTY integration coverage.

The **frontend (`am-app`) architecture boundaries and M24b multi-window isolation are also clean** (zero `am_core`/`am_engine` imports in any M25 screen, zero PRD disk I/O in `am-app`, `screens/composer.rs` reads strictly from `ctx.prds` via `floor_snapshot_by_id` and never `app.floor`, Moved Floor Window and Pop-out route PRD actions and `Open ↗`/`+ Create PRD` strictly to their owning floor, M24-HF1 external-open guard is intact, and Chat replies never inject PRD dev mode).

However, **two functional bugs in `am-app` (`M25R-1`, `M25R-2`) block merge**:
1. **`M25R-1`** causes section ID collisions whenever a user adds a catalog or custom section to a **template** PRD or any **reloaded** multi-section PRD, silently routing edits and `+ Sub` to section 1 (`Executive Summary / Overview`) instead of the newly added section.
2. **`M25R-2`** leaves `BoardUi.prd_filter` stale after deleting a filtered PRD, switching tabs, or clicking `Cards` on an archived PRD — displaying `"All PRDs"` in the dropdown while hiding all cards on the Board.

---

## Must-Fix Findings (Blocking)

### `M25R-1` — Duplicate section IDs when adding catalog or custom sections to a template or reloaded PRD
- **Files & functions:**
  - `crates/am-app/src/app/update/prd.rs`: `App::apply_prd_note` (`PrdNote::Loaded`), `App::update_prd` (`PrdMsg::AddCatalogSection`, `PrdMsg::AddCustomSection`)
  - `crates/am-app/src/prd.rs`: `PrdUi::default`, `PrdUi::selected_section`, `PrdUi::selected_section_mut`
  - `crates/am-core/src/prd.rs`: `add_catalog_section`, `add_custom_section`
- **Root cause:**
  - `am_core::workflow::parse` assigns section IDs `format!("s{sec_idx}")` (`"s0"`, `"s1"`, `"s2"`, …, `"s14"` for a 15-section template PRD).
  - `PrdUi::default()` sets `next_sec_seq: 1`, and `App::apply_prd_note` (`PrdNote::Loaded`) **never updates `ui.next_sec_seq`** past the loaded document's existing section IDs.
  - When the user opens a template PRD (the default Recommended creation mode) or reloads any saved PRD with ≥ 2 sections and clicks **+ Custom section** or **+ Recommended section**, `add_custom_section` / `add_catalog_section` generates `id = "s1"` — colliding directly with existing section 1 (`## Executive Summary / Overview`).
- **Impact:**
  - `PrdUi::selected_section()` and `PrdUi::selected_section_mut()` look up sections via `doc.sections.iter().find(|s| s.id == id)`, so selecting or editing the newly added section actually displays and mutates section 1 (`Executive Summary`) instead of the new section.
  - `PrdMsg::AddSubSection` (`doc.sections.iter().position(|s| s.id == sel ...)`) inserts `###` sub-sections under section 1 instead of the new section.
  - In `screens/prd.rs::section_nav`, both section 1 and the new section highlight as selected, and subsequent adds collide with `s2`, `s3`, …, `s14`.
  - `app/prd_tests.rs` missed this because `prd_empty_state_template_blank_catalog_custom_sub_preview_and_save` only called `AddCatalogSection` / `AddCustomSection` on blank `PRD-4` (which only had `s0`, accidentally avoiding collision with `next_sec_seq = 1`).
- **Required fix:**
  1. In `App::apply_prd_note` (`PrdNote::Loaded`), initialize `ui.next_sec_seq` to at least `max(existing numeric "s<n>" suffix + 1, doc.sections.len()).max(1)`.
  2. Defensively in `am-core/src/prd.rs` (`add_catalog_section` and `add_custom_section`), advance `*next_sec_num` past any `format!("s{n}")` already present in `doc.sections` so duplicate section IDs are impossible even if a caller passes a low counter.
  3. Add a regression test in `am-app/src/app/prd_tests.rs` (and a unit test in `am-core/src/prd.rs`) that creates/opens a **template** PRD (15 sections), adds a custom section and a catalog section, verifies all `Section.id` values are unique, edits the newly added section's title and body, and asserts section 1 (`Executive Summary / Overview`) is untouched while the newly added section holds the edit.

### `M25R-2` — Stale `BoardUi.prd_filter` hides all Board cards while displaying `"All PRDs"`
- **Files & functions:**
  - `crates/am-app/src/app/update/prd.rs`: `App::apply_prd_note` (`PrdNote::Deleted`), `App::update_prd` (`PrdMsg::ViewCards`)
  - `crates/am-app/src/screens/board.rs`: `view`, `matches`
- **Root cause:**
  1. When the Board is filtered to a PRD (e.g., `board_ui.prd_filter == "PRD-1"`) and `PRD-1` is deleted, `PrdNote::Deleted` never clears `self.board_ui.prd_filter` (nor removes `id` from `collapsed_prd_groups`). When the user returns to the Board (while other PRDs remain in the folder), `prd_opts` no longer contains `"PRD-1"`, so `cur_prd` falls back to `prd_opts.first()` (`"All PRDs (N)"`) — **yet `matches()` still filters by `c.prd.as_deref() == Some("PRD-1")`, hiding every card on the Board** while the dropdown shows `"All PRDs"`.
  2. The same desync occurs when switching to another folder tab whose `floor.prds.items` do not contain the previous tab's `board_ui.prd_filter` (since `board_ui` is app-global).
  3. Clicking **Cards** (`PrdMsg::ViewCards(id)`) on an **Archived** PRD while `board_ui.show_archived_prds == false` sets `prd_filter = id`, but `prd_opts` omits archived PRDs, so the dropdown again displays `"All PRDs"` while filtering to the archived PRD and hiding it from the parent strip.
- **Required fix:**
  1. In `App::apply_prd_note` (`PrdNote::Deleted { id, .. }`), when `is_active && self.board_ui.prd_filter == id`, clear `self.board_ui.prd_filter.clear()`, and remove `&id` from `self.board_ui.collapsed_prd_groups`.
  2. In `PrdMsg::ViewCards(id)`, if the target PRD in `self.floor` has `PrdStatus::Archived`, set `self.board_ui.show_archived_prds = true`.
  3. In `screens/board.rs` (`view`, `matches`, `by_prd_view`), normalize the active filter against `floor.prds.items`: if `prd_filter` is non-empty, not `UNLINKED_PRD`, and not found in `floor.prds.items`, treat the effective filter as `""` (`All PRDs`) so tab switches or external deletions can never silently hide all cards.
  4. Add a regression test in `am-app/src/app/prd_tests.rs` verifying that deleting a filtered PRD clears the filter, clicking `ViewCards` on an archived PRD enables `show_archived_prds`, and filtering to a missing PRD ID never hides all cards behind `"All PRDs"`.

---

## Should-Fix Findings (Non-Blocking)

- **`S1` (`am-app/src/screens/prd.rs::delete_modal`):** `prd_key_chip(&t, &state.id, None)` passes `None` as status, which causes `prd_key_chip` to render **`PRD-1 (missing)`** in the top-right corner of every Delete confirmation dialog even when the PRD exists. Look up the actual status via `app.floor.as_ref().and_then(|f| f.prds.find(&state.id)).map(|p| p.status)`.
- **`S2` (`am-app/src/app/update/composer.rs::update_composer_in` `ComposerMsg::SetPrdMode`):** When toggling from `Normal` → `PrdDev`, `valid_existing` checks `p.find(id).is_some()` instead of `p.find(id).is_some_and(|item| item.status.is_targetable() && !item.file_missing)`. If the previously saved `prd_id` was archived or marked Done while in `Normal` mode and another Active/Draft PRD exists, toggling back to `PRD dev` re-selects the archived/done PRD instead of auto-selecting an available targetable PRD.
- **`S3` (`am-app/src/prd.rs::PrdUi::rendered_preview`, `screens/prd.rs::compare_view`):** `rendered_preview()` renders `self.doc` without applying unsaved metadata edits (`title_draft`, `status_draft`, `owner_draft`, `milestone_draft`), so switching to **Preview** or **Compare** after editing metadata in the top bar still shows the old `# Title` / `- **Status:**` until Save. Applying `sync_metadata_header` to a temporary clone when `metadata_changed()` keeps Preview and Compare accurate before Save.
- **`S4` (`am-app/src/screens/board.rs::detail`):** When a card carries a dangling/unknown PRD key written by an agent (e.g., `"PRD-99"` not in `index.json`), `card_view` cleanly renders `PRD-99 (missing)`, but `detail()`'s PRD `pick_list` falls back to displaying `"None (unlinked)"` instead of including a selected `"PRD-99 (missing)"` entry.
- **`S5` (`am-app/src/app.rs::remove_tab_silently` / `close_tab`):** `App::prd_ui` (like `workflow_ui`) is not pruned (`self.prd_ui.remove(&fid)`) when a folder tab is closed, retaining stale `PrdUi` state in memory for closed tabs.
- **`S6` (`am-app/src/screens/prd.rs` size & `screens/composer.rs::prd_context_strip`):** `screens/prd.rs` is 1,772 lines (above `architecture.md` §6's 1,000-line guideline; worth splitting into `screens/prd/` submodules on the next refactor pass), and `pick_list` inside `prd_context_strip` remains clickable while `locked` is true (whereas the `Normal | PRD dev` buttons respect `locked`).

---

## Verification Checklist (What Passed Cleanly)

### 1. Backend (`am-core` & `am-engine`)
- **`am-core/src/prd.rs`:** Clean pure module; `MAX_PRD_BYTES` = 1 MiB (`workflow::MAX_FILE_BYTES`); `normalize_prd_id` validates strict positive `PRD-<digits>` (rejecting `PRD-0`, path traversal, non-digits); `PrdStatus::is_targetable()` matches OQ3 (`Draft | Active` only); 12-section catalog with `Scope` `### In Scope (MVP)` / `### Out of Scope / Future Phases`; `sync_metadata_header` leaves untouched sections byte-exact when `metadata_changed == false`; `format_prd_prompt` matches `plan-m25.md` §2.5 (including empty-text attachment-only case); `find_plan_milestones` performs whole-token boundary matching outside fenced code blocks (`PRD-1` never false-matches `PRD-10`).
- **Zero breakage to M24a/M24-HF2:** `git diff crates/am-core/src/workflow.rs` is empty; `am-core/src/prd.rs` re-exports `workflow` Markdown primitives directly.
- **Backward compatibility:** `Card.prd`, `QueueItem.prd_id`, and `Post.prd_id` all use `#[serde(default, skip_serializing_if = "Option::is_none")]`, verified by unit tests in `board_tests.rs`, `queue.rs`, and `chat.rs`. `Board::normalize` canonicalizes `"prd-N"` → `"PRD-N"`, clears whitespace-only strings, and preserves unknown non-empty agent tags.
- **`am-engine/src/prd.rs` & `floor.rs`:** Own `PrdState` module; `Floor::update_runtime` (`runtime.rs`) completely untouched; `PrdIndex.next_id` never reuses deleted IDs; `prd_open` enforces 1 MiB & UTF-8; `prd_save` verifies SHA-256 against `expect_hash` before writing any bytes and emits `SaveConflict`; `prd_delete` removes `PRD-N.md`, resets matching `composer_prefs` to `Normal`, and unlinks `tasks.json` cards via `with_board`; `prd_remove_agent` cleans up prefs on permanent agent removal; all 5 `prd.*` error codes (`prd.index_read`, `prd.index_save`, `prd.open`, `prd.save`, `prd.delete`) are registered in `errcode.rs` and raised in `am-engine/src/prd.rs`.
- **Delivery-time prompt wrapping (`composer.rs`, `queue.rs`, `chat.rs`, `cancel.rs`):** `composer_send` validates targetable `prd_id` before queuing/copying attachments and stores clean text in `prompt-history.json`; `try_deliver` wraps `QueueKind::Prompt` via `format_prd_prompt` for both `Delivery::Idle` (Send) and `Delivery::Now` (Steer) and fails cleanly if the PRD was deleted while queued; `QueueItemView.preview`, `QueueEdit`, `CancelTurn`/`ResendCancelled`, and `SteerFailed` all preserve clean user text with zero double-wrapping; `chat_post` refuses `prd_id` on card-question replies, stores clean `Post.body` + `Post.prd_id`, and wraps routed `MessageDraft.body`.
- **`protocol.rs`:** `PROTOCOL.md` documents `"prd": "PRD-1"` on `tasks.json` cards, read-only `.agentmonitor/prds/`, and `board.md` milestone `PRD-N` references.

### 2. Frontend (`am-app`) Boundaries, Multi-Window Isolation & M24-HF1
- **Strict UI boundary:** Static check confirmed zero non-comment `am_core` or `am_engine` imports in `screens/{prd,composer,chat,queue,board,plan,floor,floor_win,popout,tabs,mod}.rs`, and zero PRD disk I/O in `am-app`.
- **M24b multi-window isolation:** Static check confirmed `screens/composer.rs`, `screens/floor_win.rs`, and `screens/popout.rs` contain zero `app.floor` reads; `ComposerCtx.prds` is sourced strictly from `floor_snapshot_by_id(ctx.floor)` (and `&floor.prds` from the moved tab snapshot in `floor_win.rs`); composer PRD toggles/selections route via `origin_msg(origin, agent, m)` (`fid = origin.floor()`); `Open ↗` and `+ Create PRD` in Moved Floor Window and Pop-out route via `OpenInMainTarget::Prd` / `PrdCreate` → `open_prd_in_main` to Main on the owning floor.
- **Narrow 460 px & Chat replies:** `prd_context_strip` wraps cleanly above the editor without touching M21.1/M23.4 bottom toolbar thresholds; `screens/chat.rs` omits `prd_context_strip` when `thread == true`, and both `app/update/chat.rs` and `am-engine/src/chat.rs` guard card-question replies against PRD injection.
- **M24-HF1 hygiene:** `open_prd_external` in `am-app/src/prd.rs` is guarded under `cfg!(test) || std::env::var_os("AM_DEMO").is_some()`; zero unguarded `Command::new` or File Explorer spawns introduced; `%TEMP%\.agentmonitor` is absent.

### 3. Test Quality
- **`am-engine/tests/prd_flow.rs` (7 tests):** Genuine, non-vacuous end-to-end assertions driving real PTY shells across CRUD, monotonic IDs, byte-exact partial edits, metadata/status updates, SHA-256 conflict refusal, >1 MiB / invalid UTF-8 refusal, delete unlink + pref reset, Normal vs PRD dev Send/Steer/attachments/Chat/back-to-back PTY delivery, clean `prompt-history.json` / `QueueEdit` / `CancelTurn` + `ResendCancelled`, deleted-PRD queued failure, persisted composer prefs + `remove_agent` cleanup, concurrent `tasks.json`, and `PROTOCOL.md`.
- **`am-app/src/app/prd_tests.rs` (5 tests):** Genuine UI & `FakeBackend` assertions across PRD lifecycle, Composer/Chat modes, M24b multi-window isolation, Board/Plan linkage, and M24-HF1 guard — needs the two targeted regression tests noted in `M25R-1` and `M25R-2`.

---

## Second Review (After AMN-116)

**Verdict: MERGE-READY**

- **Card:** `AMN-117`
- **Reviewer:** `m25-review2` (focused read-only re-review of `AMN-116` fixes by `m25-fix`)
- **Date:** 2026-12-20

### Verification Summary

1. **`M25R-1` — RESOLVED:**
   - `crates/am-app/src/app/update/prd.rs` (`App::apply_prd_note`, `PrdNote::Loaded`) advances `ui.next_sec_seq` to at least `max(max numeric "s<n>" suffix + 1, doc.sections.len()).max(1)`.
   - `crates/am-core/src/prd.rs` (`next_unique_section_id`, used by both `add_catalog_section` — including `###` sub-sections — and `add_custom_section`) defensively skips any `s<n>` ID already present in `doc.sections`.
   - Inspected `am-core/src/prd.rs::add_sections_never_collide_with_existing_ids_even_with_low_counter` and `am-app/src/app/prd_tests.rs::m25r1_template_and_reloaded_prd_add_sections_never_collide_with_section_1`: both make genuine, non-vacuous assertions across a 15-section template PRD and post-save fresh reload, confirming unique section IDs and that section 1 (`Executive Summary / Overview`) stays untouched when editing newly added sections.
2. **`M25R-2` — RESOLVED:**
   - `crates/am-app/src/app/update/prd.rs` (`PrdNote::Deleted`) clears `self.board_ui.prd_filter` when active and matching the deleted PRD ID, and removes it from `self.board_ui.collapsed_prd_groups`.
   - `PrdMsg::ViewCards` sets `self.board_ui.show_archived_prds = true` when jumping to cards of an archived PRD.
   - `crates/am-app/src/screens/board.rs` (`effective_prd_filter`) normalizes stale/missing/hidden-archived PRD filters to `""` (`All PRDs`) consistently across `view`, `prd_parent_strip`, `matches`, `by_prd_view`, and `app/update/board.rs::NewCardOpen`.
   - Inspected `am-app/src/app/prd_tests.rs::m25r2_stale_board_prd_filter_cleared_on_delete_and_normalized_for_archived_or_missing`: genuine coverage for deletion, archived `ViewCards`, and missing PRD normalization.
3. **`S1`–`S6` — RESOLVED:**
   - **`S1`** (`screens/prd.rs::delete_modal`): looks up actual `PrdStatus` from `app.floor` for `prd_key_chip`.
   - **`S2`** (`app/update/composer.rs::SetPrdMode`): validates `existing_id` against `item.status.is_targetable() && !item.file_missing` before reusing it on `Normal -> PrdDev`.
   - **`S3`** (`prd.rs::PrdUi::rendered_preview`, `screens/prd.rs::compare_view`): syncs unsaved metadata edits onto a temporary `PrdDoc` clone via `sync_metadata_header` when `metadata_changed()`, and `compare_view` uses `ui.rendered_preview()`.
   - **`S4`** (`screens/board.rs::prd_pick_options` & `detail`): adds `"{cur_id} (missing)"` option for dangling PRD keys and omits `↗` when missing.
   - **`S5`** (`app.rs::remove_tab_silently` & `close_tab`): prunes `self.prd_ui.remove(&id)` on tab close (including moved windows via `close_moved_tab -> close_tab`).
   - **`S6`** (`screens/composer.rs::prd_picker` & `prd_context_strip`): renders a non-interactive container matching `pick_style` when `locked` is true across all picker branches. (Non-blocking note: `screens/prd.rs` at 1,777 lines remains a future-refactor candidate per `architecture.md` §6.)
   - Inspected `am-app/src/app/prd_tests.rs::m25_should_fix_s1_to_s6_regressions`: covers all 6 items cleanly.
4. **`prd_flow.rs` Flake Fix — VERIFIED:**
   - `crates/am-engine/tests/prd_flow.rs` replaces immediate `rig.view()` reads after `wait_prd_event` (lines 113, 153, 340–346) with `rig.wait(...)` polling for the updated `FloorView`.
5. **Hygiene & Test Baseline:**
   - `cargo fmt --all -- --check`: passed (exit 0).
   - Static boundary check: zero non-comment `am_core`/`am_engine` imports in M25 `screens/*.rs` (`prd`, `composer`, `board`, `plan`, `chat`, `queue`, `floor`, `floor_win`, `popout`, `tabs`, `workflow`, `mod`).
   - `%TEMP%\.agentmonitor`: absent; no `target-*` folders left behind.
   - `m25-fix` verified full test & clippy suite (369 `am-core`, 7/7 `prd_flow`, 566/566 `am-app`, 0 clippy warnings across workspace and `--no-default-features`).

Milestone 25 is **MERGE-READY** and cleared for `app\scripts\package.ps1` installer packaging.
