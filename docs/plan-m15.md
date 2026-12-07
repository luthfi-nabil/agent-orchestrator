# Milestone 15: Separate `opencode` & `opencode-go`, `$models` Arg Placement, and Provider CLI Env

Card `AMN-5` (Planner). Written 2026-11-20 by the Planner. No user review gate: goes straight to Backend (`AMN-2`), Frontend (`AMN-3`), Tester (`AMN-4`), and Reviewer (`AMN-6`).

## 0. Verified CLI Facts (2026-11-20, Windows 11)

Labels: **[V]** verified by running `opencode` on this PC; **[U]** unverified.

1. **[V] `opencode models` output** returns one `provider/model` ID per line across namespaces:
   - `opencode-go/*` (33 models, e.g. `opencode-go/claude-haiku-5-5`, `opencode-go/gemini-4-argon`, `opencode-go/deepseek-v4-pro`)
   - `opencode/*` (37 models, e.g. `opencode/claude-sonnet-5-5`, `opencode/deepseek-v4.1-flash-free`)
   - `ollama/*` (local models, e.g. `ollama/llama3.2:1b`, `ollama/qwen3.5:9b`)
2. **[V] `opencode --help` vs `opencode mini --help`**:
   - Top-level `opencode` accepts `--auto`, `--continue`/`-c`, `--prompt <string>`, and has **no** `--model` flag.
   - `opencode mini` accepts `--model`/`-m <provider/model>`, `--continue`/`-c`, `--prompt <string>`, `--agent <string>`, and does **not** accept `--auto`.
3. **[V] `OPENCODE_CONFIG_CONTENT` exact env value (verified with `opencode --standalone debug config`)**:
   - Raw JSON **without shell quotes**: `OPENCODE_CONFIG_CONTENT={"permission":"allow"}` -> parsed by OpenCode into `permissions: [{ "action": "*", "resource": "*", "effect": "allow" }]`.
   - With outer single quotes: `OPENCODE_CONFIG_CONTENT='{"permission":"allow"}'` -> **silently ignored** (invalid JSON).
   - Therefore `LaunchSpec.env` MUST pass the exact raw JSON string `{"permission":"allow"}` with no outer single quotes.
4. **[U] `opencode mini` screen markers**: assumed to share OpenCode's existing `provider_screen.rs` and `model_detect.rs` markers (`ctrl+p commands`, `esc interrupt`, `esc to interrupt`, `permission required`, `allow once`, `allow always`). Flag as `[U]` in code comments until a live `opencode mini` PTY turn verifies them.

---

## 1. Strict Invariant (Non-Negotiable)

> **All other providers (`claude`, `antigravity`/`agy`, `gemini`, `codex`, `cursor`, `custom`) MUST remain completely untouched in `LaunchSpec.program`, `LaunchSpec.args`, `LaunchSpec.env`, `LaunchSpec.env_remove`, and behavior whenever the new optional `ProviderSetting` fields (`model_args`, `cli_env`, `skip_env`) are empty/default.**

- `claude`, `antigravity`, `gemini`, `codex`, `cursor`, `custom` have built-in `model_args = ""` and `skip_env = &[]`.
- Existing `app.json` files without the new keys deserialize cleanly via `#[serde(default)]` and serialize without adding empty keys (`skip_serializing_if`).
- Feature 13 ("no API key reaches an agent unless opted out") applies to `cli_env` and `skip_env` too.

---

## 2. Design Specification

### 2.1 Provider Split: `opencode` vs `opencode-go`

