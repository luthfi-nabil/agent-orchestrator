# Test report M25 (PRD Creator/Editor, PRD Development Mode & Board/Plan PRD Linkage), 2026-12-20, card AMN-114

Tester: `m25-test`. Build dir: `D:\Koding\AgentMonitor\app\target-m25-test` (deleted on completion).
No product or test files were modified.

## Result: PASS

All format and lint checks (`cargo fmt --check`, workspace `clippy`, and `--no-default-features` `clippy` on `am-engine` and `am-app`), static UI boundary and `M24-HF1` hygiene audits, `am-core` (368 passed, 1 pre-existing ignored), `am-engine --lib` (376 passed), `am-engine` integration suites (99 passed across 10 test binaries on re-run after 1 test-rig timing flake in `prd_flow.rs:341`, see §2 note), `am-app --bins` (563 passed, including `prd_tests` 5/5 and `moved_win_tests` 19/19), `M25.1a`..`M25.3d` non-vacuous test audits, and the `AM_DEMO=1` live startup smoke check passed.

> [!NOTE]
> Interactive desktop GUI click-through / dark-and-light screenshot capture (`M25-T03`) is marked **Manual / Not Run** to avoid stealing focus or cursor control from the active user session; all non-destructive startup behavior and UI/multi-window/linkage flows were verified via the live `AM_DEMO=1` launch check plus unit and `FakeBackend` integration suites.

---

## 1. Static & Boundary Checks

Commands ran in `D:\Koding\AgentMonitor\app` with `PATH` prepended with `C:\msys64\mingw64\bin` and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m25-test`:

| Check | Command / Inspection | Verdict | Notes |
|---|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **PASS** | Exited 0 |
| Workspace lints | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| Engine `--no-default-features` lints | `cargo clippy -p am-engine --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| App `--no-default-features` lints | `cargo clippy -p am-app --no-default-features --all-targets -- -D warnings` | **PASS** | Exited 0 (0 warnings) |
| `screens/*.rs` UI boundary | `Select-String` across `screens/{prd,composer,board,plan,chat,floor_win,popout,queue,tabs,mod}.rs` + `am-app/src` `std::fs` / `PrdIndex` check | **PASS** | Zero non-comment `am_core` or `am_engine` imports in all M25/M24b touched `screens/*.rs`; zero PRD disk I/O in `am-app` |
| `Floor::update_runtime` untouched | `git diff HEAD -- crates/am-engine/src/floor.rs` | **PASS** | `Floor::update_runtime` untouched; PRD state lives in `am-engine/src/prd.rs` (`PrdState`) |
| `M24-HF1` no-console / no-Explorer hygiene | `git diff HEAD -- crates/` `Command::new` audit + inspection of `am-app/src/prd.rs:299-304` (`open_prd_external`) | **PASS** | Zero new `Command::new` calls added; `open_prd_external` guarded under `cfg!(test) \|\| std::env::var_os("AM_DEMO").is_some()` |

---

## 2. Automated Workspace Test Suites

Environment before, during, and after tests: `%TEMP%\.agentmonitor` absent (`False`); `explorer.exe` PIDs unchanged (`12708,27812` before, after suites, and after `AM_DEMO=1`).

| Suite | Command | Verdict | Counts |
|---|---|---|---|
| `am-core` | `cargo test -p am-core` | **PASS** | **368 passed, 0 failed, 1 pre-existing ignored** (326 unit + 2 `activity_m12` [1 ignored] + 8 `assist_m11` + 22 `core_contract` + 9 `meeting_m10` + 1 `smoke`) |
| `am-engine` unit | `cargo test -p am-engine --lib -- --test-threads=1` | **PASS** | **376 passed, 0 failed, 0 ignored** |
| `am-engine` integration (re-run; see note) | `cargo test -p am-engine --test prd_flow --test error_codes --test error_codes_all --test workflow_flow --test board_flow --test composer_flow --test queue_flow --test chat_flow --test floors --test engine_flow -- --test-threads=1` | **PASS** | **99 passed, 0 failed, 0 ignored** (`prd_flow`: 7, `error_codes`: 1, `error_codes_all`: 4, `workflow_flow`: 9, `board_flow`: 9, `composer_flow`: 11, `queue_flow`: 8, `chat_flow`: 23, `floors`: 12, `engine_flow`: 15); standalone `prd_flow` also **7 passed, 0 failed** |
| `am-app` unit/UI | `cargo test -p am-app --bins` | **PASS** | **563 passed, 0 failed, 0 ignored** |
| `am-app` M25 PRD tests | `cargo test -p am-app --bins prd_tests` | **PASS** | **5 passed, 0 failed** (558 filtered out) |
| `am-app` M24b isolation regression | `cargo test -p am-app --bins moved_win_tests` | **PASS** | **19 passed, 0 failed** (544 filtered out) |

