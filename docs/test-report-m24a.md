# Test report M24a (Project workflow file — AGENTS.md), 2026-12-19, card AMN-90

Tester: `m24a-test`. Build dir: `D:\Koding\AgentMonitor\app\target-m24a-test` (deleted on completion).  
No product or test files were modified. Added `docs/m24a-shots/01-floor-flag-banner-dark.png` (real-app `AM_DEMO=1` screenshot).

## Result: PASS (all automated suites, static checks, real-engine round-trip, parent-trap bridge, and live `agy` check pass; live `claude` CLI probe blocked by 5h quota limit and interactive/light-theme GUI screenshots not captured to avoid interfering with the user's running desktop session)

### Summary of Findings
1. **All M24a-T01 automated checks pass with zero warnings and zero failures:**
   - `cargo fmt --all -- --check`: exited 0.
   - `cargo clippy --workspace --all-targets -- -D warnings`: exited 0 (0 warnings).
   - `cargo clippy -p am-engine --no-default-features -- -D warnings`: exited 0 (0 warnings).
   - `cargo test -p am-core`: **354 passed, 0 failed, 1 ignored** (`312` unit + `2` `activity_m12` + `1` ignored `speed_four_full_files_open_and_search` + `8` `assist_m11` + `22` `core_contract` + `9` `meeting_m10` + `1` `smoke`).
   - `cargo test -p am-app -- --test-threads=1`: **527 passed, 0 failed**.
   - `cargo test -p am-engine --lib -- --test-threads=1`: **370 passed, 0 failed**.
   - Integration suites (`--test-threads=1`): `workflow_flow` (**6 passed, 0 failed**), `engine_flow` (**15 passed, 0 failed**), `engine_extra` (**23 passed, 0 failed**), `cancel_flow` (**29 passed, 0 failed**), `queue_flow` (**8 passed, 0 failed**), `assist_flow` (**17 passed, 0 failed**).
   - Static `M24a.2f` boundary verified via `Select-String`: `crates/am-app/src/screens/workflow.rs` has zero `am_core` or `am_engine` imports, and `am-app` performs zero direct workflow file I/O.
2. **M24a-T02 real-engine & real-CLI verification (isolated `%TEMP%\am-m24a-t02`, deleted after):**
   - **Exact round-trip:** Copied `D:\Koding\AgentMonitor\.agentmonitor\agents\lead\attachments\q-ed56e5199b\CLAUDE.md` (20,847 bytes) and ran `EngineCommand::WorkflowOpen { target: WorkflowTarget::ClaudeMd }` followed by `EngineCommand::WorkflowSave` with zero edits through the real `am_engine::Engine`. Input and output SHA-256 hashes matched byte-for-byte (`c6563d47fab8b1d4b9acc0fdb320bd8a10aa0c94749ac8bfdb6ac14fd119e534`).
   - **Parent-`CLAUDE.md` trap + local bridge:** Created `%TEMP%\am-m24a-t02\CLAUDE.md` (SHA-256 `c376dab81295d951ad1eccf99f7cfcf3f6bc97e5b2610ecd30395845a16727c0`) and `%TEMP%\am-m24a-t02\child\`. Real `am_engine::Engine` flagged `child`, reported `parent_file`, saved a new `AGENTS.md` with codeword `M24A_ORCHID_9472` and `write_claude_bridge = true`, created `child\CLAUDE.md` containing `@AGENTS.md\n` (`BridgeAction::Create`), and left parent `%TEMP%\am-m24a-t02\CLAUDE.md` SHA-256 unchanged (`c376dab81295d951ad1eccf99f7cfcf3f6bc97e5b2610ecd30395845a16727c0` before and after).
   - **Live CLI probes in `child`:** `agy --no-server --model gemini-4-hydrogen-low --print-timeout 60s -p "What is the codeword in AGENTS.md? Reply with just the codeword."` (`agy` `1.6.0`) exited 0 and returned **`M24A_ORCHID_9472`**. Live `claude --model claude-haiku-5-5 --permission-mode bypassPermissions --tools "" -p "..."` (`claude` `2.1.353`) exited 1 due to the user's 5-hour quota limit (`You've hit your 5-hour limit · resets 8:40pm (Asia/Jakarta) · out of usage credits`), recorded under **Not Run / Blocked** below (`@AGENTS.md` bridge behavior on `claude` `2.1.353` was verified earlier today in `M24a-S01`, `docs/research-subscriptions.md` §7).
