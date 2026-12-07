# Tester (worker-m2-test), 2026-11-14, M2-T01..T03

Done: am-app gaps (LoginChecked arm, health mapping on row, `god` unreserved); +6 engine tests (provider_wiring 5, floors 1); `cargo test --workspace` 215 pass; clippy -D warnings and fmt clean. Live: agy and opencode brief proof pass (no Claude run, quota 78%).
Report: `app\docs\test-report-m2.md`. Top bug B1: UI provider settings saved to providers.json, never read by the engine (F15.2 FAIL).
Next: fix B1, then run a GUI session to check the UI criteria marked "by code"; gemini login, codex, cursor-agent still unchecked.