> [!NOTE]
> **Observed test-rig timing flake (`prd_flow.rs:341`, non-blocking for product code):** In the initial combined integration run, `prd_flow::prd_conflict_size_cap_utf8_and_delete_unlinks_cards_and_resets_prefs` failed once at `crates/am-engine/tests/prd_flow.rs:341:5` (`left: PrdDev`, `right: Normal`). Standalone `prd_flow` (7/7) and the full combined integration re-run (99/99) both passed immediately after. Inspection of `crates/am-engine/src/prd.rs` (`prd_delete`) and `crates/am-engine/src/floor.rs:1107-1110` (`Floor::handle`) confirms `prd_delete` resets `composer_prefs` in memory and on disk before emitting `PrdEvent::Deleted`, while `Floor::handle` emits the updated `FloorView` via `self.emit_view(false)` right after `prd_delete` returns; `prd_flow.rs:325-343` waited only on `PrdEvent::Deleted` and `EngineEvent::Board` before calling non-blocking `rig.view()`, rather than polling with `rig.wait(...)` for `FloorView` to arrive. Recommended follow-up for Reviewer/maintainer: wrap the `rig.view().prds.composer_prefs` check at `prd_flow.rs:341` in `rig.wait(...)`.

---

## 3. Acceptance Criteria Audit (`plan-m25.md` §8 `M25.1a`..`M25.3d`)

