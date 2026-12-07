# Backend Developer M13 (worker-m13-be), 2026-11-18

Build: `export PATH="/c/msys64/mingw64/bin:$PATH" CARGO_TARGET_DIR=target-m13be` (without the mingw path `ring` fails to build: gcc not found by cc-rs).

- M13-B01 done: `am-core/src/skipperm.rs` (SkipPermissions get/has/set/set_if_missing/seed/from_extra/to_value), 4 unit tests.
- M13-B02 done (code): `EngineConfig.skip_permissions`; `Engine::start_with_state` loads + seeds + saves `app.json` key `skipPermissions`; `Engine::skip_permissions()`, `set_skip_permission`, `set_skip_permissions_for`, `seed_skip_models`; `Cmd::SetSkipPermissions` to floors. Tests in `engine.rs` settings_tests.
- M13-B03 done (code): `AgentRecord/NewAgent.skip_permissions: Option<bool>`, `AgentPatch.skip_permissions: Option<Option<bool>>`; `am-engine/src/skip.rs` resolve + launch_record; used in `session.rs` at every start/resume; `Runtime.launched_skip`; `AgentView.skip_effective / skip_from_agent / skip_launched`; fleet.json `skipPermissions`.
- M13-B04 done (code): `SpawnRequest/AgentRequest.skip_permissions`; `Floor::request_skip` (false pins, true ignored + `skip_request_ignored` log); temps and created agents start with `None`; lead `None`.
- M13-B05 done (code): `Registry.skip_schema` + `migrate_skip` in `Registry::load`, saved once; `skip_migrated` logged on floor open. Tests in registry.rs and `tests/skip_permissions.rs`.
- M13-B06 done (code): `ClaudeProvider { skip_flag }` (was unit struct; test call sites changed to `ClaudeProvider::default()`), passes `--dangerously-skip-permissions` or the user's `skipFlag`; `infos()` text.
- Sent worker-m13-fe the exact shapes (outbox m13-shapes-to-fe.json).
- Status: DONE. `cargo test -p am-core -p am-engine` green (one existing timing test, guardrails_extra breaker_all_rules_boundaries_constrain_and_stop, failed once under load and passed alone and in the later full run); clippy --all-targets -D warnings clean; fmt --check clean. New tests: skipperm (4), skip (3), engine settings_tests (3), provider_registry (2), registry (2), tests/skip_permissions.rs (5).
- Left for FE: am-app struct literals (cmd.rs NewAgent/AgentPatch), Backend trait, fake, UI. am-app does not compile against the new fields until FE adds them.
