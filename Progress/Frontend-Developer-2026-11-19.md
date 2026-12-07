# Frontend Developer, 2026-11-19: board L1 (Ignore limit toggle)

Done. `cargo test -p am-app`: 362 passed (target-limitui deleted).

- Providers screen (`screens/skip.rs`): second switch "ignore limit" beside "skip/ask" on each model row, plus a one-line explanation. Off by default.
- Bridge (`bridge.rs`): `Backend::ignore_limit_settings()` / `set_ignore_limit(provider, model, bool)`; `EngineBackend` calls `Engine::ignore_limit()` / `set_ignore_limit`; `FakeBackend` keeps it in memory.
- App: `App.ignore_limit` (`IgnoreLimitSettings` in `model/providers.rs`, default off), `Message::IgnoreLimitToggle`, handled in `update/settings.rs`, refreshed with providers.
- Start error: new `Health::LimitReached` ("limit reached"), mapped from the engine's `start_error` starting with "limit reached" (`engine_backend/map.rs`). Shown as a red chip on the agent row (`fleet.rs`), in the floor status badge, counted as failed on the tab, and the composer is disabled with "was not started: the usage limit is reached".
- Tests: `app/skip_tests.rs` (default off, switch reaches backend, Health label and composer reason), `engine_backend/tests.rs` (round trip through the engine).
- Not done: no visual check of the screen in the running app; running app needs a rebuild.
