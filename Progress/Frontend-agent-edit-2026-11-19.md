# Frontend Developer (agent edit save/cancel), 2026-11-19

Done:
- Edit form already had Save and Cancel (Cancel = CloseModal, nothing applied). Kept.
- Save on a running agent with a restart-needing change (provider, model, folder, skip permissions, permission mode, role, goal) opens `Modal::EditConfirm`: Cancel (back to the form, nothing saved), Later (saves, adds a "restart pending" badge), Restart now (saves, then `RestartAgent`). Name-only edits and not-running agents just save.
- "restart pending" badge on the agent card/row (floor.rs) and the detail header (detail.rs); cleared by Restart or Archive. UI-side only (lost on app restart); no engine change.
- Files: screens/form.rs (EditConfirm, restart_changes, confirm_dialog), screens/skip.rs (restart_note), app.rs, app/state.rs, app/view.rs, app/update/floor.rs, app/edit_confirm_tests.rs (7 tests).
- cargo test -p am-app: 332 pass; clippy clean; fmt clean. close_floor untouched.