| Aspect | `opencode` | `opencode-go` |
|---|---|---|
| Canonical ID (`registry.json`, `app.json`, `limits.json`) | `"opencode"` | `"opencode-go"` |
| Aliases folded by `canonical()` / `canon()` / `Provider::from_id()` | `"opencode"` | `"opencode-go"`, `"opencode_go"`, `"opencode go"` |
| UI Display Name (`Provider::name()`) | `"OpenCode"` | `"OpenCode Go"` |
| Default `command` | `"opencode"` | `"opencode"` |
| Default `model_args` | `"mini --model $models"` | `"mini --model $models"` |
| Default `skip_flag` | `""` (`Spec.skip = &[]`) | `""` (`Spec.skip = &[]`) |
| Default `skip_env` (only on `PermissionMode::Bypass`) | `OPENCODE_CONFIG_CONTENT={"permission":"allow"}` | `OPENCODE_CONFIG_CONTENT={"permission":"allow"}` |
| Live `opencode models` filter | Keep entries **not** starting with `opencode-go/` (e.g. `opencode/*`, `ollama/*`) | Keep entries starting with `opencode-go/` |
| Built-in fallback model list (when CLI missing / empty filtered output) | `["provider default"]` | `["provider default"]` |
| Login check (`Spec.login` / UI `default_login_command`) | `ExitZero(&["models"])` / `"opencode auth list"` | `ExitZero(&["models"])` / `"opencode auth list"` |
| Brief at launch / Resume / Mid-turn | `Flag("--prompt")` / `["-c"]` / `Join` | `Flag("--prompt")` / `["-c"]` / `Join` |
| Limits (`limits.json`) | `NotApplicable` (`"n/a"`) | `NotApplicable` (`"n/a"`) |
| Skills (`am-core/src/skills.rs`) | `SkillSupport::NotLoaded` unless `skills_dir` set | `SkillSupport::NotLoaded` unless `skills_dir` set |
| Screen markers & model detection | Shared OpenCode arm | Shared OpenCode arm |

**Ordering**:
- `PROVIDER_NAMES: [&str; 8]` = `["claude", "antigravity", "gemini", "opencode", "opencode-go", "codex", "cursor", "custom"]`.
- `Provider::ALL: [Provider; 8]` in `am-app/src/model.rs` uses the exact same order.
- **`Provider::from_id()` pitfall**: Check exact matches AND `"opencode-go" | "opencode_go" | "opencode go"` **before** the `n.contains(p.id())` fallback so `"opencode_go"` can never match `"opencode"`.

**Shared Live Model Cache (`opencode_models.rs`)**:
- `OpenCodeModelCache` stays keyed by normalized launch command (`cache_key(command)`, default `"opencode"`), storing the **unfiltered** output of `<command> models`. Both `opencode` and `opencode-go` share one cached CLI call when they share the `opencode` command.
- Filtering happens at read time via pure `am_core::models::filter_opencode_models(provider, &live)`:
  - `canon(provider) == "opencode-go"` -> keep `m` where `m.trim().to_ascii_lowercase().starts_with("opencode-go/")`.
  - `canon(provider) == "opencode"` -> keep `m` where `!m.trim().to_ascii_lowercase().starts_with("opencode-go/")`.
  - Other providers -> return `models.to_vec()` unchanged.
- User custom `ProviderSetting.models` (non-empty) always wins **unfiltered** over live and built-in lists.

---

### 2.2 Serde / Data Model Changes (Backwards-Compatible)

#### `am-engine/src/provider_registry.rs` — `ProviderSetting`
Existing struct already has `#[serde(rename_all = "camelCase", default)]`. Add three optional fields:

```rust
/// Programmable model argument template using `$models` (or `$model`), e.g. `mini --model $models`.
/// Empty = use the provider's built-in default (`Spec.model_args` or `Spec.model_flag`).
#[serde(default, skip_serializing_if = "String::is_empty")]
pub model_args: String,

/// Environment variables always applied to `LaunchSpec.env` for this provider (`KEY -> VALUE`).
/// Filtered by Feature 13 (`allow_api_keys` guardrail) and harness reserved vars.
#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
pub cli_env: BTreeMap<String, String>,

/// Environment variables applied ONLY when `PermissionMode::Bypass` (skip permissions) is active.
/// Empty = use the provider's built-in `Spec.skip_env`.
#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
pub skip_env: BTreeMap<String, String>,
```

JSON keys in `app.json` under `providers.<name>`:
- `"modelArgs": "mini --model $models"`
- `"cliEnv": { "FOO": "bar" }`
- `"skipEnv": { "OPENCODE_CONFIG_CONTENT": "{\"permission\":\"allow\"}" }`

