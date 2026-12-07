# Backend Developer, milestone 8 fixes (AMN-25), 2026-11-17

Build folder target-fix8.

- M8-1 done: `TabStore::save` (am-engine/src/engine.rs) merges onto the file; secretNames, automationApproval, lateGraceSecs come from disk. Test `a_tab_change_keeps_secret_names_and_approval_written_by_the_floor` (tests/floors.rs).
- M8-2 done: `Floor::open` calls `register_all` and `register_webhooks`. Test `secrets_and_webhook_secrets_are_masked_again_after_a_restart`.
- Next: M8-3, M8-4, M8-5, M8-6.
