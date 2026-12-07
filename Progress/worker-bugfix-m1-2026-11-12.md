# worker-bugfix-m1 (Backend Developer), 2026-11-12

Fixed the three M1 bugs from `app\docs\test-report-m1.md`.

- B1 (lost Enter): `am-term/src/session.rs` `inject_line` waits 300 ms min, then until output is quiet 250 ms (cap 4 s) before Enter. `floor.rs`: one extra Enter after 6 s if an injected prompt has no UserPromptSubmit (`InFlight.enter_retried`). e2e_claude ran twice, all steps ok.
- B2 (no exit event): `stop_session` logs one `exit` (stopped_by app). Test `app_initiated_stops_are_logged_as_exit` un-ignored, passes.
- B3 (no clear/start protocol): `am-core/src/agentreq.rs`, `am-engine/src/agent_requests.rs`, `agent-requests/` dirs in layout, scanned each tick; actions clear, restart, start (restores archived), create. Documented in PROTOCOL.md. 3 engine tests + 2 parser tests.

Checks: `cargo test --workspace` all pass, 0 ignored; clippy -D warnings clean; fmt clean. Not committed.
Open: B3 not tried with a real Claude lead; only the lead may use agent-requests (others ignored).
