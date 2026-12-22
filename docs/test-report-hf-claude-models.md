# HF-Claude-Models acceptance test (AMN-162)

Date: 2026-12-22. Tester: hfc-test.

**Verdict: PASS for HF-Claude-Models acceptance, with an existing strict workspace Clippy exception.** All functional regression suites passed. No hotfix defects found.

## Acceptance evidence

- HFC-1 — PASS. Developer's fixture passes all 16 expected models, ignores unrelated keys and rejects missing/partial JSON. Added independent-source fixture to exercise options arrays (string, id, modelId, model, value), access map, deduplication, numeric 5.10 > 5.9 sorting, dated IDs, wrong types and invalid model identifiers. Passed.
- HFC-2 — PASS. Targeted app tests (both HFC backend cases and demo refresh test) passed. Source inspection: provider refresh supported, button disables during refresh, result line is rendered from ModelsRefresh, failure preserves previous list. Developer covers asynchronous mock result and defaults/skip settings; added missing-cache provider-state test.
- HFC-3 — PASS for cache and CLI argument compatibility. Engine launch-spec fixture provider::tests::claude_launch_line passed for the new 5.6 values. Actual cache yielded all 16 model IDs below. Each mapped argument matched a real costs-cache key and `claude --model <id> --help` returned success. The installed CLI help specifies aliases or full model names. This establishes CLI syntax and cache membership. Server authorization and model execution were outside the live check.
- HFC-4 — PASS. Developer's persistence/read-only fixture passed, including last-good list retention after missing cache. The live test read the actual user cache using read_claude_known_models and refresh_with with no store path and no publication. Exact byte comparison and modified timestamp comparison passed both immediately after refresh and after all CLI help calls.
- HFC-5 — PASS for regression and standard Clippy. Strict workspace Clippy remains failing on existing unrelated app warnings detailed below.

## Live model mapping

| Display model | CLI `--model` value |
|---|---|
| opus-5.6 | claude-opus-5-6 |
| opus-5.5 | claude-opus-5-5 |
| opus-5 | claude-opus-5 |
| opus-4.8 | claude-opus-4-8 |
| opus-4.7 | claude-opus-4-7 |
| opus-4.6 | claude-opus-4-6 |
| claude-opus-4-5-20251101 | claude-opus-4-5-20251101 |
| sonnet-5.6 | claude-sonnet-5-6 |
| sonnet-5.5 | claude-sonnet-5-5 |
| sonnet-5 | claude-sonnet-5 |
| sonnet-4.6 | claude-sonnet-4-6 |
| haiku-5.5 | claude-haiku-5-5 |
| claude-haiku-4-5-20251001 | claude-haiku-4-5-20251001 |
| fable-5.2 | claude-fable-5-2 |
| fable-5.1 | claude-fable-5-1 |
| fable-5 | claude-fable-5 |

All 16 CLI help checks passed. No model turn or app launch was performed.

## Added tests

- `crates/am-engine/tests/hfc_tester.rs`: independent cache data shapes and numeric sorting, invalid cache responses, and opt-in read-only local cache/CLI mapping check.
- `crates/am-app/src/engine_backend/tests.rs`: offline models and failure notes remain visible after missing cache.

## Regression results

| Command | Result |
|---|---|
| cargo test -p am-core | 405 passed, 0 failed, 1 ignored |
| cargo test -p am-engine -- --test-threads=1 | 821 passed, 0 failed, 10 ignored (413 unit, 408 integration) |
| cargo test -p am-engine --test hfc_tester -- --include-ignored --nocapture --test-threads=1 | 2 passed, 0 failed, including live opt-in |
| cargo test -p am-app --bins | 614 passed, 0 failed |
| cargo clippy -p am-core -p am-engine --all-targets -- -D warnings | Exit 0 |
| cargo clippy --workspace --all-targets | Exit 0, known app warnings |
| cargo clippy --workspace --all-targets -- -D warnings | Exit 101, known app warnings |

All engine integrations ran sequentially. The separately opted-in live check is ignored in the normal suite. The M26a destination-rewrite regression now passes, including the new destination-offset test. No rerun was needed.

## Defects and gate exception

No hotfix defect found. Strict workspace Clippy still fails on pre-existing M26 app code, consistent with developer's report and M26a fix report:

- crates/am-app/src/prd.rs:701 — unused ListItemEdit variant.
- crates/am-app/src/screens/prd.rs:1939, 2071 — needless generic argument borrows.
- crates/am-app/src/attach.rs:166 — items after test module.

These prevent a warning-free strict workspace gate. No product code was modified. App tests used fixtures, and the live cache bytes and mtime were unchanged. No project commits. Temporary test build directory removed.
