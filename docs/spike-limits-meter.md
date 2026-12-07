# Spike: usage-limits meter per provider CLI

Planner (worker-m5-plan), 2026-11-15. Windows 11. Card AMN-21, Feature 8 "usage limits meter".

Question: how can Agent Monitor read each provider's own usage-limit windows (5-hour and weekly % used, reset time) with no API key?

Labels: **[V]** verified here by running it. **[H]** read from the CLI's own help or changelog. **[U]** unverified.

Quota spent: 0 model turns on Claude Code; 2 accidental one-line turns on `agy` (see "Trap" in section 2); 0 on the others. No API key was used or read. No reference-app program file was opened.

## 1. Result per CLI

| Provider | Installed | Limits readable | How | Costs a turn | Status |
|----------|-----------|-----------------|-----|--------------|--------|
| `claude` 2.1.325 | yes, logged in (plan pro) | yes: 5-hour, weekly, weekly per model | (a) status-line JSON `rate_limits.*` of a running agent; (b) `claude -p "/usage" --output-format json` | no | **V** |
| `agy` 1.5.9 | yes, logged in | yes: 5-hour and weekly per model group | `agy -p "/usage" --output-format json` | no | **V** |
| `gemini` 0.68.0 | yes, login refused by Google | no | none reachable | - | **n/a here**, format **U** |
| `opencode` 2.1.3 | yes | no (it has no limits) | `opencode stats --json` gives tokens only | no | **V: "n/a"** |
| `copilot` | no (only the VS Code shim that says "not found") | - | - | - | **U** |
| `codex` | no | - | documented `/status` screen | - | **U** |
| `cursor-agent` | no | - | - | - | **U** |
| `custom` | - | no | - | - | "n/a" by rule |

## 2. Evidence

### Claude Code

**(a) Status line (already captured by the app).** `docs\spike-claude-pty.md` verified that the status-line command receives, after the first reply, `rate_limits.five_hour.{used_percentage, resets_at}` and `rate_limits.seven_day.{used_percentage, resets_at}`. The app already stores every status-line record in `agents\<id>\.telemetry\events.jsonl`, so this source needs no new process. Limit: nothing arrives until an agent has replied once. [V, earlier spike]

**(b) Print-mode slash command.** [V] Run from PowerShell:

```
claude -p "/usage" --output-format json
```

Answer (trimmed): `"num_turns":0`, `"total_cost_usd":0`, `"duration_ms":929`, `"local_command":"usage"`, and `"result"` holding plain text:

```
Current session: 52% used · resets Nov 15, 9:19am (Asia/Jakarta)
Current week (all models): 47% used · resets Nov 21, 2:59am (Asia/Jakarta)
Current week (Fable): 26% used · resets Nov 21, 2:59am (Asia/Jakarta)
```

So: no model turn, about 1 second, and it also gives a per-model weekly window that the status line does not. Weak points: the percentages and reset times are text for people (local time, month names), so the parser must be tolerant and must fall back to "n/a" on any line it cannot read. "Current session" is the 5-hour window.

`claude auth status` (JSON) gives `subscriptionType` and `planTier` ("pro") for the meter's label. [V]

### Antigravity (`agy`)

[H] The changelog says print mode answers slash commands "without starting an agent turn, spending quota or leaving a conversation behind" and that `-p "/usage"` prints quota reset times (UTC when piped or with JSON).

[V] Run from PowerShell:

```
agy -p "/usage" --output-format json
```

Answer: `"num_turns":0`, all `usage` token counts 0, and a structured block:

```
command.name = "usage"
command.data.groups[] = { name, description, buckets[] }
buckets[] = { id, name, window ("5h" | "weekly"), remaining_fraction (0..1), reset_time (ISO 8601 UTC) }
```

Groups seen: `Gemini Models` (buckets `gemini-weekly`, `gemini-5h`), `Claude and GPT models` (`3p-weekly` 0.4709 remaining, `3p-5h`), `Gemini 4 Argon` (`gemini-argon-wtu-weekly`, weekly only). Each group's `description` names its models ("Models within this group: Claude Opus 5.5, Claude Sonnet 5.5, GPT-OSS 120B"). Without `--output-format json` the same data comes as tab-separated lines: group, bucket name, % remaining, reset time.

