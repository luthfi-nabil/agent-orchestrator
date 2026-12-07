# Spike: which model an agent really runs, and the models `agy` offers

Backend Developer (trust prompt and models), 2026-11-19. Windows 11, `agy` 1.5.11, `claude` 2.1.328, PTY through `am-term`.

Labels: **[V]** verified here by running it. **[H]** read from the CLI's own help. **[U]** unverified.

## 1. Why the app showed the wrong model

The model in the registry (`AgentRecord.model`) is only what the app configured at start. It was never read back. Two ways it goes wrong [V]:

- `agy --model <x>` with an `x` the CLI does not know does not fail. The CLI logs `failed to apply model override: ... model <x> is not recognized` and runs its own default (`Gemini 4 Argon`). The old Antigravity list (`sonnet-5.5`, `gemini-3-pro`, `gpt-5.1`) and a label such as `Claude Sonnet 4.6 (Thinking)` are not ids of `agy models`, so the agent said Gemini 4 Argon on its screen while the app said Claude Sonnet 4.6.
- The user can switch model inside the CLI (`/model`); the registry cannot know.

## 2. Models of `agy` today [V]

`agy models` (signed in) prints one `<id><TAB><label>` row per model (23 rows). `--model` takes the id. [V] The footer of the TUI shows `<mode> · <model> · <effort>`, for example `auto · Gemini 4 Argon · low`; the header shows `Gemini 4 Argon (Medium)`. [V]

| Family | Ids (effort suffix) |
|---|---|
| Claude Sonnet 5.5 | `claude-sonnet-5-5-low`, `-medium`, `-high` |
| Claude Opus 5.5 | `claude-opus-5-5-low`, `-medium`, `-high` |
| Gemini 4 Argon | `gemini-4-argon-low`, `-medium`, `-high` |
| Gemini 4 Neon | `gemini-4-neon-low`, `-medium`, `-high`, `-xhigh` |
| Gemini 4 Hydrogen | `gemini-4-hydrogen-low`, `-medium`, `-high`, `-xhigh` |
| Gemini 3.8 Flash | `gemini-3.8-flash-low`, `-medium`, `-high` |
| Orchestrator | `gemini-pro-orchestrator-neon` (Orchestrator (Neon)), `gemini-pro-orchestrator-g1-pro` (Orchestrator (Argon)) |
| GPT-OSS | `gpt-oss-120b-medium` |

There is **no** `Claude Sonnet 4.6`, `Fable 4.7`, `Lyric 4.7`, `gemini-3-pro` or `gpt-5.1` any more. The project rule text that says "Antigravity has no Sonnet 5.5; its newest Claude is Sonnet 4.6 (Thinking)" is out of date: `agy` offers Claude Sonnet 5.5 and Opus 5.5 (Low/Medium/High).

Limit groups from `agy -p "/usage" --output-format json` (zero turns, run from PowerShell) [V]:

| Group | Models | Windows |
|---|---|---|
| Gemini Models | Gemini 4 Neon, Gemini 4 Hydrogen, Orchestrator (Neon), Gemini 3.8 Flash | weekly, 5 h |
| Claude and GPT models | Claude Opus 5.5, Claude Sonnet 5.5, GPT-OSS 120B | weekly, 5 h |
| Gemini 4 Argon | Gemini 4 Argon (separate quota on paid Pro plans; "Orchestrator (Argon)" is its id `g1-pro`) | weekly only |

Trap [V]: running `agy -p "/usage"` from Git Bash lets MSYS rewrite `/usage` into a path; the CLI then spends a real model turn (it happened once in this spike). Use PowerShell (the app runs it without a shell).

### What the app does now

- `am_core::models::AGY_BUILTIN` holds the 23 rows (Claude first: it is the fallback of the developer roles; the first row, `claude-sonnet-5-5-medium`, is the default model of a new Antigravity agent). `parse_agy_models` reads the live output of `agy models`.
- The list is editable: `ProviderSetting.models` (`app.json` key `providers.<provider>.models`). Empty = the built-in list; a list the user saves **replaces** it. A new model gets skip-permissions = true by the F21 rule.
- `agy_group_for_model` maps ids and labels to the three groups above (`g1-pro` and `Orchestrator (Argon)` to Argon).
- The skip-permissions map is seeded with every model of every provider list at the first start; a saved value is never reset.
- The launch turns a label into the id (`Gemini 4 Argon (Low)` -> `gemini-4-argon-low`); an unknown model is passed as given (the CLI then runs its default and the detection below says so).

## 3. Detecting the model that really runs

| Provider | Source | How | Status |
|---|---|---|---|
| Claude Code | telemetry | `SessionStart` hook `model` (id) and status line `model.id` + `model.display_name` | id [V] (earlier spikes); `display_name` is read from the status-line JSON, [U] on a live run |
| Claude Code | screen | banner row `Sonnet 5.5 · Claude Pro` (second row of the start screen) | [V] 2.1.328 |
| Antigravity | telemetry | per-agent CLI log: the app starts `agy --log-file <agent folder>\agy-cli.log`; the line `Propagating selected model override to backend: label="Gemini 4 Argon (Low)"` names the model; only bytes written after the start are read | [V] written at start by the interactive TUI and by print mode; a later `/model` switch is [U] |
| Antigravity | screen | footer `[mode ·] <Model> · <effort>` (current model) first, then the header `<Model> (<Effort>)` | [V] |
| OpenCode | screen | `Build [auto] · <Model> OpenCode · high` or `Build · <Model> · 1.1s` | [V] on two captured screens, other layouts [U] |
| Gemini, Codex, Cursor, custom | - | no model marker known | **unknown** [U] |

Order: telemetry beats the screen; a screen value can change when the screen changes; a hook CLI's screen is not read once telemetry exists. The screen and the log are read at most every 2 s. Nothing found: `model_source = unknown`, the UI shows the configured model and says it is not confirmed.

Comparison (`am_core::models::same_model`): letters and digits only, one contains the other. `sonnet` = `claude-sonnet-5-5`; `gemini-4-argon-medium` = `Gemini 4 Argon (Medium)`; `Claude Sonnet 4.6 (Thinking)` is not Argon; a configured value that names no model (`provider default`, `auto`, empty) is never a mismatch.

Event: `model-mismatch` in `log.jsonl` (`provider`, `configured`, `detected`, `source`), once per distinct detected value.

## 4. Related finding of the same session: trust prompt

Claude Code 2.1.328 asks `Adding a new directory` (default answer "No, exit") for `--add-dir` folders passed with the Windows `\\?\` prefix, even when the parent folder is trusted. See `Progress\Backend-Developer-model-detection-2026-11-19.md`.
