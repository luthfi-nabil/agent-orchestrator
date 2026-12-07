# Frontend Developer, milestone 5 (card AMN-21), 2026-11-15

Agent: worker-m5-frontend-3. Branch: working tree of `app\` (not committed).

## Done
- **Leftover B** (Skills tab "Unverified" for Claude Code): `am-core/src/skills.rs` `support_for` now accepts `claude`, `claude-code`, `claude_code` (any case) as Verified. Test `support_is_verified_for_claude_only` extended.
- **Leftover A** (pre-trust toggle): `Engine::trust_folders()` / `set_trust_folders()` in `am-engine/src/engine.rs`; `start_with_state` reads `trustFolders` from `app.json`; setting saved there; open floors updated via new `Cmd::SetTrust`. Toggle "Pre-trust agent folders (Claude Code)" on the Providers screen (`screens/providers.rs`, `Backend::trust_folders/set_trust_folders`, `Message::TrustFolders`). Tests: engine `trust_folders_setting_round_trips_through_app_json`, app `trust_toggle_reaches_the_backend`.
- **M5-F03 Event log** (`screens/eventlog.rs`, sidebar item, `Screen::EventLog`): newest first, kind-group and single-kind chips, agent and range filters (Today, Last hour, Last 7 days, All files), search over text/agent/card/raw JSON, live tail with "n new" bar while scrolled or an event is selected, side pane with raw JSON, Copy JSON, links (terminal drawer, agent detail, card), Export…, footer with size and older files. Data: `EngineCommand::ReadLog`, `EngineEvent::LogFile/LogLine`; the engine adapter reads `log.jsonl` and `log.1..3.jsonl` and maps the engine's `Log` events to live rows.
- **M5-F04 Terminal select, copy, search, drawer**: drag to select, Ctrl+Shift+C, Ctrl+C with a selection, right-click copy; Ctrl+Shift+F search bar with hit highlight, Enter / Prev / Next, jump to hit; live terminal drawer (`Message::TermOpen(agent)`, docked under any screen, Esc or ✕ closes).

- **M5-F01 Guardrails** (`screens/guard_m5.rs`, wired into `guardrails.rs`): budget window (rolling 5h / daily), floor and per-agent budgets with counted tokens, usage-limits meter (n/a with reason, stale mark), breaker rules with steppers, per-agent level with Reset level / Restart, recent trips, resume dialog, floor-budget-crossed callout.
- **M5-F02 Fleet** (`screens/fleet.rs`): tiles, sortable table, stale warning (>10 s), live switch, raw fleet.json dialog, terminal drawer from a row; floor badges (breaker chip, `paused · reason`, limit chip); orchestrator banner on every floor screen; sidebar badge.
- Built from plan 3.9 and the existing mockups (the Designer's M5-D02 had not landed). Demo backend carries full guard data; the real engine adapter reports `GuardData::default()` (live=false, all n/a) and answers Guard commands with an error until worker-m5-backend-2 lands its events.

## Gaps
- Not checked visually: Fleet and Guardrails screens (screenshot attempt missed the window); Event log checked.
- Engine wiring for F01/F02 and fleet.json, rotation and masking is backend work.
- Re-check against M5-D02 mockups when they land.

## Tests
`cargo test -p am-app -- --test-threads=1`: 80 passed. am-core skills support and am-engine trust round trip pass.
