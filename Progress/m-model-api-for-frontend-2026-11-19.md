# Model detection and default orchestrator model: API for the frontend (2026-11-19)

Backend Developer (trust prompt and models). All fields are new and backwards compatible (serde defaults). Nothing here changes a running agent.

## 1. Which model an agent really runs

`am_engine::AgentView` (in `FloorView.agents`):

| Field | Type | Meaning |
|---|---|---|
| `record.model` | `String` | the **configured** model (unchanged) |
| `model_detected` | `Option<String>` | the model the CLI really runs, as the CLI names it: `Haiku 5.5`, `Sonnet 5.5`, `Gemini 4 Argon (Medium)`, `DeepSeek V4.1 Flash Free`; `None` when nothing was found |
| `model_source` | `am_engine::model_detect::ModelSource` (`Telemetry`, `Screen`, `Unknown`); `.name()` gives `"telemetry"`, `"screen"`, `"unknown"` | where `model_detected` came from. `Telemetry` = hook, status line or the Antigravity CLI log |
| `model_differs` | `bool` | `model_detected` is not the configured model (already compared by name; false when there is nothing to compare) |
| `model_seen` | `Option<String>` | old field: the model **id** Claude Code reported (kept) |

UI rule: show `model_detected` when `Some`, with a small source tag (`telemetry` / `screen`); when `None` show `record.model` with "(configured, not confirmed)". When `model_differs` show both (`configured X, runs Y`) in the warning colour.

`fleet.json` (`FleetAgent`, camelCase): `model` (the id the CLI reported, else the detected name, else the configured one), `modelConfigured`, `modelDetected` (null when unknown), `modelSource` (`"telemetry"|"screen"|"unknown"`). Old files without the three new keys still load.

Event log (`log.jsonl`): kind `model-mismatch`, data `{ provider, configured, detected, source }`, once per distinct detected model. `EventKind::ModelMismatch` (am-core) is not shown in the activity tab (log only).

## 2. Model lists and the editable list

- `am_engine::ProviderSetting.models: Vec<String>` (new; `app.json` `providers.<name>.models`). Empty = built-in list. A saved list **replaces** the built-in one.
- `am_engine::ProviderInfo.models: Vec<String>` (engine view, `ProviderRegistry::infos()`): the effective list, default first.
- am-app adapter (done in `engine_backend/providers.rs`, `model/providers.rs`, `model.rs`): `ProviderConfig.models` carries the user's list (empty = built-in); the UI `ProviderInfo.models` is the effective list; `setting_of` writes it back, so saving a provider never clears it. `Provider::default_models()` now returns `am_core::models::builtin_models`. The UI to **edit** the list is not built yet (frontend task): one text row per model, saved through `ProviderCmd::Save` with `cfg.models` set; an empty list = back to the built-in one.
- Built-in Antigravity list = the 23 rows `agy models` prints (docs/spike-models.md); the default (first) is `claude-sonnet-5-5-medium`. Helpers in `am_core::models`: `builtin_models`, `effective_models`, `validate_model`, `same_model`, `parse_agy_models`, `agy_options`, `AGY_BUILTIN`.
- Skip-permissions: the map is seeded with every model of every list; a new model starts as skip = true (unchanged rule).

## 3. Default orchestrator model (settings `leadProvider`, `leadModel`)

- Command: `EngineCommand::SetLeadModel { provider: String, model: String }`.
  - `provider`: one of `claude`, `antigravity` (alias `agy`), `gemini`, `opencode`, `codex`, `cursor`, `custom`; saved in canonical form.
  - `model`: checked with `validate_model` against the provider list (the user's own list when set). Claude Code: a model of the list, an alias (`opus`, `sonnet`, `haiku`, `fable`, `default`) or any `claude-*` id. Antigravity: an id or a screen label of the list (saved as the id). Other providers: any non-empty text (their lists are not known). `custom` may be empty.
  - Refused (nothing changes): `EngineEvent::Fault` with code `settings.lead_model` (severity error) and the reason as text, for example `Claude Sonnet 4.6 (Thinking) is not an Antigravity model; use one of ...`.
- View: `FloorView.settings.lead_provider` and `FloorView.settings.lead_model` (already there). Valid choices for the picker: `ProviderInfo.models` of the chosen provider.
- When it applies: a floor creates its orchestrator from these two values (new floor, or when `lead` is missing); `EngineCommand::RestartAgent("lead")` first copies them into the orchestrator's record, then starts it. A running orchestrator is never changed; the UI should say "applies at the next restart of the orchestrator".
- Log: `settings` event `{ key: "lead-model", provider, model }`.

## 4. Trust prompt

No UI change. `TrustAccepted` events with `via: "screen"` now carry `prompt` (`add-dir`, `trust-folder`, `bypass-accept`).
