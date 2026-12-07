# Backend Developer, M9 + M12 must-fix, 2026-11-17

Build folder: target-fix9.

- [x] M12-1 `mask_patterns`: the key=value loop now moves on by whole characters (1 after an empty value, 3 after `***`). Tests: `empty_value_before_multibyte_text_does_not_panic`, `mask_never_panics_on_random_utf8` (am-core).
- [x] M12-2 `Activity::prepare_agent` (runs `ensure_loaded`) called by `activity_load` when activity is on. Test: `prepare_closes_open_entries_and_writes_the_gap_without_any_new_input` (am-engine).
- [x] M9-1 `recovery::prove_interrupted` (hook line after queue save, or ack code); 2 tests
- [x] M9-2 `SystemRunner::run` via `run_captured`; 2 tests
- [x] M9-3 about.rs uses am_engine::version; test
- [x] M9-4 backlog.md rewritten; A5 fixed; Fixes sections added
