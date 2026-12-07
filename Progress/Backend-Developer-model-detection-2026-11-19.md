# Backend Developer (trust prompt and models), 2026-11-19

Agent: backend-developer-trust-prompt-and-models (temp). Build folder: `app\target-model` (deleted at the end). Nothing committed.

## 1. Trust / folder prompt (done)

**Cause (reproduced, claude 2.1.328, app PTY crate `am-term`, `app\crates\am-term\examples\spike_screen.rs`):** the prompt is `Adding a new directory: <path>  This session hasn't worked here before. Is this a directory you created or one you trust?  ❯ No, exit / Yes, add it`. It is shown for each `--add-dir` folder. The app passed `--add-dir \\?\D:\...` (verbatim prefix). Claude Code matches the folder against its trusted folders as text, so the prefixed path is never "inside" a trusted folder, even when the parent is trusted under both `D:/` and `D:\` spellings in `~/.claude.json`. The default answer is "No, exit", so the old on-screen answer (Enter) would have chosen exit; and it was only wired for brief-at-launch CLIs, not for Claude (brief typed later through the queue). Same scratch folder, path without the prefix: no prompt. [V]

Other checks: with `--dangerously-skip-permissions` or without, Claude Code 2.1.328 shows no folder-trust dialog for the working folder on this PC (`hasTrustDialogAccepted` stays false and nothing is asked); no onboarding flag, MCP, settings or hooks approval is involved for the agent folders. The bypass-permissions warning is switched off by the user's `skipDangerousModePermissionPrompt`.

**Fix (am-engine):**
- `provider::plain_arg`: path arguments without `\\?\` (`--add-dir`, `--settings`, `--append-system-prompt-file`, other providers' add-dir).
- `trust::mark_trusted_many`: one atomic read-merge-write (mtime re-check, retry, one backup `.claude.json.am-backup`) for the working folder, the agent folder and the floor folder, both spellings, never a `\\?\` key.
- `runtime::StartupDialogs` (+ `provider_screen::startup_prompt`): for the first 180 s of a start the screen is checked before anything is typed; `Adding a new directory` and the bypass warning are answered Down, then Enter in two writes (one chunk is ignored, [V]); the folder trust dialog with Enter. At most 8 answers, 1.5 s apart. Logged as `trust-accepted` (`via: screen`, `prompt`) and a `brief` event. Only the bottom rows plus the option lines are matched, so a chat that quotes the text is not answered.
- Tests: `provider_screen` fixture screens (captured add-dir dialog), `runtime` step tests, `trust` many-folders test, `provider` args test (verbatim root), `provider_wiring` (fixture config keys, fake CLI that shows the dialog).

Side effect to know: my spikes and one test run wrote scratch/temp folder keys (`...\Temp\claude\...\scratchpad\...`, `...\Temp\am-q-...-proj`) into the real `~/.claude.json` through the engine's own trust writer (no hand edit). Harmless; the new test uses a fixture file.

## 2. Model detection (done)

See `app\docs\spike-models.md` and `Progress\m-model-api-for-frontend-2026-11-19.md`.

- `am_core::models` (lists, `agy models` parser, validation, comparison); `AGY_BUILTIN` = 23 real models; limits groups updated (`g1-pro`, `Orchestrator (...)`).
- `am_engine::model_detect` (screen parsers for Claude Code, Antigravity, OpenCode; Antigravity CLI log via `--log-file`); `AgentView.model_detected/model_source/model_differs`; `FleetAgent.modelConfigured/modelDetected/modelSource`; event `model-mismatch`.
- `ProviderSetting.models` (editable list) and `ProviderInfo.models`; skip map seeded with all models; am-app adapter edits: `model.rs`, `model/providers.rs`, `engine_backend/providers.rs` (3 small edits, nothing else in am-app).
- `EngineCommand::SetLeadModel` (validation, code `settings.lead_model`), applied at orchestrator creation and `RestartAgent("lead")`.

## 3. Checks

- `cargo test` am-core, am-engine (all targets), am-app: 747 + 358 passed, 0 failed (`--test-threads=1`, `-j 2`).
- `cargo clippy --all-targets -D warnings` (am-core, am-engine, am-term, am-app): clean. `cargo fmt --check`: clean.

## 4. Mistakes and notes

- One accidental real turn on `agy` (`agy -p "/usage"` from Git Bash, MSYS path rewrite; the trap is in `spike-limits-meter.md`). Use PowerShell.
- Not done: a UI to edit the model list and the default orchestrator model (frontend).
- Open [U]: the display name in Claude's status line on a live run; Antigravity `/model` switch writing the log line; Gemini/Codex/Cursor screens.