| Code | Criterion | Verdict | Verified Evidence & Assertions |
|---|---|---|---|
| **M25.1a** | Multiple PRDs per folder in `.agentmonitor/prds/` (`index.json` + `PRD-<N>.md`), monotonic IDs never reused, atomic writes | **PASS** | `am-core/src/prd.rs` (`PrdIndex::load/save`, `normalize_prd_id` tests) + `prd_flow::prd_crud_template_blank_monotonic_ids_and_byte_exact_partial_edit` (creates `PRD-1`, `PRD-2`, deletes `PRD-2`, creates `PRD-3`, verifies `PRD-2.md` removed and ID not reused). |
| **M25.1b** | Status lifecycle (`Draft`, `Active`, `Done`, `Archived`), metadata (`title`, `owner`, `targetMilestone`, `createdAt`, `updatedAt`), stable filename on rename | **PASS** | `am-core/src/prd.rs::PrdStatus` + `prd_flow::prd_crud_template_blank_monotonic_ids_and_byte_exact_partial_edit` (`PrdUpdateMeta` renames `"User Auth & SSO"` to `"Auth & Passkeys"` and sets `Active` while `PRD-1.md` path remains stable). |
| **M25.1c** | Creator supports **From template** (12 sections + `### In Scope (MVP)` / `### Out of Scope / Future Phases`) and **Blank** (catalog picker + custom sections) | **PASS** | `am-core/src/prd.rs::catalog_has_12_sections_and_template_includes_scope_subsections` (`prd_catalog().len() == 12`, template & blank tests) + `prd_tests::prd_empty_state_template_blank_catalog_custom_sub_preview_and_save` (empty state, modal validation, 15-section template, blank + catalog `goals_metrics` + custom section + `###` sub-section). |
| **M25.1d** | Reuses `am-core::workflow` Markdown primitives (no breakage to M24a/M24-HF2); `###` sub-sections, reorder/remove, Preview, `"Kept as written"`, byte-exact round-trip | **PASS** | `workflow_flow` (9/9) + `am-core/src/prd.rs::sync_metadata_header_preserves_untouched_sections_byte_exact` + `prd_flow::prd_crud_template_blank_monotonic_ids_and_byte_exact_partial_edit` (`disk1.contains(&raw_s1_before)`) + `prd_tests` (`metadata_changed() == false`, `kept_exact_count() >= 1`, `rendered_preview()`). |
| **M25.1e** | Open enforces 1 MiB cap & UTF-8; Save enforces SHA-256 disk-conflict guard (Reload + Compare); Archive preserves file/links; Delete unlinks `tasks.json` cards & clears prefs after confirmation | **PASS** | `prd_flow::prd_conflict_size_cap_utf8_and_delete_unlinks_cards_and_resets_prefs` (verifies `SaveConflict` leaves external edit untouched on disk, `> MAX_PRD_BYTES` & invalid UTF-8 refusals, `prd.open` fault, and delete unlinking `Card A` while keeping `Card B` and resetting prefs) + `prd_tests::prd_conflict_compare_reload_refused_and_delete_unlink_vs_archive` (Compare diff, Reload, Refused UI, `Modal::PrdDelete` linked count, `Archive instead` vs `DeleteConfirm`). |
| **M25.1f** | Strict boundary (`screens/*` zero `am_core`/`am_engine`, `am-app` zero PRD disk I/O, `open_prd_external` M24-HF1 guarded, `Floor::update_runtime` untouched) | **PASS** | Verified by §1 static audits + `prd_tests::board_and_plan_prd_linkage_and_external_open_guard` (`open_prd_external` & `open_prd_external_with` assertions). |
| **M25.2a** | Composer `Normal \| PRD dev` selector; Normal adds zero bytes; PRD dev picks `Draft`/`Active` PRD or shows empty state with `+ Create PRD` and Send disabled | **PASS** | `prd_tests::composer_prd_dev_send_steer_chat_archived_empty_and_persistence` + `prd_flow::composer_normal_vs_prd_dev_delivery_history_edit_cancel_chat_and_back_to_back` (`NORMAL_PROMPT_ONLY` has no `[PRD-1 Development Mode]`). |
| **M25.2b** | Engine injects `[PRD-N Development Mode]` wrapper at delivery (`try_deliver` / `chat_post`) for **Send** & **Steer**, composing with attachments and back-to-back PTY turns | **PASS** | `am-core/src/prd.rs::format_prd_prompt_matches_spec_and_handles_empty_user_text` + `prd_flow::composer_normal_vs_prd_dev_delivery_history_edit_cancel_chat_and_back_to_back` (real PTY shell verifies Send + attachment block, second back-to-back PRD prompt, and `Delivery::Now` Steer). |
| **M25.2c** | Clean Queue preview + `PRD-N` badge, clean Queue Edit, clean `prompt-history.json`, clean `CancelTurn`/`ResendCancelled`, `clear_after_send` keeps PRD dev active | **PASS** | `prd_flow` (`item1.preview == "echo PRD_SEND_ONE"`, `PromptHistory` free of wrapper, `QueueEdit` preserves `prd_id`, `TurnCancelled` & `PromptRestored` return `"clean user prompt"`) + `prd_tests` (`clear_after_send` preserves `PrdDev` while `SendMode` resets to `Send`, Queue view renders `PRD-N` badges). |
| **M25.2d** | Chat top-level composer supports `Normal \| PRD dev` (refused on card answers), tags `Post.prd_id`, wraps routed agent inbox messages | **PASS** | `am-engine/src/chat.rs:342-343,505-508` + `prd_flow` (`Post.body == "Build checkout flow"`, `Post.prd_id == Some("PRD-1")`, clean `"chat"` prompt history, inbox file contains `[PRD-1 Development Mode]`) + `prd_tests` (`ChatPost` body clean, `messages` contains wrapped body). |
| **M25.2e** | Mode & PRD persist per floor/target in `index.json` across restarts; deleted PRDs fail queued items & reset to Normal; archived/done PRDs warn & block Send | **PASS** | `prd_flow::composer_prefs_persist_across_restart_and_clean_on_remove_agent` (survives reopen, cleans agent pref on `RemoveAgent`), `prd_flow::cancel_turn_restores_clean_prompt_and_deleted_prd_fails_queued_item` (`"PRD-1 was deleted"`), `prd_flow` archived refusal on `QueueAdd` & `ChatPost`, and `prd_tests` archived/done UI send block. |
| **M25.2f** | M24b multi-window isolation: `ComposerCtx.prds` from `floor_snapshot_by_id`; Window B / Pop-out isolated from Window A / Main; `Open ↗` focuses Main on `Screen::Prds` | **PASS** | `screens/composer.rs:39` (`ComposerCtx.prds`) + `prd_tests::m24b_multi_window_prd_isolation_across_main_moved_and_popout` (Moved Window B `"Folder B Exclusive Spec"` isolated from Main Floor A, Pop-out renders Floor B PRDs, `OpenInMainTarget::Prd` focuses Floor B at `Screen::Prds`) + `moved_win_tests` (19/19). |
| **M25.3a** | `Card.prd` backward-compatible with pre-M25 `tasks.json`, normalizes `prd-N` -> `PRD-N`, supports `BoardCreate`/`BoardEdit` under `tasks.json.lock` & concurrent agent edits | **PASS** | `am-core/src/board_tests.rs::card_prd_is_backward_compatible_normalizes_and_patches` + `prd_flow::concurrent_tasks_json_card_prd_and_protocol_md_verification` (agent lowercase `"prd-1"` normalized alongside `BoardCreate` & `BoardEdit` on disk). |
| **M25.3b** | Generated `PROTOCOL.md` documents `"prd": "PRD-1"`, `.agentmonitor/prds/` read-only PRDs, and `board.md` milestone convention | **PASS** | `am-engine/src/protocol.rs::protocol_md_documents_prds_and_card_prd_field` + `prd_flow::concurrent_tasks_json_card_prd_and_protocol_md_verification` (reads live generated `PROTOCOL.md` on floor). |
| **M25.3c** | Board stays clean with 0 PRDs (`◫ PRDs` button only); with PRDs shows parent summary strip (`done/total`), PRD filter, `Columns \| By PRD` view, card badges, Card Detail & New Card pickers | **PASS** | `screens/board.rs` verified + `prd_tests::board_and_plan_prd_linkage_and_external_open_guard` (0-PRD & multi-PRD draws, `BoardPrdFilter`, `BoardViewMode::ByPrd`, `NewCardOpen` inheriting active PRD filter, `BoardPrd` assign & clear). |
| **M25.3d** | Plan stays clean with 0 PRDs; with PRDs surfaces right-rail `PRDs` panel with progress, `find_plan_milestones`, and `Open / Edit`, `Cards`, `Develop with lead` | **PASS** | `am-core/src/prd.rs::find_plan_milestones_uses_whole_token_and_ignores_code_fences` + `screens/plan.rs` verified + `prd_tests::board_and_plan_prd_linkage_and_external_open_guard` (`find_plan_milestones`, `PlanDevelopWithLead`, 0-PRD & populated Plan draws). |

