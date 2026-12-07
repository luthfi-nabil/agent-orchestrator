# Review, milestone 13 (AMN-29, Feature 21: skip-permissions per provider and model)

Reviewer: worker-m13-review (Claude Opus 5.5; Gemini 4 Argon was over 90% of its weekly limit), 2026-11-18.
Against: `app/docs/plan-m13.md` (F21.1a-F21.5c), CLAUDE.md Feature 21, `app/docs/architecture.md`.
Scope: milestone 13 only (the uncommitted tree also holds milestone 10 fixes; not reviewed here).
Tests: not re-run by the reviewer; the Tester's run (`test-report-m13.md`: 1094 passed, clippy and fmt clean) is taken as given.

## Verdict: APPROVE WITH FIXES

The design is followed closely and well split (`am-core/src/skipperm.rs`, `am-engine/src/skip.rs`, resolution in one place `Floor::skip_for`, used by launch, view and fleet). The flag reaches every built-in adapter only when skipping; Claude now honours `skipFlag`; "Reset to defaults" cannot touch the separate `skipPermissions` key; `seed` never changes an existing entry; request `skipPermissions:true` is ignored and logged. Three gaps break the "never reset / requests cannot loosen / migration logged" guarantees and must be fixed.

## Must fix

### M13-1: one bad value in `skipPermissions` resets every saved choice to skip (fail open)
- `am-core/src/skipperm.rs:86` parses the whole key with `serde_json::from_value(..).unwrap_or_default()`; `am-engine/src/engine.rs:204-210` then seeds the empty map and writes it back to `app.json` (`seeded` is true because `schema` is 0).
- Failure: the user (or a later build) has `"skipPermissions": {"schema":1,"providers":{"claude":{"sonnet-5.5":false,"opus-5.5":"no"}}}`. One non-bool value fails the whole parse, the map becomes empty, every pair resolves to skip, and the file is overwritten with all `true`: the user's `false` for sonnet-5.5 is lost and agents start with `--dangerously-skip-permissions`. Violates F21.2 ("never reset") and fails toward less safety. The plan's "+ warn" is also missing.
- Fix: parse per provider/model and drop only bad entries (or keep the raw value and refuse to write when the parse failed); log a warning (fault or settings event).

### M13-2: a spawn or create request can still turn skip on through `command`
- `am-engine/src/spawner.rs:215` and `am-engine/src/agent_requests.rs:92` copy `req.command` into the record unchecked; `ClaudeProvider` (`provider.rs:~505`) and `AdapterProvider` use it as the launch word line, and with `permission_mode = Ask` add nothing after it.
- Failure: the lead drops a spawn request `{"provider":"claude","model":"sonnet-5.5","command":"claude --dangerously-skip-permissions", ...}` with sonnet-5.5 switched off. `request_skip` returns `None`, resolve gives `false`, but the temp launches with the skip flag. Same for `"skipPermissions": false` plus that command. This defeats F21.3d / plan 2.3 ("an agent can tighten but never loosen permissions"; OQ2).
- Fix: when a request carries `command`, reject it (or strip it and log `skip_request_ignored`) if it contains the provider's effective skip flag or any known skip flag (`--dangerously-skip-permissions`, `--dangerously-bypass-approvals-and-sandbox`, `--permission-mode bypassPermissions`, `--approval-mode yolo`, `--yolo`, `--force`, `--auto`); a test per request kind.

### M13-3: listing recent folders migrates old registries, so `skip_migrated` is never logged for them
- `am-app/src/engine_backend/map.rs:158` (`recent_entry`, called from `recent_folders`) uses `Registry::load` only to count agents. Since milestone 13 `Registry::load` (`am-core/src/registry.rs:172-176`) also migrates and saves the file; `migrated_skip` lives only in that throw-away value.
- Failure: plan section 5 step 8. A floor from before milestone 13 shows on the start screen's recent list; drawing that list rewrites its `registry.json` (`skipSchema: 1`) from the UI thread. When the user then opens it, `Floor::open` (`am-engine/src/floor.rs:234`) sees `migrated_skip == 0` and logs nothing. F21.2d "event logged" fails on the most common path. It also writes into floors the user did not open.
- Fix: a read-only loader for the summary (`Registry::peek` without migrate/save, or read `agents` with `read_json`), keeping migration only in `Floor::open`; a test that `recent_entry` leaves an old registry unchanged.

## Later

- **M13-R1 custom provider: the switch and the badge do not match what runs.** The app's custom default model is `"(set in the command)"` (`am-app/src/model/providers.rs:86`), seeded as a key (`engine_backend.rs:139-146`, the Tester's observation) and stored on agents made from the form, while the Providers screen shows only the `""` row (`model/providers.rs:297`). Turning "(any model)" off does not affect those agents. And `GenericProvider::launch` (`am-engine/src/provider.rs:701`) never adds a skip flag or the user's `skipFlag`, so a custom agent's "skip permissions" badge ("Runs with the skip flag") is never true. Map every custom model to `""`, and either pass `skipFlag` for custom or show no badge when the provider has no flag.
- **M13-R2** the plan's "a model first seen on an agent is written when that agent is created" is not done (`set_if_missing` is unused in the engine). Resolution is still correct (missing = true) and the screen lists in-use models, so only `app.json` lags until the next seed.
- **M13-R3** "All on / All off" (`am-app/src/app/update/settings.rs:66-71`) calls `set_skip_permission` per model: one `app.json` write and one `Cmd` per row. `Engine::set_skip_permissions_for` exists for this and is unused.
- **M13-R4** agent counts per model use the front floor only (noted by Frontend); plan says "any open floor".
- **M13-R5** migration pins the lead of every old floor to "Never skip" (per plan 2.4); worth one line in the user docs with OQ1's follow-up button, since new floors' leads skip and old ones do not.
- **M13-R6** the app (`model/providers.rs`, `screens/skip.rs`) and the engine (`skip.rs`) each implement the model-key rule (trim, empty → default model, custom → `""`); keep one source (the engine's `AgentView.skip_effective`) for the badge and use the app copy only for the form preview, to avoid drift like R1.

## Checked and fine

- First run vs existing `app.json`: missing key = all true; existing `false` survives restart, reset and reseed (`seed` uses `set_if_missing`). Reset on a provider only touches `providers`.
- Resolution at every start and resume (`session.rs:308-310`), `launched_skip` cleared from the view when not running (`floor.rs:424`), "*" when it differs.
- Requests: `true` ignored and logged, `false` pins, `None` follows the temp's own provider/model, not the lead's (`skip.rs:58`, `spawner.rs:217`, `agent_requests.rs:93`).
- Flags: claude `--dangerously-skip-permissions` or `skipFlag`; antigravity, codex, gemini, opencode, cursor from their spec or `skipFlag`, only for `Bypass`. A leftover `Bypass` record without skip launches as `Ask` (`launch_record`).
- Migration: bypass → override true + ask; others pinned false; saved once with `skipSchema: 1`; archived agents included.
- Secrets: nothing new is printed; the skip flag is plain text.
