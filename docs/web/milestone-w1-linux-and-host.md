# Milestone W1 — Linux Engine Port, Shared `am_engine::host`, & `am-wire`

- **Track:** Web Edition (separate from Desktop `M*`)
- **Goal:** Make the shared Rust engine (`am-core`, `am-term`, `am-engine`, `am-helper`) compile and pass tests on Linux, extract the UI-independent adapter layer into `am_engine::host`, and establish the typed Rust ↔ TypeScript wire contract (`am-wire`) — with **zero behavioral regression** on the Windows desktop app.
- **Prerequisites:** `W0` spike & user approval; no concurrent desktop work editing `am-app/src/engine_backend.rs`.

## Scope & Tasks

### `W1-B01` — Linux Engine & Helper Port (Backend Developer)
- `am-term`: Add Unix process-group twin to `job.rs` (`setsid`, `PR_SET_PDEATHSIG`, `killpg` on drop/stop).
- `am-engine`:
  - Remove Windows-only assumptions off Windows (`cmd.exe` shim resolution, path normalization for cross-OS `.agentmonitor/` loading).
  - Replace Windows named mutex in `single_instance.rs` with a lock file in `AM_STATE_DIR` on Unix.
  - Support `AM_STATE_DIR` and `AM_PROJECTS_ROOT` environment overrides.
  - Gate `keyring` to Windows; add `FileSecretStore` (`secrets.enc` encrypted with XChaCha20-Poly1305 using key from `AM_MASTER_KEY_FILE`) behind the existing `SecretStore` trait.
  - Make `am-helper` path configurable for Linux (`/usr/local/bin/am-helper`) and wire `am-helper secret run` to `FileSecretStore`.
  - Gate `media` feature cleanly so `am-engine --no-default-features` compiles on Linux without `cpal`/ALSA/`whisper`.

### `W1-B02` — Extract `am_engine::host` + Last-Value Cache (Backend Developer)
- Move the UI-independent half of `am-app/src/engine_backend.rs` into `am_engine::host`:
  - Floor lifecycle (`open_folder`, `close_floor`, `reopen`, `activate`, `move`).
  - Terminal watch slots (`main`, `extra`) and ~20 Hz coalescing.
  - Log/fleet/messages reads and provider/skip-permissions/queue settings passthrough.
- Add per-floor **last-value cache** (`Floor`, `Guard`, `Board`, `Plan`, `Automations`, unread counts, per-agent `Queue`) with monotonic per-floor `seq` numbers so late-joining or reconnecting clients can hydrate immediately.
- Update `am-app/src/engine_backend.rs` to delegate to `am_engine::host` (Iced `map_*` stays in `am-app`).

### `W1-B03` — `wire` Feature & `am-wire` Crate (Backend Developer)
- Add optional `wire` Cargo feature to `am-core` and `am-engine` enabling `serde::{Serialize, Deserialize}` and `ts_rs::TS` (`#[serde(tag = "type", content = "data")]`, `snake_case`, `#[serde(default)]` on optional fields).
- Implement `Redacted` serialization rule: secret values serialize as `"***"` everywhere except the targeted `WebhookReveal` reply frame.
- Create crate `app/crates/am-wire`:
  - `ClientFrame`, `ServerFrame`, `TermFrame`, protocol version (`1`), error codes, and shared terminal key-encoding table.
  - `export-ts` binary generating `app/web/src/wire/*.ts`.
  - Golden test in `cargo test -p am-wire` that fails if generated `.ts` drifts from Rust types.

### `W1-T01` — Desktop Regression & Linux Engine Tests (Tester)
- Run full Windows desktop test suite (`am-core`, `am-term`, `am-engine`, `am-app`) + manual desktop smoke test.
- Verify `am-app` Cargo dependency tree does **not** enable `wire` or link `ts-rs`, `axum`, or `am-chatbot`.
- Run `am-core`, `am-term`, `am-engine --no-default-features`, and `am-wire` test suites inside the Linux Docker build image.
- Verify cross-OS `.agentmonitor/` floor load (Windows ↔ Linux) and Linux process-group cleanup on stop / `kill -9`.

### `W1-R01` — Code Review (Reviewer)
- Review `W1-B01`..`W1-B03` against `architecture.md` dependency rules and `F22.0`/`F22.1`/`F22.2`.

## Acceptance Criteria Covered
- `F22.0a`, `F22.0b` (Desktop unchanged & isolated)
- `F22.1a`–`F22.1d` (Linux build, process groups, crash cleanup, cross-OS floor files)
- `F22.2a`, `F22.2b`, `F22.2c`, `F22.2d` (JSON round-trip, TS golden test, cache/resync, `Redacted` secret handling)
- `F22.6f` (`FileSecretStore` + `am-helper secret run` on Linux)

## Exit Gate
- [ ] Windows desktop suite 100% green + manual smoke pass.
- [ ] Linux Docker test suite 100% green (`am-core`, `am-term`, `am-engine --no-default-features`, `am-wire`).
- [ ] Reviewer verdict: MERGE-READY.