---

## 4. `M25-T02` & `M25-T03` Real-File / PTY & `AM_DEMO=1` Smoke Check

- **Real-file / PTY verification (`M25-T02`):** Exercised directly by `am-engine/tests/prd_flow.rs` against real temp project folders, real `index.json` / `PRD-<N>.md` / `tasks.json` / `PROTOCOL.md` / `prompt-history.json` files on disk, and live `cmd.exe` PTY sessions (`Normal` vs `PRD dev` Send, Steer, attachments, back-to-back PTY delivery, Chat wake delivery, SHA-256 disk-conflict refusal, >1 MiB & UTF-8 refusal).
- **`AM_DEMO=1` startup smoke check (`M25-T03`):** Built `D:\Koding\AgentMonitor\app\target-m25-test\debug\agent-monitor.exe` and launched with `AM_DEMO=1` and `PATH` prefixed with `C:\msys64\mingw64\bin`:
  - Child PID: `58532`
  - Process stayed alive cleanly (`HasExited = False`)
  - Main window title observed: `Agent Monitor 0.2.0 (89315ee)`
  - Stopped child PID `58532` cleanly by PID only (`Stopped_Exited = True`; host `agent-monitor.exe` untouched)
  - `explorer.exe` PIDs unchanged (`12708,27812`) and `%TEMP%\.agentmonitor` absent (`False`)
- Interactive GUI click-through / dark & light screenshots (`M25-T03`): **Manual / Not Run** (deferred to avoid stealing user focus/cursor; all screens, modals, narrow layouts, and multi-window states drawn in `prd_tests.rs` and `moved_win_tests.rs`).

---

## 5. Hygiene

- `%TEMP%\.agentmonitor`: **Absent** (`False`) before tests, after tests, and after `AM_DEMO=1` smoke check.
- `explorer.exe` PIDs: **Unchanged** (`12708,27812`).
- `D:\Koding\AgentMonitor\app\target-m25-test`: **Deleted** (`Test-Path` = `False`).
- Working tree: zero commits, stashes, or reverts; zero edits to product or test files.