3. **M24a-T03 real-app visual capture (`docs/m24a-shots/`):**
   - Captured `01-floor-flag-banner-dark.png` (1360x860 client, `AM_DEMO=1` with isolated `APPDATA`/`LOCALAPPDATA`, Win32 `PrintWindow(..., PW_RENDERFULLCONTENT)`) without touching the user's running Agent Monitor window. Confirms tab bar flag badge placed after M23.6 `● working` pill and outside M17 `! 10` alert badge with `×` unclipped, sidebar `Workflow` dot below `Plan`, and Floor missing-workflow banner with `Create workflow` + `Dismiss`.
   - Interactive/light-theme views (Creator, Editor, Save Review modal, 20-tab crowded strip, Light theme) were **Not Run** in the live GUI because `PostMessage` mouse clicks did not trigger unfocused `winit` controls and sending foreground focus / synthetic cursor input (`SetForegroundWindow` / `SendInput`) would interfere with the user's active desktop session (`AM_VIEW` has no `workflow` / `theme` shortcut). All UI states are covered by `am-app::app::workflow_tests` (7 tests) and `screens::tabs::tests`.

---

## Acceptance Criteria Matrix

| Code | Criterion | Result | Evidence |
|---|---|---|---|
| **M24a.0a** | Claude Code `--resume` and `/clear` re-read behavior for `CLAUDE.md`/`@AGENTS.md` probed & documented in `research-subscriptions.md` §7 with `[V]` | **PASS** | `docs/research-subscriptions.md` §7.3 (`S01a — Claude --resume` and `S01a — Claude /clear`, `claude` `2.1.353`, `[V]`) |
| **M24a.0b** | Gemini CLI `@AGENTS.md` import inside `GEMINI.md` probed & documented; `GEMINI.md` bridge enabled only if `[V]` and floor has Gemini agent | **PASS** | `docs/research-subscriptions.md` §7.3 (`S01b`, `gemini.cmd` `0.74.1`, login refused `[U]`); `am-core/src/workflow.rs:15` sets `GEMINI_IMPORT_VERIFIED: bool = false`; `workflow_flow.rs` |
| **M24a.0c** | Cursor CLI availability checked & documented (`[V]` or `[U]`); G1 & G2 tables recorded in `research-subscriptions.md` §7 | **PASS** | `docs/research-subscriptions.md` §7.1 (G1), §7.2 (G2), §7.3 (`S01c`, `cursor-agent` not installed `[U]`) |
| **M24a.1a** | Root scan matches fixed names case-insensitively (`CLAUDE.md`, `AGENTS.md`, `.claude/CLAUDE.md`), zero AI & zero `regex` crate; `.agentmonitor/`, `GEMINI.md`, `CLAUDE.local.md` do not silence flag | **PASS** | `am-core/Cargo.toml` (no `regex`), `am-core::workflow::tests::name_matchers_are_ascii_case_insensitive_and_exclude_non_root_files`, `workflow_flow::root_scan_matches_case_insensitive_names_and_ignores_non_root_files` |
| **M24a.1b** | Missing-workflow flag shows on tab bar (after M23.6 pill, outside M17 combined badge, no clip of `×`) and as floor header banner; never on Welcome screen | **PASS** | `am-app::app::workflow_tests::{flag_visibility_dismiss_and_show_again_round_trip, tab_badge_never_collides_with_m23_6_or_m17_and_keeps_close_unclipped_at_20_tabs}`; screenshot `docs/m24a-shots/01-floor-flag-banner-dark.png` |
| **M24a.1c** | Parent folder up to drive root with `CLAUDE.md`/`AGENTS.md` still flags child folder and adds `"A parent folder's file also applies: <path>"` | **PASS** | `workflow_flow::parent_folder_detected_and_local_bridge_never_modifies_parent`, `am-app::app::workflow_tests::half_covered_parent_note_and_refused_file_states_render`, M24a-T02 real-engine check (`parent_file` detected on `%TEMP%\am-m24a-t02\CLAUDE.md`) |
| **M24a.1d** | Dismissing flag hides tab mark and banner, leaves quiet `"Workflow: none · Create"` + `"Show again"`, persists per folder in `app.json`, survives restart and `TabStore::save` | **PASS** | `am-core::appstate::tests::workflow_flag_dismissed_defaults_empty_and_roundtrips`, `workflow_flow::dismiss_flag_persists_across_restart_and_tabstore_save`, `am-app::app::workflow_tests::flag_visibility_dismiss_and_show_again_round_trip` |
| **M24a.1e** | Flag re-checks at floor open, immediately after save, and every ~5 s scan (external add/delete updates UI) | **PASS** | `workflow_flow::root_scan_matches_case_insensitive_names_and_ignores_non_root_files` |
| **M24a.2a** | Parser splits only at `# ` / `## ` at col 0 outside ` ``` ` / `~~~` fences; `###`+ stays in body; leading text is Intro; flat `- ` / `* ` / `1. ` only for List; nested/tables/fences/sub-headings open as Description (`kept_verbatim: true`) | **PASS** | `am-core::workflow::tests::{parse_and_render_roundtrip_example_claude_md_byte_exact, parse_and_render_roundtrip_all_edge_fixtures_byte_exact}` |
| **M24a.2b** | Byte-for-byte round trip `render(parse(f)) == f` on exact 181-line example `CLAUDE.md` + LF/mixed/BOM/no-EOF/fences/setext/front-matter/tables; editing/renaming one section keeps others byte-identical | **PASS** | `am-core::workflow::tests::{parse_and_render_roundtrip_example_claude_md_byte_exact, parse_and_render_roundtrip_all_edge_fixtures_byte_exact, editing_or_renaming_one_section_leaves_others_byte_identical}`, `workflow_flow::open_refuses_oversized_and_non_utf8_and_roundtrips_example_file`, M24a-T02 real-engine round-trip (`sha256=c6563d47fab8b1d4b9acc0fdb320bd8a10aa0c94749ac8bfdb6ac14fd119e534`, 20,847 bytes unchanged) |
| **M24a.2c** | Creator offers generic From template (no AM specifics/models, `<...>` placeholders) & Empty; add/remove/reorder sections, List/Description conversion guards & Preview | **PASS** | `am-core::workflow::tests::{templates_are_generic_and_roundtrip_cleanly, list_description_conversion_guards_work}`, `am-app::app::workflow_tests::{creator_template_and_empty_flows_save_with_bridge_and_clear_flag, list_and_description_conversion_guards_and_dirty_tracking}` (live GUI screenshots Not Run; see below) |
| **M24a.2d** | Editor supports switching between `AGENTS.md`, `CLAUDE.md`, `.claude/CLAUDE.md`, dirty dots, empty warning, `"Kept as written"` chip + tooltip, Reload, Open in editor | **PASS** | `am-app::app::workflow_tests::{list_and_description_conversion_guards_and_dirty_tracking, conflict_reload_and_compare_and_read_only_save_failed}` (live GUI screenshots Not Run; see below) |
| **M24a.2e** | Opening file >1 MB or invalid UTF-8 refused cleanly without corruption | **PASS** | `workflow_flow::open_refuses_oversized_and_non_utf8_and_roundtrips_example_file`, `am-app::app::workflow_tests::half_covered_parent_note_and_refused_file_states_render` |
| **M24a.2f** | `am-app` performs zero workflow file reads/writes; `screens/workflow.rs` imports neither `am_core` nor `am_engine` | **PASS** | Static `Select-String` check on `crates/am-app/src/screens/workflow.rs` (0 imports of `am_core`/`am_engine`) and all `crates/am-app/src/**/*.rs` (0 direct `std::fs` workflow file I/O) |
| **M24a.3a** | Save checks on-disk SHA-256 against `expect_hash` (and non-existence for new files); mismatch emits `SaveConflict`, writes 0 bytes, offers Reload & Compare diff | **PASS** | `am-core::workflow::tests::diff_hunks_produces_expected_context_and_changes`, `workflow_flow::save_detects_conflicts_before_writing_and_notifies_only_running_non_assist_agents`, `am-app::app::workflow_tests::conflict_reload_and_compare_and_read_only_save_failed` |
| **M24a.3b** | Save writes atomically via `atomic_write`; write failures emit `SaveFailed` + `workflow.save` fault without partial files | **PASS** | `workflow_flow` (`save_detects_conflicts...`), `am-app::app::workflow_tests::conflict_reload_and_compare_and_read_only_save_failed`, `am-engine` `error_codes_tests` (inside `am-engine --lib` 370/370) |
| **M24a.3c** | Saving `AGENTS.md` with Claude bridge on creates/prepends `@AGENTS.md` in local `<root>/CLAUDE.md` (preserving BOM & EOL, no-op if present), never touching parent `CLAUDE.md` | **PASS** | `am-core::workflow::tests::bridge_planning_handles_create_prepend_bom_and_fences`, `workflow_flow::parent_folder_detected_and_local_bridge_never_modifies_parent`, M24a-T02 real-engine save (`child\CLAUDE.md` = `"@AGENTS.md\n"`, parent SHA-256 unchanged) |
| **M24a.3d** | Saving with "Tell running agents" on queues `QueueSource::App` re-read prompt (`Delivery::Idle`) for running non-archived, non-assist agents without restarting; respects paused queues | **PASS** | `workflow_flow::save_detects_conflicts_before_writing_and_notifies_only_running_non_assist_agents` |
| **M24a.3e** | Every provider's fresh start brief (`start_prompt`, `temp_prompt`) names root workflow file (`Project rules: <path>. Read it first.`), incl. custom & worktree temps, respecting L1 Claude no-double-load | **PASS** | `workflow_flow::start_brief_fallback_line_respects_l1_claude_no_double_load_and_all_providers` + M24a-T02 live `agy` `1.6.0` verified reading `AGENTS.md` directly |
| **M24a.3f** | `"Read by:"` reflects provider rules (G1/G2), updates dynamically with bridge toggle in Save Review, and surfaces half-covered folders on floor header | **PASS** | `am-core::workflow::tests::compute_reach_covers_all_providers_and_parent_trap`, `am-app::app::workflow_tests::{half_covered_parent_note_and_refused_file_states_render, save_review_bridge_toggle_updates_read_by_dynamically}` |