Used % = `(1 - remaining_fraction) * 100`.

**Trap.** In Git Bash the argument `/usage` is rewritten to `C:/Program Files/Git/usage` and is sent to the model as a normal prompt (this cost the 2 accidental turns: `num_turns":1`, 10 012 tokens). The app spawns the process directly with an argument list, so it is not affected; the parser must still check `command.name == "usage"` and `num_turns == 0` and discard anything else.

Other things looked at: `~\.gemini\antigravity-cli\log\cli-*.log` shows `quota_manager.go: doRefreshQuota` lines but no values; no quota file in `cache\`. [V] `agy` also has a custom status line with a JSON input [H, changelog]; whether that JSON carries quota was not tried.

### Gemini CLI

[V] `gemini -p "/stats" -o json` stops before anything else with `IneligibleTierError: This client is no longer supported for Gemini Code Assist for individuals ... migrate to the Antigravity suite`. Same block as in `docs\spike-providers.md` section 3. `gemini --help` lists no usage, quota or stats subcommand. [H] With no working login here there is nothing to read: the meter shows "n/a" with the reason "not logged in". What a logged-in Gemini CLI reports is [U].

### OpenCode

[V] `opencode stats` and `opencode stats --json` (options `--days`, `--models`, `--cost`) report sessions, prompts and tokens ("5 sessions, 74.6k tokens"), and no limit window. `opencode auth list` shows no account; the free models have no stated window. The meter shows "n/a (reports no limits)". Its token figures can still feed the token budget.

### Copilot, Codex, Cursor

`copilot` on PATH is the VS Code shim and prints "GitHub Copilot CLI was not found". `codex` and `cursor-agent` are not on PATH. All [U]. Codex's documentation describes a `/status` screen with 5-hour and weekly limits; treat it as a screen source to verify when the user installs it. Copilot is not a provider in this plan (assumption B7).

### Cross-check

The reference app's own `md-limits` output on this PC (observed behaviour only) lists the same shapes: Claude Code 5 hour and weekly; Antigravity per model group with 5 hour and weekly; OpenCode "not available (reports no limits)". That agrees with the sources above.

## 3. What the plan takes from this

1. **One reading format** for every provider: `{ provider, group, window ("5h" | "weekly" | other), usedPct, resetsAt, readAt, source }`. A provider with no reading has a status instead: `no reading yet`, `n/a`, `not logged in`, `not installed`, `error`.
2. **Claude:** status-line records are the main source (free, after every reply). `claude -p "/usage"` is the poll when no agent reading is newer than 5 minutes, at app start, and on "Refresh".
3. **Antigravity:** poll `agy -p "/usage" --output-format json` at app start, every 5 minutes while an `agy` agent is running, after each `agy` agent turn ends (at most once a minute), and on "Refresh". An agent's group is found from its model id: `gemini-4-argon*` is "Gemini 4 Argon", `claude-*` and `gpt-*` are "Claude and GPT models", other `gemini-*` are "Gemini Models"; an unknown model uses the fullest window of all groups. The table is a setting.
4. **Gemini, OpenCode, Codex, Cursor, custom:** "n/a". They are not paused by the meter and carry a "not budgeted" badge (OpenCode keeps its token budget).
5. Polls run as a plain child process with the same environment rules as agents (API key variables removed), a 20 second timeout, and never inside an agent's terminal.
6. Limits belong to the account, not to a folder: one machine-wide reading, shared by every tab.

## 4. Not verified

- `claude -p "/usage"` text in other languages or plan tiers; a logged-out Claude.
- `agy -p "/usage"` when logged out; whether the `agy` status-line JSON carries quota.
- Any limits output of `gemini` (after a working login), `codex`, `cursor-agent`, `copilot`.
- How long a `/usage` poll takes on a slow network (timeout chosen: 20 seconds).
