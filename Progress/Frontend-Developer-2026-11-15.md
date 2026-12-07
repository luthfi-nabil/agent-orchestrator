# Progress — Frontend Developer (`worker-m5-frontend-4`) — 2026-11-15

## Work: AMN-21 — M5 Frontend Re-Match (`Guardrails`, `Fleet`, Orchestrator Banner)

Re-matched the Milestone 5 Iced screens (`am-app`) to the M5-D02 mockups (`app/design/guardrails.html`, `app/design/fleet.html`, `app/design/mock-fleet.js`, `app/design/styles.css`) and closed the gaps documented in `Progress/Designer-2026-11-15.md`.

### What Changed

1. **`crates/am-app/src/model.rs`**
   - Added `PauseReason::chip_text(self)` (`"stopped"` for `BreakerStop`, `"paused · limit"`, `"paused · budget"`, `"paused · delivery failed"`, `"constrained"`, `"paused · by you"`) and updated `PauseReason::User.label()` to `"by you"`.
   - Added `BudgetPeriod` label helpers matching `amPeriod` in `mock-fleet.js` (`short()`, `used_col()`, `per()`, `clears()`, `window_desc()`).
   - Extended `AgentGuard` with `limit_own: bool` and `resumes_at: Option<String>`.
   - Extended `LimitStatus` with `chip_text(self)` and `why_text(self, Provider)` (`"n/a (reports no limits)"`, `"not logged in"`, `"not installed"`, `"no reading yet"`).
   - Extended `LimitWindow` with `resets_at: Option<String>` and `short_name(&self)`.
   - Extended `ProviderLimit` with `source: Option<String>`, `warn_pct: u8`, `pause_pct: u8`, and `fullest(&self, group: Option<&str>)`.
   - Extended `RuleKey` with `RepeatTurns` and `BreakerRules` with `repeat_turns_n: u32` (default `5`).
   - Added `GuardData::provider_limit(&self, p: Provider)`.
   - Extended `GuardCmd` with `ResumeFloor`, `LimitWarn(Provider, u8)`, `LimitPause(Provider, u8)`, and `RefreshLimits(Provider)`.

2. **`crates/am-app/src/screens/guard_m5.rs` (`design/guardrails.html`)**
   - **Panel order:** `Usage limits` placed above `Token budgets`, followed by `Circuit breaker` and `Recent trips`.
   - **Usage limits panel:**
     - Per-provider `Warn at [input] %`, `Pause at [input] %` (`GuardField::LimitWarn` / `LimitPause`, validated `1..=100` via `parse_pct`), and `↻ Refresh` (`GuardCmd::RefreshLimits`).
     - Plan tag (`Pro plan` or `plan not reported`), status tag (`ok`, `no reading yet`, `stale · read X min ago` + `refreshing…`), and `read X s ago · <source>`.
     - Antigravity model-group subheaders (`Gemini Models`, `Claude and GPT models`, `Gemini 4 Argon`), threshold-colored `meter_at` bars, and `resets in <in> · <at>` / `paused N agent(s) · resets at <at>`.
     - `No reading yet` empty state box when `LimitStatus::NoReading`.
     - Explicit `n/a` rows for `OpenCode` (`n/a (reports no limits)`), `Gemini` (`not logged in` + `Log in →`), `Codex` (`not installed` + `Providers →`), and `Cursor` (`not installed` + `Providers →`).
     - Account-scope explanation footer (`.lm-foot`).
   - **Floor budget crossed callout:**
     - Period-following explanation text and both `Raise to <raise> and resume` and `Resume until the window clears` (`GuardCmd::ResumeFloor`) buttons.
   - **Token budgets panel:**
     - Renamed `Budget window` to `Period`; all period-dependent labels (`Floor budget per 5 hours` / `per day`, `Default budget per agent per 5 hours` / `per day`, `Used in the last 5 h / limit` / `Used today / limit`, `When a budget is crossed` hint, and panel subtitle) follow `g.period`.
     - Per-agent table distinguishes token-budgeted agents (bar + `used / limit`, `own` / `default` / `tokenCap` tag + input box), meter-budgeted agents (`qa` on Antigravity: mini limit bar + `budgeted by limits meter` tag + `meter` source), and unbudgeted agents (`researcher` on Gemini: `not budgeted` tag + `no token figures, no limit reading`).
     - Per-row `Resume…` (budget) and `resumes <at>` + `Resume anyway` (limit) actions alongside `▣`.
   - **Circuit breaker panel:**
     - Updated `steer → constrain → stop` ladder copy.
     - 4-column rules table (`Rule | Trips when | Threshold | Covers`) with provider coverage tags and notes (`Claude Code` + `needs tool hooks`, `All providers`, `Providers with token figures` + `Claude Code; OpenCode best effort`).
     - Separate `Repeat` steppers for outbox messages (`RuleKey::Repeat`, `"messages in 10 min"`) and end-of-turn screen repeats (`RuleKey::RepeatTurns`, `"turns in a row"`).
     - Per-agent breaker table listing live agents (`clear` / `no trips` when untripped) with `▣`, `Restart` (when `Stop`), `Reset level` (when `Steer`/`Constrain`), and `Log`.
   - **Resume modal & Orchestrator banner:**
     - Period-aware budget resume modal and warning-callout limit resume modal.
     - Full-width orchestrator guardrail banner supporting `budget`, `limit`, and `breaker-stop` reasons plus `Open in Ask me · <CARD> →`.

3. **`crates/am-app/src/screens/fleet.rs` (`design/fleet.html`)**
   - Added `FleetSort::Limit` and 13th `LIMIT` column (`{pct}% {short}` + mini bar or `n/a`).
   - Period-following tiles (`Tokens · last 5 h` / `Tokens · today` showing counted tokens against the floor budget; `Cost · last 5 h (est.)` / `Cost today (est.)`).
   - Added the **Usage limits** summary strip under the tiles with per-provider chips and `Guardrails →` link.
   - Updated `BUDGET` column header (`BUDGET · LAST 5 H` / `BUDGET · TODAY`) and cells (`by meter` tag when meter-budgeted, `not budgeted` tag when neither).
   - Added `pause_chip` with `+N` multi-reason badge, queue hold prefix (`⏸ ` / `◐ `), model subtitle under agent name, and `↗` detail drawer button next to `▣`.

4. **`crates/am-app/src/screens/guardrails.rs`, `screens/floor.rs`, `app.rs`, `fake.rs`**
   - `guardrails.rs`: temp rows use `pause_chip` and include `▣` live terminal button.
   - `screens/floor.rs`: `state_cell` uses `PauseReason::chip_text()` and shows `+N` when multiple pause reasons hold.
   - `app.rs`: full-width banner placement in `shell()`, period-following titlebar token counter (`counted · last 5 h` / `counted · today`), `LimitWarn`/`LimitPause` commit handling, and `RuleKey::RepeatTurns` stepping.
   - `fake.rs`: updated demo guard data and `fleet.json` schema to match `mock-fleet.js`.

### Verification

- Ran `$env:CARGO_TARGET_DIR="target-fe4"; cargo test -p am-app -- --test-threads=1` → **82 passed, 0 failed**.
- `am-engine`, `am-core`, and `am-term` were not modified.