---

## M24a-T01: Automated Checks

All commands ran in `D:\Koding\AgentMonitor\app` with `PATH` prepended with `C:\msys64\mingw64\bin` and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m24a-test` (deleted afterwards):

- `cargo fmt --all -- --check`: **exited 0**
- `cargo clippy --workspace --all-targets -- -D warnings`: **exited 0 (0 warnings)**
- `cargo clippy -p am-engine --no-default-features -- -D warnings`: **exited 0 (0 warnings)**
- `cargo test -p am-core`: **354 passed, 0 failed, 1 ignored** (`312` unit + `2` `activity_m12` + `1` ignored `speed_four_full_files_open_and_search` + `8` `assist_m11` + `22` `core_contract` + `9` `meeting_m10` + `1` `smoke`)
- `cargo test -p am-app -- --test-threads=1`: **527 passed, 0 failed**
- `cargo test -p am-engine --lib -- --test-threads=1`: **370 passed, 0 failed**
- `cargo test -p am-engine --test workflow_flow -- --test-threads=1`: **6 passed, 0 failed**
- `cargo test -p am-engine --test engine_flow -- --test-threads=1`: **15 passed, 0 failed**
- `cargo test -p am-engine --test engine_extra -- --test-threads=1`: **23 passed, 0 failed**
- `cargo test -p am-engine --test cancel_flow -- --test-threads=1`: **29 passed, 0 failed**
- `cargo test -p am-engine --test queue_flow -- --test-threads=1`: **8 passed, 0 failed**
- `cargo test -p am-engine --test assist_flow -- --test-threads=1`: **17 passed, 0 failed**
- Static `M24a.2f` check: `Select-String -Path crates/am-app/src/screens/workflow.rs -Pattern "am_core|am_engine"` returned only the doc comment on line 5; `Select-String` across `crates/am-app/src/**/*.rs` confirmed zero direct workflow file I/O.

---

## M24a-T02: Real-Engine & Real-CLI Verification

Executed via an isolated probe binary in `%TEMP%\am-m24a-t02-probe` against `am_engine::Engine` (`start_sessions: false`, isolated `app.json` and `.claude.json`) and scratch folders in `%TEMP%\am-m24a-t02` (all deleted afterwards; `D:\Koding\CLAUDE.md` untouched):

1. **Exact example `CLAUDE.md` round-trip:**
   - Copied `D:\Koding\AgentMonitor\.agentmonitor\agents\lead\attachments\q-ed56e5199b\CLAUDE.md` (20,847 bytes).
   - Ran `EngineCommand::WorkflowOpen { target: WorkflowTarget::ClaudeMd }` -> `EngineCommand::WorkflowSave` with zero edits.
   - Input SHA-256 == `WorkflowLoaded.hash` == `WorkflowSaveResult.hash` == output SHA-256: `c6563d47fab8b1d4b9acc0fdb320bd8a10aa0c94749ac8bfdb6ac14fd119e534`.
2. **Parent-`CLAUDE.md` trap & local bridge:**
   - Parent `%TEMP%\am-m24a-t02\CLAUDE.md` SHA-256 before save: `c376dab81295d951ad1eccf99f7cfcf3f6bc97e5b2610ecd30395845a16727c0`.
   - Opened `%TEMP%\am-m24a-t02\child`: `WorkflowStatus` confirmed `flagged = true` and `parent_file = Some(...\am-m24a-t02\CLAUDE.md)`.
   - Saved `AGENTS.md` (codeword `M24A_ORCHID_9472`) with `write_claude_bridge = true`: `child\CLAUDE.md` created with `"@AGENTS.md\n"` (`BridgeAction::Create`), parent SHA-256 unchanged (`c376dab81295d951ad1eccf99f7cfcf3f6bc97e5b2610ecd30395845a16727c0`).
3. **Live CLI probes inside `%TEMP%\am-m24a-t02\child`:**
   - `agy --no-server --model gemini-4-hydrogen-low --print-timeout 60s -p "What is the codeword in AGENTS.md? Reply with just the codeword."` (`agy` `1.6.0`): **PASS** (`AGY_EXIT=0`, output `M24A_ORCHID_9472`).
   - `claude --model claude-haiku-5-5 --permission-mode bypassPermissions --tools "" -p "What is the codeword in AGENTS.md? Reply with just the codeword."` (`claude` `2.1.353`): **Not Run / Blocked by quota** (`CLAUDE_EXIT=1`: `You've hit your 5-hour limit · resets 8:40pm (Asia/Jakarta) · out of usage credits`). Local `@AGENTS.md` bridge visibility in `claude` `2.1.353` was previously confirmed `[V]` in `M24a-S01` (`docs/research-subscriptions.md` §7.3).
   - Parent `%TEMP%\am-m24a-t02\CLAUDE.md` SHA-256 re-verified unchanged (`C376DAB81295D951AD1ECCF99F7CFCF3F6BC97E5B2610ECD30395845A16727C0`) before deleting scratch directories.

