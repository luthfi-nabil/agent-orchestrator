# Frontend Developer, milestone 13 (AMN-29, Feature 21), 2026-11-18

Worker: worker-m13-fe. Build folder `target-m13fe`. No commit made.

## Done
- M13-F01 Providers screen: "Skip permissions" section (`screens/skip.rs`): one switch per model (known models, default model, saved, models agents use), "All on"/"All off", agent counts (front floor), note "Applies at the next start of each agent." once per visit. Switches act at once through `Backend::set_skip_permission`; not part of Save/Discard/Reset. `custom` shows "(any model)".
- M13-F02 Agent form: "Skip permissions" three cards (Use provider setting with "Now: skip/ask", Always skip, Never skip), "When not skipped" Ask/Accept edits (dimmed when resolved to skip), launch preview uses the resolved value (flag shown exactly when skipping). `cmd.rs` maps the override (create: `skip_permissions`; edit: `Some(override)` so "Use provider setting" clears it). Leftover `Bypass` shows as Ask.
- M13-F03 Badge "skip permissions" (warn colours, tooltip with flag and source, trailing "*" + "Changes at the next start" when running value differs) on the agent row (provider cell), terminal bars and agent detail header; none when the agent asks.
- Real engine wired (`engine_backend.rs`, `map.rs`); UI model lists are seeded as skip at start. Fake backend: settings, two overrides (ui-dev never, qa always), refresh and `skip_launched`.
- Claude default flag text in the app now `--dangerously-skip-permissions`.

## Checks
- cargo test -p am-app: 310 passed (new: `app/skip_tests.rs`, `screens/skip.rs`, engine round trip).
- clippy --all-targets -D warnings: clean. fmt --check: clean.
- AM_DEMO=1 starts and stays up (8 s); screens not inspected by eye.

## Left / notes
- Agent counts per model use the front floor only.
- "Toast" is an inline note under the switches (the app has no toast widget).
- Skip badge sits in the provider cell of the agent row (the state column is 124 px wide).
