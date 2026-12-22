# M26a acceptance report (AMN-148)

Date: 2026-12-22. Tester: m26a-test-3 (continues m26a-test). Product source untouched. Disposable floors, private `AM_DATA_DIR`/`APPDATA` in tests, `CARGO_TARGET_DIR=app/target-m26a-test` (deleted afterwards). Claude limits during the run: 5h 4%, weekly 89% (below 95%).

**Verdict: FAIL.** One confirmed product defect in A2 (duplicate rewrite). A1, A3, A4 PASS at the automated/engine/adapter level.

## Per criterion

| ID | Result | Evidence |
|---|---|---|
| A1 Templates | PASS | `am-core prd_template` units (stripping, ref-style image definitions removed, code kept, stale edit refused, 1 MiB exact ok / +1 refused, lock + recovery) and `tests/m26a_acceptance.rs::templates_refuse_corrupt_index_and_preserve_literal_examples` (rename, reopen, stale refused, corrupt index refused and left byte-identical). `am-engine tests/m26a_templates.rs`: two floors see the same catalog, rename refreshes the other floor, delete leaves the instantiated PRD. |
| A2 Duplicate | **FAIL** | Engine `archived_duplicate_and_interrupted_publication_recovery` PASS (archived source, new Draft, equal timestamps, owner/milestone, source bytes, tasks/prefs unchanged, interrupted publication cleaned at restart). `prd_flow::m26a_asset_import_and_duplicate_are_independent` PASS. am-app prd tests PASS (Save & duplicate, Duplicate saved version, save-conflict cancels the duplicate). **Defect:** `rewrite_destinations` rewrites the last `assets/PRD-N/` in the span, so a title containing the prefix gets edited and the real destination is not. |
| A3 Images | PASS | Engine: PNG/JPG/WebP/GIF import; 25,000,000 ok / 25,000,001 refused; 100,000,000 total ok / over refused; 8193-axis refused; hard-linked managed file refused; **new** `m26a_links.rs`: renamed text as .png, a directory named .png and an SVG refused (1 good of 4), a junction swapped in for the managed asset dir is refused/not followed and nothing is written through it. am-app: PRD-only resolver, picker filter, insert at caret, Unicode/CRLF round trip (`workflow` render/parse test). No remote fetch path exists (resolver accepts only engine handles; URL test in `screens/md.rs`). Not exercised: a real 2-window drop (adapter tests only). |
| A4 Delivery + regressions | PASS | `isolated_worker_receives_original_floor_asset_paths_in_queue_and_chat` (isolated worktree, queue and chat, correct original-floor paths). `prd_flow` 8/8 (M25 conflicts, composer, cancel/restore, board links). am-app bin 612/612, am-core 358 lib + suites all pass except the one below. |

## Decision on the known failing test