#### `am-engine/src/provider_registry.rs` — `ProviderInfo` & `Spec`
- `Spec` adds:
  - `model_args: &'static str` (`""` for all non-OpenCode specs; `"mini --model $models"` for `opencode` and `opencode-go`).
  - `skip_env: &'static [(&'static str, &'static str)]` (`&[]` for all non-OpenCode specs; `&[("OPENCODE_CONFIG_CONTENT", r#"{"permission":"allow"}"#)]` for `opencode` and `opencode-go`).
- `ProviderInfo` adds:
  - `pub model_args: String` (effective: `st.model_args` if non-empty else `spec.model_args`)
  - `pub cli_env: BTreeMap<String, String>` (`st.cli_env`)
  - `pub skip_env: BTreeMap<String, String>` (`st.skip_env` if non-empty else `spec.skip_env` as map)

#### `am-core/src/settings.rs` (or new `am-core/src/env.rs` re-exported from `am-core`)
Pure, synchronous `KEY=VALUE` text parser/formatter shared by engine and UI:
- `pub fn parse_env_lines(text: &str) -> std::result::Result<BTreeMap<String, String>, String>`:
  - Splits on `\n`, trims trailing `\r`.
  - Ignores blank/whitespace-only lines and lines starting with `#` (after leading whitespace trim).
  - Splits each remaining line on the **first `=`** only (`line.split_once('=')`). Missing `=` returns `Err("line N: expected KEY=VALUE")`.
  - Trims whitespace around `KEY`. Key must be non-empty and match `[A-Za-z_][A-Za-z0-9_]*` (else `Err("line N: invalid variable name ...")`).
  - Keeps `VALUE` **verbatim** (does NOT strip single/double quotes so raw JSON like `{"permission":"allow"}` is never corrupted).
  - Duplicate keys in the text: last line wins.
- `pub fn format_env_lines(map: &BTreeMap<String, String>) -> String`:
  - Joins `format!("{k}={v}")` with `"\n"` in `BTreeMap` deterministic sorted order.

---

### 2.3 Programmable Model Argument Placement (`$models` / `$model`)

Add pure helpers in `am-engine/src/provider.rs`:

```rust
/// Returns `None` for empty or sentinel non-model values (`provider default`, `(set in the command)`).
/// Keeps concrete values including `"auto"` (Cursor) intact.
pub fn effective_model_value(raw: &str) -> Option<&str>

/// Splits `template` via `split_command` and substitutes `$models` (first) and `$model` (second).
/// Returns `(tokens, placeholder_handled)`.
pub fn expand_model_template(template: &str, model: Option<&str>) -> (Vec<String>, bool)
```

**Exact expansion rules & edge cases**:
1. **Substitution order**: Always replace `$models` **before** `$model` so `$models` never becomes `<model>s`.
2. **Token-level substitution**: Run `split_command(template)` first, then replace inside each token. A model name containing spaces stays one argv element.
3. **When `model` is `Some(m)`**:
   - Every token containing `$models` or `$model` gets substituted (handles both `--model $models` and `--model=$models`).
   - `placeholder_handled = true` if at least one token contained `$models` or `$model`.
4. **When `model` is `None`** (empty, `"provider default"`, or `"(set in the command)"`):
   - Exact placeholder token (`"$models"` or `"$model"`): omit the token, AND if the immediately preceding emitted token starts with `'-'` (e.g. `--model`, `-m`), pop that preceding flag too so no dangling flag is passed. Set `placeholder_handled = true`.
   - Inline placeholder token (e.g. `--model=$models`): omit that token. Set `placeholder_handled = true`.
   - Non-placeholder tokens (e.g. `mini`) remain emitted (so `opencode mini --model $models` with `"provider default"` cleanly produces `["mini"]`!).
