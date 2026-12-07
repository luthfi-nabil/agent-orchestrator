# worker-m3-rfix, 2026-11-14
Done: M3-R1 and M3-R2 fixed (see docs/review-m3.md "Fix note"). Files: am-core/src/board.rs, am-engine/src/board.rs, am-engine/tests/board_extra.rs.
Checks: cargo test --workspace -- --test-threads=1, clippy -D warnings, fmt: green. Not touched: M3-R3..R11, M4 code. Nothing committed.
