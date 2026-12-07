# worker-m2-providers (Backend Developer, providers), 2026-11-12

Tasks: M2-B08, M2-B09, M2-B10, M2-B11.

## Done
- **M2-B08 spike** (`docs/spike-providers.md`): `agy`, `opencode` run and verified; `gemini` blocked by Google sign-in on this PC; `codex` and `cursor-agent` from docs (unverified).
  - Root cause of the Antigravity empty `done`: `agy` stops at a folder-trust dialog in a new folder, which holds the `-i` launch prompt and swallows typed text. `-p`/`--print`/`--prompt` are print mode (never use). `--settings` rejects `hooks` (hooks are global only).
- **M2-B09 registry** (`provider_registry.rs`, `provider.rs`): adapters claude, antigravity, gemini, opencode, codex, cursor, custom; capability record; per-provider command, skip flag, default model; `launch_with_brief`; `Telemetry::Prompt{text}`.
- **M2-B10 brief check** (`brief.rs`): one-time code, single-line launch prompt, `brief.md` for long briefs, tracker (hook, screen, ack proof; one retry; `brief unconfirmed`).
- **M2-B11** (`provider_screen.rs`, `provider_login.rs`, `provider.rs`): screen states (ready, busy, permission, trust, login), `at_permission_prompt`, login checks with 10 min cache, API variables stripped (5 names, per-provider opt-out).
- Live check with real CLIs (`examples/provider_live.rs`): agy and opencode pass; 46 unit tests in am-engine pass.

## In flight / needs others
- Wiring into `floor.rs` (owner worker-m2-core): message sent with the call sequence.
- Per-agent API-key opt-out needs a field on `AgentRecord` (am-core).
- L9 and L12 live in other owners' files.

## Not verified
- Permission-prompt text for agy, gemini, opencode; all gemini screens (login blocked); codex and cursor-agent entirely.
- `cargo clippy -D warnings` and `fmt --check` are red only in core's files (engine.rs, index.rs, floor.rs) at the time of writing.