5. **No duplicate `--model` flag**:
   - In `AdapterProvider::build`:
     - Check `extra_args`: if it contains `$models` or `$model`, expand it via `expand_model_template` (`extra_sub = true`); otherwise plain `split_command(&self.setting.extra_args)` (`extra_sub = false`).
     - Effective `model_args_tpl`: `self.setting.model_args` if non-empty; else `""` if `extra_sub`; else `s.model_args`.
     - If `model_args_tpl` is empty (**all non-OpenCode providers by default**): emit `extra_toks` in the exact existing position (before `resume_first`), then `s.extra`, then built-in `s.model_flag` (only if `!extra_sub` and `model_opt.is_some()`). **Byte-for-byte identical to today.**
     - If `model_args_tpl` is non-empty (e.g. `opencode` / `opencode-go` default `"mini --model $models"`): emit `resume_first` (if any), then `model_toks`, then `extra_toks` (so subcommand `mini --model <m>` precedes user `extra_args` like `--agent build`), then `s.extra`, and skip built-in `s.model_flag` when `model_sub || extra_sub`.
   - In `ClaudeProvider::launch`:
     - When `model_args` and `extra_args` are empty (default): exact existing code path.
     - When set: normalize model with `claude_model_arg`, expand `$models`/`$model`, and skip built-in `--model` if substituted.
   - In `CustomProvider::launch`:
     - When `model_args`, `extra_args`, `skip_flag`, `cli_env`, `skip_env` are empty and `!allow_api_keys`: delegates identically to `GenericProvider::launch`.
     - When set: applies `model_args`, `extra_args` (with `$models`/`$model`), `skip_flag` (on `Bypass`), and env merge.

**Example launch verification (`opencode-go`)**:
- Input: `provider = "opencode-go"`, `model = "opencode-go/claude-sonnet-5-5"`, `permission_mode = Bypass`, `brief = Some("hi")`, default settings.
- Output `LaunchSpec`:
  - `program`: resolved `opencode`
  - `args`: `["mini", "--model", "opencode-go/claude-sonnet-5-5", "--prompt", "hi"]`
  - `env`: `[base_env..., ("OPENCODE_CONFIG_CONTENT", "{\"permission\":\"allow\"}")]`
  - `env_remove`: `env_to_remove(false)` (strips API keys + parent Claude vars)
- Same with `permission_mode = Ask`:
  - `env`: `[base_env...]` (**no** `OPENCODE_CONFIG_CONTENT`)
- Same with `model = "provider default"` or `""`:
  - `args`: `["mini", "--prompt", "hi"]` (no dangling `--model`)

---

### 2.4 Environment Variable Merging & Feature 13 Guardrails

Add pure helper in `am-engine/src/provider.rs`:

```rust
pub fn merge_provider_env(
    base: &mut Vec<(String, String)>,
    skip_env: &[(&str, &str)],
    cli_env: &BTreeMap<String, String>,
    allow_api_keys: bool,
)
```

**Precedence (lowest -> highest)**:
1. Inherited process env minus `env_remove` (handled by `am-term`).
2. `base_env(ctx)`: `AGENT_ID`, `AGENT_NAME`, `AGENT_DIR`, `FLOOR_ROOT`.
3. `skip_env`: built-in `Spec.skip_env` (or user `setting.skip_env` override when non-empty), applied **only** when `ctx.agent.permission_mode == PermissionMode::Bypass`.
4. `cli_env`: user `setting.cli_env`, always applied (overrides `skip_env` if both define the same key, e.g. user customizing `OPENCODE_CONFIG_CONTENT` with extra JSON fields).

