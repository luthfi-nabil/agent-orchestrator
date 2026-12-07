# Spike: OpenCode & OpenCode Go Quota / Usage-Limits Sources

Backend Developer (`backend-spike`), 2026-11-20. Windows 11. Card `AMN-10` (M14.3), Feature 8 ("Usage limits meter") & Feature 13 ("Subscription CLIs, not an API — no API keys").

**Question:** Do `opencode` (`OpenCode`) and `opencode-go` (`OpenCode Go`) expose usable quota / usage-limit / credit window information on this PC via CLI or stored OAuth without passing or reading API keys?

**Labels:** **[V]** verified directly on this PC (CLI output, OpenAPI schema, SQLite schema, or log evidence). **[I]** inferred from observed behavior/schemas. **[U]** unverified on this PC.

---

## 1. Executive Summary & Recommendation

1. **`opencode-go` -> Implement real usage-limit metering (Option (a)).** [V]
   `opencode` CLI v2.3.2 exposes `opencode api experimental.usage.limits` (`GET /api/experimental/usage/limits`), which queries the user's signed-in OpenCode Console workspace (`https://opencode.ai/console`) via OpenCode's stored OAuth session and returns exact percentage meters and reset timestamps (Unix ms) for OpenCode Go:
   - `data.go.rolling` (`percent`, `limited`, `resetsAt` — ~5-hour rolling window)
   - `data.go.weekly` (`percent`, `limited`, `resetsAt` — weekly window)
   - `data.go.monthly` (`percent`, `limited`, `resetsAt` — monthly window)
   - Costs **0 LLM turns**, runs in **~0.57 s** against the background service (or **~2.1–2.4 s** with `--standalone` when no service is running), and succeeds with **all API-key environment variables stripped** (`env_to_remove(false)`).
2. **`opencode` (OpenCode Console / free / pay-as-you-go) -> Keep `n/a` by design for now (Option (b)), with optional future Console budget support.** [V]
   - `opencode` free-model rate limits (e.g. `"Free usage limit reached"`) are **not** exposed by `experimental.usage.limits` or `opencode stats`.
   - Pay-as-you-go Console credit balance (e.g. `"Insufficient balance... billed to OpenCode Models credits"`) is **not** exposed by `experimental.usage.limits`.
   - The endpoint does include `data.budgets[]` (workspace USD spending budgets when configured in OpenCode Console), which is empty (`[]`) on this PC. Without configured Console budgets, `opencode` has no limit windows to meter and should remain `n/a` (`LimitStatus::NotApplicable`).

---

## 2. CLI & Local State Findings

### 2.1 Installed CLI & Commands

| Probe | Result | Label |
|---|---|---|
| `opencode --version` | `opencode v2.3.2` (`%APPDATA%\npm\opencode.cmd` -> `node_modules\@opencode\cli\bin\opencode.exe`) | **V** |
| `opencode --help`, `opencode mini --help`, `opencode run --help` | No `/usage` print-mode slash command equivalent to Claude/Agy (`opencode run` runs an actual LLM turn; `api` command queries the local OpenCode HTTP API). | **V** |
| `opencode auth list --format json` | Two active connections: `opencode-go` (`"OpenCode Go"`, `method: "key"`) and `opencode` (`"OpenCode Console"`, `label: "Personal"`, `method: "oauth"`). | **V** |
| `opencode stats --json --days 7 --cost --models --full` | Local SQLite aggregate only: sessions (39), subagents (4), prompts (65), steps (1430), input/output/reasoning/cache tokens, tool counts, `cost: 0`. **No** quota/limit windows or remaining allowance. | **V** |
| `opencode service status` | Prints `http://127.0.0.1:28894` when background daemon is running. | **V** |
| `opencode debug paths` | Data/DB: `%USERPROFILE%\.local\share\opencode\opencode.db`; State: `%USERPROFILE%\.local\state\opencode`; Config: `%USERPROFILE%\.config\opencode`. | **V** |
| `opencode debug config` | Both `opencode` ("Personal / OpenCode", 50 models) and `opencode-go` ("OpenCode Go") carry `"headers": { "x-opencode-org-id": "***" }` from Console remote config. | **V** |

