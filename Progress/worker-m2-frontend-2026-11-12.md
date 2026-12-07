# Frontend Developer (worker-m2-frontend) - 2026-11-12

## M2-F01 tab bar - done
- screens/tabs.rs: bar under title bar (name, running/question/failed badges, starting...), close with confirm when agents are active, + menu (open folder dialog, reopen closed), overflow menu, drag to reorder, Ctrl+T / Ctrl+W / Ctrl+Tab / Ctrl+Shift+T (only when no text box or terminal has focus), limit 8.
- App holds one snapshot per tab; per-tab screen, selected agent and detail tab are restored on switch. Backend trait is floor-scoped (FloorId); engine_backend.rs now runs on am_engine::Engine (tab state saved by the engine).
## M2-F02 queue - done
- screens/queue.rs (Queue tab, count on agent row, pause/resume, add / add to top, edit own, cancel, move, retry, failed reason, history). Engine queue mapped in engine_backend.rs. "Add to top" = QueueAdd then QueueMove Top (engine has no top flag).
## M2-F03 providers - done
- Provider picker in agent form (7 providers, login state, start blocked when not logged in), screens/providers.rs, row badges (brief unconfirmed, not logged in), cost header "(EST.)".
- Provider checks (PATH, version, login) run in the app; edits saved to providers.json (engine rewrites app.json from its own copy).
## Not wired to the engine yet
- Test brief, Log in... (terminal pane), brief unconfirmed / not logged in row badges (demo only), queue "confirmed by" source.
## Checks
cargo test -p am-app 29 pass; clippy -p am-app --no-deps -D warnings clean; fmt clean. Workspace clippy fails in am-engine/src/engine.rs:21 (large_enum_variant, not mine).
Demo: AM_DEMO=1 AM_OPEN=<dir> AM_OPEN2=<dir> AM_VIEW=queue|providers|newagent|open.
