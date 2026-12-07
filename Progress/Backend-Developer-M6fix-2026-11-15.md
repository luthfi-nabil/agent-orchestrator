# Backend Developer M6 fix (worker-m6-fix-2)
- M6-1 code done (engine start purges drafts via engine.rs; app cleanup_old_drafts removed; app drafts_dir delegates to engine). Tested (m6_composer.rs, 11 pass).
- M6-2 code done (queue_cancel + expire_forced delete message copies). Tested (m6_composer.rs, 11 pass).
- M6-3 code done (expire_forced uses item.source; SteerFailed only for User Prompt). Tested (m6_composer.rs, 11 pass).
- M6-4 not started (Queue edit dialog in am-app).
- M6-4 done (edit dialog attach + path compare + 2 tests). Fixes section appended to review-m6.md. All green.