### 2.2 Stored Credentials & Local Database (`opencode.db`)

Inspected table schemas and non-secret metadata only (no token/key values read or logged):

- `credential` table stores two active rows:
  - `integration_id = "opencode"`: `type = "oauth"`, `methodID = "device"`, `expires`, and `metadata` (`server: "https://opencode.ai/console"`, `accountID`, `email`, `orgID`, `orgName`). [V]
  - `integration_id = "opencode-go"`: `type = "key"` (an API/subscription key stored inside OpenCode's DB, **not** used by `experimental.usage.limits`). [V]
- `account`, `account_state`, `control_account` tables exist in the schema but are empty (`0` rows). [V]
- `session_v2` and `session_message` store `cost: 0` and per-turn token counts; no rate-limit headers or quota fields are persisted in session rows. [V]
- `opencode.log` shows two distinct non-Go `opencode` failure modes that are **not** metered as windows in `experimental.usage.limits`:
  - `AI.Error: Free usage limit reached. Free models work in OpenCode (https://opencode.ai); subscribe to OpenCode Go to keep going...` [V]
  - `AI.Error: Insufficient balance. This request is pay-as-you-go, billed to OpenCode Models credits. Top up at https://opencode.ai/console/...` [V]

### 2.3 `GET /api/experimental/usage/limits` (`experimental.usage.limits`)

Discovered in `opencode api GET /openapi.json` (`opencode HttpApi` v0.0.1, 142 paths total).

**OpenAPI description:**
> *"Return the OpenCode Go allowance and Console budgets of the OpenCode Console workspace the location is signed in to, or null when it isn't signed in."* [V]

**OpenAPI response schema (`200 OK`):**
- Top-level: `{ "location": { "directory": string, ... }, "data": UsageLimits.Info | null }`
- `UsageLimits.Info`:
  - `workspace`: `{ "id": string, "name"?: string, "usageURL": string }`
  - `go` *(optional)*: `{ "rolling": UsageLimits.Meter, "weekly": UsageLimits.Meter, "monthly": UsageLimits.Meter }`
  - `budgets` *(required array)*: `UsageLimits.Budget[]`
- `UsageLimits.Meter`:
  - `percent`: `number` (`0..=100`)
  - `limited`: `boolean`
  - `resetsAt`: `number` (milliseconds since Unix epoch)
- `UsageLimits.Budget`:
  - `id`: `string`, `limit`: `number` (USD), `spent`: `number` (USD), `scope`: `"each" | "combined"`, `per`: `"set" | "model"`, `coverage`: `"all" | "models"`, `models`: `{ providerID, modelID, name, spent? }[]`, `vendors`: `string[]`, `inputPriceAtLeast?`: `number`, `picked`: `boolean`, `shared`: `boolean`, `resetsAt`: `number` (Unix epoch ms).

**Live CLI probes (verified 2026-11-20T07:18Z / 14:18+07:00):**

1. `opencode api experimental.usage.limits` (**0.57 s**, rc=0):
   ```json
   {
     "location": { "directory": "C:\\Users\\Luthfi" },
     "data": {
       "workspace": {
         "id": "org_...",
         "name": "Personal",
         "usageURL": "https://opencode.ai/console/org_.../activity/overview"
       },
       "go": {
         "rolling": { "percent": 13, "limited": false, "resetsAt": 1795159327000 },
         "weekly":  { "percent": 6,  "limited": false, "resetsAt": 1795392000000 },
         "monthly": { "percent": 3,  "limited": false, "resetsAt": 1797699337000 }
       },
       "budgets": []
     }
   }
   ```
   - `resetsAt` timestamps convert cleanly to UTC:
     - `rolling`: `2026-11-20T07:22:07Z` (~3m remaining on current rolling 5h window) [V]
     - `weekly`: `2026-11-23T00:00:00Z` (Monday 00:00 UTC) [V]
     - `monthly`: `2026-12-19T16:55:37Z` (~29d 9h remaining) [V]
   - Verified `rolling.percent` updates live during active `opencode-go` usage (observed ticking `12` -> `13`). [V]
2. `opencode --standalone api experimental.usage.limits` (**2.12–2.39 s**, rc=0):
   - Returns identical payload without needing the background service running. [V]
3. `opencode api experimental.usage.limits` with `env_to_remove(false)` (all `API_CREDENTIAL_VARS`, `OPENCODE_API_KEY`, and parent `CLAUDE_*` vars stripped):
   - **Succeeds identically** (rc=0, same JSON) because authentication uses the stored OpenCode Console OAuth session in `opencode.db`, not an API-key env var. [V]
4. `opencode --server http://127.0.0.1:1 api experimental.usage.limits` (unreachable daemon):
   - Fails fast in **0.28 s** (rc=1, `ECONNREFUSED`). Shows why either `--standalone` directly or `api` -> `--standalone` fallback is needed if the background service isn't running. [V]

### 2.4 Unverified Cases

- **[U]** Output when `opencode` Console OAuth is logged out (schema says `data: null`; not tested by logging out the user's active session).
- **[U]** Output when Console OAuth is signed in **without** an OpenCode Go subscription (schema marks `go` as optional, so `data.go` is expected to be omitted/null; inferred **[I]**).
- **[U]** Live shape of `data.budgets[]` when a Console USD spending budget is configured (`budgets` was `[]` on this PC).
- **[U]** Whether `opencode` `api` auto-starts the background service when no service is running and `--standalone` is omitted, or fails like `--server` with `ECONNREFUSED`. Using `--standalone` (or falling back to `--standalone`) avoids this ambiguity.

---

## 3. Concrete Implementation Design (Feature 13 Compliant)

### 3.1 `opencode-go` (Recommended: Enable Meter)

1. **`am-core/src/limits.rs`:**
   - Update `supports_usage_limits(provider)`:
     ```rust
     matches!(
         provider.trim().to_ascii_lowercase().as_str(),
         "claude" | "claude-code" | "antigravity" | "agy" | "opencode-go" | "opencode_go" | "opencode go"
     )
     ```
     (`LimitsFile::default()` and `ensure_defaults()` already create `"opencode-go"`, and `ProviderLimitRecord::for_provider("opencode-go")` will now initialize it to `LimitStatus::NoReading` instead of `LimitStatus::NotApplicable`.)
   - Add `pub fn parse_opencode_limits_json(raw: &str) -> std::result::Result<OpenCodeLimitsParsed, String>` (or `parse_opencode_go_usage_json(raw: &str) -> Result<ParsedUsage, String>`):
     - Parse JSON `{ "data": ... }`.
     - If `data` is `null` -> return a distinct variant/error mapped to `LimitStatus::NotLoggedIn` (matches OpenAPI spec: *"or null when it isn't signed in"*).
     - If `data.go` is missing/null -> return a distinct variant mapped to `LimitStatus::NotApplicable` (`"signed in to OpenCode Console, no OpenCode Go allowance"`).
     - Extract the 3 meters from `data.go`:
       - `rolling` -> window `"5h"` (note: `LimitWindowRecord::resets_at_label()` already formats `window == "5h"` as compact `%H:%M`; alternatively `"rolling"` if UI distinction is preferred).
       - `weekly` -> window `"weekly"`.
       - `monthly` -> window `"monthly"`.
     - For each meter:
       - `used_pct = meter.percent.round().clamp(0.0, 100.0) as u8` (if `meter.limited` is `true` and `used_pct < 100`, consider keeping `used_pct` or clamping; note `percent` is normally `100` when limited **[I]**).
       - Convert `meter.resetsAt` (Unix ms `i64`/`f64`) via `DateTime::from_timestamp_millis(ms)` to UTC RFC3339 (`to_rfc3339_opts(SecondsFormat::Secs, true)`).
     - Set `plan`: `Some("OpenCode Go".into())` (optionally enriched with `workspace.name` if desired, e.g. `"OpenCode Go (Personal)"`).

2. **`am-engine/src/limits.rs`:**
   - `usage_command_for("opencode-go")` already maps `"opencode-go" => "opencode".into()` (line 139) and respects user overrides in `settings.provider_commands`.
   - `resolve_program("opencode")` on Windows resolves `opencode.cmd` -> `opencode.exe` directly via `exe_behind_shim` (`am-engine/src/provider.rs:320`).
   - In `run_usage_command(provider, command)`:
     - Keep `env_to_remove(false)` (all API keys stripped; verified to work).
     - When `provider == "opencode-go"`:
       - Do **not** append `["-p", "/usage", "--output-format", "json"]`.
       - First try `["api", "experimental.usage.limits"]` (~0.57 s when background service is running); if it fails with connection error / non-zero exit (no running service), or simply run `["--standalone", "api", "experimental.usage.limits"]` directly (~2.1–2.4 s, zero daemon dependency, well within `POLL_TIMEOUT = 20s`). Running `--standalone` as fallback (or default) guarantees it works even when no `opencode` background service is running.
       - Record `source = "/api/experimental/usage/limits"`.
       - Map `data == null` -> `PollOutcome::Status(LimitStatus::NotLoggedIn, ...)` and missing `data.go` -> `PollOutcome::Status(LimitStatus::NotApplicable, ...)`.
   - In `tick_limits_at(...)`:
     - Replace hardcoded `["claude", "antigravity"]` startup/stale polling loop with `["claude", "antigravity", "opencode-go"]` (and poll `"opencode-go"` every `AGY_ACTIVE_POLL_EVERY` = 5 min while `has_active_provider("opencode-go")` is true, plus optional `on_opencode_go_turn_end()` with 60 s cooldown just like `on_agy_turn_end()` so the rolling 5h bar updates promptly after turns).
   - **No UI (`am-app`) changes required** for basic display: `guard_m5/limits.rs`, `screens/usage.rs`, `guard_map.rs`, and `fleet.json` already iterate all providers in `LimitsFile` and render arbitrary `LimitWindowRecord`s (`"5h"`, `"weekly"`, `"monthly"`). (Only `am-app/src/fake.rs` seed data would optionally be updated if fake mode should demo `OpenCodeGo` windows.)

3. **Edge-case caveats for `opencode-go`:**
   - **API-key-only `opencode-go` without Console OAuth:** `opencode-go` auth in `opencode auth list` shows `method: "key"`, while `experimental.usage.limits` authenticates using the `opencode` ("OpenCode Console") OAuth credential. If a user configures only an `opencode-go` key without signing in to OpenCode Console OAuth, `experimental.usage.limits` returns `data: null` (`NotLoggedIn`), so the meter degrades gracefully to `n/a · not logged in` and never blocks agents (`fullest()` returns `None` when `status != Ok`).
   - **Experimental API stability:** The route is under `/api/experimental/usage/limits` in `opencode` v2.3.2. `run_usage_command` already keeps prior good readings or surfaces `LimitStatus::Error` cleanly if a future CLI version changes or removes the route (F8.4e).

### 3.2 `opencode` (OpenCode Console: Keep `n/a` by Design)

- Keep `supports_usage_limits("opencode") == false` (`LimitStatus::NotApplicable` -> `"n/a · this CLI reports no usage limits"`).
- **Rationale:**
  1. Free-tier models (`opencode/*-free`) have server-side free usage caps that are not exposed as percentage windows by any CLI command or `/api/experimental/usage/limits`.
  2. Pay-as-you-go Console models draw from prepaid USD credits, whose remaining balance is not returned by `/api/experimental/usage/limits`.
  3. Workspace `budgets[]` in `/api/experimental/usage/limits` are optional user-configured USD spend caps (`[]` by default); if desired in a future milestone, `budgets` with `picked == true` and `limit > 0` could be mapped to `used_pct = (spent / limit * 100.0)` for `opencode`, but keeping `opencode` at `n/a` today (using existing token budgets instead) avoids misleading partial coverage when `budgets` is empty.
