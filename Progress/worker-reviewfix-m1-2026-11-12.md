# worker-reviewfix-m1 (Backend Developer temp), 2026-11-12

Job: fix review-m1.md M1-M6. Not committed.

## Done (all six FIXED, see review-m1.md "Status" lines)
- M1: `am-term/src/job.rs` (app job + per-session nested job); `PtySession::kill` terminates job and waits. `am-engine/src/winjob.rs` removed (call moved into `PtySession::spawn`).
- M2: `keys::sanitize_paste`, applied in `paste_bytes`.
- M3: `EngineConfig::interrupt_idle` (60 s) + `Runtime::last_tele_at`; recovery in `update_runtime`.
- M4: `inject_begin / inject_enter_ready / inject_finish / inject_abort`; user keys held in between; retry Enter respects typing guard.
- M5: lead folder only; floor-root `agent-requests` no longer created or scanned; PROTOCOL.md updated.
- M6: ANTHROPIC_API_KEY / ANTHROPIC_AUTH_TOKEN stripped.

## Checks
`cargo test --workspace` green (6 new tests), `clippy --workspace --all-targets -D warnings` clean, `cargo fmt --check` clean, `e2e_claude` passed (lead active, wake handled, resume shows earlier conversation).

## Known limits
- Child is not spawned suspended (M1): a grandchild started before the job assignment could escape.
- L1-L12 untouched.
