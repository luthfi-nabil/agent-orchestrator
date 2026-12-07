# Milestone 13: skip-permissions config per provider and model (Feature 21)

Card AMN-29. Written 2026-11-18 by the Planner (temp worker-m13-plan). No user review gate (CLAUDE.md priority order, user 2026-11-18): this plan goes straight to the developers. Built after the milestone 10 must-fix items M10-1 to M10-6.

Criteria: F21.1 to F21.5 (plan.md section 6). This plan splits them into lettered checks (F21.1a ...), used by the tasks and the Tester.

**Supersedes:** plan.md rows A4 and B8 ("per-agent setting, default ask") and the 2026-11-12 decision "Bypass is hidden in the UI" (comments in `am-app/src/model.rs`, `am-app/src/cmd.rs`, `am-app/src/screens/form.rs`). From this milestone the skip value comes from the provider and model, with a per-agent override that is visible in the UI.

## 1. What the code does today (read 2026-11-18)

| Where | Fact |
|---|---|
| `am-core/src/registry.rs` | `PermissionMode { Ask (default), AcceptEdits, Bypass }`, stored per agent as `permissionMode` in the floor's registry. No schema marker in `Registry`. |
| `am-engine/src/provider_registry.rs` | Generic adapters pass `Spec.skip` (or the user's `ProviderSetting.skip_flag`) only when the agent's mode is `Bypass`. |
| `am-engine/src/provider.rs` ~line 522 | `ClaudeProvider` passes `--permission-mode bypassPermissions` for `Bypass` and **ignores** `ProviderSetting.skip_flag`. `ProviderRegistry::infos()` also hard-codes that text for `claude`. |
| `am-engine/src/agent_requests.rs` ~line 87 | An agent or temp created from a request copies the **lead's** `permission_mode` (A4: "a temp inherits the setting of whoever started it"). |
| `am-app/src/model.rs` `PermissionMode` | UI enum has only `Ask` and `AcceptEdits`; `cmd::perm_from_core` shows `Bypass` as `AcceptEdits`. |
| `am-app/src/screens/form.rs` ~line 607 | Agent form: two radio cards, "Ask" and "Accept edits". |
| `am-core/src/appstate.rs` | `%APPDATA%\AgentMonitor\app.json`. `AppState::load` returns defaults when the file is missing. Keys owned by others live in `extra` and are kept word for word. Provider settings are the `providers` key, written by `Engine::set_provider_settings` (`am-engine/src/engine.rs` ~line 638). |
| `am-app/src/model.rs` `Provider::default_models()` | The model list per provider is static in the app. Agents may also carry a model typed by hand (custom, OpenCode). |

## 2. Design

### 2.1 Data shape and file location (F21.1, F21.2)

New top-level key `skipPermissions` in `app.json` (machine-wide, all floors), owned by a new core module `am-core/src/skipperm.rs`:

```json
"skipPermissions": {
  "schema": 1,
  "providers": {
    "claude":      { "opus-5.5": true, "sonnet-5.5": true, "haiku-5.5": false, "fable-5.2": true },
    "antigravity": { "sonnet-5.5": true, "gemini-3-pro": true, "gpt-5.1": true },
    "custom":      { "": true }
  }
}
```

- Key per provider: the provider name used in agent records (`claude`, `antigravity`, `gemini`, `opencode`, `codex`, `cursor`, `custom`).
- Key per model: the model string exactly as stored in the agent record, trimmed. An agent with an empty model is looked up under its provider's default model (`ProviderSetting.default_model`, else the first of `default_models()`); if that is also empty, under `""`.
- Kept in its own key, not inside `providers.<name>`, so that the Providers screen's "Reset to defaults" (which resets `ProviderSetting`) never touches it (F21.2: user changes are never reset).

```rust
// am-core/src/skipperm.rs
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipPermissions {
    pub schema: u32,                                            // 1
    pub providers: BTreeMap<String, BTreeMap<String, bool>>,    // provider -> model -> skip
}
impl SkipPermissions {
    /// Missing provider or model = true (F21.2, F21.4).
    pub fn get(&self, provider: &str, model: &str) -> bool;
    pub fn set(&mut self, provider: &str, model: &str, skip: bool);
    /// Adds every (provider, model) pair in `known` that has no entry, as true.
    /// Never changes an existing entry. Returns true when something was added.
    pub fn seed(&mut self, known: &[(&str, Vec<String>)]) -> bool;
    pub fn from_extra(extra: &serde_json::Map<String, Value>) -> Self; // bad JSON -> default + warn
}
```

### 2.2 First run, existing `app.json`, new models (F21.2, F21.4)

One rule covers all three: **a provider/model pair with no saved value is skip (true).**

- **First run** (no `app.json`): `AppState::load` gives the default state; `skipPermissions` is absent, so every pair resolves to true. At engine start the engine calls `seed` with every built-in provider and its known models and saves `app.json`, so the file shows the values explicitly.
- **Existing `app.json` without the key** (users from before milestone 13): same as first run. Their per-agent choices are kept by the registry migration in 2.4, not by this map.
- **Later starts:** `seed` only adds missing pairs; an existing `false` stays `false` forever. Nothing in the app writes the whole map back to defaults.
- **New model** (added to `default_models()` in a later build, a new `default_model` setting, or a model typed into the agent form): no entry, so it resolves to true. `seed` at start writes it; a model first seen on an agent is written when that agent is created (`set` only if missing).
- First-run detection is therefore not needed for the map. If a developer still needs it, it is `!app_json.exists()` before `AppState::load` in `Engine::start_with_state`.

### 2.3 Resolution at launch (F21.3)

New field on `AgentRecord` (and `NewAgent`, `AgentPatch`):

```rust
/// Per-agent override (F21.3). None = follow the provider/model setting.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub skip_permissions: Option<bool>,
```

At every launch and resume (`Floor::start_session`, wherever the `LaunchCtx` is built):

```
skip = agent.skip_permissions.unwrap_or(skip_settings.get(agent.provider, agent.model or default model))
mode = if skip { Bypass } else { agent.permission_mode }   // permission_mode is Ask or AcceptEdits
```

- `permission_mode` keeps its meaning only for the not-skipped case (Ask or Accept edits). `Bypass` is no longer written to it (see 2.4).
- The resolved `skip` is put in the `LaunchCtx` (a copy of the record with `permission_mode = Bypass`, or a new `ctx.skip` field; the developer picks the smaller change) so adapters keep their current `match`.
- A change to the setting or the override applies at the **next** start or resume of the agent. A running agent is not restarted.
- The runtime keeps `launched_skip: Option<bool>` per agent (the value used at the last launch) for the badge (2.5).

**Temps and agents created by a request** (`agent_requests.rs`, temp spawns):
- `skip_permissions = None`: they follow **their own** provider and model (Feature 21: "a new agent or temp takes the value of its provider and model"), not the spawner's value.
- `permission_mode` (used when not skipped) still copies the spawner (lead) as today.
- A spawn or create request may carry `"skipPermissions": false` to run that agent with prompts. `true` in a request is ignored (logged as `skip_request_ignored`): an agent can tighten but never loosen permissions; only the user loosens them, in the form or the Providers screen.
- The lead (orchestrator) created by the app at floor open: `None`.

**Claude flag.** Feature 21 names `--dangerously-skip-permissions` for Claude Code. `ClaudeProvider` switches its `Bypass` arguments from `--permission-mode bypassPermissions` to `--dangerously-skip-permissions`, and honours `ProviderSetting.skip_flag` like the generic adapters (today it ignores it). `infos()` and `Provider::default_flag()` in the app show the same text.

### 2.4 Migration of existing floors (keep saved per-agent choices)

The floor registry (`<floor>\registry.json`) gets a marker `"skipSchema": 1` on `Registry` (`#[serde(default)] pub skip_schema: u32`).

On `Registry::load`, when `skip_schema == 0` (a registry from before milestone 13):
- each agent with `permissionMode: "bypass"` gets `skipPermissions: true` and `permissionMode: "ask"`;
- each other agent (`ask` or `acceptEdits`) gets `skipPermissions: false` (its saved choice was "run with prompts"; it is pinned so the new default does not flip it);
- `skip_schema = 1`; the registry is saved atomically once. The event log records `skip_migrated` with the count.

Agents created after the migration get `None` and follow the provider/model. The agent form shows a pinned agent as "Never skip" and the user can switch it to "Use provider setting" (2.6). Archived agents are migrated the same way.

### 2.5 Engine and view changes

- `EngineConfig` gets `skip_permissions: SkipPermissions`, loaded in `Engine::start_with_state` from `state.extra["skipPermissions"]` (same pattern as `providers`, `engine.rs` ~line 172), seeded, and saved if `seed` added anything.
- `Engine::set_skip_permission(provider, model, skip)` updates the shared copy, writes `extra["skipPermissions"]`, saves `app.json`, and sends `Cmd::SetSkipPermissions(map)` so every open floor uses it for the next launch. Mirrors `set_provider_settings`.
- `Engine::skip_permissions() -> SkipPermissions` for the UI.
- `AgentView` gets `skip_override: Option<bool>`, `skip_effective: bool` (resolved now) and `skip_launched: Option<bool>` (value of the running process; `None` when not running).
- `AgentPatch.skip_permissions: Option<Option<bool>>` (outer `None` = unchanged; `Some(None)` = back to provider setting).
- The floor's fleet status file (Feature 8) adds `skipPermissions: bool` per agent (effective value).

### 2.6 UI (no mockup; build from this text with the existing tokens and widgets)

**Providers screen** (`am-app/src/screens/providers.rs`), detail panel of the selected provider, new section after the command fields and before the Steer panel:

- Heading "Skip permissions" (`bold`, `TS_SM`), under it one muted line: "Agents on these models start with `<skip flag>` and never ask before using tools. New models start on." where `<skip flag>` is the provider's effective skip flag text.
- One row per model: the provider's known models (`default_models()`), plus the provider's `default_model` setting if not in the list, plus any model in the map or used by an agent on any open floor, sorted by name. Each row: model name (left, `TS_MD`), count of agents using it in muted text ("2 agents"), and a `switch` (the same widget as the trust-folders switch) on the right. Switch on = skip.
- Two small ghost buttons above the rows: "All on" and "All off" (set every listed model of this provider).
- The switches act at once (no Save needed): each toggle calls `set_skip_permission` and the row shows the new value; a toast "Applies at the next start of each agent" shows once per screen visit. They are not part of the Save/Discard draft and not affected by "Reset to defaults".
- `custom` shows one row named "(any model)" for key `""`.

**Agent form** (`am-app/src/screens/form.rs`), the "Permission mode" block becomes:

1. A new control first, label "Skip permissions", three radio cards in one row (same card style as today):
   - "Use provider setting" (default for a new agent), description: "Now: skip" or "Now: ask" from the setting for the chosen provider and model; updates when provider or model changes.
   - "Always skip", description: "Starts with the skip flag, never asks."
   - "Never skip", description: "Uses the mode below."
2. The existing "Ask" / "Accept edits" cards stay under it, with the heading "When not skipped". When the resolved value is skip, these two cards are drawn at 50 % opacity (still clickable; their value is saved).
3. The "Launch command preview" uses the resolved value (shows the skip flag when it resolves to skip).

Form state: `skip_override: Option<bool>` next to `permission`. New `FormMsg::SkipOverride(Option<bool>)`. Edit form loads it from `AgentView.skip_override`; save sends it in the patch.

**Agent row badge** (fleet list `am-app/src/screens/fleet.rs` and the floor sidebar row, wherever `state_badge` is drawn):

- When the agent's value is skip (`skip_launched` when running, else `skip_effective`): a badge "skip permissions" using the warn colours (`t.warn`, `t.state_paused_weak`), after the state badge, same `badge` helper.
- Tooltip: "Runs with `<flag>`. Source: provider setting" or "Source: this agent". When running and `skip_launched != skip_effective`: badge text gets a trailing "*" and the tooltip adds "Changes at the next start".
- No badge when the value is ask.
- Agent detail header shows the same badge.

**Fake backend** (`am-app/src/fake*.rs`): seed two agents with skip, one pinned to never skip, so the UI can be built and tested without the engine.

## 3. Tasks

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M13-B01 | BE | `am-core/src/skipperm.rs`: `SkipPermissions` with `get` (missing = true), `set`, `seed`, `from_extra`; unit tests. | F21.1a, F21.2a, F21.4a |
| M13-B02 | BE | Engine load/seed/save of `app.json` key `skipPermissions` in `Engine::start_with_state`; `set_skip_permission`, `skip_permissions()`, `Cmd::SetSkipPermissions` to floors. "Reset to defaults" leaves the key alone. | F21.1b, F21.2b, F21.2c, F21.4b |
| M13-B03 | BE | `AgentRecord`/`NewAgent`/`AgentPatch` field `skip_permissions`; resolution at every launch and resume (2.3); `launched_skip` in the runtime; `AgentView` fields; fleet status field. | F21.3a, F21.3b, F21.5c |
| M13-B04 | BE | Requests and temps: `skip_permissions = None`, accept `skipPermissions:false` only, log `skip_request_ignored` for `true`; lead created with `None`. | F21.3c, F21.3d |
| M13-B05 | BE | Registry migration (`skipSchema`, 2.4) with `skip_migrated` event; tests on an old registry file. | F21.2d |
| M13-B06 | BE | `ClaudeProvider`: `Bypass` passes `--dangerously-skip-permissions` and honours `skip_flag`; `infos()` text; update `provider_registry.rs` tests. | F21.1c |
| M13-F01 | FE | Providers screen "Skip permissions" section (2.6): per-model switches, All on/All off, toast, agent counts. Backend trait method + fake. | F21.5a, F21.1b |
| M13-F02 | FE | Agent form: "Skip permissions" three cards, "When not skipped" block, preview uses the resolved value; `cmd.rs` maps the override; drop the "Bypass hidden" mapping comment and show migrated `Bypass` correctly. | F21.3e, F21.5b |
| M13-F03 | FE | "skip permissions" badge on the agent row, agent detail header, tooltip, "*" when a restart is needed; fake seed data. | F21.5c |
| M13-T01 | TST | Core and engine tests for every lettered check below (no real CLI needed; use the fake provider and a temp `APPDATA`). | all |
| M13-T02 | TST | Manual pass in the real app on this PC (steps in section 5) with Claude Code and Antigravity; report pass/fail per check in `docs/test-report-m13.md`. | all |

Order: B01 → B02 and B03 (parallel) → B04, B05, B06; F01 after B02, F02 and F03 after B03 (the fake lets FE start at once). Then T01, T02, Reviewer, Documentation. No Designer task: section 2.6 is the design.

## 4. Lettered checks

| Code | Check |
|---|---|
| F21.1a | `get(provider, model)` returns the saved value; a missing provider or model returns true. |
| F21.1b | Toggling a model in the Providers screen writes `app.json` `skipPermissions.providers.<p>.<m>` at once. |
| F21.1c | A skipped agent's launch args carry the provider's skip flag (Claude Code and Antigravity `--dangerously-skip-permissions`, Codex `--dangerously-bypass-approvals-and-sandbox`, others their Feature 15 flag, or the user's `skipFlag`); a not-skipped agent's carry none. |
| F21.2a | With no `app.json`, every built-in provider/model resolves to skip. |
| F21.2b | After the first start, `app.json` lists every built-in provider and model as `true`. |
| F21.2c | A model set to false stays false after an app restart, after "Reset to defaults" on its provider, and after `seed` runs again. |
| F21.2d | An old registry: `bypass` agents become override true, `ask`/`acceptEdits` agents become override false with their mode kept; migrated once (`skipSchema: 1`), event logged. |
| F21.3a | A new agent with "Use provider setting" starts skipped when its model is on and with prompts when off. |
| F21.3b | "Always skip" / "Never skip" win over the provider setting; switching back to "Use provider setting" removes the field from the registry. |
| F21.3c | A temp on a model set to on is skipped even when the lead is pinned to "Never skip"; a temp on a model set to off asks even when the lead skips. |
| F21.3d | A request with `skipPermissions:false` starts that agent with prompts; with `true` on a model set to off it still asks and `skip_request_ignored` is logged. |
| F21.3e | The form's launch preview shows the skip flag exactly when the resolved value is skip. |
| F21.4a | A model not in the map (typed by hand, or new in the list) resolves to skip. |
| F21.4b | A model new in `default_models()` or as a `default_model` setting is written as `true` at the next start; existing entries are untouched. |
| F21.5a | The Providers screen shows one switch per model of the selected provider with the saved value. |
| F21.5b | The agent form shows the three skip choices with the current provider value in the first card. |
| F21.5c | The agent row and detail header show "skip permissions" for skipped agents only; "*" and tooltip when the running value differs from the setting. |

## 5. Test steps (manual, M13-T02)

1. Close the app. Rename `%APPDATA%\AgentMonitor\app.json` to `app.json.bak` (restore it at the end). Start the app with a new test folder. Check `app.json` now has `skipPermissions` with every provider and model `true` (F21.2a, F21.2b).
2. Create an agent on Claude Code, model sonnet-5.5, "Use provider setting". Check the row badge "skip permissions" and that the terminal shows no permission prompt when the agent runs a shell command; the launch preview shows `--dangerously-skip-permissions` (F21.1c, F21.3a, F21.3e, F21.5c).
3. Providers screen, Claude Code: switch sonnet-5.5 off. Check `app.json` (F21.1b). The running agent's badge shows "skip permissions*". Restart the agent: badge gone, a shell command asks for permission (F21.3a, F21.5c).
4. Edit the agent: "Always skip". Restart: skipped again. Switch to "Use provider setting": the `skipPermissions` field is gone from `registry.json` (F21.3b).
5. Click "Reset to defaults" on Claude Code and restart the app: sonnet-5.5 is still off (F21.2c).
6. As the lead, drop a temp spawn request on Antigravity (model on) and one on Claude sonnet-5.5 (off) with `"skipPermissions": true`. First is skipped; second asks and the event log has `skip_request_ignored` (F21.3c, F21.3d).
7. Create an agent with a model name typed by hand (`custom`, model `my-model`): it resolves to skip and `app.json` gains the entry (F21.4a, F21.4b).
8. Restore the old `app.json` and open a floor created before this milestone: agents keep their old behaviour, `registry.json` has `skipSchema: 1`, the event log has `skip_migrated` (F21.2d).

## 6. Open questions (each has a default; build on the default)

| # | Question | Default |
|---|---|---|
| OQ1 | Should migrated agents on old floors (pinned "Never skip") be moved to "Use provider setting" in one click? | Not built. The user changes them one by one in the form. A "Use provider setting for all agents" button on the Providers screen is a small follow-up if asked. |
| OQ2 | May an agent's request turn skip on? | No; only `false` is accepted (2.3). |
| OQ3 | Does a setting change restart running agents? | No; next start or resume, with the "*" badge as the reminder. |
| OQ4 | Claude Code flag: `--dangerously-skip-permissions` (Feature 21 text) or keep `--permission-mode bypassPermissions`? | Feature 21 text. Both skip prompts in Claude Code; the user's `skipFlag` setting can switch back. |