**Security / Guardrail rules (Feature 13)**:
- **Reserved harness vars** (`AGENT_ID`, `AGENT_NAME`, `AGENT_DIR`, `FLOOR_ROOT`, case-insensitive): **never** overwritten by `skip_env` or `cli_env`.
- **Parent Claude vars** (`CLAUDE_CODE_*`, `CLAUDE_REMOTE_CONTROL*`, `CLAUDECODE`, `CLAUDE_PID`, `CLAUDE_EFFORT`, `AI_AGENT`): **never** injected by `skip_env` or `cli_env` (share one predicate with `should_strip_env`).
- **API credential vars** (`ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, case-insensitive): **blocked** from `skip_env` and `cli_env` unless `allow_keys == true`, where `allow_keys = setting.allow_api_keys || ctx.agent.allow_api_keys`.
- **Upsert semantics**: Updating an existing key (case-insensitive match on Windows / exact match) replaces the value in-place instead of pushing duplicates.
- **No-op invariant**: When both `skip_env` and `cli_env` are empty, `merge_provider_env` returns immediately without modifying `base`.
- **Defense-in-depth in `am-engine/src/session.rs` (lines 419-426)**:
  - Because `am-term/src/session.rs` applies `cmd.env(k, v)` **after** `cmd.env_remove(k)`, `session.rs` MUST:
    1. Add `ProviderRegistry::allows_api_keys(&self, name: &str) -> bool` and use `if rec.allow_api_keys || self.providers.allows_api_keys(&rec.provider)` when computing `sc.env_remove` (fixes existing edge case where `setting.allow_api_keys == true` with empty `env_to_remove(true)` fell back to `inherited_env_to_remove()`).
    2. Filter `sc.env.retain(|(k, _)| !sc.env_remove.iter().any(|r| r.eq_ignore_ascii_case(k)));` so nothing in `sc.env_remove` can ever be re-introduced via `sc.env`.

---

## 3. Task Breakdown

### Backend Tasks — Card `AMN-2` (`backend-developer`)

| ID | File(s) | Concrete Changes |
|---|---|---|
| **M15-B01** | `app/crates/am-core/src/models.rs` | Fold `"opencode-go" \| "opencode_go" \| "opencode go"` -> `"opencode-go"` in `canon()`. Add `"opencode-go"` to `builtin_models()` (`vec!["provider default"]`). Add `pub fn filter_opencode_models(provider: &str, models: &[String]) -> Vec<String>` (`opencode-go/*` for `opencode-go`, non-`opencode-go/*` for `opencode`, passthrough otherwise). Add unit tests. |
| **M15-B02** | `app/crates/am-core/src/limits.rs`, `app/crates/am-core/src/skills.rs`, `app/crates/am-core/src/settings.rs` (or `env.rs` + `lib.rs`) | Add `"opencode-go"` to `LimitsFile::default()` and `LimitsFile::ensure_defaults()`. Update `skills::plan_for` `"opencode"` arm to `"opencode" \| "opencode-go"`. Add pure `parse_env_lines` and `format_env_lines` with unit tests (JSON values verbatim, `#` comments, blank lines, bad syntax errors, invalid key names). |
| **M15-B03** | `app/crates/am-engine/src/provider_screen.rs`, `app/crates/am-engine/src/model_detect.rs`, `app/crates/am-engine/src/limits.rs` | In `provider_screen::canonical`: fold `"opencode-go" \| "opencode_go" \| "opencode go"` -> `"opencode-go"`. Update `markers_for` and `model_detect::from_screen` arms to `"opencode" \| "opencode-go"` (note `[U]` comment for `opencode mini`). In `limits.rs` command resolution (`~line 137`), map `"opencode-go" => "opencode".into()`. |
| **M15-B04** | `app/crates/am-engine/src/opencode_models.rs` | Add `pub fn is_opencode_provider(provider: &str) -> bool`. Update `OpenCodeModelCache::effective_models` so both `"opencode"` and `"opencode-go"` read the shared command cache, filter via `am_core::models::filter_opencode_models`, and respect custom `models` unfiltered. Add unit tests verifying split lists and shared cache. |
| **M15-B05** | `app/crates/am-engine/src/provider.rs` | Add `effective_model_value`, `expand_model_template`, `is_api_credential_var`, `is_reserved_harness_var`, `is_parent_claude_var` (shared with `should_strip_env`), and `merge_provider_env`. Extend `ClaudeProvider` with optional `model_args`, `extra_args`, `cli_env`, `skip_env`, `allow_api_keys` (keeping `#[derive(Default)]` and byte-identical default `launch()`). Add unit tests. |
| **M15-B06** | `app/crates/am-engine/src/provider_registry.rs`, `app/crates/am-engine/src/session.rs` | Add `model_args`, `cli_env`, `skip_env` to `ProviderSetting` (`#[serde(default, skip_serializing_if = "...")]`) and `ProviderInfo`. Add `model_args` and `skip_env` to `Spec`. Update `SPECS` to 6 entries (add `opencode-go`; set `opencode` & `opencode-go` to `model_args: "mini --model $models"`, `skip: &[]`, `skip_env: &[("OPENCODE_CONFIG_CONTENT", r#"{"permission":"allow"}"#)]`; keep all other specs untouched). Update `PROVIDER_NAMES` to 8 entries. Wire expansion & env merge in `AdapterProvider::build`, `ClaudeProvider` creation in `get()`, `CustomProvider`, and `infos_with()`. Add `ProviderRegistry::allows_api_keys` and defense-in-depth `sc.env` filtering in `session.rs`. Update/add unit tests (including `info.len() == 8`, old-JSON deserialization, and regression tests for `claude`, `antigravity`, `gemini`, `codex`, `cursor`, `custom`). |

---

### Frontend Tasks — Card `AMN-3` (`frontend-developer`)

| ID | File(s) | Concrete Changes |
|---|---|---|
| **M15-F01** | `app/crates/am-app/src/model.rs`, `app/crates/am-app/src/model/providers.rs` | Add `Provider::OpenCodeGo` after `Provider::OpenCode` in `Provider` and `Provider::ALL` (`[Provider; 8]`). Implement `id()` (`"opencode-go"`), `from_id()` (exact + `"opencode_go"`/`"opencode go"` before `contains` fallback), `name()` (`"OpenCode Go"`), `default_command()` (`"opencode"`), `default_flag()` (`""` for both `OpenCode` and `OpenCodeGo`; others untouched), `default_model_args()` (`"mini --model $models"` for `OpenCode`/`OpenCodeGo`; `""` for others), `default_skip_env()` (`OPENCODE_CONFIG_CONTENT={"permission":"allow"}` for `OpenCode`/`OpenCodeGo`; empty for others), `default_login_command()` (`"opencode auth list"`), `hint()`. Add `model_args: String`, `cli_env: BTreeMap<String, String>`, `skip_env: BTreeMap<String, String>` to `ProviderConfig` and `ProviderConfig::defaults()`. Re-export/wrap `parse_env_lines` and `format_env_lines` from `am-core`. |
| **M15-F02** | `app/crates/am-app/src/engine_backend/providers.rs`, `app/crates/am-app/src/engine_backend.rs` | In `providers.rs`: handle `Provider::OpenCodeGo` alongside `Provider::OpenCode` in `check_provider_refresh()` and `provider_facts()`. Map `model_args`, `cli_env`, `skip_env` in `load_providers()` and `setting_of()` (using `diff` against defaults for `model_args` and `skip_env`, direct clone for `cli_env`). In `engine_backend.rs`: update `apply_check()` for `matches!(r.provider, Provider::OpenCode \| Provider::OpenCodeGo)` and filter `r.live_models` via `am_core::models::filter_opencode_models(p.cfg.provider.id(), live)`. |
| **M15-F03** | `app/crates/am-app/src/app/state.rs`, `app/crates/am-app/src/app/update/settings.rs`, `app/crates/am-app/src/app.rs` | Add `ProvField::ModelArgs`, `ProvEnvKind { Cli, Skip }`, and `Message::ProvEnvEdit(ProvEnvKind, text_editor::Action)`. Add `cli_env_editor`, `skip_env_editor`, `cli_env_err`, `skip_env_err` to `ProvUi` plus `sync_prov_editors()` helper called on init, `ProvSelect`, `ProvDiscard`, `ProvReset`, `ProvSave`, and `EngineEvent::Providers` (when `draft.is_none()`). Parse editor text via `parse_env_lines`, updating draft on `Ok` and storing inline error on `Err`. |
| **M15-F04** | `app/crates/am-app/src/screens/providers.rs`, `app/crates/am-app/src/screens/skip.rs` | In `screens/providers.rs`: add **"Model arguments"** `text_input` (`ProvField::ModelArgs`, hint explaining `$models`/`$model`), **"Skip-permission environment"** `text_editor` (`ProvEnvKind::Skip`, hint showing `OPENCODE_CONFIG_CONTENT={"permission":"allow"}`), and **"CLI environment variables"** `text_editor` (`ProvEnvKind::Cli`, hint noting one `KEY=VALUE` per line, no shell quotes, API key guardrail). Show inline parse errors in `t.danger` and disable Save while an env parse error is present. In `screens/skip.rs`: update `flag_text()` so providers with empty `skip_flag` and non-empty `skip_env` display their skip env (e.g. `OPENCODE_CONFIG_CONTENT={"permission":"allow"}`) in the section intro and agent-row `⚠` badge tooltip. |
| **M15-F05** | `app/crates/am-app/src/fake.rs`, `app/crates/am-app/src/fake/seed.rs`, `app/crates/am-app/src/fake/backend.rs`, `app/crates/am-app/src/engine_backend/tests.rs`, `app/crates/am-app/src/fake/tests.rs` | Add `Provider::OpenCodeGo` to `fake.rs` limits seed (`NotApplicable`), `fake/seed.rs` `demo_providers()` (filtered `opencode-go/*` vs non-`opencode-go/*` for `OpenCode`), and `fake/backend.rs` `refresh_models()`. Update/add frontend tests covering `OpenCodeGo` picker, filtered models, `model_args`/`cli_env`/`skip_env` save/discard/reset, invalid env line blocking Save, and `app.json` round-trip. |

*(Note: `app/crates/am-app/src/screens/form.rs` already iterates `for p in Provider::ALL` and renders provider models/skip/ignore-limit dynamically, so `OpenCode Go` appears in the agent form automatically once `M15-F01` and `M15-F02` are complete; verify during testing that selecting `OpenCode Go` loads only `opencode-go/*` models and uses its own skip/ignore-limit keys.)*

---

## 4. Acceptance Criteria — Cards `AMN-4` (Tester) & `AMN-6` (Reviewer)

Use private `CARGO_TARGET_DIR=app\target-m15` during test runs and delete it before reporting done (CLAUDE.md rule). Run PTY tests with `--test-threads=1`.

| Code | Criterion | Verification |
|---|---|---|
| **M15.1** | **`opencode` and `opencode-go` are distinct providers** with separate canonical IDs, UI entries, limits (`n/a`), skills plans (`NotLoaded` unless overridden), skip-permissions keys, and ignore-limit keys. | Unit tests in `am-core`, `am-engine`, `am-app` (`FakeBackend` + `EngineBackend`); `Provider::from_id("opencode-go")` & `"opencode_go"` -> `OpenCodeGo`, `"opencode"` -> `OpenCode`. |
| **M15.2** | **Filtered live `opencode models` lists**: `opencode-go` lists only `opencode-go/*`; `opencode` lists only non-`opencode-go/*` (`opencode/*`, `ollama/*`, etc.); both share one cached CLI call; custom `models` override unfiltered; failure/empty falls back to `["provider default"]`. | Unit tests in `am-core/src/models.rs`, `am-engine/src/opencode_models.rs`, `am-engine/src/provider_registry.rs`, `am-app/src/engine_backend/tests.rs`. |
| **M15.3** | **OpenCode / OpenCode Go launch & skip-permissions env**: `opencode-go` with model `opencode-go/claude-sonnet-5-5` and `PermissionMode::Bypass` produces `args = ["mini", "--model", "opencode-go/claude-sonnet-5-5"]` (plus `--prompt <brief>` if given) and `env` containing `("OPENCODE_CONFIG_CONTENT", "{\"permission\":\"allow\"}")` (raw JSON, **no** outer single quotes). With `PermissionMode::Ask`, `OPENCODE_CONFIG_CONTENT` is **absent**. With `model = ""` or `"provider default"`, `--model` is omitted cleanly (`["mini"]`). | Unit tests in `provider_registry.rs` + wiring test in `am-engine/tests/provider_wiring.rs` inspecting spawned child env/args. |
| **M15.4** | **`$models` / `$model` placeholder substitution**: works in `model_args` and `extra_args`, handles `--model $models` and `--model=$models`, replaces `$models` before `$model` (no trailing `s` bug), never appends a duplicate built-in `--model`/`-m` flag, and drops dangling preceding flag when model is empty/`"provider default"`. | Unit tests in `provider.rs` and `provider_registry.rs`. |
| **M15.5** | **Per-provider CLI env & Feature 13 guardrail**: `cli_env` entries reach `LaunchSpec.env` and the spawned PTY child; `cli_env` overrides `skip_env` on key collision; `AGENT_ID`/`AGENT_NAME`/`AGENT_DIR`/`FLOOR_ROOT` and parent `CLAUDE_*` vars cannot be clobbered; `API_CREDENTIAL_VARS` in `cli_env`/`skip_env` are stripped when `allow_api_keys` is false (both provider and agent) and allowed only when opted in; defense-in-depth filter in `session.rs` verified. | Unit tests in `provider.rs` & `provider_registry.rs` + `am-engine/tests/provider_wiring.rs` PTY env test. |
| **M15.6** | **Persistence & backwards compatibility**: `modelArgs`, `cliEnv`, `skipEnv` survive `app.json` save/reload; pre-M15 `app.json` (without these keys) loads with defaults and zero errors; empty fields are omitted from serialized JSON (`skip_serializing_if`). | Serde round-trip & legacy JSON fixture tests in `provider_registry.rs` and `engine.rs`. |
| **M15.7** | **STRICT INVARIANT — Other providers untouched**: Snapshot/regression tests proving `claude`, `antigravity` (`agy`), `gemini`, `codex`, `cursor`, and `custom` produce **byte-for-byte identical** `program`, `args`, `env`, and `env_remove` when `model_args`, `cli_env`, `skip_env` are empty/default (both `Ask` and `Bypass`, with and without `brief`/`resume`). | Explicit regression test `other_providers_unchanged_with_default_m15_fields` in `provider_registry.rs`. |
| **M15.8** | **UI ergonomics & validation**: Providers screen displays `OpenCode Go`, editable `Model arguments`, `Skip-permission environment`, and `CLI environment variables`; malformed `KEY=VALUE` lines show an inline error and disable `Save`; `Discard` and `Reset to defaults` restore editors; `screens/skip.rs` badge tooltip shows `OPENCODE_CONFIG_CONTENT={"permission":"allow"}` for OpenCode / OpenCode Go; `usage_tests` passes (`all.len() == app.providers.len() == 8`). | `cargo test -p am-app` including new tests in `engine_backend/tests.rs`, `fake/tests.rs`, and `screens/skip.rs`. |

---

## 5. Edge Cases & Reviewer Checklist (`AMN-6`)

1. **Replacement order bug**: Confirm `$models` is replaced before `$model` in `expand_model_template`.
2. **Shell-quote trap**: Confirm `OPENCODE_CONFIG_CONTENT` default value is `r#"{"permission":"allow"}"#`, NOT `r#"'{"permission":"allow"}'"#`.
3. **`Provider::from_id` substring trap**: Confirm `"opencode_go"` and `"opencode-go"` map to `Provider::OpenCodeGo`, never `Provider::OpenCode`.
4. **Feature 13 bypass via `am-term` env ordering**: Confirm `session.rs` strips `sc.env_remove` keys from `sc.env` AND handles `self.providers.allows_api_keys(&rec.provider)` before `spec.env_remove.is_empty()` fallback.
5. **Architecture boundaries**: No `am_engine` imports in `am-app/src/screens/*.rs`; env line parsing lives in `am-core` (not duplicated in UI/engine); no file grows past the 1,000-line ceiling unnecessarily.
6. **Clean build & zero leftover target dir**: `cargo test --workspace` passes (with `--test-threads=1` for PTY suites) and any `app\target-*` folder is deleted after testing.