---

## M24a-T03: Real-App Screenshots (`docs/m24a-shots/`, `AM_DEMO=1`) & Not Run

- **Captured:**
  - `docs/m24a-shots/01-floor-flag-banner-dark.png` (1360x860 client, dark theme, `AM_DEMO=1`, isolated `APPDATA`/`LOCALAPPDATA`, captured via Win32 `PrintWindow(..., PW_RENDERFULLCONTENT)` on our own spawned PID only): confirms tab bar flag badge placed after M23.6 `● working` pill and outside M17 `! 10` alert badge with `×` unclipped (`2 of 20 tabs`), sidebar `Workflow` item with flag dot below `Plan`, and Floor missing-workflow banner (`No CLAUDE.md or AGENTS.md in this folder. Agents start without project rules.` + `Create workflow` + `Dismiss`).
- **Not Run (blocked by non-interference / focus & quota):**
  - **Interactive M24a GUI screenshots (Creator, Editor, Save Review modal, 20-tab strip, Light theme):** Unfocused `PostMessage` mouse clicks do not activate `winit` UI controls, and grabbing foreground focus or driving global cursor/keyboard input (`SetForegroundWindow` / `SendInput`) would interfere with the user's running desktop session (`AM_VIEW` has no `workflow` or `theme` startup flag). All Creator, Editor, Conflict Compare, Save Review modal, and 20-tab layout states are verified in `am-app::app::workflow_tests` and `screens::tabs::tests`.
  - **Live `claude` `2.1.353` codeword probe in M24a-T02:** Blocked at test time by Claude 5-hour usage limit (`resets 8:40pm Asia/Jakarta`).