`am-core tests/m26a_acceptance duplicate_only_rewrites_image_destination_even_when_title_contains_same_prefix`: **the product is wrong, the test is right.** Input `![alt](assets/PRD-1/a.png "literal assets/PRD-1/example")` → PRD-2 gives `![alt](assets/PRD-1/a.png "literal assets/PRD-2/example")`. The plan says rewrite *destinations* and keep literal content. Impact: the copy's image still points at the source asset folder, so deleting the source breaks the copy and the title is corrupted. Fix (for a developer): replace only at the destination's offset (`rfind` → the first occurrence after the `(`, or use the parser's dest range) in `crates/am-core/src/prd_asset.rs::rewrite_destinations` (also reference definitions). Not fixed here.

## Workspace gates

- Build/tests: am-core all suites, `am-engine --no-default-features` tests `m26a_acceptance` (4 pass, 1 ignored helper), `m26a_templates`, `m26a_links`, `prd_flow` (`--test-threads=1`), `am-app --no-default-features --bin agent-monitor` 612 pass.
- `cargo fmt --all -- --check`: FAIL, many files outside M26a (am-app app.rs/view.rs/engine_backend.rs, am-core lib.rs/workflow.rs, am-engine chat/floor/lib/queue…). Test files formatted.
- `cargo clippy --workspace --all-targets --no-default-features -- -D warnings`: FAIL at `am-engine/src/workflow_drift.rs:315` (needless borrow, M26b file); later crates not reached. M26a's earlier unused `PrdMsg::ListItemEdit` warning was not re-checked.
- Not done: full `cargo test --workspace`, live Iced run with a real second app (production app owns the singleton), package build.

## Tests added

`crates/am-engine/tests/m26a_links.rs` (new), plus earlier `crates/am-core/tests/m26a_acceptance.rs`, `crates/am-engine/tests/m26a_acceptance.rs`, `m26a_templates.rs`.

## Retest — 2026-12-22 (AMN-163)

Tester: m26a-retest. AMN-160 fixes verified using disposable floors and private AM_DATA_DIR, APPDATA and LOCALAPPDATA. Product and repository test sources untouched.

**Verdict: FAIL (release gate). A1–A4 PASS at automated/engine/adapter level.** The original A2 defect is resolved. The plan explicitly requires Clippy with `-D warnings`; four distinct M26a warnings remain, so the milestone does not meet the gate.

| ID | Result | Retest evidence |
|---|---|---|
| A1 | PASS | Core template units and m26a_acceptance (3/3 overall), engine m26a_templates (1/1), app template preview/custom creation. Cross-floor rename and deletion independence, stale edits, stripping, exact size limit and restart rechecked. |
| A2 | PASS | Independently compiled an external engine fixture using two distinct PNGs and CRLF body text. Both image titles and alt text included literal source prefix; two inline images on one line, one angle-bracket destination, and reference-style image/angle-bracket definition. Verified exact expected body with only actual destinations changed, source Markdown unchanged, then deleted source and asserted source asset directory absent, copied image bytes equal originals, and successful engine thumbnail decode of both copied images. Core original failing regression and only_destination_is_rewritten passed. Archived duplication and unpublished recovery passed; app dirty duplicate and save-conflict tests passed; prd_flow independence passed. |
| A3 | PASS | Engine m26a_acceptance formats, exact decimal caps, oversized and dimension bomb, hardlink refusal; m26a_links 1/1 incl. junction and malformed sources. App gallery insertion/stale inventory, PRD-only resolver and core Unicode/CRLF round trip passed. Real two-window OS drop and live UI interaction remain unexercised (adapter coverage). |
| A4 | PASS | Engine isolated worker queue and chat with/without image paths, prd_flow 8/8, app M25 board/editor/composer regressions and M24 workflow tests. |

### Gates

- `cargo fmt --all -- --check`: PASS (exit 0 both initial and final).
- `cargo clippy --workspace --all-targets`: exit 0, four distinct warnings. All four are M26a code:
  - `crates/am-app/src/prd.rs:701`: dead code, `PrdMsg::ListItemEdit` never constructed.
  - `crates/am-app/src/screens/prd.rs:1939`: needless_borrows_for_generic_args, borrowed format argument.
  - `crates/am-app/src/screens/prd.rs:2071`: same needless borrow.
  - `crates/am-app/src/attach.rs:166` / :223: items_after_test_module, M26a pick_images after test module.
- `cargo clippy --workspace --all-targets -- -D warnings`: FAIL (exit 101), all four above reported as errors. No M26b workflow_drift needless-borrow warning remains. Zero warnings required by plan.
- `cargo test -p am-core -p am-engine -p am-app --no-fail-fast -- --test-threads=1`: PASS exit 0 (default features). App 614 passed, core 405 passed (1 ignored), engine 821 passed (413 units, 408 integration, 10 ignored). Total 1,840 passed, 0 failed, 11 ignored. Initial test run stopped with a known M26b Windows Job Object test failure (`job_terminates_gated_synthetic_process_tree`, assertion parent exit unsuccessful) which passed on full retry. Other packages' own tests, standalone workspace build and live Iced run were outside this retest execution. No release package attempted.
- Isolation: no project commits or product/test edits. Fixture Git commits generated only within disposable test repositories by existing tests. %TEMP%/.agentmonitor absent after tests. All builds used dedicated target-m26a-retest. Automatic command policy rejected deletion of that exact directory twice; cleanup is outstanding for lead. Private fixture source and logs are available in the agent folder.
